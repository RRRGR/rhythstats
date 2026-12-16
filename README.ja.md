# RhythStats

[English](README.md) | 日本語

Rust と GPUI で作られた Windows・macOS・Linux 用の音楽ゲーム記録ビューア・集計ツールです。

## 対応ゲーム

| ゲーム | 読み取り内容 |
| --- | --- |
| **BMZ Player** | プレー履歴、コース記録、ベストスコア・ランプ、難易度表 |
| **beatoraja / LR2oraja** | スコア DB、ログ、難易度表キャッシュ |
| **K-Shoot MANIA** | `.ksc` のベストスコア、リザルト画面 OCR、OS/US v5 難易度表 |
| **osu! stable** | ローカルのスコア・リプレイデータ |
| **DJMAX RESPECT V** | フォアグラウンドの結果画面・Steam スクリーンショットの OCR（Windows 標準 OCR または Tesseract） |
| **コナステ版 SOUND VOLTEX** | 画面認識（`sv6c.exe`）または `sdvx_helper` v2 の DB、VOLFORCE 集計 |
| **Rizu** | `userdata\data.db` のプレー記録（osu!mania / BMS / Quaver 換算・AutoMap 対応） |
| **Etterna** | ローカルプロフィールのスコア、レート、判定、譜面キャッシュ |

## 主な機能

- **日次振り返り・画像出力**: 日本時間の日別集計（日またぎセッションの結合にも対応）と、PNG 保存・クリップボードコピーに対応しています。直近 7/30/365 日の活動と日付の直接指定も利用できます。
- **履歴探索**: 曲名・アーティスト検索、モード・難易度・ランプ・JST 日付範囲の絞り込み、並べ替え、ページ番号指定に対応。曲名をクリックすると譜面別のプレー履歴が開きます。狭い画面ではコンパクト表示になります。
- **ショートカット**: Ctrl/Cmd+F で検索、Ctrl/Cmd+1〜5 で画面切替、F5 で再読み込み、Esc で入力モードを終了します。入力欄をクリックして文字入力または貼り付け、Enter で確定してください。Tab/Shift+Tab で入力欄を移動でき、矢印キー・選択・クリップボード操作に対応します。IME はプラットフォーム連携を導入しましたが実機検証は未実施です。全ボタンのフォーカス移動・スクリーンリーダーは未対応です。
- **振り返り通知**: ゲーム終了時は既定で画面を切り替えず通知します。従来の動作は設定 → 一般から有効にできます。設定を一般・ゲーム管理・入力計測・システム診断・配信に分類しています。初回はゲーム設定・診断・完了の順に進み、後で設定することもできます。配信ページでは SDVX/oraja の基本設定を変更し、詳細なルールを保持します。認証情報は環境変数で指定し、LAN 公開には従来どおりトークンが必要です。
- **プレー履歴・難易度別統計**: 譜面ごとのベストスコア、最小ミス率の平均、ランプ分布を表示します（BMS の Satellite / Stella / NEW GENERATION や KSM の OS/US v5 難易度表に対応）。
- **打鍵数・演奏時間の計測**: 履歴・リプレイからの推定に加え、キーボードや コントローラーの実測入力（RAW）をバックグラウンドで記録します。
- **配信・外部連携**: OBS 用のローカル HTML、打鍵数・入力モニター用ブラウザソース、OBS シーン切り替え、Discord 投稿、スマホ向け LAN 閲覧サーバーを利用できます。
- **多言語・テーマ**: ライト／ダークテーマと、日本語・英語・韓国語・簡体字中国語・広東語（香港）・スウェーデン語に対応しています。

## ダウンロードとセットアップ

日本国外で作成された Etterna プロフィールは、設定 → ゲーム管理 → Etterna でローカル時刻の読み込みを有効にしてください（`config.json` の `"etterna_local_time": true` に相当）。日時をホストのローカルタイムゾーン（夏時間を含む）で解釈します。既定値は従来どおり JST で、日次集計も JST のままです。曖昧または存在しないローカル日時は日付不明として扱います。プロフィールは圧縮前後とも 256 MiB までです。

### macOS・Linux

