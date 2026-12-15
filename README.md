# Kalam

Aplikasi operator kajian dalam satu tempat: **rekam lokal dan siaran
ke tujuan generik bernama bebas** (Icecast untuk AzuraCast/server
Icecast lain, RTMP multi-stream untuk Telegram/server RTMP lain,
struktur Shoutcast/SRT disiapkan) — tanpa berpindah aplikasi.

> Nama resmi sejak 15 Desember 2026: **Kalam** (sebelumnya SiarKajian).
> Logo كلام memakai font Hayyakum Allah Taweel (Bold), putih lembut seamless
> transparan di dock dan berlatar hijau zamrud pada ikon aplikasi;
> berlisensi SIL Open Font License 1.1, teks lisensi dan pemberitahuan
> copyright ada di app/fonts/OFL-Hayyakum.txt; seluruh atribusi dan
> lisensi pihak ketiga dikumpulkan di docs/ATRIBUSI.md dan tidak
> ditampilkan di antarmuka. Judul Arab dan tombol
> khusus memakai Hayyakum, teks biasa Arab Readex Pro, teks Indonesia
> Plus Jakarta Sans. Folder rekaman lama
> Documents/SiarKajian otomatis diganti nama menjadi Documents/Kalam
> pada jalan pertama, rekaman lama tidak hilang.

> **Status v0.2.0, 15 Desember 2026 — aplikasi Tauri 2 UI glass
> dua bahasa (Indonesia/Arab RTL).** Berfungsi nyata: daftar
> perangkat input, level meter mic, rekam WAV lokal, daftar
> rekaman, tujuan siaran generik Icecast + RTMP multi-stream
> dengan reconnect cabang independen, dan pemeriksa update.
> Encoder memakai FFmpeg pendamping terpisah agar exe ringan.
> Belum teruji live ke server sungguhan dan di laptop pondok.
> Rincian: [docs/SIARAN.md](docs/SIARAN.md),
> [docs/UPDATE.md](docs/UPDATE.md), [docs/TAHAP1.md](docs/TAHAP1.md).

## Latar belakang

Operator kajian di pondok selama ini memakai OBS + Audacity + Winamp
dengan plugin DSP SHOUTcast untuk relay ke AzuraCast. Di laptop pondok
yang baru, plugin DSP tersebut tidak bisa dipasang. Kalam
menggantikan ketiganya dengan satu aplikasi yang fokus dan ringan.

## Arsitektur tiga cabang

Satu sumber audio bercabang ke tiga tujuan yang bisa dinyalakan
sendiri-sendiri dan **tidak saling menjatuhkan**:

```text
Mic wireless -> receiver -> laptop
        |
Capture audio (cpal + WASAPI) -> hub audio -> level meter
        |-- Rekaman lokal: WAV di laptop
        |-- Tujuan Icecast bernama bebas: MP3 64-192 kbps, reconnect
        `-- Tujuan RTMP bernama bebas (banyak sekaligus): AAC + poster
