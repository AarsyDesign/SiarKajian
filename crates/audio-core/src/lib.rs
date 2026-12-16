//! audio-core tahap 0: daftar perangkat input, capture lewat cpal,
//! dan level meter peak/RMS.
//!
//! Yang belum ada di tahap ini (menyusul setelah pembuktian teknis):
//! ring buffer lock-free untuk tiga cabang, resampling ke sample
//! rate kerja, limiter, dan deteksi sinyal hilang. Di tahap 0,
//! callback capture mengirim potongan sampel f32 lewat kanal
//! terbatas; potongan yang tidak tertampung dihitung sebagai
//! `dropped_chunks` agar kegagalan terlihat, bukan diam-diam hilang.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, FromSample, Sample, SampleFormat};

/// Informasi satu perangkat input untuk ditampilkan ke operator.
#[derive(Debug, Clone)]
pub struct InputDeviceInfo {
    pub index: usize,
    pub name: String,
    pub is_default: bool,
    /// Ringkasan format bawaan perangkat, mis. "48000 Hz, 1 kanal, F32".
    /// None bila perangkat tidak melaporkan konfigurasi input bawaan.
    pub default_format: Option<String>,
}

/// Format capture yang benar-benar dipakai stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureFormat {
    pub sample_rate: u32,
    pub channels: u16,
    pub sample_format: SampleFormat,
}

impl fmt::Display for CaptureFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} Hz, {} kanal, {:?}",
            self.sample_rate, self.channels, self.sample_format
        )
    }
}

#[derive(Debug)]
pub enum AudioError {
    NoInputDevice,
    DeviceNotFound(String),
    Cpal(cpal::Error),
    UnsupportedSampleFormat(SampleFormat),
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AudioError::NoInputDevice => {
                write!(f, "tidak ada perangkat input audio yang terbaca")
            }
            AudioError::DeviceNotFound(q) => {
                write!(f, "perangkat input tidak ditemukan untuk pilihan: {q}")
            }
            AudioError::Cpal(e) => write!(f, "cpal: {e}"),
            AudioError::UnsupportedSampleFormat(fmt_) => {
                write!(
                    f,
                    "format sampel perangkat belum didukung tahap 0: {fmt_:?}"
                )
            }
        }
    }
}

impl std::error::Error for AudioError {}

impl From<cpal::Error> for AudioError {
    fn from(e: cpal::Error) -> Self {
        AudioError::Cpal(e)
    }
}

fn device_name(device: &Device) -> String {
    // Display cpal adalah nama perangkat; description memberi detail
    // terstruktur bila tersedia.
    let name = device.to_string();
    if name.trim().is_empty() {
        match device.description() {
            Ok(desc) => desc.name().to_string(),
            Err(_) => "(nama tidak diketahui)".to_string(),
        }
    } else {
        name
    }
}

fn default_format_summary(device: &Device) -> Option<String> {
    device.default_input_config().ok().map(|cfg| {
        format!(
            "{} Hz, {} kanal, {:?}",
            cfg.sample_rate(),
            cfg.channels(),
            cfg.sample_format()
        )
    })
}

/// Daftar semua perangkat input pada host bawaan sistem
/// (WASAPI di Windows, ALSA di Linux).
pub fn list_input_devices() -> Result<Vec<InputDeviceInfo>, AudioError> {
    let host = cpal::default_host();
    let default_name = host.default_input_device().map(|d| device_name(&d));
    let devices = host.input_devices()?;
    let mut out = Vec::new();
    for (index, device) in devices.enumerate() {
        let name = device_name(&device);
        let is_default = default_name.as_deref() == Some(name.as_str());
        out.push(InputDeviceInfo {
            index,
            name,
            is_default,
            default_format: default_format_summary(&device),
        });
    }
    Ok(out)
}

