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
| Shoutcast | Struktur siap, mesin belum aktif | — |
| SRT | Struktur siap, mesin belum aktif | — |

Shoutcast/SRT bisa disimpan sebagai tujuan dan dilaporkan jujur
belum diaktifkan; tombol mulai menolak dengan alasan itu, bukan
pura-pura terhubung.

## Cara mengisi

Di **Pengaturan → Tujuan Siaran → Tambah Tujuan**:

- **Icecast**: nama bebas, host server (tanpa `https://`), port
  DJ, mount (biasanya `/`), nama pengguna source/DJ, kata sandi,
  bitrate 32–192 kbps (minimum 32 kbps untuk koneksi sempit). Nilai persisnya dari kotak *Connection
  Information* server stream kamu (di AzuraCast: halaman
  Streamers/DJ Accounts).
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

Satu mic bercabang ke rekaman WAV lokal dan semua tujuan lewat
hub audio. Tiap tujuan punya thread, antrean, encoder, dan
reconnect sendiri (backoff 2/5/10/30 detik; RTMP maksimal 5 kali
coba ulang). Internet putus atau satu tujuan gagal tidak
menghentikan rekaman lokal dan tujuan lain. Penolakan
kredensial Icecast (401/403/404) berhenti dengan pesan perbaikan,
tidak retry membabi buta.

## FFmpeg pendamping

Encoder MP3 (Icecast) dan poster+AAC RTMP memakai **FFmpeg
terpisah** agar `kalam.exe` tetap ringan (~12 MB). Panel FFmpeg
Pendamping di Pengaturan punya tombol **Pasang FFmpeg** satu klik:
setelah operator menyetujui dialog konfirmasi, Kalam menjalankan
`winget install --id Gyan.FFmpeg -e` dari sumber winget resmi,
menjalankannya **tanpa jendela konsol** (CREATE_NO_WINDOW) dan
menampilkan log kemajuannya di panel itu saja, lalu memeriksa ulang FFmpeg (termasuk
lokasi WinGet Links/Packages) tanpa membuka ulang aplikasi. Bila
winget tidak ada atau gagal, alasannya ditampilkan dan jalan manual
tetap tersedia:

```powershell
winget install --id Gyan.FFmpeg -e
```

atau letakkan `ffmpeg.exe` di samping `kalam.exe`. Kalam mencari
FFmpeg di `KALAM_FFMPEG`, samping exe, folder data
`Kalam\tools`, lokasi hasil pasang winget, lalu PATH, dan menampilkan statusnya di
pengaturan. Tanpa FFmpeg, rekaman lokal tetap jalan dan tujuan
siaran menolak mulai dengan alasan yang jelas.

## Batas yang belum teruji live

- Belum diuji ke server AzuraCast/Telegram sungguhan dan belum
  di laptop pondok. Yang terbukti lokal: handshake Icecast +
  aliran MP3 ke server tiruan, RTMP poster+AAC ke server RTMP
  lokal, hub multi-tujuan, penyimpanan tanpa rahasia di berkas.
- Uji pertama disarankan 10 menit sebelum kajian: satu tujuan
  Icecast, satu RTMP, putus-sambung internet, pastikan rekaman
  lokal utuh.
