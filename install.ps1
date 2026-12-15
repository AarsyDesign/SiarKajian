<#
.SYNOPSIS
  JALUR CADANGAN PENGEMBANG: bangun program uji tahap 0 dari sumber.
  Jalur utama sekarang cukup salin dist\siarkajian-spike.exe +
  MULAI-DISINI.bat/.txt ke laptop dan klik dua kali .bat-nya,
  tanpa memasang Rust/Cargo/Build Tools.

.DESCRIPTION
  Tanpa mengunduh release: skrip ini memeriksa winget, memasang Rust
  (rustup) dan FFmpeg bila belum ada, membangun siarkajian-spike dari
  folder sumber ini dengan cargo build --release, memasang hasilnya ke
  %LOCALAPPDATA%\SiarKajian, dan membuat shortcut Desktop
  "SiarKajian Tahap 0".

  Skrip ini idempoten: aman dijalankan berulang. Skrip ini TIDAK
  meminta password AzuraCast atau Stream Key Telegram, dan TIDAK
  menyiarkan apa pun.

  Jalankan dari PowerShell di folder proyek:
    powershell -ExecutionPolicy Bypass -File .\install.ps1
#>
[CmdletBinding()]
param(
    [switch]$TanpaShortcut
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$FolderProyek = $PSScriptRoot
$FolderPasang = Join-Path $env:LOCALAPPDATA 'SiarKajian'
$NamaExe = 'siarkajian-spike.exe'

function Tulis-Langkah([string]$Pesan) {
    Write-Host ""
    Write-Host "==> $Pesan" -ForegroundColor Cyan
}

function Gagal([string]$Pesan) {
    Write-Host ""
    Write-Host "BERHENTI: $Pesan" -ForegroundColor Red
    Write-Host "Instalasi lama (bila ada) tidak diubah. Perbaiki hal di atas, lalu jalankan lagi install.ps1."
    exit 1
}

function Ada-Perintah([string]$Nama) {
    return $null -ne (Get-Command $Nama -ErrorAction SilentlyContinue)
}

function Segarkan-Path {
    $mesin = [Environment]::GetEnvironmentVariable('Path', 'Machine')
    $pengguna = [Environment]::GetEnvironmentVariable('Path', 'User')
    $cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
    $bagian = @($mesin, $pengguna, $cargoBin) | Where-Object { $_ }
    $env:Path = ($bagian -join ';')
}

function Pasang-Winget([string]$Id, [string]$NamaTampil, [string[]]$ArgumenTambahan = @()) {
    Tulis-Langkah "Memasang $NamaTampil lewat winget ($Id)..."
    $argumen = @(
        'install', '--id', $Id, '-e',
        '--accept-package-agreements', '--accept-source-agreements',
        '--disable-interactivity'
    ) + $ArgumenTambahan
    & winget @argumen
    if ($LASTEXITCODE -ne 0) {
        Gagal "winget gagal memasang $NamaTampil (kode $LASTEXITCODE). Periksa koneksi internet, lalu coba lagi. Bila winget meminta persetujuan admin, setujui jendela yang muncul."
    }
    Segarkan-Path
}

# --- 0. Pastikan skrip dijalankan dari folder proyek -----------------------
if (-not (Test-Path (Join-Path $FolderProyek 'Cargo.toml'))) {
    Gagal "Cargo.toml tidak ditemukan di folder skrip ini ($FolderProyek). Jalankan install.ps1 dari folder proyek SiarKajian hasil clone/salinan."
}
if (-not (Test-Path (Join-Path $FolderProyek 'crates\siarkajian-spike\Cargo.toml'))) {
    Gagal "crates\siarkajian-spike tidak ditemukan. Folder proyek tampaknya tidak lengkap; clone/salin ulang folder SiarKajian."
}

Write-Host "SiarKajian tahap 0 - pasang langsung dari laptop, tanpa download release."
Write-Host "Folder proyek : $FolderProyek"
Write-Host "Folder pasang : $FolderPasang"

# --- 1. winget --------------------------------------------------------------
Tulis-Langkah "Memeriksa winget..."
if (-not (Ada-Perintah 'winget')) {
    Gagal "winget tidak ditemukan. Pasang 'App Installer' dari Microsoft Store, atau perbarui Windows 10/11, lalu jalankan lagi. Skrip ini tidak memasang apa pun tanpa winget."
}
Write-Host "winget ada."

# --- 2. Rust ----------------------------------------------------------------
Tulis-Langkah "Memeriksa Rust (cargo)..."
Segarkan-Path
if (-not (Ada-Perintah 'cargo')) {
    Pasang-Winget 'Rustlang.Rustup' 'Rust (rustup)'
}
if (-not (Ada-Perintah 'cargo')) {
    # rustup terpasang tetapi toolchain belum aktif: aktifkan stable.
    if (Ada-Perintah 'rustup') {
        Tulis-Langkah "Mengaktifkan toolchain Rust stable..."
        & rustup toolchain install stable
        if ($LASTEXITCODE -ne 0) { Gagal "rustup gagal memasang toolchain stable (kode $LASTEXITCODE)." }
        & rustup default stable
        if ($LASTEXITCODE -ne 0) { Gagal "rustup gagal menjadikan stable sebagai default (kode $LASTEXITCODE)." }
        Segarkan-Path
    }
}
if (-not (Ada-Perintah 'cargo')) {
    Gagal "cargo tetap tidak ditemukan setelah pemasangan Rust. Tutup PowerShell, buka lagi, lalu jalankan install.ps1 sekali lagi."
}
Write-Host "cargo ada: $(& cargo --version)"

# --- 3. Microsoft C++ Build Tools (linker untuk Rust di Windows) ------------
Tulis-Langkah "Memeriksa Microsoft C++ Build Tools (linker)..."
$adaLinker = Ada-Perintah 'link.exe'
if (-not $adaLinker) {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (Test-Path $vswhere) {
        $hasil = & $vswhere -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
        if ($hasil) { $adaLinker = $true }
    }
}
if (-not $adaLinker) {
    Write-Host "Build Tools belum ada. Ini unduhan besar dan bisa lama; jangan tutup jendela ini."
    Pasang-Winget 'Microsoft.VisualStudio.2022.BuildTools' 'Microsoft C++ Build Tools' @(
        '--override', '--wait --quiet --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended'
    )
} else {
    Write-Host "Build Tools ada."
}

# --- 4. FFmpeg ---------------------------------------------------------------
Tulis-Langkah "Memeriksa FFmpeg..."
Segarkan-Path
if (-not (Ada-Perintah 'ffmpeg')) {
    Pasang-Winget 'Gyan.FFmpeg' 'FFmpeg'
}
if (-not (Ada-Perintah 'ffmpeg')) {
    Gagal "ffmpeg tetap tidak ditemukan setelah pemasangan. Tutup PowerShell, buka lagi, lalu jalankan install.ps1 sekali lagi."
}
$versiFfmpeg = (& ffmpeg -version | Select-Object -First 1)
Write-Host "ffmpeg ada: $versiFfmpeg"

# --- 5. Bangun dari sumber ---------------------------------------------------
Tulis-Langkah "Membangun siarkajian-spike dari sumber (cargo build --release)..."
Write-Host "Pertama kali bisa beberapa menit. Instalasi lama belum disentuh sampai build berhasil."
Push-Location $FolderProyek
try {
    & cargo build --release --bin siarkajian-spike
    if ($LASTEXITCODE -ne 0) {
        Gagal "cargo build gagal (kode $LASTEXITCODE). Baca pesan error di atas; penyebab tersering adalah Build Tools belum lengkap atau internet putus saat mengunduh crate."
    }
} finally {
    Pop-Location
}
$ExeHasil = Join-Path $FolderProyek "target\release\$NamaExe"
if (-not (Test-Path $ExeHasil)) {
    Gagal "Build selesai tetapi $ExeHasil tidak ditemukan. Laporkan pesan ini apa adanya."
}

# --- 6. Pasang hasil build ---------------------------------------------------
Tulis-Langkah "Memasang ke $FolderPasang ..."
New-Item -ItemType Directory -Force -Path $FolderPasang | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $FolderPasang 'rekaman') | Out-Null
try {
    Copy-Item $ExeHasil (Join-Path $FolderPasang $NamaExe) -Force
} catch {
    Gagal "Tidak bisa menyalin $NamaExe ke $FolderPasang. Bila program uji sedang berjalan, tutup dulu, lalu jalankan lagi. Detail: $($_.Exception.Message)"
}
foreach ($berkas in @('MULAI-DISINI.bat', 'MULAI-DISINI.txt')) {
    $sumber = Join-Path $FolderProyek $berkas
    if (Test-Path $sumber) {
        Copy-Item $sumber (Join-Path $FolderPasang $berkas) -Force
    }
}
$panduan = Join-Path $FolderProyek 'docs\TAHAP0.md'
if (Test-Path $panduan) {
    Copy-Item $panduan (Join-Path $FolderPasang 'TAHAP0.md') -Force
}
Write-Host "Terpasang: $(Join-Path $FolderPasang $NamaExe)"

