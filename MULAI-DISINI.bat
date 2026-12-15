@echo off
chcp 65001 >nul
cd /d "%~dp0"
if not exist rekaman mkdir rekaman
title SiarKajian Tahap 0
echo ============================================================
echo  SiarKajian Tahap 0 - program uji teknis
echo  Rekam lokal, level meter, daftar perangkat mic.
echo  Program ini TIDAK menyiarkan apa pun.
echo ============================================================
echo.
echo Perangkat input audio yang terbaca:
echo.
siarkajian-spike.exe devices
echo.
echo ------------------------------------------------------------
echo Contoh perintah berikutnya (ganti Wireless dengan potongan
echo nama receiver mic dari daftar di atas, atau pakai indeksnya):
echo.
echo   Uji meter 5 menit:
echo     siarkajian-spike.exe meter --device Wireless --seconds 300
echo.
echo   Uji rekam lokal 30 menit:
echo     siarkajian-spike.exe record --device Wireless --out rekaman\uji-30menit.wav --seconds 1800
echo.
echo   Bantuan lengkap:
echo     siarkajian-spike.exe --help
echo.
echo Panduan uji lengkap ada di dokumen TAHAP0 proyek SiarKajian.
echo Ketik exit lalu Enter untuk menutup terminal ini.
echo ------------------------------------------------------------
echo.
cmd /k