/// Pilih perangkat input: `None` = bawaan sistem, angka = indeks dari
/// `list_input_devices`, selain itu dicocokkan sebagai potongan nama
/// (tidak peka huruf besar/kecil).
pub fn select_input_device(selector: Option<&str>) -> Result<Device, AudioError> {
    let host = cpal::default_host();
    let Some(selector) = selector else {
        return host.default_input_device().ok_or(AudioError::NoInputDevice);
    };
    let devices: Vec<Device> = host.input_devices()?.collect();
    if devices.is_empty() {
        return Err(AudioError::NoInputDevice);
    }
    if let Ok(index) = selector.parse::<usize>() {
        return devices
            .into_iter()
            .nth(index)
            .ok_or_else(|| AudioError::DeviceNotFound(selector.to_string()));
    }
    let needle = selector.to_lowercase();
    devices
        .into_iter()
        .find(|d| device_name(d).to_lowercase().contains(&needle))
        .ok_or_else(|| AudioError::DeviceNotFound(selector.to_string()))
}

/// Level sesaat dari sekumpulan sampel f32 (interleaved, semua kanal).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Level {
    pub peak: f32,
    pub rms: f32,
}

impl Level {
    pub fn peak_dbfs(&self) -> f32 {
        amplitude_to_dbfs(self.peak)
    }
    pub fn rms_dbfs(&self) -> f32 {
        amplitude_to_dbfs(self.rms)
    }
}

pub fn amplitude_to_dbfs(amplitude: f32) -> f32 {
    if amplitude <= 0.0 {
        f32::NEG_INFINITY
    } else {
        20.0 * amplitude.log10()
    }
}

pub fn level_of(samples: &[f32]) -> Level {
    if samples.is_empty() {
        return Level {
            peak: 0.0,
            rms: 0.0,
        };
    }
    let mut peak = 0.0f32;
    let mut sum_sq = 0.0f64;
    for &s in samples {
        peak = peak.max(s.abs());
        sum_sq += (s as f64) * (s as f64);
    }
    let rms = (sum_sq / samples.len() as f64).sqrt() as f32;
    Level { peak, rms }
}

/// Pegangan capture yang sedang jalan. Sampel f32 interleaved tiba
/// di `receiver` sebagai potongan-potongan. Drop pegangan ini untuk
/// menghentikan stream.
pub struct CaptureHandle {
    pub device_name: String,
    pub format: CaptureFormat,
    pub receiver: Receiver<Vec<f32>>,
    dropped_chunks: Arc<AtomicU64>,
    stream_error: Arc<Mutex<Option<String>>>,
    _stream: cpal::Stream,
}

impl CaptureHandle {
    /// Jumlah potongan yang dibuang karena penerima terlalu lambat.
    /// Untuk rekaman, angka ini harus 0; bila tidak, ada audio hilang
    /// dan hasil uji tidak boleh dinyatakan lulus.
    pub fn dropped_chunks(&self) -> u64 {
        self.dropped_chunks.load(Ordering::Relaxed)
    }

    /// Galat stream pertama yang dilaporkan perangkat (mis. mic
    /// dicabut di tengah kajian), bila ada. Pemanggil wajib
    /// memeriksanya berkala: stream yang galat bisa berhenti
    /// mengirim sampel tanpa menutup kanal penerima, jadi tanpa
    /// pemeriksaan ini rekaman terlihat jalan padahal audio
    /// sudah tidak masuk.
    pub fn stream_error(&self) -> Option<String> {
        self.stream_error.lock().ok().and_then(|e| e.clone())
    }
}

/// Catat galat stream pertama; galat berikutnya tidak menimpa
/// penyebab awalnya.
fn record_stream_error(slot: &Arc<Mutex<Option<String>>>, message: String) {
    if let Ok(mut guard) = slot.lock() {
        if guard.is_none() {
            *guard = Some(message);
        }
    }
}

