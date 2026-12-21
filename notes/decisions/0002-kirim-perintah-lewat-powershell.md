# 0002: Perintah dikirim lewat PowerShell

- Tanggal: 2026-12-21
- Status: Digantikan oleh 0003

## Konteks

`host::WebSocket::send` selalu mengirim frame binary (`crates/ide-host/src/plugins/websocket.rs`). ASPM (`serve_peer` di `bridge.rs`) hanya membaca frame text dan mengabaikan binary tanpa pesan. Menerima tidak bermasalah. Host dan app sama-sama tidak boleh diubah untuk port ini. WebSocket host juga membatasi satu frame 1 MiB, sedangkan jawaban `diff` bisa lebih besar.

## Keputusan

- Menerima state, log, dan pertanyaan lewat WebSocket host.
- Tiap perintah dikirim oleh satu proses `powershell` (5.1, selalu ada di Windows) berumur pendek: `ClientWebSocket` .NET dengan header yang sama, satu frame text dari stdin, lalu mencetak pesan dengan `reqId` yang cocok.
- Prosesnya berjalan di latar dan diperiksa tiap 250 ms, supaya `diff` (sampai 120 detik) tidak menahan plugin.

## Alternatif yang ditolak

- Mengubah app agar menerima binary, atau host agar bisa mengirim text: paling bersih, tapi di luar wewenang tugas ini.
- Menunggu jawaban di dalam perintah: plugin tidak menjawab apa pun selama itu.
- `curl.exe`: dukungan WebSocket-nya tidak bisa diandalkan.

## Konsekuensi

- Perlu izin berisiko tinggi `process:powershell`.
- Tiap perintah lebih lambat karena menyalakan PowerShell, dan paling banyak 8 yang berjalan bersamaan.
- Kalau app menerima frame binary (satu cabang di `serve_peer`) atau SDK mendapat kirim text, `link::send_command` dan `Call` bisa diganti `WebSocket::send`. Izin PowerShell tetap dipakai untuk membuka ASPM.

## Dampak API / SemVer

Mengurangi izin nanti kompatibel (PATCH atau MINOR).