- macOS は Apple Silicon 用の `macOS-aarch64.app.zip` または Intel 用の `macOS-x86_64.app.zip` を展開し、`RhythStats.app` を「アプリケーション」に移します。アドホック署名で、Apple の公証は受けていません。画面取得には画面収録・アクセシビリティ・オートメーション、打鍵計測には入力監視の許可が必要です。
- Linux x86_64 は `linux-x86_64.tar.gz` を展開して `./RhythStats/rhythstats` を実行します。Vulkan 対応ドライバーが必要です。X11 でウィンドウが黒い場合はドライバーを更新してください。仮想 X11 環境では Mesa 25.0.7 で表示を確認しています。Ubuntu 24.04 での依存パッケージ例を以下に示します。

```sh
sudo apt install libvulkan1 libx11-xcb1 libxkbcommon-x11-0 libwayland-client0 libfontconfig1 fonts-noto-core fonts-noto-cjk curl xdg-utils xclip wl-clipboard xdotool imagemagick tesseract-ocr tesseract-ocr-jpn python3-tk libxfixes3
```

Linux の画面取得と F6 は X11 用です。Wayland では画面取得・グローバルキー・最前面パネルに制約があります。打鍵計測には対象の `/dev/input/event*` の読み取り権限が必要です。OS や接続機器が変わった場合は入力を再登録してください。

両 OS とも通常版のみです。ゲーム本体や外部ツールの各 OS での動作は保証されません。既存の `sdvx_helper.db` は直接読み込めます。外部の Windows 版ヘルパーを起動する場合は Wine が必要です。OCR は Tesseract（英語、KSM の日本語曲名には追加で日本語データ）、旧ログの読み込みは Python 3、選曲パネルは Python 3 と Tk を使用します。macOS ではこれらを別途インストールしてください。選曲連携ではプレイヤーまたはブリッジから一時ディレクトリの `oraja_helper.sock` に従来の JSON を 1 行ずつ送信します。ソケットの場所は `RHYTHSTATS_ORAJA_SOCKET` で変更できます。Windows の名前付きパイプとは直接接続できません。

保存先は macOS では `~/Library/Application Support/RhythStats`、Linux では `$XDG_DATA_HOME/RhythStats`（既定は `~/.local/share/RhythStats`）です。`RHYTHSTATS_DATA_DIR` で変更できます。ゲームが自動検出されない場合は「設定」でフォルダーを指定してください。

### Windows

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

### beatoraja・BMZ Player（oraja_helper）

内蔵 Rust 版で **選曲時に osu!mania 7K・Walkure を表示** をオンにすると、対応プレイヤーから選曲イベントを受けたときにメイン画面の右上にクリック透過のパネルが出ます。初期設定はオフです。ウィンドウまたはボーダーレス表示を推奨します。プレー開始・リザルトで非表示になります。

osu!mania 7K は SP の譜面ファイルから皿を除外し、元の鍵盤配置を等速、OD 8 で dan-calc に渡した目安です（例 5th Low、Gamma Mid）。LN 主体の判定には LN が付きます。Walkure は元の BMS 譜面に対する EASY・NORMAL・HARD・FC の推定★です。未収録、ファイル不明、分岐を含む BMS など、取得できない項目は「—」になります。画像認識だけでは選曲譜面を特定できません。

Type は dan-calc が選んだ譜面傾向、Pattern はその傾向に付く詳細な配置、MSD は譜面の Overall MSD を表します。判定できない項目は「—」と表示します。

設定の **beatoraja / LR2oraja → oraja_helper 連携** で使用するモードを選びます。初期設定は無効です。

