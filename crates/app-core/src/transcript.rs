//! Transkrip catatan kajian Kalam: whisper.cpp + model
//! whisper-small-id (bahasa Indonesia) berjalan lokal di laptop
//! operator. Model (±264 MB) dan mesin whisper.cpp Windows
//! (±9 MB) TIDAK ikut installer; keduanya hanya diunduh atas
//! klik dan persetujuan operator saat fitur pertama ingin
//! dipakai, dengan kemajuan, tombol batal, dan verifikasi
//! SHA-256 terhadap checksum resmi sumbernya (Hugging Face
//! untuk model, GitHub Releases untuk mesin). Tanpa unduhan,
//! aplikasi tetap ringan dan panel menjelaskan jujur.
//!
//! Transkrip berjalan sebagai proses pendamping di latar:
//! rekaman dan siaran tidak terganggu, dan proses bisa
//! dibatalkan. Hasil catatan tersimpan di samping rekaman
//! sebagai `<nama>-catatan.md`, bab mengikuti penanda sesi,
//! dan bisa diekspor sebagai dokumen teks `.txt`.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::broadcast::{data_dir, find_ffmpeg, hidden_command};
use crate::editor::{read_meta, safe_recording_path, ChapterMark};

/// Model bahasa Indonesia fine-tune whisper-small, kuantisasi
/// q8_0 untuk whisper.cpp. Sumber resmi di Hugging Face.
pub const MODEL_FILE_NAME: &str = "ggml-small-id-q8_0.bin";
pub const MODEL_URL: &str =
    "https://huggingface.co/maleo-ai/whisper-small-id/resolve/main/ggml-small-id-q8_0.bin";
const MODEL_API_URL: &str =
    "https://huggingface.co/api/models/maleo-ai/whisper-small-id?blobs=true";
/// Perkiraan ukuran unduhan model untuk ditampilkan jujur
/// sebelum operator menyetujui (±264 MB).
pub const MODEL_APPROX_BYTES: u64 = 264_000_000;
/// Checksum dan ukuran resmi model yang terpin dari API
/// Hugging Face (dibaca 2026-12-16). Dipakai hanya bila API
/// tidak bisa dihubungi (mis. rate-limit IP bersama); unduhan
/// tetap diverifikasi penuh terhadap checksum ini, dan bila
/// API menjawab, checksum API yang dipakai.
const MODEL_PINNED_SHA256: &str =
    "4f976a9aeae18e30d2043887302fe35ba45e8f8cb0a9f9f727d56d32cdef33c9";
const MODEL_PINNED_BYTES: u64 = 264_464_624;

/// Mesin whisper.cpp resmi (build CPU Windows x64). Dipin ke
/// rilis build tertentu agar checksum-nya tetap; hanya diunduh
/// bersama model, tidak dibundel ke installer.
pub const ENGINE_ASSET_NAME: &str = "whisper-bin-x64.zip";
const ENGINE_API_URL: &str =
    "https://api.github.com/repos/ggml-org/whisper.cpp/releases/tags/b5454";
/// Perkiraan ukuran unduhan mesin (±9 MB).
pub const ENGINE_APPROX_BYTES: u64 = 9_000_000;
/// Checksum, ukuran, dan alamat resmi aset mesin rilis terpin
/// b5454 dari API GitHub (dibaca 2026-12-16), cadangan bila
/// API tidak bisa dihubungi; verifikasi tetap penuh.
const ENGINE_PINNED_SHA256: &str =
    "6ba69e3482d7826214f90a6a9c84ca07782aec1e1d0c6a7c30c994fd5d816ccb";
const ENGINE_PINNED_BYTES: u64 = 8_928_640;
const ENGINE_PINNED_URL: &str =
    "https://github.com/ggml-org/whisper.cpp/releases/download/b5454/whisper-bin-x64.zip";

fn transcript_dir() -> PathBuf {
    data_dir().join("transcript")
}

fn model_path_in(dir: &Path) -> PathBuf {
    dir.join(MODEL_FILE_NAME)
}

fn engine_exe_name() -> &'static str {
    if cfg!(windows) {
        "whisper-cli.exe"
    } else {
        "whisper-cli"
    }
}

/// Cari whisper-cli di bawah folder (kedalaman terbatas),
/// karena zip rilis menaruhnya di subfolder.
fn find_engine_in(dir: &Path, depth: usize) -> Option<PathBuf> {
    let direct = dir.join(engine_exe_name());
    if direct.is_file() {
        return Some(direct);
    }
    if depth == 0 {
        return None;
    }
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_engine_in(&path, depth - 1) {
                return Some(found);
            }
        }
    }
    None
}

