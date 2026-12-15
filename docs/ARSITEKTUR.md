# Arsitektur SiarKajian

Status: rancangan tahap 0. Belum ada kode yang berfungsi; dokumen ini
adalah rencana modul, bukan klaim implementasi.

## Pipeline

```text
Mic wireless -> receiver -> laptop (USB utama, 3,5 mm cadangan)
        |
        v
[capture] cpal + WASAPI (mode shared)
        |  PCM f32, sample rate perangkat
        v
[ring buffer] lock-free, tidak pernah memblokir callback audio
        |
        v
[resampler + meter + limiter sederhana]
        |  PCM ternormalisasi (mis. 48 kHz)
        +--> [recorder] WAV/FLAC atau MP3 192 kbps -> file lokal
        |
        +--> [encoder MP3] 64/96 kbps
        |         |
        |         v
        |    [icecast-client] source ke AzuraCast, reconnect backoff
        |
        `--> [telegram-rtmp] pipe PCM ke FFmpeg pendamping
                  poster H.264 + AAC -> RTMP Telegram
```

Aturan cabang:

- Callback capture hanya menulis ke ring buffer; tidak ada alokasi,
  lock, atau I/O jaringan di thread audio.
- Tiap cabang punya antrean dan thread sendiri. Cabang yang lambat
  atau putus tidak menahan cabang lain; cabang stream membuang
  buffer lama saat reconnect, cabang rekaman tidak membuang apa pun.
- Rekaman adalah cabang prioritas tertinggi: bila disk lambat atau
  jaringan mati, yang dikorbankan stream, bukan rekaman.

## Modul Rust yang direncanakan

Workspace Cargo dengan crate terpisah agar inti bisa dipakai ulang
(misalnya versi Android ringkas nanti):

| Crate | Tanggung jawab |
|---|---|
| `crates/audio-core` | Capture cpal/WASAPI, ring buffer, resampling, level meter, limiter |
| `crates/recorder` | Tulis WAV/FLAC/MP3, nama file otomatis, metadata sesi |
| `crates/icecast-client` | Klien source Icecast ke AzuraCast, autentikasi DJ/source, reconnect dengan backoff, metadata judul |
| `crates/telegram-rtmp` | Mengelola proses FFmpeg pendamping: poster + AAC ke RTMP, pengawasan dan restart proses |
| `crates/editor` | Decode rekaman, waveform peaks, potong/fade/normalisasi, export MP3 + tag |

Encoder MP3 (LAME) dipakai bersama oleh recorder dan cabang
AzuraCast; pembungkusnya tinggal di crate yang membutuhkannya atau
crate kecil tersendiri bila terbukti perlu. Jangan membuat abstraksi
sebelum tahap 0 membuktikan jalurnya.

## UI Tauri

- Tauri 2, UI web ringan (framework dipilih saat tahap 1 dimulai).
- Layar utama operator: level meter besar, tiga sakelar tujuan
  (Rekam / AzuraCast / Telegram), satu tombol Mulai/Berhenti,
  status tiap cabang, timer, judul kajian/pemateri.
- Layar pengaturan: perangkat input, preset AzuraCast, folder
  rekaman, poster Telegram. Stream Key Telegram ditempel per sesi
  dan tidak disimpan permanen.
- Layar editor (tahap 2): waveform dan potong/export.
- Komunikasi UI <-> Rust lewat command/event Tauri; status cabang
  dikirim sebagai event, bukan polling.

## Penyimpanan dan rahasia

- Preset non-rahasia: file konfigurasi di folder data aplikasi.
- Password AzuraCast: penyimpanan kredensial OS (Windows Credential
  Manager), tidak pernah teks biasa, tidak masuk log.
- Stream Key Telegram: hanya di memori selama sesi, dibuang saat
  berhenti.
- Log lokal berputar (rotasi ukuran), tanpa rahasia, untuk diagnosis
  operator.

## Perkiraan bandwidth upload

- AzuraCast: 64–96 kbps
- Telegram: audio 128 kbps + video poster diam 400–800 kbps
- Total: ±0,7–1 Mbps, wajib diuji di jaringan pondok pada tahap 0.
  Bila sempit, opsi relay Telegram dari server ada di tahap 3
  (lihat RENCANA.md).
