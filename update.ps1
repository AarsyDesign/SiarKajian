<#
.SYNOPSIS
  Perbarui SiarKajian tahap 0 dari folder proyek di laptop pondok.

.DESCRIPTION
  Bila folder ini adalah repo git: git pull --ff-only, lalu build dan
  pasang ulang lewat install.ps1. Bila bukan repo git (folder salinan
  manual), skrip berhenti dengan penjelasan jujur dan TIDAK mengubah
  instalasi lama di %LOCALAPPDATA%\SiarKajian.

  Skrip ini tidak meminta password AzuraCast/Stream Key dan tidak
  menyiarkan apa pun.

  Jalankan dari PowerShell di folder proyek:
    powershell -ExecutionPolicy Bypass -File .\update.ps1
#>
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$FolderProyek = $PSScriptRoot

function Gagal([string]$Pesan) {
    Write-Host ""
    Write-Host "BERHENTI: $Pesan" -ForegroundColor Red
    Write-Host "Instalasi lama di %LOCALAPPDATA%\SiarKajian tidak diubah."
    exit 1
}

if (-not (Test-Path (Join-Path $FolderProyek '.git'))) {
    Write-Host "Folder ini BUKAN repo git: $FolderProyek" -ForegroundColor Yellow
    Write-Host ""
    Write-Host "Artinya folder ini hasil salinan manual, jadi tidak ada yang bisa di-pull."
    Write-Host "Pilihan jujurnya:"
    Write-Host "  1. Salin ulang folder SiarKajian terbaru ke laptop, lalu jalankan .\install.ps1 dari folder baru itu."
    Write-Host "  2. Atau clone repo GitHub privat siarkajian (setelah repo dibuat dan akun laptop diberi akses),"
    Write-Host "     lalu jalankan .\install.ps1 dari hasil clone. Sesudah itu update.ps1 bisa dipakai."
    Gagal "update dibatalkan karena folder bukan repo git."
}

if (-not (Get-Command git -ErrorAction SilentlyContinue)) {
    if (-not (Get-Command winget -ErrorAction SilentlyContinue)) {
        Gagal "git dan winget sama-sama tidak ditemukan. Pasang Git dari https://git-scm.com lalu jalankan lagi."
    }
    Write-Host "git belum ada, memasang lewat winget..."
    & winget install --id Git.Git -e --accept-package-agreements --accept-source-agreements --disable-interactivity
    if ($LASTEXITCODE -ne 0) {
        Gagal "winget gagal memasang Git (kode $LASTEXITCODE). Periksa koneksi internet lalu coba lagi."
    }
    $env:Path = [Environment]::GetEnvironmentVariable('Path', 'Machine') + ';' +
                [Environment]::GetEnvironmentVariable('Path', 'User')
    if (-not (Get-Command git -ErrorAction SilentlyContinue)) {
        Gagal "git tetap tidak ditemukan setelah pemasangan. Tutup PowerShell, buka lagi, lalu jalankan update.ps1 sekali lagi."
    }
}

Push-Location $FolderProyek
try {
    $kotor = & git status --porcelain
    if ($LASTEXITCODE -ne 0) {
        Gagal "git status gagal (kode $LASTEXITCODE). Periksa folder proyek ini."
    }
    if ($kotor) {
        Write-Host "Ada perubahan lokal yang belum di-commit:" -ForegroundColor Yellow
        $kotor | ForEach-Object { Write-Host "  $_" }
        Gagal "update dibatalkan agar perubahan lokal tidak tertimpa. Commit atau simpan perubahan itu dulu, lalu jalankan lagi."
    }

    Write-Host "Menarik perubahan terbaru (git pull --ff-only)..."
    & git pull --ff-only
    if ($LASTEXITCODE -ne 0) {
        Gagal "git pull gagal (kode $LASTEXITCODE). Penyebab tersering: belum login GitHub di laptop, repo privat belum memberi akses ke akun ini, atau cabang lokal menyimpang. Baca pesan git di atas."
    }
} finally {
    Pop-Location
}

Write-Host ""
Write-Host "Build dan pasang ulang lewat install.ps1..."
& (Join-Path $FolderProyek 'install.ps1')
if ($LASTEXITCODE -ne 0) {
    Gagal "install.ps1 gagal (kode $LASTEXITCODE). Instalasi lama tetap ada sampai build baru berhasil."
}

Write-Host ""
Write-Host "SELESAI. SiarKajian tahap 0 sudah diperbarui dari laptop." -ForegroundColor Green
