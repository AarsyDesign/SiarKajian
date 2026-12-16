//! Editor rekaman Kalam: waveform asli dari berkas M4A, MP3,
//! FLAC, atau WAV, potong awal/akhir, fade masuk/keluar,
//! normalisasi puncak, ekspor WAV baru dan MP3 bertag lewat
//! FFmpeg pendamping. WAV dibaca langsung; format lain
//! didekode mengalir lewat FFmpeg pendamping.
//!
//! Berkas asli tidak pernah diubah atau ditimpa: hasil selalu
//! berkas baru di folder rekaman yang sama. Penanda bab dan
//! metadata judul/pemateri/tanggal tersimpan di berkas pendamping
//! `<nama>.kalam.json` di samping rekaman, jadi ikut terbawa saat
//! folder disalin. Semua pemrosesan mengalir per blok (streaming)
//! agar rekaman kajian berjam-jam tidak memenuhi memori.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use recorder::WavWriter16;
use serde::{Deserialize, Serialize};

use crate::broadcast::{find_ffmpeg, hidden_command};

/// Jumlah titik puncak waveform yang dikirim ke UI.
const PEAK_BUCKETS: usize = 1200;
/// Target normalisasi: puncak -1 dBFS, aman dari clipping MP3.
const NORMALIZE_TARGET: f32 = 0.891_251;
const MP3_BITRATE: &str = "128k";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChapterMark {
    pub seconds: f64,
    pub label: String,
}

