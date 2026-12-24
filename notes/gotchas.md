# Jebakan

- **`WebSocket::send` hanya mengirim frame binary.** Server yang hanya membaca text mengabaikannya tanpa error. ASPM membacanya sejak 2.13.0 (keputusan 0003).
- **Pesan masuk di atas 1 MiB, atau antrean di atas 8 MiB, memutus koneksi** tanpa alasan yang terlihat. ASPM memecah pesan panjang untuk klien `openidea`.
- **Timer paling cepat 250 ms**; di bawah itu `host::schedule` gagal.
- **Frame text masuk baru diteruskan ke plugin sejak OpenIDEA 0.1.60.** Sebelumnya dibuang diam-diam. API 1.25 (0.1.62) aman.
- **Program yang dibuka anak proses ikut dimatikan.** Host menjalankan `kill_tree` begitu program yang dijalankan plugin selesai, juga untuk `run_command` yang sukses. App yang dibuka dengan `Start-Process` dari PowerShell ikut mati. Cara yang benar: serahkan ke `explorer.exe "<path>"` dan tunggu Explorer itu selesai (`-Wait`), sehingga app menjadi anak shell Explorer.
- **PowerShell mencetak hasil `Task` kosong.** `SendAsync(...).GetAwaiter().GetResult()` menulis `System.Threading.Tasks.VoidTaskResult` ke stdout dan merusak JSON. Beri `[void]`.
- **`MockHost` menolak `ws://`**, padahal IDE mengizinkannya untuk loopback. Tes memakai `wss://` lewat `cfg!(test)`.
- **`MockHost` harus di-drop terakhir**: men-drop `WebSocket` tanpa mock membuat proses tes abort. Taruh plugin sebelum host di struct tes.
- **`Error::Cancelled` dari `Views::handle` tampil sebagai pesan merah "cancelled"** di view. Ubah jadi `Ok(())`; dari perintah biasa boleh dikembalikan.
- **Event `websocket-ready` tidak punya jendela**: `ctx.project()` kosong. Pakai `Project::notify` untuk menarget jendela, dan timer dari perintah untuk membuka dialog.
- **`submenu` tidak berlaku di menu `tools`**, hanya di menu konteks.
- **`post_view_message` hanya sampai ke jendela pemanggil**, kecuali dari event tanpa jendela (mis. `websocket-ready`), yang sampai ke semua jendela. Isi yang tergantung proyek jangan disiarkan: kirim `changed`, lalu tiap halaman meminta isinya sendiri.
- **Halaman web dimuat ulang** saat view dipindah. Halaman mengirim `ready` dan menerima keadaan lengkap serta log.
- **Satu folder bisa terdaftar dua kali di ASPM** dengan Script ID berbeda, mis. entri lama yang diarsipkan dan entri baru. Path saja tidak unik: cari proyek lewat `State::at` / `State::containing`, yang mendahulukan entri aktif.
