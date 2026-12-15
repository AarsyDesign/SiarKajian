# Tahap 1 SiarKajian — aplikasi Tauri, rekaman lokal nyata

Dimulai 14 Desember 2026 setelah Arsyad menyetujui UI glass:
"Oke, next lanjutkan. Ini dah oke nih". Arah UI final terkunci
di [PLAN_EKSEKUSI.md](PLAN_EKSEKUSI.md): background pemandangan
Unsplash tiap halaman, panel glassmorphic Orbit, dock ikon
melayang tengah kiri tanpa teks, typography Cyberpunk sedikit,
interaksi hidup. Varian pink neon/full Notee ditinggalkan
karena menyilaukan.

## Struktur

| Bagian | Isi |
|---|---|
| `app/` | Frontend UI glass (dari `preview/glass.html`) + `backgrounds/` foto Unsplash |
| `src-tauri/` | Lapisan Tauri 2: jendela, perintah ke frontend, ikon, konfigurasi bundle NSIS |
| `crates/app-core` | Mesin sesi: monitor mic, rekam WAV lokal, daftar rekaman, status cabang terkunci |
| `crates/audio-core`, `crates/recorder` | Capture cpal dan penulis WAV tahap 0 yang sudah teruji |

## Yang sudah berfungsi nyata

- **Daftar perangkat input** dari sistem (WASAPI di Windows),
  dipilih di Pengaturan; perangkat bawaan dipilih otomatis.
- **Level meter langsung** dari mic terpilih: segmen dBFS,
  peak hold, penanda CLIP, gelombang langsung, gain −10..+10 dB
  yang benar-benar diterapkan ke meter dan rekaman.
- **Rekam WAV lokal**: tombol Mulai Rekam Lokal membuat berkas
  `Documents/SiarKajian/rekaman/YYYY-MM-DD_HHMM_judul-kajian.wav`
  (nama tidak menimpa berkas lama), timer dan ukuran berkas
  nyata, penanda bab selama sesi, Berhenti membuka konfirmasi
  lalu ringkasan (durasi, ukuran, potongan audio hilang).
  Menutup jendela saat merekam memfinalisasi WAV dulu.
- **Daftar rekaman lokal** dari folder rekaman: judul dari nama
  berkas, tanggal, durasi WAV dari header, ukuran, pencarian
  dan filter WAV/MP3.
- Rekaman lokal **tidak bergantung jaringan** dan sakelarnya
  dikunci selalu jalan.

## Yang belum berfungsi, jujur

- **Radio AzuraCast terkunci**: belum terhubung, tidak
  menyiarkan apa pun. Encoder MP3 live (LAME) dan reconnect
  otomatis adalah pekerjaan berikutnya.
- **Telegram terkunci**: belum terhubung, tidak menyiarkan
  apa pun. Pipe FFmpeg RTMP + poster adalah pekerjaan
  berikutnya.
- Aplikasi **tidak meminta** kata sandi AzuraCast atau Stream
  Key Telegram di tahap ini.
- Editor waveform, pemutaran rekaman, ekspor MP3, dan jadwal
  masih tampilan pratinjau berlabel belum berfungsi.
- Penanda bab baru tercatat di sesi berjalan, belum tersimpan
  ke berkas/metadata.
- Belum ada bukti jalan di laptop pondok: capture receiver
  wireless, rekam panjang, dan exe aplikasi masih harus diuji
  di perangkat sebenarnya (uji tahap 0 tetap berlaku).

## Menjalankan untuk pengembangan

Frontend saja (tanpa mic/rekaman, mode pratinjau browser):

```text
buka app/index.html di browser
```

Aplikasi Tauri (butuh Rust; di Windows juga WebView2 yang
biasanya sudah ada):

```text
cd src-tauri
cargo run
```

Bundle installer Windows (NSIS) lewat Tauri CLI bila tersedia:

```text
cargo tauri build
```

Catatan lingkungan pengembangan Muse (VM Linux): dependensi
sistem WebKitGTK untuk build Tauri Linux tidak tersedia dan
mirror apt tidak terjangkau, jadi lapisan Tauri diverifikasi
dan dibangun untuk target Windows (`x86_64-pc-windows-gnu`)
lewat cargo-zigbuild.

Bukti 14 Desember 2026:

- `cargo test --workspace` di akar: 17 test lulus, 0 gagal.
- Uji mesin sesi melawan perangkat ALSA null VM
  (`crates/app-core/tests/engine_null.rs`, diabaikan bawaan):
  event level tiba, WAV terekam, ringkasan dan daftar rekaman
  benar.
- Sintaks dua skrip frontend lulus `node --check`; render
  Chromium headless tanpa error konsol.
- `cargo check --target x86_64-pc-windows-gnu` lapisan Tauri
  lulus; build release menghasilkan
  `dist/siarkajian.exe` PE32+ GUI x86-64 16.209.920 byte
  (SHA-256
  `392a6d7cf997f6f8fb82f4f408a438cd782021cdfce5f8248b09696d0d71e0f0`)
  plus `WebView2Loader.dll` yang harus berdampingan, dikemas
  di `dist/siarkajian-tahap1-windows.zip` 7.820.610 byte.
  Exe belum ditandatangani digital dan belum dijalankan di
  Windows/laptop pondok.

## Langkah uji di laptop pondok

1. Colok receiver mic wireless lewat converter USB-C ke USB-A
   data/audio.
2. Jalankan aplikasi SiarKajian, buka Pengaturan, pastikan
   receiver terbaca di daftar Input mic dan terpilih.
3. Bicara ke mic: meter harus bergerak, peak tidak menyentuh
   CLIP terus-menerus; atur gain bila perlu.
4. Isi judul dan pemateri, tekan Mulai Rekam Lokal, rekam
   beberapa menit, tekan Tandai sekali, lalu Berhenti.
5. Periksa ringkasan sesi dan halaman Rekaman: berkas WAV ada
   di `Documents/SiarKajian/rekaman`, durasi dan ukuran masuk
   akal, tidak ada potongan audio hilang.
6. Putar berkas WAV itu di pemutar biasa untuk memastikan
   suara utuh.
7. Catat hasilnya; kegagalan apa adanya, jangan dinyatakan
   lulus tanpa bukti berkas.
