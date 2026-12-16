# Atribusi & Lisensi Pihak Ketiga — Kalam

Seluruh atribusi dan lisensi pihak ketiga Kalam dikumpulkan di berkas
ini. Antarmuka aplikasi hanya menampilkan ringkasan atribusi di panel
Tentang pada halaman Pengaturan; halaman lain bersih. Berkas lisensi
yang wajib menyertai komponen tetap berada di repo dan ikut
terdistribusi bersama aplikasi.

## 1. Foto latar — Unsplash

Foto pemandangan di `app/backgrounds/` (beda tiap halaman) diunduh
langsung dari Unsplash, bukan lewat Unsplash API. Lisensi Unsplash
mengizinkan penggunaan komersial maupun nonkomersial tanpa izin dan
tanpa atribusi wajib; atribusi hanya dianjurkan. Kredit fotografer
disimpan di sini:

- Chris Barbalis — https://unsplash.com/photos/QDPo00WyGXg
- Héctor J. Rivas — https://unsplash.com/photos/8UduFQnQ718
- Tobias Tullius — https://unsplash.com/photos/PXXtq6bp6cs
- Gez Xavier Mansfield — https://unsplash.com/photos/sqL5xItVgpg
- Ciprian Boiciuc — https://unsplash.com/photos/bDTCJgdQPBM

## 2. Font — SIL Open Font License 1.1

Ketiga font di bawah berlisensi SIL Open Font License 1.1 (OFL):
boleh dipakai, dibundel, dan didistribusikan bersama aplikasi,
termasuk komersial, selama pemberitahuan copyright dan teks lisensi
disertakan dan font tidak dijual tersendiri. Berkas font di aplikasi
adalah subset ringan (Arab + Latin dasar / Latin) dari aslinya.
Ringkasan per berkas: `app/fonts/README.md`.

### Hayyakum Allah Taweel

Logo كلام, judul bahasa Arab, dan tombol khusus.
Karya Fahd Al Fraikh & Abdullah Othman, dimodifikasi Ahmed Alaa
Elgharib (ALMASBAK Type Foundry).
Copyright 2026 Ministry of Media; Copyright © 2026 Ahmed Alaa
Elgharib. Teks lisensi OFL lengkap beserta pemberitahuan copyright:
`app/fonts/OFL-Hayyakum.txt` (ikut terdistribusi bersama aplikasi).

### Readex Pro

Teks biasa bahasa Arab. Copyright The Readex Pro Project Authors.
SIL Open Font License 1.1.

### Plus Jakarta Sans

Teks bahasa Indonesia. Copyright The Plus Jakarta Sans Project
Authors. SIL Open Font License 1.1.

## 3. Ikon — Lucide (ISC / MIT)

Semua ikon SVG di `app/icons/` dari Lucide (https://lucide.dev),
gaya garis 24×24, stroke 2: mic, scissors, folder, calendar-days,
settings, radio, send, headphones, file-music, audio-lines, bookmark,
play, pause, square, skip-back, skip-forward, circle-dot, languages.
Catatan per berkas: `app/icons/README.md`.

### ISC License

Copyright (c) Lucide Icons and Contributors.

Permission to use, copy, modify, and/or distribute this software for
any purpose with or without fee is hereby granted, provided that the
above copyright notice and this permission notice appear in all
copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL
WARRANTIES WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED
WARRANTIES OF MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE
AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL
DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR
PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER
TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR
PERFORMANCE OF THIS SOFTWARE.

### MIT License (ikon turunan Feather)

Sebagian ikon Lucide adalah turunan Feather.

Copyright (c) 2013-present Cole Bemis.

Permission is hereby granted, free of charge, to any person obtaining
a copy of this software and associated documentation files (the
"Software"), to deal in the Software without restriction, including
without limitation the rights to use, copy, modify, merge, publish,
distribute, sublicense, and/or sell copies of the Software, and to
permit persons to whom the Software is furnished to do so, subject to
the following conditions:

The above copyright notice and this permission notice shall be
included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS
BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN
ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN
CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

## 4. FFmpeg — GPLv3 (dibundel)

Siaran Icecast/RTMP dan ekspor MP3 memakai **FFmpeg** sebagai proses
terpisah. Installer dan paket portabel Kalam membundel `ffmpeg.exe`
dari build **essentials** resmi Gyan Doshi (gyan.dev /
github.com/GyanD/codexffmpeg), versi dipin di
`scripts/unduh-ffmpeg.ps1` dan checksum SHA-256 arsipnya
diverifikasi sebelum diekstrak saat build. Komponen ini pilihan
operator di halaman komponen installer (tercentang bawaan, bisa
dimatikan); exe portabel didampingi berkas yang sama.

Build essentials Gyan berlisensi **GNU General Public License v3**
(GPLv3) karena memuat komponen GPL seperti libx264. Teks lisensi
lengkap dari arsip resmi ikut terdistribusi sebagai
`LICENSE-FFmpeg.txt` di samping `kalam.exe`, baik pada pemasangan
installer maupun paket portabel.

FFmpeg adalah karya para pengembang FFmpeg (https://ffmpeg.org).
Kode sumber FFmpeg tersedia di https://ffmpeg.org/download.html dan
https://github.com/FFmpeg/FFmpeg; skrip dan konfigurasi build Gyan
tersedia di https://github.com/GyanD/codexffmpeg dan
https://www.gyan.dev/ffmpeg/builds/. Kalam sendiri tetap berlisensi
MIT dan menjalankan FFmpeg sebagai proses terpisah, tanpa menautkan
pustakanya.

## 5. Transkrip — whisper.cpp (MIT) dan model whisper-small-id (Apache-2.0)

Fitur transkrip catatan kajian memakai **whisper.cpp**
(https://github.com/ggml-org/whisper.cpp, lisensi MIT) dan model
**whisper-small-id** (https://huggingface.co/maleo-ai/whisper-small-id,
fine-tune bahasa Indonesia dari OpenAI Whisper small, lisensi
Apache-2.0). Keduanya **tidak dibundel** bersama Kalam dan tidak
ikut installer: mesin (±9 MB, build CPU Windows resmi whisper.cpp)
dan model `ggml-small-id-q8_0.bin` (±264 MB) hanya diunduh dari
sumber resminya atas klik serta persetujuan operator saat fitur
pertama ingin dipakai, dengan verifikasi checksum SHA-256 terhadap
sumber resmi, dan bisa dihapus lagi dari panel Transkrip.
Transkrip berjalan lokal; audio tidak dikirim ke mana pun.
