# Pemeriksa update Kalam

Tombol **Pengaturan → Update Aplikasi → Periksa Update** membaca
manifest rilis `latest.json` dari GitHub Releases repo
`AarsyDesign/SiarKajian`, membandingkan versi, dan memberi tahu
bila ada versi baru. **Tidak ada yang diunduh atau dipasang
tanpa klik operator.** Bila versi baru ada, tombol unduh muncul
dan membuka alamat paket di manifest.

## Batas repo privat (jujur)

Aset GitHub Releases repo privat tidak bisa diunduh tanpa token
GitHub. Token **tidak boleh ditanam di aplikasi** karena siapa
pun bisa mengambilnya dari exe dan memakai akses repo itu.
Selama repo privat, pemeriksaan update akan gagal 404 dan
aplikasi melaporkannya apa adanya. Jalur ini tinggal bekerja
begitu repo/rilis dibuka publik untuk ikhwah, atau manifest
dipindah ke alamat publik lain (kolom alamat manifest di
pengaturan).

## Aktivasi paket bertanda tangan

Pemeriksa di atas adalah tahap pemberitahuan + unduh manual.
Pasang-otomatis yang aman memakai Tauri updater dengan paket
NSIS bertanda tangan kunci aplikasi. Langkah aktivasi saat
rilis dibuka publik:

1. Buat pasangan kunci penandatangan sekali saja dengan Tauri
   CLI (`tauri signer generate`). Kunci privat disimpan di
   brankas aman pemilik dan sebagai GitHub Actions secret
   `TAURI_SIGNING_PRIVATE_KEY` (+ kata sandinya bila ada);
   **jangan** commit, jangan kirim lewat chat, jangan tampilkan
   di laporan. Kunci publik masuk `tauri.conf.json` bagian
   plugin updater.
2. Tambahkan `tauri-plugin-updater`, capability
   `updater:default`, endpoint
   `https://github.com/AarsyDesign/SiarKajian/releases/latest/download/latest.json`,
   dan `bundle.createUpdaterArtifacts: true`.
3. Rilis dibangun sebagai installer NSIS (bukan exe portabel)
   di GitHub Actions dengan secret di atas; hasil `.exe` +
   `.sig` dan `latest.json` diunggah sebagai aset rilis.
4. Aplikasi memverifikasi tanda tangan paket dengan kunci
   publik sebelum memasang; unduh dan pasang tetap hanya atas
   klik operator.

Kehilangan kunci privat berarti instalasi lama tidak bisa lagi
menerima update bertanda tangan dari kunci itu, jadi cadangkan
di brankas aman sejak dibuat. Belum ada kunci yang dibuat pada
v0.2.0; pembuatan kunci adalah langkah aktivasi di atas.
