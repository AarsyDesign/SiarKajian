# Plan Eksekusi SiarKajian

Disusun 14 Desember 2026 atas perintah Arsyad: "Oke siapkan plannya".
Dokumen ini adalah plan kerja yang siap dieksekusi tahap demi tahap.

> **Status: rancangan dan pembuktian teknis. Aplikasi belum berfungsi.**
> Belum ada kode yang jalan. Repo GitHub juga belum tercipta (lihat
> bagian Prasyarat). Dokumen ini tidak mengklaim sebaliknya.

Dokumen pendamping: [RENCANA.md](RENCANA.md) (rencana tahap 0–3) dan
[ARSITEKTUR.md](ARSITEKTUR.md) (pipeline dan modul Rust).

## 1. Tujuan

Satu aplikasi di laptop pondok untuk operator kajian:

- **Rekam** kajian ke file lokal di laptop.
- **Live ke AzuraCast** (radio internet) lewat Icecast.
- **Relay ke channel Telegram** lewat Live Stream RTMP.
- **Edit potong rekaman** setelah kajian, tanpa pindah aplikasi.
- Semua pengaturan di satu tempat, preset tersimpan.

Menggantikan OBS + Audacity + Winamp dengan plugin DSP SHOUTcast
(plugin DSP tidak bisa dipasang di laptop pondok yang baru). Beberapa
aplikasi serupa pernah dibuat Arsyad tapi belum ada yang selesai, jadi
lingkup dijaga sempit: alat operator kajian, bukan DAW, bukan
multitrack, bukan mixer rumit.

Platform: **Tauri 2 + Rust, Windows dulu.** Bukan web app (browser
tidak bisa koneksi Icecast/RTMP mentah dan rapuh untuk rekaman
berjam-jam), bukan Android utama (kompromi input audio, baterai, dan
editor). Versi Android ringkas mungkin belakangan, memakai inti Rust
yang sama.

## 2. Prinsip yang tidak bisa ditawar

1. **Rekaman wajib lokal.** File rekaman ditulis di laptop, tidak
   bergantung server/cloud. Rekaman adalah cabang prioritas tertinggi.
2. **Rekaman tidak boleh berhenti atau rusak karena internet putus.**
   Tiga cabang (Rekam / AzuraCast / Telegram) independen dan tidak
   saling menjatuhkan. Internet putus: cabang stream reconnect
   sendiri, rekaman tetap jalan utuh.
3. **Satu tombol untuk operator.** Mulai Live + Rekam, selesai.
   Pengaturan server tersimpan sebagai preset; operator tidak
   mengutak-atik teknis di tengah kajian.
4. **Rahasia tidak ditulis di mana pun yang tidak semestinya.**
   Password AzuraCast tidak pernah masuk repo, chat, atau log;
   di aplikasi disimpan di penyimpanan kredensial OS (Windows
   Credential Manager), bukan teks biasa. Stream Key Telegram
   bersifat rahasia per sesi: ditempel saat mulai, hanya di memori,
   dibuang saat berhenti, tidak disimpan permanen.
5. **Lingkup sempit dan bertahap.** Tiap tahap harus terbukti jalan
   sebelum tahap berikutnya dimulai. Tidak menambah fitur di tengah
   tahap.
6. **Jujur soal status.** UI menampilkan keadaan sebenarnya tiap
   cabang (terhubung / reconnect / gagal), bukan indikator palsu.

## 3. Kebutuhan perangkat keras

Alur suara saat ini, tanpa mixer:

```text
Mic wireless -> receiver -> laptop pondok
```

- Receiver mic wireless punya keluaran **USB-C** dan **jack 3,5 mm**.
- Laptop pondok punya **USB-A** dan **jack 3,5 mm**.
- **Jalur utama: USB digital.** Receiver dicolok lewat converter
  USB-C ke USB-A, terbaca laptop sebagai perangkat audio tersendiri.
  Suara lebih bersih dan level lebih stabil daripada analog.
- **Jalur cadangan: jack 3,5 mm analog.** Dipakai bila converter
  ketinggalan/rusak; rawan dengung dan salah deteksi mic/headset,
  jadi bukan jalur utama. Kedua jalur tetap diuji di tahap 0.

### Checklist beli converter

- [ ] Jenis: **USB-C female ke USB-A male** (receiver USB-C masuk ke
      converter, converter masuk ke port USB-A laptop).
- [ ] Wajib mendukung **data/audio**, bukan adapter charge-only.
      Adapter charge-only membuat receiver tidak terbaca sebagai mic.
- [ ] Hindari yang paling murah tanpa merek bila tidak jelas
      dukungannya; cari keterangan "data transfer" / "OTG" / "audio"
      pada kemasan atau deskripsi produk.
- [ ] Beli **dua** bila harga memungkinkan: satu dipakai, satu
      cadangan di tas operator. Converter kecil mudah hilang.
- [ ] Setelah beli, uji colok di laptop pondok: receiver harus
      muncul sebagai perangkat input audio di pengaturan suara
      Windows, dan level mic bergerak saat bicara. Bila tidak
      muncul, converter kemungkinan charge-only atau rusak —
      tukar sebelum hari kajian.

