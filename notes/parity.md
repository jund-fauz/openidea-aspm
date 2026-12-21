# Paritas dengan plugin WebStorm ASPM 1.12.1

"Port" = perilaku sama. "Disesuaikan" = ada, bentuknya beda. "Tidak bisa" = API OpenIDEA 1.25 tidak menyediakannya.

| Fitur asli | Status | Catatan |
| --- | --- | --- |
| Koneksi, sambung ulang otomatis, status | Port | Sambung ulang 2, 4, 8, 16, lalu 32 detik |
| Buka ASPM, Set Path, tautan Store | Port | Urutan pencarian sama; dibuka lewat Explorer (lihat gotchas) |
| Daftar proyek (saat ini, disematkan, arsip) | Disesuaikan | Tree native, bukan kartu. Kode asli 1.12.1 hanya menampilkan proyek folder ini; di sini semua tampil |
| Aksi per proyek | Disesuaikan | Toolbar untuk proyek terpilih, menu klik kanan, dan daftar aksi saat klik ganda |
| Log langsung | Disesuaikan | Tab Output "ASPM" (maks. 1 MiB, asli 200.000 karakter); tidak menyatu dengan tool window |
| Pertanyaan push / sync | Disesuaikan | Notifikasi bertombol, bukan dialog yang muncul sendiri; juga baris di atas daftar. Notifikasi tidak bisa ditutup dari plugin setelah dijawab di tempat lain; tombolnya lalu berkata sudah tidak ditunggu |
| Tombol "Open Page" untuk Enable API | Port | |
| Diff local / Google | Disesuaikan | Tab "ASPM Diff" + diff viewer IDE. Sisi local tidak bisa diedit di diff viewer |
| Merge, Stash, Pop, Drop, Discard, Abort Merge | Port | Syarat aktif tombol dan teks konfirmasi sama |
| Merge 3 arah (Resolve) | Tidak bisa | Tool merge IDE tidak terbuka untuk plugin. Gantinya: buka file bermarker, bandingkan tiap sisi, Use Local / Use Google |
| Banner konflik di editor | Disesuaikan | Code lens di atas marker pertama; tidak ada API banner. Hanya untuk JS, TS, JSON, HTML, dan teks polos |
| Jalankan fungsi: pilih fungsi, push dulu, reload | Disesuaikan | Dua daftar pilihan berurutan, bukan satu dialog dengan checkbox |
| Ikon gutter fungsi global | Port | Pemindai JS/TS sendiri, karena tidak ada PSI |
| Tambah / edit proyek | Disesuaikan | Form di tab "ASPM Edit", bukan dialog |
| Settings, .claspignore | Disesuaikan | Form; daftar jadi teks satu baris per entri |
| Menu Tools > ASPM | Disesuaikan | Langsung di menu Tools: submenu hanya berlaku di menu konteks |
| Simpan semua sebelum push / pull / diff | Disesuaikan | Perlu izin opsional `ide.commands`; tanpa itu pengguna diminta menyimpan dulu |
| Peringatan versi app / plugin | Port | Sekali per sesi, plus baris di daftar |
| Refresh VFS setelah pull | Tidak perlu | OpenIDEA memantau folder proyek sendiri |
