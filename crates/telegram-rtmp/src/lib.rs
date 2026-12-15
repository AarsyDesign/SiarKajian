//! telegram-rtmp tahap 0: penyusun perintah FFmpeg pendamping untuk
//! Live Stream channel Telegram (poster gambar diam + audio AAC
//! lewat RTMP).
//!
//! Crate ini hanya menyusun argumen dan bisa diuji unit tanpa
//! menyiarkan apa pun. Menjalankan dan mengawasi proses FFmpeg
//! (pipe PCM dari audio-core, restart bila mati) adalah pekerjaan
//! tahap 1 setelah jalur RTMP terbukti di uji 0.6.
//!
//! Stream Key hanya diteruskan sebagai argumen sesaat, tidak
//! disimpan di struct konfigurasi, dan versi perintah untuk
//! ditampilkan selalu menyensornya.

use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct TelegramRtmpConfig {
    /// Server URL dari Telegram, mis. "rtmps://dc4-1.rtmp.t.me/s/".
    pub server_url: String,
    /// Gambar poster kajian (diam) yang jadi video.
    pub poster_path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub video_bitrate_kbps: u32,
    pub audio_bitrate_kbps: u32,
    /// Format PCM yang akan di-pipe ke stdin FFmpeg pada tahap 1.
    pub pcm_sample_rate: u32,
    pub pcm_channels: u16,
}

impl TelegramRtmpConfig {
    pub fn new(server_url: &str, poster_path: PathBuf) -> Self {
        Self {
            server_url: server_url.to_string(),
            poster_path,
            width: 1280,
            height: 720,
            fps: 25,
            video_bitrate_kbps: 600,
            audio_bitrate_kbps: 128,
            pcm_sample_rate: 48000,
            pcm_channels: 1,
        }
    }

    fn output_url(&self, stream_key: &str) -> String {
        if self.server_url.ends_with('/') {
            format!("{}{}", self.server_url, stream_key)
        } else {
            format!("{}/{}", self.server_url, stream_key)
        }
    }
}

/// Susun argumen FFmpeg lengkap. Input 0: poster diam di-loop.
/// Input 1: PCM s16le dari stdin (pipe:0) yang pada tahap 1 diisi
/// audio-core. Hasilnya MENGANDUNG Stream Key di argumen terakhir
/// dan tidak boleh dicetak ke log; gunakan `redacted_command`.
pub fn build_ffmpeg_args(config: &TelegramRtmpConfig, stream_key: &str) -> Vec<String> {
    let scale = format!(
        "scale={}:{}:force_original_aspect_ratio=decrease,pad={}:{}:(ow-iw)/2:(oh-ih)/2,format=yuv420p",
        config.width, config.height, config.width, config.height
    );
    vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "warning".into(),
        // Poster diam sebagai video.
        "-loop".into(),
        "1".into(),
        "-framerate".into(),
        config.fps.to_string(),
        "-i".into(),
        config.poster_path.to_string_lossy().into_owned(),
        // Audio PCM mentah dari pipe.
        "-f".into(),
        "s16le".into(),
        "-ar".into(),
        config.pcm_sample_rate.to_string(),
        "-ac".into(),
        config.pcm_channels.to_string(),
        "-i".into(),
        "pipe:0".into(),
        "-map".into(),
        "0:v:0".into(),
        "-map".into(),
        "1:a:0".into(),
        "-vf".into(),
        scale,
        "-c:v".into(),
        "libx264".into(),
        "-preset".into(),
        "veryfast".into(),
        "-tune".into(),
        "stillimage".into(),
        "-b:v".into(),
        format!("{}k", config.video_bitrate_kbps),
        "-maxrate".into(),
        format!("{}k", config.video_bitrate_kbps),
        "-bufsize".into(),
        format!("{}k", config.video_bitrate_kbps * 2),
        "-g".into(),
        (config.fps * 2).to_string(),
        "-c:a".into(),
        "aac".into(),
        "-b:a".into(),
        format!("{}k", config.audio_bitrate_kbps),
        "-ar".into(),
        "48000".into(),
        "-f".into(),
        "flv".into(),
        config.output_url(stream_key),
    ]
}

/// Perintah yang aman ditampilkan ke operator/log: Stream Key
/// diganti penanda sensor.
pub fn redacted_command(config: &TelegramRtmpConfig) -> String {
    let args = build_ffmpeg_args(config, "***STREAM-KEY-DISENSOR***");
    let mut parts = vec!["ffmpeg".to_string()];
    parts.extend(args.into_iter().map(|a| {
        if a.contains(char::is_whitespace) {
            format!("\"{a}\"")
        } else {
            a
        }
    }));
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> TelegramRtmpConfig {
        TelegramRtmpConfig::new(
            "rtmps://dc4-1.rtmp.t.me/s/",
            PathBuf::from("poster kajian.png"),
        )
    }

    #[test]
    fn argumen_memuat_poster_pcm_dan_rtmp() {
        let args = build_ffmpeg_args(&cfg(), "kunci-uji");
        let joined = args.join(" ");
        assert!(joined.contains("-loop 1"));
        assert!(joined.contains("poster kajian.png"));
        assert!(joined.contains("-f s16le"));
        assert!(joined.contains("pipe:0"));
        assert!(joined.contains("libx264"));
        assert!(joined.contains("-c:a aac"));
        assert_eq!(args.last().unwrap(), "rtmps://dc4-1.rtmp.t.me/s/kunci-uji");
    }

    #[test]
    fn url_tanpa_garis_miring_akhir_ditambah() {
        let mut c = cfg();
        c.server_url = "rtmp://live.telegram.org/live".to_string();
        let args = build_ffmpeg_args(&c, "abc");
        assert_eq!(args.last().unwrap(), "rtmp://live.telegram.org/live/abc");
    }

    #[test]
    fn perintah_tampil_tidak_membocorkan_kunci() {
        let shown = redacted_command(&cfg());
        assert!(shown.contains("***STREAM-KEY-DISENSOR***"));
        assert!(shown.starts_with("ffmpeg "));
        // Path ber-spasi dikutip agar bisa dibaca manusia.
        assert!(shown.contains("\"poster kajian.png\""));
    }
}
