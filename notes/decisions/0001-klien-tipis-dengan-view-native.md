# 0001: Klien tipis dengan view native dan identitas `webstorm`

- Tanggal: 2026-12-21
- Status: Berlaku; bagian identitas digantikan oleh 0003, bagian tool window oleh 0005

## Konteks

Plugin WebStorm ASPM adalah klien tipis dari app ASPM. App hanya menerima klien tanpa header `Origin` dengan `X-ASPM-Client: webstorm`, dan memperingatkan pengguna kalau `X-ASPM-Client-Version` di bawah 1.9.0. App tidak boleh diubah untuk port ini.

## Keputusan

- Semua logika tetap di app; plugin menampilkan `state` dan mengirim perintah.
- Plugin memperkenalkan diri sebagai `webstorm` versi `1.12.1` (`PROTOCOL_VERSION`), yaitu versi plugin WebStorm yang protokolnya diikuti. Versi plugin ini sendiri (0.1.0) punya garis versi terpisah.
- UI memakai tree, form, daftar pilihan, notifikasi, diff viewer, dan Output bawaan IDE. Tidak ada web view.

## Alternatif yang ditolak

- Mengirim versi sendiri (0.1.0): app menganggapnya terlalu lama dan memunculkan peringatan.
- Identitas baru (`openidea`): ditolak app dengan 403 sampai app diubah.
- Web view atau dialog web: bentuknya bisa lebih mirip aslinya, tapi view native sudah cukup.

## Konsekuensi

- App menyebut plugin ini "WebStorm plugin" di pesannya.
- `PROTOCOL_VERSION` hanya boleh dinaikkan setelah perubahan versi itu diport.

## Dampak API / SemVer

Belum ada API publik. Id plugin `internal-tools.aspm` dan id perintahnya menjadi kontrak sejak 0.1.0.
