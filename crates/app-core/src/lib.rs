//! app-core Kalam: mesin sesi operator kajian.
//!
//! Berfungsi nyata: daftar perangkat input, monitor level mic,
//! rekam lokal M4A/MP3/FLAC/WAV (cabang wajib, tidak bergantung
//! jaringan),
//! daftar rekaman, dan cabang siaran generik di modul broadcast
//! (tujuan Icecast dan RTMP bernama bebas dari operator, struktur
//! Shoutcast DNAS 1 dan 2, SRT disiapkan). Satu sumber mic bercabang ke rekaman
//! dan semua tujuan lewat hub audio; cabang yang putus tidak
//! menjatuhkan rekaman lokal.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use audio_core::{level_of, CaptureHandle};
use recorder::WavWriter16;
use serde::{Deserialize, Serialize};

use broadcast::hidden_command;

pub mod broadcast;
pub mod editor;
pub mod transcript;
use broadcast::{AudioChunk, AudioHub};

pub use audio_core::{list_input_devices, InputDeviceInfo};

/// Format rekaman lokal pilihan operator. M4A (AAC 128 kbps)
/// adalah bawaan: ramping, jernih untuk kajian, dan langsung
/// cocok dibagikan, termasuk ke Telegram. MP3 sama rampingnya.
/// FLAC tanpa hilang kualitas. WAV penuh tanpa kompresi dan
/// satu-satunya yang jalan tanpa FFmpeg pendamping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RecordingFormat {
    #[default]
    M4a,
    Mp3,
    Flac,
    Wav,
}

impl RecordingFormat {
    pub fn extension(&self) -> &'static str {
        match self {
            RecordingFormat::M4a => "m4a",
            RecordingFormat::Mp3 => "mp3",
            RecordingFormat::Flac => "flac",
            RecordingFormat::Wav => "wav",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            RecordingFormat::M4a => "M4A",
            RecordingFormat::Mp3 => "MP3",
            RecordingFormat::Flac => "FLAC",
            RecordingFormat::Wav => "WAV",
        }
    }

    /// Format terkompresi ditulis FFmpeg pendamping; WAV ditulis
    /// langsung oleh Kalam dan tidak membutuhkannya.
    pub fn needs_ffmpeg(&self) -> bool {
        !matches!(self, RecordingFormat::Wav)
    }

    /// Perkiraan ukuran satu jam rekaman dalam byte, jujur
    /// sebagai perkiraan: M4A/MP3 tetap 128 kbps, FLAC untuk
    /// suara kajian kira-kira 45% dari WAV, WAV persis dari
    /// format capture.
    pub fn approx_bytes_per_hour(&self, sample_rate: u32, channels: u16) -> u64 {
        match self {
            RecordingFormat::M4a | RecordingFormat::Mp3 => 128_000 / 8 * 3600,
            RecordingFormat::Flac => {
                (sample_rate as u64 * channels.max(1) as u64 * 2 * 3600 * 45) / 100
            }
            RecordingFormat::Wav => sample_rate as u64 * channels.max(1) as u64 * 2 * 3600,
        }
    }

    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext.to_ascii_lowercase().as_str() {
            "m4a" => Some(RecordingFormat::M4a),
            "mp3" => Some(RecordingFormat::Mp3),
            "flac" => Some(RecordingFormat::Flac),
            "wav" => Some(RecordingFormat::Wav),
            _ => None,
        }
    }
}

/// Ekstensi rekaman yang dikenali arsip, pemutar, dan editor.
pub const RECORDING_EXTENSIONS: [&str; 4] = ["m4a", "mp3", "flac", "wav"];

/// Peristiwa level untuk meter UI, dikirim berkala dari thread
/// mesin (sekitar 15 kali per detik, diagregasi dari potongan
/// capture yang tiba di antaranya).
#[derive(Debug, Clone, Copy, Serialize)]
pub struct LevelEvent {
    pub peak_dbfs: f32,
    pub rms_dbfs: f32,
    pub clipping: bool,
}

/// Keadaan rekaman yang sedang berjalan.
#[derive(Debug, Clone, Serialize)]
pub struct RecordingStatus {
    pub path: String,
    pub file_name: String,
    pub title: String,
    pub speaker: String,
    pub started_unix: u64,
    pub elapsed_seconds: f64,
    pub size_bytes: u64,
    pub dropped_chunks: u64,
    /// Label format rekaman berjalan: M4A, MP3, FLAC, atau WAV.
    pub format: String,
}

/// Ringkasan setelah rekaman dihentikan dan berkas difinalisasi.
#[derive(Debug, Clone, Serialize)]
pub struct RecordingSummary {
    pub path: String,
    pub file_name: String,
    pub duration_seconds: f64,
    pub size_bytes: u64,
    pub dropped_chunks: u64,
}

/// Keadaan mesin untuk ditampilkan UI.
#[derive(Debug, Clone, Serialize)]
pub struct EngineStatus {
    pub monitoring: bool,
    pub device_name: Option<String>,
    pub format: Option<String>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u16>,
    pub gain_db: f32,
    pub recording: Option<RecordingStatus>,
    pub error: Option<String>,
}

impl Default for EngineStatus {
    fn default() -> Self {
        Self {
            monitoring: false,
            device_name: None,
            format: None,
            sample_rate: None,
            channels: None,
            gain_db: 0.0,
            recording: None,
            error: None,
        }
    }
}

enum Command {
    StartRecording {
        dir: PathBuf,
        /// Folder pilihan operator: wajib sudah ada dan bisa
        /// ditulis, tidak dibuat diam-diam dan tidak diganti
        /// folder lain bila bermasalah.
        custom_dir: bool,
        format: RecordingFormat,
        /// Jalur FFmpeg pendamping bila ditemukan; wajib ada
        /// untuk format selain WAV.
        ffmpeg: Option<PathBuf>,
        title: String,
        speaker: String,
        reply: Sender<Result<RecordingStatus, String>>,
    },
    StopRecording {
        reply: Sender<Result<RecordingSummary, String>>,
    },
    SetGainDb(f32),
    Stop,
}