/// Mesin yang sudah ada: unduhan Kalam, KALAM_WHISPER, samping
/// kalam.exe, lalu PATH. Tidak mengunduh apa pun.
pub fn find_engine() -> Option<PathBuf> {
    if let Some(found) = find_engine_in(&transcript_dir().join("whisper"), 3) {
        return Some(found);
    }
    if let Ok(path) = std::env::var("KALAM_WHISPER") {
        let path = PathBuf::from(path.trim());
        if path.is_file() {
            return Some(path);
        }
    }
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        let beside = dir.join(engine_exe_name());
        if beside.is_file() {
            return Some(beside);
        }
    }
    let probe = hidden_command(engine_exe_name())
        .arg("--help")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if matches!(probe, Ok(s) if s.success()) {
        return Some(PathBuf::from(engine_exe_name()));
    }
    None
}

#[derive(Debug, Clone, Serialize)]
pub struct TranscriptStatus {
    /// Model dan mesin keduanya siap; transkrip bisa jalan.
    pub ready: bool,
    pub model_present: bool,
    pub engine_present: bool,
    pub model_bytes: u64,
    /// Perkiraan total unduhan yang masih kurang, byte.
    pub download_approx_bytes: u64,
    pub detail: String,
}

pub fn transcript_status() -> TranscriptStatus {
    status_in(&transcript_dir(), find_engine())
}

fn status_in(dir: &Path, engine: Option<PathBuf>) -> TranscriptStatus {
    let model = model_path_in(dir);
    let model_bytes = fs::metadata(&model).map(|m| m.len()).unwrap_or(0);
    // Berkas model yang jauh lebih kecil dari seharusnya
    // dianggap belum ada (unduhan terputus tidak pernah
    // direname, jadi ini hanya pengaman tambahan).
    let model_present = model_bytes > MODEL_APPROX_BYTES / 2;
    let engine_present = engine.is_some();
    let mut download = 0u64;
    if !model_present {
        download += MODEL_APPROX_BYTES;
    }
    if !engine_present {
        download += ENGINE_APPROX_BYTES;
    }
    let ready = model_present && engine_present;
    TranscriptStatus {
        ready,
        model_present,
        engine_present,
        model_bytes,
        download_approx_bytes: download,
        detail: if ready {
            "Model siap. Model bahasa Indonesia tersimpan di laptop ini dan bekerja tanpa internet."
                .to_string()
        } else {
            "Model belum terpasang. Aplikasi tetap ringan; pasang hanya bila ingin membuat catatan kajian."
                .to_string()
        },
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct DownloadProgress {
    /// "model" | "engine" | "verify" | "done"
    pub stage: String,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
}

fn http_agent(timeout_secs: u64) -> ureq::Agent {
    // Verifikasi sertifikat memakai trust store sistem operasi
    // (Windows Certificate Store di laptop operator), bukan
    // hanya root webpki bawaan: jaringan pondok/kantor dengan
    // proxy TLS resmi tetap bisa memasang model, dan
    // verifikasinya tetap penuh.
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(timeout_secs)))
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .user_agent("Kalam/0.3 (+https://github.com/AarsyDesign/kalam)")
        .build()
        .into()
}

fn fetch_json(url: &str) -> Result<serde_json::Value, String> {
    let agent = http_agent(30);
    let mut response = agent
        .get(url)
        .header("Accept", "application/json")
        .call()
        .map_err(|e| format!("sumber pemasangan model tidak bisa dihubungi: {e}"))?;
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("jawaban sumber pemasangan model gagal dibaca: {e}"))?;
    serde_json::from_str(&text)
        .map_err(|e| format!("jawaban sumber pemasangan model tidak valid: {e}"))
}

/// Checksum SHA-256 dan ukuran resmi berkas model dari API
/// Hugging Face. API `?blobs=true` menaruh SHA-256 isi berkas
/// LFS di `lfs.sha256` (bukan `lfs.oid` seperti pointer LFS
/// mentah); keduanya diterima agar perubahan bentuk jawaban
/// tidak mematikan pemasangan model.
fn model_checksum(json: &serde_json::Value) -> Option<(String, u64)> {
    for sibling in json.get("siblings")?.as_array()? {
        if sibling.get("rfilename").and_then(|v| v.as_str()) != Some(MODEL_FILE_NAME) {
            continue;
        }
        let Some(lfs) = sibling.get("lfs") else {
            continue;
        };
        let Some(sha) = lfs
            .get("sha256")
            .or_else(|| lfs.get("oid"))
            .and_then(|v| v.as_str())
            .map(|v| v.to_ascii_lowercase())
        else {
            continue;
        };
        let Some(size) = lfs
            .get("size")
            .or_else(|| sibling.get("size"))
            .and_then(|v| v.as_u64())
        else {
            continue;
        };
        if sha.len() == 64 && sha.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some((sha, size));
        }
    }
    None
}

