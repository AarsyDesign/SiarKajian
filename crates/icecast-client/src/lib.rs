//! icecast-client tahap 0: koneksi source Icecast untuk AzuraCast.
//!
//! Yang dibuktikan tahap ini: handshake source (HTTP PUT atau
//! SOURCE) dan pengiriman byte MP3 dari file yang diberikan.
//! Encoder MP3 live (LAME) BELUM ada di crate ini dan belum
//! terbukti; itu pekerjaan berikutnya sebelum tahap 1. Reconnect
//! dengan backoff juga menyusul setelah handshake terbukti di
//! AzuraCast sebenarnya.
//!
//! Password tidak pernah disimpan di struct konfigurasi, tidak
//! pernah dicetak, dan hanya diteruskan sebagai argumen sesaat ke
//! fungsi koneksi. Pemanggil mengambilnya dari env atau masukan
//! operator saat itu juga.

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceMethod {
    /// HTTP PUT, cara source Icecast 2 modern dan Liquidsoap harbor.
    Put,
    /// SOURCE, cara lama Icecast/Shoutcast.
    Source,
}

impl SourceMethod {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_lowercase().as_str() {
            "put" => Some(Self::Put),
            "source" => Some(Self::Source),
            _ => None,
        }
    }
    fn as_str(&self) -> &'static str {
        match self {
            Self::Put => "PUT",
            Self::Source => "SOURCE",
        }
    }
}

/// Konfigurasi koneksi tanpa rahasia. Aman dicetak ke log.
#[derive(Debug, Clone)]
pub struct IcecastConfig {
    pub host: String,
    pub port: u16,
    /// Mount point, mis. "/" untuk DJ AzuraCast atau "/radio.mp3".
    pub mount: String,
    pub username: String,
    pub content_type: String,
    pub stream_name: Option<String>,
    pub bitrate_kbps: Option<u32>,
    pub method: SourceMethod,
}

impl IcecastConfig {
    pub fn new(host: &str, port: u16, mount: &str, username: &str) -> Self {
        Self {
            host: host.to_string(),
            port,
            mount: normalize_mount(mount),
            username: username.to_string(),
            content_type: "audio/mpeg".to_string(),
            stream_name: None,
            bitrate_kbps: None,
            method: SourceMethod::Put,
        }
    }
}

pub fn normalize_mount(mount: &str) -> String {
    if mount.starts_with('/') {
        mount.to_string()
    } else {
        format!("/{mount}")
    }
}

#[derive(Debug)]
pub enum IcecastError {
    Io(io::Error),
    /// Server menolak handshake; berisi baris status HTTP saja,
    /// tidak pernah berisi kredensial.
    Rejected(String),
    InvalidResponse(String),
}

impl fmt::Display for IcecastError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IcecastError::Io(e) => write!(f, "jaringan: {e}"),
            IcecastError::Rejected(status) => {
                write!(f, "server menolak koneksi source: {status}")
            }
            IcecastError::InvalidResponse(detail) => {
                write!(f, "respons server tidak dikenali: {detail}")
            }
        }
    }
}

impl std::error::Error for IcecastError {}

/// Klasifikasi kegagalan handshake untuk keputusan retry pemanggil.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureClass {
    /// 401/404: kredensial atau mount salah; retry tidak menyembuhkan.
    Fatal,
    /// 403: bisa mount sedang dipakai AutoDJ/sumber lain (sembuh
    /// setelah sumber itu berhenti), bisa juga izin ditolak.
    /// Layak retry, pesan ke operator harus menyebut kedua
    /// kemungkinan itu.
    RetryMountPossiblyBusy,
    /// Kegagalan jaringan/respons lain yang mungkin sementara.
    Retry,
    /// Respons tidak dikenali (mis. port layanan lain/TLS):
    /// retry terbatas saja, jangan selamanya.
    RetryBounded,
}

impl IcecastError {
    /// Kode HTTP dari penolakan server, bila ada.
    pub fn http_status(&self) -> Option<u16> {
        match self {
            IcecastError::Rejected(status_line) => parse_status_code(status_line),
            _ => None,
        }
    }

    pub fn failure_class(&self) -> FailureClass {
        match self {
            IcecastError::Rejected(_) => match self.http_status() {
                Some(401) | Some(404) => FailureClass::Fatal,
                Some(403) => FailureClass::RetryMountPossiblyBusy,
                _ => FailureClass::Retry,
            },
            IcecastError::InvalidResponse(_) => FailureClass::RetryBounded,
            IcecastError::Io(_) => FailureClass::Retry,
        }
    }
}

