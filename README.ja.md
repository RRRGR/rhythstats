# RhythStats

[English](README.md) | 日本語

Rust と GPUI で作られた Windows 用の音楽ゲーム記録ビューア・集計ツールです。

## 対応ゲーム

| ゲーム | 読み取り内容 |
| --- | --- |
| **BMZ Player** | プレー履歴、コース記録、ベストスコア・ランプ、難易度表 |
| **beatoraja / LR2oraja** | スコア DB、ログ、難易度表キャッシュ |
| **K-Shoot MANIA** | `.ksc` のベストスコア、リザルト画面 OCR、OS/US v5 難易度表 |
| **osu! stable** | ローカルのスコア・リプレイデータ |
| **DJMAX RESPECT V** | フォアグラウンドの結果画面・Steam スクリーンショットの OCR（Windows 標準 OCR） |
| **コナステ版 SOUND VOLTEX** | 画面認識（`sv6c.exe`）または `sdvx_helper` v2 の DB、VOLFORCE 集計 |
| **Rizu** | `userdata\data.db` のプレー記録（osu!mania / BMS / Quaver 換算・AutoMap 対応） |
| **Etterna** | ローカルプロフィールのスコア、レート、判定、譜面キャッシュ |

## 主な機能

- **日次振り返り・画像出力**: 日本時間の日別集計（日またぎセッションの結合にも対応）と、PNG 保存・クリップボードコピーに対応しています。
- **プレー履歴・難易度別統計**: 譜面ごとのベストスコア、最小ミス率の平均、ランプ分布を表示します（BMS の Satellite / Stella / NEW GENERATION や KSM の OS/US v5 難易度表に対応）。
- **打鍵数・演奏時間の計測**: 履歴・リプレイからの推定に加え、キーボードや WinMM コントローラーの実測入力（RAW）をバックグラウンドで記録します。
- **配信・外部連携**: OBS 用のローカル HTML、打鍵数・入力モニター用ブラウザソース、OBS シーン切り替え、Discord 投稿、スマホ向け LAN 閲覧サーバーを利用できます。
- **多言語・テーマ**: ライト／ダークテーマと、日本語・英語・韓国語・簡体字中国語・広東語（香港）・スウェーデン語に対応しています。

## ダウンロードとセットアップ

Releases から 64 ビット Windows 版（Windows 10 1903 以降 / Windows 11）をダウンロードし、書き込み可能なフォルダーに展開して `rhythstats.exe` を起動します。

- `RhythStats-vX.Y.Z.zip` — 通常版（内蔵の SDVX 画面認識、または既存の `sdvx_helper` を使用）
- `RhythStats-vX.Y.Z-with-sdvx_helper.zip` — 公式 Windows 版 `sdvx_helper` 同梱版

初回起動時にインストール済みのゲームを自動検出し、未検出のゲームがある場合は「設定」画面が開きます。設定と記録データは `%LOCALAPPDATA%\RhythStats` に保存されます（環境変数 `RHYTHSTATS_DATA_DIR` で変更可能）。

## 配信・外部連携

### OBS オーバーレイ

- **ゲーム別オーバーレイ**: 設定で対象ゲームを選ぶと、データフォルダーに `game-overlay.html`、`game-nowplaying.html`、`game-history.html`、`game-today.html` が出力されます。OBS のブラウザソースでローカルファイルとして指定してください。
- **入力オーバーレイ**: 設定で有効化すると `http://127.0.0.1:39587` で配信されます。
  - `/counts` — 今日・累計の打鍵数
  - `/iidx` — 7鍵、ターンテーブル、START と合計
  - `/sdvx` — BT、FX、左右 VOL、START と合計

### コナステ版 SOUND VOLTEX（画面認識モード）

データフォルダー内の `sdvx-stream.json` で設定します（雛形: [data/sdvx-stream.example.json](data/sdvx-stream.example.json)）。

| 設定キー / 環境変数 | 用途 |
| --- | --- |
| `overlay` | `sdvx-overlay.html`、`sdvx-nowplaying.html`、`sdvx-history.html`、`sdvx-today.html`、`sdvx-volforce.html` を出力 |
| `obs_address` / `scenes` | OBS WebSocket でシーンやソース表示を自動切り替え（パスワードは環境変数 `RHYTHSTATS_OBS_PASSWORD`） |
| `discord` / `discord_rules` | Discord Webhook へリザルト画像を投稿（既定の送信先は環境変数 `RHYTHSTATS_DISCORD_WEBHOOK`。レベル・ランプ・スコア条件の指定可） |
| `mobile_bind` | 同一 LAN 内のスマホからベスト・履歴・VOLFORCE・画像を閲覧できるサーバーを起動（例: `"0.0.0.0:8765"`） |

エラー発生時はデータフォルダーの `sdvx-stream-error.txt` に記録されます。

## ビルド

Windows（MSVC）、Rust stable、Visual Studio C++ ビルドツール、Windows SDK が必要です。

```powershell
cargo build --locked --release
cargo test --locked
cargo run --locked -- --check-imports
```

`.toolchain\stable-x86_64-pc-windows-msvc\` にローカルツールチェーンを配置している場合は、`cargo` を `.\cargo-local.cmd` に置き換えて実行してください。

## ライセンス

- RhythStats 本体コード: [Apache License 2.0](LICENSE)
- サードパーティ依存関係・同梱データの出典: [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md)、[data/sdvx/README.md](data/sdvx/README.md)
