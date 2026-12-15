# Kalam

Aplikasi operator kajian dalam satu tempat: **rekam, live ke AzuraCast,
relay ke channel Telegram, dan edit potong rekaman** — tanpa berpindah
aplikasi.

> Nama resmi sejak 15 Desember 2026: **Kalam** (sebelumnya SiarKajian).
> Logo كلام memakai font Ahad/Ohoud karya Sabbar, emas di hijau zamrud
> gelap; lisensi font itu belum terkonfirmasi tertulis, jadi pastikan
> izinnya sebelum rilis publik/komersial. Folder rekaman lama
> Documents/SiarKajian otomatis diganti nama menjadi Documents/Kalam
> pada jalan pertama, rekaman lama tidak hilang.

> **Status: Tahap 1 dimulai 14 Desember 2026 — aplikasi Tauri 2
> dengan UI glass yang disetujui Arsyad.** Yang berfungsi nyata:
> daftar perangkat input, level meter mic langsung, rekam WAV
> lokal, daftar rekaman lokal. Cabang AzuraCast dan Telegram
> masih terkunci jujur (encoder MP3 live, reconnect, dan pipe
> FFmpeg RTMP belum selesai) dan belum ada yang terbukti di
> laptop pondok. Rincian di [docs/TAHAP1.md](docs/TAHAP1.md);
> program uji tahap 0 tetap ada di [docs/TAHAP0.md](docs/TAHAP0.md).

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
Capture audio (cpal + WASAPI) -> ring buffer -> level meter
        |-- Rekaman lokal: WAV/FLAC atau MP3 192 kbps
        |-- AzuraCast: Icecast, MP3 64/96 kbps, reconnect otomatis
        `-- Telegram: RTMP, audio AAC + gambar poster kajian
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
WASAPI), tanpa DLL tambahan. FFmpeg tidak dibutuhkan untuk uji
devices/meter/record; FFmpeg baru prasyarat terpisah nanti untuk
cabang Telegram. Panduan lengkap di [docs/TAHAP0.md](docs/TAHAP0.md).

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

- Password AzuraCast dan Stream Key Telegram **tidak pernah** ditulis
  di repo, chat, atau log.
- Stream Key Telegram bersifat rahasia per sesi dan tidak disimpan
  permanen oleh aplikasi.

## Dokumen

- [docs/TAHAP1.md](docs/TAHAP1.md) — aplikasi Tauri tahap 1: yang berfungsi, yang terkunci, langkah uji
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
