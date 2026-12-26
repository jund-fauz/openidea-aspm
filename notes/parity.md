# Paritas dengan plugin WebStorm ASPM 1.14.1

"Port" = perilaku sama. "Disesuaikan" = ada, bentuknya beda. "Tidak bisa" = API OpenIDEA 1.25 tidak menyediakannya.

| Fitur asli | Status | Catatan |
| --- | --- | --- |
| Koneksi, sambung ulang otomatis, status | Port | Sambung ulang 2, 4, 8, 16, lalu 32 detik |
| Buka ASPM, Set Path, tautan Store | Port | Urutan pencarian sama; dibuka lewat Explorer (lihat gotchas) |
| Daftar proyek (saat ini, disematkan, arsip) | Port | Sejak 0.5.0: hanya proyek folder ini, sebagai kartu bertombol, seperti aslinya (keputusan 0005) |
| Aksi per proyek | Port | Tombol di kartu, sejak 0.5.0 |
| Log langsung | Disesuaikan | Hanya log proyek jendela itu (permintaan pengguna, 0.6.0). ASPM tidak menyebut proyek di tiap baris, jadi dibaca dari teksnya (`src/log.rs`). Clear hanya untuk proyek itu |
| Pertanyaan push / sync | Port | Dialog terbuka sendiri di jendela proyeknya sejak 0.6.0; menutupnya = Cancel |
| Diff `appsscript.json` di pertanyaan push / sync (1.13.0) | Port | Sisi local bisa diedit di dialog kalau proyeknya ada di jendela itu |
| Tombol "Open Page" untuk Enable API | Port | |
| Diff local / Google | Disesuaikan | Dialog Diff tanpa modal; satu file dibuka di diff viewer IDE, yang sisi local-nya tidak bisa diedit |
| (tidak ada) Bandingkan dua versi library | Tambahan | Hanya di sini, sejak 0.7.0 (keputusan 0007) |
| Merge, Stash, Pop, Drop, Discard, Abort Merge | Port | Syarat aktif tombol dan teks konfirmasi sama |
| Merge 3 arah (Resolve) | Port | Dialog sendiri (`web/dialog.js`), karena tool merge IDE tidak terbuka untuk plugin. Terbuka sendiri setelah Merge / Stash Pop, dan juga setelah Merge dari pertanyaan Push (di WebStorm tidak) |
| Banner konflik di editor | Disesuaikan | Code lens di atas marker pertama, dengan kelima aksinya; tidak ada API banner. Hanya untuk JS, TS, JSON, HTML, dan teks polos |
| Jalankan fungsi: pilih fungsi, push dulu, reload | Port | Dialog sejak 0.6.0 |
| Ikon gutter fungsi global | Port | Pemindai JS/TS sendiri, karena tidak ada PSI |
| Tambah / edit proyek | Port | Dialog sejak 0.6.0 |
| Settings, .claspignore | Port | Dialog sejak 0.6.0 |
| Menu Tools > ASPM | Disesuaikan | Langsung di menu Tools: submenu hanya berlaku di menu konteks |
| Simpan semua sebelum push / pull / diff | Disesuaikan | Perlu izin opsional `ide.commands`; tanpa itu pengguna diminta menyimpan dulu |
| Peringatan versi app / plugin | Port | Sekali per sesi, plus baris di daftar |
| Refresh VFS setelah pull | Tidak perlu | OpenIDEA memantau folder proyek sendiri |