Kebutuhan lain:

- Laptop pondok dengan ruang disk cukup untuk rekaman lokal
  (perkiraan WAV 48 kHz stereo ±690 MB/jam; FLAC lebih kecil;
  MP3 192 kbps ±86 MB/jam). Folder rekaman disiapkan khusus.
- Koneksi internet pondok dengan upload cukup: perkiraan total
  ±0,7–1 Mbps (AzuraCast ±96 kbps + Telegram audio 128 kbps +
  video poster diam 400–800 kbps). Wajib diukur di lokasi (tahap 0).
- Gambar poster kajian untuk cabang Telegram (poster diam + audio).

## 4. Prasyarat dari Arsyad

Sebelum atau selama tahap 0, yang dibutuhkan dari Arsyad:

1. **Repo GitHub.** Repo belum tercipta karena konektor Muse tidak
   bisa membuat repo baru. Folder lokal `~/workspace/siarkajian`
   sudah siap push. Langkah Arsyad:
   - Buka github.com/new, buat repo **siarkajian**, pilih
     **Private**, jangan centang inisialisasi README/.gitignore/license
     (kosong bersih).
   - Tambahkan repo itu ke daftar repo yang boleh diakses GitHub App
     Muse, agar Muse bisa push.
   - Kabari Muse; Muse push isi folder lokal dan memverifikasi
     terbaca kembali dari GitHub.
2. **Converter USB-C ke USB-A** sesuai checklist di atas, lalu uji
   colok receiver di laptop pondok.
3. **Info laptop pondok:** Windows 10 atau 11, dan bila bisa
   tangkapan layar daftar perangkat input audio setelah receiver
   tercolok (nama perangkatnya saja; tidak ada rahasia di situ).
4. **Keputusan AzuraCast:** koneksi memakai akun DJ/Streamer atau
   source utama, dan bitrate stream yang biasa dipakai. Nilai
   koneksi (server, port, mount, username) disiapkan Arsyad dari
   panel AzuraCast saat pengujian; **password tidak dikirim ke
   chat** dan tidak ditulis di dokumen mana pun.
5. **Akses admin channel Telegram** untuk memulai Live Stream dan
   mengambil Server URL + Stream Key saat uji tahap 0. Stream Key
   tidak dikirim ke chat.
6. **Nama final aplikasi:** SiarKajian / MajelisLive / KajianCast /
   lain. Nama kerja sementara SiarKajian.

## 5. Solusi sementara (sambil aplikasi dibangun)

Kajian berikutnya tidak perlu menunggu SiarKajian:

1. **AzuraCast + rekaman: BUTT** (Broadcast Using This Tool, gratis,
   Windows). Stream dan rekam bersamaan dengan bitrate berbeda,
   misalnya stream MP3 96 kbps dan rekaman 192 kbps.
   - Di panel AzuraCast: Live Streaming > Streamer/DJ Accounts,
     salin Server, Port DJ, Mount `/`, username dan password DJ
     dari kotak Connection Information. Nilai persisnya per stasiun.
   - Di BUTT: Settings > Main > ADD server, Type **Icecast**,
     Address = hostname server saja (tanpa `https://`), Port = port
     DJ, mountpoint `/`, user dan password DJ.
   - Tab Audio: pilih receiver mic wireless sebagai input, codec
     MP3. Tab Rec: folder dan nama file rekaman lokal.
2. **Telegram: OBS** dengan poster kajian sebagai gambar diam.
   - Di channel Telegram (admin): mulai Live Stream, pilih stream
     dengan aplikasi lain. Telegram memberi Server URL dan Stream Key.
   - Di OBS: Settings > Stream, Service **Custom**, tempel Server
     URL dan Stream Key. Scene berisi poster + Audio Input Capture
     dari receiver yang sama.
   - Urutan: mulai streaming di OBS dulu, lalu Start Streaming di
     Telegram.
3. BUTT dan OBS menangkap input yang sama bersamaan di Windows (mode
   shared WASAPI). Uji dulu 10 menit sebelum kajian, termasuk
   putus-sambung internet, dan pastikan rekaman BUTT tetap jalan.

## 6. Tahap 0 — pembuktian teknis

Tujuan: membuktikan jalur audio dan jaringan di laptop pondok
sebenarnya sebelum membangun UI. Bentuknya program uji kecil
(CLI/prototipe), bukan aplikasi jadi.

### Daftar uji dan kriteria lulus terukur