/// Metadata pendamping rekaman (`<nama>.kalam.json`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RecordingMeta {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub speaker: String,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub chapters: Vec<ChapterMark>,
    /// Durasi terakhir yang diketahui mesin rekam saat sesi
    /// berjalan (ditulis berkala bersama penanda sesi), agar
    /// sesudah crash operator tahu kira-kira panjang rekaman
    /// parsialnya. 0 bila belum pernah dicatat.
    #[serde(default)]
    pub duration_seconds: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct EditorInfo {
    pub file_name: String,
    /// Label format berkas sumber: M4A, MP3, FLAC, atau WAV.
    pub kind: String,
    pub title: String,
    pub speaker: String,
    pub date: String,
    pub duration_seconds: f64,
    pub sample_rate: u32,
    pub channels: u16,
    /// Puncak absolut 0..1 per keranjang waktu, dari berkas asli.
    pub peaks: Vec<f32>,
    pub peak_dbfs: f64,
    pub chapters: Vec<ChapterMark>,
    pub ffmpeg_found: bool,
    /// Peringatan metadata pendamping (mis. berkas .kalam.json
    /// korup dan dicadangkan ke .bak), bila ada. UI wajib
    /// menampilkannya; metadata kosong tidak boleh terlihat
    /// seolah memang tidak pernah ada penanda.
    pub meta_warning: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EditRequest {
    pub file_name: String,
    pub start_seconds: f64,
    pub end_seconds: f64,
    #[serde(default)]
    pub fade_in_seconds: f64,
    #[serde(default)]
    pub fade_out_seconds: f64,
    #[serde(default)]
    pub normalize: bool,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub speaker: String,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub chapters: Vec<ChapterMark>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EditResult {
    pub file_name: String,
    pub path: String,
    pub kind: String,
    pub duration_seconds: f64,
    pub size_bytes: u64,
    /// Peringatan nonfatal yang tidak boleh ditelan, mis.
    /// metadata/penanda hasil gagal disimpan padahal audionya
    /// tersimpan. UI wajib menampilkannya.
    pub warning: Option<String>,
}

// ------------------------------------------------------------ WAV baca

struct WavInfo {
    sample_rate: u32,
    channels: u16,
    bits: u16,
    float: bool,
    data_offset: u64,
    data_bytes: u64,
}

impl WavInfo {
    fn frame_bytes(&self) -> u64 {
        self.channels as u64 * (self.bits as u64 / 8)
    }
    fn frames(&self) -> u64 {
        if self.frame_bytes() == 0 {
            0
        } else {
            self.data_bytes / self.frame_bytes()
        }
    }
}

fn parse_wav(path: &Path) -> Result<WavInfo, String> {
    let mut file = File::open(path).map_err(|e| format!("rekaman tidak bisa dibuka: {e}"))?;
    let total = file.metadata().map(|m| m.len()).unwrap_or(0);
    let mut head = [0u8; 12];
    file.read_exact(&mut head)
        .map_err(|_| "berkas bukan WAV yang valid".to_string())?;
    if &head[0..4] != b"RIFF" || &head[8..12] != b"WAVE" {
        return Err("berkas bukan WAV yang valid".to_string());
    }
    let mut fmt: Option<(u16, u16, u32, u16)> = None; // format, kanal, rate, bit
    let mut pos = 12u64;
    loop {
        if pos + 8 > total {
            break;
        }
        file.seek(SeekFrom::Start(pos))
            .map_err(|e| format!("gagal membaca WAV: {e}"))?;
        let mut chunk_head = [0u8; 8];
        file.read_exact(&mut chunk_head)
            .map_err(|_| "header WAV terpotong".to_string())?;
        let size = u32::from_le_bytes(chunk_head[4..8].try_into().unwrap()) as u64;
        let body = pos + 8;
        if &chunk_head[0..4] == b"fmt " {
            let take = size.min(40) as usize;
            let mut buf = vec![0u8; take];
            file.read_exact(&mut buf)
                .map_err(|_| "chunk fmt WAV terpotong".to_string())?;
            if take >= 16 {
                let mut format = u16::from_le_bytes(buf[0..2].try_into().unwrap());
                // WAVE_FORMAT_EXTENSIBLE: format asli di SubFormat.
                if format == 0xFFFE && take >= 26 {
                    format = u16::from_le_bytes(buf[24..26].try_into().unwrap());
                }
                fmt = Some((
                    format,
                    u16::from_le_bytes(buf[2..4].try_into().unwrap()),
                    u32::from_le_bytes(buf[4..8].try_into().unwrap()),
                    u16::from_le_bytes(buf[14..16].try_into().unwrap()),
                ));
            }
        } else if &chunk_head[0..4] == b"data" {
            let (format, channels, sample_rate, bits) =
                fmt.ok_or_else(|| "chunk fmt WAV tidak ditemukan".to_string())?;
            if channels == 0 || sample_rate == 0 {
                return Err("format WAV tidak valid (kanal/sample rate kosong)".to_string());
            }
            let float = match format {
                1 => false,
                3 => true,
                _ => {
                    return Err(format!(
                        "format WAV {format} belum didukung editor; rekaman Kalam PCM bisa diedit"
                    ))
                }
            };
            if !matches!(bits, 8 | 16 | 24 | 32) {
                return Err(format!("kedalaman bit WAV {bits} belum didukung editor"));
            }
            // Header belum difinalisasi menulis ukuran 0 atau
            // terlalu besar; pakai sisa berkas yang sebenarnya.
            let available = total.saturating_sub(body);
            let data_bytes = if size == 0 || size > available {
                available
            } else {
                size
            };
            return Ok(WavInfo {
                sample_rate,
                channels,
                bits,
                float,
                data_offset: body,
                data_bytes,
            });
        }
        pos = body + size + (size % 2);
    }
    Err("chunk data WAV tidak ditemukan".to_string())
}

/// Dekode satu sampel menjadi f32 -1..1.
fn decode_sample(bytes: &[u8], bits: u16, float: bool) -> f32 {
    match (bits, float) {
        (8, _) => (bytes[0] as f32 - 128.0) / 128.0,
        (16, _) => i16::from_le_bytes(bytes[0..2].try_into().unwrap()) as f32 / 32768.0,
        (24, _) => {
            let v = (bytes[0] as i32) | ((bytes[1] as i32) << 8) | ((bytes[2] as i32) << 16);
            let v = if v & 0x0080_0000 != 0 {
                v - 0x0100_0000
            } else {
                v
            };
            v as f32 / 8_388_608.0
        }
        (32, true) => f32::from_le_bytes(bytes[0..4].try_into().unwrap()).clamp(-1.0, 1.0),
        (32, false) => i32::from_le_bytes(bytes[0..4].try_into().unwrap()) as f32 / 2_147_483_648.0,
        _ => 0.0,
    }
}

/// Baca frame [start_frame, start_frame+count) per blok, panggil
/// `on_block(frame_index_awal_blok, sampel_interleaved)`.
fn stream_frames<F: FnMut(u64, &[f32]) -> Result<(), String>>(
    path: &Path,
    info: &WavInfo,
    start_frame: u64,
    count: u64,
    mut on_block: F,
) -> Result<(), String> {
    let frame_bytes = info.frame_bytes() as usize;
    let sample_bytes = (info.bits / 8) as usize;
    let mut file = File::open(path).map_err(|e| format!("rekaman tidak bisa dibuka: {e}"))?;
    file.seek(SeekFrom::Start(
        info.data_offset + start_frame * frame_bytes as u64,
    ))
    .map_err(|e| format!("gagal membaca rekaman: {e}"))?;
    const BLOCK_FRAMES: u64 = 8192;
    let mut done = 0u64;
    let mut raw = vec![0u8; BLOCK_FRAMES as usize * frame_bytes];
    while done < count {
        let want = BLOCK_FRAMES.min(count - done);
        let want_bytes = want as usize * frame_bytes;
        file.read_exact(&mut raw[..want_bytes])
            .map_err(|e| format!("gagal membaca rekaman: {e}"))?;
        let mut samples = Vec::with_capacity(want as usize * info.channels as usize);
        for s in raw[..want_bytes].chunks_exact(sample_bytes) {
            samples.push(decode_sample(s, info.bits, info.float));
        }
        on_block(start_frame + done, &samples)?;
        done += want;
    }
    Ok(())
}

// ------------------------------------------------------------ sumber semua format

/// Info sumber editor untuk semua format rekaman. WAV dibaca
/// langsung dari header; M4A/MP3/FLAC diprobe dan didekode
/// mengalir lewat FFmpeg pendamping.
struct SourceInfo {
    sample_rate: u32,
    channels: u16,
    frames: u64,
    wav: Option<WavInfo>,
}

impl SourceInfo {
    fn duration(&self) -> f64 {
        if self.sample_rate == 0 {
            0.0
        } else {
            self.frames as f64 / self.sample_rate as f64
        }
    }
}

fn open_source(path: &Path, ext: &str) -> Result<SourceInfo, String> {
    open_source_with(path, ext, find_ffmpeg())
}

fn open_source_with(path: &Path, ext: &str, ffmpeg: Option<PathBuf>) -> Result<SourceInfo, String> {
    if ext == "wav" {
        let info = parse_wav(path)?;
        return Ok(SourceInfo {
            sample_rate: info.sample_rate,
            channels: info.channels,
            frames: info.frames(),
            wav: Some(info),
        });
    }
    let label = ext.to_ascii_uppercase();
    let Some(ffmpeg) = ffmpeg else {
        return Err(format!(
            "Editor membutuhkan FFmpeg untuk membuka rekaman {label}. Pasang FFmpeg di Pengaturan, atau edit rekaman WAV yang jalan tanpa FFmpeg."
        ));
    };
    let (sample_rate, channels, duration) = probe_ffmpeg(&ffmpeg, path, &label)?;
    Ok(SourceInfo {
        sample_rate,
        channels,
        frames: (duration * sample_rate as f64).round() as u64,
        wav: None,
    })
}

/// Baca durasi, sample rate, dan kanal dari keluaran
/// `ffmpeg -i` (ffprobe tidak ikut dibundel).
fn probe_ffmpeg(ffmpeg: &Path, path: &Path, label: &str) -> Result<(u32, u16, f64), String> {
    let output = hidden_command(ffmpeg)
        .arg("-hide_banner")
        .arg("-nostdin")
        .arg("-i")
        .arg(path)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("FFmpeg gagal dijalankan: {e}"))?;
    let text = String::from_utf8_lossy(&output.stderr);
    let mut duration: Option<f64> = None;
    let mut sample_rate: Option<u32> = None;
    let mut channels: Option<u16> = None;
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("Duration:") {
            let stamp = rest.split(',').next().unwrap_or("").trim();
            let parts: Vec<&str> = stamp.split(':').collect();
            if parts.len() == 3 {
                let h: f64 = parts[0].parse().unwrap_or(0.0);
                let m: f64 = parts[1].parse().unwrap_or(0.0);
                let sec: f64 = parts[2].parse().unwrap_or(0.0);
                duration = Some(h * 3600.0 + m * 60.0 + sec);
            }
        }
        if line.contains("Audio:") {
            for field in line.split(',') {
                let field = field.trim();
                if let Some(hz) = field.strip_suffix(" Hz") {
                    sample_rate = hz.trim().parse().ok();
                } else {
                    channels = match field {
                        "mono" => Some(1),
                        "stereo" => Some(2),
                        "2.1" => Some(3),
                        "3.0" => Some(3),
                        "4.0" => Some(4),
                        "5.0" => Some(5),
                        "5.1" | "5.1(side)" => Some(6),
                        "7.1" => Some(8),
                        _ => channels,
                    };
                }
            }
        }
    }
    match (sample_rate, channels, duration) {
        (Some(rate), Some(ch), Some(dur)) if rate > 0 && ch > 0 && dur > 0.0 => Ok((rate, ch, dur)),
        _ => {
            let tail = text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .last()
                .unwrap_or("");
            if tail.is_empty() {
                Err(format!(
                    "rekaman {label} tidak terbaca sebagai audio yang valid"
                ))
            } else {
                Err(format!(
                    "rekaman {label} tidak terbaca sebagai audio yang valid: {tail}"
                ))
            }
        }
    }
}

