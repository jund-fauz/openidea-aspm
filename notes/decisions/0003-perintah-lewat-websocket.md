# 0003: Perintah dikirim langsung lewat WebSocket, dengan identitas `openidea`

- Tanggal: 2026-12-21
- Status: Berlaku. Menggantikan 0002, dan bagian identitas di 0001.

## Konteks

Pengguna menyetujui perubahan app ASPM. Mulai 2.13.0 app menerima klien `openidea`, membaca frame binary, dan memecah pesan panjang (keputusan 0007 di `main-aspm`).

## Keputusan

- Plugin memperkenalkan diri sebagai `openidea` dengan versinya sendiri. App membandingkannya dengan `minOpenideaPluginVersion`.
- Perintah dikirim dengan `WebSocket::send`. Jawabannya dicocokkan lewat `reqId`.
- Jawaban diperiksa oleh timer 250 ms (batas terpendek IDE), bukan langsung di event `websocket-ready`: event itu tidak punya jendela, sedangkan sebagian jawaban membuka dialog.
- Pesan yang dipecah disatukan lagi oleh `link::Parts`.
- Syarat app naik jadi 2.13.0. App lama menolak `openidea`, dan penolakan itu terlihat sama dengan app yang tidak jalan. Karena itu setiap percobaan ulang kedua memakai identitas `webstorm`, hanya untuk membaca versi app dan menampilkan peringatan update. Perintah tidak dikirim lewat koneksi itu.

## Alternatif yang ditolak

- **Tetap memakai PowerShell untuk app lama:** dua jalur kirim harus dirawat, padahal plugin belum pernah dirilis.

## Konsekuensi

- `process:powershell` tetap wajib, tapi hanya untuk mencari dan membuka ASPM.
- Kalau koneksi putus, perintah yang belum dijawab langsung gagal dengan pesan yang jelas.

## Dampak API / SemVer

Butuh app yang lebih baru: MINOR (masih 0.x), 0.1.0 menjadi 0.2.0.
