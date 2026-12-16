# RhythStats

English | [日本語](README.ja.md)

A rhythm game score viewer and stats tracker for Windows, macOS and Linux, built with Rust and GPUI.

## Supported Games

| Game | Data Source |
| --- | --- |
| **BMZ Player** | Play history, course records, best scores/lamps, and difficulty tables |
| **beatoraja / LR2oraja** | Score DB, logs, and difficulty table caches |
| **K-Shoot MANIA** | `.ksc` best scores, live result screen OCR, and OS/US v5 difficulty table |
| **osu! stable** | Local score/replay data |
| **DJMAX RESPECT V** | Foreground result screen & Steam screenshot OCR (Windows OCR or Tesseract) |
| **SOUND VOLTEX (PC / Konasute)** | Built-in screen capture (`sv6c.exe`) or `sdvx_helper` v2 DB, plus VOLFORCE |
| **Rizu** | `userdata\data.db` plays (including osu!mania / BMS / Quaver conversion & AutoMap) |
| **Etterna** | Local profile scores, rates, judgments, and chart cache |

## Features

- **Daily Summary & PNG Export**: Aggregates plays by JST day (with optional cross-midnight session grouping) and exports/copies summary images. Includes 7/30/365-day activity views and direct date entry.
- **History exploration**: Search titles and artists, filter mode/level/lamp and inclusive JST dates, sort records, jump to a page, or click a chart title to view its attempts. Narrow windows use compact cards.
- **Keyboard shortcuts**: Ctrl/Cmd+F searches, Ctrl/Cmd+1–5 switches pages, F5 refreshes, and Esc leaves text-entry mode. Click a field to type or paste; press Enter to finish. Tab/Shift+Tab move between text fields; arrow keys, selection and clipboard editing are supported. The platform IME bridge supports composition, pending OS verification. Screen-reader support and full button focus traversal remain unavailable.
- **Review notifications**: Game exit no longer steals focus by default. Enable automatic review in Settings → General to restore the previous behavior. Settings are grouped into General, Games, Input, Diagnostics and Streaming. First launch guides you through game paths, diagnostics and completion; skip if desired. The Streaming page edits common SDVX/oraja settings while preserving advanced rules. Credentials stay in environment variables; non-loopback viewing requires the existing token.
- **Play History & Difficulty Stats**: Tracks per-chart bests, average minimum miss rates, and clear lamp distributions (including BMS Satellite / Stella / NEW GENERATION and KSM OS/US v5 tables).
- **Keystroke & Playtime Tracking**: Estimates keystrokes and playtime from replays/logs, or measures live raw inputs from keyboards and controllers in the background.
- **Streaming & Integrations**: Generates OBS browser source HTML files, serves a local input overlay, switches OBS scenes, posts results to Discord, and hosts a LAN mobile view.
- **Localization & Themes**: Light/Dark themes and UI support for English, Japanese, Korean, Simplified Chinese, Cantonese (Hong Kong), and Swedish.

## Download & Setup

For Etterna profiles created outside Japan, enable the local-time option in Settings → Games → Etterna (equivalent to `"etterna_local_time": true` in `config.json`). This interprets offset-less Etterna timestamps in the host's local time zone (including DST); the default preserves the original JST interpretation. Daily summaries still use JST. Ambiguous/nonexistent local timestamps are left undated. Profiles are limited to 256 MiB before and after decompression.

### macOS and Linux

- On macOS, extract the `macOS-aarch64.app.zip` archive for Apple Silicon or `macOS-x86_64.app.zip` for Intel. Move `RhythStats.app` to Applications. The app is ad hoc signed and has no Apple notarization. Capture needs Screen Recording, Accessibility and Automation permissions. Live input needs Input Monitoring permission.
- On Linux x86_64, extract `linux-x86_64.tar.gz` and run `./RhythStats/rhythstats`. Install a Vulkan driver. If X11 displays a black window, update the driver. Rendering was verified with Mesa 25.0.7 on a virtual X11 display. Example dependencies for Ubuntu 24.04 follow.

```sh
sudo apt install libvulkan1 libx11-xcb1 libxkbcommon-x11-0 libwayland-client0 libfontconfig1 fonts-noto-core fonts-noto-cjk curl xdg-utils xclip wl-clipboard xdotool imagemagick tesseract-ocr tesseract-ocr-jpn python3-tk libxfixes3
```

Use an X11 session for foreground capture, global F6 and the floating selection panel. Native Wayland limits these features. Live input requires read access to the relevant `/dev/input/event*` devices. Relearn bindings when switching platforms or if device IDs change.

Both platforms receive the standard edition only. Game and external helper compatibility depends on their own platform support. Existing `sdvx_helper.db` files can be imported directly. Launching an external Windows helper requires Wine. OCR uses Tesseract with English data and optional Japanese data for KSM titles. Legacy log import uses Python 3 and the selection panel uses Python 3 with Tk. Install these separately on macOS. For selection events, the player or a bridge must connect to `oraja_helper.sock` in the system temporary directory and send the existing JSON messages one per line. Set `RHYTHSTATS_ORAJA_SOCKET` to override the path. Windows named-pipe clients cannot connect directly.

Data is stored in `~/Library/Application Support/RhythStats` on macOS and `$XDG_DATA_HOME/RhythStats` (default `~/.local/share/RhythStats`) on Linux. Override with `RHYTHSTATS_DATA_DIR`. Select game folders in Settings if auto-detection misses them.

### Windows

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

Non-loopback mobile binds require the environment variable `RHYTHSTATS_MOBILE_TOKEN` (at least 16 bytes). Log in as `rhythstats` using that token as the password. Loopback binds can run without a token. HTTP Basic authentication is not encrypted; only use this viewer on a trusted private network, or behind a trusted HTTPS reverse proxy. Do not expose it to the public internet.

Errors are logged to `sdvx-stream-error.txt` in the data folder.

DJMAX live captures and screenshots are retained as separate raw observations in the local database. History and statistics pair matching observations one-to-one within 30 seconds. This is a heuristic, not a guaranteed play identity; unmatched observations remain visible. KSM can recognize a changed score on the same chart after two consistent OCR readings.

Only one RhythStats process may use a given data directory at a time. For independent instances, assign distinct `RHYTHSTATS_DATA_DIR` values.

## Build

Use stable Rust. Windows requires Visual Studio C++ Build Tools (MSVC) and the Windows SDK. macOS requires Xcode and its command-line tools. See the [Release workflow](.github/workflows/release.yml) for Linux development packages. Manual runs test the distributions. Only a push of a matching `vX.Y.Z` tag creates a draft release containing all five archives.

```powershell
cargo build --locked --release
cargo test --locked
cargo run --locked -- --check-imports
```

If using a local `.toolchain\stable-x86_64-pc-windows-msvc\` setup, replace `cargo` with `.\cargo-local.cmd`.

## License

- RhythStats original source code: [Apache License 2.0](LICENSE)
- Third-party dependencies & bundled data notices: [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) and [data/sdvx/README.md](data/sdvx/README.md)