```

Prinsip utama: **rekaman lokal tidak boleh berhenti atau rusak karena
jaringan.** Internet putus, stream reconnect sendiri, rekaman tetap
jalan.

## Keputusan platform

**Tauri 2 + Rust, Windows dulu.**

- Bukan web app: browser tidak bisa koneksi Icecast/RTMP mentah dan
  rapuh untuk rekaman berjam-jam.
- Bukan Android utama: kompromi mixer, baterai, dan editor. Versi
  Android ringkas (live + rekam) mungkin belakangan, memakai inti
  Rust yang sama.
- Bukan native Windows murni: pengembangan lebih lambat dan terkunci
  di Windows, padahal Rust + WASAPI sudah cukup untuk capture.

## Jalankan program uji tahap 0: cukup .exe, tanpa Rust

Atas kata Arsyad 14 Desember 2026 ("Jadikan exe aja"), jalur utama
sekarang **tidak perlu memasang Rust/Cargo/Build Tools** di laptop
pondok. Salin tiga berkas dari folder `dist/` ke satu folder di
laptop Windows, lalu klik dua kali `MULAI-DISINI.bat`:

```text
dist/siarkajian-spike.exe   (1.299.968 byte, PE32+ Windows x86-64)
dist/MULAI-DISINI.bat
dist/MULAI-DISINI.txt
```

Terminal bantuan terbuka, folder `rekaman` dibuat otomatis, dan
daftar perangkat input audio langsung ditampilkan. Exe hanya
bergantung pada DLL sistem Windows (termasuk mmdevapi untuk
WASAPI), tanpa DLL tambahan. FFmpeg pendamping hanya untuk cabang
siaran; rekaman lokal tidak membutuhkannya. Panduan lengkap di
[docs/TAHAP0.md](docs/TAHAP0.md) dan [docs/SIARAN.md](docs/SIARAN.md).

Jalur cadangan pengembang tetap ada: `install.ps1` membangun dari
sumber di laptop (memasang Rust dan Build Tools lewat winget), dan
`update.ps1` memperbaruinya. Itu bukan lagi jalur utama.

Catatan jujur: Muse tidak bisa mengakses laptop pondok dari jauh
kecuali Arsyad memasang jalur aksesnya sendiri, dan Muse tidak
meminta password laptop.

## Cara jalan sementara (sebelum aplikasi jadi)

Tidak perlu menunggu Kalam:

1. **AzuraCast + rekaman: BUTT** (Broadcast Using This Tool, gratis,
   Windows). Stream dan rekam bersamaan dengan bitrate berbeda,
   misalnya stream MP3 96 kbps dan rekaman 192 kbps.
   - Di panel AzuraCast: Live Streaming > Streamer/DJ Accounts,
     salin Server, Port DJ, Mount `/`, username dan password DJ dari
     kotak Connection Information. Nilai persisnya per stasiun.
   - Di BUTT: Settings > Main > ADD server, Type **Icecast**,
     Address = hostname server saja (tanpa `https://`), Port = port
     DJ, mountpoint `/`, user dan password DJ.
   - Tab Audio: pilih perangkat input, codec MP3. Tab Rec: folder
     dan nama file rekaman.
2. **Telegram: OBS** dengan poster kajian sebagai gambar diam.
   - Di channel Telegram (admin): mulai Live Stream, pilih stream
     dengan aplikasi lain. Telegram memberi Server URL dan Stream Key.
   - Di OBS: Settings > Stream, Service **Custom**, tempel Server URL
     dan Stream Key. Scene berisi poster + Audio Input Capture.
   - Urutan: mulai streaming di OBS dulu, lalu Start Streaming di
     Telegram.

Uji dulu 10 menit sebelum kajian, termasuk putus-sambung internet,
dan pastikan rekaman tetap jalan.

## Keamanan

- Rahasia tujuan (kata sandi source, Stream Key) **tidak pernah**
  ditulis di repo, chat, log, atau berkas pengaturan. Operator
  mengisinya di aplikasi; tersimpan di Windows Credential Manager
  dan tidak ditampilkan lagi.

## Dokumen

- [docs/SIARAN.md](docs/SIARAN.md) — tujuan siaran generik, protokol, FFmpeg pendamping
- [docs/UPDATE.md](docs/UPDATE.md) — pemeriksa update, batas repo privat, aktivasi paket bertanda tangan
- [docs/TAHAP1.md](docs/TAHAP1.md) — aplikasi Tauri tahap 1: yang berfungsi, langkah uji
- [docs/TAHAP0.md](docs/TAHAP0.md) — program uji tahap 0: cara
  menjalankan di laptop pondok, urutan uji, tabel hasil
- [docs/PLAN_EKSEKUSI.md](docs/PLAN_EKSEKUSI.md) — plan eksekusi
  lengkap: perangkat keras, prasyarat, uji tahap 0 dan kriteria
  lulusnya, fitur tiap tahap, urutan modul, risiko
- [docs/RENCANA.md](docs/RENCANA.md) — rencana tahap 0–3
- [docs/ARSITEKTUR.md](docs/ARSITEKTUR.md) — pipeline dan modul Rust

## Yang tidak dibuat

DAW lengkap, multitrack, efek studio, mixer rumit. Fokusnya alat
operator kajian, bukan aplikasi produksi musik.
