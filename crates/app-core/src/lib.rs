//! app-core Kalam: mesin sesi operator kajian.
//!
//! Berfungsi nyata: daftar perangkat input, monitor level mic,
//! rekam WAV lokal (cabang wajib, tidak bergantung jaringan),
//! daftar rekaman, dan cabang siaran generik di modul broadcast
//! (tujuan Icecast dan RTMP bernama bebas dari operator, struktur
//! Shoutcast/SRT disiapkan). Satu sumber mic bercabang ke rekaman
//! dan semua tujuan lewat hub audio; cabang yang putus tidak
//! menjatuhkan rekaman lokal.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use audio_core::{level_of, CaptureHandle};
use recorder::WavWriter16;
use serde::Serialize;

pub mod broadcast;
pub mod editor;
use broadcast::{AudioChunk, AudioHub};

pub use audio_core::{list_input_devices, InputDeviceInfo};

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
        title: &str,
        speaker: &str,
    ) -> Result<RecordingStatus, String> {
        let (reply, rx) = channel();
        self.cmd
            .send(Command::StartRecording {
                dir: dir.to_path_buf(),
                custom_dir,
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
    /// difinalisasi dulu agar berkas WAV tetap valid.
    pub fn stop(mut self) {
        let _ = self.cmd.send(Command::Stop);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

struct ActiveRecording {
    writer: WavWriter16,
    path: PathBuf,
    file_name: String,
    title: String,
    speaker: String,
    started_unix: u64,
    started: Instant,
    channels: u16,
}

impl ActiveRecording {
    fn status(&self, dropped: u64) -> RecordingStatus {
        RecordingStatus {
            path: self.path.to_string_lossy().into_owned(),
            file_name: self.file_name.clone(),
            title: self.title.clone(),
            speaker: self.speaker.clone(),
            started_unix: self.started_unix,
            elapsed_seconds: self.started.elapsed().as_secs_f64(),
            size_bytes: 44 + self.writer.frames_written() * self.channels as u64 * 2,
            dropped_chunks: dropped,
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
                        if let Ok(mut s) = status.lock() {
                            s.error = Some(format!("gagal menulis rekaman: {e}"));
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
    title: &str,
    speaker: &str,
    sample_rate: u32,
    channels: u16,
) -> Result<ActiveRecording, String> {
    if custom_dir {
        // Folder pilihan operator tidak dibuat ulang diam-diam
        // bila hilang, dan rekaman tidak dialihkan ke folder lain.
        validate_recordings_dir(dir)?;
    } else {
        fs::create_dir_all(dir).map_err(|e| format!("folder rekaman tidak bisa dibuat: {e}"))?;
    }
    let stamp = chrono::Local::now().format("%Y-%m-%d_%H%M").to_string();
    let base = format!("{stamp}_{}", slugify(title));
    let mut path = dir.join(format!("{base}.wav"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{base}-{n}.wav"));
        n += 1;
    }
    let writer = WavWriter16::create(&path, sample_rate, channels)
        .map_err(|e| format!("berkas rekaman tidak bisa dibuat: {e}"))?;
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
    })
}

fn finalize_recording(rec: ActiveRecording, dropped: u64) -> Result<RecordingSummary, String> {
    let path = rec.path.clone();
    let file_name = rec.file_name.clone();
    let duration = rec.writer.duration_seconds();
    rec.writer
        .finalize()
        .map_err(|e| format!("rekaman gagal difinalisasi: {e}"))?;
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

/// Daftar rekaman WAV/MP3 di folder, terbaru dulu.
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
        if ext != "wav" && ext != "mp3" {
            continue;
        }
        let meta = entry.metadata().ok();
        let file_name = entry.file_name().to_string_lossy().into_owned();
        out.push(RecordingFile {
            title: title_from_file_name(&file_name),
            duration_seconds: if ext == "wav" {
                wav_duration_seconds(&path)
            } else {
                None
            },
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

        let list = list_recordings(&dir);
        assert_eq!(list.len(), 2);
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
        let err = start_recording_file(&hilang, true, "Kajian", "Ust. X", 48000, 1)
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
        let rec = start_recording_file(&bawaan, false, "Kajian", "Ust. X", 48000, 1).unwrap();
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
    fn berkas_rekaman_dari_judul_tidak_menimpa() {
        let dir = temp_dir("name");
        let a = start_recording_file(&dir, false, "Kajian Ahad", "Ust. X", 48000, 1).unwrap();
        let name_a = a.file_name.clone();
        finalize_recording(a, 0).unwrap();
        let b = start_recording_file(&dir, false, "Kajian Ahad", "Ust. X", 48000, 1).unwrap();
        assert_ne!(name_a, b.file_name);
        assert!(name_a.ends_with("_kajian-ahad.wav"));
        finalize_recording(b, 0).unwrap();
        let _ = fs::remove_dir_all(&dir);
    }
}