/// Tampung ekor stderr FFmpeg di thread terpisah agar pipa
/// tidak pernah memblokir proses dan pesan galat aslinya bisa
/// dilaporkan ringkas, bukan ditelan.
fn spawn_stderr_tail(mut stderr: std::process::ChildStderr) -> Arc<Mutex<String>> {
    let tail = Arc::new(Mutex::new(String::new()));
    let sink = tail.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match stderr.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if let Ok(mut t) = sink.lock() {
                        t.push_str(&String::from_utf8_lossy(&buf[..n]));
                        if t.len() > 4000 {
                            let cut = t.len() - 4000;
                            t.drain(..cut);
                        }
                    }
                }
            }
        }
    });
    tail
}

/// Baris-baris terakhir stderr sebagai satu baris ringkas.
fn stderr_tail_summary(tail: &Arc<Mutex<String>>) -> String {
    // Beri thread penampung kesempatan menguras pipa sesudah
    // prosesnya mati sebelum membaca ekornya.
    std::thread::sleep(Duration::from_millis(20));
    let text = tail.lock().map(|t| t.clone()).unwrap_or_default();
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let start = lines.len().saturating_sub(3);
    lines[start..].join(" ")
}

/// Alirkan frame sumber format apa pun ke `on_block`, sama
/// seperti `stream_frames` untuk WAV.
///
/// FFmpeg yang mati di tengah dekode TIDAK dilaporkan sukses:
/// status proses dan ekor stderr diperiksa, dan EOF jauh
/// sebelum frame yang diminta adalah galat jujur. Kekurangan
/// kecil (di bawah satu detik, mis. pembulatan durasi probe
/// dan padding encoder AAC/MP3) ditoleransi karena frame
/// sebenarnya memang bisa sedikit lebih pendek dari probe.
fn stream_source<F: FnMut(u64, &[f32]) -> Result<(), String>>(
    path: &Path,
    info: &SourceInfo,
    start_frame: u64,
    count: u64,
    on_block: F,
) -> Result<(), String> {
    stream_source_with(path, info, start_frame, count, find_ffmpeg(), on_block)
}

fn stream_source_with<F: FnMut(u64, &[f32]) -> Result<(), String>>(
    path: &Path,
    info: &SourceInfo,
    start_frame: u64,
    count: u64,
    ffmpeg: Option<PathBuf>,
    mut on_block: F,
) -> Result<(), String> {
    if let Some(wav) = &info.wav {
        return stream_frames(path, wav, start_frame, count, on_block);
    }
    let ffmpeg = ffmpeg.ok_or_else(|| {
        "Editor membutuhkan FFmpeg untuk membuka rekaman ini. Pasang FFmpeg di Pengaturan."
            .to_string()
    })?;
    let start_seconds = start_frame as f64 / info.sample_rate.max(1) as f64;
    let mut child = hidden_command(&ffmpeg)
        .arg("-hide_banner")
        .arg("-loglevel")
        .arg("error")
        .arg("-nostdin")
        .arg("-ss")
        .arg(format!("{start_seconds:.3}"))
        .arg("-i")
        .arg(path)
        .arg("-vn")
        .arg("-f")
        .arg("s16le")
        .arg("-ac")
        .arg(info.channels.to_string())
        .arg("-ar")
        .arg(info.sample_rate.to_string())
        .arg("pipe:1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("FFmpeg gagal dijalankan: {e}"))?;
    let stderr_tail = child.stderr.take().map(spawn_stderr_tail);
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| "pipa FFmpeg editor tidak tersedia".to_string())?;
    let channels = info.channels.max(1) as usize;
    const BLOCK_FRAMES: u64 = 8192;
    let mut done = 0u64;
    let mut raw = vec![0u8; BLOCK_FRAMES as usize * channels * 2];
    let mut result: Result<(), String> = Ok(());
    while done < count {
        let want = BLOCK_FRAMES.min(count - done);
        let want_bytes = want as usize * channels * 2;
        let mut filled = 0usize;
        while filled < want_bytes {
            match stdout.read(&mut raw[filled..want_bytes]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(e) => {
                    result = Err(format!("gagal mendekode rekaman: {e}"));
                    break;
                }
            }
        }
        if result.is_err() {
            break;
        }
        let got_frames = (filled / (channels * 2)) as u64;
        if got_frames == 0 {
            break;
        }
        let samples: Vec<f32> = raw[..got_frames as usize * channels * 2]
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
            .collect();
        if let Err(e) = on_block(start_frame + done, &samples) {
            result = Err(e);
            break;
        }
        done += got_frames;
        if filled < want_bytes {
            break;
        }
    }
    drop(stdout);
    if result.is_err() {
        // Galat dari penerima blok / pipa: hentikan FFmpeg,
        // galat aslinya yang dilaporkan.
        let _ = child.kill();
        let _ = child.wait();
        return result;
    }
    if done >= count {
        // Semua frame yang diminta terbaca; FFmpeg dihentikan
        // sengaja, statusnya sesudah ini tidak relevan.
        let _ = child.kill();
        let _ = child.wait();
        return Ok(());
    }
    // EOF sebelum frame yang diminta habis: tunggu prosesnya
    // benar-benar selesai (terbatas) dan periksa statusnya.
    let deadline = Instant::now() + Duration::from_secs(5);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    break child.wait().ok();
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => break None,
        }
    };
    let tail = stderr_tail
        .as_ref()
        .map(stderr_tail_summary)
        .unwrap_or_default();
    let tail_suffix = if tail.is_empty() {
        String::new()
    } else {
        format!(": {tail}")
    };
    match status {
        Some(s) if s.success() => {
            let shortfall = count - done;
            let tolerance = info.sample_rate.max(1) as u64; // satu detik
            if shortfall > tolerance {
                Err(format!(
                    "dekode rekaman berhenti di tengah: hanya {done} dari {count} frame terbaca, berkas mungkin terpotong{tail_suffix}"
                ))
            } else {
                Ok(())
            }
        }
        Some(s) => Err(format!(
            "FFmpeg gagal mendekode rekaman di tengah jalan ({s}), hanya {done} dari {count} frame terbaca{tail_suffix}"
        )),
        None => Err(format!(
            "FFmpeg dekode rekaman tidak bisa dipastikan selesai, hanya {done} dari {count} frame terbaca{tail_suffix}"
        )),
    }
}

// ------------------------------------------------------------ nama aman