/// Checksum SHA-256, ukuran, dan alamat resmi aset mesin dari
/// API GitHub Releases.
fn engine_checksum(json: &serde_json::Value) -> Option<(String, u64, String)> {
    for asset in json.get("assets")?.as_array()? {
        if asset.get("name").and_then(|v| v.as_str()) != Some(ENGINE_ASSET_NAME) {
            continue;
        }
        let Some(sha) = asset
            .get("digest")
            .and_then(|v| v.as_str())
            .and_then(|v| v.strip_prefix("sha256:"))
            .map(|v| v.to_ascii_lowercase())
        else {
            continue;
        };
        let Some(size) = asset.get("size").and_then(|v| v.as_u64()) else {
            continue;
        };
        let Some(url) = asset
            .get("browser_download_url")
            .and_then(|v| v.as_str())
            .map(|v| v.to_string())
        else {
            continue;
        };
        if sha.len() == 64 && sha.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some((sha, size, url));
        }
    }
    None
}

/// Unduh satu berkas ke `<tujuan>.part`, hitung SHA-256 sambil
/// jalan, verifikasi, baru rename. Batal atau checksum tidak
/// cocok menghapus berkas sebagian; tidak ada keadaan setengah
/// jadi yang dianggap siap.
fn download_verified<F: FnMut(DownloadProgress)>(
    stage: &str,
    url: &str,
    dest: &Path,
    expected_sha256: &str,
    expected_bytes: u64,
    cancel: &AtomicBool,
    on_progress: &mut F,
) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("folder transkrip tidak bisa dibuat: {e}"))?;
    }
    let part = dest.with_extension("part");
    let _ = fs::remove_file(&part);
    let agent = http_agent(3600);
    let mut response = agent
        .get(url)
        .call()
        .map_err(|e| format!("unduhan gagal dimulai: {e}"))?;
    let total = response
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .or(Some(expected_bytes));
    let mut reader = response.body_mut().as_reader();
    let mut file =
        File::create(&part).map_err(|e| format!("berkas unduhan tidak bisa dibuat: {e}"))?;
    let mut hasher = Sha256::new();
    let mut downloaded = 0u64;
    let mut buf = vec![0u8; 256 * 1024];
    let result = (|| -> Result<(), String> {
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err("Pemasangan model dibatalkan.".to_string());
            }
            let n = reader
                .read(&mut buf)
                .map_err(|e| format!("unduhan terputus: {e}"))?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n])
                .map_err(|e| format!("berkas unduhan gagal ditulis: {e}"))?;
            hasher.update(&buf[..n]);
            downloaded += n as u64;
            on_progress(DownloadProgress {
                stage: stage.to_string(),
                downloaded_bytes: downloaded,
                total_bytes: total,
            });
        }
        file.flush()
            .map_err(|e| format!("berkas unduhan gagal ditulis: {e}"))?;
        Ok(())
    })();
    drop(file);
    if let Err(e) = result {
        let _ = fs::remove_file(&part);
        return Err(e);
    }
    on_progress(DownloadProgress {
        stage: "verify".to_string(),
        downloaded_bytes: downloaded,
        total_bytes: total,
    });
    let actual = format!("{:x}", hasher.finalize());
    if actual != expected_sha256 {
        let _ = fs::remove_file(&part);
        return Err(
            "Checksum berkas pemasangan tidak cocok dengan sumber resmi, berkas dibuang. Coba pasang lagi."
                .to_string(),
        );
    }
    if downloaded != expected_bytes {
        let _ = fs::remove_file(&part);
        return Err(
            "Ukuran berkas pemasangan tidak cocok dengan sumber resmi, berkas dibuang. Coba pasang lagi."
                .to_string(),
        );
    }
    fs::rename(&part, dest).map_err(|e| format!("berkas unduhan gagal disimpan: {e}"))?;
    Ok(())
}

/// Ekstrak zip mesin dengan tar bawaan sistem (Windows 10+
/// menyertakan bsdtar), lalu pastikan whisper-cli ada.
fn extract_engine(zip_path: &Path, dest_dir: &Path) -> Result<(), String> {
    let staging = dest_dir.with_extension("extracting");
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging)
        .map_err(|e| format!("folder mesin transkrip tidak bisa dibuat: {e}"))?;
    let status = hidden_command("tar")
        .arg("-xf")
        .arg(zip_path)
        .arg("-C")
        .arg(&staging)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("pengekstrak bawaan sistem tidak bisa dijalankan: {e}"))?;
    if !status.success() || find_engine_in(&staging, 3).is_none() {
        let _ = fs::remove_dir_all(&staging);
        return Err("Paket mesin transkrip gagal dibuka. Coba pasang lagi.".to_string());
    }
    let _ = fs::remove_dir_all(dest_dir);
    fs::rename(&staging, dest_dir).map_err(|e| format!("mesin transkrip gagal disimpan: {e}"))?;
    Ok(())
}

