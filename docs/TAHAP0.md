# Tahap 0 SiarKajian — program uji dan cara mengujinya

Dimulai 14 Desember 2026 atas perintah Arsyad: "Mulai tahap 0
SiarKajian". Dokumen ini adalah panduan menjalankan program uji
teknis `siarkajian-spike` di laptop pondok Windows dan mencatat
hasilnya. Kriteria lulus lengkap ada di
[PLAN_EKSEKUSI.md](PLAN_EKSEKUSI.md) bagian 6 (uji 0.1–0.11).

> Program uji ini **bukan** aplikasi operator dan **belum** membuktikan
> apa pun di laptop pondok. Yang sudah terbukti di mesin pengembangan
> dicatat terpisah di bawah; sisanya hanya bisa dibuktikan dengan
> perangkat sebenarnya.

## Apa yang sudah dibuat

Workspace Cargo dengan crate:

| Crate | Isi tahap 0 |
|---|---|
| `crates/audio-core` | Daftar perangkat input, capture cpal (WASAPI di Windows), level meter peak/RMS dBFS |
| `crates/recorder` | Penulis WAV PCM 16-bit lokal, header diperbaiki saat finalisasi, sampel clipping dijepit |
| `crates/icecast-client` | Handshake source Icecast (PUT/SOURCE) + kirim byte dari file MP3 dengan pacing bitrate |
| `crates/telegram-rtmp` | Penyusun argumen FFmpeg pendamping (poster + AAC ke RTMP), perintah tampil selalu tersensor |
| `crates/siarkajian-spike` | CLI uji: `devices`, `meter`, `record`, `icecast-send`, `telegram-plan` |

Yang **belum** ada dan belum terbukti, jujur:

- Encoder MP3 live (LAME) untuk cabang AzuraCast dan rekaman MP3.
  `icecast-send` baru membuktikan handshake dan pengiriman file MP3
  yang sudah jadi.
- Menjalankan FFmpeg dengan pipe audio mic ke Telegram. Baru
  susunan perintahnya yang dibuat dan diuji unit.
- Ring buffer tiga cabang, resampling, limiter, reconnect otomatis,
  tahan sleep, UI Tauri. Itu tahap 1 setelah uji perangkat lulus.

## Jalankan di laptop pondok: cukup .exe, tanpa Rust

