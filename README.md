# RhythStats

Rust と GPUI で作った Windows 用の音楽ゲーム記録ビューアです。

## 使い方

1. `rhythstats.exe` を起動します。指定のゲームフォルダーは入力済みです。取り込み件数やエラーは「設定」で確認できます。
2. RhythStats を起動したままゲームをプレーします。ゲームを閉じると自動で再読み込みし、日本時間の当日分を「日次振り返り」に表示します。同じ日に再度プレーすると、同じ日付に反映されます。
3. 「日次振り返り」の「画像を保存」で PNG ファイルを保存でき、「画像をコピー」で画像をクリップボードにコピーできます。選択中の日付、ゲーム、表示形式に応じた全行を画像にします。
4. 「プレー履歴」では、曲名の左に難易度表でのレベルを表示します。表に登録されていない譜面は「—」で表示します。オプション欄では、ゲームが記録した RANDOM・MIRROR や Rizu の AutoMap・AMK などを確認できます。「難易度別統計」では、各譜面のベストスコアの平均、最小ミス率の平均、最高ランプの分布を確認できます。難易度の行を選ぶと譜面ごとの内訳が表示されます。
5. 「設定」で言語を選び、「設定を保存して再読み込み」で保存できます。日本語、英語、韓国語、簡体字中国語、広東語（香港・繁体字）、スウェーデン語に対応しています。「Windows 起動時に起動」をオンにすると、現在のユーザーが Windows にサインインしたときに起動します。

各平均は、該当する値を取得できた譜面を対象にします。平均最小ミス率の下に対象譜面数を表示します。ランプ分布では、表に掲載されている未記録の譜面も確認できます。BMS は両プレイヤーの表示と、プレイヤーごとの表示を切り替えられます。BMZ Player を選ぶと、統計と履歴を beatoraja／LR2oraja ルール、キーボード／コントローラーで絞り込めます。移行済みの履歴は BMZ に保存された入力分類を使用し、入力機器に紐付かない集計ベストは「すべて」で確認できます。記録と設定は既定で `%LOCALAPPDATA%\RhythStats` に保存されます。

| ゲーム | 読み取り内容 |
| --- | --- |
| BMZ Player | プレー履歴、ベストスコア・ランプ、登録済みの難易度表。移行済みベストはプレー回数に含めません。 |
| beatoraja / LR2oraja | スコア、スコアログ、プレー時のデータログ、難易度表キャッシュ。旧形式では同一譜面・モードの最後のプレーだけが残るため、全試行の復元はできません。監視中に取得した記録は RhythStats に蓄積されます。 |
| K-Shoot MANIA | ゲーム内レベルと OS/US v5 難易度表。累積ベストを保存する `.ksc` を読み取り、監視中に検出したベスト更新を振り返りに表示します。 |
| osu! stable | ローカルに保存されたプレーを履歴と振り返りに表示します。設定ではインストール先とその配下の Screenshots フォルダーのどちらも指定できます。 |
| DJMAX RESPECT V | プレーフォルダーに対応するフォアグラウンドの結果画面と、設定した Steam スクリーンショットを Windows 標準 OCR で読み取ります。キー数と難易度を読み取れた結果を集計します。 |
| コナステ版 SOUND VOLTEX | ゲーム画面・保存画像からの記録、sdvx_helper v2 の履歴、自己ベスト、VOLFORCE。 |
| Rizu | `userdata\data.db` の保存済みプレーを振り返りと履歴に表示します。ゲームの normal score は百分率で表示します。 |

ミス率は `ミス数 ÷ 総ノーツ数 × 100` です。譜面ごとに確認できる最小の割合を取り、対象譜面の割合を同じ重みで平均します。ミス数には BMS の BP と DJMAX の結果画面の BREAK を使います。DJMAX でミスがある記録は、総ノーツ数を判定内訳から確認できた場合に集計します。KSM は、ミスゼロを確認できるフルコンボとパーフェクトの記録を対象にします。

