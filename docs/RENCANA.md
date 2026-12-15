# Rencana SiarKajian

Dibuat 14 Desember 2026 atas perintah Arsyad. Nama kerja sementara:
**SiarKajian** (nama final menunggu keputusan Arsyad).

Kebutuhan: satu aplikasi di laptop pondok untuk merekam kajian,
streaming ke AzuraCast, relay ke channel Telegram, dan mengedit
potongan rekaman — menggantikan OBS + Audacity + Winamp/DSP SHOUTcast
(plugin DSP tidak bisa dipasang di laptop pondok yang baru). Beberapa
aplikasi serupa pernah dibuat tapi belum ada yang selesai, jadi
lingkup dijaga sempit dan bertahap.

Keputusan platform: **Tauri 2 + Rust, Windows dulu.** Android ringkas
belakangan bila perlu, memakai inti Rust yang sama.

## Prinsip yang tidak boleh dilanggar

1. **Rekaman lokal tidak boleh jatuh karena jaringan.** Tiga cabang
   (rekam, AzuraCast, Telegram) independen; internet putus hanya
   memengaruhi cabang stream, yang reconnect sendiri.
2. **Satu tombol untuk operator.** Mulai Live + Rekam, selesai.
   Pengaturan server tersimpan sebagai preset.
3. **Rahasia tidak disimpan sembarangan.** Password AzuraCast tidak
   ditulis di repo/log; Stream Key Telegram per sesi, tidak disimpan
   permanen.
4. **Lingkup sempit.** Bukan DAW, bukan multitrack, bukan mixer.

## Tahap 0 — pembuktian teknis

Tujuan: membuktikan jalur audio dan jaringan sebelum membangun UI.

- [ ] Perangkat audio Windows terbaca (cpal/WASAPI), level meter jalan
- [ ] Rekam WAV 30 menit tanpa putus, file utuh
- [ ] Konek ke AzuraCast sebagai DJ/source, stream MP3 stabil
- [ ] Reconnect otomatis saat jaringan diputus sengaja; rekaman utuh
- [ ] RTMP ke Telegram dengan poster, audio sinkron
- [ ] Uji upload di jaringan pondok (perkiraan total 0,7–1 Mbps:
      AzuraCast ±96 kbps + Telegram audio 128 kbps + video poster
      diam 400–800 kbps)

Keluar tahap 0 hanya bila kelima jalur terbukti di laptop pondok
sebenarnya, bukan hanya di mesin pengembangan.

## Tahap 1 — MVP operator

- Preset AzuraCast tersimpan (server, port DJ, mount, username;
  password di penyimpanan kredensial OS, bukan teks biasa)
- Pilih perangkat input audio
- Satu tombol **Mulai Live + Rekam**, tujuan bisa dinyalakan
  sendiri-sendiri: Rekam / AzuraCast / Telegram
- Judul kajian dan pemateri; nama file rekaman otomatis
  (tanggal + judul)
- Timer, status koneksi tiap cabang, bitrate, ukuran file
- Log sederhana yang bisa dibaca operator saat ada masalah
- Tempel Server URL + Stream Key Telegram per sesi

## Tahap 2 — editor waveform

- Waveform rekaman, potong awal/akhir/tengah
- Fade in/out, normalisasi loudness
- Export MP3 + tag judul/pemateri/tanggal
- Bantu trim hening di awal/akhir

## Tahap 3 — penyempurnaan

- Penanda bab saat live (tombol Tandai)
- Preset arsip dan nama file
- Upload hasil edit ke server/Drive
- Mode operator terkunci agar pengaturan server tidak mudah terubah
- Relay Telegram dari server (VPS) bila upload laptop terbukti sempit:
  laptop hanya kirim ke AzuraCast, server meneruskan ke Telegram

## Risiko teknis

- **Encoder MP3:** encoder MP3 Rust murni belum sematang LAME.
  Rencana: bundel LAME (perhatikan lisensi LGPL dan cara distribusi
  di installer Windows). Alternatif Opus untuk stream dipertimbangkan
  hanya bila kompatibilitas pendengar AzuraCast terbukti aman; MP3
  tetap pilihan utama.
- **FFmpeg bundling:** cabang Telegram memakai FFmpeg sebagai
  pendamping (poster H.264 + AAC ke RTMP), bukan menulis encoder
  H.264/RTMP dari nol. Risiko: ukuran installer, lisensi build
  FFmpeg yang dipilih, dan proses pendamping yang harus diawasi
  (restart bila mati, tanpa menjatuhkan rekaman).
- **Perangkat audio Windows:** alur saat ini mic wireless langsung
  ke laptop (receiver mic wireless menjadi perangkat input laptop),
  tanpa mixer. Sample rate perangkat bisa berbeda-beda; perlu
  resampling yang benar dan uji di perangkat pondok sebenarnya.
  Mode shared WASAPI agar aplikasi lain tetap bisa mengakses input
  yang sama selama masa transisi. Rekaman wajib lokal di laptop,
  bukan bergantung server/cloud.
- **Koneksi panjang:** kajian berjam-jam; clock drift, buffer, dan
  reconnect harus diuji durasi penuh, bukan hanya beberapa menit.
- **Telegram tidak bisa diotomatiskan penuh:** memulai Live Stream
  channel dan mengambil Stream Key tetap tindakan admin di Telegram.
  Bot API tidak bisa bergabung/mengendalikan live stream; userbot
  tidak dipakai karena rapuh dan berisiko untuk akun.

## Solusi sementara

Sampai tahap 1 jadi, kajian berikutnya memakai BUTT (AzuraCast +
rekam) dan OBS (Telegram RTMP poster). Langkahnya ada di README.

## Pertanyaan terbuka untuk Arsyad

1. Receiver mic wireless punya USB-C dan jack 3,5 mm; laptop
   punya USB-A dan jack 3,5 mm. Rencana memakai converter
   USB-C ke USB-A agar jalur digital USB yang dipakai (adapter
   harus mendukung data/audio, bukan charge-only). Jalur 3,5 mm
   analog menjadi cadangan dan ikut diuji.
2. Koneksi AzuraCast: akun DJ/Streamer atau source utama?
3. Bitrate stream yang biasa dipakai?
4. Laptop pondok Windows 10 atau 11?
5. Nama final aplikasi: SiarKajian / MajelisLive / KajianCast / lain?

## Sumber verifikasi (14 Des 2026)

- BUTT stream+rekam beda bitrate, Icecast/Shoutcast, Windows:
  https://manpages.ubuntu.com/manpages/focal/man1/butt.1.html
- AzuraCast DJ lewat BUTT (port DJ, mount `/`, username/password DJ):
  https://fullmetalhosting.com/help/go-live-with-butt/
- Telegram live stream RTMP Server URL + Stream Key:
  https://telegramchannels.io/articles/how-to-stream-to-a-telegram-channel-with-obs