/// Unduh yang masih kurang (model dan/atau mesin) atas
/// persetujuan operator di UI. Yang sudah ada tidak diunduh
/// ulang. Bisa dibatalkan lewat bendera `cancel`.
pub fn download_transcript_pack<F: FnMut(DownloadProgress)>(
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<TranscriptStatus, String> {
    let dir = transcript_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("folder transkrip tidak bisa dibuat: {e}"))?;
    let status = transcript_status();
    if !status.model_present {
        let (sha, size) = fetch_json(MODEL_API_URL)
            .ok()
            .and_then(|json| model_checksum(&json))
            .unwrap_or_else(|| (MODEL_PINNED_SHA256.to_string(), MODEL_PINNED_BYTES));
        download_verified(
            "model",
            MODEL_URL,
            &model_path_in(&dir),
            &sha,
            size,
            cancel,
            &mut on_progress,
        )?;
    }
    if find_engine().is_none() {
        if !cfg!(windows) {
            return Err(
                "Unduhan mesin transkrip satu klik hanya untuk Windows. Pasang whisper-cli manual lalu atur KALAM_WHISPER."
                    .to_string(),
            );
        }
        let (sha, size, url) = fetch_json(ENGINE_API_URL)
            .ok()
            .and_then(|json| engine_checksum(&json))
            .unwrap_or_else(|| {
                (
                    ENGINE_PINNED_SHA256.to_string(),
                    ENGINE_PINNED_BYTES,
                    ENGINE_PINNED_URL.to_string(),
                )
            });
        let zip_path = dir.join(ENGINE_ASSET_NAME);
        download_verified(
            "engine",
            &url,
            &zip_path,
            &sha,
            size,
            cancel,
            &mut on_progress,
        )?;
        let extracted = extract_engine(&zip_path, &dir.join("whisper"));
        let _ = fs::remove_file(&zip_path);
        extracted?;
    }
    on_progress(DownloadProgress {
        stage: "done".to_string(),
        downloaded_bytes: 0,
        total_bytes: None,
    });
    Ok(transcript_status())
}

/// Hapus model transkripsi untuk mengembalikan ruang. Catatan
/// yang sudah dibuat tidak ikut terhapus.
pub fn remove_transcript_pack() -> Result<TranscriptStatus, String> {
    let dir = transcript_dir();
    let _ = fs::remove_file(model_path_in(&dir));
    let _ = fs::remove_dir_all(dir.join("whisper"));
    Ok(transcript_status())
}

// ------------------------------------------------------------ catatan

#[derive(Debug, Clone, Serialize)]
pub struct NoteView {
    pub file_name: String,
    pub note_file_name: Option<String>,
    pub text: String,
}

fn note_path(recording_path: &Path) -> PathBuf {
    let stem = recording_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    recording_path.with_file_name(format!("{stem}-catatan.md"))
}

fn txt_path(recording_path: &Path) -> PathBuf {
    let stem = recording_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    recording_path.with_file_name(format!("{stem}-catatan.txt"))
}

pub fn load_note(dir: &Path, file_name: &str) -> Result<NoteView, String> {
    let path = safe_recording_path(dir, file_name)?;
    let note = note_path(&path);
    let text = fs::read_to_string(&note).unwrap_or_default();
    Ok(NoteView {
        file_name: file_name.to_string(),
        note_file_name: if text.is_empty() {
            None
        } else {
            note.file_name().map(|n| n.to_string_lossy().into_owned())
        },
        text,
    })
}

pub fn save_note(dir: &Path, file_name: &str, text: &str) -> Result<NoteView, String> {
    let path = safe_recording_path(dir, file_name)?;
    let note = note_path(&path);
    fs::write(&note, text).map_err(|e| format!("catatan gagal disimpan: {e}"))?;
    Ok(NoteView {
        file_name: file_name.to_string(),
        note_file_name: note.file_name().map(|n| n.to_string_lossy().into_owned()),
        text: text.to_string(),
    })
}

/// Ekspor catatan teredit sebagai dokumen teks polos di
/// samping rekaman. Markdown catatan juga diperbarui.
pub fn export_note_txt(dir: &Path, file_name: &str, text: &str) -> Result<NoteView, String> {
    let path = safe_recording_path(dir, file_name)?;
    save_note(dir, file_name, text)?;
    let plain = markdown_to_plain(text);
    let txt = txt_path(&path);
    fs::write(&txt, &plain).map_err(|e| format!("dokumen teks gagal disimpan: {e}"))?;
    Ok(NoteView {
        file_name: file_name.to_string(),
        note_file_name: txt.file_name().map(|n| n.to_string_lossy().into_owned()),
        text: text.to_string(),
    })
}

