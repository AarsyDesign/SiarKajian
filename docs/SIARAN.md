# Tujuan siaran generik Kalam

Sejak v0.2.0 tujuan siaran **tidak hardcode merek server**.
Operator memberi nama bebas (mis. "Radio Pondok", "Channel
Kajian") dan memilih protokol mengikuti server yang dicolok.
Label kartu, sakelar, panel kanan, dan status selalu mengikuti
nama tujuan pilihan operator.

## Protokol

| Protokol | Keadaan | Cocok untuk |
| --- | --- | --- |
| Icecast | Berfungsi | AzuraCast (DJ/streamer), Icecast lain |
| RTMP | Berfungsi, multi-stream | Live Stream Telegram, server RTMP lain |
| Shoutcast | Berfungsi (DNAS 1 dan 2) | Radio Shoutcast, panel DJ/AutoDJ |
| SRT | Struktur siap, mesin belum aktif | — |

SRT bisa disimpan sebagai tujuan dan dilaporkan jujur belum
diaktifkan; tombol mulai menolak dengan alasan itu, bukan pura-pura
terhubung.

## Cara mengisi

Di **Pengaturan → Tujuan Siaran → Tambah Tujuan**:

- **Icecast**: nama bebas, host server (tanpa `https://`), port
  DJ, mount (biasanya `/`), nama pengguna source/DJ, kata sandi,
  bitrate 32–192 kbps (minimum 32 kbps untuk koneksi sempit). Nilai persisnya dari kotak *Connection
  Information* server stream kamu (di AzuraCast: halaman
  Streamers/DJ Accounts).
- **Shoutcast**: nama bebas, host server, **port pendengar**
  (biasanya 8000; Kalam menyambung sumber ke port di atasnya,
  8001, secara otomatis), **Stream ID** (DNAS 2 dari panel,
  biasanya 1; DNAS 1 selalu 1), nama pengguna DJ **boleh kosong**
  (isi hanya bila panel memberi login DJ; kosongkan bila server
  hanya memberi kata sandi sumber), kata sandi sumber, bitrate
  32–192 kbps. Judul kajian beserta pemateri terkirim sebagai
  judul yang sedang diputar (metadata) saat tersambung, diperbarui
  saat judul diubah di aplikasi, dan disegarkan berkala; kegagalan
  metadata tidak memutuskan audio.
- **RTMP**: nama bebas, alamat server RTMP (tanpa Stream Key),
  Stream Key sesi Live Stream, poster JPG/PNG (kosong memakai
  poster bawaan), bitrate audio. Tambah beberapa tujuan RTMP
  untuk multi-stream beberapa channel sekaligus; tiap tujuan
  punya pilihan ikut disiarkan dan status sendiri: aktif berarti
  ikut disiarkan saat tombol siaran ditekan, tidak aktif berarti
  tetap tersimpan tetapi dilewati.
- Rahasia diisi di aplikasi dan disimpan di **Windows
  Credential Manager**. Berkas pengaturan
  (`%APPDATA%\Kalam\settings.json`) tidak berisi rahasia, dan
  rahasia tidak pernah ditampilkan lagi. Jangan kirim kata sandi
  atau Stream Key lewat chat.

## Cabang independen

Satu mic bercabang ke rekaman lokal (M4A/MP3/FLAC/WAV) dan semua
tujuan lewat hub audio. Tiap tujuan punya thread, antrean, encoder,
dan reconnect sendiri (backoff 2/5/10/30 detik; RTMP maksimal 5 kali
coba ulang, penghitungnya disetel ulang sesudah live terbukti lama).
Internet putus atau satu tujuan gagal tidak menghentikan rekaman
lokal dan tujuan lain. Tujuan yang gagal fatal bisa dimulai lagi
tanpa restart aplikasi, dan status live hanya tampil setelah aliran
audio terbukti terkirim ke server — cabang yang diam (mikrofon
dicabut, encoder mati) turun ke menyambung ulang, tidak tetap live
tanpa audio. Penolakan kredensial Icecast 401/404 dan kata sandi
sumber Shoutcast yang ditolak berhenti dengan pesan perbaikan,
tidak retry membabi buta; Icecast 403 dicoba ulang karena mount
mungkin masih dipakai AutoDJ, dan pesannya menyebut kemungkinan
itu. Bila stream Shoutcast masih dipakai putaran harian
(Liquidsoap/AutoDJ), Kalam menunggu dengan status jelas dan
menyambung ulang sendiri begitu stream bebas.

## Mengambil alih dari putaran harian (Shoutcast)

Radio yang memutar audio seharian biasanya sumbernya terhubung
terus dari Liquidsoap/AutoDJ, dan satu stream hanya menerima satu
sumber. Urutan live yang benar:

1. Jeda atau hentikan putaran harian dari panel radio, **atau**
   pakai login DJ prioritas bila panel menyediakannya (login DJ
   prioritas menendang putaran harian sesuai aturan panel).
2. Mulai tujuan Shoutcast di Kalam. Bila langkah 1 terlewat,
   status kartu menunjukkan stream masih dipakai dan Kalam
   menyambung ulang sendiri setelah putaran harian berhenti —
   tidak perlu menekan tombol lagi.
3. Selesai kajian, hentikan tujuan Shoutcast di Kalam, lalu
   nyalakan lagi putaran harian dari panel.

Kalam tidak menendang sumber lain dan tidak meminta kata sandi
admin server.

## RTMP Telegram beberapa channel

Hasil uji operator 16 Desember 2026 ke berbagai output
Telegram: membuka RTMP satu channel langsung terbuka. Membuka
channel lain lalu connect RTMP lagi membuat akun keluar dari
live yang sedang tampil di Telegram — tetapi itu hanya keluar
dari tampilan/panggilan live di akun tersebut. Bila sesi RTMP
pertama sudah menyala di Telegram lalu Kalam masuk, Kalam
masuk sebagai pendengar dan tetap terkoneksi walau tampilan
ditutup atau akun utama keluar dari live itu. Keluar dari
panggilan RTMP di akun utama tidak menutup live channel
Telegram itu sendiri, jadi aman: live channel tetap berjalan
karena Kalam terkoneksi sebagai pendengar.

Urutan per channel tetap: nyalakan tujuan RTMP di Kalam,
tunggu tersambung, lalu ketuk **Start Streaming** di Telegram.
Selesai kajian, akhiri live di Telegram dulu (**End Live
Stream**), baru matikan tujuan RTMP di Kalam.

## FFmpeg pendamping

Encoder MP3 (Icecast/Shoutcast) dan poster+AAC RTMP memakai **FFmpeg** sebagai
proses terpisah. FFmpeg essentials resmi Gyan **dibundel bersama
Kalam**: installer punya halaman pilihan komponen — Kalam wajib,
FFmpeg pendamping tercentang bawaan dan bisa dimatikan operator yang
sudah punya FFmpeg sendiri, pilihan tersimpan di registry dan
dihormati update berikutnya termasuk mode pasif/senyap — sedangkan
exe portabel didampingi `ffmpeg.exe` dan `LICENSE-FFmpeg.txt` dalam
zip yang sama. Versi FFmpeg dipin dan checksum SHA-256 arsipnya
diverifikasi saat build oleh `scripts/unduh-ffmpeg.ps1`; lisensinya
GPLv3, atribusi di [ATRIBUSI.md](ATRIBUSI.md).

Kalam mencari FFmpeg bawaan di samping `kalam.exe` lebih dulu, lalu
`KALAM_FFMPEG`, folder data `Kalam\tools`, lokasi hasil pasang
winget, terakhir PATH, dan menampilkan statusnya di Pengaturan
(termasuk keterangan **bawaan**). Bila komponen FFmpeg dimatikan
atau berkas bawaan hilang, panel FFmpeg Pendamping di Pengaturan
punya tombol **Pasang FFmpeg** satu klik sebagai cadangan: setelah
operator menyetujui dialog konfirmasi, Kalam menjalankan
`winget install --id Gyan.FFmpeg -e` dari sumber winget resmi,
**tanpa jendela konsol** (CREATE_NO_WINDOW), menampilkan log
kemajuannya di panel itu saja, lalu memeriksa ulang FFmpeg tanpa
membuka ulang aplikasi. Jalan manualnya tetap tersedia:

```powershell
winget install --id Gyan.FFmpeg -e
```

atau letakkan `ffmpeg.exe` di samping `kalam.exe`. Kandidat FFmpeg
divalidasi dulu (versi dan encoder yang dibutuhkan); berkas rusak
tidak dinyatakan siap dan tidak menutupi FFmpeg sehat lain. Tanpa
FFmpeg, rekaman WAV tetap jalan, sedangkan format M4A/MP3/FLAC dan
tujuan siaran menolak mulai dengan alasan yang jelas.

## Batas yang belum teruji live

- RTMP Telegram sudah diuji operator ke berbagai output
  channel (lihat bagian di atas); belum diuji ke server
  AzuraCast dan Shoutcast DNAS sungguhan, dan belum teruji
  penuh di laptop pondok. Yang terbukti
  lokal: handshake Icecast + aliran MP3 ke server tiruan, sesi
  Shoutcast ke DNAS tiruan termasuk metadata judul pertama dan
  judul berubah, RTMP poster+AAC ke server RTMP lokal, hub
  multi-tujuan, penyimpanan tanpa rahasia di berkas.
- Uji pertama disarankan di luar kajian: satu tujuan Icecast, satu
  Shoutcast, satu RTMP, putus-sambung internet, mikrofon dicabut di
  tengah siaran, pastikan rekaman lokal utuh dan status kartu jujur.
