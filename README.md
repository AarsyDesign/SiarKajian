# Kalam كلام

![Written in Rust](https://img.shields.io/badge/Written_in-Rust-DEA584?logo=rust&logoColor=white)
![Tauri 2](https://img.shields.io/badge/Tauri-2-24C8DB?logo=tauri&logoColor=white)
![Windows](https://img.shields.io/badge/Platform-Windows-0078D6?logo=windows&logoColor=white)
![Release](https://img.shields.io/github/v/release/AarsyDesign/SiarKajian?label=Release)

**Kalam adalah aplikasi operator kajian untuk Windows, ditulis
dalam Rust (Written in Rust) dengan Tauri 2.** Satu aplikasi ringan
untuk merekam kajian secara lokal dan menyiarkannya ke tujuan
streaming, tanpa berpindah-pindah aplikasi.

Prinsip utamanya: **rekaman lokal tidak boleh berhenti atau rusak
karena jaringan.** Internet putus, stream menyambung ulang sendiri,
rekaman tetap jalan.

## Unduh

Unduh versi terbaru dari halaman rilis:

**https://github.com/AarsyDesign/SiarKajian/releases/latest**

Ambil berkas `kalam.exe`, lalu klik dua kali. Tidak perlu install.
Karena exe belum ditandatangani sertifikat berbayar, Windows
SmartScreen mungkin menampilkan peringatan "Unknown publisher" —
klik **More info**, lalu **Run anyway**.

Di dalam aplikasi ada tombol **Periksa Update** di Pengaturan yang
membaca rilis terbaru dari repo ini dan memberi tahu bila ada versi
baru.

## Fitur yang sudah berfungsi

- **Rekam lokal WAV** ke `Documents/Kalam/rekaman`, dengan pilihan
  perangkat input (mic bawaan laptop atau receiver wireless yang
  terbaca Windows), level meter langsung, dan penanda bab saat
  merekam.
- **Pemutaran rekaman di aplikasi**: putar, jeda, lompat posisi,
  dari daftar arsip maupun bar pemutar bawah.
- **Tujuan siaran generik bernama bebas** — nama tujuan ditentukan
  operator, mengikuti server yang dicolok, tidak terkunci satu merek:
  - **Icecast** (misalnya AzuraCast atau server Icecast lain):
    host, port, mount, username source/DJ, kata sandi, bitrate
    MP3 64–192 kbps, reconnect otomatis bertahap.
  - **RTMP multi-stream** (misalnya Telegram atau server RTMP
    lain): banyak tujuan sekaligus dari suara yang sama, alamat
    server, Stream Key, poster JPG/PNG atau poster bawaan.
  - Setiap tujuan cabang independen: satu tujuan mati tidak
    menjatuhkan rekaman lokal maupun tujuan lain.
  - Struktur Shoutcast dan SRT sudah disiapkan, mesinnya belum
    aktif dan tombolnya menolak dengan jujur.
- **Dua bahasa**: Indonesia dan Arab (RTL penuh), diganti dari dock
  atau Pengaturan, pilihan tersimpan.
- **Rahasia aman**: kata sandi source dan Stream Key diisi operator
  di aplikasi, tersimpan di Windows Credential Manager, tidak
  pernah ditulis di repo, log, atau berkas pengaturan, dan tidak
  ditampilkan lagi.
- Keadaan kosong jujur: tidak ada data contoh palsu. Halaman Editor
  dan Terjadwal masih pratinjau belum berfungsi dan berlabel jelas.

Catatan status v0.2.0: rekaman lokal terbukti jalan di Windows.
Siaran Icecast/RTMP teruji lokal, belum teruji live ke server
sungguhan dan laptop pondok.

## Syarat FFmpeg untuk siaran

Rekaman lokal jalan tanpa apa pun. Untuk **siaran** Icecast/RTMP,
Kalam memakai FFmpeg pendamping agar exe tetap ringan. Pasang
sekali di Windows:

```powershell
winget install --id Gyan.FFmpeg -e
```

Atau letakkan `ffmpeg.exe` di folder yang sama dengan `kalam.exe`.
Status FFmpeg tampil di Pengaturan; tanpa FFmpeg tujuan siaran
menolak mulai dengan alasan yang jelas. Rincian:
[docs/SIARAN.md](docs/SIARAN.md).

## Kenapa Rust

- **Written in Rust**: inti audio, hub cabang, klien Icecast, dan
  pemeriksa update adalah Rust native; antarmuka Tauri 2.
- Ringan dan portabel: satu exe sekitar 16 MB, tanpa installer,
  tanpa runtime tambahan.
- Capture audio lewat cpal + WASAPI, cukup untuk rekaman berjam-jam
  di laptop pondok biasa.
- Bukan web app: browser tidak bisa koneksi Icecast/RTMP mentah dan
  rapuh untuk rekaman panjang.

```text
Mic wireless -> receiver -> laptop
        |
Capture audio (cpal + WASAPI) -> hub audio -> level meter
        |-- Rekaman lokal: WAV di laptop
        |-- Tujuan Icecast bernama bebas: MP3 64-192 kbps, reconnect
        `-- Tujuan RTMP bernama bebas (banyak sekaligus): AAC + poster
```

## Bangun dari sumber

Butuh Rust stable dan dependensi Tauri 2 untuk Windows
(WebView2, Build Tools). Build rilis:

```powershell
cd src-tauri
cargo build --release
```

Hasilnya `target/release/kalam.exe`. Repo ini juga membangun exe
Windows otomatis lewat GitHub Actions pada setiap push ke `main`.

Uji logika inti:

```powershell
cargo test --workspace
```

## Font dan lisensi

Logo كلام memakai font **Hayyakum Allah Taweel (Bold)**. Judul Arab
memakai Hayyakum, teks biasa Arab **Readex Pro**, teks Indonesia
**Plus Jakarta Sans**. Ketiganya berlisensi **SIL Open Font
License 1.1**: boleh dipakai dan didistribusikan bersama aplikasi,
termasuk komersial, selama pemberitahuan copyright dan teks lisensi
disertakan. Teks lisensi Hayyakum ada di
`app/fonts/OFL-Hayyakum.txt`. Seluruh atribusi pihak ketiga
(font, ikon Lucide, foto Unsplash) dikumpulkan di
[docs/ATRIBUSI.md](docs/ATRIBUSI.md) dan tidak ditampilkan di
antarmuka.

## Dokumen

- [docs/SIARAN.md](docs/SIARAN.md) — tujuan siaran generik, protokol, FFmpeg pendamping
- [docs/UPDATE.md](docs/UPDATE.md) — pemeriksa update dan rilis
- [docs/TAHAP1.md](docs/TAHAP1.md) — aplikasi Tauri: yang berfungsi, langkah uji
- [docs/ARSITEKTUR.md](docs/ARSITEKTUR.md) — pipeline dan modul Rust
- [docs/RENCANA.md](docs/RENCANA.md) — rencana tahap pengembangan

## Yang tidak dibuat

DAW lengkap, multitrack, efek studio, mixer rumit. Fokusnya alat
operator kajian, bukan aplikasi produksi musik.

---

Nama resmi sejak 15 Desember 2026: **Kalam** (sebelumnya
SiarKajian, nama repo dipertahankan). Folder rekaman lama
`Documents/SiarKajian` otomatis diganti nama menjadi
`Documents/Kalam` pada jalan pertama, rekaman lama tidak hilang.