fn markdown_to_plain(text: &str) -> String {
    text.lines()
        .map(|line| {
            let line = line.trim_end();
            if let Some(rest) = line.strip_prefix("# ") {
                rest.to_uppercase()
            } else if let Some(rest) = line.strip_prefix("## ") {
                rest.to_string()
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// ------------------------------------------------------------ transkrip

#[derive(Debug, Clone, Serialize)]
pub struct TranscriptProgress {
    /// "convert" | "transcribe"
    pub stage: String,
    pub percent: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TranscriptResult {
    pub file_name: String,
    pub note_file_name: String,
    pub text: String,
    pub segments: usize,
    pub chapters: usize,
}

#[derive(Debug, Clone)]
struct Segment {
    start_seconds: f64,
    end_seconds: f64,
    text: String,
}

fn parse_whisper_json(text: &str) -> Result<Vec<Segment>, String> {
    let json: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("hasil transkrip tidak terbaca: {e}"))?;
    let items = json
        .get("transcription")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "hasil transkrip kosong".to_string())?;
    let mut out = Vec::new();
    for item in items {
        let offsets = item.get("offsets");
        let from = offsets
            .and_then(|o| o.get("from"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0)
            / 1000.0;
        let to = offsets
            .and_then(|o| o.get("to"))
            .and_then(|v| v.as_f64())
            .unwrap_or(from * 1000.0)
            / 1000.0;
        let text = item
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if !text.is_empty() {
            out.push(Segment {
                start_seconds: from,
                end_seconds: to.max(from),
                text,
            });
        }
    }
    Ok(out)
}

fn capitalize_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

fn fmt_timestamp(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    format!(
        "{:02}:{:02}:{:02}",
        total / 3600,
        (total / 60) % 60,
        total % 60
    )
}

/// Susun catatan Markdown: judul, pemateri, tanggal, lalu bab
/// mengikuti penanda sesi. Segmen digabung jadi paragraf;
/// huruf awal paragraf dikapitalkan karena keluaran model
/// huruf kecil tanpa tanda baca. Istilah Arab dibiarkan apa
/// adanya untuk diperiksa operator.
fn build_note(
    title: &str,
    speaker: &str,
    date: &str,
    chapters: &[ChapterMark],
    segments: &[Segment],
) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "# {}\n\n",
        if title.trim().is_empty() {
            "Catatan Kajian"
        } else {
            title.trim()
        }
    ));
    if !speaker.trim().is_empty() {
        out.push_str(&format!("Pemateri: {}\n", speaker.trim()));
    }
    if !date.trim().is_empty() {
        out.push_str(&format!("Tanggal: {}\n", date.trim()));
    }
    if !speaker.trim().is_empty() || !date.trim().is_empty() {
        out.push('\n');
    }
    out.push_str("Catatan ini dibuat otomatis dari rekaman oleh Kalam, periksa kembali istilah dan kutipan sebelum dibagikan.\n");

    let mut marks: Vec<ChapterMark> = chapters
        .iter()
        .filter(|c| c.seconds.is_finite() && c.seconds >= 0.0)
        .cloned()
        .collect();
    marks.sort_by(|a, b| a.seconds.partial_cmp(&b.seconds).unwrap());
    // Bab pertama selalu mulai dari awal rekaman.
    if marks.first().map(|c| c.seconds > 1.0).unwrap_or(true) {
        marks.insert(
            0,
            ChapterMark {
                seconds: 0.0,
                label: "Pembuka".to_string(),
            },
        );
    }

    for (idx, mark) in marks.iter().enumerate() {
        let end = marks.get(idx + 1).map(|c| c.seconds).unwrap_or(f64::MAX);
        let label = if mark.label.trim().is_empty() {
            format!("Bab {}", idx + 1)
        } else {
            mark.label.trim().to_string()
        };
        out.push_str(&format!(
            "\n## {} · {}\n\n",
            label,
            fmt_timestamp(mark.seconds)
        ));
        let in_chapter: Vec<&Segment> = segments
            .iter()
            .filter(|s| s.start_seconds >= mark.seconds && s.start_seconds < end)
            .collect();
        if in_chapter.is_empty() {
            out.push_str("_(tidak ada ucapan terbaca pada bagian ini)_\n");
            continue;
        }
        let mut paragraph = String::new();
        let mut prev_end: Option<f64> = None;
        for seg in in_chapter {
            let gap = prev_end.map(|p| seg.start_seconds - p).unwrap_or(0.0);
            if !paragraph.is_empty() && (gap > 2.5 || paragraph.len() > 650) {
                out.push_str(&capitalize_first(paragraph.trim()));
                out.push_str("\n\n");
                paragraph.clear();
            }
            if !paragraph.is_empty() {
                paragraph.push(' ');
            }
            paragraph.push_str(seg.text.trim());
            prev_end = Some(seg.end_seconds);
        }
        if !paragraph.trim().is_empty() {
            out.push_str(&capitalize_first(paragraph.trim()));
            out.push('\n');
        }
    }
    out
}

fn temp_work_dir() -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    transcript_dir().join(format!("kerja-{}-{stamp}", std::process::id()))
}

