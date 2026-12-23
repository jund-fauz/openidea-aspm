# 0006: Semua dialog WebStorm menjadi dialog IDE berisi halaman web

- Tanggal: 2026-12-23
- Status: Berlaku; menggantikan "Diff dan form tetap view native" dari 0005

## Konteks

Pengguna minta semua dialog plugin WebStorm ada 1-on-1, dan dialog muncul sendiri saat ada konflik. Pertanyaan ASPM sebelumnya hanya notifikasi; Diff dan form berupa tab.

## Keputusan

- Tiap dialog dideklarasikan di `[[contributes.dialogs]]`. Semuanya memakai satu halaman (`web/dialog.html`), yang menggambar isi dari Rust (`Main::content`). Validasi dan perintah ada di Rust dan dites.
- Diff `modeless`; yang lain modal, seperti di WebStorm.
- Judul dialog statis, jadi judul per proyek ditulis di dalam halaman.
- Merge 3 arah dihitung di Rust (`src/merge.rs`, crate `similar`), hasilnya ditulis lewat `project.write`.
- Setiap jendela memperbarui dirinya sendiri saat event `websocket-ready` (`Main::update_window`), termasuk membuka pertanyaan proyeknya.
- Log dipisah per proyek di plugin, dari nama proyek di teks log.

## Alternatif yang ditolak

- Label proyek di pesan log dari app ASPM: lebih pasti, tapi butuh rilis app baru dan tidak berlaku untuk versi yang sudah terpasang. Kalau dua proyek bekerja bersamaan, baris tanpa nama ikut proyek yang terakhir mulai.
- Notifikasi sebagai cadangan: dobel dengan dialog.

## Konsekuensi

- Izin wajib baru: `project.write`.
- Merge hanya bisa disimpan untuk file di dalam folder jendela itu.

## Dampak API / SemVer

MINOR (0.6.0). Perintah tersembunyi `answer-push`, `answer-sync`, `prompt-url` dihapus; `resolve` dan `abort-merge` ditambah.
