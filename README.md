# RhythStats

Rust と GPUI で作った Windows 用の音楽ゲーム記録ビューアです。

## 配布版の選び方

GitHub Releases では、同じバージョンの RhythStats を次の 2 つの ZIP で配布する構成です。

| 配布ファイル | 選び方 |
| --- | --- |
| `RhythStats-vX.Y.Z.zip` | RhythStats の画面認識を使う方、またはインストール済みの sdvx_helper を使う方はこちら。 |
| `RhythStats-vX.Y.Z-with-sdvx_helper.zip` | 公式 Windows 版 sdvx_helper も一緒に入れたい方はこちら。 |

ZIP を書き込み可能なフォルダーに展開し、`rhythstats.exe` を起動します。どちらでも「日次振り返り」「プレー履歴」「難易度別統計」「SDVX スコア」を利用できます。

## 使い方

1. 「設定」で使うゲームのフォルダーを確認し、ご自身のインストール先を選択してください。「設定を保存して再読み込み」を押すと取り込み件数を確認できます。
2. RhythStats を起動したままゲームをプレーします。ゲームを閉じると自動で再読み込みし、日本時間の当日分を「日次振り返り」に表示します。同じ日に再度プレーすると、同じ日付に反映されます。
3. 「日次振り返り」の「画像を保存」で PNG ファイルを保存でき、「画像をコピー」で画像をクリップボードにコピーできます。選択中の日付、ゲーム、表示形式に応じた全行を画像にします。日次振り返りと難易度別統計の画像には、画面で選んだライト／ダークの配色が反映されます。SDVX の日次画像は生成時に保存済みのテーマを使います。
4. 「プレー履歴」では、曲名の左に難易度表でのレベルを表示します。表に登録されていない譜面は「—」で表示します。オプション欄では、ゲームが記録した RANDOM・MIRROR や Rizu の AutoMap・AMK などを確認できます。「難易度別統計」では、各譜面のベストスコアの平均、最小ミス率の平均、最高ランプの分布を確認できます。難易度の行を選ぶと譜面ごとの内訳が表示されます。
5. 「設定」で言語とテーマ（ライト／ダーク）を選び、「設定を保存して再読み込み」で保存できます。日本語、英語、韓国語、簡体字中国語、広東語（香港・繁体字）、スウェーデン語に対応しています。「Windows 起動時に起動」をオンにすると、現在のユーザーが Windows にサインインしたときに起動します。

「日次振り返り」と「プレー履歴」の「キー数」列には譜面のキーモードを表示します。キー数がないゲームや取得できなかった譜面は「-」で表示します。osu! stable は曲名の後にプレーした譜面の難易度名を、スコアの下に精度（%）を表示します。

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

### 配信オーバーレイ

通常版と sdvx_helper 同梱版のどちらでも利用できます。「設定」→「OBS オーバーレイに表示するゲーム（複数選択可）」で表示したいゲームをすべて選び、「設定を保存して再読み込み」を押します。選んだゲームをもう一度押すと選択を解除でき、「無効」で全解除できます。初期設定は「無効」です。複数選ぶと、曲名と譜面履歴は選択ゲームのうち最新の記録に切り替わり、当日の履歴はゲーム名付きで時刻順に並びます。OBS のブラウザソースでローカルファイルを選び、データフォルダー内の次の HTML を指定します。既定の場所は `%LOCALAPPDATA%\RhythStats` です。OBS WebSocket の設定は必要ありません。

| ファイル | 表示内容 |
| --- | --- |
| `game-overlay.html` | 曲名、その譜面の履歴、当日の履歴をまとめて表示 |
| `game-nowplaying.html` | 直近に記録された曲名 |
| `game-history.html` | 直近に記録された譜面の履歴 |
| `game-today.html` | 日本時間の当日の履歴 |

上記の共通オーバーレイは、表に記載した全ゲームに対応し、SOUND VOLTEX の sdvx_helper の記録も対象です。ゲームが記録を書き出し、RhythStats が自動取り込みまたは再読み込みした後に表示が更新されます。曲名は選曲画面をリアルタイムに表示するものではなく、直近に取り込まれた記録に基づきます。各ゲームの記録の取得範囲は上の表に従います。ファイルは選択中のゲームで共通です。VOLFORCE 対象譜面を表示する場合は、下記の「画面認識」用 `sdvx-volforce.html` を使ってください。

ミス率は `ミス数 ÷ 総ノーツ数 × 100` です。譜面ごとに確認できる最小の割合を取り、対象譜面の割合を同じ重みで平均します。ミス数には BMS の BP と DJMAX の結果画面の BREAK を使います。DJMAX でミスがある記録は、総ノーツ数を判定内訳から確認できた場合に集計します。KSM は、ミスゼロを確認できるフルコンボとパーフェクトの記録を対象にします。

