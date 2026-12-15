//! siarkajian-spike: program uji teknis tahap 0.
//!
//! Bukan UI operator. Alat ini membuktikan jalur satu per satu di
//! laptop pondok: daftar perangkat, level meter, rekam WAV lokal,
//! handshake Icecast dari file MP3, dan susunan perintah FFmpeg
//! Telegram (tanpa menyiarkan). Lihat docs/TAHAP0.md.

use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use audio_core::{level_of, list_input_devices, start_capture, Level};
use icecast_client::{connect_and_send_file, IcecastConfig, SourceMethod};
use recorder::WavWriter16;
use telegram_rtmp::{redacted_command, TelegramRtmpConfig};

const HELP: &str = "\
siarkajian-spike — program uji teknis tahap 0 SiarKajian

PENGGUNAAN:
  siarkajian-spike devices
  siarkajian-spike meter  [--device <indeks|potongan-nama>] [--seconds <n>]
  siarkajian-spike record --out <file.wav> [--device <indeks|potongan-nama>] [--seconds <n>]
  siarkajian-spike icecast-send --host <host> --port <port> --mount </> \
      --username <user> --file <file.mp3> [--bitrate-kbps <n>] [--method put|source] [--name <judul>]
  siarkajian-spike telegram-plan --server-url <url> --poster <gambar> \
      [--width <px>] [--height <px>] [--video-kbps <n>] [--audio-kbps <n>]

RAHASIA (tidak pernah dicetak, tidak disimpan):
  Password AzuraCast dibaca dari env SIARKAJIAN_ICECAST_PASSWORD.
  Stream Key Telegram dibaca dari env SIARKAJIAN_TELEGRAM_STREAM_KEY
  dan hanya dipakai untuk memeriksa perintah tersusun; telegram-plan
  TIDAK menyiarkan apa pun, perintah yang ditampilkan tersensor.

CATATAN JUJUR TAHAP 0:
  icecast-send mengirim byte dari file MP3 yang sudah ada untuk
  membuktikan handshake source. Encoder MP3 live (LAME) belum ada
  dan belum terbukti.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first().map(|s| s.as_str()) else {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    };
    let opts = parse_opts(&args[1..]);
    let result = match cmd {
        "--help" | "-h" | "help" => {
            print!("{HELP}");
            Ok(())
        }
        "devices" => cmd_devices(),
        "meter" => cmd_meter(&opts),
        "record" => cmd_record(&opts),
        "icecast-send" => cmd_icecast_send(&opts),
        "telegram-plan" => cmd_telegram_plan(&opts),
        other => Err(format!("perintah tidak dikenal: {other}\n\n{HELP}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("gagal: {e}");
            ExitCode::FAILURE
        }
    }
}

fn parse_opts(args: &[String]) -> HashMap<String, String> {
    let mut opts = HashMap::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if let Some(key) = a.strip_prefix("--") {
            if let Some((k, v)) = key.split_once('=') {
                opts.insert(k.to_string(), v.to_string());
            } else if i + 1 < args.len() && !args[i + 1].starts_with("--") {
                opts.insert(key.to_string(), args[i + 1].clone());
                i += 1;
            } else {
                opts.insert(key.to_string(), "true".to_string());
            }
        }
        i += 1;
    }
    opts
}

fn opt<'a>(opts: &'a HashMap<String, String>, key: &str) -> Option<&'a str> {
    opts.get(key).map(|s| s.as_str())
}

fn require<'a>(opts: &'a HashMap<String, String>, key: &str) -> Result<&'a str, String> {
    opt(opts, key).ok_or_else(|| format!("--{key} wajib diisi"))
}

fn seconds_opt(opts: &HashMap<String, String>, default: u64) -> Result<u64, String> {
    match opt(opts, "seconds") {
        None => Ok(default),
        Some(v) => v
            .parse::<u64>()
            .map_err(|_| format!("--seconds harus angka detik, bukan: {v}")),
    }
}

fn cmd_devices() -> Result<(), String> {
    let devices = list_input_devices().map_err(|e| e.to_string())?;
    if devices.is_empty() {
        println!("Tidak ada perangkat input audio yang terbaca di mesin ini.");
        println!("Di laptop pondok: colok receiver mic wireless, lalu jalankan lagi.");
        return Ok(());
    }
    println!("Perangkat input audio ({}):", devices.len());
    for d in &devices {
        let marker = if d.is_default { " [bawaan]" } else { "" };
        let format = d
            .default_format
            .as_deref()
            .unwrap_or("format tidak dilaporkan");
        println!("  [{}] {}{} — {}", d.index, d.name, marker, format);
    }
    Ok(())
}