/// Pegangan mesin sesi. Satu thread memiliki capture mic; perintah
/// rekam/berhenti/gain dikirim lewat kanal, level dikirim lewat
/// callback. Rekaman lokal berjalan di thread yang sama dan tidak
/// bergantung pada jaringan apa pun.
pub struct Engine {
    cmd: Sender<Command>,
    status: Arc<Mutex<EngineStatus>>,
    alive: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl Engine {
    /// Mulai capture dari perangkat terpilih (`None` = bawaan
    /// sistem, angka = indeks, selain itu potongan nama) dan
    /// pantau levelnya. Callback level dipanggil dari thread
    /// mesin; buat callback ringan (kirim event ke UI).
    pub fn start<F>(selector: Option<&str>, on_level: F) -> Result<Self, String>
    where
        F: Fn(LevelEvent) + Send + 'static,
    {
        Self::start_with_hub(selector, AudioHub::new(), on_level)
    }

    pub fn start_with_hub<F>(
        selector: Option<&str>,
        hub: AudioHub,
        on_level: F,
    ) -> Result<Self, String>
    where
        F: Fn(LevelEvent) + Send + 'static,
    {
        let capture = audio_core::start_capture(selector).map_err(|e| e.to_string())?;
        let status = Arc::new(Mutex::new(EngineStatus {
            monitoring: true,
            device_name: Some(capture.device_name.clone()),
            format: Some(capture.format.to_string()),
            sample_rate: Some(capture.format.sample_rate),
            channels: Some(capture.format.channels),
            ..EngineStatus::default()
        }));
        let alive = Arc::new(AtomicBool::new(true));
        let (cmd, cmd_rx) = channel::<Command>();
        let thread_status = status.clone();
        let thread_alive = alive.clone();
        let join = std::thread::spawn(move || {
            run_engine(capture, cmd_rx, thread_status, hub, on_level);
            thread_alive.store(false, Ordering::SeqCst);
        });
        Ok(Self {
            cmd,
            status,
            alive,
            join: Some(join),
        })
    }

    pub fn status(&self) -> EngineStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    pub fn set_gain_db(&self, gain_db: f32) {
        let _ = self
            .cmd
            .send(Command::SetGainDb(gain_db.clamp(-24.0, 24.0)));
    }

    pub fn start_recording(
        &self,
        dir: &Path,
        custom_dir: bool,
        format: RecordingFormat,
        ffmpeg: Option<PathBuf>,
        title: &str,
        speaker: &str,
    ) -> Result<RecordingStatus, String> {
        let (reply, rx) = channel();
        self.cmd
            .send(Command::StartRecording {
                dir: dir.to_path_buf(),
                custom_dir,
                format,
                ffmpeg,
                title: title.to_string(),
                speaker: speaker.to_string(),
                reply,
            })
            .map_err(|_| "mesin audio sudah berhenti".to_string())?;
        rx.recv_timeout(Duration::from_secs(10))
            .map_err(|_| "mesin audio tidak menjawab perintah rekam".to_string())?
    }

    pub fn stop_recording(&self) -> Result<RecordingSummary, String> {
        let (reply, rx) = channel();
        self.cmd
            .send(Command::StopRecording { reply })
            .map_err(|_| "mesin audio sudah berhenti".to_string())?;
        rx.recv_timeout(Duration::from_secs(15))
            .map_err(|_| "mesin audio tidak menjawab perintah berhenti".to_string())?
    }

    /// Hentikan monitor. Bila rekaman sedang berjalan, rekaman
    /// difinalisasi dulu agar berkas tetap valid.
    pub fn stop(mut self) {
        let _ = self.cmd.send(Command::Stop);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

/// Penulis rekaman lokal: WAV langsung, format lain lewat
/// proses FFmpeg pendamping yang menerima PCM mentah dari pipa.
/// Cabang ini tidak bergantung jaringan; FFmpeg yang mati di
/// tengah jalan dilaporkan sekali dan tidak menjatuhkan siaran.
enum RecordingWriter {
    Wav(WavWriter16),
    Ffmpeg(FfmpegWriter),
}

impl RecordingWriter {
    fn write_f32(&mut self, samples: &[f32]) -> Result<(), String> {
        match self {
            RecordingWriter::Wav(w) => w
                .write_f32(samples)
                .map(|_| ())
                .map_err(|e| format!("gagal menulis rekaman: {e}")),
            RecordingWriter::Ffmpeg(w) => w.write_f32(samples),
        }
    }

    fn frames_written(&self) -> u64 {
        match self {
            RecordingWriter::Wav(w) => w.frames_written(),
            RecordingWriter::Ffmpeg(w) => w.frames_written,
        }
    }

    fn duration_seconds(&self, sample_rate: u32) -> f64 {
        if sample_rate == 0 {
            0.0
        } else {
            self.frames_written() as f64 / sample_rate as f64
        }
    }

    fn finalize(self) -> Result<(), String> {
        match self {
            RecordingWriter::Wav(w) => w
                .finalize()
                .map(|_| ())
                .map_err(|e| format!("rekaman gagal difinalisasi: {e}")),
            RecordingWriter::Ffmpeg(w) => w.finalize(),
        }
    }
}

/// Penulis format terkompresi lewat FFmpeg: sampel f32 diubah
/// ke PCM 16-bit dan dialirkan ke stdin FFmpeg, yang mengenkode
/// M4A (AAC), MP3, atau FLAC langsung ke berkas tujuan. M4A
/// ditulis terfragmentasi agar berkas tetap bisa diputar walau
/// aplikasi tertutup mendadak di tengah kajian.
struct FfmpegWriter {
    child: Child,
    stdin: Option<ChildStdin>,
    frames_written: u64,
    channels: u16,
    failed: bool,
    stderr_tail: Arc<Mutex<String>>,
}

impl FfmpegWriter {
    fn spawn(
        ffmpeg: &Path,
        format: RecordingFormat,
        path: &Path,
        sample_rate: u32,
        channels: u16,
        title: &str,
        speaker: &str,
    ) -> Result<Self, String> {
        let mut cmd = hidden_command(ffmpeg);
        cmd.arg("-hide_banner")
            .arg("-loglevel")
            .arg("error")
            .arg("-nostdin")
            .arg("-n")
            .arg("-f")
            .arg("s16le")
            .arg("-ar")
            .arg(sample_rate.to_string())
            .arg("-ac")
            .arg(channels.to_string())
            .arg("-i")
            .arg("pipe:0")
            .arg("-vn");
        match format {
            RecordingFormat::M4a => {
                cmd.arg("-codec:a")
                    .arg("aac")
                    .arg("-b:a")
                    .arg("128k")
                    .arg("-ac")
                    .arg(channels.min(2).to_string())
                    .arg("-ar")
                    .arg(sample_rate.min(96_000).to_string())
                    .arg("-movflags")
                    .arg("+frag_keyframe+empty_moov+default_base_moof")
                    .arg("-f")
                    .arg("mp4");
            }
            RecordingFormat::Mp3 => {
                cmd.arg("-codec:a")
                    .arg("libmp3lame")
                    .arg("-b:a")
                    .arg("128k")
                    .arg("-ac")
                    .arg(channels.min(2).to_string())
                    .arg("-ar")
                    .arg(sample_rate.min(48_000).to_string())
                    .arg("-id3v2_version")
                    .arg("3")
                    .arg("-f")
                    .arg("mp3");
            }
            RecordingFormat::Flac => {
                cmd.arg("-codec:a")
                    .arg("flac")
                    .arg("-compression_level")
                    .arg("5")
                    .arg("-f")
                    .arg("flac");
            }
            RecordingFormat::Wav => unreachable!("WAV tidak lewat FFmpeg"),
        }
        if !title.trim().is_empty() {
            cmd.arg("-metadata").arg(format!("title={}", title.trim()));
        }
        if !speaker.trim().is_empty() {
            cmd.arg("-metadata")
                .arg(format!("artist={}", speaker.trim()));
        }
        let date = chrono::Local::now().format("%Y-%m-%d").to_string();
        cmd.arg("-metadata").arg(format!("date={date}"));
        cmd.arg(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| {
            format!(
                "FFmpeg gagal dijalankan untuk rekaman {}: {e}",
                format.label()
            )
        })?;
        let stdin = child.stdin.take();
        let stderr_tail = Arc::new(Mutex::new(String::new()));
        if let Some(mut err) = child.stderr.take() {
            let tail = stderr_tail.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                loop {
                    match err.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if let Ok(mut t) = tail.lock() {
                                t.push_str(&String::from_utf8_lossy(&buf[..n]));
                                if t.len() > 2000 {
                                    let cut = t.len() - 2000;
                                    t.drain(..cut);
                                }
                            }
                        }
                    }
                }
            });
        }
        Ok(Self {
            child,
            stdin,
            frames_written: 0,
            channels,
            failed: false,
            stderr_tail,
        })
    }

    fn write_f32(&mut self, samples: &[f32]) -> Result<(), String> {
        if self.failed {
            return Ok(());
        }
        let channels = self.channels.max(1) as usize;
        let frames = samples.len() / channels;
        let mut buf = Vec::with_capacity(frames * channels * 2);
        for &s in &samples[..frames * channels] {
            let v = (s.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16;
            buf.extend_from_slice(&v.to_le_bytes());
        }
        let Some(stdin) = self.stdin.as_mut() else {
            self.failed = true;
            return Err("pipa FFmpeg rekaman sudah tertutup".to_string());
        };
        match stdin.write_all(&buf) {
            Ok(()) => {
                self.frames_written += frames as u64;
                Ok(())
            }
            Err(e) => {
                self.failed = true;
                Err(format!(
                    "FFmpeg rekaman berhenti di tengah jalan ({e}); siaran tetap jalan, berkas sebagian tersimpan"
                ))
            }
        }
    }

    fn finalize(mut self) -> Result<(), String> {
        // Tutup pipa: FFmpeg menyelesaikan enkode dan menulis
        // penutup berkasnya sendiri.
        drop(self.stdin.take());
        let deadline = Instant::now() + Duration::from_secs(20);
        let status = loop {
            match self.child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = self.child.kill();
                        break self.child.wait().ok();
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(_) => break None,
            }
        };
        match status {
            Some(s) if s.success() && !self.failed => Ok(()),
            _ => {
                let tail = self
                    .stderr_tail
                    .lock()
                    .map(|t| t.trim().lines().last().unwrap_or("").to_string())
                    .unwrap_or_default();
                if tail.is_empty() {
                    Err(
                        "rekaman gagal difinalisasi oleh FFmpeg; berkas sebagian tetap tersimpan"
                            .to_string(),
                    )
                } else {
                    Err(format!("rekaman gagal difinalisasi oleh FFmpeg: {tail}"))
                }
            }
        }
    }
}