/// Transkrip satu rekaman arsip (M4A/MP3/FLAC/WAV) menjadi
/// catatan di samping rekaman. Berjalan di thread pemanggil
/// (Tauri menjalankannya di latar); bisa dibatalkan, dan tidak
/// menyentuh rekaman/siaran yang sedang berjalan.
pub fn transcribe_recording<F: FnMut(TranscriptProgress)>(
    dir: &Path,
    file_name: &str,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<TranscriptResult, String> {
    let path = safe_recording_path(dir, file_name)?;
    let status = transcript_status();
    if !status.ready {
        return Err(
            "Model belum terpasang. Pasang dulu di panel Transkrip bila ingin memakainya."
                .to_string(),
        );
    }
    let engine = find_engine().ok_or_else(|| "Mesin transkrip tidak ditemukan.".to_string())?;
    let ffmpeg = find_ffmpeg().ok_or_else(|| {
        "FFmpeg pendamping tidak ditemukan; transkrip membutuhkannya untuk membaca rekaman."
            .to_string()
    })?;
    let work = temp_work_dir();
    fs::create_dir_all(&work).map_err(|e| format!("folder kerja transkrip gagal dibuat: {e}"))?;
    let result = transcribe_inner(
        &path,
        file_name,
        &engine,
        &ffmpeg,
        &work,
        cancel,
        &mut on_progress,
    );
    let _ = fs::remove_dir_all(&work);
    result
}

fn transcribe_inner<F: FnMut(TranscriptProgress)>(
    path: &Path,
    file_name: &str,
    engine: &Path,
    ffmpeg: &Path,
    work: &Path,
    cancel: &AtomicBool,
    on_progress: &mut F,
) -> Result<TranscriptResult, String> {
    on_progress(TranscriptProgress {
        stage: "convert".to_string(),
        percent: None,
    });
    let wav = work.join("audio-16k.wav");
    let convert = hidden_command(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(path)
        .args(["-vn", "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le"])
        .arg(&wav)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("FFmpeg gagal dijalankan: {e}"))?;
    if cancel.load(Ordering::SeqCst) {
        return Err("Transkrip dibatalkan.".to_string());
    }
    if !convert.status.success() {
        return Err(format!(
            "Rekaman gagal dibaca untuk transkrip: {}",
            String::from_utf8_lossy(&convert.stderr).trim()
        ));
    }

    on_progress(TranscriptProgress {
        stage: "transcribe".to_string(),
        percent: Some(0),
    });
    let out_prefix = work.join("hasil");
    let mut child = hidden_command(engine)
        .arg("-m")
        .arg(model_path_in(&transcript_dir()))
        .args(["-l", "id", "-t", "4", "-pp", "-oj", "-of"])
        .arg(&out_prefix)
        .arg("-f")
        .arg(&wav)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("mesin transkrip gagal dijalankan: {e}"))?;
    // Kemajuan whisper.cpp tampil di stderr sebagai persen.
    let mut stderr = child.stderr.take();
    let (tx, rx) = std::sync::mpsc::channel::<u32>();
    let reader = std::thread::spawn(move || {
        if let Some(pipe) = stderr.as_mut() {
            let mut buf = [0u8; 4096];
            let mut pending = String::new();
            loop {
                match pipe.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        pending.push_str(&String::from_utf8_lossy(&buf[..n]));
                        while let Some(pos) = pending.find(['\n', '\r']) {
                            let line: String = pending.drain(..=pos).collect();
                            if let Some(pct) = parse_progress_percent(&line) {
                                let _ = tx.send(pct);
                            }
                        }
                    }
                }
            }
        }
    });
    let exit = loop {
        while let Ok(pct) = rx.try_recv() {
            on_progress(TranscriptProgress {
                stage: "transcribe".to_string(),
                percent: Some(pct.min(100)),
            });
        }
        if cancel.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = reader.join();
            return Err("Transkrip dibatalkan.".to_string());
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(200)),
            Err(e) => return Err(format!("mesin transkrip gagal dipantau: {e}")),
        }
    };
    let _ = reader.join();
    if !exit.success() {
        return Err(
            "Mesin transkrip berhenti dengan galat. Rekaman asli tidak berubah.".to_string(),
        );
    }
    let json_text = fs::read_to_string(work.join("hasil.json"))
        .map_err(|e| format!("hasil transkrip gagal dibaca: {e}"))?;
    let segments = parse_whisper_json(&json_text)?;
    if segments.is_empty() {
        return Err("Tidak ada ucapan yang terbaca dari rekaman ini.".to_string());
    }
    let meta = read_meta(path);
    let text = build_note(
        &meta.title,
        &meta.speaker,
        &meta.date,
        &meta.chapters,
        &segments,
    );
    let note = note_path(path);
    fs::write(&note, &text).map_err(|e| format!("catatan gagal disimpan: {e}"))?;
    on_progress(TranscriptProgress {
        stage: "transcribe".to_string(),
        percent: Some(100),
    });
    Ok(TranscriptResult {
        file_name: file_name.to_string(),
        note_file_name: note
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        text,
        segments: segments.len(),
        chapters: meta.chapters.len(),
    })
}

