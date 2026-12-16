//! shoutcast-client: koneksi source Shoutcast untuk DNAS 1 dan 2.
//!
//! Protokol sumber yang dipakai adalah protokol v1 (ICY), cara
//! yang sama dengan Liquidsoap dan encoder radio umumnya:
//! sambung ke `portbase + 1`, kirim baris kata sandi, server
//! membalas `OK2`, kirim header `icy-*`, lalu aliran MP3.
//! DNAS 2 menerima cara ini sebagai kompatibilitas sumber lama;
//! stream selain 1 dipilih dengan akhiran `:#<stream-id>` pada
//! baris kata sandi. Panel dengan login DJ memakai bentuk
//! `nama-pengguna:kata-sandi`.
//!
//! Judul yang sedang diputar diperbarui lewat jalur terpisah
//! `admin.cgi?mode=updinfo` pada portbase, persis cara encoder
//! Shoutcast umumnya.
//!
//! Kata sandi tidak pernah disimpan di struct konfigurasi, tidak
//! pernah dicetak, dan tidak pernah masuk pesan error. Pemanggil
//! mengambilnya dari brankas kredensial sistem saat itu juga.

use std::fmt;
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

/// Konfigurasi koneksi tanpa rahasia. Aman dicetak ke log.
#[derive(Debug, Clone)]
pub struct ShoutcastConfig {
    pub host: String,
    /// Port pendengar (portbase), mis. 8000. Sumber menyambung
    /// ke port ini + 1 secara otomatis.
    pub port: u16,
    /// Stream ID DNAS 2. DNAS 1 selalu 1.
    pub stream_id: u32,
    /// Nama pengguna DJ, kosong bila server hanya memberi kata
    /// sandi sumber.
    pub username: String,
    pub stream_name: Option<String>,
    pub genre: Option<String>,
    pub bitrate_kbps: Option<u32>,
}

impl ShoutcastConfig {
    pub fn new(host: &str, port: u16, stream_id: u32, username: &str) -> Self {
        Self {
            host: host.to_string(),
            port,
            stream_id: if stream_id == 0 { 1 } else { stream_id },
            username: username.trim().to_string(),
            stream_name: None,
            genre: None,
            bitrate_kbps: None,
        }
    }

    /// Port sumber: selalu portbase + 1 pada protokol v1.
    pub fn source_port(&self) -> Option<u16> {
        self.port.checked_add(1)
    }
}

#[derive(Debug)]
pub enum ShoutcastError {
    Io(io::Error),
    /// Server menolak kata sandi. Tidak akan sembuh dengan retry.
    InvalidPassword,
    /// Sumber lain masih terhubung (mis. putaran harian) atau
    /// stream penuh. Bisa sembuh setelah sumber lama lepas.
    SourceBusy(String),
    /// Server menutup koneksi / tidak menjawab sama sekali.
    /// Ambigu: stream bisa sedang dipakai sumber lain, tetapi
    /// bisa juga port salah (layanan lain) atau kata sandi
    /// ditolak tanpa kata. BUKAN bukti stream sibuk, jadi
    /// pemanggil wajib membatasi retry-nya, bukan selamanya.
    EmptyResponse,
    /// Penolakan lain dari server; berisi baris respons saja,
    /// tidak pernah berisi kredensial.
    Rejected(String),
    InvalidResponse(String),
}

impl fmt::Display for ShoutcastError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ShoutcastError::Io(e) => write!(f, "jaringan: {e}"),
            ShoutcastError::InvalidPassword => {
                write!(f, "kata sandi sumber ditolak server")
            }
            ShoutcastError::SourceBusy(detail) => {
                write!(f, "stream sedang dipakai sumber lain: {detail}")
            }
            ShoutcastError::EmptyResponse => {
                write!(
                    f,
                    "server menutup koneksi tanpa respons; stream mungkin sedang dipakai sumber lain, atau port/kata sandi sumber tidak cocok"
                )
            }
            ShoutcastError::Rejected(status) => {
                write!(f, "server menolak koneksi source: {status}")
            }
            ShoutcastError::InvalidResponse(detail) => {
                write!(f, "respons server tidak dikenali: {detail}")
            }
        }
    }
}

impl std::error::Error for ShoutcastError {}

impl From<io::Error> for ShoutcastError {
    fn from(e: io::Error) -> Self {
        ShoutcastError::Io(e)
    }
}

