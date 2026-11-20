# RhythStats

Rust と GPUI で作った Windows 用の音楽ゲーム記録ビューアです。

## 使い方

1. `rhythstats.exe` を起動します。指定のゲームフォルダーは入力済みです。取り込み件数やエラーは「設定」で確認できます。
2. RhythStats を起動したままゲームをプレーします。ゲームを閉じると自動で再読み込みし、日本時間の当日分を「日次振り返り」に表示します。同じ日に再度プレーすると、同じ日付に反映されます。
3. 「プレー履歴」では、曲名の左に難易度表でのレベルを表示します。表に登録されていない譜面は「—」で表示します。オプション欄では、ゲームが記録した RANDOM・MIRROR や Rizu の AutoMap・AMK などを確認できます。「難易度別統計」では、各譜面のベストスコアの平均、最小ミス率の平均、最高ランプの分布を確認できます。難易度の行を選ぶと譜面ごとの内訳が表示されます。
4. 「設定」で言語を選び、「設定を保存して再読み込み」で保存できます。日本語、英語、韓国語、簡体字中国語、広東語（香港・繁体字）、スウェーデン語に対応しています。「Windows 起動時に起動」をオンにすると、現在のユーザーが Windows にサインインしたときに起動します。

各平均は、該当する値を取得できた譜面を対象にします。平均最小ミス率の下に対象譜面数を表示します。ランプ分布では、表に掲載されている未記録の譜面も確認できます。BMS は両プレイヤーの表示と、プレイヤーごとの表示を切り替えられます。BMZ Player を選ぶと、統計と履歴を beatoraja／LR2oraja ルール、キーボード／コントローラーで絞り込めます。移行済みの履歴は BMZ に保存された入力分類を使用し、入力機器に紐付かない集計ベストは「すべて」で確認できます。記録と設定は既定で `%LOCALAPPDATA%\RhythStats` に保存されます。

| ゲーム | 読み取り内容 |
| --- | --- |
| BMZ Player | プレー履歴、ベストスコア・ランプ、登録済みの難易度表。移行済みベストはプレー回数に含めません。 |
| beatoraja / LR2oraja | スコア、スコアログ、プレー時のデータログ、難易度表キャッシュ。旧形式では同一譜面・モードの最後のプレーだけが残るため、全試行の復元はできません。監視中に取得した記録は RhythStats に蓄積されます。 |
| K-Shoot MANIA | ゲーム内レベルと OS/US v5 難易度表。累積ベストを保存する `.ksc` を読み取り、監視中に検出したベスト更新を振り返りに表示します。 |
| osu! stable | ローカルに保存されたプレーを履歴と振り返りに表示します。設定ではインストール先とその配下の Screenshots フォルダーのどちらも指定できます。 |
| DJMAX RESPECT V | プレーフォルダーに対応するフォアグラウンドの結果画面と、設定した Steam スクリーンショットを Windows 標準 OCR で読み取ります。キー数と難易度を読み取れた結果を集計します。 |
| Rizu | `userdata\data.db` の保存済みプレーを振り返りと履歴に表示します。ゲームの normal score は百分率で表示します。 |

ミス率は `ミス数 ÷ 総ノーツ数 × 100` です。譜面ごとに確認できる最小の割合を取り、対象譜面の割合を同じ重みで平均します。ミス数には BMS の BP と DJMAX の結果画面の BREAK を使います。DJMAX でミスがある記録は、総ノーツ数を判定内訳から確認できた場合に集計します。KSM は、ミスゼロを確認できるフルコンボとパーフェクトの記録を対象にします。

BMS は通常難易度表、発狂BMS、Satellite、Stella、第三期Overjoy、NEW GENERATION、第2通常・第2発狂、Solar、Supernova などの登録済みの表に対応しています。プレイヤー側で新しい表を取得した場合は「再読み込み」で反映できます。 [Satellite](https://stellabms.xyz/sl/table.html) · [Stella](https://stellabms.xyz/st/table.html) · [NEW GENERATION](https://rattoto10.jounin.jp/)

K-Shoot MANIA の難易度表は指定の v5 を同梱しています。同名曲や差分があり、一意に特定できないスコアはゲーム内難易度で確認できます。 [発狂KSM OS/US 難易度表](https://docs.google.com/spreadsheets/d/13KWwfk0_gyNdVad-8Bhy7F1r2mYRSykh9vC0qx6fSkM/edit#gid=144278610)

DJMAX のライブ取り込みでは結果画面を数秒間表示してください。認識できなかった場合は Steam スクリーンショットから取り込めます。

## ビルド

Windows の MSVC 向け Rust stable、Visual Studio の C++ ツールチェーンと Windows SDK が必要です。

```powershell
cargo build --locked --release
cargo test --locked
cargo run --locked -- --check-imports
```