| # | Uji | Kriteria lulus |
|---|---|---|
| 0.1 | Capture mic lewat USB (receiver + converter) | Perangkat terbaca di aplikasi uji; level meter bergerak mengikuti suara; tidak ada dengung/putus-putus selama bicara 5 menit |
| 0.2 | Capture mic lewat jack 3,5 mm analog | Perangkat terbaca; suara terekam jelas; dicatat perbandingan level dan noise terhadap jalur USB |
| 0.3 | Rekam lokal durasi pendek | Rekam 30 menit WAV tanpa putus; file bisa diputar utuh dari awal sampai akhir; durasi file sesuai waktu rekam (selisih < 1 detik) |
| 0.4 | Rekam lokal durasi panjang | Rekam minimal 2 jam (atau sepanjang kajian terpanjang yang biasa) tanpa berhenti; file utuh; ukuran file sesuai perkiraan format; tidak ada jeda/lompatan audio yang terdengar |
| 0.5 | Konek AzuraCast | Stream MP3 64/96 kbps terdengar di pemutar radio; stabil 30 menit tanpa drop; metadata judul tampil bila didukung jalur koneksi yang dipilih |
| 0.6 | RTMP Telegram poster | Live Stream channel tampil poster + audio; audio sinkron dengan ucapan (delay wajar RTMP diterima, tidak makin bergeser selama 30 menit); suara jelas di HP pendengar |
| 0.7 | Putus internet sengaja | Saat rekam + dua stream jalan, internet diputus 2 menit lalu disambung: rekaman lokal utuh tanpa jeda hilang; AzuraCast dan Telegram reconnect otomatis tanpa operator menekan apa pun; status tiap cabang tercatat di log |
| 0.8 | Cabut perangkat | Receiver dicabut di tengah rekam/stream lalu dicolok lagi: aplikasi tidak crash; rekaman tidak rusak (bagian tanpa sinyal tercatat sebagai hening/error yang jelas, bukan file korup); ada peringatan sinyal hilang; setelah dicolok, capture pulih atau operator diberi tahu langkah pemulihan yang jelas |
| 0.9 | Laptop sleep dicegah | Selama rekam/stream, laptop tidak masuk sleep dan layar tidak mengunci proses (aplikasi menahan sleep selama sesi aktif); setelah sesi berhenti, pengaturan daya kembali normal |
| 0.10 | Upload jaringan pondok | Di lokasi pondok, dua stream bersamaan stabil 30 menit; tidak ada buffering berulang di pendengar; bila upload tidak cukup, dicatat angkanya untuk keputusan relay server di tahap 3 |
| 0.11 | Gain dan limiter | Suara keras (mis. takbir/seruan dekat mic) tidak pecah/clipping parah; suara pelan tetap terdengar; level meter menunjukkan zona aman dengan jelas |

Catatan pelaksanaan:

- Uji 0.1–0.4 dan 0.8–0.9 bisa dimulai tanpa internet dan tanpa
  keputusan AzuraCast/Telegram.
- Uji 0.5 butuh keputusan akun DJ vs source dan nilai koneksi dari
  panel AzuraCast (password dipegang Arsyad, dimasukkan langsung di
  laptop saat uji, tidak lewat chat).
- Uji 0.6 butuh admin channel memulai Live Stream dan menempel
  Stream Key langsung di laptop saat uji.
- Semua hasil uji dicatat (tanggal, perangkat, format, durasi,
  temuan) di dokumen hasil uji tahap 0 sebelum lanjut tahap 1.

### Definisi selesai tahap 0

Seluruh uji 0.1–0.11 lulus di laptop pondok sebenarnya, atau
kegagalannya diketahui penyebabnya dan ada jalan keluar yang
disepakati (mis. upload sempit -> relay Telegram dari server masuk
rencana tahap 3; jalur 3,5 mm noise -> USB dikunci sebagai satu-
satunya jalur utama). Tidak lanjut ke tahap 1 hanya berdasarkan uji
di mesin pengembangan.

## 7. Tahap 1 — MVP operator

Fitur persisnya, tidak lebih:

- Layar utama operator:
  - Level meter besar dengan zona aman dan indikator clipping.
  - Tiga sakelar tujuan: **Rekam / AzuraCast / Telegram**, bisa
    dinyalakan sendiri-sendiri.
  - Satu tombol **Mulai Live + Rekam** dan **Berhenti** (dengan
    konfirmasi agar tidak tertekan tidak sengaja).
  - Status tiap cabang secara jujur: mati / menghubungkan /
    terhubung / reconnect / gagal, beserta alasannya bila gagal.
  - Timer sesi, bitrate stream, ukuran file rekaman berjalan.
  - Kolom judul kajian dan pemateri.
- Pengaturan:
  - Pilih perangkat input audio (preset receiver tersimpan).
  - Preset AzuraCast: server, port, mount, username; password di
    Windows Credential Manager.
  - Folder rekaman lokal dan format rekaman (WAV/FLAC/MP3 192 kbps).
  - Poster Telegram (gambar diam) dan kolom tempel Server URL +
    Stream Key per sesi (tidak disimpan).
- Rekaman:
  - Nama file otomatis: tanggal + judul kajian.
  - Rekaman tetap jalan walau cabang stream gagal/reconnect.
  - Peringatan sinyal mic hilang dan ruang disk menipis.
  - Laptop dicegah sleep selama sesi aktif.
- Stream:
  - AzuraCast MP3 64/96 kbps, reconnect otomatis dengan backoff.
  - Telegram RTMP audio AAC + poster via FFmpeg pendamping yang
    diawasi; bila proses pendamping mati, direstart tanpa
    menjatuhkan rekaman.
- Log sederhana berbahasa Indonesia yang bisa dibaca operator saat
  ada masalah, tanpa rahasia di dalamnya.