struct ActiveRecording {
    writer: RecordingWriter,
    path: PathBuf,
    file_name: String,
    title: String,
    speaker: String,
    started_unix: u64,
    started: Instant,
    channels: u16,
    sample_rate: u32,
    format: RecordingFormat,
    write_error_reported: bool,
}

impl ActiveRecording {
    fn status(&self, dropped: u64) -> RecordingStatus {
        let on_disk = fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0);
        let estimate = match self.format {
            RecordingFormat::Wav => 44 + self.writer.frames_written() * self.channels as u64 * 2,
            RecordingFormat::M4a | RecordingFormat::Mp3 => {
                (self.writer.duration_seconds(self.sample_rate) * 16_000.0) as u64
            }
            RecordingFormat::Flac => on_disk,
        };
        RecordingStatus {
            path: self.path.to_string_lossy().into_owned(),
            file_name: self.file_name.clone(),
            title: self.title.clone(),
            speaker: self.speaker.clone(),
            started_unix: self.started_unix,
            elapsed_seconds: self.started.elapsed().as_secs_f64(),
            size_bytes: on_disk.max(estimate),
            dropped_chunks: dropped,
            format: self.format.label().to_string(),
        }
    }
}

fn run_engine<F>(
    capture: CaptureHandle,
    cmd_rx: Receiver<Command>,
    status: Arc<Mutex<EngineStatus>>,
    hub: AudioHub,
    on_level: F,
) where
    F: Fn(LevelEvent),
{
    let sample_rate = capture.format.sample_rate;
    let channels = capture.format.channels;
    let mut gain_db = 0.0f32;
    let mut recording: Option<ActiveRecording> = None;
    let mut agg_peak = 0.0f32;
    let mut agg_rms_sq = 0.0f64;
    let mut agg_count = 0usize;
    let mut last_level_emit = Instant::now();
    let mut last_status_sync = Instant::now();

    'outer: loop {
        // Perintah operator didahulukan, tidak memblokir capture.
        loop {
            match cmd_rx.try_recv() {
                Ok(Command::StartRecording {
                    dir,
                    custom_dir,
                    format,
                    ffmpeg,
                    title,
                    speaker,
                    reply,
                }) => {
                    let result = if recording.is_some() {
                        Err("rekaman sudah berjalan".to_string())
                    } else {
                        start_recording_file(
                            &dir,
                            custom_dir,
                            format,
                            ffmpeg.as_deref(),
                            &title,
                            &speaker,
                            sample_rate,
                            channels,
                        )
                        .map(|rec| {
                            let st = rec.status(capture.dropped_chunks());
                            recording = Some(rec);
                            st
                        })
                    };
                    let _ = reply.send(result);
                }
                Ok(Command::StopRecording { reply }) => {
                    let result = match recording.take() {
                        None => Err("tidak ada rekaman yang berjalan".to_string()),
                        Some(rec) => finalize_recording(rec, capture.dropped_chunks()),
                    };
                    let _ = reply.send(result);
                }
                Ok(Command::SetGainDb(db)) => {
                    gain_db = db;
                    if let Ok(mut s) = status.lock() {
                        s.gain_db = db;
                    }
                }
                Ok(Command::Stop) => break 'outer,
                Err(_) => break,
            }
        }

        match capture.receiver.recv_timeout(Duration::from_millis(50)) {
            Ok(chunk) => {
                let gain = 10f32.powf(gain_db / 20.0);
                let scaled: Vec<f32> = if (gain - 1.0).abs() < f32::EPSILON {
                    chunk
                } else {
                    chunk.iter().map(|s| s * gain).collect()
                };
                let level = level_of(&scaled);
                agg_peak = agg_peak.max(level.peak);
                agg_rms_sq += (level.rms as f64).powi(2) * scaled.len() as f64;
                agg_count += scaled.len();
                if let Some(rec) = recording.as_mut() {
                    if let Err(e) = rec.writer.write_f32(&scaled) {
                        if !rec.write_error_reported {
                            rec.write_error_reported = true;
                            if let Ok(mut s) = status.lock() {
                                s.error = Some(e);
                            }
                        }
                    }
                }
                // Cabang siaran menerima potongan yang sama; hub
                // tidak pernah memblokir thread rekaman.
                let chunk: AudioChunk = Arc::new(scaled);
                hub.publish(chunk);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                if let Ok(mut s) = status.lock() {
                    s.error = Some("stream audio terputus (perangkat dicabut?)".to_string());
                }
                break;
            }
        }

        if last_level_emit.elapsed() >= Duration::from_millis(66) {
            let rms = if agg_count > 0 {
                (agg_rms_sq / agg_count as f64).sqrt() as f32
            } else {
                0.0
            };
            on_level(LevelEvent {
                peak_dbfs: audio_core::amplitude_to_dbfs(agg_peak),
                rms_dbfs: audio_core::amplitude_to_dbfs(rms),
                clipping: agg_peak >= 0.999,
            });
            agg_peak = 0.0;
            agg_rms_sq = 0.0;
            agg_count = 0;
            last_level_emit = Instant::now();
        }

        if last_status_sync.elapsed() >= Duration::from_millis(250) {
            if let Ok(mut s) = status.lock() {
                s.recording = recording
                    .as_ref()
                    .map(|rec| rec.status(capture.dropped_chunks()));
            }
            last_status_sync = Instant::now();
        }
    }

    // Penghentian normal: finalisasi rekaman yang masih jalan.
    if let Some(rec) = recording.take() {
        let _ = finalize_recording(rec, capture.dropped_chunks());
    }
    if let Ok(mut s) = status.lock() {
        s.monitoring = false;
        s.recording = None;
    }
    drop(capture);
}