fn meter_bar(level: Level) -> String {
    // Skala -60..0 dBFS dipetakan ke 40 kolom.
    let db = level.peak_dbfs();
    let filled = if db.is_finite() {
        (((db + 60.0) / 60.0) * 40.0).clamp(0.0, 40.0) as usize
    } else {
        0
    };
    let mut bar = String::with_capacity(40);
    for i in 0..40 {
        bar.push(if i < filled { '#' } else { '-' });
    }
    bar
}

fn print_level(elapsed: Duration, level: Level) {
    let peak = level.peak_dbfs();
    let rms = level.rms_dbfs();
    let fmt_db = |v: f32| {
        if v.is_finite() {
            format!("{v:6.1}")
        } else {
            "  -inf".to_string()
        }
    };
    print!(
        "\r{:>6.1}s [{}] peak {} dBFS  rms {} dBFS   ",
        elapsed.as_secs_f64(),
        meter_bar(level),
        fmt_db(peak),
        fmt_db(rms)
    );
    std::io::stdout().flush().ok();
}

fn cmd_meter(opts: &HashMap<String, String>) -> Result<(), String> {
    let seconds = seconds_opt(opts, 10)?;
    let capture = start_capture(opt(opts, "device")).map_err(|e| e.to_string())?;
    println!("Perangkat: {}", capture.device_name);
    println!("Format   : {}", capture.format);
    println!("Level meter {seconds} detik. Bicara ke mic wireless...");
    let started = Instant::now();
    let mut window: Vec<f32> = Vec::new();
    let mut last_print = Instant::now();
    let mut max_peak = 0.0f32;
    while started.elapsed() < Duration::from_secs(seconds) {
        match capture.receiver.recv_timeout(Duration::from_millis(200)) {
            Ok(chunk) => {
                max_peak = max_peak.max(level_of(&chunk).peak);
                window.extend_from_slice(&chunk);
                if last_print.elapsed() >= Duration::from_millis(200) {
                    print_level(started.elapsed(), level_of(&window));
                    window.clear();
                    last_print = Instant::now();
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                print_level(
                    started.elapsed(),
                    Level {
                        peak: 0.0,
                        rms: 0.0,
                    },
                );
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                return Err("stream audio terputus (perangkat dicabut?)".to_string());
            }
        }
    }
    println!(
        "\nSelesai. Peak tertinggi: {:.1} dBFS. Potongan terbuang: {}.",
        audio_core::amplitude_to_dbfs(max_peak),
        capture.dropped_chunks()
    );
    if max_peak == 0.0 {
        println!("PERINGATAN: tidak ada sinyal sama sekali. Cek receiver, converter, dan pilihan perangkat.");
    }
    Ok(())
}

fn cmd_record(opts: &HashMap<String, String>) -> Result<(), String> {
    let out = PathBuf::from(require(opts, "out")?);
    let seconds = seconds_opt(opts, 30)?;
    let capture = start_capture(opt(opts, "device")).map_err(|e| e.to_string())?;
    println!("Perangkat: {}", capture.device_name);
    println!("Format   : {}", capture.format);
    println!("Merekam ke {} selama {seconds} detik...", out.display());

    let mut writer = WavWriter16::create(&out, capture.format.sample_rate, capture.format.channels)
        .map_err(|e| format!("tidak bisa membuat file rekaman: {e}"))?;
    let target_frames = capture.format.sample_rate as u64 * seconds;
    let started = Instant::now();
    let mut window: Vec<f32> = Vec::new();
    let mut last_print = Instant::now();
    let mut max_peak = 0.0f32;

    while writer.frames_written() < target_frames {
        match capture.receiver.recv_timeout(Duration::from_secs(2)) {
            Ok(chunk) => {
                max_peak = max_peak.max(level_of(&chunk).peak);
                writer
                    .write_f32(&chunk)
                    .map_err(|e| format!("gagal menulis rekaman: {e}"))?;
                window.extend_from_slice(&chunk);
                if last_print.elapsed() >= Duration::from_millis(500) {
                    print_level(started.elapsed(), level_of(&window));
                    window.clear();
                    last_print = Instant::now();
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                // Tidak ada data 2 detik: perangkat kemungkinan
                // dicabut atau stream berhenti. Finalisasi file
                // yang sudah tertulis agar tidak korup, lalu gagal
                // dengan jelas.
                let frames = writer.frames_written();
                writer.finalize().ok();
                return Err(format!(
                    "tidak ada audio masuk selama 2 detik (receiver dicabut?). \
                     File {} difinalisasi dengan {frames} frame yang sudah tertulis.",
                    out.display()
                ));
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                let frames = writer.frames_written();
                writer.finalize().ok();
                return Err(format!(
                    "stream audio terputus. File {} difinalisasi dengan {frames} frame.",
                    out.display()
                ));
            }
        }
    }
    let frames = writer
        .finalize()
        .map_err(|e| format!("gagal finalisasi WAV: {e}"))?;
    let dropped = capture.dropped_chunks();
    println!(
        "\nSelesai: {} frame, {:.2} detik, peak tertinggi {:.1} dBFS, potongan terbuang {}.",
        frames,
        frames as f64 / capture.format.sample_rate as f64,
        audio_core::amplitude_to_dbfs(max_peak),
        dropped
    );
    if dropped > 0 {
        println!(
            "PERINGATAN: ada potongan audio terbuang, rekaman tidak utuh. Uji ini TIDAK lulus."
        );
    }
    if max_peak == 0.0 {
        println!("PERINGATAN: rekaman hening total. Cek receiver dan pilihan perangkat.");
    }
    Ok(())
}

fn cmd_icecast_send(opts: &HashMap<String, String>) -> Result<(), String> {
    let host = require(opts, "host")?;
    let port: u16 = require(opts, "port")?
        .parse()
        .map_err(|_| "--port harus angka 1-65535".to_string())?;
    let mount = require(opts, "mount")?;
    let username = require(opts, "username")?;
    let file = require(opts, "file")?;
    let bitrate: Option<u32> = match opt(opts, "bitrate-kbps") {
        None => None,
        Some(v) => Some(
            v.parse()
                .map_err(|_| "--bitrate-kbps harus angka".to_string())?,
        ),
    };
    let method = match opt(opts, "method") {
        None => SourceMethod::Put,
        Some(v) => {
            SourceMethod::parse(v).ok_or_else(|| "--method harus put atau source".to_string())?
        }
    };
    let password = std::env::var("SIARKAJIAN_ICECAST_PASSWORD").map_err(|_| {
        "password belum diberikan: isi env SIARKAJIAN_ICECAST_PASSWORD \
         di terminal laptop saat uji (jangan lewat chat, jangan ditulis di file)"
            .to_string()
    })?;

    let mut config = IcecastConfig::new(host, port, mount, username);
    config.method = method;
    config.bitrate_kbps = bitrate;
    config.stream_name = opt(opts, "name").map(|s| s.to_string());

    println!(
        "Menghubungi {}:{} mount {} sebagai {} (metode {:?})...",
        config.host, config.port, config.mount, config.username, config.method
    );
    println!("Mengirim file {file} (uji handshake tahap 0, bukan encoder live).");
    let report =
        connect_and_send_file(&config, &password, file, bitrate).map_err(|e| e.to_string())?;
    println!("Respons server : {}", report.status_line);
    println!(
        "Terkirim       : {} byte dalam {:.1} detik",
        report.bytes_sent,
        report.elapsed.as_secs_f64()
    );
    Ok(())
}

fn cmd_telegram_plan(opts: &HashMap<String, String>) -> Result<(), String> {
    let server_url = require(opts, "server-url")?;
    let poster = PathBuf::from(require(opts, "poster")?);
    let mut config = TelegramRtmpConfig::new(server_url, poster);
    if let Some(v) = opt(opts, "width") {
        config.width = v.parse().map_err(|_| "--width harus angka".to_string())?;
    }
    if let Some(v) = opt(opts, "height") {
        config.height = v.parse().map_err(|_| "--height harus angka".to_string())?;
    }
    if let Some(v) = opt(opts, "video-kbps") {
        config.video_bitrate_kbps = v
            .parse()
            .map_err(|_| "--video-kbps harus angka".to_string())?;
    }
    if let Some(v) = opt(opts, "audio-kbps") {
        config.audio_bitrate_kbps = v
            .parse()
            .map_err(|_| "--audio-kbps harus angka".to_string())?;
    }
    // Stream Key hanya dicek keberadaannya bila diberikan; perintah
    // yang ditampilkan selalu tersensor dan tidak ada siaran yang
    // dijalankan dari alat uji ini.
    let key_present = std::env::var_os("SIARKAJIAN_TELEGRAM_STREAM_KEY").is_some();
    println!("Perintah FFmpeg pendamping yang akan dipakai tahap 1 (tersensor):");
    println!();
    println!("  {}", redacted_command(&config));
    println!();
    println!(
        "Stream Key di env: {}. Alat uji ini tidak menyiarkan apa pun; \
         menjalankan FFmpeg dengan pipe audio dari mic adalah pekerjaan \
         berikutnya setelah uji 0.6 disiapkan di laptop pondok.",
        if key_present { "ada" } else { "belum diisi" }
    );
    Ok(())
}