/// Hanya nama berkas rekaman polos (M4A/MP3/FLAC/WAV) di
/// folder rekaman yang boleh diedit; jalur dan nama
/// tersembunyi ditolak.
pub(crate) fn safe_recording_path(dir: &Path, file_name: &str) -> Result<PathBuf, String> {
    let name = file_name.trim();
    if name.is_empty()
        || name.contains(['/', '\\'])
        || name.starts_with('.')
        || Path::new(name).components().count() != 1
    {
        return Err("nama berkas rekaman tidak valid".to_string());
    }
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !crate::RECORDING_EXTENSIONS.contains(&ext.as_str()) {
        return Err("editor hanya membuka rekaman M4A, MP3, FLAC, atau WAV".to_string());
    }
    let path = dir.join(name);
    let (Ok(canon_dir), Ok(canon_path)) = (dir.canonicalize(), path.canonicalize()) else {
        return Err(format!("rekaman tidak ditemukan: {name}"));
    };
    if !canon_path.starts_with(&canon_dir) {
        return Err("rekaman di luar folder rekaman".to_string());
    }
    Ok(canon_path)
}

fn extension_of(file_name: &str) -> String {
    Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn sidecar_path(wav_path: &Path) -> PathBuf {
    let stem = wav_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    wav_path.with_file_name(format!("{stem}.kalam.json"))
}

/// Cadangkan berkas pendamping yang korup ke `<nama>.bak`
/// sebelum metadata kosong dipakai/ditimpa, agar penanda lama
/// tidak hilang diam-diam dan masih bisa diselamatkan manual.
/// Cadangan yang sudah ada tidak ditimpa.
fn preserve_corrupt_sidecar(sidecar: &Path) {
    let bak = sidecar.with_file_name(format!(
        "{}.bak",
        sidecar
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    ));
    if !bak.exists() {
        let _ = fs::copy(sidecar, &bak);
    }
}

/// Baca metadata pendamping dengan galat jujur: berkas tidak ada
/// berarti metadata kosong yang sah; berkas korup dicadangkan
/// ke `.bak` lalu dilaporkan sebagai galat, tidak ditelan
/// menjadi metadata kosong seolah penanda tidak pernah ada.
pub fn read_meta_checked(wav_path: &Path) -> Result<RecordingMeta, String> {
    let sidecar = sidecar_path(wav_path);
    match fs::read_to_string(&sidecar) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| {
            preserve_corrupt_sidecar(&sidecar);
            format!(
                "metadata pendamping {} korup dan sudah dicadangkan ke berkas .bak di sampingnya; penanda lama tidak dimuat ({e})",
                sidecar
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            )
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(RecordingMeta::default()),
        Err(e) => Err(format!("metadata pendamping tidak bisa dibaca: {e}")),
    }
}

/// Baca metadata pendamping; korup/tidak terbaca menjadi
/// metadata kosong (berkas korup tetap dicadangkan ke `.bak`).
/// Pemanggil yang bisa menampilkan peringatan sebaiknya memakai
/// `read_meta_checked`.
pub fn read_meta(wav_path: &Path) -> RecordingMeta {
    read_meta_checked(wav_path).unwrap_or_default()
}

/// Simpan metadata pendamping secara atomik: tulis berkas
/// sementara di folder yang sama, sync, lalu rename menimpa
/// yang lama. Crash di tengah simpan meninggalkan metadata
/// lama yang utuh, bukan JSON setengah jadi.
pub(crate) fn write_meta(wav_path: &Path, meta: &RecordingMeta) -> Result<(), String> {
    let text = serde_json::to_string_pretty(meta)
        .map_err(|e| format!("metadata rekaman gagal disusun: {e}"))?;
    let target = sidecar_path(wav_path);
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp = target.with_file_name(format!(
        "{}.tmp-{}-{}",
        target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        std::process::id(),
        COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let hasil = (|| -> std::io::Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, &target)
    })();
    if hasil.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    hasil.map_err(|e| format!("metadata rekaman gagal disimpan: {e}"))
}

fn clean_chapters(chapters: &[ChapterMark], duration: f64) -> Vec<ChapterMark> {
    let mut out: Vec<ChapterMark> = chapters
        .iter()
        .filter(|c| c.seconds.is_finite())
        .map(|c| ChapterMark {
            seconds: c.seconds.clamp(0.0, duration.max(0.0)),
            label: c.label.trim().to_string(),
        })
        .collect();
    out.sort_by(|a, b| a.seconds.partial_cmp(&b.seconds).unwrap());
    out
}

/// Judul dan tanggal bawaan dari nama berkas rekaman Kalam
/// `2026-12-15_2225_judul-kajian.wav`.
fn defaults_from_name(file_name: &str) -> (String, String) {
    let stem = file_name
        .rsplit_once('.')
        .map(|(s, _)| s)
        .unwrap_or(file_name);
    let mut date = String::new();
    let mut rest = stem;
    if let Some((head, tail)) = stem.split_once('_') {
        if head.len() == 10 && head.chars().filter(|c| *c == '-').count() == 2 {
            date = head.to_string();
            rest = tail.split_once('_').map(|(_, t)| t).unwrap_or(tail);
        }
    }
    let title = rest
        .split('-')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut cs = w.chars();
            match cs.next() {
                Some(first) => first.to_ascii_uppercase().to_string() + cs.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    (
        if title.is_empty() {
            stem.to_string()
        } else {
            title
        },
        date,
    )
}

// ------------------------------------------------------------ muat editor

pub fn load_editor(dir: &Path, file_name: &str) -> Result<EditorInfo, String> {
    load_editor_with(dir, file_name, find_ffmpeg())
}

fn load_editor_with(
    dir: &Path,
    file_name: &str,
    ffmpeg: Option<PathBuf>,
) -> Result<EditorInfo, String> {
    let path = safe_recording_path(dir, file_name)?;
    let ext = extension_of(file_name);
    let info = open_source_with(&path, &ext, ffmpeg)?;
    let frames = info.frames;
    if frames == 0 {
        return Err("rekaman kosong, tidak ada audio untuk diedit".to_string());
    }
    let buckets = PEAK_BUCKETS.min(frames as usize).max(1);
    let mut peaks = vec![0f32; buckets];
    let mut peak = 0f32;
    stream_source(&path, &info, 0, frames, |frame0, samples| {
        let channels = info.channels as usize;
        for (i, frame) in samples.chunks_exact(channels).enumerate() {
            let idx = ((frame0 + i as u64) as usize * buckets / frames as usize).min(buckets - 1);
            for &s in frame {
                let a = s.abs();
                if a > peaks[idx] {
                    peaks[idx] = a;
                }
                if a > peak {
                    peak = a;
                }
            }
        }
        Ok(())
    })?;
    let (meta, meta_warning) = match read_meta_checked(&path) {
        Ok(meta) => (meta, None),
        Err(e) => (RecordingMeta::default(), Some(e)),
    };
    let (default_title, default_date) = defaults_from_name(file_name);
    let duration = info.duration();
    Ok(EditorInfo {
        file_name: file_name.to_string(),
        kind: ext.to_ascii_uppercase(),
        title: if meta.title.trim().is_empty() {
            default_title
        } else {
            meta.title
        },
        speaker: meta.speaker,
        date: if meta.date.trim().is_empty() {
            default_date
        } else {
            meta.date
        },
        duration_seconds: duration,
        sample_rate: info.sample_rate,
        channels: info.channels,
        peaks,
        peak_dbfs: if peak > 0.0 {
            20.0 * (peak as f64).log10()
        } else {
            -60.0
        },
        chapters: clean_chapters(&meta.chapters, duration),
        ffmpeg_found: find_ffmpeg().is_some(),
        meta_warning,
    })
}

/// Simpan penanda bab + metadata bersama rekaman (berkas
/// pendamping), tanpa menyentuh audionya.
pub fn save_meta(dir: &Path, file_name: &str, meta: &RecordingMeta) -> Result<(), String> {
    let path = safe_recording_path(dir, file_name)?;
    let ext = extension_of(file_name);
    // Durasi untuk menjepit penanda; tanpa FFmpeg format
    // terkompresi memakai durasi header berkasnya.
    let duration = open_source(&path, &ext)
        .map(|info| info.duration())
        .ok()
        .or_else(|| crate::recording_duration_seconds(&path, &ext))
        .unwrap_or(0.0);
    let cleaned = RecordingMeta {
        title: meta.title.trim().to_string(),
        speaker: meta.speaker.trim().to_string(),
        date: meta.date.trim().to_string(),
        chapters: clean_chapters(&meta.chapters, duration),
        // Durasi sesi dari mesin rekam jangan dihapus simpan
        // penanda; nilai dari pemanggil menang bila terisi.
        duration_seconds: if meta.duration_seconds > 0.0 {
            meta.duration_seconds
        } else {
            read_meta(&path).duration_seconds
        },
    };
    write_meta(&path, &cleaned)
}

// ------------------------------------------------------------ proses potongan

struct Selection {
    start_frame: u64,
    frames: u64,
    fade_in_frames: u64,
    fade_out_frames: u64,
    gain: f32,
}

fn selection(path: &Path, info: &SourceInfo, req: &EditRequest) -> Result<Selection, String> {
    let duration = info.duration();
    if !req.start_seconds.is_finite() || !req.end_seconds.is_finite() {
        return Err("waktu potongan tidak valid".to_string());
    }
    let start = req.start_seconds.clamp(0.0, duration);
    let end = req.end_seconds.clamp(0.0, duration);
    if end - start < 0.1 {
        return Err("potongan terlalu pendek; pilih minimal 0,1 detik".to_string());
    }
    let rate = info.sample_rate as f64;
    let start_frame = (start * rate).round() as u64;
    let end_frame = ((end * rate).round() as u64).min(info.frames);
    let frames = end_frame.saturating_sub(start_frame);
    if frames == 0 {
        return Err("potongan kosong".to_string());
    }
    let fade_in = (req.fade_in_seconds.max(0.0) * rate).round() as u64;
    let fade_out = (req.fade_out_seconds.max(0.0) * rate).round() as u64;
    // Puncak potongan untuk normalisasi (lintasan baca pertama).
    let mut gain = 1.0f32;
    if req.normalize {
        let mut peak = 0f32;
        stream_source(path, info, start_frame, frames, |_, samples| {
            for &s in samples {
                peak = peak.max(s.abs());
            }
            Ok(())
        })?;
        if peak > 0.0 {
            gain = (NORMALIZE_TARGET / peak).min(16.0);
        }
    }
    Ok(Selection {
        start_frame,
        frames,
        fade_in_frames: fade_in.min(frames),
        fade_out_frames: fade_out.min(frames),
        gain,
    })
}

/// Tulis potongan terproses (potong + normalisasi + fade) ke WAV
/// 16-bit baru di `out_path`. Fade memakai kurva akar (equal
/// power) agar terdengar halus.
fn write_processed_wav(
    path: &Path,
    info: &SourceInfo,
    sel: &Selection,
    out_path: &Path,
) -> Result<u64, String> {
    let mut writer = WavWriter16::create(out_path, info.sample_rate, info.channels)
        .map_err(|e| format!("berkas hasil tidak bisa dibuat: {e}"))?;
    let channels = info.channels as usize;
    let total = sel.frames;
    let result = stream_source(
        path,
        info,
        sel.start_frame,
        sel.frames,
        |frame0, samples| {
            let mut out = Vec::with_capacity(samples.len());
            for (i, frame) in samples.chunks_exact(channels).enumerate() {
                let at = frame0 - sel.start_frame + i as u64;
                let mut factor = sel.gain;
                if sel.fade_in_frames > 0 && at < sel.fade_in_frames {
                    factor *= ((at as f32 + 1.0) / sel.fade_in_frames as f32).sqrt();
                }
                if sel.fade_out_frames > 0 && at >= total.saturating_sub(sel.fade_out_frames) {
                    let remain = total - at;
                    factor *= (remain as f32 / sel.fade_out_frames as f32).sqrt();
                }
                for &s in frame {
                    out.push(s * factor);
                }
            }
            writer
                .write_f32(&out)
                .map_err(|e| format!("gagal menulis hasil potongan: {e}"))?;
            Ok(())
        },
    );
    if let Err(e) = result {
        drop(writer);
        let _ = fs::remove_file(out_path);
        return Err(e);
    }
    let frames = writer.frames_written();
    if let Err(e) = writer.finalize() {
        // Hasil setengah jadi tidak boleh terlihat seperti
        // ekspor yang berhasil.
        let _ = fs::remove_file(out_path);
        return Err(format!("hasil potongan gagal difinalisasi: {e}"));
    }
    Ok(frames)
}

/// Nama hasil unik, tidak pernah menimpa berkas yang ada.
fn unique_output(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let mut candidate = dir.join(format!("{stem}-edit.{ext}"));
    let mut n = 2;
    while candidate.exists() {
        candidate = dir.join(format!("{stem}-edit-{n}.{ext}"));
        n += 1;
    }
    candidate
}

fn output_meta(req: &EditRequest, duration: f64) -> RecordingMeta {
    // Penanda di dalam potongan digeser mengikuti awal potongan.
    let chapters: Vec<ChapterMark> = req
        .chapters
        .iter()
        .filter(|c| c.seconds >= req.start_seconds && c.seconds <= req.end_seconds)
        .map(|c| ChapterMark {
            seconds: c.seconds - req.start_seconds,
            label: c.label.clone(),
        })
        .collect();
    RecordingMeta {
        title: req.title.trim().to_string(),
        speaker: req.speaker.trim().to_string(),
        date: req.date.trim().to_string(),
        chapters: clean_chapters(&chapters, duration),
        duration_seconds: duration,
    }
}

fn prepare(
    dir: &Path,
    req: &EditRequest,
) -> Result<(PathBuf, SourceInfo, Selection, Option<String>), String> {
    let path = safe_recording_path(dir, &req.file_name)?;
    let info = open_source(&path, &extension_of(&req.file_name))?;
    let sel = selection(&path, &info, req)?;
    // Metadata + penanda sumber ikut tersimpan bersama rekaman
    // asli. Gagal simpan tidak ditelan: ekspor audio tetap
    // jalan, tetapi peringatannya ikut di hasil ekspor.
    let warning = save_meta(
        dir,
        &req.file_name,
        &RecordingMeta {
            title: req.title.clone(),
            speaker: req.speaker.clone(),
            date: req.date.clone(),
            chapters: req.chapters.clone(),
            duration_seconds: 0.0,
        },
    )
    .err()
    .map(|e| format!("metadata/penanda rekaman asli gagal disimpan: {e}"));
    Ok((path, info, sel, warning))
}

/// Gabungkan peringatan ekspor menjadi satu pesan.
fn join_warnings(warnings: Vec<Option<String>>) -> Option<String> {
    let parts: Vec<String> = warnings.into_iter().flatten().collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" "))
    }
}

