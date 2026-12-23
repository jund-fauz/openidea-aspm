# Paritas dengan plugin WebStorm ASPM 1.14.0

"Port" = perilaku sama. "Disesuaikan" = ada, bentuknya beda. "Tidak bisa" = API OpenIDEA 1.25 tidak menyediakannya.

| Fitur asli | Status | Catatan |
| --- | --- | --- |
| Koneksi, sambung ulang otomatis, status | Port | Sambung ulang 2, 4, 8, 16, lalu 32 detik |
| Buka ASPM, Set Path, tautan Store | Port | Urutan pencarian sama; dibuka lewat Explorer (lihat gotchas) |
| Daftar proyek (saat ini, disematkan, arsip) | Port | Sejak 0.5.0: hanya proyek folder ini, sebagai kartu bertombol, seperti aslinya (keputusan 0005) |
| Aksi per proyek | Port | Tombol di kartu, sejak 0.5.0 |
| Log langsung | Port | Di bawah kartu, maks. 200.000 byte. Clear hanya mengosongkan tampilan di jendela itu dan log yang tersimpan; jendela lain menyusul saat dimuat ulang |
| Pertanyaan push / sync | Disesuaikan | Notifikasi bertombol, bukan dialog yang muncul sendiri; juga baris di atas daftar. Notifikasi tidak bisa ditutup dari plugin setelah dijawab di tempat lain; tombolnya lalu berkata sudah tidak ditunggu |
| Diff `appsscript.json` di pertanyaan push / sync (1.13.0) | Disesuaikan | "Show Diff" membuka diff viewer; sisi local diedit lewat "Edit the local appsscript.json", bukan di diff. Notifikasi maksimal 3 tombol, jadi Skip Push / Cancel ada di Answer Prompt |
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