BMS は通常難易度表、発狂BMS、Satellite、Stella、第三期Overjoy、NEW GENERATION、第2通常・第2発狂、Solar、Supernova などの登録済みの表に対応しています。プレイヤー側で新しい表を取得した場合は「再読み込み」で反映できます。 [Satellite](https://stellabms.xyz/sl/table.html) · [Stella](https://stellabms.xyz/st/table.html) · [NEW GENERATION](https://rattoto10.jounin.jp/)

K-Shoot MANIA の難易度表は指定の v5 を同梱しています。同名曲や差分があり、一意に特定できないスコアはゲーム内難易度で確認できます。 [発狂KSM OS/US 難易度表](https://docs.google.com/spreadsheets/d/13KWwfk0_gyNdVad-8Bhy7F1r2mYRSykh9vC0qx6fSkM/edit#gid=144278610)

DJMAX のライブ取り込みでは結果画面を数秒間表示してください。認識できなかった場合は Steam スクリーンショットから取り込めます。

## コナステ版 SOUND VOLTEX

初めて起動すると、通常版は「画面認識」、同梱版は「sdvx_helper」が選ばれます。以前の設定がある場合は、その記録方式を引き継ぎます。変更するときは「設定」の SOUND VOLTEX 欄で記録方法を選び、「設定を保存して再読み込み」を押します。

- **画面認識**を使う場合は、ゲーム本体の `sv6c.exe` とリザルト画像用のフォルダーを選びます。RhythStats を起動してゲームを手前に表示すると、ジャケット、難易度、スコア、ランプからプレーを記録します。認識したリザルトと日別プレーログは PNG で保存されます。F6 で手動撮影もできます。
- **sdvx_helper** を使う場合は、RhythStats と公式 helper の両方を起動し、ゲーム画面の取得方法を helper 側で設定します。同梱版では「sdvx_helper を起動」から起動できます。既存の helper を使う場合は、その `sdvx_helper.db` を指定します。RhythStats がその DB を読み、リザルトをプレーとして、選曲画面で確認したベストを更新記録として扱います。

画面認識を使いながら過去の helper の記録を取り込むには、「履歴 DB を選択」で以前の `sdvx_helper.db` を選び、「過去の履歴を取り込む」を押します。

「SDVX スコア」で自己ベスト、EX スコア、ランプ、グレードを確認できます。「VOLFORCE 対象のみ」で上位 50 譜面を表示し、「CSV を出力」で自己ベスト、全履歴、日別プレー回数を保存できます。

**アップデート時**は新しい ZIP を別フォルダーに展開します。RhythStats の設定と記録はユーザーごとのデータフォルダーに保存されます。公式 helper の DB・設定・保存画像は helper 側にあるので、以前の helper フォルダーを保持し、その DB を引き続き指定してください。

認識には同梱の楽曲マスターとジャケット照合データを使います。ゲームのレイアウト変更や未登録曲によって読み取れないことがあります。移植元の DB が第 4 難易度スロットにまとめて保存した MXM・INF などは、取り込み後も APPEND と表示します。画像認識データの出典とライセンスは [data/sdvx/README.md](data/sdvx/README.md) に記載しています。

### OBS・Discord・スマートフォン

「画面認識」を使う場合は、「設定」→ SOUND VOLTEX →「配信・スマホ表示の設定」でメモ帳が開きます。「sdvx_helper」を使う場合は公式 helper 側の配信設定を使います。保存すると設定が反映されます。設定ファイルと生成される HTML・日別 PNG の既定の場所は `%LOCALAPPDATA%\RhythStats` です。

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

## GitHub での管理と配布

開発とリリースには `main` を使います。通常版と同梱版は同じコミット・同じ Windows 実行ファイルから作ります。旧 `codex/bundled-sdvx-helper` ブランチは統合前の実装を参照するために残しています。

初回公開時は GitHub に空のリポジトリを作成します。公開範囲とコミットに記録されたメールアドレスを確認し、`git remote add origin <リポジトリのURL>`、`git push -u origin main` の順に実行します。公開するファイルには過去のコミットも含まれるため、配布データの出典・条件は [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) を確認してください。本体のオリジナルコードのライセンスは [Apache License 2.0](LICENSE) です。

リリース時は次の手順を使います。

1. `Cargo.toml` のバージョンと `Cargo.lock` を揃え、Windows で `cargo test --locked` と `cargo build --locked --release` を実行します。
2. ローカルで配布用 ZIP を確認するには、PowerShell 7 でリポジトリ直下から `.\scripts\package-release.ps1 -Binary .\target\release\rhythstats.exe` を実行します。検証済みの公式 ZIP を手元から使う場合は `-HelperZip <ZIPのパス>` を追加します。出力先は `dist` です。
3. 両方の ZIP を別々のフォルダーへ展開します。各方式で 1 曲プレーし、日次のプレー回数が 1 増え、履歴と難易度別統計に反映されることを確認します。再起動後も回数が同じことと、既存の設定・履歴を持つ環境でもアップデートできることを確認します。
4. 公開したいコミットに Cargo のバージョンと一致するタグ（例 `v0.2.2`）を付け、`git push origin v0.2.2` のようにそのタグを送ります。GitHub Actions が Windows 用本体をビルドし、2 つの ZIP を添付したドラフトリリースを作ります。リリース説明に helper のバージョン、主な変更、更新時の注意点を記載してから公開します。