fn result_of(path: &Path, kind: &str, duration: f64, warning: Option<String>) -> EditResult {
    EditResult {
        file_name: path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
        path: path.to_string_lossy().into_owned(),
        kind: kind.to_string(),
        duration_seconds: duration,
        size_bytes: fs::metadata(path).map(|m| m.len()).unwrap_or(0),
        warning,
    }
}

/// Simpan potongan sebagai WAV baru; asli tidak ditimpa. Jalan
/// tanpa FFmpeg.
pub fn export_wav(dir: &Path, req: &EditRequest) -> Result<EditResult, String> {
    let (path, info, sel, warning) = prepare(dir, req)?;
    let stem = Path::new(&req.file_name)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "kajian".to_string());
    let out = unique_output(dir, &stem, "wav");
    let frames = write_processed_wav(&path, &info, &sel, &out)?;
    // Durasi jujur dari frame yang benar-benar tertulis, bukan
    // dari permintaan potongan.
    let duration = frames as f64 / info.sample_rate as f64;
    let meta_warning = write_meta(&out, &output_meta(req, duration))
        .err()
        .map(|e| format!("metadata/penanda hasil ekspor gagal disimpan: {e}"));
    Ok(result_of(
        &out,
        "WAV",
        duration,
        join_warnings(vec![warning, meta_warning]),
    ))
}