# --- 7. Shortcut Desktop -----------------------------------------------------
if (-not $TanpaShortcut) {
    Tulis-Langkah "Membuat shortcut Desktop 'SiarKajian Tahap 0'..."
    try {
        $desktop = [Environment]::GetFolderPath('Desktop')
        $jalurShortcut = Join-Path $desktop 'SiarKajian Tahap 0.lnk'
        $shell = New-Object -ComObject WScript.Shell
        $shortcut = $shell.CreateShortcut($jalurShortcut)
        $shortcut.TargetPath = Join-Path $FolderPasang 'MULAI-DISINI.bat'
        $shortcut.WorkingDirectory = $FolderPasang
        $shortcut.Description = 'Program uji tahap 0 SiarKajian: daftar perangkat, meter, rekam lokal'
        $shortcut.Save()
        Write-Host "Shortcut dibuat: $jalurShortcut"
    } catch {
        Write-Host "Shortcut gagal dibuat ($($_.Exception.Message)). Program tetap terpasang; jalankan MULAI-DISINI.bat di $FolderPasang." -ForegroundColor Yellow
    }
}

# --- 8. Langkah uji berikutnya ----------------------------------------------
Write-Host ""
Write-Host "SELESAI. SiarKajian tahap 0 terpasang tanpa download release." -ForegroundColor Green
Write-Host ""
Write-Host "Langkah uji berikutnya:"
Write-Host "  1. Colok receiver mic wireless lewat converter USB-C ke USB-A (data/audio)."
Write-Host "  2. Klik dua kali shortcut Desktop 'SiarKajian Tahap 0'."
Write-Host "     Terminal bantuan terbuka dan langsung menjalankan perintah devices."
Write-Host "  3. Catat nama/indeks receiver mic, lalu uji meter, contoh:"
Write-Host "       .\siarkajian-spike.exe meter --device Wireless --seconds 300"
Write-Host "  4. Uji rekam lokal, contoh:"
Write-Host "       .\siarkajian-spike.exe record --device Wireless --out rekaman\uji-30menit.wav --seconds 1800"
Write-Host "  5. Ikuti urutan uji dan isi tabel hasil di docs\TAHAP0.md."
Write-Host ""
Write-Host "Catatan: skrip ini tidak meminta password AzuraCast/Stream Key dan tidak menyiarkan apa pun."
Write-Host "Untuk memperbarui nanti, jalankan .\update.ps1 dari folder proyek."
