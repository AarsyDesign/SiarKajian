# editor

Editor rekaman sudah berfungsi dan tinggal di `crates/app-core/src/editor.rs`:
waveform asli dari berkas WAV, potong awal/akhir, fade masuk/keluar,
normalisasi puncak, penanda bab tersimpan di berkas pendamping
`<nama>.kalam.json`, ekspor WAV baru dan MP3 bertag lewat FFmpeg
pendamping. Berkas asli tidak pernah ditimpa. Folder ini hanya penanda;
tidak ada kode terpisah di sini.
