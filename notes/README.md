# Catatan plugin ASPM (OpenIDEA)

- `parity.md`: tabel fitur plugin WebStorm 1.12.1 dan statusnya di sini.
- `gotchas.md`: jebakan khusus repo ini.

## Keputusan

| No | Judul | Status |
| --- | --- | --- |
| [0001](decisions/0001-klien-tipis-dengan-view-native.md) | Klien tipis dengan view native dan identitas `webstorm` | Berlaku; identitas digantikan oleh 0003, tool window oleh 0005 |
| [0002](decisions/0002-kirim-perintah-lewat-powershell.md) | Perintah dikirim lewat PowerShell | Digantikan oleh 0003 |
| [0003](decisions/0003-perintah-lewat-websocket.md) | Perintah langsung lewat WebSocket, identitas `openidea` | Berlaku |
| [0004](decisions/0004-id-publisher-jund-fauz.md) | ID plugin memakai publisher `jund-fauz` | Berlaku |
| [0005](decisions/0005-tool-window-halaman-web.md) | Tool window memakai halaman web | Berlaku; bagian Diff dan form digantikan oleh 0006 |
| [0006](decisions/0006-dialog-halaman-web.md) | Semua dialog WebStorm menjadi dialog IDE berisi halaman web | Berlaku |
| [0007](decisions/0007-bandingkan-versi-library.md) | Bandingkan versi library lewat satu dialog, dari repo mana pun | Berlaku |

## Jurnal

- [2026-12-26](journal/2026-12-26.md): bandingkan versi library, 0.7.0
- [2026-12-24](journal/2026-12-24.md): entri aktif didahulukan bila satu folder terdaftar dua kali, 0.6.1; list Diff dikosongkan selama membandingkan ulang, 0.6.2
- [2026-12-23](journal/2026-12-23.md): ikon polos, 0.4.0; tool window seperti WebStorm, 0.5.0; semua dialog dan log per proyek, 0.6.0
- [2026-12-22](journal/2026-12-22.md): ID baru, repo publik, 0.3.0
- [2026-12-21](journal/2026-12-21.md): port pertama, versi 0.1.0, lalu 0.2.0