Atas kata Arsyad 14 Desember 2026 ("Agar tidak perlu install rust
bisa ga? Khawatir besar kargonya" lalu "Jadikan exe aja"), jalur
utama sekarang adalah berkas .exe jadi. **Laptop pondok tidak
memasang Rust, Cargo, atau Build Tools.**

1. Salin tiga berkas dari folder `dist/` proyek ini ke satu folder
   di laptop Windows (unduh lampiran dari chat, atau lewat
   flashdisk):

   ```text
   siarkajian-spike.exe   1.299.968 byte
   MULAI-DISINI.bat
   MULAI-DISINI.txt
   ```

2. Colok receiver mic wireless lewat converter USB-C ke USB-A
   data/audio, lalu klik dua kali `MULAI-DISINI.bat`. Terminal
   bantuan terbuka di folder yang sama dengan exe, folder
   `rekaman` dibuat otomatis, dan perintah `devices` langsung
   jalan menampilkan perangkat input audio.
3. Bila Windows SmartScreen memberi peringatan karena exe belum
   ditandatangani digital, pilih "More info" lalu "Run anyway"
   hanya bila berkasnya memang diterima dari Arsyad/Muse.
4. Memperbarui nanti cukup mengganti `siarkajian-spike.exe` dengan
   versi baru; tidak ada yang perlu dipasang ulang.

Exe ini hanya bergantung pada DLL sistem Windows (KERNEL32,
WS2_32, ole32, mmdevapi untuk WASAPI, dan sejenisnya), tanpa DLL
tambahan yang harus disalin. **FFmpeg tidak dibutuhkan** untuk uji
devices/meter/record; FFmpeg baru menjadi prasyarat terpisah nanti
untuk cabang Telegram.

Jalur cadangan pengembang: `install.ps1` tetap ada untuk membangun
dari sumber langsung di laptop (memasang Rust dan Build Tools lewat
winget, lalu `cargo build --release`), dan `update.ps1` untuk
memperbaruinya. Itu bukan lagi jalur utama dan tidak perlu dipakai
di laptop pondok.

Catatan jujur soal akses: **Muse tidak bisa mengakses laptop pondok
dari jauh** kecuali Arsyad memasang jalur aksesnya sendiri, dan
**Muse tidak meminta password laptop**. Menyalin exe dan uji
perangkat tetap tangan Arsyad; Muse menyiapkan berkas dan
panduannya dari sini.

## Prasyarat di laptop pondok

1. **Converter USB-C female ke USB-A male yang mendukung data/audio**
   (bukan charge-only), sesuai checklist di PLAN_EKSEKUSI.md.
   Receiver mic wireless dicolok lewat converter itu (jalur utama)
   dan, untuk perbandingan, lewat jack 3,5 mm (jalur cadangan).
2. **Berkas .exe dari folder `dist/`** — tanpa Rust/Cargo/Build
   Tools. FFmpeg hanya prasyarat terpisah nanti untuk cabang
   Telegram, bukan untuk uji devices/meter/record.
4. Folder khusus rekaman dengan ruang disk cukup (WAV 48 kHz stereo
   ±690 MB/jam; mono separuhnya).
5. Untuk uji AzuraCast: nilai koneksi dari panel (server, port DJ,
   mount, username) disiapkan Arsyad. **Password tidak dikirim ke
   chat dan tidak ditulis di file**; dimasukkan lewat env di
   terminal laptop saat uji saja.
6. Untuk uji Telegram: akses admin channel untuk memulai Live
   Stream dan mengambil Server URL + Stream Key. Stream Key tidak
   dikirim ke chat.

## Membangun dan menjalankan

Cara utama adalah exe di folder `dist/` di atas; perintah
dijalankan di folder yang sama dengan exe itu:

```powershell
.\siarkajian-spike.exe --help
.\siarkajian-spike.exe devices
```

`devices` harus menampilkan receiver mic wireless. Catat indeks dan
nama persisnya; pilihan perangkat di perintah lain bisa memakai
indeks itu atau potongan namanya, mis. `--device 1` atau
`--device "Wireless"`.

## Urutan uji di laptop pondok

Ikuti urutan ini; tiap uji dicatat di tabel hasil di bawah.

### Uji A — capture dan meter (0.1, 0.2, 0.11)

```powershell
.\siarkajian-spike.exe meter --device <receiver> --seconds 300
```

- Jalur USB dulu, bicara normal 5 menit: meter bergerak mengikuti
  suara, tidak ada dengung/putus-putus, peak tertinggi di zona aman
  (kira-kira -12 sampai -3 dBFS untuk suara keras).
- Ulangi lewat jack 3,5 mm, catat perbandingan level dan noise.
- Suara keras dekat mic tidak boleh membuat peak menempel 0 dBFS
  terus-menerus; suara pelan tetap terlihat di meter.

### Uji B — rekam lokal (0.3, 0.4, 0.8, 0.9)

```powershell
.\siarkajian-spike.exe record --device <receiver> --out rekaman\uji-30menit.wav --seconds 1800
.\siarkajian-spike.exe record --device <receiver> --out rekaman\uji-2jam.wav --seconds 7200
```

- File diputar utuh awal sampai akhir, durasi sesuai (selisih
  < 1 detik), **potongan terbuang harus 0**. Bila ada peringatan
  potongan terbuang, uji tidak lulus dan penyebabnya dicatat.
- Di tengah rekaman pendek terpisah, cabut receiver lalu colok lagi:
  program tidak crash, file yang sudah tertulis difinalisasi dan
  bisa diputar, ada pesan gagal yang jelas.
- Selama rekam panjang, laptop tidak boleh sleep. Program uji ini
  belum menahan sleep (itu tahap 1), jadi untuk uji 0.9 atur daya
  Windows sementara dan catat; penahan sleep otomatis dibuktikan
  di tahap 1.

### Uji C — AzuraCast (0.5, 0.7 sebagian, 0.10 sebagian)

Siapkan file MP3 contoh (mis. rekaman kajian lama) untuk membuktikan
handshake. Password dimasukkan lewat env di terminal yang sama:

```powershell
$env:SIARKAJIAN_ICECAST_PASSWORD = "<diisi langsung di laptop, jangan lewat chat>"
.\siarkajian-spike.exe icecast-send --host <server> --port <port-dj> --mount / --username <user-dj> --file contoh.mp3 --bitrate-kbps 96 --name "Uji Tahap 0"
Remove-Item Env:SIARKAJIAN_ICECAST_PASSWORD
```

- Respons server harus 200 dan suara terdengar di pemutar radio.
- Bila ditolak (401/403), catat baris statusnya persis; coba metode
  `--method source` bila jalur DJ mengharuskannya, dan catat mana
  yang diterima AzuraCast.
- Ini baru membuktikan handshake + kirim file. Stream live dari mic
  menunggu encoder MP3; jangan dinyatakan lulus 0.5 penuh sebelum
  itu.

### Uji D — Telegram (0.6 persiapan)

```powershell
.\siarkajian-spike.exe telegram-plan --server-url <server-url-dari-telegram> --poster poster.png
```

- Perintah FFmpeg yang ditampilkan harus tersensor (Stream Key
  tidak tampil) dan poster terbaca.
- Siaran sungguhan ke channel dilakukan setelah pipe audio mic ke
  FFmpeg dibangun; untuk sekarang jalur sementara tetap OBS
  (lihat README). Jangan menyatakan 0.6 lulus dari uji ini.

### Uji E — putus internet dan upload (0.7, 0.10)

Uji penuhnya butuh tiga cabang jalan bersamaan (tahap 1). Di tahap 0
yang bisa diukur sekarang: kecepatan upload jaringan pondok dan
stabilitas kiriman `icecast-send` 30 menit dari file MP3 panjang.
Catat angkanya untuk keputusan relay server di tahap 3.

## Tabel hasil uji perangkat sebenarnya

Diisi saat uji di laptop pondok. Kosong berarti belum diuji.

| Uji | Tanggal | Perangkat/jalur | Hasil | Catatan |
|---|---|---|---|---|
| 0.1 Capture USB + meter 5 menit | | | | |
| 0.2 Capture 3,5 mm + perbandingan | | | | |
| 0.3 Rekam 30 menit | | | | |
| 0.4 Rekam 2 jam | | | | |
| 0.5 Konek AzuraCast (handshake file) | | | | |
| 0.5b Stream live mic AzuraCast (setelah encoder) | | | | |
| 0.6 RTMP Telegram poster + audio | | | | |
| 0.7 Putus internet 2 menit | | | | |
| 0.8 Cabut receiver | | | | |
| 0.9 Laptop tidak sleep | | | | |
| 0.10 Upload jaringan pondok | | | | |
| 0.11 Gain/limiter suara keras-pelan | | | | |

## Yang sudah terbukti di mesin pengembangan (14 Des 2026)

Di VM Linux pengembangan (bukan laptop pondok):

- `cargo test --workspace`: 13 unit test lulus (level meter, WAV,
  base64/header Icecast, argumen FFmpeg dan sensor Stream Key).
- `cargo build --workspace`: bersih.
- `cargo check --workspace --target x86_64-pc-windows-gnu`: lulus.
- **`.exe` Windows sungguhan sudah dihasilkan** 14 Des 2026 dengan
  cargo-zigbuild (zig sebagai linker mingw, karena apt mingw di VM
  tidak terjangkau): `dist/siarkajian-spike.exe`, 1.299.968 byte,
  terverifikasi `file` sebagai PE32+ executable (console) x86-64
  for MS Windows, dan `objdump -p` menunjukkan hanya DLL sistem
  Windows (termasuk mmdevapi/WASAPI), tanpa DLL libgcc/winpthread.
  SHA-256: 459f987b2ac7addece45e761633db90597e6838fdf3508837c2c060ca3e826c6.
  Wine tidak tersedia di VM, jadi exe **belum teruji jalan** di
  Windows/laptop pondok; itu dibuktikan pada Uji A.
- `devices` membaca perangkat ALSA di VM; meter dan record jalan
  pada perangkat null ALSA (hening) dan menghasilkan WAV valid
  48 kHz yang terverifikasi ffprobe (durasi persis). Perangkat null
  itu menghasilkan sampel lebih cepat dari realtime sehingga ada
  potongan terbuang yang dilaporkan program apa adanya; di mic
  sungguhan potongan terbuang harus 0.
- `icecast-send` terbukti melawan server tiruan lokal: request
  `PUT / HTTP/1.1` dengan Authorization Basic dan Content-Type
  audio/mpeg, respons 200, seluruh 24.809 byte file MP3 contoh
  terkirim ter-pace ±96 kbps dalam 2,1 detik. Ini bukan bukti
  terhadap AzuraCast sebenarnya.
- Susunan argumen FFmpeg Telegram terbukti menghasilkan FLV valid
  (H.264 1280x720 poster + AAC 128 kbps) saat dijalankan lokal ke
  file dengan PCM pipa; tidak ada siaran ke Telegram yang dilakukan.

## Langkah berikutnya

1. Arsyad: beli converter, uji colok receiver di laptop pondok,
   buat repo GitHub privat kosong `siarkajian` + beri akses GitHub
   App agar kode ini bisa di-push.
2. Salin `dist/` ke laptop pondok, jalankan Uji A dan B, isi tabel
   hasil.
3. Putuskan akun DJ vs source AzuraCast dan bitrate biasa, lalu
   Uji C.
4. Setelah capture + rekam terbukti, bangun encoder MP3 live dan
   pipe FFmpeg, lalu uji 0.5 penuh, 0.6, dan 0.7.