fn parse_progress_percent(line: &str) -> Option<u32> {
    // whisper.cpp: "whisper_print_progress_callback: progress =  42%"
    let tail = line.rsplit('=').next()?.trim().strip_suffix('%')?.trim();
    tail.parse::<u32>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_model_dibaca_dari_api() {
        // Bentuk jawaban asli API Hugging Face ?blobs=true:
        // SHA-256 ada di lfs.sha256, bukan lfs.oid.
        let json = serde_json::json!({
            "siblings": [
                {"rfilename": "README.md", "size": 3581u64},
                {"rfilename": MODEL_FILE_NAME, "size": 264_464_624u64,
                 "lfs": {"sha256": "4f976a9aeae18e30d2043887302fe35ba45e8f8cb0a9f9f727d56d32cdef33c9",
                         "size": 264_464_624u64, "pointerSize": 134u64}}
            ]
        });
        let (sha, size) = model_checksum(&json).unwrap();
        assert_eq!(
            sha,
            "4f976a9aeae18e30d2043887302fe35ba45e8f8cb0a9f9f727d56d32cdef33c9"
        );
        assert_eq!(size, 264_464_624);
        // Bentuk lama lfs.oid tetap diterima.
        let lama = serde_json::json!({
            "siblings": [
                {"rfilename": MODEL_FILE_NAME, "lfs": {"oid": "A".repeat(64), "size": 264_000_000u64}}
            ]
        });
        let (sha, size) = model_checksum(&lama).unwrap();
        assert_eq!(sha, "a".repeat(64));
        assert_eq!(size, 264_000_000);
        assert!(model_checksum(&serde_json::json!({"siblings": []})).is_none());
    }

    #[test]
    fn checksum_mesin_dibaca_dari_api() {
        let json = serde_json::json!({
            "assets": [{
                "name": ENGINE_ASSET_NAME,
                "digest": format!("sha256:{}", "b".repeat(64)),
                "size": 9_000_000u64,
                "browser_download_url": "https://example.invalid/whisper-bin-x64.zip"
            }]
        });
        let (sha, size, url) = engine_checksum(&json).unwrap();
        assert_eq!(sha, "b".repeat(64));
        assert_eq!(size, 9_000_000);
        assert!(url.ends_with(".zip"));
    }

    /// Uji sumber resmi sungguhan (jaringan): checksum model
    /// dari Hugging Face dan mesin dari GitHub harus terbaca.
    /// Dijalankan manual: cargo test -- --ignored checksum_sumber_resmi
    #[test]
    #[ignore]
    fn checksum_model_sumber_resmi_terbaca() {
        let model = fetch_json(MODEL_API_URL).unwrap();
        let (sha, size) = model_checksum(&model).expect("checksum model resmi terbaca");
        assert_eq!(sha.len(), 64);
        assert!(size > MODEL_APPROX_BYTES / 2);
    }

    #[test]
    #[ignore]
    fn checksum_mesin_sumber_resmi_terbaca() {
        let engine = fetch_json(ENGINE_API_URL).unwrap();
        let (sha, size, url) = engine_checksum(&engine).expect("checksum mesin resmi terbaca");
        assert_eq!(sha.len(), 64);
        assert!(size > 1_000_000);
        assert!(url.ends_with(ENGINE_ASSET_NAME));
    }

    #[test]
    fn checksum_terpin_valid() {
        for sha in [MODEL_PINNED_SHA256, ENGINE_PINNED_SHA256] {
            assert_eq!(sha.len(), 64);
            assert!(sha.chars().all(|c| c.is_ascii_hexdigit()));
        }
        assert!(MODEL_PINNED_BYTES > MODEL_APPROX_BYTES / 2);
        assert!(ENGINE_PINNED_URL.ends_with(ENGINE_ASSET_NAME));
    }

    /// Unduh paket mesin asli dari alamat terpin dan verifikasi
    /// checksum-nya (jaringan). Manual: cargo test -- --ignored unduh_mesin
    #[test]
    #[ignore]
    fn unduh_mesin_terpin_terverifikasi() {
        let dir = std::env::temp_dir().join(format!("kalam-mesin-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let dest = dir.join(ENGINE_ASSET_NAME);
        let cancel = AtomicBool::new(false);
        download_verified(
            "engine",
            ENGINE_PINNED_URL,
            &dest,
            ENGINE_PINNED_SHA256,
            ENGINE_PINNED_BYTES,
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(fs::metadata(&dest).unwrap().len(), ENGINE_PINNED_BYTES);
        let _ = fs::remove_dir_all(&dir);
    }

    /// Unduh model asli dari Hugging Face dan verifikasi
    /// checksum terpin-nya (jaringan, ±264 MB). Manual:
    /// cargo test -- --ignored unduh_model
    #[test]
    #[ignore]
    fn unduh_model_terpin_terverifikasi() {
        let dir = std::env::temp_dir().join(format!("kalam-model-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let dest = dir.join(MODEL_FILE_NAME);
        let cancel = AtomicBool::new(false);
        download_verified(
            "model",
            MODEL_URL,
            &dest,
            MODEL_PINNED_SHA256,
            MODEL_PINNED_BYTES,
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(fs::metadata(&dest).unwrap().len(), MODEL_PINNED_BYTES);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn status_tanpa_unduhan_jujur_dan_ringan() {
        let dir = std::env::temp_dir().join(format!("kalam-transkrip-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let status = status_in(&dir, None);
        assert!(!status.ready);
        assert_eq!(
            status.download_approx_bytes,
            MODEL_APPROX_BYTES + ENGINE_APPROX_BYTES
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn catatan_mengikuti_penanda_bab() {
        let segments = vec![
            Segment {
                start_seconds: 1.0,
                end_seconds: 4.0,
                text: "bismillah kita mulai kajian".into(),
            },
            Segment {
                start_seconds: 70.0,
                end_seconds: 75.0,
                text: "bab kedua tentang sabar".into(),
            },
        ];
        let chapters = vec![ChapterMark {
            seconds: 60.0,
            label: "Bab Sabar".into(),
        }];
        let note = build_note(
            "Kajian Sabar",
            "Ustadz Fulan",
            "2026-12-16",
            &chapters,
            &segments,
        );
        assert!(note.contains("# Kajian Sabar"));
        assert!(note.contains("## Pembuka · 00:00:00"));
        assert!(note.contains("Bismillah kita mulai kajian"));
        assert!(note.contains("## Bab Sabar · 00:01:00"));
        assert!(note.contains("Bab kedua tentang sabar"));
    }

    #[test]
    fn json_whisper_dibaca() {
        let segments = parse_whisper_json(
            r#"{"transcription":[{"offsets":{"from":0,"to":2500},"text":" assalamualaikum "}]}"#,
        )
        .unwrap();
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].text, "assalamualaikum");
        assert_eq!(segments[0].end_seconds, 2.5);
    }

    #[test]
    fn persen_kemajuan_dibaca() {
        assert_eq!(
            parse_progress_percent("whisper_print_progress_callback: progress =  42%"),
            Some(42)
        );
        assert_eq!(parse_progress_percent("baris lain"), None);
    }

    /// Uji contoh nyata bila mesin + model tersedia di
    /// lingkungan uji (KALAM_WHISPER + folder data berisi
    /// model). Tanpa itu uji dilewati jujur.
    #[test]
    fn transkrip_contoh_bila_tersedia() {
        if !transcript_status().ready || find_ffmpeg().is_none() {
            return;
        }
        let dir =
            std::env::temp_dir().join(format!("kalam-transkrip-contoh-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        // Nada 2 detik: mesin harus jalan dan selesai; ucapan
        // tidak terbaca adalah hasil yang jujur untuk nada.
        let wav = dir.join("contoh.wav");
        let ffmpeg = find_ffmpeg().unwrap();
        let made = hidden_command(&ffmpeg)
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=2",
                "-ac",
                "1",
                "-ar",
                "16000",
            ])
            .arg(&wav)
            .status()
            .unwrap();
        assert!(made.success());
        let cancel = AtomicBool::new(false);
        let result = transcribe_recording(&dir, "contoh.wav", &cancel, |_| {});
        match result {
            Ok(done) => assert!(!done.text.is_empty()),
            Err(e) => assert!(e.contains("Tidak ada ucapan"), "galat tak terduga: {e}"),
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