fn start_recording_file(
    dir: &Path,
    custom_dir: bool,
    format: RecordingFormat,
    ffmpeg: Option<&Path>,
    title: &str,
    speaker: &str,
    sample_rate: u32,
    channels: u16,
) -> Result<ActiveRecording, String> {
    if format.needs_ffmpeg() && ffmpeg.is_none() {
        return Err(format!(
            "Format {} membutuhkan FFmpeg yang belum ada. Pasang FFmpeg di Pengaturan, atau ganti format rekaman ke WAV yang jalan tanpa FFmpeg. Rekaman tidak dimulai.",
            format.label()
        ));
    }
    if custom_dir {
        // Folder pilihan operator tidak dibuat ulang diam-diam
        // bila hilang, dan rekaman tidak dialihkan ke folder lain.
        validate_recordings_dir(dir)?;
    } else {
        fs::create_dir_all(dir).map_err(|e| format!("folder rekaman tidak bisa dibuat: {e}"))?;
    }
    let stamp = chrono::Local::now().format("%Y-%m-%d_%H%M").to_string();
    let base = format!("{stamp}_{}", slugify(title));
    let ext = format.extension();
    let mut path = dir.join(format!("{base}.{ext}"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{base}-{n}.{ext}"));
        n += 1;
    }
    let writer = match format {
        RecordingFormat::Wav => RecordingWriter::Wav(
            WavWriter16::create(&path, sample_rate, channels)
                .map_err(|e| format!("berkas rekaman tidak bisa dibuat: {e}"))?,
        ),
        _ => RecordingWriter::Ffmpeg(FfmpegWriter::spawn(
            ffmpeg.expect("FFmpeg sudah diperiksa di atas"),
            format,
            &path,
            sample_rate,
            channels,
            title,
            speaker,
        )?),
    };
    Ok(ActiveRecording {
        file_name: path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
        writer,
        path,
        title: title.to_string(),
        speaker: speaker.to_string(),
        started_unix: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        started: Instant::now(),
        channels,
        sample_rate,
        format,
        write_error_reported: false,
    })
}

fn finalize_recording(rec: ActiveRecording, dropped: u64) -> Result<RecordingSummary, String> {
    let path = rec.path.clone();
    let file_name = rec.file_name.clone();
    let duration = rec.writer.duration_seconds(rec.sample_rate);
    rec.writer.finalize()?;
    let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    Ok(RecordingSummary {
        path: path.to_string_lossy().into_owned(),
        file_name,
        duration_seconds: duration,
        size_bytes: size,
        dropped_chunks: dropped,
    })
}

/// Judul kajian menjadi potongan nama berkas yang aman.
pub fn slugify(title: &str) -> String {
    let mut out = String::new();
    let mut last_dash = true;
    for ch in title.chars() {
        let c = ch.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() {
            out.push(c);
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
        if out.len() >= 60 {
            break;
        }
    }
    let slug = out.trim_matches('-').to_string();
    if slug.is_empty() {
        "kajian".to_string()
    } else {
        slug
    }
}

/// Folder rekaman bawaan: Documents/Kalam/rekaman.
/// `KALAM_RECORDINGS_DIR` menimpanya (untuk uji); nama lama
/// `SIARKAJIAN_RECORDINGS_DIR` tetap diterima.
/// Migrasi nama lama: bila Documents/Kalam belum ada tetapi
/// Documents/SiarKajian ada, folder lama diganti namanya menjadi
/// Kalam agar rekaman lama tidak hilang dari daftar. Bila keduanya
/// ada atau penggantian nama gagal, folder lama tetap dipakai apa
/// adanya (data tidak pernah dipindah paksa atau dihapus).
pub fn default_recordings_dir() -> PathBuf {
    for var in ["KALAM_RECORDINGS_DIR", "SIARKAJIAN_RECORDINGS_DIR"] {
        if let Ok(dir) = std::env::var(var) {
            if !dir.trim().is_empty() {
                return PathBuf::from(dir);
            }
        }
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    recordings_dir_in_documents(&home.join("Documents"))
}

/// Folder rekaman yang dipakai: pilihan operator bila ada,
/// selain itu folder bawaan. Nilai kedua `true` bila pilihan
/// operator (custom), agar pemanggil tahu folder itu tidak
/// boleh dibuat ulang atau diganti diam-diam.
pub fn effective_recordings_dir(choice: Option<&str>) -> (PathBuf, bool) {
    match choice.map(str::trim).filter(|c| !c.is_empty()) {
        Some(dir) => (PathBuf::from(dir), true),
        None => (default_recordings_dir(), false),
    }
}

/// Keadaan folder rekaman pilihan operator untuk ditampilkan
/// jujur di antarmuka, tanpa uji tulis: `None` bila folder ada,
/// selain itu kode "missing" atau "not_directory".
pub fn recordings_dir_problem(dir: &Path) -> Option<&'static str> {
    match fs::metadata(dir) {
        Ok(meta) if meta.is_dir() => None,
        Ok(_) => Some("not_directory"),
        Err(_) => Some("missing"),
    }
}

/// Pastikan folder rekaman pilihan operator ada dan benar-benar
/// bisa ditulis (uji berkas kecil yang langsung dihapus).
/// Galatnya menyebut jalurnya dan jalan keluarnya; rekaman
/// tidak pernah dimulai ke folder lain sebagai gantinya.
pub fn validate_recordings_dir(dir: &Path) -> Result<(), String> {
    let shown = dir.to_string_lossy();
    match fs::metadata(dir) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => {
            return Err(format!(
                "Folder rekaman bukan folder: {shown}. Pilih folder lain atau kembali ke folder bawaan di Pengaturan. Rekaman tidak dimulai ke folder lain."
            ));
        }
        Err(_) => {
            return Err(format!(
                "Folder rekaman tidak ditemukan: {shown}. Pilih folder lain atau kembali ke folder bawaan di Pengaturan. Rekaman tidak dimulai ke folder lain."
            ));
        }
    }
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let probe = dir.join(format!(
        ".kalam-uji-tulis-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let hasil = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
        .and_then(|mut f| {
            use std::io::Write;
            f.write_all(b"kalam")
        });
    let _ = fs::remove_file(&probe);
    hasil.map_err(|e| {
        format!(
            "Folder rekaman tidak bisa ditulis: {shown} ({e}). Pilih folder lain atau kembali ke folder bawaan di Pengaturan. Rekaman tidak dimulai ke folder lain."
        )
    })
}

fn recordings_dir_in_documents(documents: &Path) -> PathBuf {
    let baru = documents.join("Kalam");
    let lama = documents.join("SiarKajian");
    if !baru.exists() && lama.exists() {
        if fs::rename(&lama, &baru).is_err() {
            return lama.join("rekaman");
        }
    }
    baru.join("rekaman")
}

/// Satu berkas rekaman lokal untuk daftar arsip.
#[derive(Debug, Clone, Serialize)]
pub struct RecordingFile {
    pub path: String,
    pub file_name: String,
    pub title: String,
    pub size_bytes: u64,
    pub modified_unix: u64,
    pub duration_seconds: Option<f64>,
    pub kind: String,
}

/// Daftar rekaman M4A/MP3/FLAC/WAV di folder, terbaru dulu.
pub fn list_recordings(dir: &Path) -> Vec<RecordingFile> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !RECORDING_EXTENSIONS.contains(&ext.as_str()) {
            continue;
        }
        let meta = entry.metadata().ok();
        let file_name = entry.file_name().to_string_lossy().into_owned();
        out.push(RecordingFile {
            title: title_from_file_name(&file_name),
            duration_seconds: recording_duration_seconds(&path, &ext),
            size_bytes: meta.as_ref().map(|m| m.len()).unwrap_or(0),
            modified_unix: meta
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0),
            path: path.to_string_lossy().into_owned(),
            file_name,
            kind: ext.to_ascii_uppercase(),
        });
    }
    out.sort_by(|a, b| b.modified_unix.cmp(&a.modified_unix));
    out
}

