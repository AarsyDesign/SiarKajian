//! recorder: penulis WAV PCM 16-bit untuk rekaman lokal.
//!
//! File ditulis bertahap selama capture berjalan. Header RIFF
//! ditulis di awal, lalu diperbarui berkala (sekitar tiap detik
//! audio) dan saat `finalize`, jadi berkas tetap bisa diputar
//! sampai titik sinkron terakhir walau aplikasi tertutup mendadak
//! di tengah kajian. Sampel f32 dijepit ke rentang -1.0..=1.0
//! sebelum diubah ke i16, jadi suara yang clipping tidak meluap
//! membalik tanda.
//!
//! Kegagalan tulis (mis. disk penuh) dilaporkan pada panggilan
//! tulis itu juga: buffer di-flush tiap panggilan, bukan ditahan
//! sampai finalisasi, dan header dicoba diperbaiki sebelum galat
//! dikembalikan agar audio yang sudah tertulis tetap terbaca.

use std::fs::File;
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::path::Path;

pub struct WavWriter16 {
    writer: BufWriter<File>,
    sample_rate: u32,
    channels: u16,
    frames_written: u64,
    /// Frame sejak header terakhir disinkronkan ke berkas.
    frames_since_header_sync: u64,
    finalized: bool,
}

impl WavWriter16 {
    pub fn create<P: AsRef<Path>>(path: P, sample_rate: u32, channels: u16) -> io::Result<Self> {
        if sample_rate == 0 || channels == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "sample rate dan kanal harus lebih dari 0",
            ));
        }
        let file = File::create(path)?;
        let mut writer = BufWriter::new(file);
        writer.write_all(&wav_header(sample_rate, channels, 0))?;
        // Flush sekarang agar folder/disk yang tidak bisa ditulis
        // ketahuan saat mulai, bukan belakangan.
        writer.flush()?;
        Ok(Self {
            writer,
            sample_rate,
            channels,
            frames_written: 0,
            frames_since_header_sync: 0,
            finalized: false,
        })
    }

    /// Tulis sampel f32 interleaved. Panjang harus kelipatan kanal;
    /// sisa yang tidak genap diabaikan agar frame tidak pernah pecah.
    ///
    /// Buffer di-flush ke sistem operasi pada tiap panggilan dan
    /// header disinkronkan sekitar tiap detik audio, jadi galat
    /// disk penuh muncul di sini dan berkas di disk selalu valid
    /// sampai sinkron terakhir.
    pub fn write_f32(&mut self, samples: &[f32]) -> io::Result<u64> {
        let channels = self.channels as usize;
        let frames = samples.len() / channels;
        let mut buf = Vec::with_capacity(frames * channels * 2);
        for &s in &samples[..frames * channels] {
            let clamped = s.clamp(-1.0, 1.0);
            let v = (clamped * i16::MAX as f32).round() as i16;
            buf.extend_from_slice(&v.to_le_bytes());
        }
        if let Err(e) = self
            .writer
            .write_all(&buf)
            .and_then(|()| self.writer.flush())
        {
            // Coba perbaiki header untuk audio yang sudah sampai
            // di disk sebelum melaporkan kegagalan; kegagalan
            // perbaikan itu sendiri tidak menutupi galat aslinya.
            let _ = self.sync_header();
            return Err(e);
        }
        self.frames_written += frames as u64;
        self.frames_since_header_sync += frames as u64;
        if self.frames_since_header_sync >= self.sample_rate as u64 {
            self.sync_header()?;
        }
        Ok(frames as u64)
    }

    pub fn frames_written(&self) -> u64 {
        self.frames_written
    }

    pub fn duration_seconds(&self) -> f64 {
        self.frames_written as f64 / self.sample_rate as f64
    }

    /// Tulis ulang header dengan ukuran data saat ini, flush, dan
    /// minta sistem operasi menyimpannya ke disk (`sync_data`),
    /// lalu kembali ke ujung berkas untuk penulisan berikutnya.
    /// Sesudah ini berkas valid dan bisa diputar sampai frame
    /// terakhir yang tertulis, walau proses mati sesudahnya.
    pub fn sync_header(&mut self) -> io::Result<()> {
        let data_bytes = self.frames_written * self.channels as u64 * 2;
        self.writer.flush()?;
        let file = self.writer.get_mut();
        file.seek(SeekFrom::Start(0))?;
        file.write_all(&wav_header(self.sample_rate, self.channels, data_bytes))?;
        file.flush()?;
        file.sync_data()?;
        file.seek(SeekFrom::End(0))?;
        self.frames_since_header_sync = 0;
        Ok(())
    }

    /// Perbaiki ukuran di header dan flush. Setelah ini file WAV
    /// valid dan bisa diputar utuh. Bila flush data gagal (mis.
    /// disk penuh), header tetap dicoba diperbaiki untuk bagian
    /// yang sudah tertulis, lalu galat aslinya dikembalikan.
    pub fn finalize(mut self) -> io::Result<u64> {
        let flush_result = self.writer.flush();
        let header_result = self.sync_header();
        self.finalized = true;
        flush_result?;
        header_result?;
        Ok(self.frames_written)
    }
}

