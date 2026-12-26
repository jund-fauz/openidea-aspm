# 0007: Bandingkan versi library lewat satu dialog, dari repo mana pun

- Tanggal: 2026-12-26
- Status: Berlaku

## Konteks

Pengguna minta diff antara dua versi library Apps Script, dan bertanya lebih baik diakses dari repo library atau dari proyek yang memanggilnya. Pertanyaannya beda di tiap tempat:

- Di proyek pemanggil: "apa yang berubah kalau versinya dinaikkan?" Ini yang paling sering; proyek pengguna memakai MASTER di v38 sampai v60.
- Di repo library: "apa yang berubah sejak versi terakhir?"

## Keputusan

- Satu dialog, Compare Library Versions, untuk keduanya. Pilihannya: tiap library di `appsscript.json`, lalu proyek itu sendiri.
- Pasangan awal mengikuti pertanyaannya dan langsung dibandingkan:
  - library lama: versi yang dipakai → versi terbaru;
  - library sudah terbaru: versi sebelumnya → versi yang dipakai;
  - library mode development, atau proyek sendiri: versi terbaru → kode terakhir (HEAD).
- Setelah itu hanya Compare yang mengunduh. Mengganti pilihan mengosongkan daftar, supaya file dari pasangan lama tidak terbaca sebagai pasangan baru.
- Gagal atau belum ada versi: Try Again dan Open in Apps Script.
- ASPM yang mengambil kodenya (perintah `script_versions` dan `compare_versions`, fitur `version_diff`). Library tidak perlu ada di list ASPM; cukup punya akses lihat.

## Alternatif yang ditolak

- Hanya di repo library: harus pindah proyek dulu, dan versi yang dipakai harus diingat.
- Menjalankan clasp dari plugin: melanggar 0001 (klien tipis) dan butuh izin baru.
- Membandingkan otomatis setiap pilihan berubah: satu perbandingan mengunduh dua kali, sekitar 10 detik.

## Konsekuensi

- Butuh ASPM 2.19.0 (Store 2.8.0). Di versi lama tombolnya mati dan menyebut versi yang dibutuhkan.
- Tidak ada di plugin WebStorm, jadi `WEBSTORM_VERSION` tetap.

## Dampak API / SemVer

MINOR (0.7.0). Perintah baru `compare-versions`; tidak ada izin baru.
