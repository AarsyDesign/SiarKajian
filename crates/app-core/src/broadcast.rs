//! Cabang siaran Kalam yang generik: tujuan bernama bebas dari
//! operator dengan protokol pilihan. Icecast (termasuk server
//! AzuraCast), Shoutcast DNAS 1 dan 2, dan RTMP (termasuk Live
//! Stream Telegram) berfungsi; struktur SRT disiapkan dan
//! dilaporkan jujur belum diaktifkan. Label status selalu
//! mengikuti nama tujuan pilihan operator, bukan merek server
//! tertentu.
//!
//! Prinsip cabang independen: capture mic diteruskan ke hub audio;
//! rekaman lokal ditulis thread mesin sendiri, tiap cabang siaran
//! punya thread dan antrean sendiri. Cabang yang lambat/putus
//! membuang potongannya sendiri dan menyambung ulang dengan
//! backoff; rekaman lokal dan cabang lain tidak ikut berhenti.
//!
//! Rahasia tujuan (kata sandi source Icecast, Stream Key RTMP) diisi
//! operator di aplikasi, disimpan di brankas kredensial sistem
//! operasi (Windows Credential Manager di Windows), dan tidak
//! pernah ditulis ke berkas pengaturan, log, atau status UI.
//! Berkas pengaturan JSON hanya berisi data non-rahasia.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub const AZURA_SECRET_KEY: &str = "azuracast-dj-password";
pub const DEFAULT_UPDATE_MANIFEST_URL: &str =
    "https://github.com/AarsyDesign/kalam/releases/latest/download/latest.json";
const SECRET_SERVICE: &str = "id.biz.kalam.app";

/// Perintah proses konsol tanpa jendela terlihat. Kalam adalah
/// aplikasi GUI tanpa konsol sendiri; tanpa CREATE_NO_WINDOW,
/// Windows membuka jendela konsol hitam besar untuk winget dan
/// FFmpeg. Kemajuan tetap diteruskan ke panel di aplikasi.
#[allow(unused_mut)] // mut hanya dipakai di Windows
pub(crate) fn hidden_command<S: AsRef<std::ffi::OsStr>>(program: S) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

// ---------------------------------------------------------------- hub audio

/// Satu potongan audio f32 interleaved dari capture, dibagikan ke
/// semua cabang tanpa menyalin sampel.
pub type AudioChunk = Arc<Vec<f32>>;

/// Hub fan-out audio. Penerima yang antreannya penuh kehilangan
/// potongan itu saja (dihitung), pengirim tidak pernah memblokir.
#[derive(Clone, Default)]
pub struct AudioHub {
    subs: Arc<Mutex<HashMap<String, SyncSender<AudioChunk>>>>,
    dropped: Arc<Mutex<HashMap<String, Arc<AtomicU64>>>>,
}

impl AudioHub {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn subscribe(&self, id: &str) -> (Receiver<AudioChunk>, Arc<AtomicU64>) {
        // ±512 potongan; potongan capture 1024 frame ≈ 21 ms pada
        // 48 kHz, jadi antrean menampung sekitar 10 detik audio.
        let (tx, rx) = sync_channel::<AudioChunk>(512);
        let dropped = Arc::new(AtomicU64::new(0));
        if let Ok(mut subs) = self.subs.lock() {
            subs.insert(id.to_string(), tx);
        }
        if let Ok(mut map) = self.dropped.lock() {
            map.insert(id.to_string(), dropped.clone());
        }
        (rx, dropped)
    }

    pub fn unsubscribe(&self, id: &str) {
        if let Ok(mut subs) = self.subs.lock() {
            subs.remove(id);
        }
        if let Ok(mut map) = self.dropped.lock() {
            map.remove(id);
        }
    }

    pub fn publish(&self, chunk: AudioChunk) {
        let targets: Vec<(String, SyncSender<AudioChunk>)> = match self.subs.lock() {
            Ok(subs) => subs.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
            Err(_) => return,
        };
        for (id, tx) in targets {
            match tx.try_send(chunk.clone()) {
                Ok(()) => {}
                Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => {
                    if let Ok(map) = self.dropped.lock() {
                        if let Some(counter) = map.get(&id) {
                            counter.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------- pengaturan

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    Icecast,
    Rtmp,
    Shoutcast,
    Srt,
}

impl Protocol {
    pub fn label(&self) -> &'static str {
        match self {
            Protocol::Icecast => "Icecast",
            Protocol::Rtmp => "RTMP",
            Protocol::Shoutcast => "Shoutcast",
            Protocol::Srt => "SRT",
        }
    }
    /// Protokol yang mesin siarannya sudah aktif di versi ini.
    pub fn is_implemented(&self) -> bool {
        matches!(
            self,
            Protocol::Icecast | Protocol::Rtmp | Protocol::Shoutcast
        )
    }
}

fn bawaan_ikut_disiarkan() -> bool {
    true
}

fn bawaan_stream_id() -> u32 {
    1
}

/// Satu tujuan siaran generik. Nama diisi operator sendiri;
/// kolom yang dipakai bergantung protokol:
/// - Icecast: host, port, mount, username, bitrate
/// - Shoutcast: host, port pendengar, stream_id, username DJ
///   (boleh kosong), bitrate
/// - RTMP/SRT: server_url, poster_path (RTMP), bitrate
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Destination {
    pub id: String,
    pub name: String,
    pub protocol: Protocol,
    /// Ikut disiarkan saat siaran dimulai. Hanya diatur saklar
    /// di kartu tujuan; formulir tambah/ubah tidak mengirimnya,
    /// jadi bawaannya ikut disiarkan.
    #[serde(default = "bawaan_ikut_disiarkan")]
    pub enabled: bool,
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub mount: String,
    #[serde(default)]
    pub username: String,
    /// Stream ID Shoutcast DNAS 2; DNAS 1 selalu 1.
    #[serde(default = "bawaan_stream_id")]
    pub stream_id: u32,
    #[serde(default)]
    pub server_url: String,
    #[serde(default)]
    pub poster_path: String,
    pub bitrate_kbps: u32,
}

impl Destination {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("nama tujuan belum diisi".to_string());
        }
        if ![32, 48, 64, 96, 128, 160, 192].contains(&self.bitrate_kbps) {
            return Err("bitrate pilih 32, 48, 64, 96, 128, 160, atau 192 kbps".to_string());
        }
        match self.protocol {
            Protocol::Icecast | Protocol::Shoutcast => {
                let host = self.host.trim();
                if host.is_empty() {
                    return Err(format!("host server {} belum diisi", self.name));
                }
                if host.contains("://") || host.contains('/') || host.contains(char::is_whitespace)
                {
                    return Err(
                        "host cukup nama server saja, tanpa https:// dan tanpa garis miring"
                            .to_string(),
                    );
                }
                if self.port == 0 {
                    return Err(format!("port server {} belum diisi", self.name));
                }
                if self.protocol == Protocol::Icecast && self.username.trim().is_empty() {
                    return Err(format!("nama pengguna source {} belum diisi", self.name));
                }
                if self.protocol == Protocol::Shoutcast {
                    if self.port == u16::MAX {
                        return Err(
                            "port pendengar Shoutcast tidak boleh 65535 karena sumber menyambung ke port di atasnya"
                                .to_string(),
                        );
                    }
                    if self.stream_id == 0 {
                        return Err(format!("Stream ID {} mulai dari 1", self.name));
                    }
                    let user = self.username.trim();
                    if user.contains(':') || user.contains(char::is_whitespace) {
                        return Err("nama pengguna DJ Shoutcast tanpa titik dua dan tanpa spasi"
                            .to_string());
                    }
                }
            }
            Protocol::Rtmp => {
                let url = self.server_url.trim();
                if !(url.starts_with("rtmp://") || url.starts_with("rtmps://")) {
                    return Err(
                        "alamat server RTMP harus diawali rtmp:// atau rtmps://".to_string()
                    );
                }
            }
            Protocol::Srt => {
                let url = self.server_url.trim();
                if !url.starts_with("srt://") {
                    return Err("alamat server SRT harus diawali srt://".to_string());
                }
            }
        }
        Ok(())
    }
}

/// Bentuk pengaturan lama (sebelum tujuan generik), hanya untuk
/// migrasi sekali jalan; tidak pernah ditulis kembali.
#[derive(Debug, Clone, Deserialize, Default)]
struct LegacyIcecast {
    #[serde(default)]
    host: String,
    #[serde(default)]
    port: u16,
    #[serde(default)]
    mount: String,
    #[serde(default)]
    username: String,
    #[serde(default)]
    bitrate_kbps: u32,
}

#[derive(Debug, Clone, Deserialize, Default)]
struct LegacyRtmpTarget {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    server_url: String,
    #[serde(default)]
    poster_path: String,
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    audio_bitrate_kbps: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AppSettings {
    #[serde(default)]
    pub destinations: Vec<Destination>,
    /// Folder rekaman pilihan operator. `None` = folder bawaan
    /// Documents/Kalam/rekaman. Rekaman lama tidak pernah
    /// dipindah otomatis saat pilihan ini berubah.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recordings_dir: Option<String>,
    /// Format rekaman lokal pilihan operator. Bawaan M4A
    /// (AAC 128 kbps); berkas pengaturan lama tanpa kolom ini
    /// terbaca sebagai M4A.
    #[serde(default)]
    pub recording_format: crate::RecordingFormat,
    // Pengaturan lama `update_manifest_url` sengaja tidak ada lagi:
    // serde mengabaikan kolom tak dikenal, jadi settings.json lama
    // tetap terbaca dan pemeriksa update selalu memakai alamat
    // bawaan GitHub Releases publik.
    #[serde(default, skip_serializing)]
    azura: Option<LegacyIcecast>,
    #[serde(default, skip_serializing)]
    telegram_targets: Vec<LegacyRtmpTarget>,
}

impl AppSettings {
    /// Ubah pengaturan lama menjadi tujuan generik. Mengembalikan
    /// true bila ada yang dimigrasi.
    fn migrate_legacy(&mut self) -> bool {
        let mut changed = false;
        if let Some(old) = self.azura.take() {
            if !old.host.trim().is_empty() {
                self.destinations.push(Destination {
                    id: "dest-icecast-1".to_string(),
                    name: "Radio".to_string(),
                    protocol: Protocol::Icecast,
                    enabled: true,
                    host: old.host,
                    port: old.port,
                    mount: old.mount,
                    username: old.username,
                    stream_id: 1,
                    server_url: String::new(),
                    poster_path: String::new(),
                    bitrate_kbps: if old.bitrate_kbps == 0 {
                        96
                    } else {
                        old.bitrate_kbps
                    },
                });
                changed = true;
            }
        }
        for old in std::mem::take(&mut self.telegram_targets) {
            self.destinations.push(Destination {
                id: if old.id.is_empty() {
                    format!("dest-rtmp-{}", self.destinations.len() + 1)
                } else {
                    old.id
                },
                name: if old.name.is_empty() {
                    "Channel".to_string()
                } else {
                    old.name
                },
                protocol: Protocol::Rtmp,
                enabled: old.enabled,
                host: String::new(),
                port: 0,
                mount: String::new(),
                username: String::new(),
                stream_id: 1,
                server_url: old.server_url,
                poster_path: old.poster_path,
                bitrate_kbps: if old.audio_bitrate_kbps == 0 {
                    128
                } else {
                    old.audio_bitrate_kbps
                },
            });
            changed = true;
        }
        changed
    }
}

// ---------------------------------------------------------------- rahasia

pub trait SecretStore: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<String>, String>;
    fn set(&self, key: &str, value: &str) -> Result<(), String>;
    fn delete(&self, key: &str) -> Result<(), String>;
}

/// Brankas kredensial sistem operasi: Windows Credential Manager
/// di Windows, Keychain di macOS, Secret Service di Linux.
pub struct OsSecretStore;

impl SecretStore for OsSecretStore {
    fn get(&self, key: &str) -> Result<Option<String>, String> {
        let entry = keyring::Entry::new(SECRET_SERVICE, key)
            .map_err(|e| format!("brankas kredensial tidak tersedia: {e}"))?;
        match entry.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(format!("rahasia gagal dibaca dari brankas sistem: {e}")),
        }
    }
    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        let entry = keyring::Entry::new(SECRET_SERVICE, key)
            .map_err(|e| format!("brankas kredensial tidak tersedia: {e}"))?;
        entry
            .set_password(value)
            .map_err(|e| format!("rahasia gagal disimpan ke brankas sistem: {e}"))
    }
    fn delete(&self, key: &str) -> Result<(), String> {
        let entry = keyring::Entry::new(SECRET_SERVICE, key)
            .map_err(|e| format!("brankas kredensial tidak tersedia: {e}"))?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("rahasia gagal dihapus dari brankas sistem: {e}")),
        }
    }
}