/// Ekspor potongan ke MP3 bertag judul/pemateri/tanggal memakai
/// FFmpeg pendamping. Tanpa FFmpeg: galat jujur yang mengarahkan
/// ke tombol Pasang FFmpeg; potong WAV dari sumber WAV tetap bisa.
pub fn export_mp3(dir: &Path, req: &EditRequest) -> Result<EditResult, String> {
    export_mp3_with(dir, req, find_ffmpeg())
}

fn export_mp3_with(
    dir: &Path,
    req: &EditRequest,
    ffmpeg: Option<PathBuf>,
) -> Result<EditResult, String> {
    let Some(ffmpeg) = ffmpeg else {
        return Err(
            "FFmpeg belum terpasang, ekspor MP3 belum bisa. Pasang sekali lewat tombol Pasang FFmpeg di Pengaturan, atau simpan potongan sebagai WAV dulu."
                .to_string(),
        );
    };
    let (path, info, sel, warning) = prepare(dir, req)?;
    let stem = Path::new(&req.file_name)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "kajian".to_string());

    // WAV terproses sementara di folder yang sama, dihapus sesudahnya.
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let temp = dir.join(format!(
        ".kalam-edit-sementara-{}-{}.wav",
        std::process::id(),
        COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let frames = match write_processed_wav(&path, &info, &sel, &temp) {
        Ok(frames) => frames,
        Err(e) => {
            let _ = fs::remove_file(&temp);
            return Err(e);
        }
    };
    // Durasi jujur dari frame yang benar-benar tertulis.
    let duration = frames as f64 / info.sample_rate as f64;
    let meta = output_meta(req, duration);

    let out = unique_output(dir, &stem, "mp3");
    let chapters_comment = meta
        .chapters
        .iter()
        .map(|c| {
            let s = c.seconds.max(0.0) as u64;
            format!(
                "{:02}:{:02}:{:02} {}",
                s / 3600,
                (s % 3600) / 60,
                s % 60,
                if c.label.is_empty() { "Bab" } else { &c.label }
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut cmd = hidden_command(&ffmpeg);
    cmd.arg("-hide_banner")
        .arg("-nostdin")
        .arg("-n")
        .arg("-i")
        .arg(&temp)
        .arg("-vn")
        .arg("-codec:a")
        .arg("libmp3lame")
        .arg("-b:a")
        .arg(MP3_BITRATE)
        .arg("-id3v2_version")
        .arg("3");
    if !meta.title.is_empty() {
        cmd.arg("-metadata").arg(format!("title={}", meta.title));
    }
    if !meta.speaker.is_empty() {
        cmd.arg("-metadata").arg(format!("artist={}", meta.speaker));
    }
    if !meta.date.is_empty() {
        cmd.arg("-metadata").arg(format!("date={}", meta.date));
    }
    if !chapters_comment.is_empty() {
        cmd.arg("-metadata")
            .arg(format!("comment=Penanda bab:\n{chapters_comment}"));
    }
    cmd.arg(&out).stdout(Stdio::null()).stderr(Stdio::piped());
    let output = cmd.output();
    let _ = fs::remove_file(&temp);
    let output = output.map_err(|e| format!("FFmpeg gagal dijalankan: {e}"))?;
    let out_size = fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
    if !output.status.success() || out_size == 0 {
        let _ = fs::remove_file(&out);
        let tail: String = String::from_utf8_lossy(&output.stderr)
            .lines()
            .rev()
            .take(4)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" ");
        return Err(if tail.is_empty() {
            format!(
                "ekspor MP3 gagal (FFmpeg berhenti dengan {}), hasil setengah jadi dihapus",
                output.status
            )
        } else {
            format!("ekspor MP3 gagal: {tail}")
        });
    }
    let meta_warning = write_meta(&out, &meta)
        .err()
        .map(|e| format!("metadata/penanda hasil ekspor gagal disimpan: {e}"));
    Ok(result_of(
        &out,
        "MP3",
        duration,
        join_warnings(vec![warning, meta_warning]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kalam-editor-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// WAV contoh 3 detik mono 48 kHz: detik 0 pelan 0,1,
    /// detik 1 keras 0,5, detik 2 pelan 0,1.
    fn sample_wav(dir: &Path) -> String {
        let name = "2026-12-15_2225_bersama-menahan-gejolak.wav".to_string();
        let mut w = WavWriter16::create(dir.join(&name), 48000, 1).unwrap();
        let mut samples = Vec::new();
        for sec in 0..3 {
            let amp = if sec == 1 { 0.5 } else { 0.1 };
            for i in 0..48000 {
                let t = i as f32 / 48000.0;
                samples.push(amp * (2.0 * std::f32::consts::PI * 440.0 * t).sin());
            }
        }
        w.write_f32(&samples).unwrap();
        w.finalize().unwrap();
        name
    }

    fn request(name: &str) -> EditRequest {
        EditRequest {
            file_name: name.to_string(),
            start_seconds: 0.5,
            end_seconds: 2.5,
            fade_in_seconds: 0.5,
            fade_out_seconds: 0.5,
            normalize: true,
            title: "Bersama Menahan Gejolak".to_string(),
            speaker: "Ust. Contoh".to_string(),
            date: "2026-12-15".to_string(),
            chapters: vec![
                ChapterMark {
                    seconds: 0.25,
                    label: "Di luar potongan".to_string(),
                },
                ChapterMark {
                    seconds: 1.0,
                    label: "Bab satu".to_string(),
                },
            ],
        }
    }

    #[test]
    fn waveform_asli_dan_metadata_bawaan() {
        let dir = temp_dir("wave");
        let name = sample_wav(&dir);
        let info = load_editor(&dir, &name).unwrap();
        assert!((info.duration_seconds - 3.0).abs() < 0.01);
        assert_eq!(info.sample_rate, 48000);
        assert_eq!(info.title, "Bersama Menahan Gejolak");
        assert_eq!(info.date, "2026-12-15");
        assert!(!info.peaks.is_empty());
        // Detik tengah lebih keras daripada tepi.
        let mid = info.peaks[info.peaks.len() / 2];
        let edge = info.peaks[0];
        assert!(mid > 0.45 && edge < 0.15, "mid={mid} edge={edge}");
        assert!(info.peak_dbfs < -5.0 && info.peak_dbfs > -7.0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn potong_fade_normalisasi_wav_baru_asli_utuh() {
        let dir = temp_dir("potong");
        let name = sample_wav(&dir);
        let original = fs::read(dir.join(&name)).unwrap();
        let result = export_wav(&dir, &request(&name)).unwrap();
        assert_eq!(result.kind, "WAV");
        assert!(result.file_name.ends_with("-edit.wav"));
        assert!((result.duration_seconds - 2.0).abs() < 0.01);
        // Asli tidak berubah satu byte pun.
        assert_eq!(fs::read(dir.join(&name)).unwrap(), original);
        // Hasil: ternormalisasi mendekati -1 dBFS, fade membuat
        // awal jauh lebih pelan daripada tengah.
        let info = load_editor(&dir, &result.file_name).unwrap();
        let mid = info.peaks[info.peaks.len() / 2];
        assert!(mid > 0.8, "mid={mid}");
        assert!(info.peaks[0] < mid * 0.4, "awal={}", info.peaks[0]);
        // Penanda di dalam potongan tergeser, yang di luar dibuang.
        assert_eq!(info.chapters.len(), 1);
        assert!((info.chapters[0].seconds - 0.5).abs() < 0.01);
        assert_eq!(info.speaker, "Ust. Contoh");
        // Ekspor kedua tidak menimpa hasil pertama.
        let again = export_wav(&dir, &request(&name)).unwrap();
        assert_ne!(again.file_name, result.file_name);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn penanda_tersimpan_bersama_rekaman() {
        let dir = temp_dir("penanda");
        let name = sample_wav(&dir);
        save_meta(
            &dir,
            &name,
            &RecordingMeta {
                title: "Judul".to_string(),
                speaker: "Pemateri".to_string(),
                date: "2026-12-15".to_string(),
                chapters: vec![
                    ChapterMark {
                        seconds: 2.0,
                        label: "Penutup".to_string(),
                    },
                    ChapterMark {
                        seconds: 0.5,
                        label: "Pembuka".to_string(),
                    },
                ],
                duration_seconds: 0.0,
            },
        )
        .unwrap();
        let info = load_editor(&dir, &name).unwrap();
        assert_eq!(info.chapters.len(), 2);
        assert_eq!(info.chapters[0].label, "Pembuka");
        assert_eq!(info.speaker, "Pemateri");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mp3_tanpa_ffmpeg_jujur_wav_tetap_jalan() {
        let dir = temp_dir("tanpa-ffmpeg");
        let name = sample_wav(&dir);
        let err = export_mp3_with(&dir, &request(&name), None).unwrap_err();
        assert!(err.contains("FFmpeg belum terpasang"), "{err}");
        assert!(err.contains("Pasang FFmpeg"), "{err}");
        assert!(export_wav(&dir, &request(&name)).is_ok());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ekspor_mp3_bertag_bila_ffmpeg_ada() {
        let Some(ffmpeg) = find_ffmpeg() else {
            return; // lingkungan uji tanpa FFmpeg: jalur jujur diuji di atas
        };
        let dir = temp_dir("mp3");
        let name = sample_wav(&dir);
        let result = export_mp3_with(&dir, &request(&name), Some(ffmpeg)).unwrap();
        assert_eq!(result.kind, "MP3");
        assert!(result.size_bytes > 10_000);
        let bytes = fs::read(dir.join(&result.file_name)).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("Bersama Menahan Gejolak"), "tag judul hilang");
        assert!(text.contains("Ust. Contoh"), "tag pemateri hilang");
        // Berkas sementara tidak tertinggal.
        assert!(fs::read_dir(&dir).unwrap().flatten().all(|e| !e
            .file_name()
            .to_string_lossy()
            .starts_with(".kalam-edit-sementara-")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn editor_membuka_semua_format_dan_ekspor_dari_m4a() {
        let Some(ffmpeg) = find_ffmpeg() else {
            return;
        };
        let dir = temp_dir("semua-format");
        let wav = sample_wav(&dir);
        // Buat M4A, MP3, FLAC dari WAV contoh memakai FFmpeg,
        // seperti hasil rekaman format masing-masing.
        for (ext, codec) in [
            ("m4a", vec!["-codec:a", "aac", "-b:a", "128k", "-f", "mp4"]),
            ("mp3", vec!["-codec:a", "libmp3lame", "-b:a", "128k"]),
            ("flac", vec!["-codec:a", "flac"]),
        ] {
            let out = dir.join(format!("2026-12-15_2225_kajian-format.{ext}"));
            let mut cmd = hidden_command(&ffmpeg);
            cmd.arg("-hide_banner")
                .arg("-loglevel")
                .arg("error")
                .arg("-nostdin")
                .arg("-n")
                .arg("-i")
                .arg(dir.join(&wav));
            for a in codec {
                cmd.arg(a);
            }
            let status = cmd.arg(&out).status().unwrap();
            assert!(status.success(), "buat {ext} gagal");
            let name = out.file_name().unwrap().to_string_lossy().into_owned();
            let info = load_editor(&dir, &name).unwrap();
            assert_eq!(info.kind, ext.to_ascii_uppercase());
            assert!(
                (info.duration_seconds - 3.0).abs() < 0.25,
                "{ext} durasi {}",
                info.duration_seconds
            );
            assert!(!info.peaks.is_empty());
            let mid = info.peaks[info.peaks.len() / 2];
            assert!(mid > 0.35, "{ext} waveform tengah {mid}");
            // Penanda tersimpan bersama rekaman format apa pun.
            save_meta(
                &dir,
                &name,
                &RecordingMeta {
                    title: "Kajian Format".to_string(),
                    speaker: "Ust. Contoh".to_string(),
                    date: "2026-12-15".to_string(),
                    chapters: vec![ChapterMark {
                        seconds: 1.0,
                        label: "Bab satu".to_string(),
                    }],
                    duration_seconds: 0.0,
                },
            )
            .unwrap();
            assert_eq!(load_editor(&dir, &name).unwrap().chapters.len(), 1);
        }
        // Ekspor potongan WAV dari sumber M4A, asli utuh.
        let m4a = "2026-12-15_2225_kajian-format.m4a";
        let original = fs::read(dir.join(m4a)).unwrap();
        let result = export_wav(&dir, &request(m4a)).unwrap();
        assert_eq!(result.kind, "WAV");
        assert!((result.duration_seconds - 2.0).abs() < 0.25);
        assert_eq!(fs::read(dir.join(m4a)).unwrap(), original);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn editor_m4a_tanpa_ffmpeg_jujur_wav_tetap_jalan() {
        let dir = temp_dir("m4a-tanpa-ffmpeg");
        let wav = sample_wav(&dir);
        fs::write(dir.join("kajian.m4a"), b"\0\0\0\x18ftypM4A ").unwrap();
        let err = load_editor_with(&dir, "kajian.m4a", None).unwrap_err();
        assert!(err.contains("membutuhkan FFmpeg"), "{err}");
        assert!(err.contains("M4A"), "{err}");
        assert!(load_editor_with(&dir, &wav, None).is_ok());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sidecar_korup_dicadangkan_bak_dan_dilaporkan() {
        let dir = temp_dir("sidecar-korup");
        let name = sample_wav(&dir);
        let sidecar = dir.join("2026-12-15_2225_bersama-menahan-gejolak.kalam.json");
        fs::write(&sidecar, "{ini bukan json").unwrap();
        // read_meta_checked jujur, berkas korup dicadangkan.
        let err = read_meta_checked(&dir.join(&name)).unwrap_err();
        assert!(err.contains("korup"), "{err}");
        assert!(err.contains(".bak"), "{err}");
        let bak = dir.join("2026-12-15_2225_bersama-menahan-gejolak.kalam.json.bak");
        assert_eq!(fs::read_to_string(&bak).unwrap(), "{ini bukan json");
        // Editor memuat dengan peringatan, bukan diam-diam kosong.
        let info = load_editor(&dir, &name).unwrap();
        assert!(info.meta_warning.is_some());
        assert_eq!(info.title, "Bersama Menahan Gejolak");
        // Simpan penanda baru jalan atomik dan cadangan lama utuh.
        save_meta(
            &dir,
            &name,
            &RecordingMeta {
                title: "Judul Baru".to_string(),
                speaker: String::new(),
                date: String::new(),
                chapters: Vec::new(),
                duration_seconds: 0.0,
            },
        )
        .unwrap();
        assert_eq!(read_meta(&dir.join(&name)).title, "Judul Baru");
        assert_eq!(fs::read_to_string(&bak).unwrap(), "{ini bukan json");
        // Tidak ada berkas sementara atomik yang tertinggal.
        assert!(fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .all(|e| !e.file_name().to_string_lossy().contains(".tmp-")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn gagal_simpan_metadata_ekspor_jadi_peringatan_bukan_ditelan() {
        let dir = temp_dir("meta-gagal");
        let name = sample_wav(&dir);
        // Sidecar hasil ekspor dibuat folder: rename atomik gagal.
        let stem = "2026-12-15_2225_bersama-menahan-gejolak";
        fs::create_dir(dir.join(format!("{stem}-edit.kalam.json"))).unwrap();
        let result = export_wav(&dir, &request(&name)).unwrap();
        assert!(result.size_bytes > 0, "audio hasil tetap tersimpan");
        let warning = result.warning.expect("peringatan metadata wajib ada");
        assert!(warning.contains("metadata"), "{warning}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    fn fake_ffmpeg(dir: &Path, name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[cfg(unix)]
    #[test]
    fn dekode_ffmpeg_mati_di_tengah_tidak_dilaporkan_sukses() {
        let dir = temp_dir("dekode-mati");
        let source = dir.join("kajian.m4a");
        fs::write(&source, b"pura-pura m4a").unwrap();
        // FFmpeg palsu: keluarkan 2 frame lalu mati dengan galat.
        let ffmpeg = fake_ffmpeg(
            &dir,
            "ffmpeg-palsu",
            "printf 'xxxx'; echo 'encoder meledak di tengah' >&2; exit 3",
        );
        let info = SourceInfo {
            sample_rate: 48000,
            channels: 1,
            frames: 48000,
            wav: None,
        };
        let mut got = 0u64;
        let err = stream_source_with(&source, &info, 0, 48000, Some(ffmpeg), |_, samples| {
            got += samples.len() as u64;
            Ok(())
        })
        .unwrap_err();
        assert_eq!(got, 2);
        assert!(err.contains("gagal mendekode"), "{err}");
        assert!(err.contains("encoder meledak"), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn ekspor_mp3_ffmpeg_gagal_hasil_dihapus_dan_jujur() {
        let dir = temp_dir("mp3-gagal");
        let name = sample_wav(&dir);
        let ffmpeg = fake_ffmpeg(
            &dir,
            "ffmpeg-palsu",
            "echo 'libmp3lame tidak ada' >&2; exit 2",
        );
        let err = export_mp3_with(&dir, &request(&name), Some(ffmpeg)).unwrap_err();
        assert!(err.contains("ekspor MP3 gagal"), "{err}");
        assert!(err.contains("libmp3lame tidak ada"), "{err}");
        // Tidak ada hasil setengah jadi maupun berkas sementara.
        let names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(names.iter().all(|n| !n.ends_with("-edit.mp3")), "{names:?}");
        assert!(
            names
                .iter()
                .all(|n| !n.starts_with(".kalam-edit-sementara-")),
            "{names:?}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn nama_berkas_jahat_dan_potongan_pendek_ditolak() {
        let dir = temp_dir("jahat");
        let name = sample_wav(&dir);
        assert!(load_editor(&dir, "../rahasia.wav").is_err());
        assert!(load_editor(&dir, "sub/berkas.wav").is_err());
        assert!(load_editor(&dir, "tidak-ada.wav").is_err());
        let mut req = request(&name);
        req.start_seconds = 1.0;
        req.end_seconds = 1.05;
        assert!(export_wav(&dir, &req).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