BMS は通常難易度表、発狂BMS、Satellite、Stella、第三期Overjoy、NEW GENERATION、第2通常・第2発狂、Solar、Supernova などの登録済みの表に対応しています。プレイヤー側で新しい表を取得した場合は「再読み込み」で反映できます。 [Satellite](https://stellabms.xyz/sl/table.html) · [Stella](https://stellabms.xyz/st/table.html) · [NEW GENERATION](https://rattoto10.jounin.jp/)

K-Shoot MANIA の難易度表は指定の v5 を同梱しています。同名曲や差分があり、一意に特定できないスコアはゲーム内難易度で確認できます。 [発狂KSM OS/US 難易度表](https://docs.google.com/spreadsheets/d/13KWwfk0_gyNdVad-8Bhy7F1r2mYRSykh9vC0qx6fSkM/edit#gid=144278610)

DJMAX のライブ取り込みでは結果画面を数秒間表示してください。認識できなかった場合は Steam スクリーンショットから取り込めます。

## コナステ版 SOUND VOLTEX

1. 「設定」の SOUND VOLTEX 欄でゲーム本体の実行ファイルと、リザルト画像を保存する専用フォルダーを選択し、「設定を保存して再読み込み」を押します。過去の sdvx_helper v2 の記録も使う場合は、同じ欄で `sdvx_helper.db` を指定します。
2. ゲームを手前に表示してプレーします。RhythStats は画面の向きを判定して、ジャケット・難易度・スコア・ランプを読み取ります。認識できたリザルトは曲名とスコアを含む PNG になり、日別のプレーログ画像も RhythStats のデータフォルダーに出力されます。F6 で現在のゲーム画面を手動保存できます。専用フォルダー内の既存の PNG・JPEG も順次取り込みます。
3. 「SDVX スコア」で自己ベスト、EX スコア、ランプ、グレードと VOLFORCE を確認できます。「VOLFORCE 対象のみ」で対象上位 50 譜面を表示します。「CSV を出力」で保存先を選ぶと、自己ベスト、全履歴、日別プレー回数の 3 ファイルを書き出します。選曲画面から得たベストは更新記録として扱います。

認識には同梱の楽曲マスターとジャケット照合データを使います。ゲームのレイアウト変更や未登録曲によって読み取れないことがあります。移植元の DB が第 4 難易度スロットにまとめて保存した MXM・INF などは、取り込み後も APPEND と表示します。画像認識データの出典とライセンスは [data/sdvx/README.md](data/sdvx/README.md) に記載しています。

### OBS・Discord・スマートフォン

「設定」→ SOUND VOLTEX →「配信・スマホ表示の設定」でメモ帳が開きます。保存すると設定が反映されます。設定ファイルと生成される HTML・日別 PNG の既定の場所は `%LOCALAPPDATA%\RhythStats` です。

| 用途 | 設定 |
| --- | --- |
| OBS のシーン・ソース切り替え | OBS で WebSocket サーバーを有効にし、`obs_address` に実際の接続先（例 `127.0.0.1:4455`）を指定します。パスワードを使う場合は Windows のユーザー環境変数 `RHYTHSTATS_OBS_PASSWORD` に設定して RhythStats を再起動します。`scenes` の `select`、`detect`、`play`、`result` には OBS に登録済みのシーン名を指定できます。`sources` はソース名をキーにし、`true` で表示、`false` で非表示です。例は `"play": {"scene": "プレー", "sources": {"手元カメラ": true}}` です。シーン名を空にすると現在のシーンのソースを操作します。 |
| 配信オーバーレイ | `overlay` を `true` にし、OBS のブラウザソースでローカルファイル `sdvx-overlay.html` を選択します。個別配置には `sdvx-nowplaying.html`（曲名）、`sdvx-history.html`（その曲の履歴）、`sdvx-today.html`（当日の直近 10 件）、`sdvx-volforce.html`（対象譜面一覧）を使えます。 |
| Discord リザルト投稿 | `discord` を `true` にし、Windows のユーザー環境変数 `RHYTHSTATS_DISCORD_WEBHOOK` に送信先の Webhook URL を設定して RhythStats を再起動します。以降にライブ検出したリザルトが画像付きで投稿されます。複数チャンネルや送信条件を使う場合は下記の `discord_rules` を指定します。 |
| スマホ表示 | `mobile_bind` を `"0.0.0.0:8765"` にすると、同じネットワークのスマホから `http://PCのLANアドレス:8765/` でベスト、履歴、VOLFORCE と画像を閲覧できます。この設定では接続可能な端末に指定の画像フォルダー内の PNG・JPEG も公開されます。空文字列で停止します。 |

新記録かつレベル 18～20 のリザルトを指定のチャンネルに投稿する例です。`webhook_url` には対象チャンネルの Webhook URL を入力します。追加で `min_score`、`lamp_filter_enabled` と `lamps` による絞り込みもできます。

```json
"discord_rules": [
  {
    "name": "高難易度の自己ベスト",
    "webhook_url": "https://discord.com/api/webhooks/ID/TOKEN",
    "updated_results_only": true,
    "level_filter_enabled": true,
    "levels": [18, 19, 20]
  }
]
```

配信設定の読み込みや接続に失敗した場合は、データフォルダーの `sdvx-stream-error.txt` に直近のエラーが残ります。

## ビルド

Windows の MSVC 向け Rust stable、Visual Studio の C++ ツールチェーンと Windows SDK が必要です。

```powershell
cargo build --locked --release
cargo test --locked
cargo run --locked -- --check-imports
```