- Installer Windows satu berkas; FFmpeg dan LAME terbundel rapi
  (lisensi diperhatikan).

### Definisi selesai tahap 1

Arsyad memakai aplikasi ini untuk satu kajian penuh sungguhan di
pondok: rekaman lokal utuh, AzuraCast dan Telegram jalan dari satu
tombol, tanpa membuka BUTT/OBS/Audacity. Bila ada gangguan jaringan
di tengah, rekaman tetap utuh dan stream pulih sendiri.

## 8. Tahap 2 — editor waveform

- Buka rekaman hasil tahap 1 langsung dari daftar rekaman di aplikasi.
- Waveform dengan zoom; putar, jeda, lompat ke posisi.
- Potong awal, akhir, dan bagian tengah (hapus segmen terpilih).
- Fade in/out.
- Normalisasi loudness agar volume hasil akhir konsisten.
- Bantu trim hening di awal/akhir (deteksi hening, operator tetap
  yang memutuskan titik potongnya).
- Export MP3 dengan tag judul, pemateri, dan tanggal.
- File asli rekaman tidak ditimpa; hasil edit adalah file baru.

### Definisi selesai tahap 2

Satu rekaman kajian bisa dipotong dan diexport jadi MP3 siap arsip
sepenuhnya di dalam aplikasi, tanpa Audacity, dan hasil export
terdengar benar (tidak ada potongan kasar yang tidak disengaja,
volume wajar, tag terbaca di pemutar).

## 9. Tahap 3 — penyempurnaan

Dipilih berdasarkan kebutuhan nyata setelah tahap 1–2 dipakai,
bukan semuanya sekaligus:

- Tombol **Tandai** saat live untuk menandai bagian penting;
  penanda muncul di editor sebagai bab.
- Preset arsip dan pola nama file lanjutan.
- Upload hasil edit ke server/Drive atas perintah operator.
- Mode operator terkunci agar pengaturan server tidak mudah terubah
  orang lain.
- Relay Telegram dari server (VPS) bila upload laptop terbukti
  sempit: laptop hanya kirim ke AzuraCast, server mengambil stream
  radio dan meneruskan ke Telegram dengan poster. Stream Key tetap
  per sesi dan tidak disimpan permanen.
- Versi Android ringkas (live + rekam, tanpa editor lengkap) bila
  memang dibutuhkan sebagai cadangan, memakai inti Rust yang sama.

### Definisi selesai tahap 3

Tiap butir tahap 3 selesai bila dipakai nyata dalam kajian dan
terbukti membantu, bukan sekadar terpasang. Butir yang tidak
dibutuhkan boleh dibatalkan tanpa dianggap gagal.

## 10. Urutan pengerjaan modul Rust

Workspace Cargo, crate terpisah agar inti bisa dipakai ulang.
Urutan mengikuti ketergantungan dan pembuktian tahap 0:

1. **`crates/audio-core`** — capture cpal/WASAPI mode shared, daftar
   perangkat input, ring buffer lock-free, resampling ke sample
   rate kerja, level meter, limiter sederhana, deteksi sinyal
   hilang. Ini fondasi; uji 0.1, 0.2, 0.8, 0.11 membuktikannya.
2. **`crates/recorder`** — tulis WAV dulu (paling sederhana dan
   aman), lalu FLAC/MP3 192 kbps; nama file otomatis; metadata
   sesi; tahan sleep selama sesi; peringatan disk. Uji 0.3, 0.4,
   0.9.
3. **Encoder MP3 (LAME)** — pembungkus kecil yang dipakai recorder
   dan cabang AzuraCast; perhatikan lisensi LGPL dan cara bundel
   di installer.
4. **`crates/icecast-client`** — klien source Icecast ke AzuraCast:
   autentikasi DJ/source, kirim MP3, metadata judul, reconnect
   dengan backoff, membuang buffer lama saat reconnect. Uji 0.5,
   0.7, 0.10.
5. **`crates/telegram-rtmp`** — mengelola proses FFmpeg pendamping:
   pipe PCM dari audio-core, poster H.264 + AAC ke RTMP,
   pengawasan dan restart proses, Stream Key hanya di memori.
   Uji 0.6, 0.7, 0.10.
6. **Aplikasi Tauri (UI + pengikat)** — layar operator, pengaturan,
   preset, penyimpanan kredensial OS, log, installer. Dibangun
   setelah modul 1–5 terbukti lewat program uji tahap 0.
7. **`crates/editor`** — decode rekaman (Symphonia), waveform peaks,
   potong/fade/normalisasi, export MP3 + tag. Tahap 2, setelah MVP
   operator dipakai nyata.

Aturan teknis yang mengikat semua modul (dari ARSITEKTUR.md):

- Callback capture hanya menulis ke ring buffer; tidak ada alokasi,
  lock, atau I/O jaringan di thread audio.
- Tiap cabang punya antrean dan thread sendiri. Cabang stream yang
  lambat/putus membuang buffer lama; cabang rekaman tidak membuang
  apa pun.