fn title_from_file_name(file_name: &str) -> String {
    let stem = file_name
        .rsplit_once('.')
        .map(|(s, _)| s)
        .unwrap_or(file_name);
    // Buang awalan tanggal "2026-12-14_1930_" bila ada.
    let rest = match stem.split_once('_') {
        Some((head, tail))
            if head.len() == 10 && head.chars().filter(|c| *c == '-').count() == 2 =>
        {
            tail.split_once('_').map(|(_, t)| t).unwrap_or(tail)
        }
        _ => stem,
    };
    let words: Vec<String> = rest
        .split('-')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut cs = w.chars();
            match cs.next() {
                Some(first) => first.to_ascii_uppercase().to_string() + cs.as_str(),
                None => String::new(),
            }
        })
        .collect();
    if words.is_empty() {
        stem.to_string()
    } else {
        words.join(" ")
    }
}

/// Durasi WAV PCM dari header (byte_rate + ukuran chunk data),
/// tanpa membaca seluruh berkas.
pub fn wav_duration_seconds(path: &Path) -> Option<f64> {
    let bytes = fs::read(path).ok()?;
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut pos = 12usize;
    let mut byte_rate: Option<u32> = None;
    let mut data_bytes: Option<u64> = None;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().ok()?) as usize;
        let body = pos + 8;
        if id == b"fmt " && body + 16 <= bytes.len() {
            byte_rate = Some(u32::from_le_bytes(
                bytes[body + 8..body + 12].try_into().ok()?,
            ));
        } else if id == b"data" {
            // Header belum difinalisasi menulis 0; pakai sisa berkas.
            data_bytes = Some(if size == 0 {
                (bytes.len() - body) as u64
            } else {
                size as u64
            });
            break;
        }
        pos = body + size + (size % 2);
    }
    match (byte_rate, data_bytes) {
        (Some(rate), Some(data)) if rate > 0 => Some(data as f64 / rate as f64),
        _ => None,
    }
}

