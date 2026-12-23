# 0005: Tool window memakai halaman web

- Tanggal: 2026-12-23
- Status: Berlaku; menggantikan bagian tool window dari 0001. Bagian "Diff dan form" digantikan oleh 0006

## Konteks

Pengguna minta tampilan dan perilaku tool window sama dengan plugin WebStorm privat terbaru (1.14.0): status, tiga tombol, kartu proyek folder ini, dan log di bawahnya. Tree dan toolbar native tidak bisa menyusun itu.

## Keputusan

- View `projects` memakai `web = "web/index.html"`. Isi halaman (teks, tombol, aktif/tidak) dihitung di Rust (`Main::page`) dan dites; `web/app.js` hanya menggambar dan mengirim klik.
- Hanya proyek folder ini yang tampil, seperti di WebStorm.
- Bentuk tombol (pil, huruf besar) mengikuti screenshot pengguna. Warnanya dari tema OpenIDEA.
- Diff dan form tetap view native.

## Alternatif yang ditolak

- `Body::Html`: frame dimuat ulang setiap render, sehingga posisi log dan pembatas hilang.
- Warna biru muda tetap seperti di screenshot: itu warna tema Material di WebStorm, dan rusak di tema gelap.

## Konsekuensi

- Proyek lain (disematkan, arsip) tidak lagi terlihat dari jendela ini; buka foldernya atau app ASPM.
- Log tidak lagi masuk ke Output.

## Dampak API / SemVer

MINOR (0.5.0). Id perintah tidak berubah; menu klik kanan di daftar proyek dihapus.