/// Baris autentikasi sumber. Hasilnya MENGANDUNG kata sandi dan
/// tidak boleh dicetak ke log.
///
/// Bentuknya mengikuti panel server:
/// - kata sandi saja untuk DNAS 1 dan stream 1 DNAS 2;
/// - `kata-sandi:#<id>` untuk stream DNAS 2 selain 1;
/// - `nama-pengguna:kata-sandi` untuk panel login DJ, dengan
///   akhiran stream yang sama bila stream selain 1.
pub fn auth_line(config: &ShoutcastConfig, password: &str) -> String {
    let mut line = if config.username.is_empty() {
        password.to_string()
    } else {
        format!("{}:{}", config.username, password)
    };
    if config.stream_id > 1 {
        line.push_str(&format!(":#{}", config.stream_id));
    }
    line
}

fn clean_header_value(value: &str) -> String {
    value
        .chars()
        .filter(|c| *c != '\r' && *c != '\n')
        .collect::<String>()
        .trim()
        .to_string()
}

/// Header `icy-*` yang dikirim sesudah `OK2`, diakhiri baris
/// kosong. Tidak mengandung rahasia.
pub fn build_headers(config: &ShoutcastConfig) -> String {
    let mut out = String::new();
    let name = config
        .stream_name
        .as_deref()
        .map(clean_header_value)
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "Kalam".to_string());
    out.push_str(&format!("icy-name:{name}\r\n"));
    let genre = config
        .genre
        .as_deref()
        .map(clean_header_value)
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "Kajian".to_string());
    out.push_str(&format!("icy-genre:{genre}\r\n"));
    out.push_str("icy-pub:0\r\n");
    if let Some(kbps) = config.bitrate_kbps {
        out.push_str(&format!("icy-br:{kbps}\r\n"));
    }
    out.push_str("content-type:audio/mpeg\r\n");
    out.push_str("\r\n");
    out
}

/// Klasifikasi respons handshake server. `OK2` berarti diterima.
pub fn classify_response(head: &str) -> Result<(), ShoutcastError> {
    let first = head.lines().next().unwrap_or("").trim();
    let lower = head.to_lowercase();
    if first.starts_with("OK2") || lower.contains("ok2") && first.len() <= 8 {
        return Ok(());
    }
    if lower.contains("invalid password")
        || lower.contains("unauthorized")
        || lower.contains("401")
        || lower.contains("403")
    {
        return Err(ShoutcastError::InvalidPassword);
    }
    if lower.contains("already")
        || lower.contains("in use")
        || lower.contains("full")
        || lower.contains("busy")
        || lower.contains("connected")
    {
        return Err(ShoutcastError::SourceBusy(if first.is_empty() {
            "sumber lain masih terhubung".to_string()
        } else {
            first.to_string()
        }));
    }
    if head.trim().is_empty() {
        // DNAS yang stream-nya sudah dipakai sumber lain sering
        // menutup koneksi tanpa kata, TETAPI respons kosong juga
        // terjadi pada port yang salah (layanan lain yang langsung
        // menutup) dan sebagian penolakan kata sandi. Karena
        // ambigu, ini kelas tersendiri: pemanggil membatasi
        // jumlah retry lalu berhenti dengan pesan jujur, bukan
        // menganggapnya pasti sibuk dan retry selamanya.
        return Err(ShoutcastError::EmptyResponse);
    }
    Err(ShoutcastError::Rejected(first.to_string()))
}