- **beatoraja / LR2oraja** または **BMZ Player** を選ぶと内蔵 Rust 版が起動します。BMZ は `bmz-player.exe` があるフォルダー、または `library.db` があるデータフォルダーを指定します。起動時と BMZ 選択時に `config.toml` の `active_profile` を読み込みます。プロフィールは手動でも選択できます。判定から空 POOR を除いてノーツ数を集計し、日本時間の日・月ごとに表示します。欠損した判定は「—」で表示します。
- **OBS 出力フォルダーを開く** から OBS のローカルブラウザソースを選べます。プレーログは `today_result.html`、成果は `receipt.html`、統計は `info_grid.html`、統合表示は `whole_layout.html` です。`share.html` から日次・月次の共有文を開けます。beatoraja・BMZ Player の発狂 BMS リコメンドは `walkure_recommendations.html` に出力します。
- 対応プレイヤーから名前付きパイプでイベントを受けると、現在曲・曲別履歴・SP/DP の配置を更新します。OBS のシーン・ソース制御を使う場合は、雛形をデータフォルダーに `oraja-stream.json` として保存してください。既存の `monitor_source_name`・`recognition_settings` で画面の画像認識も設定できます。OBS WebSocket v5 のパスワードは `RHYTHSTATS_OBS_PASSWORD` で指定します。`enable_autotweet` を有効にすると、終了時にその日の共有文をブラウザーで開きます。[設定例](data/oraja-stream.example.json)
- **oraja_helper** を選ぶとオリジナル版をそのまま使用できます。公式配布版の `oraja_helper.exe` またはソース版の `oraja_helper.pyw` があるフォルダーを指定し、**oraja_helper を起動** を押してください。ソース版では事前に依存パッケージを導入してください。フォルダー内の `.venv` または Windows の Python ランチャーを使用します。[オリジナル版](https://github.com/dj-kata/oraja_helper)
- 既存の `playlog.orh` を内蔵版で使う場合は、対象プロフィールを選んで **このプロフィールに playlog.orh を取り込む** を押し、履歴のあるフォルダーを選びます。旧履歴にはプロフィール識別子がないため、選択したプロフィールの履歴を指定してください。この読み込みには Python 3 が必要です。

### コナステ版 SOUND VOLTEX（画面認識モード）

データフォルダー内の `sdvx-stream.json` で設定します（雛形: [data/sdvx-stream.example.json](data/sdvx-stream.example.json)）。

| 設定キー / 環境変数 | 用途 |
| --- | --- |
| `overlay` | `sdvx-overlay.html`、`sdvx-nowplaying.html`、`sdvx-history.html`、`sdvx-today.html`、`sdvx-volforce.html` を出力 |
| `obs_address` / `scenes` | OBS WebSocket でシーンやソース表示を自動切り替え（パスワードは環境変数 `RHYTHSTATS_OBS_PASSWORD`） |
| `discord` / `discord_rules` | Discord Webhook へリザルト画像を投稿（既定の送信先は環境変数 `RHYTHSTATS_DISCORD_WEBHOOK`。レベル・ランプ・スコア条件の指定可） |
| `mobile_bind` | 同一 LAN 内のスマホからベスト・履歴・VOLFORCE・画像を閲覧できるサーバーを起動（例: `"0.0.0.0:8765"`） |

ループバック以外への公開には環境変数 `RHYTHSTATS_MOBILE_TOKEN`（16 バイト以上）が必要です。ユーザー名 `rhythstats`、パスワードにトークンを入力します。HTTP Basic 認証は暗号化されないため、信頼できる LAN 内でのみ利用するか、HTTPS リバースプロキシを経由してください。インターネットへの直接公開は避けてください。

エラー発生時はデータフォルダーの `sdvx-stream-error.txt` に記録されます。

DJMAX のライブ取得とスクリーンショットは別々の観測記録としてローカル DB に保持します。履歴・統計の表示時に 30 秒以内の一致する観測を一対一で照合します。完全なプレー ID ではないため、未照合の観測は表示に残します。KSM では同一譜面でもスコアの変化を 2 回連続で認識した場合に新規結果として扱います。

同一データフォルダーを使う RhythStats は同時に 1 プロセスだけ起動できます。複数起動する場合はそれぞれ異なる `RHYTHSTATS_DATA_DIR` を設定してください。

## ビルド

Rust stable を使用します。Windows では Visual Studio C++ ビルドツール（MSVC）と Windows SDK、macOS では Xcode とコマンドラインツールが必要です。Linux の開発用パッケージは [Release ワークフロー](.github/workflows/release.yml) を参照してください。手動実行では配布物を検証し、タグ `vX.Y.Z` の push 時にのみ 5 ファイルをまとめて下書きリリースに添付します。

```powershell
cargo build --locked --release
cargo test --locked
cargo run --locked -- --check-imports
```

`.toolchain\stable-x86_64-pc-windows-msvc\` にローカルツールチェーンを配置している場合は、`cargo` を `.\cargo-local.cmd` に置き換えて実行してください。

## ライセンス

- RhythStats 本体コード: [Apache License 2.0](LICENSE)
- サードパーティ依存関係・同梱データの出典: [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md)、[data/sdvx/README.md](data/sdvx/README.md)
