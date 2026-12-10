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

### beatoraja and BMZ Player (oraja_helper)

In either Rust mode, enable **Show osu!mania 7K and Walkure on song select** (off by default). Players that send selection hashes over the helper pipe trigger a click-through panel at the top right of the primary display. Use windowed or borderless mode. The panel hides on play and result events. Scene recognition alone cannot identify the chart.

The osu!mania estimate uses dan-calc on the original seven keys at 1× and OD 8, omitting scratches. Examples include 5th Low and Gamma Mid. LN ratings carry an LN prefix. Walkure shows EASY, NORMAL, HARD and FC ratings for the original BMS chart. Missing ratings, unavailable files and unsupported charts such as conditional BMS branches show a dash.

Type shows the chart skill categories selected by dan-calc, Pattern shows its more specific pattern tags, and MSD shows the chart's Overall MSD. Unavailable values show a dash.

In Settings, open **beatoraja / LR2oraja → oraja_helper integration**. Choose a player to enable the built-in Rust helper and select its game folder and profile. The helper counts played notes from judgments, excludes empty POORs and groups results by date in Japan. Missing judgment totals display as a dash.

Use **Open OBS output folder** to find the local browser sources in the data directory's `oraja` folder. Use `today_result.html` for the play log, `receipt.html` for improvements, `info_grid.html` for statistics and `whole_layout.html` for a combined view. Compatible player pipe events also drive the current chart, chart history and SP/DP lane layouts. Open `share.html` for daily and monthly share text or `walkure_recommendations.html` for beatoraja and BMZ recommendations. Select the folder containing `bmz-player.exe` or the data directory containing `library.db`. The app reads `active_profile` from BMZ’s `config.toml` at startup and when selecting BMZ. You can also choose a profile manually.

For scene switching and source visibility, copy the example to `oraja-stream.json` in the data directory. Existing `monitor_source_name` and `recognition_settings` entries enable screenshot recognition. Set the OBS WebSocket v5 password through `RHYTHSTATS_OBS_PASSWORD`. Enable `enable_autotweet` to open the daily share draft in the browser on exit. [Example configuration](data/oraja-stream.example.json)

To use the original Python application, choose **oraja_helper**, select its folder and click **Launch oraja_helper**. RhythStats starts the official executable or `oraja_helper.pyw` in that folder. Source installations require upstream's Python dependencies in the local `.venv` or the Windows Python launcher's environment. [Original project and releases](https://github.com/dj-kata/oraja_helper)

To import a previous `playlog.orh` into native reports, select the destination profile and click **Import playlog.orh into this profile**. Choose the original helper folder for that profile. The legacy file has no profile identifier. This import requires Python 3.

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