- Bila disk lambat atau jaringan mati, yang dikorbankan stream,
  bukan rekaman.

## 11. Risiko dan mitigasi

| Risiko | Dampak | Mitigasi |
|---|---|---|
| Converter USB-C ke USB-A ternyata charge-only | Receiver tidak terbaca sebagai mic | Checklist beli (data/audio), uji colok sebelum hari kajian, beli dua, jalur 3,5 mm sebagai cadangan |
| Upload internet pondok sempit/tidak stabil | Stream buffering, Telegram putus-putus | Ukur di tahap 0 (uji 0.10); turunkan bitrate; opsi relay Telegram dari server di tahap 3; rekaman lokal tidak terpengaruh |
| Internet putus di tengah kajian | Pendengar kehilangan siaran sesaat | Reconnect otomatis dengan backoff di dua cabang stream; rekaman lokal utuh; status jujur di UI |
| Receiver dicabut / baterai mic habis / sinyal hilang | Audio hilang di semua cabang | Peringatan sinyal hilang yang jelas; aplikasi tidak crash; rekaman tidak korup; uji cabut perangkat di tahap 0 |
| Laptop sleep / layar terkunci di tengah sesi | Rekaman dan stream berhenti | Aplikasi menahan sleep selama sesi aktif; uji 0.9; pengaturan daya kembali normal setelah berhenti |
| Disk penuh saat rekaman panjang | Rekaman terpotong | Peringatan ruang disk sebelum dan selama sesi; perkiraan ukuran per jam ditampilkan; format FLAC/MP3 bila disk sempit |
| Encoder MP3 Rust murni belum sematang LAME | Kualitas/kompatibilitas stream | Bundel LAME dengan perhatian lisensi LGPL; MP3 tetap format utama AzuraCast |
| FFmpeg pendamping mati atau lisensi build tidak cocok | Cabang Telegram berhenti | Pengawasan + restart proses tanpa menjatuhkan rekaman; pilih build FFmpeg yang lisensinya jelas untuk dibundel |
| Sample rate perangkat berubah-ubah (USB vs 3,5 mm) | Suara melengking/melambat atau drift | Resampling yang benar di audio-core; uji dua jalur dan durasi panjang di tahap 0 |
| Clock drift pada kajian berjam-jam | Audio dan timer tidak sinkron, file bermasalah | Uji rekam durasi penuh (0.4), bukan hanya beberapa menit |
| Telegram tidak bisa diotomatiskan penuh | Operator tetap harus mulai Live Stream manual | Diterima sebagai alur resmi: admin mulai live + tempel Stream Key per sesi; bot/userbot tidak dipakai karena Bot API tidak bisa ikut live stream dan userbot rapuh/berisiko untuk akun |
| Rahasia bocor (password/Stream Key) | Orang lain bisa menyiarkan ke radio/channel | Password di Credential Manager, Stream Key hanya di memori per sesi, tidak masuk repo/chat/log; Stream Key bisa dicabut dari Telegram bila bocor |
| Lingkup melebar, aplikasi tidak selesai lagi | Proyek berhenti di tengah seperti sebelumnya | Tahap kecil dengan definisi selesai terukur; fitur tahap 3 hanya bila terbukti dibutuhkan; yang tidak dibuat ditegaskan sejak awal |
| Repo GitHub belum ada | Kode dan dokumen belum terpusat | Folder lokal siap push; Arsyad membuat repo privat kosong + memberi akses GitHub App (bagian 4) |

## 12. Pertanyaan terbuka tersisa

1. Koneksi AzuraCast memakai **akun DJ/Streamer atau source utama**?
   (Menentukan port, mount, dan perilaku AutoDJ saat live masuk.)
2. **Bitrate stream** yang biasa dipakai ke AzuraCast?
3. Laptop pondok **Windows 10 atau 11**?
4. **Nama final** aplikasi: SiarKajian / MajelisLive / KajianCast /
   lain?

Sudah terjawab dan terkunci di plan ini: rekaman wajib lokal; alur
suara mic wireless langsung ke laptop tanpa mixer; jalur USB digital
utama lewat converter data/audio, 3,5 mm cadangan; platform Tauri 2 +
Rust Windows dulu; tiga cabang Rekam/AzuraCast/Telegram; solusi
sementara BUTT + OBS.

## 13. Referensi UI (Behance, dicek 14 Des 2026)

Temuan: Behance hampir tidak punya UI operator broadcast sungguhan;
hasil "radio" dan "live streaming" kebanyakan aplikasi pendengar
mobile dan dashboard gaming. Tidak ada referensi yang punya status
tiga cabang (Rekam/AzuraCast/Telegram) atau level meter operator
yang benar. Panel SiarKajian dirancang sendiri; referensi di bawah
hanya memasok potongan layout, editor, dan bahasa visual.

Peringkat referensi:

1. **DOT Audio Recorder** — referensi layout utama. Desktop dua
   panel hitam: timer besar, waveform lebar di kiri, daftar
   klip/rekaman di kanan, satu tombol Record pill.
   https://www.behance.net/gallery/257115631/DOT-Audio-Recorder