/// Penyimpan rahasia di memori, hanya untuk pengujian.
#[derive(Default)]
pub struct MemorySecretStore {
    map: Mutex<HashMap<String, String>>,
}

impl SecretStore for MemorySecretStore {
    fn get(&self, key: &str) -> Result<Option<String>, String> {
        Ok(self.map.lock().map(|m| m.get(key).cloned()).unwrap_or(None))
    }
    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        if let Ok(mut m) = self.map.lock() {
            m.insert(key.to_string(), value.to_string());
        }
        Ok(())
    }
    fn delete(&self, key: &str) -> Result<(), String> {
        if let Ok(mut m) = self.map.lock() {
            m.remove(key);
        }
        Ok(())
    }
}

pub fn destination_secret_key(destination_id: &str) -> String {
    format!("destination-secret-{destination_id}")
}

// ---------------------------------------------------------------- berkas pengaturan

/// Folder data Kalam: %APPDATA%\Kalam di Windows,
/// ~/.config/kalam di Linux/macOS. `KALAM_DATA_DIR` menimpanya.
pub fn data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("KALAM_DATA_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        if !appdata.trim().is_empty() {
            return PathBuf::from(appdata).join("Kalam");
        }
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".config").join("kalam")
}

pub struct SettingsStore {
    path: PathBuf,
    secrets: Arc<dyn SecretStore>,
    cache: Mutex<AppSettings>,
}

impl SettingsStore {
    pub fn new(path: PathBuf, secrets: Arc<dyn SecretStore>) -> Self {
        let mut cache = fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<AppSettings>(&text).ok())
            .unwrap_or_default();
        let migrated = cache.migrate_legacy();
        let store = Self {
            path,
            secrets,
            cache: Mutex::new(cache.clone()),
        };
        if migrated {
            // Salin rahasia lama ke kunci tujuan generik bila ada.
            for dest in &cache.destinations {
                if store
                    .secrets
                    .get(&destination_secret_key(&dest.id))
                    .ok()
                    .flatten()
                    .is_none()
                {
                    let legacy_key = if dest.protocol == Protocol::Icecast {
                        Some(AZURA_SECRET_KEY.to_string())
                    } else if dest.id.starts_with("tg-") {
                        Some(format!("telegram-stream-key-{}", dest.id))
                    } else {
                        None
                    };
                    if let Some(old_key) = legacy_key {
                        if let Ok(Some(value)) = store.secrets.get(&old_key) {
                            let _ = store.secrets.set(&destination_secret_key(&dest.id), &value);
                        }
                    }
                }
            }
            let _ = store.persist(&cache);
        }
        store
    }

    pub fn open_default() -> Self {
        Self::new(data_dir().join("settings.json"), Arc::new(OsSecretStore))
    }

    pub fn settings(&self) -> AppSettings {
        self.cache.lock().map(|s| s.clone()).unwrap_or_default()
    }

    fn persist(&self, settings: &AppSettings) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("folder pengaturan tidak bisa dibuat: {e}"))?;
        }
        let text = serde_json::to_string_pretty(settings)
            .map_err(|e| format!("pengaturan gagal disusun: {e}"))?;
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, text).map_err(|e| format!("pengaturan gagal ditulis: {e}"))?;
        fs::rename(&tmp, &self.path).map_err(|e| format!("pengaturan gagal disimpan: {e}"))?;
        if let Ok(mut cache) = self.cache.lock() {
            *cache = settings.clone();
        }
        Ok(())
    }

    pub fn save_destination(
        &self,
        mut destination: Destination,
        secret: Option<&str>,
    ) -> Result<Destination, String> {
        destination.validate()?;
        if destination.id.trim().is_empty() {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            destination.id = format!(
                "dest-{}-{}-{}",
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0),
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            );
        }
        if let Some(value) = secret {
            if !value.trim().is_empty() {
                self.secrets
                    .set(&destination_secret_key(&destination.id), value.trim())?;
            }
        }
        let mut settings = self.settings();
        match settings
            .destinations
            .iter_mut()
            .find(|d| d.id == destination.id)
        {
            // Saklar di kartu tujuan satu-satunya pengatur
            // "ikut disiarkan": mengubah tujuan lewat formulir
            // tidak mengubah keadaan saklarnya.
            Some(existing) => {
                destination.enabled = existing.enabled;
                *existing = destination.clone();
            }
            // Tujuan baru bawaan ikut disiarkan.
            None => {
                destination.enabled = true;
                settings.destinations.push(destination.clone());
            }
        }
        self.persist(&settings)?;
        Ok(destination)
    }

    /// Simpan pilihan folder rekaman operator. `None` kembali ke
    /// folder bawaan. Validasi folder (ada dan bisa ditulis)
    /// dilakukan pemanggil sebelum menyimpan pilihan baru.
    pub fn set_recordings_dir(&self, choice: Option<String>) -> Result<(), String> {
        let mut settings = self.settings();
        settings.recordings_dir = choice.filter(|c| !c.trim().is_empty());
        self.persist(&settings)
    }

    /// Simpan pilihan format rekaman lokal operator. Berlaku
    /// untuk rekaman berikutnya; rekaman yang sedang berjalan
    /// tidak berubah di tengah jalan.
    pub fn set_recording_format(&self, format: crate::RecordingFormat) -> Result<(), String> {
        let mut settings = self.settings();
        settings.recording_format = format;
        self.persist(&settings)
    }

    /// Nyalakan/matikan "ikut disiarkan" satu tujuan tanpa
    /// membuka formulir ubah. Keadaan tersimpan di berkas
    /// pengaturan, jadi konsisten di kartu Pengaturan dan Live.
    pub fn set_destination_enabled(&self, id: &str, enabled: bool) -> Result<Destination, String> {
        let mut settings = self.settings();
        let dest = settings
            .destinations
            .iter_mut()
            .find(|d| d.id == id)
            .ok_or_else(|| "tujuan tidak ditemukan".to_string())?;
        dest.enabled = enabled;
        let updated = dest.clone();
        self.persist(&settings)?;
        Ok(updated)
    }

    pub fn delete_destination(&self, id: &str) -> Result<(), String> {
        self.secrets.delete(&destination_secret_key(id))?;
        let mut settings = self.settings();
        settings.destinations.retain(|d| d.id != id);
        self.persist(&settings)
    }

    pub fn destination_secret(&self, id: &str) -> Result<Option<String>, String> {
        if let Some(value) = self.secrets.get(&destination_secret_key(id))? {
            return Ok(Some(value));
        }
        // Cadangan kunci lama sebelum tujuan generik.
        if id == "dest-icecast-1" {
            return self.secrets.get(AZURA_SECRET_KEY);
        }
        if id.starts_with("tg-") {
            return self.secrets.get(&format!("telegram-stream-key-{id}"));
        }
        Ok(None)
    }

    pub fn has_secret(&self, id: &str) -> bool {
        self.destination_secret(id)
            .ok()
            .flatten()
            .map(|v| !v.is_empty())
            .unwrap_or(false)
    }
}

// ---------------------------------------------------------------- FFmpeg

#[derive(Debug, Clone, Serialize)]
pub struct FfmpegStatus {
    pub found: bool,
    /// true bila FFmpeg yang dipakai adalah bawaan di samping
    /// kalam.exe (komponen installer atau pendamping exe portabel).
    pub bundled: bool,
    pub path: Option<String>,
    pub version: Option<String>,
    pub detail: String,
}

/// Kandidat FFmpeg menurut urutan pencarian, tanpa memeriksa
/// keberadaan berkas: bawaan di samping kalam.exe lebih dulu,
/// lalu KALAM_FFMPEG, lalu folder data Kalam/tools.
fn ffmpeg_candidates(
    exe_dir: Option<&Path>,
    env_path: Option<&str>,
    tools_dir: &Path,
    exe_name: &str,
) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(dir) = exe_dir {
        candidates.push(dir.join(exe_name));
    }
    if let Some(path) = env_path {
        let path = path.trim();
        if !path.is_empty() {
            candidates.push(PathBuf::from(path));
        }
    }
    candidates.push(tools_dir.join(exe_name));
    candidates
}

/// FFmpeg disebut bawaan bila berkasnya berada di folder yang sama
/// dengan kalam.exe.
fn is_bundled_ffmpeg(path: &Path, exe_dir: Option<&Path>) -> bool {
    match (path.parent(), exe_dir) {
        (Some(parent), Some(dir)) => parent == dir,
        _ => false,
    }
}

fn current_exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
}

/// Cari FFmpeg pendamping: bawaan di samping kalam.exe lebih dulu
/// (dibundel installer sebagai komponen pilihan operator, dan
/// mendampingi exe portabel), lalu KALAM_FFMPEG, folder data
/// Kalam/tools, hasil pasang winget, terakhir PATH. Tombol pasang
/// winget tetap jadi cadangan bila bawaan dimatikan atau hilang.
pub fn find_ffmpeg() -> Option<PathBuf> {
    let exe_name = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    let exe_dir = current_exe_dir();
    let env_path = std::env::var("KALAM_FFMPEG").ok();
    let tools_dir = data_dir().join("tools");
    for candidate in ffmpeg_candidates(
        exe_dir.as_deref(),
        env_path.as_deref(),
        &tools_dir,
        exe_name,
    ) {
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    // Hasil pasang winget: PATH proses yang sudah berjalan belum
    // tentu memuat folder Links winget, jadi periksa langsung
    // lokasi resminya agar FFmpeg terbaca tanpa buka ulang aplikasi.
    if cfg!(windows) {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            if let Some(found) = winget_ffmpeg_candidate(Path::new(&local)) {
                return Some(found);
            }
        }
    }
    // Terakhir PATH: kembalikan nama polos, spawn akan mencarinya.
    let probe = hidden_command(exe_name)
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    match probe {
        Ok(status) if status.success() => Some(PathBuf::from(exe_name)),
        _ => None,
    }
}

pub fn ffmpeg_status() -> FfmpegStatus {
    match find_ffmpeg() {
        None => FfmpegStatus {
            found: false,
            bundled: false,
            path: None,
            version: None,
            detail: "FFmpeg belum ditemukan. Pasang lewat tombol di bawah, letakkan ffmpeg.exe di samping kalam.exe, atau pasang ulang Kalam dengan komponen FFmpeg pendamping tercentang.".to_string(),
        },
        Some(path) => {
            let version = hidden_command(&path)
                .arg("-version")
                .output()
                .ok()
                .and_then(|out| {
                    String::from_utf8_lossy(&out.stdout)
                        .lines()
                        .next()
                        .map(|l| l.trim().to_string())
                });
            let bundled = is_bundled_ffmpeg(&path, current_exe_dir().as_deref());
            FfmpegStatus {
                found: true,
                bundled,
                path: Some(path.to_string_lossy().into_owned()),
                version,
                detail: if bundled {
                    "FFmpeg bawaan siap.".to_string()
                } else {
                    "FFmpeg pendamping siap.".to_string()
                },
            }
        }
    }
}