/// Durasi rekaman dari header berkasnya, tanpa FFmpeg:
/// WAV dari chunk data, FLAC dari STREAMINFO, MP3 dari frame
/// pertama (CBR hasil Kalam akurat), M4A dari mvhd atau jumlah
/// durasi sampel fragment-nya.
pub fn recording_duration_seconds(path: &Path, ext: &str) -> Option<f64> {
    match ext.to_ascii_lowercase().as_str() {
        "wav" => wav_duration_seconds(path),
        "flac" => flac_duration_seconds(path),
        "mp3" => mp3_duration_seconds(path),
        "m4a" => m4a_duration_seconds(path),
        _ => None,
    }
}

fn read_head(path: &Path, max: usize) -> Option<Vec<u8>> {
    let mut file = fs::File::open(path).ok()?;
    let mut buf = vec![0u8; max];
    let mut filled = 0;
    while filled < max {
        match file.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(_) => return None,
        }
    }
    buf.truncate(filled);
    Some(buf)
}

fn flac_duration_seconds(path: &Path) -> Option<f64> {
    let head = read_head(path, 42)?;
    if head.len() < 42 || &head[0..4] != b"fLaC" {
        return None;
    }
    // Blok metadata pertama wajib STREAMINFO (tipe 0, 34 byte).
    if head[4] & 0x7f != 0 {
        return None;
    }
    let info = &head[8..42];
    let sample_rate =
        ((info[10] as u32) << 12) | ((info[11] as u32) << 4) | ((info[12] as u32) >> 4);
    let total_samples = (((info[13] & 0x0f) as u64) << 32)
        | ((info[14] as u64) << 24)
        | ((info[15] as u64) << 16)
        | ((info[16] as u64) << 8)
        | info[17] as u64;
    if sample_rate == 0 || total_samples == 0 {
        return None;
    }
    Some(total_samples as f64 / sample_rate as f64)
}