impl From<io::Error> for IcecastError {
    fn from(e: io::Error) -> Self {
        IcecastError::Io(e)
    }
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b = [
            chunk[0] as u32,
            *chunk.get(1).unwrap_or(&0) as u32,
            *chunk.get(2).unwrap_or(&0) as u32,
        ];
        let n = (b[0] << 16) | (b[1] << 8) | b[2];
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            B64[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// Susun header handshake source. Hasilnya MENGANDUNG kredensial
/// ter-encode dan tidak boleh dicetak ke log.
pub fn build_source_request(config: &IcecastConfig, password: &str) -> String {
    let auth = base64_encode(format!("{}:{}", config.username, password).as_bytes());
    let mut req = String::new();
    req.push_str(&format!(
        "{} {} HTTP/1.1\r\n",
        config.method.as_str(),
        config.mount
    ));
    req.push_str(&format!("Host: {}:{}\r\n", config.host, config.port));
    req.push_str(&format!("Authorization: Basic {auth}\r\n"));
    req.push_str(&format!("Content-Type: {}\r\n", config.content_type));
    req.push_str("User-Agent: Kalam/0.2\r\n");
    if let Some(name) = &config.stream_name {
        req.push_str(&format!("Ice-Name: {name}\r\n"));
    }
    if let Some(kbps) = config.bitrate_kbps {
        req.push_str(&format!("Ice-Bitrate: {kbps}\r\n"));
        req.push_str(&format!("ice-bitrate: {kbps}\r\n"));
    }
    req.push_str("Ice-Public: 0\r\n");
    req.push_str("Expect: 100-continue\r\n");
    req.push_str("\r\n");
    req
}

/// Ambil kode status dari baris pertama respons HTTP.
pub fn parse_status_code(response_head: &str) -> Option<u16> {
    let first_line = response_head.lines().next()?;
    let mut parts = first_line.split_whitespace();
    let _version = parts.next()?;
    parts.next()?.parse().ok()
}

fn read_response_head(stream: &mut TcpStream) -> Result<String, IcecastError> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut buf = Vec::with_capacity(1024);
    let mut byte = [0u8; 1];
    // Baca sampai akhir header (\r\n\r\n) atau batas wajar.
    while buf.len() < 8192 {
        match stream.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {
                buf.push(byte[0]);
                if buf.ends_with(b"\r\n\r\n") {
                    break;
                }
            }
            Err(e)
                if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::TimedOut =>
            {
                break;
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

#[derive(Debug, Clone)]
pub struct SendReport {
    pub status_line: String,
    pub bytes_sent: u64,
    pub elapsed: Duration,
}

/// Konek sebagai source Icecast dan kembalikan socket yang siap
/// menerima byte MP3. Handshake memakai HTTP PUT (Icecast 2 /
/// Liquidsoap harbor AzuraCast) atau SOURCE lama sesuai konfigurasi.
/// Kata sandi hanya dipakai sesaat untuk header Authorization dan
/// tidak pernah masuk pesan error.
pub fn connect_source(config: &IcecastConfig, password: &str) -> Result<TcpStream, IcecastError> {
    let addr = (config.host.as_str(), config.port)
        .to_socket_addrs()
        .map_err(IcecastError::Io)?
        .next()
        .ok_or_else(|| {
            IcecastError::InvalidResponse("alamat server tidak ditemukan".to_string())
        })?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(10))?;
    stream.set_nodelay(true).ok();
    stream.set_write_timeout(Some(Duration::from_secs(10))).ok();
    let request = build_source_request(config, password);
    stream.write_all(request.as_bytes())?;
    stream.flush()?;

    let head = read_response_head(&mut stream)?;
    let status_line = head.lines().next().unwrap_or("").trim().to_string();
    match parse_status_code(&head) {
        Some(100) | Some(200) => {}
        Some(_) => return Err(IcecastError::Rejected(status_line)),
        None => {
            if !(config.method == SourceMethod::Source && head.is_empty()) {
                return Err(IcecastError::InvalidResponse(if head.is_empty() {
                    "server menutup koneksi tanpa respons".to_string()
                } else {
                    status_line
                }));
            }
        }
    }
    stream.set_read_timeout(None).ok();
    Ok(stream)
}

/// Konek sebagai source lalu kirim isi file MP3 apa adanya.
/// Bila `pace_bitrate_kbps` diisi, pengiriman di-pace mendekati
/// bitrate itu agar server memperlakukannya seperti stream live;
/// tanpa pacing file terkirim secepat jaringan dan server bisa
/// memutus karena buffer penuh. Ini alat uji tahap 0, bukan
/// pengganti encoder live.
pub fn connect_and_send_file<P: AsRef<Path>>(
    config: &IcecastConfig,
    password: &str,
    file_path: P,
    pace_bitrate_kbps: Option<u32>,
) -> Result<SendReport, IcecastError> {
    let mut file = File::open(file_path)?;
    let mut stream = connect_source(config, password)?;
    let status_line = "200 OK".to_string();

    let started = Instant::now();
    let mut bytes_sent: u64 = 0;
    let mut buf = [0u8; 8192];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        stream.write_all(&buf[..n])?;
        bytes_sent += n as u64;
        if let Some(kbps) = pace_bitrate_kbps {
            if kbps > 0 {
                let target =
                    Duration::from_secs_f64(bytes_sent as f64 * 8.0 / (kbps as f64 * 1000.0));
                let elapsed = started.elapsed();
                if target > elapsed {
                    std::thread::sleep(target - elapsed);
                }
            }
        }
    }
    stream.flush()?;
    Ok(SendReport {
        status_line: if status_line.is_empty() {
            "(tanpa respons, metode SOURCE)".to_string()
        } else {
            status_line
        },
        bytes_sent,
        elapsed: started.elapsed(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_benar() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"user:pass"), "dXNlcjpwYXNz");
    }

    #[test]
    fn mount_dinormalisasi() {
        assert_eq!(normalize_mount("radio.mp3"), "/radio.mp3");
        assert_eq!(normalize_mount("/"), "/");
        assert_eq!(normalize_mount("/radio.mp3"), "/radio.mp3");
    }

    #[test]
    fn request_put_memuat_header_wajib() {
        let mut cfg = IcecastConfig::new("radio.contoh.id", 8005, "/", "dj");
        cfg.bitrate_kbps = Some(96);
        cfg.stream_name = Some("Kajian".to_string());
        let req = build_source_request(&cfg, "rahasia-uji");
        assert!(req.starts_with("PUT / HTTP/1.1\r\n"));
        assert!(req.contains("Host: radio.contoh.id:8005\r\n"));
        assert!(req.contains("Content-Type: audio/mpeg\r\n"));
        assert!(req.contains("Ice-Bitrate: 96\r\n"));
        // Password mentah tidak boleh muncul; hanya bentuk base64.
        assert!(!req.contains("rahasia-uji"));
        assert!(req.ends_with("\r\n\r\n"));
    }

    #[test]
    fn request_source_memakai_metode_source() {
        let mut cfg = IcecastConfig::new("radio.contoh.id", 8000, "radio.mp3", "source");
        cfg.method = SourceMethod::Source;
        let req = build_source_request(&cfg, "x");
        assert!(req.starts_with("SOURCE /radio.mp3 HTTP/1.1\r\n"));
    }

    #[test]
    fn klasifikasi_penolakan_401_404_fatal_403_retry() {
        let err = |line: &str| IcecastError::Rejected(line.to_string());
        assert_eq!(err("HTTP/1.1 401 Unauthorized").http_status(), Some(401));
        assert_eq!(
            err("HTTP/1.1 401 Unauthorized").failure_class(),
            FailureClass::Fatal
        );
        assert_eq!(
            err("HTTP/1.1 404 Not Found").failure_class(),
            FailureClass::Fatal
        );
        // 403 bisa mount dipakai AutoDJ: retry, bukan fatal.
        assert_eq!(
            err("HTTP/1.1 403 Forbidden").failure_class(),
            FailureClass::RetryMountPossiblyBusy
        );
        assert_eq!(
            err("HTTP/1.1 500 Internal Server Error").failure_class(),
            FailureClass::Retry
        );
        assert_eq!(
            IcecastError::InvalidResponse("kosong".into()).failure_class(),
            FailureClass::RetryBounded
        );
    }

    #[test]
    fn parse_status() {
        assert_eq!(parse_status_code("HTTP/1.1 200 OK\r\n\r\n"), Some(200));
        assert_eq!(
            parse_status_code("HTTP/1.1 401 Unauthorized\r\n"),
            Some(401)
        );
        assert_eq!(parse_status_code(""), None);
        assert_eq!(parse_status_code("bukan http"), None);
    }
}