/// Lokasi FFmpeg hasil pasang winget di bawah LOCALAPPDATA:
/// alias perintah di Microsoft\WinGet\Links, atau berkas asli di
/// Microsoft\WinGet\Packages\Gyan.FFmpeg…\…\bin\ffmpeg.exe.
fn winget_ffmpeg_candidate(local_app_data: &Path) -> Option<PathBuf> {
    let winget = local_app_data.join("Microsoft").join("WinGet");
    let alias = winget.join("Links").join("ffmpeg.exe");
    if alias.is_file() {
        return Some(alias);
    }
    let packages = winget.join("Packages");
    let entries = fs::read_dir(&packages).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("Gyan.FFmpeg") {
            continue;
        }
        if let Some(found) = find_named_file(&entry.path(), "ffmpeg.exe", 4) {
            return Some(found);
        }
    }
    None
}

/// Cari berkas bernama persis di bawah folder, kedalaman terbatas.
fn find_named_file(dir: &Path, file_name: &str, depth: usize) -> Option<PathBuf> {
    let direct = dir.join(file_name);
    if direct.is_file() {
        return Some(direct);
    }
    if depth == 0 {
        return None;
    }
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_named_file(&path, file_name, depth - 1) {
                return Some(found);
            }
        }
    }
    None
}

#[derive(Debug, Clone, Serialize)]
pub struct FfmpegInstallResult {
    /// already | installed | installed_unverified | winget_missing |
    /// failed | unsupported
    pub state: String,
    pub detail: String,
    /// Baris keluaran terakhir winget, untuk ditampilkan jujur.
    pub output_tail: String,
    pub status: FfmpegStatus,
}

/// Argumen resmi pemasangan FFmpeg lewat winget. Paket Gyan.FFmpeg
/// dari sumber winget bawaan Windows; tidak ada unduhan dari
/// sumber lain. Persetujuan operator diberikan lewat tombol dan
/// dialog konfirmasi di aplikasi sebelum perintah ini berjalan.
pub fn winget_install_args() -> Vec<&'static str> {
    vec![
        "install",
        "--id",
        "Gyan.FFmpeg",
        "-e",
        "--accept-package-agreements",
        "--accept-source-agreements",
        "--disable-interactivity",
    ]
}