fn mp3_duration_seconds(path: &Path) -> Option<f64> {
    let total = fs::metadata(path).ok()?.len();
    let head = read_head(path, 64 * 1024)?;
    let mut pos = 0usize;
    if head.len() > 10 && &head[0..3] == b"ID3" {
        let size = ((head[6] as usize & 0x7f) << 21)
            | ((head[7] as usize & 0x7f) << 14)
            | ((head[8] as usize & 0x7f) << 7)
            | (head[9] as usize & 0x7f);
        pos = 10 + size;
    }
    // Cari frame sync MPEG audio pertama.
    while pos + 4 <= head.len() {
        if head[pos] == 0xff && head[pos + 1] & 0xe0 == 0xe0 {
            let version = (head[pos + 1] >> 3) & 0x03; // 3=MPEG1, 2=MPEG2, 0=MPEG2.5
            let layer = (head[pos + 1] >> 1) & 0x03; // 1=Layer III
            let bitrate_idx = (head[pos + 2] >> 4) & 0x0f;
            if layer == 1 && bitrate_idx > 0 && bitrate_idx < 15 && version != 1 {
                const MPEG1_L3: [u32; 15] = [
                    0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
                ];
                const MPEG2_L3: [u32; 15] =
                    [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
                let kbps = if version == 3 {
                    MPEG1_L3[bitrate_idx as usize]
                } else {
                    MPEG2_L3[bitrate_idx as usize]
                };
                if kbps > 0 && total > pos as u64 {
                    return Some((total - pos as u64) as f64 * 8.0 / (kbps as f64 * 1000.0));
                }
            }
        }
        pos += 1;
    }
    None
}

/// Durasi M4A/MP4: mvhd bila terisi (berkas biasa), selain itu
/// jumlah durasi sampel di semua trun fragment dibagi timescale
/// mdhd trek audio (berkas terfragmentasi hasil Kalam).
fn m4a_duration_seconds(path: &Path) -> Option<f64> {
    let bytes = fs::read(path).ok()?;
    fn boxes(bytes: &[u8], mut pos: usize, end: usize) -> Vec<(String, usize, usize)> {
        let mut out = Vec::new();
        while pos + 8 <= end && pos + 8 <= bytes.len() {
            let size32 = u32::from_be_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
            let kind = String::from_utf8_lossy(&bytes[pos + 4..pos + 8]).into_owned();
            let (header, size) = if size32 == 1 && pos + 16 <= bytes.len() {
                (
                    16,
                    u64::from_be_bytes(bytes[pos + 8..pos + 16].try_into().unwrap()) as usize,
                )
            } else if size32 == 0 {
                (8, end - pos)
            } else {
                (8, size32)
            };
            if size < header || pos + size > end.max(pos + size) && pos + size > bytes.len() {
                break;
            }
            let body = pos + header;
            let box_end = (pos + size).min(bytes.len());
            if body > box_end {
                break;
            }
            out.push((kind, body, box_end));
            if size == 0 {
                break;
            }
            pos += size;
        }
        out
    }
    fn find<'a>(
        list: &'a [(String, usize, usize)],
        kind: &str,
    ) -> Option<&'a (String, usize, usize)> {
        list.iter().find(|(k, _, _)| k == kind)
    }
    let top = boxes(&bytes, 0, bytes.len());
    let moov = find(&top, "moov")?;
    let moov_children = boxes(&bytes, moov.1, moov.2);
    if let Some(mvhd) = find(&moov_children, "mvhd") {
        let body = &bytes[mvhd.1..mvhd.2];
        if !body.is_empty() {
            let (timescale, duration) = if body[0] == 1 && body.len() >= 32 {
                (
                    u32::from_be_bytes(body[20..24].try_into().unwrap()) as u64,
                    u64::from_be_bytes(body[24..32].try_into().unwrap()),
                )
            } else if body.len() >= 20 {
                (
                    u32::from_be_bytes(body[12..16].try_into().unwrap()) as u64,
                    u32::from_be_bytes(body[16..20].try_into().unwrap()) as u64,
                )
            } else {
                (0, 0)
            };
            if timescale > 0 && duration > 0 {
                return Some(duration as f64 / timescale as f64);
            }
        }
    }
    // Terfragmentasi: timescale dari mdhd trek pertama.
    let mut timescale: Option<u64> = None;
    for (kind, body, end) in &moov_children {
        if kind != "trak" {
            continue;
        }
        let trak_children = boxes(&bytes, *body, *end);
        if let Some(mdia) = find(&trak_children, "mdia") {
            let mdia_children = boxes(&bytes, mdia.1, mdia.2);
            if let Some(mdhd) = find(&mdia_children, "mdhd") {
                let b = &bytes[mdhd.1..mdhd.2];
                if !b.is_empty() {
                    timescale = if b[0] == 1 && b.len() >= 24 {
                        Some(u32::from_be_bytes(b[20..24].try_into().unwrap()) as u64)
                    } else if b.len() >= 16 {
                        Some(u32::from_be_bytes(b[12..16].try_into().unwrap()) as u64)
                    } else {
                        None
                    };
                }
            }
        }
        if timescale.is_some() {
            break;
        }
    }
    let timescale = timescale.filter(|t| *t > 0)?;
    let mut total_samples: u64 = 0;
    for (kind, body, end) in &top {
        if kind != "moof" {
            continue;
        }
        for (traf_kind, traf_body, traf_end) in boxes(&bytes, *body, *end) {
            if traf_kind != "traf" {
                continue;
            }
            for (trun_kind, trun_body, trun_end) in boxes(&bytes, traf_body, traf_end) {
                if trun_kind != "trun" || trun_end - trun_body < 8 {
                    continue;
                }
                let b = &bytes[trun_body..trun_end];
                let flags = ((b[1] as u32) << 16) | ((b[2] as u32) << 8) | b[3] as u32;
                let sample_count = u32::from_be_bytes(b[4..8].try_into().unwrap()) as usize;
                let mut at = 8usize;
                if flags & 0x000001 != 0 {
                    at += 4; // data-offset
                }
                if flags & 0x000004 != 0 {
                    at += 4; // first-sample-flags
                }
                let has_duration = flags & 0x000100 != 0;
                let entry = (if has_duration { 4 } else { 0 })
                    + (if flags & 0x000200 != 0 { 4 } else { 0 })
                    + (if flags & 0x000400 != 0 { 4 } else { 0 })
                    + (if flags & 0x000800 != 0 { 4 } else { 0 });
                if !has_duration || entry == 0 {
                    continue;
                }
                for i in 0..sample_count {
                    let off = at + i * entry;
                    if off + 4 <= b.len() {
                        total_samples +=
                            u32::from_be_bytes(b[off..off + 4].try_into().unwrap()) as u64;
                    }
                }
            }
        }
    }
    if total_samples == 0 {
        return None;
    }
    Some(total_samples as f64 / timescale as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("siarkajian-appcore-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn slug_judul_aman() {
        assert_eq!(
            slugify("Keutamaan Kalimat yang Baik!"),
            "keutamaan-kalimat-yang-baik"
        );
        assert_eq!(slugify("  Kajian  Ahad  Pagi "), "kajian-ahad-pagi");
        assert_eq!(slugify("!!!"), "kajian");
        assert_eq!(slugify(""), "kajian");
    }

    #[test]
    fn migrasi_folder_rekaman_nama_lama() {
        let documents = temp_dir("migrasi");
        let lama = documents.join("SiarKajian").join("rekaman");
        fs::create_dir_all(&lama).unwrap();
        fs::write(lama.join("kajian.wav"), b"RIFF").unwrap();
        let hasil = recordings_dir_in_documents(&documents);
        assert_eq!(hasil, documents.join("Kalam").join("rekaman"));
        assert!(hasil.join("kajian.wav").exists());
        assert!(!documents.join("SiarKajian").exists());
        let _ = fs::remove_dir_all(&documents);
    }

    #[test]
    fn daftar_rekaman_dan_durasi_wav() {
        let dir = temp_dir("list");
        let mut w =
            WavWriter16::create(dir.join("2026-12-14_1930_kajian-ahad.wav"), 48000, 1).unwrap();
        w.write_f32(&vec![0.1f32; 48000]).unwrap(); // 1 detik
        w.finalize().unwrap();
        fs::write(dir.join("catatan.txt"), b"bukan rekaman").unwrap();
        fs::write(dir.join("lama.mp3"), b"ID3").unwrap();
        fs::write(dir.join("kajian.m4a"), b"\0\0\0\x18ftypM4A ").unwrap();
        fs::write(dir.join("arsip.flac"), b"fLaC").unwrap();

        let list = list_recordings(&dir);
        assert_eq!(list.len(), 4);
        for kind in ["WAV", "MP3", "M4A", "FLAC"] {
            assert!(list.iter().any(|r| r.kind == kind), "kind {kind} hilang");
        }
        let wav = list.iter().find(|r| r.kind == "WAV").unwrap();
        assert_eq!(wav.title, "Kajian Ahad");
        assert!((wav.duration_seconds.unwrap() - 1.0).abs() < 0.01);
        assert_eq!(wav.size_bytes, 44 + 96000);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn folder_rekaman_custom_divalidasi_jujur() {
        let dir = temp_dir("custom-ok");
        assert!(validate_recordings_dir(&dir).is_ok());
        // Berkas uji tulis tidak tertinggal.
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        assert_eq!(recordings_dir_problem(&dir), None);

        let hilang = dir.join("sudah-dihapus");
        let err = validate_recordings_dir(&hilang).unwrap_err();
        assert!(err.contains("tidak ditemukan"), "{err}");
        assert!(err.contains("tidak dimulai ke folder lain"), "{err}");
        assert_eq!(recordings_dir_problem(&hilang), Some("missing"));
        // Folder hilang tidak dibuat diam-diam saat mulai rekam.
        let err = start_recording_file(
            &hilang,
            true,
            RecordingFormat::Wav,
            None,
            "Kajian",
            "Ust. X",
            48000,
            1,
        )
        .err()
        .unwrap();
        assert!(err.contains("tidak ditemukan"), "{err}");
        assert!(!hilang.exists());

        let berkas = dir.join("bukan-folder.txt");
        fs::write(&berkas, b"x").unwrap();
        let err = validate_recordings_dir(&berkas).unwrap_err();
        assert!(err.contains("bukan folder"), "{err}");
        assert_eq!(recordings_dir_problem(&berkas), Some("not_directory"));

        // Folder bawaan tetap dibuat otomatis bila belum ada.
        let bawaan = dir.join("baru").join("rekaman");
        let rec = start_recording_file(
            &bawaan,
            false,
            RecordingFormat::Wav,
            None,
            "Kajian",
            "Ust. X",
            48000,
            1,
        )
        .unwrap();
        finalize_recording(rec, 0).unwrap();
        assert!(bawaan.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn folder_efektif_mengikuti_pilihan_operator() {
        let (dir, custom) = effective_recordings_dir(Some("  D:\\Arsip Kajian  "));
        assert_eq!(dir, PathBuf::from("D:\\Arsip Kajian"));
        assert!(custom);
        let (_, custom) = effective_recordings_dir(None);
        assert!(!custom);
        let (_, custom) = effective_recordings_dir(Some("   "));
        assert!(!custom);
    }

    #[test]
    fn format_bawaan_m4a_dan_perkiraan_ukuran_jujur() {
        assert_eq!(RecordingFormat::default(), RecordingFormat::M4a);
        assert!(RecordingFormat::M4a.needs_ffmpeg());
        assert!(!RecordingFormat::Wav.needs_ffmpeg());
        // 128 kbps = 57,6 MB per jam.
        assert_eq!(
            RecordingFormat::M4a.approx_bytes_per_hour(48000, 2),
            57_600_000
        );
        assert_eq!(
            RecordingFormat::Mp3.approx_bytes_per_hour(48000, 2),
            57_600_000
        );
        // WAV 48 kHz stereo = 691,2 MB per jam; FLAC kira-kira 45%.
        assert_eq!(
            RecordingFormat::Wav.approx_bytes_per_hour(48000, 2),
            691_200_000
        );
        assert_eq!(
            RecordingFormat::Flac.approx_bytes_per_hour(48000, 2),
            311_040_000
        );
    }

    #[test]
    fn format_terkompresi_tanpa_ffmpeg_ditolak_jujur_wav_jalan() {
        let dir = temp_dir("tanpa-ffmpeg-format");
        for format in [
            RecordingFormat::M4a,
            RecordingFormat::Mp3,
            RecordingFormat::Flac,
        ] {
            let err = start_recording_file(&dir, false, format, None, "Kajian", "Ust. X", 48000, 2)
                .err()
                .unwrap();
            assert!(err.contains("membutuhkan FFmpeg"), "{err}");
            assert!(err.contains("WAV"), "{err}");
            assert!(err.contains("tidak dimulai"), "{err}");
        }
        // Tidak ada berkas setengah jadi yang tertinggal.
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        let rec = start_recording_file(
            &dir,
            false,
            RecordingFormat::Wav,
            None,
            "Kajian",
            "Ust. X",
            48000,
            2,
        )
        .unwrap();
        finalize_recording(rec, 0).unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rekaman_semua_format_tertulis_dan_durasi_terbaca() {
        let Some(ffmpeg) = crate::broadcast::find_ffmpeg() else {
            return; // lingkungan uji tanpa FFmpeg: jalur jujur diuji di atas
        };
        let dir = temp_dir("semua-format");
        for format in [
            RecordingFormat::M4a,
            RecordingFormat::Mp3,
            RecordingFormat::Flac,
            RecordingFormat::Wav,
        ] {
            let mut rec = start_recording_file(
                &dir,
                false,
                format,
                Some(&ffmpeg),
                "Kajian Format",
                "Ust. Contoh",
                48000,
                2,
            )
            .unwrap();
            assert!(rec.file_name.ends_with(&format!(".{}", format.extension())));
            assert_eq!(rec.status(0).format, format.label());
            // 2 detik nada 440 Hz stereo.
            let mut samples = Vec::with_capacity(48000 * 2 * 2);
            for i in 0..48000 * 2 {
                let v = 0.3 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 48000.0).sin();
                samples.push(v);
                samples.push(v);
            }
            rec.writer.write_f32(&samples).unwrap();
            let summary = finalize_recording(rec, 0).unwrap();
            assert!((summary.duration_seconds - 2.0).abs() < 0.05);
            assert!(summary.size_bytes > 5_000, "{} kosong", format.label());
            if format == RecordingFormat::M4a || format == RecordingFormat::Mp3 {
                // 128 kbps: 2 detik kira-kira 32 KB, jauh di bawah WAV.
                assert!(
                    summary.size_bytes < 60_000,
                    "{} {}",
                    format.label(),
                    summary.size_bytes
                );
            }
            let durasi =
                recording_duration_seconds(&dir.join(&summary.file_name), format.extension())
                    .unwrap_or_else(|| panic!("durasi {} tidak terbaca", format.label()));
            assert!(
                (durasi - 2.0).abs() < 0.25,
                "durasi {} = {durasi}",
                format.label()
            );
        }
        let list = list_recordings(&dir);
        assert_eq!(list.len(), 4);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn berkas_rekaman_dari_judul_tidak_menimpa() {
        let dir = temp_dir("name");
        let a = start_recording_file(
            &dir,
            false,
            RecordingFormat::Wav,
            None,
            "Kajian Ahad",
            "Ust. X",
            48000,
            1,
        )
        .unwrap();
        let name_a = a.file_name.clone();
        finalize_recording(a, 0).unwrap();
        let b = start_recording_file(
            &dir,
            false,
            RecordingFormat::Wav,
            None,
            "Kajian Ahad",
            "Ust. X",
            48000,
            1,
        )
        .unwrap();
        assert_ne!(name_a, b.file_name);
        assert!(name_a.ends_with("_kajian-ahad.wav"));
        finalize_recording(b, 0).unwrap();
        let _ = fs::remove_dir_all(&dir);
    }
}