fn read_response_head(stream: &mut TcpStream) -> Result<String, ShoutcastError> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut buf = Vec::with_capacity(1024);
    let mut byte = [0u8; 1];
    while buf.len() < 8192 {
        match stream.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {
                buf.push(byte[0]);
                if buf.ends_with(b"\r\n\r\n") || buf.ends_with(b"\n\n") {
                    break;
                }
                // Baris penolakan tunggal tanpa baris kosong:
                // cukup baca sampai akhir baris pertama bila
                // isinya jelas penolakan.
                if buf.ends_with(b"\r\n") || buf.ends_with(b"\n") {
                    let text = String::from_utf8_lossy(&buf).to_lowercase();
                    if text.contains("invalid password") {
                        break;
                    }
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

fn connect_tcp(host: &str, port: u16) -> Result<TcpStream, ShoutcastError> {
    let addr = (host, port)
        .to_socket_addrs()
        .map_err(ShoutcastError::Io)?
        .next()
        .ok_or_else(|| {
            ShoutcastError::InvalidResponse("alamat server tidak ditemukan".to_string())
        })?;
    let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(10))?;
    stream.set_nodelay(true).ok();
    stream.set_write_timeout(Some(Duration::from_secs(10))).ok();
    Ok(stream)
}

/// Konek sebagai source Shoutcast dan kembalikan socket yang
/// siap menerima byte MP3.
pub fn connect_source(
    config: &ShoutcastConfig,
    password: &str,
) -> Result<TcpStream, ShoutcastError> {
    let source_port = config.source_port().ok_or_else(|| {
        ShoutcastError::InvalidResponse(
            "port pendengar 65535 tidak punya port sumber di atasnya".to_string(),
        )
    })?;
    connect_source_at(config, password, source_port)
}

fn connect_source_at(
    config: &ShoutcastConfig,
    password: &str,
    source_port: u16,
) -> Result<TcpStream, ShoutcastError> {
    let mut stream = connect_tcp(config.host.trim(), source_port)?;
    let auth = auth_line(config, password);
    stream.write_all(auth.as_bytes())?;
    stream.write_all(b"\r\n")?;
    stream.flush()?;

    let head = read_response_head(&mut stream)?;
    classify_response(&head)?;
    stream.write_all(build_headers(config).as_bytes())?;
    stream.flush()?;
    stream.set_read_timeout(None).ok();
    Ok(stream)
}

/// Encode persen untuk nilai query `admin.cgi`.
pub fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Jalur permintaan update judul. Mengandung kata sandi ter-encode
/// dan tidak boleh dicetak ke log.
pub fn metadata_path(config: &ShoutcastConfig, password: &str, song: &str) -> String {
    format!(
        "/admin.cgi?sid={}&pass={}&mode=updinfo&song={}",
        config.stream_id,
        percent_encode(password),
        percent_encode(song)
    )
}

/// Perbarui judul yang sedang diputar lewat `admin.cgi` pada
/// portbase. Kegagalan metadata tidak memutuskan aliran audio;
/// pemanggil mencatatnya apa adanya.
pub fn update_title(
    config: &ShoutcastConfig,
    password: &str,
    song: &str,
) -> Result<(), ShoutcastError> {
    update_title_at(config, password, song, config.port)
}

fn update_title_at(
    config: &ShoutcastConfig,
    password: &str,
    song: &str,
    port: u16,
) -> Result<(), ShoutcastError> {
    let mut stream = connect_tcp(config.host.trim(), port)?;
    stream.set_read_timeout(Some(Duration::from_secs(10))).ok();
    let request = format!(
        "GET {} HTTP/1.0\r\nHost: {}:{}\r\nUser-Agent: Kalam/0.2\r\nConnection: close\r\n\r\n",
        metadata_path(config, password, song),
        config.host.trim(),
        port
    );
    stream.write_all(request.as_bytes())?;
    stream.flush()?;
    let head = read_response_head(&mut stream)?;
    let first = head.lines().next().unwrap_or("").trim().to_string();
    let code: Option<u16> = first
        .split_whitespace()
        .nth(1)
        .and_then(|part| part.parse().ok());
    match code {
        Some(200) => Ok(()),
        Some(401) | Some(403) => Err(ShoutcastError::InvalidPassword),
        Some(_) => Err(ShoutcastError::Rejected(first)),
        None => Err(ShoutcastError::InvalidResponse(if first.is_empty() {
            "server menutup koneksi tanpa respons".to_string()
        } else {
            first
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::thread;

    fn config() -> ShoutcastConfig {
        let mut cfg = ShoutcastConfig::new("radio.contoh.id", 8000, 1, "");
        cfg.stream_name = Some("Radio Pondok".to_string());
        cfg.bitrate_kbps = Some(64);
        cfg
    }

    #[test]
    fn baris_auth_sesuai_panel_server() {
        // DNAS 1 / stream 1 DNAS 2: kata sandi saja.
        assert_eq!(auth_line(&config(), "rahasia"), "rahasia");
        // Stream DNAS 2 selain 1: akhiran :#id.
        let mut cfg = config();
        cfg.stream_id = 2;
        assert_eq!(auth_line(&cfg, "rahasia"), "rahasia:#2");
        // Panel login DJ: nama-pengguna:kata-sandi.
        let mut cfg = config();
        cfg.username = "djpondok".to_string();
        assert_eq!(auth_line(&cfg, "rahasia"), "djpondok:rahasia");
        cfg.stream_id = 3;
        assert_eq!(auth_line(&cfg, "rahasia"), "djpondok:rahasia:#3");
        // Port sumber selalu portbase + 1.
        assert_eq!(config().source_port(), Some(8001));
    }

    #[test]
    fn header_icy_lengkap_tanpa_rahasia() {
        let headers = build_headers(&config());
        assert!(headers.contains("icy-name:Radio Pondok\r\n"));
        assert!(headers.contains("icy-br:64\r\n"));
        assert!(headers.contains("content-type:audio/mpeg\r\n"));
        assert!(headers.ends_with("\r\n\r\n"));
    }

    #[test]
    fn klasifikasi_respons_server() {
        assert!(classify_response("OK2\r\nicy-caps:11\r\n\r\n").is_ok());
        assert!(matches!(
            classify_response("invalid password\r\n"),
            Err(ShoutcastError::InvalidPassword)
        ));
        // Respons kosong ambigu (sibuk / port salah / kata sandi
        // ditolak diam-diam): kelas tersendiri agar retry dibatasi,
        // bukan SourceBusy yang retry selamanya.
        assert!(matches!(
            classify_response(""),
            Err(ShoutcastError::EmptyResponse)
        ));
        assert!(matches!(
            classify_response("  \r\n"),
            Err(ShoutcastError::EmptyResponse)
        ));
        assert!(matches!(
            classify_response("stream already in use\r\n"),
            Err(ShoutcastError::SourceBusy(_))
        ));
    }

    #[test]
    fn jalur_metadata_terencode() {
        let mut cfg = config();
        cfg.stream_id = 2;
        let path = metadata_path(&cfg, "kata sandi", "Judul Kajian — Pemateri");
        assert!(path.starts_with("/admin.cgi?sid=2&pass=kata%20sandi&mode=updinfo&song="));
        assert!(path.contains("Judul%20Kajian"));
        assert!(!path.contains(' '));
    }

    /// Server tiruan DNAS: terima sumber, periksa baris auth,
    /// balas OK2, baca header icy, lalu baca byte MP3.
    #[test]
    fn sesi_sumber_ke_server_tiruan() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut auth = String::new();
            reader.read_line(&mut auth).unwrap();
            let mut writer = stream;
            writer.write_all(b"OK2\r\nicy-caps:11\r\n\r\n").unwrap();
            let mut headers = String::new();
            loop {
                let mut line = String::new();
                let n = reader.read_line(&mut line).unwrap();
                if n == 0 || line == "\r\n" {
                    break;
                }
                headers.push_str(&line);
            }
            let mut mp3 = [0u8; 4];
            reader.read_exact(&mut mp3).unwrap();
            (auth, headers, mp3)
        });

        let mut cfg = ShoutcastConfig::new("127.0.0.1", port - 1, 2, "djpondok");
        cfg.stream_name = Some("Radio Pondok".to_string());
        cfg.bitrate_kbps = Some(32);
        let mut socket = connect_source_at(&cfg, "rahasia-uji", port).unwrap();
        socket.write_all(b"\xff\xfb\x90\x00").unwrap();
        socket.flush().unwrap();
        drop(socket);

        let (auth, headers, mp3) = server.join().unwrap();
        assert_eq!(auth, "djpondok:rahasia-uji:#2\r\n");
        assert!(headers.contains("icy-name:Radio Pondok"));
        assert!(headers.contains("icy-br:32"));
        assert_eq!(mp3, [0xff, 0xfb, 0x90, 0x00]);
    }

    #[test]
    fn kata_sandi_salah_ditolak_jujur() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut auth = String::new();
            reader.read_line(&mut auth).unwrap();
            let mut writer = stream;
            writer.write_all(b"invalid password\r\n").unwrap();
        });
        let cfg = ShoutcastConfig::new("127.0.0.1", port - 1, 1, "");
        let err = connect_source_at(&cfg, "salah", port).unwrap_err();
        assert!(matches!(err, ShoutcastError::InvalidPassword));
        assert!(!err.to_string().contains("salah"));
        server.join().unwrap();
    }

    #[test]
    fn update_judul_ke_admin_cgi_tiruan() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request = String::new();
            reader.read_line(&mut request).unwrap();
            let mut writer = stream;
            writer
                .write_all(b"HTTP/1.0 200 OK\r\nContent-Type: text/html\r\n\r\n")
                .unwrap();
            request
        });
        let mut cfg = ShoutcastConfig::new("127.0.0.1", port, 1, "");
        cfg.stream_id = 1;
        update_title_at(&cfg, "rahasia", "Judul Kajian", port).unwrap();
        let request = server.join().unwrap();
        assert!(request.contains("/admin.cgi?sid=1&pass=rahasia&mode=updinfo&song=Judul%20Kajian"));
    }
}
