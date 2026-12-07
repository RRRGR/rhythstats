# RhythStats

English | [日本語](README.ja.md)

A Windows rhythm game score viewer and stats tracker built with Rust and GPUI.

## Supported Games

| Game | Data Source |
| --- | --- |
| **BMZ Player** | Play history, course records, best scores/lamps, and difficulty tables |
| **beatoraja / LR2oraja** | Score DB, logs, and difficulty table caches |
| **K-Shoot MANIA** | `.ksc` best scores, live result screen OCR, and OS/US v5 difficulty table |
| **osu! stable** | Local score/replay data |
| **DJMAX RESPECT V** | Foreground result screen & Steam screenshot OCR (Windows OCR) |
| **SOUND VOLTEX (PC / Konasute)** | Built-in screen capture (`sv6c.exe`) or `sdvx_helper` v2 DB, plus VOLFORCE |
| **Rizu** | `userdata\data.db` plays (including osu!mania / BMS / Quaver conversion & AutoMap) |
| **Etterna** | Local profile scores, rates, judgments, and chart cache |

## Features

- **Daily Summary & PNG Export**: Aggregates plays by JST day (with optional cross-midnight session grouping) and exports/copies summary images.
- **Play History & Difficulty Stats**: Tracks per-chart bests, average minimum miss rates, and clear lamp distributions (including BMS Satellite / Stella / NEW GENERATION and KSM OS/US v5 tables).
- **Keystroke & Playtime Tracking**: Estimates keystrokes and playtime from replays/logs, or measures live raw inputs from keyboards and WinMM controllers in the background.
- **Streaming & Integrations**: Generates OBS browser source HTML files, serves a local input overlay, switches OBS scenes, posts results to Discord, and hosts a LAN mobile view.
- **Localization & Themes**: Light/Dark themes and UI support for English, Japanese, Korean, Simplified Chinese, Cantonese (Hong Kong), and Swedish.

## Download & Setup

Download one of the 64-bit Windows archives (Windows 10 1903+ or Windows 11) from Releases and extract it to a writable folder:

- `RhythStats-vX.Y.Z.zip` — Standard build (uses built-in SDVX screen capture or an existing `sdvx_helper` installation).
- `RhythStats-vX.Y.Z-with-sdvx_helper.zip` — Bundles the official Windows `sdvx_helper`.

Run `rhythstats.exe`. On first launch, RhythStats auto-detects installed games and opens **Settings** if any paths need to be configured manually. Settings and imported records are stored in `%LOCALAPPDATA%\RhythStats` (override with `RHYTHSTATS_DATA_DIR`).

## Streaming & Integrations

### OBS Overlays

- **Game Overlays**: Enable target games in Settings to generate `game-overlay.html`, `game-nowplaying.html`, `game-history.html`, and `game-today.html` in the data folder. Add them as local files in OBS Browser Source.
- **Input Overlay**: Enable the local browser source in Settings (`http://127.0.0.1:39587`):
  - `/counts` — Today's and lifetime keystrokes
  - `/iidx` — 7-key + turntable + START + total
  - `/sdvx` — BT + FX + VOL-L/R + START + total

### SOUND VOLTEX (Screen Capture Mode)

Edit `sdvx-stream.json` in the data folder (see [data/sdvx-stream.example.json](data/sdvx-stream.example.json)):

| Key / Env Var | Purpose |
| --- | --- |
| `overlay` | Generates `sdvx-overlay.html`, `sdvx-nowplaying.html`, `sdvx-history.html`, `sdvx-today.html`, and `sdvx-volforce.html` |
| `obs_address` / `scenes` | Switches OBS scenes and source visibility via OBS WebSocket (set password in `RHYTHSTATS_OBS_PASSWORD`) |
| `discord` / `discord_rules` | Posts result screenshots to Discord Webhooks (default URL in `RHYTHSTATS_DISCORD_WEBHOOK`; supports level/lamp/score filters) |
| `mobile_bind` | Hosts a LAN web viewer for bests, history, VOLFORCE, and screenshots (e.g. `"0.0.0.0:8765"`) |

Errors are logged to `sdvx-stream-error.txt` in the data folder.

## Build

Requires Windows (MSVC), Rust stable, Visual Studio C++ Build Tools, and the Windows SDK.

```powershell
cargo build --locked --release
cargo test --locked
cargo run --locked -- --check-imports
```

If using a local `.toolchain\stable-x86_64-pc-windows-msvc\` setup, replace `cargo` with `.\cargo-local.cmd`.

## License

- RhythStats original source code: [Apache License 2.0](LICENSE)
- Third-party dependencies & bundled data notices: [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) and [data/sdvx/README.md](data/sdvx/README.md)