fn send_chunk<T>(data: &[T], tx: &SyncSender<Vec<f32>>, dropped: &Arc<AtomicU64>)
where
    T: Sample,
    f32: FromSample<T>,
{
    let chunk: Vec<f32> = data.iter().map(|&s| f32::from_sample(s)).collect();
    match tx.try_send(chunk) {
        Ok(()) => {}
        Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => {
            dropped.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Mulai capture dari perangkat terpilih memakai konfigurasi bawaan
/// perangkat apa adanya (sample rate dan kanal dilaporkan lewat
/// `CaptureHandle::format`, tidak diubah diam-diam).
pub fn start_capture(selector: Option<&str>) -> Result<CaptureHandle, AudioError> {
    let device = select_input_device(selector)?;
    let name = device_name(&device);
    let supported = device.default_input_config()?;
    let format = CaptureFormat {
        sample_rate: supported.sample_rate(),
        channels: supported.channels(),
        sample_format: supported.sample_format(),
    };
    let mut config: cpal::StreamConfig = supported.into();
    // Minta buffer yang tidak terlalu kecil agar callback tidak
    // terlalu sering; perangkat boleh mengabaikannya.
    config.buffer_size = cpal::BufferSize::Fixed(1024);

    // Kanal terbatas: callback audio tidak pernah memblokir.
    let (tx, receiver) = sync_channel::<Vec<f32>>(256);
    let dropped = Arc::new(AtomicU64::new(0));
    let stream_error = Arc::new(Mutex::new(None));
    let err_slot = stream_error.clone();
    let make_err_fn = move || {
        let err_slot = err_slot.clone();
        move |err: cpal::Error| {
            record_stream_error(&err_slot, format!("stream audio galat: {err}"));
        }
    };

    macro_rules! build {
        ($t:ty) => {{
            let tx = tx.clone();
            let dropped = dropped.clone();
            device.build_input_stream(
                config.clone(),
                move |data: &[$t], _: &_| send_chunk::<$t>(data, &tx, &dropped),
                make_err_fn(),
                None,
            )?
        }};
    }

    let stream = match format.sample_format {
        SampleFormat::F32 => build!(f32),
        SampleFormat::I16 => build!(i16),
        SampleFormat::I32 => build!(i32),
        SampleFormat::I8 => build!(i8),
        SampleFormat::U8 => build!(u8),
        SampleFormat::U16 => build!(u16),
        SampleFormat::U32 => build!(u32),
        other => return Err(AudioError::UnsupportedSampleFormat(other)),
    };
    stream.play()?;

    Ok(CaptureHandle {
        device_name: name,
        format,
        receiver,
        dropped_chunks: dropped,
        stream_error,
        _stream: stream,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_hitung_peak_dan_rms() {
        let level = level_of(&[0.0, 0.5, -0.5, 1.0]);
        assert_eq!(level.peak, 1.0);
        let expected_rms = ((0.25f64 + 0.25 + 1.0) / 4.0).sqrt() as f32;
        assert!((level.rms - expected_rms).abs() < 1e-6);
    }

    #[test]
    fn level_kosong_nol() {
        let level = level_of(&[]);
        assert_eq!(level.peak, 0.0);
        assert_eq!(level.rms, 0.0);
        assert_eq!(level.peak_dbfs(), f32::NEG_INFINITY);
    }

    #[test]
    fn galat_stream_pertama_tersimpan_untuk_pemanggil() {
        let slot = Arc::new(Mutex::new(None));
        assert!(slot.lock().unwrap().is_none());
        record_stream_error(&slot, "mic dicabut".to_string());
        record_stream_error(&slot, "galat susulan".to_string());
        assert_eq!(slot.lock().unwrap().as_deref(), Some("mic dicabut"));
    }

    #[test]
    fn dbfs_penuh_nol_setengah_minus_enam() {
        assert!(amplitude_to_dbfs(1.0).abs() < 1e-6);
        assert!((amplitude_to_dbfs(0.5) - (-6.0206)).abs() < 0.001);
    }
}