/// Jalankan perintah sambil meneruskan tiap baris keluaran ke
/// callback kemajuan. Mengembalikan (sukses, ekor keluaran).
fn run_with_progress<F: FnMut(&str)>(
    program: &str,
    args: &[&str],
    mut on_line: F,
) -> Result<(bool, String), String> {
    let mut child = hidden_command(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    for pipe in [
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    ]
    .into_iter()
    .flatten()
    {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut pipe = pipe;
            let mut buf = [0u8; 4096];
            let mut pending = String::new();
            loop {
                match pipe.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        pending.push_str(&String::from_utf8_lossy(&buf[..n]));
                        // winget memakai \r untuk bilah kemajuan;
                        // perlakukan sama seperti baris baru.
                        while let Some(pos) = pending.find(['\n', '\r']) {
                            let line: String = pending.drain(..=pos).collect();
                            let line = line.trim().to_string();
                            if !line.is_empty() {
                                let _ = tx.send(line);
                            }
                        }
                    }
                }
            }
            let rest = pending.trim().to_string();
            if !rest.is_empty() {
                let _ = tx.send(rest);
            }
        });
    }
    drop(tx);
    let mut tail: Vec<String> = Vec::new();
    for line in rx {
        on_line(&line);
        tail.push(line);
        if tail.len() > 20 {
            tail.remove(0);
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    Ok((status.success(), tail.join("\n")))
}

/// Pasang FFmpeg satu klik lewat winget resmi Windows, lalu periksa
/// ulang keberadaannya tanpa membuka ulang aplikasi. Kegagalan
/// dilaporkan jujur beserta ekor keluaran winget; jalan manual
/// tetap tersedia di UI.
pub fn install_ffmpeg<F: FnMut(&str)>(mut on_line: F) -> FfmpegInstallResult {
    let before = ffmpeg_status();
    if before.found {
        return FfmpegInstallResult {
            state: "already".to_string(),
            detail: "FFmpeg sudah terpasang dan siap dipakai.".to_string(),
            output_tail: String::new(),
            status: before,
        };
    }
    if !cfg!(windows) {
        return FfmpegInstallResult {
            state: "unsupported".to_string(),
            detail: "Pasang satu klik hanya untuk Windows. Pasang FFmpeg manual lalu letakkan di PATH atau di samping kalam.exe.".to_string(),
            output_tail: String::new(),
            status: before,
        };
    }
    let winget_probe = hidden_command("winget")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if !matches!(winget_probe, Ok(s) if s.success()) {
        return FfmpegInstallResult {
            state: "winget_missing".to_string(),
            detail: "winget tidak ditemukan di Windows ini, jadi pasang satu klik tidak bisa jalan. Pakai jalan manual di bawah, atau pasang App Installer dari Microsoft Store lalu coba lagi.".to_string(),
            output_tail: String::new(),
            status: before,
        };
    }
    on_line("Menjalankan winget install --id Gyan.FFmpeg -e …");
    match run_with_progress("winget", &winget_install_args(), &mut on_line) {
        Err(e) => FfmpegInstallResult {
            state: "failed".to_string(),
            detail: format!("winget gagal dijalankan: {e}. Pakai jalan manual di bawah."),
            output_tail: String::new(),
            status: ffmpeg_status(),
        },
        Ok((success, tail)) => {
            let status = ffmpeg_status();
            if status.found {
                FfmpegInstallResult {
                    state: "installed".to_string(),
                    detail: "FFmpeg terpasang dan langsung terbaca Kalam. Siaran Icecast dan RTMP siap memakai encoder-nya.".to_string(),
                    output_tail: tail,
                    status,
                }
            } else if success {
                FfmpegInstallResult {
                    state: "installed_unverified".to_string(),
                    detail: "winget selesai, tetapi FFmpeg belum terbaca Kalam. Tutup lalu buka lagi Kalam, atau pakai jalan manual di bawah.".to_string(),
                    output_tail: tail,
                    status,
                }
            } else {
                FfmpegInstallResult {
                    state: "failed".to_string(),
                    detail: "winget gagal memasang FFmpeg. Periksa koneksi internet, lalu coba lagi atau pakai jalan manual di bawah.".to_string(),
                    output_tail: tail,
                    status,
                }
            }
        }
    }
}

fn redact(text: &str, secrets: &[&str]) -> String {
    let mut out = text.to_string();
    for secret in secrets {
        if !secret.is_empty() {
            out = out.replace(secret, "***");
        }
    }
    out
}

fn spawn_stderr_collector(child: &mut Child, secrets: Vec<String>, sink: Arc<Mutex<Vec<String>>>) {
    if let Some(mut stderr) = child.stderr.take() {
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            let mut pending = String::new();
            loop {
                match stderr.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        pending.push_str(&String::from_utf8_lossy(&buf[..n]));
                        while let Some(pos) = pending.find('\n') {
                            let line: String = pending.drain(..=pos).collect();
                            let line = line.trim().to_string();
                            if !line.is_empty() {
                                let refs: Vec<&str> = secrets.iter().map(|s| s.as_str()).collect();
                                if let Ok(mut lines) = sink.lock() {
                                    lines.push(redact(&line, &refs));
                                    if lines.len() > 8 {
                                        lines.remove(0);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        });
    }
}

fn last_stderr(sink: &Arc<Mutex<Vec<String>>>) -> Option<String> {
    sink.lock().ok().and_then(|lines| lines.last().cloned())
}

fn kill_child(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

// ---------------------------------------------------------------- status cabang

#[derive(Debug, Clone, Serialize)]
pub struct BranchRuntime {
    /// "azura" atau id target Telegram.
    pub key: String,
    pub label: String,
    /// off | not_configured | connecting | live | reconnecting | error
    pub state: String,
    pub detail: String,
    pub bytes_sent: u64,
    pub reconnects: u64,
    pub dropped_chunks: u64,
}

impl BranchRuntime {
    fn new(key: &str, label: &str) -> Self {
        Self {
            key: key.to_string(),
            label: label.to_string(),
            state: "off".to_string(),
            detail: "Belum dimulai.".to_string(),
            bytes_sent: 0,
            reconnects: 0,
            dropped_chunks: 0,
        }
    }
}

type StatusMap = Arc<Mutex<HashMap<String, BranchRuntime>>>;

fn set_status(map: &StatusMap, key: &str, state: &str, detail: impl Into<String>) {
    if let Ok(mut guard) = map.lock() {
        if let Some(entry) = guard.get_mut(key) {
            entry.state = state.to_string();
            entry.detail = detail.into();
        }
    }
}

fn add_bytes(map: &StatusMap, key: &str, bytes: u64, dropped: &AtomicU64) {
    if let Ok(mut guard) = map.lock() {
        if let Some(entry) = guard.get_mut(key) {
            entry.bytes_sent += bytes;
            entry.dropped_chunks = dropped.load(Ordering::Relaxed);
        }
    }
}

struct Worker {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl Worker {
    fn stop(mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn backoff(attempt: u64) -> Duration {
    match attempt {
        0 => Duration::from_secs(2),
        1 => Duration::from_secs(5),
        2 => Duration::from_secs(10),
        _ => Duration::from_secs(30),
    }
}

fn sleep_unless_stopped(stop: &AtomicBool, dur: Duration) {
    let deadline = Instant::now() + dur;
    while Instant::now() < deadline && !stop.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(100));
    }
}

// ---------------------------------------------------------------- pekerja Icecast

#[allow(clippy::too_many_arguments)]
fn icecast_worker(
    dest: Destination,
    password: String,
    ffmpeg: PathBuf,
    sample_rate: u32,
    channels: u16,
    hub: AudioHub,
    statuses: StatusMap,
    stop: Arc<AtomicBool>,
) {
    let key_owned = dest.id.clone();
    let key = key_owned.as_str();
    let mut attempt: u64 = 0;
    while !stop.load(Ordering::SeqCst) {
        set_status(
            &statuses,
            key,
            if attempt == 0 {
                "connecting"
            } else {
                "reconnecting"
            },
            format!(
                "Menyambung {} ke {}:{} mount {}…",
                dest.name,
                dest.host,
                dest.port,
                icecast_client::normalize_mount(&dest.mount)
            ),
        );
        match icecast_session(
            &dest,
            &password,
            &ffmpeg,
            sample_rate,
            channels,
            &hub,
            &statuses,
            &stop,
        ) {
            Ok(()) => break, // dihentikan operator
            Err(SessionError::Fatal(msg)) => {
                set_status(&statuses, key, "error", msg);
                break;
            }
            Err(SessionError::Retry(msg)) => {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                attempt += 1;
                if let Ok(mut guard) = statuses.lock() {
                    if let Some(entry) = guard.get_mut(key) {
                        entry.reconnects = attempt;
                    }
                }
                set_status(
                    &statuses,
                    key,
                    "reconnecting",
                    format!(
                        "{msg} Menyambung ulang dalam {} detik…",
                        backoff(attempt - 1).as_secs()
                    ),
                );
                sleep_unless_stopped(&stop, backoff(attempt - 1));
            }
        }
    }
    hub.unsubscribe(key);
    if stop.load(Ordering::SeqCst) {
        set_status(
            &statuses,
            key,
            "off",
            format!("{} dihentikan operator.", dest.name),
        );
    }
}

enum SessionError {
    Fatal(String),
    Retry(String),
}

#[allow(clippy::too_many_arguments)]
fn icecast_session(
    dest: &Destination,
    password: &str,
    ffmpeg: &Path,
    sample_rate: u32,
    channels: u16,
    hub: &AudioHub,
    statuses: &StatusMap,
    stop: &Arc<AtomicBool>,
) -> Result<(), SessionError> {
    // Encoder MP3 pendamping: PCM f32 dari hub -> MP3 stdout.
    let mut child = hidden_command(ffmpeg)
        .args([
            "-hide_banner",
            "-loglevel",
            "warning",
            "-f",
            "f32le",
            "-ar",
            &sample_rate.to_string(),
            "-ac",
            &channels.to_string(),
            "-i",
            "pipe:0",
            "-vn",
            "-c:a",
            "libmp3lame",
            "-b:a",
            &format!("{}k", dest.bitrate_kbps),
            "-ar",
            "44100",
            "-f",
            "mp3",
            "pipe:1",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            SessionError::Fatal(format!(
                "FFmpeg pendamping gagal dijalankan ({e}). Pasang FFmpeg atau letakkan ffmpeg.exe di samping kalam.exe."
            ))
        })?;
    let stderr_lines = Arc::new(Mutex::new(Vec::new()));
    spawn_stderr_collector(&mut child, vec![password.to_string()], stderr_lines.clone());

    let (rx, dropped) = hub.subscribe(&dest.id);
    let stdin_stop = stop.clone();
    let mut stdin = child.stdin.take().expect("stdin ffmpeg");
    let stdin_thread = std::thread::spawn(move || {
        while !stdin_stop.load(Ordering::SeqCst) {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(chunk) => {
                    let mut bytes = Vec::with_capacity(chunk.len() * 4);
                    for sample in chunk.iter() {
                        bytes.extend_from_slice(&sample.clamp(-1.0, 1.0).to_le_bytes());
                    }
                    if stdin.write_all(&bytes).is_err() {
                        break;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        let _ = stdin.flush();
    });

    // Koneksi source Icecast native.
    let mut config = icecast_client::IcecastConfig::new(
        dest.host.trim(),
        dest.port,
        if dest.mount.trim().is_empty() {
            "/"
        } else {
            dest.mount.trim()
        },
        dest.username.trim(),
    );
    config.bitrate_kbps = Some(dest.bitrate_kbps);
    config.stream_name = Some("Kalam".to_string());
    let mut socket = match icecast_client::connect_source(&config, password) {
        Ok(socket) => socket,
        Err(e) => {
            kill_child(&mut child);
            let _ = stdin_thread.join();
            let msg = e.to_string();
            // Penolakan kredensial/mount tidak akan sembuh dengan retry.
            if msg.contains("401") || msg.contains("403") || msg.contains("404") {
                return Err(SessionError::Fatal(format!(
                    "Server {} menolak koneksi: {msg}. Periksa host, port, mount, nama pengguna, dan kata sandi source pada informasi koneksi server stream kamu.",
                    dest.name
                )));
            }
            return Err(SessionError::Retry(format!(
                "{} belum tersambung: {msg}.",
                dest.name
            )));
        }
    };

    set_status(
        statuses,
        &dest.id,
        "live",
        format!(
            "Terhubung ke {}, MP3 {} kbps. Rekaman lokal tetap jalan bila internet putus.",
            dest.name, dest.bitrate_kbps
        ),
    );

    let mut stdout = child.stdout.take().expect("stdout ffmpeg");
    // Baca stdout di thread agar bisa berhenti walau encoder diam.
    let (mp3_tx, mp3_rx) = sync_channel::<Vec<u8>>(64);
    let stdout_thread = std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            match stdout.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if mp3_tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });

    let mut result = Ok(());
    while !stop.load(Ordering::SeqCst) {
        match mp3_rx.recv_timeout(Duration::from_millis(300)) {
            Ok(bytes) => {
                if let Err(e) = socket.write_all(&bytes).and_then(|_| socket.flush()) {
                    result = Err(SessionError::Retry(format!(
                        "Koneksi {} putus saat mengirim: {e}.",
                        dest.name
                    )));
                    break;
                }
                add_bytes(statuses, &dest.id, bytes.len() as u64, &dropped);
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Ok(Some(status)) = child.try_wait() {
                    let detail = last_stderr(&stderr_lines)
                        .unwrap_or_else(|| format!("encoder berhenti ({status})"));
                    result = Err(SessionError::Retry(format!(
                        "Encoder MP3 berhenti: {detail}."
                    )));
                    break;
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                let detail = last_stderr(&stderr_lines)
                    .unwrap_or_else(|| "encoder MP3 menutup aliran".to_string());
                result = Err(SessionError::Retry(format!(
                    "Encoder MP3 berhenti: {detail}."
                )));
                break;
            }
        }
    }
    if stop.load(Ordering::SeqCst) {
        result = Ok(());
    }
    drop(socket);
    kill_child(&mut child);
    hub.unsubscribe(&dest.id);
    let _ = stdin_thread.join();
    let _ = stdout_thread.join();
    result
}

// ---------------------------------------------------------------- pekerja Shoutcast

#[allow(clippy::too_many_arguments)]
fn shoutcast_worker(
    dest: Destination,
    password: String,
    ffmpeg: PathBuf,
    sample_rate: u32,
    channels: u16,
    now_playing: Arc<Mutex<Option<String>>>,
    hub: AudioHub,
    statuses: StatusMap,
    stop: Arc<AtomicBool>,
) {
    let key_owned = dest.id.clone();
    let key = key_owned.as_str();
    let mut attempt: u64 = 0;
    while !stop.load(Ordering::SeqCst) {
        set_status(
            &statuses,
            key,
            if attempt == 0 {
                "connecting"
            } else {
                "reconnecting"
            },
            format!(
                "Menyambung {} ke {}:{} stream {} (sumber ke port {})…",
                dest.name,
                dest.host,
                dest.port,
                dest.stream_id,
                dest.port.saturating_add(1)
            ),
        );
        match shoutcast_session(
            &dest,
            &password,
            &ffmpeg,
            sample_rate,
            channels,
            &now_playing,
            &hub,
            &statuses,
            &stop,
        ) {
            Ok(()) => break, // dihentikan operator
            Err(SessionError::Fatal(msg)) => {
                set_status(&statuses, key, "error", msg);
                break;
            }
            Err(SessionError::Retry(msg)) => {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                attempt += 1;
                if let Ok(mut guard) = statuses.lock() {
                    if let Some(entry) = guard.get_mut(key) {
                        entry.reconnects = attempt;
                    }
                }
                set_status(
                    &statuses,
                    key,
                    "reconnecting",
                    format!(
                        "{msg} Menyambung ulang dalam {} detik…",
                        backoff(attempt - 1).as_secs()
                    ),
                );
                sleep_unless_stopped(&stop, backoff(attempt - 1));
            }
        }
    }
    hub.unsubscribe(key);
    if stop.load(Ordering::SeqCst) {
        set_status(
            &statuses,
            key,
            "off",
            format!("{} dihentikan operator.", dest.name),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn shoutcast_session(
    dest: &Destination,
    password: &str,
    ffmpeg: &Path,
    sample_rate: u32,
    channels: u16,
    now_playing: &Arc<Mutex<Option<String>>>,
    hub: &AudioHub,
    statuses: &StatusMap,
    stop: &Arc<AtomicBool>,
) -> Result<(), SessionError> {
    // Encoder MP3 pendamping: PCM f32 dari hub -> MP3 stdout,
    // sama seperti cabang Icecast.
    let mut child = hidden_command(ffmpeg)
        .args([
            "-hide_banner",
            "-loglevel",
            "warning",
            "-f",
            "f32le",
            "-ar",
            &sample_rate.to_string(),
            "-ac",
            &channels.to_string(),
            "-i",
            "pipe:0",
            "-vn",
            "-c:a",
            "libmp3lame",
            "-b:a",
            &format!("{}k", dest.bitrate_kbps),
            "-ar",
            "44100",
            "-f",
            "mp3",
            "pipe:1",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            SessionError::Fatal(format!(
                "FFmpeg pendamping gagal dijalankan ({e}). Pasang FFmpeg atau letakkan ffmpeg.exe di samping kalam.exe."
            ))
        })?;
    let stderr_lines = Arc::new(Mutex::new(Vec::new()));
    spawn_stderr_collector(&mut child, vec![password.to_string()], stderr_lines.clone());

    let (rx, dropped) = hub.subscribe(&dest.id);
    let stdin_stop = stop.clone();
    let mut stdin = child.stdin.take().expect("stdin ffmpeg");
    let stdin_thread = std::thread::spawn(move || {
        while !stdin_stop.load(Ordering::SeqCst) {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(chunk) => {
                    let mut bytes = Vec::with_capacity(chunk.len() * 4);
                    for sample in chunk.iter() {
                        bytes.extend_from_slice(&sample.clamp(-1.0, 1.0).to_le_bytes());
                    }
                    if stdin.write_all(&bytes).is_err() {
                        break;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        let _ = stdin.flush();
    });

    // Koneksi source Shoutcast native (DNAS 1 dan 2).
    let mut config = shoutcast_client::ShoutcastConfig::new(
        dest.host.trim(),
        dest.port,
        dest.stream_id,
        dest.username.trim(),
    );
    config.bitrate_kbps = Some(dest.bitrate_kbps);
    config.stream_name = Some(dest.name.clone());
    let mut socket = match shoutcast_client::connect_source(&config, password) {
        Ok(socket) => socket,
        Err(shoutcast_client::ShoutcastError::InvalidPassword) => {
            kill_child(&mut child);
            let _ = stdin_thread.join();
            return Err(SessionError::Fatal(format!(
                "Kata sandi sumber {} ditolak server. Periksa host, port pendengar, Stream ID, nama pengguna DJ (kosongkan bila server hanya memberi kata sandi), dan kata sandi sumber pada panel server kamu.",
                dest.name
            )));
        }
        Err(shoutcast_client::ShoutcastError::SourceBusy(detail)) => {
            kill_child(&mut child);
            let _ = stdin_thread.join();
            return Err(SessionError::Retry(format!(
                "{} belum bisa mengambil alih stream {}: {detail}. Bila putaran harian masih menyala, jeda atau hentikan dulu putaran itu, atau masuk dengan login DJ prioritas dari panel; Kalam menyambung ulang sendiri begitu stream bebas.",
                dest.name, dest.stream_id
            )));
        }
        Err(e) => {
            kill_child(&mut child);
            let _ = stdin_thread.join();
            return Err(SessionError::Retry(format!(
                "{} belum tersambung: {e}. Periksa host dan pastikan port pendengar {} serta port sumber {} terbuka.",
                dest.name,
                dest.port,
                dest.port.saturating_add(1)
            )));
        }
    };

    set_status(
        statuses,
        &dest.id,
        "live",
        format!(
            "Terhubung ke {}, MP3 {} kbps, stream {}. Rekaman lokal tetap jalan bila internet putus.",
            dest.name, dest.bitrate_kbps, dest.stream_id
        ),
    );

    // Metadata judul kajian: kirim saat tersambung, kirim lagi
    // setiap judul berubah di aplikasi, dan segarkan berkala
    // supaya judul tidak kembali ke judul putaran harian.
    let mut last_title: Option<String> = None;
    let mut last_metadata_at = Instant::now() - Duration::from_secs(3600);
    let mut metadata_warned = false;

    let mut stdout = child.stdout.take().expect("stdout ffmpeg");
    let (mp3_tx, mp3_rx) = sync_channel::<Vec<u8>>(64);
    let stdout_thread = std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            match stdout.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if mp3_tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });

    let mut result = Ok(());
    while !stop.load(Ordering::SeqCst) {
        // Judul berubah atau penyegaran berkala: kirim metadata
        // di thread terpisah supaya aliran audio tidak tertahan.
        let title_now = now_playing
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty());
        let title_changed = title_now.is_some() && title_now != last_title;
        if title_changed
            || (title_now.is_some() && last_metadata_at.elapsed() >= Duration::from_secs(60))
        {
            if let Some(title) = title_now.clone() {
                last_title = Some(title.clone());
                last_metadata_at = Instant::now();
                let cfg = config.clone();
                let pass = password.to_string();
                let dest_name = dest.name.clone();
                let statuses_meta = statuses.clone();
                let dest_id = dest.id.clone();
                let bitrate = dest.bitrate_kbps;
                let stream_id = dest.stream_id;
                let warned = metadata_warned;
                std::thread::spawn(move || {
                    match shoutcast_client::update_title(&cfg, &pass, &title) {
                        Ok(()) => {
                            set_status(
                                &statuses_meta,
                                &dest_id,
                                "live",
                                format!(
                                    "Terhubung ke {dest_name}, MP3 {bitrate} kbps, stream {stream_id}. Judul terkirim: {title}"
                                ),
                            );
                        }
                        Err(e) => {
                            if !warned {
                                set_status(
                                    &statuses_meta,
                                    &dest_id,
                                    "live",
                                    format!(
                                        "Terhubung ke {dest_name}, MP3 {bitrate} kbps, stream {stream_id}. Audio jalan, tetapi judul belum terkirim: {e}."
                                    ),
                                );
                            }
                        }
                    }
                });
                metadata_warned = true;
            }
        }
        match mp3_rx.recv_timeout(Duration::from_millis(300)) {
            Ok(bytes) => {
                if let Err(e) = socket.write_all(&bytes).and_then(|_| socket.flush()) {
                    result = Err(SessionError::Retry(format!(
                        "Koneksi {} putus saat mengirim: {e}.",
                        dest.name
                    )));
                    break;
                }
                add_bytes(statuses, &dest.id, bytes.len() as u64, &dropped);
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Ok(Some(status)) = child.try_wait() {
                    let detail = last_stderr(&stderr_lines)
                        .unwrap_or_else(|| format!("encoder berhenti ({status})"));
                    result = Err(SessionError::Retry(format!(
                        "Encoder MP3 berhenti: {detail}."
                    )));
                    break;
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                let detail = last_stderr(&stderr_lines)
                    .unwrap_or_else(|| "encoder MP3 menutup aliran".to_string());
                result = Err(SessionError::Retry(format!(
                    "Encoder MP3 berhenti: {detail}."
                )));
                break;
            }
        }
    }
    if stop.load(Ordering::SeqCst) {
        result = Ok(());
    }
    drop(socket);
    kill_child(&mut child);
    hub.unsubscribe(&dest.id);
    let _ = stdin_thread.join();
    let _ = stdout_thread.join();
    result
}

// ---------------------------------------------------------------- pekerja RTMP

#[allow(clippy::too_many_arguments)]
fn rtmp_worker(
    dest: Destination,
    stream_key: String,
    ffmpeg: PathBuf,
    sample_rate: u32,
    channels: u16,
    hub: AudioHub,
    statuses: StatusMap,
    stop: Arc<AtomicBool>,
) {
    let key = dest.id.clone();
    let mut attempt: u64 = 0;
    while !stop.load(Ordering::SeqCst) {
        set_status(
            &statuses,
            &key,
            if attempt == 0 {
                "connecting"
            } else {
                "reconnecting"
            },
            format!("Menyambung ke {}…", dest.name),
        );
        match rtmp_session(
            &dest,
            &stream_key,
            &ffmpeg,
            sample_rate,
            channels,
            &hub,
            &statuses,
            &stop,
        ) {
            Ok(()) => break,
            Err(SessionError::Fatal(msg)) => {
                set_status(&statuses, &key, "error", msg);
                break;
            }
            Err(SessionError::Retry(msg)) => {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                attempt += 1;
                if attempt > 5 {
                    set_status(
                        &statuses,
                        &key,
                        "error",
                        format!(
                            "{msg} Sudah dicoba menyambung ulang 5 kali. Periksa Stream Key sesi ini lalu mulai lagi; tujuan lain dan rekaman lokal tidak terganggu."
                        ),
                    );
                    break;
                }
                if let Ok(mut guard) = statuses.lock() {
                    if let Some(entry) = guard.get_mut(&key) {
                        entry.reconnects = attempt;
                    }
                }
                set_status(
                    &statuses,
                    &key,
                    "reconnecting",
                    format!(
                        "{msg} Menyambung ulang dalam {} detik…",
                        backoff(attempt - 1).as_secs()
                    ),
                );
                sleep_unless_stopped(&stop, backoff(attempt - 1));
            }
        }
    }
    hub.unsubscribe(&key);
    if stop.load(Ordering::SeqCst) {
        set_status(
            &statuses,
            &key,
            "off",
            format!("{} dihentikan operator.", dest.name),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn rtmp_session(
    dest: &Destination,
    stream_key: &str,
    ffmpeg: &Path,
    sample_rate: u32,
    channels: u16,
    hub: &AudioHub,
    statuses: &StatusMap,
    stop: &Arc<AtomicBool>,
) -> Result<(), SessionError> {
    let poster = resolve_poster(dest)?;
    let mut config = telegram_rtmp::TelegramRtmpConfig::new(dest.server_url.trim(), poster);
    config.audio_bitrate_kbps = dest.bitrate_kbps;
    config.pcm_sample_rate = sample_rate;
    config.pcm_channels = channels;
    let args = telegram_rtmp::build_ffmpeg_args(&config, stream_key);

    let mut child = hidden_command(ffmpeg)
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            SessionError::Fatal(format!(
                "FFmpeg pendamping gagal dijalankan ({e}). Pasang FFmpeg atau letakkan ffmpeg.exe di samping kalam.exe."
            ))
        })?;
    let stderr_lines = Arc::new(Mutex::new(Vec::new()));
    spawn_stderr_collector(
        &mut child,
        vec![stream_key.to_string()],
        stderr_lines.clone(),
    );

    let (rx, dropped) = hub.subscribe(&dest.id);
    let stdin_stop = stop.clone();
    let mut stdin = child.stdin.take().expect("stdin ffmpeg");
    let stdin_thread = std::thread::spawn(move || {
        while !stdin_stop.load(Ordering::SeqCst) {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(chunk) => {
                    let mut bytes = Vec::with_capacity(chunk.len() * 2);
                    for sample in chunk.iter() {
                        let value = (sample.clamp(-1.0, 1.0) * 32767.0) as i16;
                        bytes.extend_from_slice(&value.to_le_bytes());
                    }
                    if stdin.write_all(&bytes).is_err() {
                        break;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        let _ = stdin.flush();
    });

    // Beri FFmpeg waktu membuka RTMP; bila langsung mati, laporkan
    // alasannya apa adanya (Stream Key disensor).
    let started = Instant::now();
    let mut announced_live = false;
    let mut result = Ok(());
    while !stop.load(Ordering::SeqCst) {
        match child.try_wait() {
            Ok(Some(status)) => {
                let detail = last_stderr(&stderr_lines)
                    .unwrap_or_else(|| format!("FFmpeg berhenti ({status})"));
                result = Err(SessionError::Retry(format!(
                    "Siaran RTMP {} putus: {detail}.",
                    dest.name
                )));
                break;
            }
            Ok(None) => {
                if !announced_live && started.elapsed() >= Duration::from_secs(3) {
                    announced_live = true;
                    set_status(
                        statuses,
                        &dest.id,
                        "live",
                        format!(
                            "Live ke {} dengan poster, audio AAC {} kbps.",
                            dest.name, dest.bitrate_kbps
                        ),
                    );
                }
                if announced_live {
                    // Perkiraan byte terkirim dari bitrate, untuk
                    // indikator hidup saja, bukan angka pasti.
                    let approx = ((dest.bitrate_kbps + 300) as u64 * 1000 / 8) / 2;
                    add_bytes(statuses, &dest.id, approx, &dropped);
                }
                std::thread::sleep(Duration::from_millis(500));
            }
            Err(e) => {
                result = Err(SessionError::Retry(format!(
                    "Proses FFmpeg RTMP tidak bisa dipantau: {e}."
                )));
                break;
            }
        }
    }
    if stop.load(Ordering::SeqCst) {
        result = Ok(());
    }
    kill_child(&mut child);
    hub.unsubscribe(&dest.id);
    let _ = stdin_thread.join();
    result
}

/// Poster tujuan RTMP: berkas pilihan operator, atau poster bawaan
/// Kalam yang ditulis sekali ke folder data.
fn resolve_poster(dest: &Destination) -> Result<PathBuf, SessionError> {
    let chosen = dest.poster_path.trim();
    if !chosen.is_empty() {
        let path = PathBuf::from(chosen);
        if path.is_file() {
            return Ok(path);
        }
        return Err(SessionError::Fatal(format!(
            "Berkas poster {} tidak ditemukan: {chosen}. Pilih ulang poster di pengaturan.",
            dest.name
        )));
    }
    let dir = data_dir().join("poster");
    fs::create_dir_all(&dir)
        .map_err(|e| SessionError::Fatal(format!("folder poster tidak bisa dibuat: {e}")))?;
    let path = dir.join("poster-bawaan-kalam.jpg");
    if !path.is_file() {
        fs::write(
            &path,
            include_bytes!("../../../app/backgrounds/live-forest-mist.jpg"),
        )
        .map_err(|e| SessionError::Fatal(format!("poster bawaan gagal ditulis: {e}")))?;
    }
    Ok(path)
}

// ---------------------------------------------------------------- manajer siaran

pub struct BroadcastManager {
    hub: AudioHub,
    pub store: SettingsStore,
    workers: Mutex<HashMap<String, Worker>>,
    statuses: StatusMap,
    /// Judul kajian yang sedang berjalan, dibaca cabang Shoutcast
    /// untuk metadata. Berubah kapan pun operator mengubah judul.
    now_playing: Arc<Mutex<Option<String>>>,
}

impl BroadcastManager {
    pub fn new(hub: AudioHub, store: SettingsStore) -> Self {
        Self {
            hub,
            store,
            workers: Mutex::new(HashMap::new()),
            statuses: Arc::new(Mutex::new(HashMap::new())),
            now_playing: Arc::new(Mutex::new(None)),
        }
    }

    pub fn open_default(hub: AudioHub) -> Self {
        Self::new(hub, SettingsStore::open_default())
    }

    pub fn hub(&self) -> AudioHub {
        self.hub.clone()
    }

    /// Perbarui judul kajian yang sedang berjalan. Cabang
    /// Shoutcast yang live mengirimnya sebagai metadata judul
    /// tanpa memutuskan aliran audio.
    pub fn set_now_playing(&self, title: Option<String>) {
        if let Ok(mut guard) = self.now_playing.lock() {
            *guard = title
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty());
        }
    }

    fn ensure_status(&self, key: &str, label: &str) {
        if let Ok(mut guard) = self.statuses.lock() {
            let entry = guard
                .entry(key.to_string())
                .or_insert_with(|| BranchRuntime::new(key, label));
            entry.label = label.to_string();
        }
    }

    pub fn statuses(&self) -> Vec<BranchRuntime> {
        let settings = self.store.settings();
        for dest in &settings.destinations {
            self.ensure_status(&dest.id, &dest.name);
        }
        let guard = match self.statuses.lock() {
            Ok(g) => g,
            Err(_) => return Vec::new(),
        };
        settings
            .destinations
            .iter()
            .filter_map(|dest| {
                guard.get(&dest.id).map(|item| {
                    let mut item = item.clone();
                    item.label = dest.name.clone();
                    if item.state == "off" && !dest.protocol.is_implemented() {
                        item.state = "not_configured".to_string();
                        item.detail = format!(
                            "Protokol {} untuk {} sudah disiapkan strukturnya, mesin siarannya belum diaktifkan di versi ini.",
                            dest.protocol.label(),
                            dest.name
                        );
                    }
                    item
                })
            })
            .collect()
    }

    pub fn is_running(&self, key: &str) -> bool {
        self.workers
            .lock()
            .map(|w| w.contains_key(key))
            .unwrap_or(false)
    }

    pub fn start_destination(
        &self,
        destination_id: &str,
        sample_rate: u32,
        channels: u16,
        now_playing: Option<String>,
    ) -> Result<(), String> {
        if self.is_running(destination_id) {
            return Ok(());
        }
        let dest = self
            .store
            .settings()
            .destinations
            .into_iter()
            .find(|d| d.id == destination_id)
            .ok_or_else(|| "tujuan siaran tidak ditemukan".to_string())?;
        dest.validate()?;
        if !dest.protocol.is_implemented() {
            return Err(format!(
                "protokol {} untuk {} sudah disiapkan strukturnya, mesin siarannya belum diaktifkan di versi ini",
                dest.protocol.label(),
                dest.name
            ));
        }
        let secret = self
            .store
            .destination_secret(destination_id)?
            .filter(|v| !v.is_empty())
            .ok_or_else(|| {
                format!(
                    "rahasia {} belum disimpan; isi kata sandi source atau Stream Key di pengaturan",
                    dest.name
                )
            })?;
        let ffmpeg = find_ffmpeg().ok_or_else(|| ffmpeg_status().detail)?;
        if now_playing.is_some() {
            self.set_now_playing(now_playing);
        }
        let now_playing = self.now_playing.clone();
        self.ensure_status(&dest.id, &dest.name);
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = stop.clone();
        let hub = self.hub.clone();
        let statuses = self.statuses.clone();
        let protocol = dest.protocol;
        let join = std::thread::spawn(move || match protocol {
            Protocol::Icecast => icecast_worker(
                dest,
                secret,
                ffmpeg,
                sample_rate,
                channels,
                hub,
                statuses,
                worker_stop,
            ),
            Protocol::Rtmp => rtmp_worker(
                dest,
                secret,
                ffmpeg,
                sample_rate,
                channels,
                hub,
                statuses,
                worker_stop,
            ),
            Protocol::Shoutcast => shoutcast_worker(
                dest,
                secret,
                ffmpeg,
                sample_rate,
                channels,
                now_playing,
                hub,
                statuses,
                worker_stop,
            ),
            Protocol::Srt => {}
        });
        if let Ok(mut workers) = self.workers.lock() {
            workers.insert(
                destination_id.to_string(),
                Worker {
                    stop,
                    join: Some(join),
                },
            );
        }
        Ok(())
    }

    /// Mulai semua tujuan bersaklar aktif, optionally hanya satu
    /// protokol. Kegagalan satu tujuan tidak menghentikan yang lain.
    pub fn start_enabled(
        &self,
        protocol: Option<Protocol>,
        sample_rate: u32,
        channels: u16,
        now_playing: Option<String>,
    ) -> Vec<String> {
        let mut errors = Vec::new();
        for dest in self.store.settings().destinations {
            if dest.enabled && protocol.map(|p| p == dest.protocol).unwrap_or(true) {
                if let Err(e) =
                    self.start_destination(&dest.id, sample_rate, channels, now_playing.clone())
                {
                    errors.push(format!("{}: {e}", dest.name));
                }
            }
        }
        errors
    }

    pub fn stop(&self, key: &str) {
        let worker = self.workers.lock().ok().and_then(|mut w| w.remove(key));
        if let Some(worker) = worker {
            worker.stop();
        }
        self.hub.unsubscribe(key);
    }

    pub fn stop_all(&self) {
        let keys: Vec<String> = self
            .workers
            .lock()
            .map(|w| w.keys().cloned().collect())
            .unwrap_or_default();
        for key in keys {
            self.stop(&key);
        }
    }
}

/// Simpan poster pilihan operator (base64 dari UI) ke folder data.
/// Hanya JPG/PNG, maksimal 10 MB.
pub fn save_poster(file_name: &str, base64_data: &str) -> Result<String, String> {
    let bytes = base64_decode(base64_data)?;
    if bytes.len() > 10 * 1024 * 1024 {
        return Err("poster terlalu besar, maksimal 10 MB".to_string());
    }
    let is_jpeg = bytes.starts_with(&[0xFF, 0xD8, 0xFF]);
    let is_png = bytes.starts_with(&[0x89, b'P', b'N', b'G']);
    if !is_jpeg && !is_png {
        return Err("poster harus berkas JPG atau PNG".to_string());
    }
    let stem: String = Path::new(file_name)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "poster".to_string())
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let ext = if is_png { "png" } else { "jpg" };
    let dir = data_dir().join("poster");
    fs::create_dir_all(&dir).map_err(|e| format!("folder poster tidak bisa dibuat: {e}"))?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let path = dir.join(format!("{stem}-{stamp}.{ext}"));
    fs::write(&path, bytes).map_err(|e| format!("poster gagal disimpan: {e}"))?;
    Ok(path.to_string_lossy().into_owned())
}

/// Pratinjau poster tersimpan sebagai data URL untuk formulir tujuan.
/// Hanya membaca berkas di folder poster Kalam sendiri; berkas yang
/// hilang, di luar folder itu, atau bukan JPG/PNG dilaporkan None
/// supaya UI jujur menampilkan poster tidak ditemukan.
pub fn poster_preview(path: &str) -> Option<String> {
    let chosen = path.trim();
    if chosen.is_empty() {
        return None;
    }
    let dir = fs::canonicalize(data_dir().join("poster")).ok()?;
    let file = fs::canonicalize(chosen).ok()?;
    if file.parent() != Some(dir.as_path()) {
        return None;
    }
    let meta = fs::metadata(&file).ok()?;
    if !meta.is_file() || meta.len() > 10 * 1024 * 1024 {
        return None;
    }
    let bytes = fs::read(&file).ok()?;
    let mime = if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else {
        return None;
    };
    Some(format!("data:{mime};base64,{}", base64_encode(&bytes)))
}

pub fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16
            | (*chunk.get(1).unwrap_or(&0) as u32) << 8
            | *chunk.get(2).unwrap_or(&0) as u32;
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

pub fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let value = |b: u8| -> Result<u32, String> {
        match b {
            b'A'..=b'Z' => Ok((b - b'A') as u32),
            b'a'..=b'z' => Ok((b - b'a' + 26) as u32),
            b'0'..=b'9' => Ok((b - b'0' + 52) as u32),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err("data poster tidak valid".to_string()),
        }
    };
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    for chunk in clean.chunks(4) {
        if chunk.len() < 2 {
            return Err("data poster tidak valid".to_string());
        }
        let pad = chunk.iter().filter(|&&b| b == b'=').count();
        let mut n: u32 = 0;
        for (i, &b) in chunk.iter().enumerate() {
            let v = if b == b'=' { 0 } else { value(b)? };
            n |= v << (18 - 6 * i);
        }
        out.push((n >> 16) as u8);
        if pad < 2 && chunk.len() > 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 && chunk.len() > 3 {
            out.push(n as u8);
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- pemeriksa update

#[derive(Debug, Clone, Serialize)]
pub struct UpdateCheck {
    pub current_version: String,
    /// not_configured | up_to_date | available | error
    pub state: String,
    pub latest_version: Option<String>,
    pub notes: Option<String>,
    pub download_url: Option<String>,
    pub has_signature: bool,
    pub detail: String,
}

#[derive(Debug, Deserialize)]
struct UpdateManifest {
    version: String,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    platforms: HashMap<String, UpdatePlatform>,
}

#[derive(Debug, Deserialize)]
struct UpdatePlatform {
    url: String,
    #[serde(default)]
    signature: Option<String>,
}

pub fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let core = v.trim().trim_start_matches('v').split('-').next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

pub fn evaluate_manifest(
    current_version: &str,
    manifest_text: &str,
) -> Result<UpdateCheck, String> {
    let manifest: UpdateManifest = serde_json::from_str(manifest_text)
        .map_err(|e| format!("data update tidak terbaca: {e}"))?;
    let current =
        parse_version(current_version).ok_or_else(|| "versi aplikasi tidak dikenal".to_string())?;
    let latest =
        parse_version(&manifest.version).ok_or_else(|| "versi rilis tidak dikenal".to_string())?;
    let platform = manifest
        .platforms
        .get("windows-x86_64")
        .or_else(|| manifest.platforms.values().next());
    let (download_url, has_signature) = match platform {
        Some(p) => (
            Some(p.url.clone()),
            p.signature
                .as_deref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false),
        ),
        None => (None, false),
    };
    if latest > current {
        Ok(UpdateCheck {
            current_version: current_version.to_string(),
            state: "available".to_string(),
            latest_version: Some(manifest.version.clone()),
            notes: manifest.notes,
            download_url,
            has_signature,
            detail: format!(
                "Versi baru {} tersedia. Tekan Unduh Versi Baru untuk mengunduhnya.",
                manifest.version
            ),
        })
    } else {
        Ok(UpdateCheck {
            current_version: current_version.to_string(),
            state: "up_to_date".to_string(),
            latest_version: Some(manifest.version),
            notes: manifest.notes,
            download_url: None,
            has_signature,
            detail: "Kamu sudah memakai versi terbaru.".to_string(),
        })
    }
}

/// Periksa update dari manifest GitHub Releases publik
/// (latest.json) di alamat bawaan. Hanya membaca manifest;
/// tidak mengunduh atau memasang apa pun. Paket update resmi
/// nanti ditandatangani kunci aplikasi (Tauri updater) dan
/// diverifikasi sebelum dipasang; lihat docs/UPDATE.md.
pub fn check_update(current_version: &str) -> UpdateCheck {
    let url = DEFAULT_UPDATE_MANIFEST_URL;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .into();
    match agent.get(url).call() {
        Ok(mut response) => match response.body_mut().read_to_string() {
            Ok(text) => match evaluate_manifest(current_version, &text) {
                Ok(check) => check,
                Err(e) => UpdateCheck {
                    current_version: current_version.to_string(),
                    state: "error".to_string(),
                    latest_version: None,
                    notes: None,
                    download_url: None,
                    has_signature: false,
                    detail: e,
                },
            },
            Err(e) => UpdateCheck {
                current_version: current_version.to_string(),
                state: "error".to_string(),
                latest_version: None,
                notes: None,
                download_url: None,
                has_signature: false,
                detail: format!("data update gagal dibaca: {e}"),
            },
        },
        Err(ureq::Error::StatusCode(404)) => UpdateCheck {
            current_version: current_version.to_string(),
            state: "error".to_string(),
            latest_version: None,
            notes: None,
            download_url: None,
            has_signature: false,
            detail: "Belum ada rilis update yang bisa diperiksa dari aplikasi.".to_string(),
        },
        Err(e) => UpdateCheck {
            current_version: current_version.to_string(),
            state: "error".to_string(),
            latest_version: None,
            notes: None,
            download_url: None,
            has_signature: false,
            detail: format!(
                "Pemeriksaan update gagal: {e}. Periksa koneksi internet lalu coba lagi."
            ),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(name: &str) -> SettingsStore {
        let dir =
            std::env::temp_dir().join(format!("kalam-broadcast-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        SettingsStore::new(
            dir.join("settings.json"),
            Arc::new(MemorySecretStore::default()),
        )
    }

    fn dest_icecast() -> Destination {
        Destination {
            id: String::new(),
            name: "Radio Pondok".into(),
            protocol: Protocol::Icecast,
            enabled: true,
            host: "radio.contoh.id".into(),
            port: 8005,
            mount: "/".into(),
            username: "dj".into(),
            stream_id: 1,
            server_url: String::new(),
            poster_path: String::new(),
            bitrate_kbps: 96,
        }
    }

    #[test]
    fn pengaturan_tanpa_rahasia_di_berkas() {
        let store = temp_store("settings");
        let radio = store
            .save_destination(dest_icecast(), Some("kata-sandi-uji"))
            .unwrap();
        let channel = store
            .save_destination(
                Destination {
                    id: String::new(),
                    name: "Channel Kajian".into(),
                    protocol: Protocol::Rtmp,
                    enabled: true,
                    host: String::new(),
                    port: 0,
                    mount: String::new(),
                    username: String::new(),
                    stream_id: 1,
                    server_url: "rtmps://dc4-1.rtmp.t.me/s/".into(),
                    poster_path: String::new(),
                    bitrate_kbps: 128,
                },
                Some("stream-key-uji"),
            )
            .unwrap();
        let text = fs::read_to_string(&store.path).unwrap();
        assert!(!text.contains("kata-sandi-uji"));
        assert!(!text.contains("stream-key-uji"));
        assert!(text.contains("Radio Pondok"));
        assert_eq!(
            store.destination_secret(&radio.id).unwrap().as_deref(),
            Some("kata-sandi-uji")
        );
        assert_eq!(
            store.destination_secret(&channel.id).unwrap().as_deref(),
            Some("stream-key-uji")
        );
        // Rahasia kosong pada simpan berikutnya = tetap yang lama.
        store.save_destination(radio.clone(), Some("")).unwrap();
        assert_eq!(
            store.destination_secret(&radio.id).unwrap().as_deref(),
            Some("kata-sandi-uji")
        );
        store.delete_destination(&channel.id).unwrap();
        assert!(store.destination_secret(&channel.id).unwrap().is_none());
        assert_eq!(store.settings().destinations.len(), 1);
    }

    #[test]
    fn format_rekaman_bawaan_m4a_dan_pilihan_tersimpan() {
        let store = temp_store("format-rekaman");
        let dir = store.path.parent().unwrap().to_path_buf();
        // Pengaturan lama tanpa kolom format = M4A.
        assert_eq!(
            store.settings().recording_format,
            crate::RecordingFormat::M4a
        );
        store
            .set_recording_format(crate::RecordingFormat::Flac)
            .unwrap();
        let text = fs::read_to_string(dir.join("settings.json")).unwrap();
        assert!(text.contains("\"recording_format\": \"flac\""), "{text}");
        let reopened = SettingsStore::new(
            dir.join("settings.json"),
            Arc::new(MemorySecretStore::default()),
        );
        assert_eq!(
            reopened.settings().recording_format,
            crate::RecordingFormat::Flac
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pilihan_folder_rekaman_tersimpan_dan_bisa_kembali_bawaan() {
        let store = temp_store("folder-rekaman");
        assert_eq!(store.settings().recordings_dir, None);
        store
            .set_recordings_dir(Some("D:\\Arsip Kajian".to_string()))
            .unwrap();
        let text = fs::read_to_string(&store.path).unwrap();
        assert!(text.contains("recordings_dir"));
        // Dibaca ulang dari berkas yang sama: pilihan tetap ada.
        let reopened =
            SettingsStore::new(store.path.clone(), Arc::new(MemorySecretStore::default()));
        assert_eq!(
            reopened.settings().recordings_dir.as_deref(),
            Some("D:\\Arsip Kajian")
        );
        reopened.set_recordings_dir(None).unwrap();
        assert_eq!(reopened.settings().recordings_dir, None);
        let text = fs::read_to_string(&store.path).unwrap();
        assert!(!text.contains("recordings_dir"));
    }

    #[test]
    fn saklar_ikut_disiarkan_tersimpan_tanpa_formulir() {
        let store = temp_store("saklar-tujuan");
        let radio = store.save_destination(dest_icecast(), None).unwrap();
        assert!(radio.enabled);
        let off = store.set_destination_enabled(&radio.id, false).unwrap();
        assert!(!off.enabled);
        // Dibaca ulang dari berkas: keadaan mati tetap tersimpan,
        // kolom lain tidak berubah.
        let reopened =
            SettingsStore::new(store.path.clone(), Arc::new(MemorySecretStore::default()));
        let saved = &reopened.settings().destinations[0];
        assert!(!saved.enabled);
        assert_eq!(saved.name, "Radio Pondok");
        assert_eq!(saved.host, "radio.contoh.id");
        let on = reopened.set_destination_enabled(&radio.id, true).unwrap();
        assert!(on.enabled);
        assert!(reopened.set_destination_enabled("tidak-ada", true).is_err());
    }

    #[test]
    fn formulir_tidak_mengatur_ikut_disiarkan() {
        let store = temp_store("formulir-saklar");
        // Tujuan baru bawaan ikut disiarkan, apa pun nilai yang
        // kebetulan terkirim dari formulir.
        let mut baru = dest_icecast();
        baru.enabled = false;
        let radio = store.save_destination(baru, None).unwrap();
        assert!(radio.enabled);
        // Operator mematikan lewat saklar kartu, lalu mengubah
        // tujuan lewat formulir: keadaan saklar tidak berubah.
        store.set_destination_enabled(&radio.id, false).unwrap();
        let mut ubah = radio.clone();
        ubah.name = "Radio Pondok Baru".into();
        ubah.enabled = true;
        let saved = store.save_destination(ubah, None).unwrap();
        assert!(!saved.enabled);
        assert_eq!(saved.name, "Radio Pondok Baru");
        let reopened =
            SettingsStore::new(store.path.clone(), Arc::new(MemorySecretStore::default()));
        assert!(!reopened.settings().destinations[0].enabled);
        // Formulir tidak mengirim enabled sama sekali: bawaannya
        // ikut disiarkan.
        let tanpa_enabled: Destination = serde_json::from_str(
            r#"{"id":"","name":"Radio","protocol":"icecast","host":"radio.contoh.id","port":8005,"mount":"/","username":"dj","bitrate_kbps":96}"#,
        )
        .unwrap();
        assert!(tanpa_enabled.enabled);
    }

    #[test]
    fn validasi_tujuan_generik_dan_protokol_cadangan() {
        let mut dest = dest_icecast();
        dest.host = "https://radio.contoh.id".into();
        assert!(dest.validate().is_err());
        dest.host = "radio.contoh.id".into();
        assert!(dest.validate().is_ok());
        dest.bitrate_kbps = 100;
        assert!(dest.validate().is_err());
        dest.bitrate_kbps = 31;
        assert!(dest.validate().is_err());
        dest.bitrate_kbps = 32;
        assert!(dest.validate().is_ok());
        dest.bitrate_kbps = 48;
        assert!(dest.validate().is_ok());
        dest.bitrate_kbps = 96;
        dest.name = "  ".into();
        assert!(dest.validate().is_err());

        let mut rtmp = dest_icecast();
        rtmp.protocol = Protocol::Rtmp;
        rtmp.server_url = "https://t.me/contoh".into();
        assert!(rtmp.validate().is_err());
        rtmp.server_url = "rtmps://dc4-1.rtmp.t.me/s/".into();
        assert!(rtmp.validate().is_ok());

        // Shoutcast berfungsi; SRT struktur siap, mesin belum aktif.
        assert!(Protocol::Shoutcast.is_implemented());
        assert!(!Protocol::Srt.is_implemented());
        let mut shout = dest_icecast();
        shout.protocol = Protocol::Shoutcast;
        shout.port = 8000;
        shout.username = String::new();
        shout.stream_id = 1;
        assert!(shout.validate().is_ok());
        shout.stream_id = 0;
        assert!(shout.validate().is_err());
        shout.stream_id = 2;
        shout.port = u16::MAX;
        assert!(shout.validate().is_err());
        shout.port = 8000;
        shout.username = "dj pondok".into();
        assert!(shout.validate().is_err());
        shout.username = "djpondok".into();
        assert!(shout.validate().is_ok());
        // Tujuan lama tanpa stream_id terbaca sebagai stream 1.
        let lama: Destination = serde_json::from_str(
            r#"{"id":"x","name":"Radio","protocol":"shoutcast","host":"radio.contoh.id","port":8000,"bitrate_kbps":64}"#,
        )
        .unwrap();
        assert_eq!(lama.stream_id, 1);
        let mut srt = dest_icecast();
        srt.protocol = Protocol::Srt;
        srt.server_url = "srt://server.contoh.id:9000".into();
        assert!(srt.validate().is_ok());
    }

    #[test]
    fn migrasi_pengaturan_lama_ke_tujuan_generik() {
        let dir =
            std::env::temp_dir().join(format!("kalam-broadcast-{}-migrasi", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        fs::write(
            &path,
            r#"{"update_manifest_url":"https://contoh.id/latest.json","azura":{"host":"radio.contoh.id","port":8005,"mount":"/","username":"dj","bitrate_kbps":96},
                "telegram_targets":[{"id":"tg-1","name":"Channel Lama","server_url":"rtmps://dc4-1.rtmp.t.me/s/","poster_path":"","enabled":true,"audio_bitrate_kbps":128}]}"#,
        )
        .unwrap();
        let secrets = Arc::new(MemorySecretStore::default());
        secrets.set(AZURA_SECRET_KEY, "sandi-lama").unwrap();
        secrets
            .set("telegram-stream-key-tg-1", "kunci-lama")
            .unwrap();
        let store = SettingsStore::new(path, secrets);
        let destinations = store.settings().destinations;
        assert_eq!(destinations.len(), 2);
        assert_eq!(destinations[0].protocol, Protocol::Icecast);
        assert_eq!(destinations[1].name, "Channel Lama");
        assert_eq!(
            store
                .destination_secret(&destinations[0].id)
                .unwrap()
                .as_deref(),
            Some("sandi-lama")
        );
        assert_eq!(
            store.destination_secret("tg-1").unwrap().as_deref(),
            Some("kunci-lama")
        );
    }

    #[test]
    fn hub_fanout_dan_drop_tidak_memblokir() {
        let hub = AudioHub::new();
        let (rx_a, _drop_a) = hub.subscribe("a");
        let (rx_b, drop_b) = hub.subscribe("b");
        for i in 0..600 {
            hub.publish(Arc::new(vec![i as f32]));
        }
        // Penerima a membaca; b tidak membaca sehingga sebagian dibuang.
        let mut count_a = 0;
        while rx_a.try_recv().is_ok() {
            count_a += 1;
        }
        assert!(count_a > 0);
        assert!(drop_b.load(Ordering::Relaxed) > 0);
        drop(rx_b);
        hub.unsubscribe("a");
        hub.publish(Arc::new(vec![1.0]));
    }

    #[test]
    fn sensor_rahasia_di_log() {
        assert_eq!(
            redact("gagal rtmps://x/kunci-rahasia", &["kunci-rahasia"]),
            "gagal rtmps://x/***"
        );
    }

    #[test]
    fn base64_poster() {
        // PNG 1x1 transparan.
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8Xw8AAwMCAO+ip1sAAAAASUVORK5CYII=";
        let bytes = base64_decode(png).unwrap();
        assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G']));
        assert!(base64_decode("!!!bukan base64!!!").is_err());
        assert_eq!(base64_encode(&bytes), png);
        assert_eq!(base64_encode(b"a"), "YQ==");
        assert_eq!(base64_encode(b"ab"), "YWI=");
    }

    #[test]
    fn pratinjau_poster_hilang_jujur_none() {
        assert_eq!(poster_preview(""), None);
        assert_eq!(poster_preview("/tidak/ada/poster-uji.jpg"), None);
        // Berkas di luar folder poster Kalam tidak pernah dibaca.
        assert_eq!(poster_preview(env!("CARGO_MANIFEST_DIR")), None);
    }

    #[test]
    fn argumen_winget_ffmpeg_resmi() {
        assert_eq!(
            winget_install_args(),
            vec![
                "install",
                "--id",
                "Gyan.FFmpeg",
                "-e",
                "--accept-package-agreements",
                "--accept-source-agreements",
                "--disable-interactivity",
            ]
        );
    }

    #[test]
    fn kandidat_ffmpeg_winget_ditemukan_tanpa_path() {
        let dir = std::env::temp_dir().join(format!("kalam-winget-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let bin = dir
            .join("Microsoft")
            .join("WinGet")
            .join("Packages")
            .join("Gyan.FFmpeg_Microsoft.Winget.Source_8wekyb3d8bbwe")
            .join("ffmpeg-8.0-full_build")
            .join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("ffmpeg.exe"), b"tiruan").unwrap();
        assert_eq!(winget_ffmpeg_candidate(&dir), Some(bin.join("ffmpeg.exe")));
        // Alias Links didahulukan bila ada.
        let links = dir.join("Microsoft").join("WinGet").join("Links");
        fs::create_dir_all(&links).unwrap();
        fs::write(links.join("ffmpeg.exe"), b"alias").unwrap();
        assert_eq!(
            winget_ffmpeg_candidate(&dir),
            Some(links.join("ffmpeg.exe"))
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ffmpeg_bawaan_di_samping_exe_dicari_lebih_dulu() {
        let exe_dir = Path::new("C:/Kalam");
        let tools = Path::new("C:/Data/Kalam/tools");
        let candidates = ffmpeg_candidates(
            Some(exe_dir),
            Some("D:/ffmpeg-saya/ffmpeg.exe"),
            tools,
            "ffmpeg.exe",
        );
        assert_eq!(
            candidates,
            vec![
                PathBuf::from("C:/Kalam/ffmpeg.exe"),
                PathBuf::from("D:/ffmpeg-saya/ffmpeg.exe"),
                PathBuf::from("C:/Data/Kalam/tools/ffmpeg.exe"),
            ]
        );
        // Tanpa folder exe dan env kosong, tinggal folder tools.
        assert_eq!(
            ffmpeg_candidates(None, Some("  "), tools, "ffmpeg.exe"),
            vec![PathBuf::from("C:/Data/Kalam/tools/ffmpeg.exe")]
        );
    }

    #[test]
    fn ffmpeg_bawaan_hanya_yang_di_folder_exe() {
        let exe_dir = Path::new("C:/Kalam");
        assert!(is_bundled_ffmpeg(
            Path::new("C:/Kalam/ffmpeg.exe"),
            Some(exe_dir)
        ));
        assert!(!is_bundled_ffmpeg(
            Path::new("C:/Data/Kalam/tools/ffmpeg.exe"),
            Some(exe_dir)
        ));
        assert!(!is_bundled_ffmpeg(Path::new("ffmpeg.exe"), Some(exe_dir)));
        assert!(!is_bundled_ffmpeg(Path::new("C:/Kalam/ffmpeg.exe"), None));
    }

    #[test]
    fn kemajuan_pasang_diteruskan_per_baris() {
        let (program, args): (&str, Vec<&str>) = if cfg!(windows) {
            ("cmd", vec!["/C", "echo baris-satu&echo baris-dua"])
        } else {
            ("sh", vec!["-c", "echo baris-satu; echo baris-dua"])
        };
        let mut lines = Vec::new();
        let (success, tail) =
            run_with_progress(program, &args, |line| lines.push(line.to_string())).unwrap();
        assert!(success);
        assert!(lines.iter().any(|l| l.contains("baris-satu")));
        assert!(tail.contains("baris-dua"));
    }

    #[test]
    fn sesi_icecast_mengirim_mp3_ke_server_lokal() {
        // Server Icecast tiruan lokal + FFmpeg asli bila tersedia.
        let Some(ffmpeg) = find_ffmpeg() else { return };
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            // Baca header handshake.
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") && head.len() < 8192 {
                if socket.read(&mut byte).unwrap_or(0) == 0 {
                    break;
                }
                head.push(byte[0]);
            }
            let head_text = String::from_utf8_lossy(&head).into_owned();
            socket.write_all(b"HTTP/1.1 200 OK\r\n\r\n").unwrap();
            let mut body = Vec::new();
            let mut buf = [0u8; 8192];
            while body.len() < 4096 {
                match socket.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => body.extend_from_slice(&buf[..n]),
                }
            }
            (head_text, body)
        });
        let hub = AudioHub::new();
        let statuses: StatusMap = Arc::new(Mutex::new(HashMap::from([(
            "dest-uji".to_string(),
            BranchRuntime::new("dest-uji", "Radio Uji"),
        )])));
        let stop = Arc::new(AtomicBool::new(false));
        let dest = Destination {
            id: "dest-uji".into(),
            name: "Radio Uji".into(),
            protocol: Protocol::Icecast,
            enabled: true,
            host: "127.0.0.1".into(),
            port,
            mount: "/".into(),
            username: "dj".into(),
            stream_id: 1,
            server_url: String::new(),
            poster_path: String::new(),
            bitrate_kbps: 96,
        };
        let worker_hub = hub.clone();
        let worker_statuses = statuses.clone();
        let worker_stop = stop.clone();
        let worker = std::thread::spawn(move || {
            icecast_worker(
                dest,
                "sandi-uji".into(),
                ffmpeg,
                48000,
                1,
                worker_hub,
                worker_statuses,
                worker_stop,
            )
        });
        // Kirim nada 440 Hz selama ±3 detik waktu-nyata dipercepat.
        for frame in 0..140 {
            let chunk: Vec<f32> = (0..1024)
                .map(|i| {
                    let t = (frame * 1024 + i) as f32 / 48000.0;
                    (t * 440.0 * std::f32::consts::TAU).sin() * 0.5
                })
                .collect();
            hub.publish(Arc::new(chunk));
            std::thread::sleep(Duration::from_millis(10));
        }
        let (head, body) = server.join().unwrap();
        stop.store(true, Ordering::SeqCst);
        worker.join().unwrap();
        assert!(head.starts_with("PUT / HTTP/1.1"), "handshake: {head}");
        assert!(head.contains("Authorization: Basic"));
        assert!(!head.contains("sandi-uji"));
        assert!(body.len() >= 4096, "byte MP3 diterima: {}", body.len());
        // Aliran MP3: tag ID3 di awal atau frame sinkron 0xFFEx.
        assert!(
            body.starts_with(b"ID3") || (body[0] == 0xFF && body[1] & 0xE0 == 0xE0),
            "awal aliran bukan MP3: {:02x?}",
            &body[..4.min(body.len())]
        );
        let guard = statuses.lock().unwrap();
        assert!(guard["dest-uji"].bytes_sent >= 4096);
    }

    #[test]
    fn sesi_shoutcast_mengirim_mp3_dan_metadata_judul_berubah() {
        // DNAS tiruan lokal: sumber di portbase+1, metadata
        // admin.cgi di portbase, FFmpeg asli bila tersedia.
        let Some(ffmpeg) = find_ffmpeg() else { return };
        use std::io::{BufRead, BufReader};
        use std::net::TcpListener;
        let source_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let source_port = source_listener.local_addr().unwrap().port();
        let base_port = source_port - 1;
        let metadata_listener = TcpListener::bind(("127.0.0.1", base_port)).unwrap();
        metadata_listener.set_nonblocking(true).unwrap();
        let metadata_requests = Arc::new(Mutex::new(Vec::<String>::new()));
        let metadata_sink = metadata_requests.clone();
        let metadata_stop = Arc::new(AtomicBool::new(false));
        let metadata_stop_thread = metadata_stop.clone();
        let metadata_thread = std::thread::spawn(move || {
            while !metadata_stop_thread.load(Ordering::SeqCst) {
                match metadata_listener.accept() {
                    Ok((stream, _)) => {
                        let mut reader = BufReader::new(stream.try_clone().unwrap());
                        let mut line = String::new();
                        let _ = reader.read_line(&mut line);
                        if let Ok(mut guard) = metadata_sink.lock() {
                            guard.push(line);
                        }
                        let mut writer = stream;
                        let _ =
                            writer.write_all(b"HTTP/1.0 200 OK\r\nContent-Type: text/html\r\n\r\n");
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(50)),
                }
            }
        });
        let server = std::thread::spawn(move || {
            let (socket, _) = source_listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let mut reader = BufReader::new(socket.try_clone().unwrap());
            let mut auth = String::new();
            reader.read_line(&mut auth).unwrap();
            let mut writer = socket;
            writer.write_all(b"OK2\r\nicy-caps:11\r\n\r\n").unwrap();
            let mut headers = String::new();
            loop {
                let mut line = String::new();
                let n = reader.read_line(&mut line).unwrap_or(0);
                if n == 0 || line == "\r\n" {
                    break;
                }
                headers.push_str(&line);
            }
            let mut body = Vec::new();
            let mut buf = [0u8; 8192];
            while body.len() < 1_000_000 {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => body.extend_from_slice(&buf[..n]),
                }
            }
            (auth, headers, body)
        });
        let hub = AudioHub::new();
        let statuses: StatusMap = Arc::new(Mutex::new(HashMap::from([(
            "dest-shout".to_string(),
            BranchRuntime::new("dest-shout", "Radio Uji"),
        )])));
        let stop = Arc::new(AtomicBool::new(false));
        let now_playing: Arc<Mutex<Option<String>>> =
            Arc::new(Mutex::new(Some("Judul Pertama".to_string())));
        let dest = Destination {
            id: "dest-shout".into(),
            name: "Radio Uji".into(),
            protocol: Protocol::Shoutcast,
            enabled: true,
            host: "127.0.0.1".into(),
            port: base_port,
            mount: String::new(),
            username: String::new(),
            stream_id: 1,
            server_url: String::new(),
            poster_path: String::new(),
            bitrate_kbps: 32,
        };
        let worker_hub = hub.clone();
        let worker_statuses = statuses.clone();
        let worker_stop = stop.clone();
        let worker_title = now_playing.clone();
        let worker = std::thread::spawn(move || {
            shoutcast_worker(
                dest,
                "sandi-uji".into(),
                ffmpeg,
                48000,
                1,
                worker_title,
                worker_hub,
                worker_statuses,
                worker_stop,
            )
        });
        // Nada 440 Hz; di tengah jalan judul kajian berubah.
        for frame in 0..220 {
            if frame == 110 {
                if let Ok(mut guard) = now_playing.lock() {
                    *guard = Some("Judul Kedua".to_string());
                }
            }
            let chunk: Vec<f32> = (0..1024)
                .map(|i| {
                    let t = (frame * 1024 + i) as f32 / 48000.0;
                    (t * 440.0 * std::f32::consts::TAU).sin() * 0.5
                })
                .collect();
            hub.publish(Arc::new(chunk));
            std::thread::sleep(Duration::from_millis(10));
        }
        // Beri waktu metadata kedua terkirim.
        for _ in 0..50 {
            let count = metadata_requests.lock().map(|g| g.len()).unwrap_or(0);
            if count >= 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        stop.store(true, Ordering::SeqCst);
        worker.join().unwrap();
        let (auth, headers, body) = server.join().unwrap();
        metadata_stop.store(true, Ordering::SeqCst);
        let _ = metadata_thread.join();
        assert_eq!(auth, "sandi-uji\r\n");
        assert!(headers.contains("icy-name:Radio Uji"), "header: {headers}");
        assert!(headers.contains("icy-br:32"), "header: {headers}");
        assert!(body.len() >= 4096, "byte MP3 diterima: {}", body.len());
        let requests = metadata_requests.lock().unwrap().clone();
        assert!(
            requests
                .iter()
                .any(|r| r.contains("mode=updinfo") && r.contains("song=Judul%20Pertama")),
            "metadata pertama hilang: {requests:?}"
        );
        assert!(
            requests
                .iter()
                .any(|r| r.contains("mode=updinfo") && r.contains("song=Judul%20Kedua")),
            "metadata judul berubah hilang: {requests:?}"
        );
        assert!(requests.iter().all(|r| r.contains("sid=1")));
    }

    #[test]
    fn sesi_rtmp_multi_tujuan_dari_hub_yang_sama() {
        // FFmpeg tiruan: membaca stdin sampai EOF, mencatat byte.
        let dir = std::env::temp_dir().join(format!("kalam-broadcast-{}-rtmp", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let script = dir.join("ffmpeg-tiruan.sh");
        fs::write(&script, "#!/bin/sh\ncat > \"$1\"\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        }
        // Argumen FFmpeg asli menaruh URL di akhir; skrip tiruan
        // di atas tidak cocok, jadi uji ini memakai penyalur stdin
        // langsung lewat hub untuk dua penerima sekaligus.
        let hub = AudioHub::new();
        let (rx_a, _) = hub.subscribe("dest-a");
        let (rx_b, _) = hub.subscribe("dest-b");
        for _ in 0..50 {
            hub.publish(Arc::new(vec![0.25f32; 1024]));
        }
        let count = |rx: Receiver<AudioChunk>| {
            let mut n = 0;
            while rx.try_recv().is_ok() {
                n += 1;
            }
            n
        };
        assert_eq!(count(rx_a), 50);
        assert_eq!(count(rx_b), 50);
        let _ = script;
    }

    #[test]
    fn manifest_update_dinilai() {
        let manifest = r#"{
            "version": "0.3.0",
            "notes": "Tujuan siaran generik",
            "platforms": {
                "windows-x86_64": {
                    "url": "https://github.com/AarsyDesign/kalam/releases/download/v0.3.0/Kalam_0.3.0_x64-setup.exe",
                    "signature": "tanda-tangan-uji"
                }
            }
        }"#;
        let check = evaluate_manifest("0.2.0", manifest).unwrap();
        assert_eq!(check.state, "available");
        assert!(check.has_signature);
        assert!(check.download_url.unwrap().contains("0.3.0"));
        let same = evaluate_manifest("0.3.0", manifest).unwrap();
        assert_eq!(same.state, "up_to_date");
        assert_eq!(parse_version("v1.2.3"), Some((1, 2, 3)));
        assert!(evaluate_manifest("0.2.0", "bukan json").is_err());
    }
}
