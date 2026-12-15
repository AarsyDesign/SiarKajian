# Unduh FFmpeg essentials resmi Gyan untuk dibundel bersama Kalam.
#
# Versi dipin dan checksum SHA-256 diverifikasi sebelum diekstrak,
# supaya build selalu memakai berkas yang sama persis. Hasilnya
# ditaruh di src-tauri/ffmpeg/ffmpeg.exe dan
# src-tauri/ffmpeg/LICENSE-FFmpeg.txt (tidak masuk repo, lihat
# .gitignore). Installer NSIS mengambilnya dari sana sebagai
# komponen pilihan operator; exe portabel didampingi berkas yang
# sama oleh workflow build.
#
# Pakai: powershell -ExecutionPolicy Bypass -File scripts/unduh-ffmpeg.ps1
# Perlu 7-Zip (7z) untuk membuka arsip .7z; runner GitHub Windows
# sudah menyediakannya.

$ErrorActionPreference = "Stop"

$Versi = "9.1"
$Arsip = "ffmpeg-$Versi-essentials_build.7z"
$Url = "https://github.com/GyanD/codexffmpeg/releases/download/$Versi/$Arsip"
# SHA-256 arsip di atas, dari halaman rilis resmi GyanD/codexffmpeg 9.1.
$Sha256 = "835b9a733445ba7a56a37a26cf7bde84e2f3ce7da2a8ec984276bb2abb1b922c"

$Akar = Split-Path -Parent $PSScriptRoot
$Tujuan = Join-Path $Akar "src-tauri\ffmpeg"
New-Item -ItemType Directory -Force $Tujuan | Out-Null

$Sementara = Join-Path ([System.IO.Path]::GetTempPath()) "kalam-ffmpeg-$Versi"
New-Item -ItemType Directory -Force $Sementara | Out-Null
$BerkasArsip = Join-Path $Sementara $Arsip

Write-Host "Mengunduh FFmpeg $Versi essentials dari GyanD/codexffmpeg ..."
Invoke-WebRequest -Uri $Url -OutFile $BerkasArsip -UseBasicParsing

$Hash = (Get-FileHash $BerkasArsip -Algorithm SHA256).Hash.ToLowerInvariant()
if ($Hash -ne $Sha256) {
    throw "Checksum FFmpeg tidak cocok. Diharapkan $Sha256, didapat $Hash. Berkas tidak dipakai."
}
Write-Host "Checksum SHA-256 cocok: $Hash"

$TujuhZip = Get-Command 7z -ErrorAction SilentlyContinue
if (-not $TujuhZip) {
    throw "7-Zip (7z) tidak ditemukan. Pasang 7-Zip dulu, lalu jalankan lagi skrip ini."
}

$Ekstrak = Join-Path $Sementara "ekstrak"
if (Test-Path $Ekstrak) { Remove-Item $Ekstrak -Recurse -Force }
& $TujuhZip.Source x $BerkasArsip "-o$Ekstrak" -y | Out-Null
if ($LASTEXITCODE -ne 0) { throw "Ekstrak arsip FFmpeg gagal (kode $LASTEXITCODE)." }

$FfmpegExe = Get-ChildItem $Ekstrak -Recurse -Filter "ffmpeg.exe" |
    Where-Object { $_.Directory.Name -eq "bin" } |
    Select-Object -First 1
if (-not $FfmpegExe) { throw "ffmpeg.exe tidak ditemukan di dalam arsip." }

$Lisensi = Get-ChildItem $Ekstrak -Recurse -Filter "LICENSE" |
    Select-Object -First 1
if (-not $Lisensi) { throw "Berkas LICENSE FFmpeg tidak ditemukan di dalam arsip." }

Copy-Item $FfmpegExe.FullName (Join-Path $Tujuan "ffmpeg.exe") -Force
Copy-Item $Lisensi.FullName (Join-Path $Tujuan "LICENSE-FFmpeg.txt") -Force

$UkuranMb = [math]::Round((Get-Item (Join-Path $Tujuan "ffmpeg.exe")).Length / 1MB, 1)
Write-Host "FFmpeg $Versi siap di src-tauri/ffmpeg/ffmpeg.exe ($UkuranMb MB) beserta LICENSE-FFmpeg.txt."
