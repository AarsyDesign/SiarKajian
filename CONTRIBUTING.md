# Berkontribusi ke Kalam

**Rekaman aman, siaran tenang.**

Terima kasih sudah mau membantu Kalam, aplikasi operator kajian untuk
Windows yang ditulis dalam Rust dengan antarmuka Tauri 2. Kalam dipakai
operator kajian sungguhan di laptop pondok, jadi setiap kontribusi
dinilai dari satu pertanyaan sederhana: apakah ini membuat rekaman
lebih aman dan siaran lebih tenang?

Proyek ini dipimpin **Arsyad** ([@AarsyDesign](https://github.com/AarsyDesign),
Aarsy Digital Media). Arsyad adalah penentu akhir arah produk dan
penyetuju setiap perubahan yang masuk ke `main`. Kontribusi sangat
diterima, tetapi tidak ada perubahan yang digabungkan tanpa ditinjau
dan disetujui beliau.

## Cara berkontribusi

- **Laporkan bug** lewat templat issue *Laporan bug*. Sertakan versi
  Kalam, versi Windows, langkah memunculkan masalah, dan tangkapan
  layar bila perlu.
- **Usulkan fitur** lewat templat issue *Usulan fitur*. Jelaskan masalah
  operator yang mau diselesaikan, bukan hanya fitur yang diinginkan.
- **Perbaiki dokumentasi** — README, dokumen di `docs/`, dan teks
  antarmuka selalu bisa dibuat lebih jelas.
- **Periksa bahasa Arab** — terjemahan dan tampilan RTL yang terasa
  janggal sangat berharga untuk dilaporkan.
- **Uji di Windows sungguhan** — terutama mic/receiver wireless,
  rekaman panjang, dan siaran ke server Icecast/RTMP. Laporkan hasil
  uji apa adanya, termasuk yang gagal.
- **Kirim kode** lewat pull request. Untuk perubahan besar, buka issue
  dulu dan tunggu tanggapan Arsyad sebelum menulis banyak kode, supaya
  pekerjaanmu tidak sia-sia.

Tugas kecil yang cocok untuk awal biasanya ditandai label
`good first issue`. Area yang masih terbuka antara lain mesin
Shoutcast/SRT, jadwal pengingat kajian, dan perbaikan dokumentasi.

## Arah produk yang tidak bisa ditawar

Kontribusi yang melanggar poin-poin ini tidak akan digabungkan,
sebagus apa pun kodenya:

1. **Rekaman lokal selalu jalan.** Rekaman WAV di laptop operator tidak
   boleh berhenti, rusak, atau bergantung pada jaringan. Internet
   putus, siaran menyambung ulang sendiri, rekaman tetap berjalan.
2. **Setiap tujuan siaran adalah cabang independen.** Satu tujuan mati
   tidak menjatuhkan rekaman lokal maupun tujuan lain.
3. **Tujuan siaran generik, tanpa hardcode merek.** Nama tujuan diisi
   operator mengikuti server yang dicolok. AzuraCast, Telegram, dan
   layanan lain hanya boleh disebut sebagai contoh kompatibilitas
   protokol (Icecast/RTMP), bukan sebagai identitas fitur.
4. **Dua bahasa selalu.** Setiap teks antarmuka baru wajib ada dalam
   bahasa Indonesia dan bahasa Arab (RTL penuh). Tidak ada teks yang
   hanya tampil dalam satu bahasa.
5. **Jujur di antarmuka.** Keadaan kosong tampil apa adanya, fitur yang
   belum berfungsi berlabel jelas dan menolak dengan alasan, tidak ada
   data contoh palsu, metrik karangan, atau status hijau yang belum
   terbukti.
6. **Ringan untuk laptop pondok.** Kalam harus tetap ringan dan cepat
   dibuka di laptop biasa. Ini alat operator kajian, bukan DAW,
   multitrack, atau aplikasi produksi musik.
7. **Rahasia milik operator.** Lihat aturan rahasia di bawah.

## Aturan rahasia — wajib

Kata sandi source/DJ, Stream Key, token, dan kredensial apa pun
**tidak pernah masuk repo ini**, dalam bentuk apa pun:

- Jangan commit berkas `.env`, berkas konfigurasi lokal, kata sandi,
  Stream Key, token API, atau kunci privat. `.gitignore` sudah
  mengecualikan pola-pola umum, tetapi itu bukan jaminan.
- Di kode dan dokumentasi, pakai placeholder saja, misalnya
  `radio.contoh.id` atau `***STREAM-KEY-DISENSOR***`.
- Di issue, pull request, log, dan tangkapan layar, sensor semua
  rahasia sebelum dikirim. Jangan pernah menempel rahasia asli untuk
  "membantu debug".
- Di aplikasi, rahasia hanya diisi operator sendiri dan tersimpan di
  Windows Credential Manager — tidak ditulis ke berkas pengaturan,
  log, atau repo.
- Rekaman kajian dan berkas media lokal juga tidak masuk repo.

Kalau kamu menemukan rahasia yang terlanjur terunggah, jangan
menyebarkannya. Segera beri tahu Arsyad, dan rahasia itu harus
dianggap bocor dan dirotasi.

## Menyiapkan lingkungan pengembangan

Kalam adalah aplikasi Windows. Untuk membangunnya butuh:

- Windows 10/11
- [Rust stable](https://www.rust-lang.org/tools/install)
- Dependensi Tauri 2 untuk Windows: WebView2 dan Microsoft C++ Build
  Tools (lihat [prasyarat Tauri](https://tauri.app/start/prerequisites/))
- Node.js, untuk menjalankan Tauri CLI lewat `npx`
- FFmpeg essentials dibundel bersama Kalam. Untuk membangun
  installer NSIS, jalankan dulu
  `powershell -ExecutionPolicy Bypass -File scripts/unduh-ffmpeg.ps1`
  (perlu 7-Zip): skrip mengunduh build essentials resmi Gyan yang
  versinya dipin, memverifikasi checksum SHA-256, dan menaruh
  `ffmpeg.exe` + `LICENSE-FFmpeg.txt` di `src-tauri/ffmpeg/`
  (tidak masuk repo). Tanpa berkas itu bundel NSIS gagal dibuat.
  Template installer kustom ada di `src-tauri/windows/installer.nsi`
  (halaman pilihan komponen Kalam/FFmpeg); CLI Tauri dipin di
  workflow supaya cocok dengan basis template itu — naikkan
  keduanya bersamaan. Untuk pengembangan biasa FFmpeg tetap
  opsional: dibutuhkan hanya untuk siaran Icecast/RTMP dan ekspor
  MP3.

Struktur repo secara garis besar:

```text
app/index.html      Antarmuka (Indonesia + Arab RTL), tanpa build step
crates/app-core/    Logika inti Rust: rekaman, editor, tujuan siaran, update
src-tauri/          Lapisan Tauri 2 dan konfigurasi bundler NSIS
docs/               Dokumen arsitektur, siaran, update, atribusi
```

Jalankan aplikasi dalam mode pengembangan:

```powershell
cd src-tauri
npx -y @tauri-apps/cli@2 dev
```

Uji logika inti (wajib lulus sebelum pull request):

```powershell
cargo test --workspace
```

Bangun installer NSIS dan exe portabel:

```powershell
cd src-tauri
npx -y @tauri-apps/cli@2 build --bundles nsis
```

Hasilnya installer di `target/release/bundle/nsis/` dan exe portabel
di `target/release/kalam.exe`. GitHub Actions juga membangun keduanya
otomatis pada setiap push ke `main`; hasil build bisa diunduh sebagai
artifact `kalam-windows` dari tab Actions.

Catatan: sebagian logika inti bisa diuji di Linux/macOS dengan
`cargo test --workspace`, tetapi aplikasi Tauri dan perilaku audio
Windows hanya bisa dibuktikan di Windows sungguhan. Sebutkan dengan
jujur di pull request bagian mana yang sudah dan belum kamu uji.

## Gaya commit dan pull request

- Satu commit, satu topik. Jangan mencampur perbaikan bug, fitur, dan
  perapihan tampilan dalam satu commit besar.
- Pesan commit dalam bahasa Indonesia, kalimat perintah yang
  menjelaskan perubahan dan alasannya. Contoh dari riwayat repo:

  ```text
  Panel formulir tujuan tersembunyi sampai Tambah Tujuan ditekan
  FFmpeg satu klik tanpa jendela konsol: log kemajuan di panel saja
  Tagline resmi Kalam: Rekaman aman, siaran tenang di README dan panel Tentang
  ```

- Nama branch bebas tetapi jelas, misalnya `fix/scrollbar-live`,
  `feat/mesin-shoutcast`, atau `docs/perjelas-siaran`.
- Pull request kecil lebih cepat ditinjau daripada pull request besar.
  Isi templat pull request dengan lengkap: ringkasan, issue terkait,
  cara menguji, dan tangkapan layar untuk perubahan antarmuka dalam
  kedua bahasa.
- Perubahan antarmuka wajib menyertakan tangkapan layar bahasa
  Indonesia dan Arab (RTL), termasuk jendela kecil bila tata letak
  berubah.
- Jangan mengubah versi aplikasi, menerbitkan rilis, atau mengubah
  workflow GitHub Actions dalam pull request fitur, kecuali memang itu
  tujuan pull request-nya dan sudah disepakati di issue.

## Changelog — wajib

Setiap update Kalam harus memiliki changelog. Aturannya:

- Setiap perubahan yang terasa oleh pengguna — fitur baru, perubahan
  perilaku atau tampilan, perbaikan bug, penghapusan — wajib dicatat
  di bagian **Belum Dirilis** pada [CHANGELOG.md](CHANGELOG.md), dalam
  commit atau pull request yang sama dengan perubahannya. Jangan
  menunda pencatatan ke commit terpisah sesudahnya.
- Tulis dari sudut pandang operator: apa yang berubah untuk pemakai,
  bukan rincian implementasi. Kelompokkan dengan judul **Ditambahkan**,
  **Diubah**, **Diperbaiki**, atau **Dihapus** mengikuti format
  [Keep a Changelog](https://keepachangelog.com/id/1.1.0/).
- Perubahan yang tidak terasa pengguna (perapihan kode internal,
  workflow, dokumentasi pengembang) tidak wajib masuk changelog,
  tetapi boleh dicatat bila membantu peninjau.
- Saat versi baru diterbitkan, isi bagian Belum Dirilis dipindah ke
  judul versi beserta tanggal rilisnya, bagian Belum Dirilis
  dikosongkan lagi, dan **catatan rilis GitHub diambil dari bagian
  changelog versi itu** — bukan ditulis ulang dari ingatan. Manifest
  `latest.json` memakai ringkasan dari catatan yang sama.

Pull request yang mengubah perilaku atau tampilan tanpa entri
changelog akan diminta melengkapinya sebelum digabungkan.

## Lisensi kontribusi

Kalam berlisensi [MIT](LICENSE). Dengan mengirim kontribusi, kamu
setuju kontribusimu dilisensikan dengan lisensi yang sama. Font yang
dibundel (Hayyakum, Readex Pro, Plus Jakarta Sans) berlisensi SIL
Open Font License 1.1; jangan menambah font, ikon, atau gambar tanpa
lisensi yang jelas dan catatan atribusi di
[docs/ATRIBUSI.md](docs/ATRIBUSI.md).

## Kode etik

Semua yang terlibat wajib mengikuti [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
Singkatnya: sopan, jujur soal hasil uji, dan ingat aplikasi ini
dipakai untuk menyiarkan kajian — jaga adabnya.

---

Terima kasih. Setiap laporan bug yang jelas, uji di laptop pondok, dan
perbaikan kecil yang rapi membuat Kalam lebih aman dipakai operator
berikutnya.