impl Drop for WavWriter16 {
    fn drop(&mut self) {
        // Penghentian tidak normal (galat di tengah, panic, lupa
        // finalize): perbaiki header sebisa mungkin agar audio
        // yang sudah tertulis tetap bisa diputar, bukan terlihat
        // kosong. Kegagalan di sini tidak bisa dilaporkan lagi;
        // jalur normal wajib finalize dan menerima galatnya.
        if !self.finalized {
            let _ = self.sync_header();
        }
    }
}

fn wav_header(sample_rate: u32, channels: u16, data_bytes: u64) -> [u8; 44] {
    let byte_rate = sample_rate * channels as u32 * 2;
    let block_align = channels * 2;
    let riff_size = 36u64 + data_bytes;
    let mut h = [0u8; 44];
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&(riff_size.min(u32::MAX as u64) as u32).to_le_bytes());
    h[8..12].copy_from_slice(b"WAVE");
    h[12..16].copy_from_slice(b"fmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes()); // ukuran chunk fmt
    h[20..22].copy_from_slice(&1u16.to_le_bytes()); // PCM
    h[22..24].copy_from_slice(&channels.to_le_bytes());
    h[24..28].copy_from_slice(&sample_rate.to_le_bytes());
    h[28..32].copy_from_slice(&byte_rate.to_le_bytes());
    h[32..34].copy_from_slice(&block_align.to_le_bytes());
    h[34..36].copy_from_slice(&16u16.to_le_bytes()); // bit per sampel
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&(data_bytes.min(u32::MAX as u64) as u32).to_le_bytes());
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn temp_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("siarkajian-test-{}-{name}", std::process::id()))
    }

    fn data_size_of(path: &Path) -> u32 {
        let mut head = [0u8; 44];
        File::open(path).unwrap().read_exact(&mut head).unwrap();
        u32::from_le_bytes(head[40..44].try_into().unwrap())
    }

    #[test]
    fn wav_tertulis_valid_dan_ukuran_benar() {
        let path = temp_path("valid.wav");
        let mut w = WavWriter16::create(&path, 48000, 1).unwrap();
        // 4800 frame mono = 0,1 detik, termasuk nilai clipping.
        let samples: Vec<f32> = (0..4800)
            .map(|i| if i % 2 == 0 { 2.0 } else { -2.0 })
            .collect();
        w.write_f32(&samples).unwrap();
        assert_eq!(w.frames_written(), 4800);
        assert!((w.duration_seconds() - 0.1).abs() < 1e-9);
        w.finalize().unwrap();

        let mut bytes = Vec::new();
        File::open(&path).unwrap().read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes.len(), 44 + 4800 * 2);
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        let riff_size = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        assert_eq!(riff_size as usize, bytes.len() - 8);
        let data_size = u32::from_le_bytes(bytes[40..44].try_into().unwrap());
        assert_eq!(data_size, 4800 * 2);
        // Clipping dijepit ke i16::MAX / -i16::MAX, bukan meluap.
        let first = i16::from_le_bytes(bytes[44..46].try_into().unwrap());
        let second = i16::from_le_bytes(bytes[46..48].try_into().unwrap());
        assert_eq!(first, i16::MAX);
        assert_eq!(second, -i16::MAX);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn frame_tidak_genap_diabaikan() {
        let path = temp_path("genap.wav");
        let mut w = WavWriter16::create(&path, 44100, 2).unwrap();
        let frames = w.write_f32(&[0.1, 0.2, 0.3]).unwrap();
        assert_eq!(frames, 1);
        w.finalize().unwrap();
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn header_disinkron_berkala_tanpa_finalize() {
        let path = temp_path("berkala.wav");
        let mut w = WavWriter16::create(&path, 48000, 1).unwrap();
        // Di bawah satu detik: header belum wajib bergerak.
        w.write_f32(&vec![0.1f32; 24000]).unwrap();
        // Lewat satu detik audio: header di disk harus sudah
        // menyebut data yang tertulis, tanpa finalize, agar
        // crash sesudah ini tidak menghilangkan rekaman.
        w.write_f32(&vec![0.1f32; 48000]).unwrap();
        assert_eq!(data_size_of(&path), 72000 * 2);
        // Penulisan sesudah sinkron header tetap menyambung di
        // ujung berkas, bukan menimpa data.
        w.write_f32(&vec![0.2f32; 48000]).unwrap();
        assert_eq!(data_size_of(&path), 120000 * 2);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 44 + 120000 * 2);
        w.finalize().unwrap();
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn drop_tanpa_finalize_tetap_memperbaiki_header() {
        let path = temp_path("drop.wav");
        {
            let mut w = WavWriter16::create(&path, 48000, 2).unwrap();
            w.write_f32(&vec![0.1f32; 4800 * 2]).unwrap();
            // Tanpa finalize: seolah aplikasi tertutup mendadak.
        }
        assert_eq!(data_size_of(&path), 4800 * 2 * 2);
        std::fs::remove_file(path).ok();
    }

    #[cfg(unix)]
    #[test]
    fn disk_penuh_ketahuan_saat_tulis_bukan_finalize() {
        // /dev/full selalu gagal ENOSPC saat flush. Galat harus
        // muncul di create/write, bukan ditelan sampai finalize.
        let created = WavWriter16::create("/dev/full", 48000, 1);
        match created {
            Err(_) => {}
            Ok(mut w) => {
                assert!(w.write_f32(&vec![0.1f32; 48000]).is_err());
            }
        }
    }
}