2. **Cutline** — referensi editor waveform. Timeline di bawah,
   panel inspector di kanan, varian terang dan gelap aksen lime.
   Ambil susunan editornya, bukan kepadatan fiturnya.
   https://www.behance.net/gallery/257715323/Cutline-AI-Video-Creator-Studio-UI-Kit
3. **Akord** — referensi pendukung lane berwarna, level per kanal,
   struktur sidebar + transport. Terlalu DAW musik untuk ditiru utuh.
   https://www.behance.net/gallery/183857507/Akord-Online-DAW-UI
4. **Welbi** — bahasa visual terbaik: hitam, off-white, satu aksen
   kuning terang, kartu dan tombol pill membulat, ring centang,
   progress bersegmen. Welbi adalah aplikasi wellbeing, bukan
   recorder; ambil gayanya, bukan layout mobile-nya.
   https://www.behance.net/gallery/259504775/Welbi-Mobile-App

Sintesis UI yang dikunci untuk SiarKajian:

- Palet, tipografi, dan pill membulat dari Welbi. Kuning hanya
  untuk siap/utama/terpilih; rekam/live tetap merah, terhubung
  hijau, clipping dan peringatan amber/merah. Status selalu
  ditulis dengan kata, bukan warna saja.
- Layout dua panel desktop dari DOT, dengan teks dan kontrol jauh
  lebih besar agar terbaca sekilas dari jauh.
- Editor timeline bawah + inspector kanan dari Cutline.
- Strip status atas rancangan sendiri: tiga kartu besar Rekaman,
  AzuraCast, Telegram, selalu terlihat, tidak disembunyikan di tab.
- Satu tombol Mulai/Berhenti raksasa berlabel, tidak bisa tertukar
  dengan aksi sekunder.
- Level meter besar gaya broadcast (segmented, skala dB, angka
  peak, penanda clipping), dirancang dari praktik broadcast karena
  Behance tidak menyediakan contoh yang layak.
- Timer, dB, bitrate, dan ukuran file besar, tebal, tabular.
  Tanpa angka persen raksasa tipis, teks abu kecil, gradasi
  dekoratif, bottom navigation, atau gestur tersembunyi.

Referensi pelengkap dari kata kunci "podcast ui app" dan "godcast"
(dicek 14 Des 2026, tidak menggantikan sintesis di atas):

5. **recco** — pelengkap kerangka desktop: sidebar kiri, area utama,
   kolom kanan, bar bawah yang selalu tampil, melengkapi layout DOT.
   https://www.behance.net/gallery/164483793/recco
6. **Studio-Quality Podcast Recording** — pelengkap layar sebelum
   live: hierarki satu tombol Record/Join Live dan daftar proyek
   terakhir sebagai analog daftar rekaman lokal.
   https://www.behance.net/gallery/241973371/Studio-Quality-Podcast-Recording-Mobile-App-UI-Design
7. **Godcast** — pelengkap editor: potong waveform dan daftar isi
   bertimestamp sebagai inspirasi penanda bab kajian, melengkapi
   editor Cutline.
   https://www.behance.net/gallery/126028573/Godcast-A-Podcast-Mobile-App

### Revisi arah UI — 14 Des 2026 (menggantikan sintesis gelap di atas)

Arsyad melihat preview panel gelap Welbi dan menolaknya:
"Aku kurang suka UI nya. Kita fix Kan UI dulu, buat light aja.
Boleh tiru notee, atau godcast", lalu menambahkan recco juga
bagus, dan mengusulkan satu halaman seperti folder dengan
tumpukan tab berikon di atas sesuai kegunaan.

Arah UI yang berlaku sekarang (preview terang tab folder sudah
dikirim; Arsyad: "Lumayan, masih perlu dirapikan", lalu menyetujui
versi sudut lebih tegas dengan "Oke" — arah diterima, detail
rapihan masih bisa berubah):

- Tema terang: dasar cream hangat, kartu putih, waveform dan
  tombol utama oranye, teks indigo (Godcast); sentuhan Notee
  seperlunya di logo.
  https://www.behance.net/gallery/259307801/Notee-Music-Podcast-Streaming-App-(Concept)
- Kerangka recco: area utama + kolom kanan + bar status bawah
  yang selalu tampil; menu Terjadwal/Draf dengan aksen kuning
  secukupnya. Sidebar lama dihapus agar navigasi tidak dobel.
- Navigasi tab folder bertumpuk di atas halaman, tiap tab
  berikon: Live & Rekam (mic), Editor (waveform), Rekaman
  (folder), Terjadwal (kalender), Pengaturan (roda gigi).
  Tab aktif paling depan dan menyatu dengan lembar halaman.
- Aplikasi langsung di dalam folder: tidak ada logo/judul
  melayang di luar folder. Logo SiarKajian ditaruh di paling
  kiri sebagai tab folder pertama, menyatu dengan deretan tab.
- Jangan terlalu rounded: sudut kartu, tab folder, lembar
  halaman, tombol, dan input dibuat lebih sedikit dan lebih
  tegas (radius kartu ±12px, bukan 26px), bayangan tipis, garis
  pemisah jelas. Hanya tombol utama Mulai/Berhenti yang tetap
  pill agar menonjol.
- Fungsi operator tidak berubah: status tiga cabang Rekaman /
  AzuraCast / Telegram selalu terlihat, level meter mic besar,
  satu tombol Mulai Live + Rekam, editor waveform, daftar
  rekaman, log. Status tetap ditulis dengan kata, bukan warna
  saja; merah untuk rekam/live, hijau terhubung, amber/merah
  clipping dan peringatan.
- Sintesis gelap Welbi + DOT di atas tinggal sebagai catatan
  referensi; jangan dipakai lagi sebagai arah build kecuali
  Arsyad membuka kembali.

Referensi lain yang sudah dicek 14 Des 2026 (dinilai tidak cocok
sebagai arah utama; dicatat agar tidak dicari ulang): VK Podcaster
https://www.behance.net/gallery/107307841/VK-Podcaster ·
Black Forest https://www.behance.net/gallery/256494521/Black-Forest-Audio-Plugin-UIUX-Brand-Identity ·
Audio Tools https://www.behance.net/gallery/259158253/Audio-Tools-Audio-Editing-Mobile-App-UIUX-Case-Study ·
Voice Recorder https://www.behance.net/gallery/219437565/Voice-Recorder ·
Live Mockups (bukan UI live streaming; yang neon mirip "Live
Online" tidak ketemu) https://www.behance.net/gallery/258675693/Live-Mockups-Free-3D-Mockup-Generator-Online ·
Podcastify https://www.behance.net/gallery/95560607/Podcastify-Podcast-Website-UI ·
Sonariq https://www.behance.net/gallery/240455971/Sonariq-Podcast-App-UI-UX-Mobile-App-Case-Study ·
Music Podcasts Mobile App https://www.behance.net/gallery/172731429/Music-Podcasts-Mobile-App-UI ·
SQUAD (ternyata berbagi langganan OTT, bukan podcast)
https://www.behance.net/gallery/218333605/SQUAD-Branding-Mobile-UXUI

### Revisi arah UI 2 — 14 Des 2026 (menggantikan arah terang di atas)

Setelah arah terang tab folder disetujui bentuknya, Arsyad
meminta gabungan: UI Cutline, ikon gaya Studio-Quality Podcast
Recording, gaya list Godcast, kebersihan Sonariq, dan gaya
playlist Notee. Lalu warna dinilai kurang: "Pake tone notee Dan
pink neon gimana?" Terakhir Arsyad meminta varian ikut Notee
secara full. Dua varian preview sudah dikirim dan pilihan
Arsyad masih menunggu (per 14 Des 2026 ±11:10 WIB):

- **Varian A — folder pink neon** (`preview/index.html`):
  tab folder berikon dengan logo paling kiri, dasar ungu dalam
  tone Notee, pink neon di tombol Mulai/tab aktif/waveform/play,
  sudut tegas. Panel operator padat: status tiga cabang, level
  meter mic besar, satu tombol Mulai/Berhenti, daftar rekaman,
  log. Merah khusus merekam/clipping, hijau terhubung, amber
  menghubungkan.
- **Varian B — full Notee** (`preview/notee.html`): gradasi
  ungu penuh, hero waveform besar, lingkaran vinyl, navigasi
  pill, playlist rekaman, pemutar bawah seperti aplikasi musik.
  Lebih cantik/berkarakter, tetapi hero memakan ruang, panel
  operator tidak terlihat utuh, dan level meter mic belum
  tampil di preview ini — bila varian ini dipilih, meter dan
  status tiga cabang tetap wajib masuk tanpa mengorbankan
  keterbacaan operator.

Arah terang cream Godcast di atas tinggal catatan riwayat;
jangan dipakai lagi sebagai arah build kecuali Arsyad membuka
kembali. Sintesis gelap Welbi juga tetap catatan referensi.

### Revisi arah UI 3 — 14 Des 2026 (menggantikan pilihan pink neon/Notee)

Arsyad menilai varian folder pink neon dan full Notee
menyilaukan: "Aku Cari dulu, sakit Mata kalau Kaya gini"
(14 Des ±11:20 WIB). Dua varian itu jangan dilanjutkan sebagai
arah build kecuali Arsyad membukanya kembali. Ia lalu memberi
tiga referensi baru dan arah gabungannya:

- **Orbit AI Agent Ops** — background lembut di tiap halaman,
  tiap panel glassmorphic seperti iPhone (translucent, blur
  kuat, tepi pucat tipis, highlight atas halus), warna hemat.
  https://www.behance.net/gallery/256689847/Orbit-AI-Agent-Ops-Desktop-App-UI-UX
- **Cyberpunk 2077** — ambil sedikit saja di typography: label
  panel kapital berjarak lebar (`[ AUDIO ]`, `[ TIMER ]`,
  `[ STREAM ]`), judul sans tebal agak kotak, angka timer/meter
  tabular, satu sudut terpotong pada tombol/badge. Jangan
  pakai logo script, huruf outline tipis, label merah kecil di
  atas hitam, scanline, atau panel kuning asam besar.
  https://www.behance.net/gallery/81952959/Cyberpunk-2077
- **Game Launcher Minecraft** — gaya panel samping: rail
  sempit gelap, logo kecil di atas, menu utama dalam kapsul
  vertikal berlabel jelas, Pengaturan terpisah di bawah, status
  aktif pill highlight, aksen hemat.
  https://www.behance.net/gallery/219260063/Game-Launcher-Minecraft

Preview gabungan sudah dikirim 14 Des ±11:36 WIB
(`preview/glass.html`, `preview/preview-glass.png`,
`preview/preview-glass-editor.png`): background gelap tenang
tiap halaman, panel kaca buram, panel samping kapsul vertikal,
label teknis Cyberpunk seperlunya, lime lembut untuk live,
amber peringatan, merah merekam.

Perkembangan 14 Des siang: atas permintaan Arsyad, di belakang
glass dipasang gambar pemandangan sungguhan dari Unsplash,
beda tiap halaman (Live hutan berkabut, Editor danau gunung,
Rekaman perbukitan berkabut, Terjadwal lembah tropis matahari
terbit, Pengaturan kabut di atas hutan), atribusi fotografer
kecil di bar bawah, folder preview disalin utuh bila
dipindahkan. Arsyad menilai "Ok nice" dan "udah oke tinggal
poles kecil aja", lalu minta dibuat lebih hidup/interaktif
serta panel samping ditampilkan di tengah kiri (middle left)
tanpa teks. Versi poles interaktif terkirim 14 Des ±12:08 WIB:
background parallax halus + crossfade antarhalaman, kilau kaca
mengikuti mouse, dock ikon melayang tengah kiri tanpa teks
(nama menu sebagai tooltip, indikator aktif meluncur), tombol
Mulai menjalankan urutan menghubungkan dengan cahaya mengalir
di alur Mic ke AzuraCast ke Pendengar, meter/gelombang/timer
bergerak, Tandai menambah penanda bab yang bisa diklik ke
editor, Berhenti membuka konfirmasi + ringkasan sesi, waveform
editor bisa diklik dan trim diseret, ekspor berprogress,
daftar rekaman bisa dicari/difilter/diputar di bar bawah.
Tetap mockup berlabel, belum terhubung mic/siaran sungguhan.
Menunggu penilaian Arsyad setelah mencoba: polesnya pas atau
kebanyakan.
Fungsi operator tetap wajib utuh: status tiga cabang
Rekaman/AzuraCast/Telegram selalu terlihat, level meter mic
besar, satu tombol Mulai/Berhenti, editor waveform, daftar
rekaman, log; status ditulis dengan kata, bukan warna saja.

### Arah UI final — dikunci 14 Des 2026

Arsyad menyetujui preview glass dan memerintahkan lanjut:
"Oke, next lanjutkan. Ini dah oke nih" (14 Des ±12:15 WIB).
Arah UI final SiarKajian, tidak dibuka lagi kecuali Arsyad
meminta:

- Background gambar pemandangan Unsplash berbeda tiap halaman
  di belakang glass (Live hutan berkabut, Editor danau gunung,
  Rekaman perbukitan berkabut, Terjadwal lembah tropis matahari
  terbit, Pengaturan kabut di atas hutan), atribusi fotografer
  kecil di bar bawah.
- Tiap panel glassmorphic gaya Orbit seperti iPhone:
  translucent, backdrop blur, tepi pucat tipis, highlight atas
  halus, warna hemat (lime lembut live/aksi, amber peringatan,
  merah merekam), tidak menyilaukan.
- Panel samping dock ikon melayang di tengah kiri (middle
  left) tanpa teks; nama menu sebagai tooltip, indikator aktif
  meluncur, Pengaturan terpisah di dasar dock, status cabang
  sebagai titik berwarna.
- Typography Cyberpunk 2077 sedikit saja: label panel kapital
  berjarak lebar (`[ AUDIO ]`, `[ TIMER ]`, `[ STREAM ]`),
  judul sans tebal agak kotak, angka timer/meter tabular,
  satu sudut terpotong pada tombol utama.
- Interaksi hidup: background parallax halus + crossfade
  antarhalaman, kilau kaca mengikuti mouse, alur node
  Mic ke AzuraCast ke Pendengar, meter/gelombang/timer
  bergerak, Tandai penanda bab, konfirmasi + ringkasan sesi,
  daftar rekaman bisa dicari/difilter.
- Varian folder pink neon dan full Notee DITINGGALKAN karena
  menyilaukan ("sakit Mata kalau Kaya gini"). Jangan dipakai
  lagi sebagai arah build.

Implementasi tahap 1 dimulai 14 Des 2026: aplikasi Tauri 2 di
`src-tauri/` dengan frontend `app/` dari preview glass,
mesin sesi di `crates/app-core`. Yang berfungsi nyata: daftar
perangkat input, meter mic langsung, rekam WAV lokal, daftar
rekaman lokal. AzuraCast dan Telegram terkunci jujur sampai
encoder MP3 live, reconnect, dan pipe FFmpeg RTMP selesai.
Rincian di [TAHAP1.md](TAHAP1.md).
