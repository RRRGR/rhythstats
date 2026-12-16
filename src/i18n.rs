use serde::{Deserialize, Serialize};
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum Language {
    #[default]
    Ja,
    En,
    Ko,
    ZhHans,
    YueHant,
    Sv,
    Ru,
}

impl Language {
    pub const ALL: [Self; 7] = [
        Self::Ja,
        Self::En,
        Self::Ko,
        Self::ZhHans,
        Self::YueHant,
        Self::Sv,
        Self::Ru,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Ja => "日本語",
            Self::En => "English",
            Self::Ko => "한국어",
            Self::ZhHans => "简体中文",
            Self::YueHant => "廣東話（香港）",
            Self::Sv => "Svenska",
            Self::Ru => "Русский",
        }
    }

    pub fn font(self) -> &'static str {
        #[cfg(target_os = "macos")]
        return match self {
            Self::Ja => "Hiragino Sans",
            Self::Ko => "Apple SD Gothic Neo",
            Self::ZhHans => "PingFang SC",
            Self::YueHant => "PingFang HK",
            _ => "Helvetica Neue",
        };
        #[cfg(target_os = "linux")]
        return match self {
            Self::Ja => "Noto Sans CJK JP",
            Self::Ko => "Noto Sans CJK KR",
            Self::ZhHans => "Noto Sans CJK SC",
            Self::YueHant => "Noto Sans CJK HK",
            _ => "Noto Sans",
        };
        #[cfg(windows)]
        match self {
            Self::Ja => "Yu Gothic UI",
            Self::Ko => "Malgun Gothic",
            Self::ZhHans => "Microsoft YaHei UI",
            Self::YueHant => "Microsoft JhengHei UI",
            Self::En | Self::Sv | Self::Ru => "Segoe UI",
        }
    }

    /// Translate a Japanese catalog key, preserving unknown strings such as chart titles.
    pub fn text<'a>(self, japanese: &'a str) -> &'a str {
        if self == Self::Ja {
            return japanese;
        }
        let index = match self {
            Self::Ja => unreachable!(),
            Self::En => 0,
            Self::Ko => 1,
            Self::ZhHans => 2,
            Self::YueHant => 3,
            Self::Sv => 4,
            Self::Ru => 5,
        };
        CATALOG
            .iter()
            .find(|(key, _)| *key == japanese)
            .map_or(japanese, |(_, translations)| translations[index])
    }

    pub fn format(self, key: &str, params: &[(&str, &str)]) -> String {
        let mut result = self.text(key).to_owned();
        for (name, value) in params {
            result = result.replace(&format!("{{{name}}}"), value);
        }
        result
    }

    pub fn notice(self, text: &str) -> Cow<'_, str> {
        if self == Self::Ja {
            return Cow::Borrowed(text);
        }
        const UNMATCHED: &str = " 件のスコアファイルは OS/US v5 の譜面に一意に対応付けられなかったため、別譜面として扱います。";
        if let Some(count) = text.strip_suffix(UNMATCHED) {
            return Cow::Owned(self.format(
                "{count} 件の KSM スコアファイルを別譜面として扱います。",
                &[("count", count)],
            ));
        }
        if let Some((bad, remaining)) = text
            .strip_prefix("K-Shoot MANIA: 不正な値 ")
            .and_then(|value| value.split_once(" 件、読み取れないファイルまたはフォルダー "))
        {
            let unreadable = remaining.trim_end_matches(" 件をスキップしました。");
            return Cow::Owned(self.format(
                "KSM の不正な値 {bad} 件と読み取りエラー {unreadable} 件をスキップしました。",
                &[("bad", bad), ("unreadable", unreadable)],
            ));
        }
        for (prefix, key) in [
            (
                "譜面名を取得できません: ",
                "譜面名を取得できません: {error}",
            ),
            (
                "DJMAX OCR unavailable: ",
                "DJMAX の OCR を使用できません: {error}",
            ),
            ("読み込み: ", "読み込み: {error}"),
            ("保存先: ", "保存先: {error}"),
            (
                "設定ファイルを読み込めません: ",
                "設定ファイルを読み込めません: {error}",
            ),
            (
                "難易度表を更新できません: ",
                "難易度表を更新できません: {error}",
            ),
        ] {
            if let Some(details) = text.strip_prefix(prefix) {
                return Cow::Owned(self.format(key, &[("error", details)]));
            }
        }
        Cow::Borrowed(self.text(text))
    }
}

// Columns: English, Korean, Simplified Chinese, Traditional Chinese (Hong Kong), Swedish, Russian.
const CATALOG: &[(&str, [&str; 6])] = &[
    ("配信設定を読み込めません。JSON ファイルを確認してください。", ["Cannot load streaming settings. Check JSON files.","방송 설정을 읽을 수 없습니다. JSON 파일을 확인하세요.","无法读取直播设置，请检查 JSON 文件。","無法讀取直播設定，請檢查 JSON 檔案。","Kan inte läsa sändningsinställningar. Kontrollera JSON-filer.","Не удалось загрузить настройки трансляции. Проверьте JSON."]),
    ("配信設定を再読み込み（未保存の変更を破棄）", ["Reload streaming settings (discard unsaved edits)","방송 설정 다시 읽기 (미저장 변경 취소)","重新加载直播设置（丢弃未保存修改）","重新載入直播設定（捨棄未儲存修改）","Läs om sändningsinställningar (kasta ändringar)","Перезагрузить настройки (отменить несохранённые)"]),
    ("設定フォルダーを開く", ["Open settings folder","설정 폴더 열기","打开设置文件夹","開啟設定資料夾","Öppna inställningsmapp","Открыть папку настроек"]),
    ("OBS アドレス (host:port)", ["OBS address (host:port)","OBS 주소 (host:port)","OBS 地址 (host:port)","OBS 位址 (host:port)","OBS-adress (host:port)","Адрес OBS (host:port)"]),
    ("スマホ表示 (IP:port、空欄で無効)", ["Mobile viewer (IP:port; empty disables)","모바일 뷰어 (IP:port, 비우면 비활성화)","手机查看 (IP:port，留空禁用)","手機檢視 (IP:port，留空停用)","Mobilvy (IP:port; tomt inaktiverar)","Мобильный просмотр (IP:port; пусто — выкл.)"]),
    ("OBS オーバーレイ", ["OBS overlay","OBS 오버레이","OBS 叠加层","OBS 疊加層","OBS-overlay","Оверлей OBS"]),
    ("Discord 投稿", ["Discord uploads","Discord 업로드","Discord 上传","Discord 上傳","Discord-uppladdning","Публикация в Discord"]),
    ("LAN は信頼できるネットワーク内のみ。認証情報は環境変数で設定します。", ["Trusted LAN only. Set credentials through environment variables.","신뢰할 수 있는 LAN만 사용하세요. 인증 정보는 환경 변수로 설정합니다.","仅限可信 LAN。通过环境变量设置凭据。","僅限可信 LAN。透過環境變數設定憑證。","Endast betrodda LAN. Ange uppgifter via miljövariabler.","Только доверенная LAN. Учётные данные — через переменные среды."]),
    ("SDVX 配信設定を保存", ["Save SDVX streaming settings","SDVX 방송 설정 저장","保存 SDVX 直播设置","儲存 SDVX 直播設定","Spara SDVX-sändningsinställningar","Сохранить настройки SDVX"]),
    ("詳細 JSON 設定", ["Advanced JSON settings","고급 JSON 설정","高级 JSON 设置","進階 JSON 設定","Avancerade JSON-inställningar","Расширенные настройки JSON"]),
    ("OBS ホスト", ["OBS host","OBS 호스트","OBS 主机","OBS 主機","OBS-värd","Хост OBS"]),
    ("OBS ポート", ["OBS port","OBS 포트","OBS 端口","OBS 連接埠","OBS-port","Порт OBS"]),
    ("OBS 監視ソース", ["OBS monitor source","OBS 모니터 소스","OBS 监控源","OBS 監控來源","OBS-övervakningskälla","Источник OBS"]),
    ("終了時に共有文を開く", ["Open share draft on exit","종료 시 공유 글 열기","退出时打开分享草稿","退出時開啟分享草稿","Öppna delningsutkast vid avslut","Открыть черновик при выходе"]),
    ("oraja 配信設定を保存", ["Save oraja streaming settings","oraja 방송 설정 저장","保存 oraja 直播设置","儲存 oraja 直播設定","Spara oraja-sändningsinställningar","Сохранить настройки oraja"]),
    ("認証情報の設定状態", ["Credential configuration status","인증 정보 설정 상태","凭据配置状态","憑證設定狀態","Status för autentisering","Статус учётных данных"]),
    ("設定済み", ["Configured","설정됨","已配置","已設定","Konfigurerat","Настроено"]),
    ("CSV を出力中…", ["Exporting CSV…","CSV 내보내는 중…","正在导出 CSV…","正在匯出 CSV…","Exporterar CSV…","Экспорт CSV…"]),
    ("カレンダー", ["Calendar","달력","日历","日曆","Kalender","Календарь"]),
    ("最多プレー数", ["Peak daily plays","최대 일일 플레이","单日最多游玩","單日最多遊玩","Flest spel per dag","Максимум игр за день"]),
    ("次へ", ["Next","다음","下一步","下一步","Nästa","Далее"]),
    ("後で設定", ["Set up later","나중에 설정","稍后设置","稍後設定","Konfigurera senare","Настроить позже"]),
    ("すべての譜面", ["All charts","모든 채보","所有谱面","所有譜面","Alla banor","Все карты"]),
    ("クリアランプ", ["Clear lamp","클리어 램프","通关状态","通關狀態","Clear-status","Статус прохождения"]),
    ("新しい振り返りがあります。", ["A new review is available.","새 리뷰가 있습니다.","有新的回顾。","有新的回顧。","En ny översikt finns.","Доступен новый обзор."]),
    ("閉じる", ["Close","닫기","关闭","關閉","Stäng","Закрыть"]),
    ("設定を保存しました。", ["Settings saved.","설정을 저장했습니다.","设置已保存。","設定已儲存。","Inställningar sparade.","Настройки сохранены."]),
    ("監視処理が停止しています。再起動してください。", ["Monitoring stopped. Restart the app.","모니터링이 중지되었습니다. 다시 시작하세요.","监控已停止，请重启。","監控已停止，請重新啟動。","Övervakningen har stoppats. Starta om.","Мониторинг остановлен. Перезапустите приложение."]),
    ("CSV を保存しました。", ["CSV saved.","CSV 저장 완료.","CSV 已保存。","CSV 已儲存。","CSV sparad.","CSV сохранён."]),
    ("URL をコピーしました。", ["URL copied.","URL 복사 완료.","已复制 URL。","已複製 URL。","URL kopierad.","URL скопирован."]),
    ("画像を作成中…", ["Creating image…","이미지 생성 중…","正在生成图片…","正在建立圖片…","Skapar bild…","Создание изображения…"]),
    ("要確認 {count} 件", ["{count} need attention","확인 필요 {count}건","{count} 项需检查","{count} 項需檢查","{count} behöver kontrolleras","Требуют внимания: {count}"]),
    ("曲名・アーティスト検索", ["Search title / artist","곡명·아티스트 검색","搜索曲名或艺术家","搜尋曲名或藝人","Sök titel / artist","Поиск песни / исполнителя"]),
    ("開始日 YYYY-MM-DD", ["From YYYY-MM-DD","시작일 YYYY-MM-DD","开始日 YYYY-MM-DD","開始日 YYYY-MM-DD","Från YYYY-MM-DD","С YYYY-MM-DD"]),
    ("終了日 YYYY-MM-DD", ["To YYYY-MM-DD","종료일 YYYY-MM-DD","结束日 YYYY-MM-DD","結束日 YYYY-MM-DD","Till YYYY-MM-DD","По YYYY-MM-DD"]),
    ("日付 YYYY-MM-DD", ["Date YYYY-MM-DD","날짜 YYYY-MM-DD","日期 YYYY-MM-DD","日期 YYYY-MM-DD","Datum YYYY-MM-DD","Дата YYYY-MM-DD"]),
    ("日付を確認してください。", ["Check the date or date range.","날짜를 확인하세요.","请检查日期范围。","請檢查日期範圍。","Kontrollera datumintervallet.","Проверьте дату или диапазон."]),
    ("ページ番号", ["Page number","페이지 번호","页码","頁碼","Sidnummer","Номер страницы"]),
    ("先頭", ["First","처음","首页","首頁","Första","Первая"]),
    ("末尾", ["Last","마지막","末页","末頁","Sista","Последняя"]),
    ("日時順", ["Most recent","최근순","按时间","按時間","Senaste","По дате"]),
    ("スコア順", ["Score","점수순","按分数","按分數","Poäng","По счёту"]),
    ("難易度順", ["Level","난이도순","按难度","按難度","Nivå","По уровню"]),
    ("曲名順", ["Title","곡명순","按曲名","按曲名","Titel","По названию"]),
    ("自己ベスト更新のみ", ["Personal bests only","최고 기록만","仅个人最佳更新","僅個人最佳更新","Endast personbästa","Только личные рекорды"]),
    ("コンパクト表示", ["Compact view","간단히 보기","紧凑显示","精簡顯示","Kompakt vy","Компактный вид"]),
    ("一般", ["General","일반","常规","一般","Allmänt","Общие"]),
    ("ゲーム管理", ["Games","게임 관리","游戏管理","遊戲管理","Spel","Игры"]),
    ("システム診断", ["Diagnostics","시스템 진단","系统诊断","系統診斷","Diagnostik","Диагностика"]),
    ("完了", ["Done","완료","完成","完成","Klar","Готово"]),
    ("ゲーム終了時に自動で振り返りを開く", ["Open review automatically after game exit","게임 종료 시 리뷰 자동 열기","退出游戏时自动打开回顾","退出遊戲時自動開啟回顧","Öppna översikt automatiskt efter spel","Автоматически открывать обзор после игры"]),
    ("Etterna の日時をローカル時刻として読む", ["Read Etterna dates as local time","Etterna 날짜를 현지 시간으로 읽기","以本地时间读取 Etterna 日期","以本地時間讀取 Etterna 日期","Läs Etterna-datum som lokal tid","Читать даты Etterna как местное время"]),
    ("接続状態", ["Connection status","연결 상태","连接状态","連線狀態","Anslutningsstatus","Статус подключения"]),
    ("アクティビティ", ["Activity","활동","活动","活動","Aktivitet","Активность"]),
    ("直近 {count} 日", ["Last {count} days","최근 {count}일","最近 {count} 天","最近 {count} 天","Senaste {count} dagar","Последние {count} дней"]),
    ("日次プレー数", ["Daily plays","일일 플레이 수","每日游玩次数","每日遊玩次數","Spel per dag","Игры за день"]),
    ("入力して Enter で確定", ["Type and press Enter","입력 후 Enter","输入后按 Enter","輸入後按 Enter","Skriv och tryck Enter","Введите и нажмите Enter"]),
    ("日またぎセッションを見る", ["View overnight session", "날짜를 넘긴 세션 보기", "查看跨日会话", "查看跨日階段", "Visa session över midnatt", "Просмотреть сессию через полночь"]),
    ("日別に戻る", ["Back to daily view", "일별 보기로 돌아가기", "返回按日查看", "返回每日檢視", "Tillbaka till dagsvyn", "Вернуться к просмотру по дням"]),
    ("日またぎセッション", ["Overnight session", "날짜를 넘긴 세션", "跨日会话", "跨日階段", "Session över midnatt", "Сессия через полночь"]),
    ("範囲を手動で選ぶ", ["Choose range manually", "범위 직접 선택", "手动选择范围", "手動選擇範圍", "Välj intervall manuellt", "Выбрать диапазон вручную"]),
    ("終了を前の曲へ", ["Move end to previous play", "끝을 이전 곡으로", "将结束移至上一首", "將結束移至上一首", "Flytta slut till föregående spelning", "Переместить конец к предыдущей игре"]),
    ("翌日以降を外す", ["Remove plays after midnight", "자정 이후 플레이 제외", "移除次日及之后的游玩", "移除翌日及之後的遊玩", "Ta bort spelningar efter midnatt", "Исключить игры после полуночи"]),
    ("終了を次の曲へ", ["Move end to next play", "끝을 다음 곡으로", "将结束移至下一首", "將結束移至下一首", "Flytta slut till nästa spelning", "Переместить конец к следующей игре"]),
    ("集計不可", ["Unavailable", "집계 불가", "无法统计", "無法統計", "Kan inte beräknas", "Недоступно"]),
    ("セッションの打鍵数", ["Session inputs", "세션 입력 수", "会话按键数", "階段按鍵次數", "Tryck under sessionen", "Нажатия за сессию"]),
    ("セッションの演奏時間（推定）", ["Session play time (est.)", "세션 연주 시간 (추정)", "会话演奏时间（估算）", "階段演奏時間（估算）", "Speltid under sessionen (uppskattad)", "Время игры за сессию (оценка)"]),
    ("難易度表を更新できません", ["Could not update difficulty tables", "난이도표를 업데이트할 수 없습니다", "无法更新难度表", "未能更新難度表", "Det gick inte att uppdatera svårighetstabellerna", "Не удалось обновить таблицы сложности"]),
    ("難易度表を更新できません: {error}", ["Could not update difficulty tables: {error}", "난이도표를 업데이트할 수 없습니다: {error}", "无法更新难度表：{error}", "未能更新難度表：{error}", "Det gick inte att uppdatera svårighetstabellerna: {error}", "Не удалось обновить таблицы сложности: {error}"]),
    ("設定ファイルを読み込めません: {error}", ["Could not read the settings file: {error}", "설정 파일을 읽을 수 없습니다: {error}", "无法读取设置文件：{error}", "未能讀取設定檔：{error}", "Det gick inte att läsa inställningsfilen: {error}", "Не удалось прочитать файл настроек: {error}"]),
    ("設定で入力計測を有効にする", ["Enable input tracking in Settings", "설정에서 입력 측정 켜기", "在设置中启用输入统计", "在設定中啟用輸入統計", "Aktivera inmatningsräkning i inställningarna", "Включить подсчёт нажатий в настройках"]),
    ("打鍵数の表示", ["Input count source", "입력 수 표시", "输入次数来源", "輸入次數來源", "Källa för tryckräkning", "Источник данных о нажатиях"]),
    ("実測（RAW）", ["Raw (all selected inputs)", "실측 (선택한 입력 전체)", "实测（全部已选输入）", "實測（全部已選輸入）", "Rådata (alla valda inmatningar)", "Фактические (все выбранные вводы)"]),
    ("履歴から推定", ["Estimated from history", "기록에서 추정", "根据历史估算", "按紀錄估算", "Beräknat från historik", "Оценка по истории"]),
    ("その日の打鍵数", ["Inputs on this day", "이날의 입력 수", "当日按键数", "當日按鍵次數", "Tryck denna dag", "Нажатия за этот день"]),
    ("累計打鍵数", ["Lifetime inputs", "누적 입력 수", "累计按键数", "累計按鍵次數", "Totalt antal tryck", "Нажатия за всё время"]),
    ("その日の演奏時間（推定）", ["Play time on this day (est.)", "이날의 연주 시간 (추정)", "当日演奏时间（估算）", "當日演奏時間（估算）", "Speltid denna dag (uppskattad)", "Время игры за этот день (оценка)"]),
    ("入力計測・配信", ["Input tracking and streaming", "입력 측정 및 방송", "输入统计与直播", "輸入統計與直播", "Inmatning och streaming", "Подсчёт нажатий и трансляция"]),
    ("起動中の入力を計測", ["Count inputs while RhythStats is open", "RhythStats 실행 중 입력 측정", "在 RhythStats 运行时统计输入", "RhythStats 運作期間統計輸入", "Räkna tryck medan RhythStats körs", "Считать нажатия во время работы RhythStats"]),
    ("OBS ブラウザソース", ["OBS browser source", "OBS 브라우저 소스", "OBS 浏览器源", "OBS 瀏覽器來源", "Webbläsarkälla för OBS", "Источник браузера OBS"]),
    ("OBS のブラウザソースに貼り付ける URL をコピー", ["Copy a URL for an OBS browser source", "OBS 브라우저 소스에 붙여넣을 URL 복사", "复制要粘贴到 OBS 浏览器源的网址", "複製要貼到 OBS 瀏覽器來源的網址", "Kopiera en adress till en webbläsarkälla i OBS", "Копировать URL для источника браузера OBS"]),
    ("合計のみ", ["Totals only", "합계만", "仅合计", "只顯示總數", "Endast totalsiffror", "Только итоги"]),
    ("割り当て先を選び、計測するキー・ボタンを押すか、つまみを回してください。", ["Select a control, then press a key or button, or turn a knob.", "할당할 항목을 선택한 뒤 키나 버튼을 누르거나 노브를 돌리세요.", "选择要分配的控件，然后按键、按按钮或转动旋钮。", "選擇要指派的控制項，再按鍵、按掣或轉動旋鈕。", "Välj ett reglage och tryck sedan på en tangent eller knapp, eller vrid på en ratt.", "Выберите элемент управления, затем нажмите клавишу или кнопку либо поверните ручку."]),
    ("その他のキー", ["Other inputs", "기타 입력", "其他输入", "其他輸入", "Övriga inmatningar", "Другие вводы"]),
    ("キー・ボタン", ["Key or button", "키 또는 버튼", "键或按钮", "按鍵或按鈕", "Tangent eller knapp", "Клавиша или кнопка"]),
    ("入力を追加", ["Add input", "입력 추가", "添加输入", "加入輸入", "Lägg till inmatning", "Добавить ввод"]),
    ("入力待ち（取消）", ["Waiting for input (cancel)", "입력 대기 (취소)", "等待输入（取消）", "等待輸入（取消）", "Väntar på inmatning (avbryt)", "Ожидание ввода (отмена)"]),
    ("解除", ["Unbind", "할당 해제", "解除绑定", "解除綁定", "Ta bort koppling", "Отвязать"]),
    ("テーマ", ["Theme", "테마", "主题", "主題", "Tema", "Тема"]),
    ("ライト", ["Light", "라이트", "浅色", "淺色", "Ljust", "Светлая"]),
    ("ダーク", ["Dark", "다크", "深色", "深色", "Mörkt", "Тёмная"]),
    ("キー数", ["Keys", "키 수", "键数", "鍵數", "Antal tangenter", "Количество клавиш"]),
    ("コース", ["Course", "코스", "课程", "課程", "Kurs", "Курс"]),
    ("名称不明のコース", ["Unknown course", "이름 없는 코스", "未知课程", "名稱不明嘅課程", "Okänd kurs", "Неизвестный курс"]),
    ("名称不明のコース（{count}譜面）", ["Unknown course ({count} charts)", "이름 없는 코스 ({count}개 채보)", "未知课程（{count} 个谱面）", "名稱不明嘅課程（{count} 張譜）", "Okänd kurs ({count} banor)", "Неизвестный курс (карт: {count})"]),
    ("KSM のミス数は、フルコンボとパーフェクトを記録した譜面が対象です。", [
        "KSM miss statistics cover charts with a full combo or perfect result.",
        "KSM 미스 통계는 풀 콤보 또는 퍼펙트 기록이 있는 채보를 대상으로 합니다.",
        "KSM 的失误统计涵盖有全连或完美成绩的谱面。",
        "KSM 嘅失誤統計包括有全連或者完美紀錄嘅譜面。",
        "KSM:s missstatistik gäller banor med full combo eller perfekt resultat.",
        "Статистика промахов KSM охватывает карты с результатом Full Combo или Perfect.",
    ]),
    ("{count} 譜面", ["{count} charts", "채보 {count}개", "{count} 个谱面", "{count} 張譜", "{count} banor", "Карт: {count}"]),
    ("譜面ごとのベストスコア、最小ミス率、最高ランプを集計します。", ["Compare each chart's best score, lowest miss rate, and best lamp.", "채보별 최고 점수, 최저 미스율, 최고 램프를 집계합니다.", "汇总各谱面的最高分、最低失误率和最佳通关状态。", "統計每張譜嘅最高分、最低失誤率同最佳通關狀態。", "Jämför varje banas bästa poäng, lägsta missandel och bästa lampstatus.", "Сравнение лучшего счёта, минимальной доли промахов и лучшего статуса прохождения для каждой карты."]),
    ("言語、ログイン時の動作、ゲームの保存先", ["Language, login settings, and game folders", "언어, 로그인 동작 및 게임 폴더", "语言、登录设置和游戏文件夹", "語言、登入設定同遊戲資料夾", "Språk, inloggning och spelmappar", "Язык, запуск при входе и папки игр"]),
    ("{count} 件の KSM スコアファイルを別譜面として扱います。", ["{count} KSM score files could not be uniquely matched to OS/US v5 and are shown under separate charts.", "OS/US v5에서 일치하는 채보 하나를 찾지 못한 KSM 점수 파일 {count}개는 별도 채보로 표시됩니다.", "{count} 个 KSM 分数文件无法唯一匹配 OS/US v5，作为独立谱面显示。", "有 {count} 個 KSM 成績檔配對唔到唯一嘅 OS/US v5 譜面，會分開顯示。", "{count} KSM-poängfiler kunde inte matchas entydigt mot OS/US v5 och visas under separata banor.", "Файлы результатов KSM ({count}) не удалось однозначно сопоставить с картами OS/US v5; они отображаются отдельно."]),
    ("KSM の不正な値 {bad} 件と読み取りエラー {unreadable} 件をスキップしました。", ["Skipped {bad} invalid KSM values and {unreadable} read errors.", "잘못된 KSM 값 {bad}개와 읽기 오류 {unreadable}개를 건너뛰었습니다.", "已跳过 {bad} 个无效 KSM 值和 {unreadable} 个读取错误。", "已略過 {bad} 個無效 KSM 數值同 {unreadable} 個讀取錯誤。", "Hoppade över {bad} ogiltiga KSM-värden och {unreadable} läsfel.", "Пропущено неверных значений KSM: {bad}; ошибок чтения: {unreadable}."]),
    ("譜面名を取得できません: {error}", ["Could not load chart names: {error}", "채보 이름을 가져올 수 없습니다: {error}", "无法加载谱面名称：{error}", "載入唔到譜面名稱：{error}", "Kunde inte läsa in bannamn: {error}", "Не удалось загрузить названия карт: {error}"]),
    ("DJMAX の OCR を使用できません: {error}", ["OCR is unavailable for DJMAX: {error}", "DJMAX에 OCR을 사용할 수 없습니다: {error}", "DJMAX 无法使用 OCR：{error}", "DJMAX 用唔到 OCR：{error}", "OCR är inte tillgängligt för DJMAX: {error}", "OCR недоступен для DJMAX: {error}"]),
    ("読み込み: {error}", ["Reading: {error}", "읽는 중: {error}", "读取：{error}", "讀取：{error}", "Läser: {error}", "Чтение: {error}"]),
    ("保存先: {error}", ["Storage folder: {error}", "저장 위치: {error}", "存储位置：{error}", "儲存位置：{error}", "Lagringsmapp: {error}", "Папка хранения: {error}"]),
    ("起動設定を変更できませんでした。{error}", ["Could not change startup settings. {error}", "시작 설정을 변경할 수 없습니다. {error}", "无法更改启动设置。{error}", "無法更改啟動設定。{error}", "Kunde inte ändra startinställningarna. {error}", "Не удалось изменить параметры запуска. {error}"]),
    ("キーボード", ["Keyboard", "키보드", "键盘", "鍵盤", "Tangentbord", "Клавиатура"]),
    ("コントローラー", ["Controller", "컨트롤러", "控制器", "控制器", "Handkontroll", "Контроллер"]),
    ("ミス", ["Misses", "미스", "失误", "失誤", "Missar", "Промахи"]),
    ("オプション  {options}", ["Options  {options}", "옵션  {options}", "选项  {options}", "選項  {options}", "Alternativ  {options}", "Параметры  {options}"]),
    ("BMZ のローカル履歴をプレーとして取り込みます。移行済みの記録と score_best はベスト記録として扱います。", ["BMZ local history is imported as plays. Migrated records and score_best are treated as personal bests.", "BMZ 로컬 기록을 플레이로 가져옵니다. 이전된 기록과 score_best는 최고 기록으로 처리합니다.", "将 BMZ 本地历史作为游玩记录导入。已迁移的记录和 score_best 作为最佳成绩处理。", "將 BMZ 本機歷史作為遊玩紀錄匯入。已遷移紀錄及 score_best 會視為最佳成績。", "BMZ:s lokala historik importeras som spel. Migrerade resultat och score_best behandlas som personliga rekord.", "Локальная история BMZ импортируется как игры. Перенесённые записи и score_best считаются личными рекордами."]),
    ("旧版の scoredatalog には、譜面・モードごとに最後に保存されたプレーが残ります。", ["Legacy scoredatalog retains the last saved play for each chart and mode.", "이전 버전의 scoredatalog에는 채보와 모드별로 마지막으로 저장된 플레이가 남습니다.", "旧版 scoredatalog 保留每个谱面和模式最后保存的游玩记录。", "舊版 scoredatalog 會保留每個譜面及模式最後儲存的遊玩紀錄。", "Äldre scoredatalog behåller det senast sparade spelet per bana och läge.", "Старый формат scoredatalog хранит последнюю сохранённую игру для каждой карты и режима."]),
    ("scoredatalog のプレー、scorelog の記録更新、score.db のベスト記録を読み込みます。", ["Loads plays from scoredatalog, record updates from scorelog, and personal bests from score.db.", "scoredatalog의 플레이, scorelog의 기록 갱신, score.db의 최고 기록을 불러옵니다.", "读取 scoredatalog 的游玩记录、scorelog 的记录更新和 score.db 的最佳成绩。", "讀取 scoredatalog 的遊玩紀錄、scorelog 的紀錄更新及 score.db 的最佳成績。", "Läser in spel från scoredatalog, rekorduppdateringar från scorelog och personliga rekord från score.db.", "Загружаются игры из scoredatalog, обновления рекордов из scorelog и личные рекорды из score.db."]),
    ("K-Shoot MANIA の .ksc は設定別の累積ベスト記録です。スコアとランプは別々の日付不明の記録として扱い、累積回数から個別プレーを生成しません。診断ログはプレー履歴ではありません。", ["K-Shoot MANIA .ksc files contain cumulative bests per setting. Scores and lamps are separate undated records; individual plays are not inferred from counts. Diagnostic logs are not play history.", "K-Shoot MANIA의 .ksc는 설정별 누적 최고 기록입니다. 점수와 램프는 날짜를 알 수 없는 별도 기록으로 처리하며, 누적 횟수로 개별 플레이를 생성하지 않습니다. 진단 로그는 플레이 기록이 아닙니다.", "K-Shoot MANIA 的 .ksc 文件包含各设置的累计最佳成绩。分数和通关状态作为日期未知的独立记录处理，不根据累计次数生成单次游玩。诊断日志不是游玩历史。", "K-Shoot MANIA 的 .ksc 檔案包含各設定的累積最佳成績。分數及通關狀態會作為日期不明的獨立紀錄處理，不會根據累積次數產生個別遊玩紀錄。診斷日誌並非遊玩歷史。", "K-Shoot MANIA:s .ksc-filer innehåller ackumulerade rekord per inställning. Poäng och lampstatus behandlas som separata odaterade resultat; enskilda spel skapas inte från antalet. Diagnostikloggar är inte spelhistorik.", "Файлы .ksc K-Shoot MANIA содержат накопленные лучшие результаты для каждой настройки. Счёт и статус прохождения считаются отдельными записями без даты; отдельные игры не создаются по общему количеству. Диагностические журналы не являются историей игр."]),
    ("Rizu のプレー履歴を読み込みます。精度は Rizu の normal score を百分率に換算した値です。", ["Loads Rizu play history. Accuracy is its normal score converted to a percentage.", "Rizu 플레이 기록을 불러옵니다. 정확도는 Rizu의 normal score를 백분율로 변환한 값입니다.", "读取 Rizu 游玩历史。准确率由 Rizu 的 normal score 换算为百分比。", "讀取 Rizu 遊玩歷史。準確度由 Rizu 的 normal score 換算為百分比。", "Läser in Rizus spelhistorik. Träffsäkerheten är normal score omräknat till procent.", "Загружается история игр Rizu. Точность рассчитывается из normal score Rizu в процентах."]),
    ("Etterna のローカルプロフィールを読み込みます。精度は保存された J4 換算値を優先します。", ["Loads the local Etterna profile and prefers the saved J4-normalized accuracy.", "Etterna 로컬 프로필을 불러오며 저장된 J4 환산 정확도를 우선합니다.", "读取 Etterna 本地档案，优先使用保存的 J4 换算准确率。", "讀取 Etterna 本機玩家檔案，優先使用已儲存的 J4 換算準確度。", "Läser in den lokala Etterna-profilen och använder i första hand sparad J4-normaliserad träffsäkerhet.", "Загружается локальный профиль Etterna; предпочтение отдаётся сохранённой точности, нормализованной к J4."]),
    ("stable がローカルに保存したスコアを表示します。途中終了など、保存対象外のプレーは取得できません。", ["Shows scores saved locally by stable. Unsaved plays, such as those quit early, cannot be retrieved.", "stable이 로컬에 저장한 점수를 표시합니다. 중도 종료 등으로 저장되지 않은 플레이는 가져올 수 없습니다.", "显示 stable 保存在本地的分数。无法获取中途退出等未保存的游玩记录。", "顯示 stable 儲存在本機的分數。無法取得中途結束等未儲存的遊玩紀錄。", "Visar poäng som stable har sparat lokalt. Osparade spel, till exempel avbrutna spel, kan inte hämtas.", "Отображаются результаты, сохранённые stable локально. Несохранённые игры, например прерванные досрочно, получить невозможно."]),
    ("ファイル名の末尾を .png にしてください。", ["Use a filename ending in .png.", "파일 이름 끝에 .png를 붙여 주세요.", "请使用以 .png 结尾的文件名。", "請使用以 .png 結尾的檔案名稱。", "Använd ett filnamn som slutar på .png.", "Имя файла должно оканчиваться на .png."]),
    ("画像を保存", ["Save image", "이미지 저장", "保存图片", "儲存圖片", "Spara bild", "Сохранить изображение"]),
    ("画像をコピー", ["Copy image", "이미지 복사", "复制图片", "複製圖片", "Kopiera bild", "Копировать изображение"]),
    ("画像を保存しました。", ["Image saved.", "이미지를 저장했습니다.", "图片已保存。", "圖片已儲存。", "Bilden har sparats.", "Изображение сохранено."]),
    ("画像をコピーしました。", ["Image copied.", "이미지를 복사했습니다.", "图片已复制。", "圖片已複製。", "Bilden har kopierats.", "Изображение скопировано."]),
    ("画像を作成できませんでした: {error}", ["Could not create image: {error}", "이미지를 만들 수 없습니다: {error}", "无法生成图片：{error}", "無法建立圖片：{error}", "Kunde inte skapa bilden: {error}", "Не удалось создать изображение: {error}"]),
    ("日次振り返り", ["Daily review", "일일 돌아보기", "每日回顾", "每日回顧", "Daglig översikt", "Обзор дня"]),
    ("プレー順", ["Play order", "플레이 순서", "游玩顺序", "遊玩次序", "Spelordning", "Порядок игр"]),
    ("更新別", ["By improvement", "갱신별", "按更新分类", "按更新分類", "Efter förbättring", "По улучшениям"]),
    ("初回記録を更新に含める", ["Include first records as improvements", "첫 기록을 갱신에 포함", "将首次记录计入更新", "將首次紀錄計入更新", "Räkna första resultat som förbättring", "Считать первые результаты улучшениями"]),
    ("スコア更新", ["Score improvements", "점수 갱신", "分数更新", "分數更新", "Poängförbättringar", "Улучшения счёта"]),
    ("クリア更新", ["Clear improvements", "클리어 갱신", "通关更新", "通關更新", "Klarandeförbättringar", "Улучшения прохождения"]),
    ("ミス数更新", ["Miss improvements", "미스 수 갱신", "失误数更新", "失誤數更新", "Förbättrat missantal", "Улучшения числа промахов"]),
    ("新規AAA", ["First AAA", "첫 AAA", "首次 AAA", "首次 AAA", "Första AAA", "Первый AAA"]),
    ("新規S", ["First S", "첫 S", "首次 S", "首次 S", "Första S", "Первый S"]),
    ("表示する更新項目を選んでください。", ["Select the improvement categories to show.", "표시할 갱신 항목을 선택하세요.", "请选择要显示的更新类别。", "請選擇要顯示的更新類別。", "Välj vilka förbättringar som ska visas.", "Выберите категории улучшений для отображения."]),
    ("プレー履歴", ["Play history", "플레이 기록", "游玩记录", "遊玩紀錄", "Spelhistorik", "История игр"]),
    ("難易度別統計", ["Difficulty statistics", "난이도별 통계", "难度统计", "難度統計", "Statistik per svårighetsgrad", "Статистика сложности"]),
    ("設定", ["Settings", "설정", "设置", "設定", "Inställningar", "Настройки"]),
    ("読み込み中", ["Loading", "불러오는 중", "正在加载", "載入中", "Läser in", "Загрузка"]),
    ("ゲームを監視中", ["Monitoring games", "게임 감시 중", "正在监测游戏", "正在監察遊戲", "Övervakar spel", "Отслеживание игр"]),
    ("プレーを検出中", ["Detecting play", "플레이 감지 중", "正在检测游玩", "正在偵測遊玩", "Registrerar spel", "Обнаружение игры"]),
    ("再読み込み", ["Reload", "다시 불러오기", "重新加载", "重新載入", "Läs in igen", "Обновить"]),
    ("前日", ["Previous day", "이전 날", "前一天", "前一天", "Föregående dag", "Предыдущий день"]),
    ("翌日", ["Next day", "다음 날", "后一天", "後一天", "Nästa dag", "Следующий день"]),
    ("今日", ["Today", "오늘", "今天", "今日", "I dag", "Сегодня"]),
    ("前回の記録  {date}", ["Previous record  {date}", "이전 기록  {date}", "上次记录  {date}", "上次紀錄  {date}", "Föregående resultat  {date}", "Предыдущий результат  {date}"]),
    ("保存されたプレー", ["Saved plays", "저장된 플레이", "已保存的游玩", "已儲存的遊玩", "Sparade spel", "Сохранённые игры"]),
    ("記録更新ログ", ["Record updates", "기록 갱신", "记录更新", "紀錄更新", "Rekorduppdateringar", "Обновления рекордов"]),
    ("履歴上の初プレー譜面", ["First plays in history", "기록상 첫 플레이 채보", "历史首次游玩的谱面", "紀錄中首次遊玩的譜面", "Första spelade banor i historiken", "Первые прохождения карт в истории"]),
    ("スコア更新譜面", ["Charts with improved scores", "점수 갱신 채보", "分数提升的谱面", "分數提升的譜面", "Banor med förbättrad poäng", "Карты с улучшенным счётом"]),
    ("ランプ更新譜面", ["Charts with improved lamps", "클리어 램프 갱신 채보", "通关状态提升的谱面", "通關狀態提升的譜面", "Banor med förbättrad lampstatus", "Карты с улучшенным статусом прохождения"]),
    ("プレーのみ", ["Plays only", "플레이만", "仅游玩", "只顯示遊玩", "Endast spel", "Только игры"]),
    ("{count} 件", ["{count} records", "{count}건", "{count} 条", "{count} 項", "{count} poster", "Записей: {count}"]),
    ("ゲームの記録を読み込んでいます。", ["Loading game records.", "게임 기록을 불러오는 중입니다.", "正在加载游戏记录。", "正在載入遊戲紀錄。", "Läser in speldata.", "Загрузка игровых записей."]),
    ("該当するプレー・記録更新はありません。", ["No matching plays or record updates.", "일치하는 플레이 또는 기록 갱신이 없습니다.", "没有符合条件的游玩或记录更新。", "沒有符合條件的遊玩或紀錄更新。", "Inga matchande spel eller rekorduppdateringar.", "Нет подходящих игр или обновлений рекордов."]),
    ("ゲーム内難易度", ["In-game difficulty", "게임 내 난이도", "游戏内难度", "遊戲內難度", "Svårighetsgrad i spelet", "Сложность в игре"]),
    ("難易度表", ["Difficulty table", "난이도표", "难度表", "難度表", "Svårighetstabell", "Таблица сложности"]),
    ("履歴に表示する難易度表", ["Difficulty table shown in history", "기록에 표시할 난이도표", "历史中显示的难度表", "紀錄中顯示的難度表", "Svårighetstabell i historiken", "Таблица сложности в истории"]),
    ("すべての難易度表", ["All difficulty tables", "모든 난이도표", "所有难度表", "所有難度表", "Alla svårighetstabeller", "Все таблицы сложности"]),
    ("曲名", ["Song title", "곡 제목", "曲名", "曲名", "Låttitel", "Название песни"]),
    ("ゲーム", ["Game", "게임", "游戏", "遊戲", "Spel", "Игра"]),
    ("スコア", ["Score", "점수", "分数", "分數", "Poäng", "Счёт"]),
    ("クリア", ["Clear", "클리어", "通关", "通關", "Klarad", "Прохождение"]),
    ("ミス数", ["Misses", "미스 수", "失误数", "失誤數", "Missar", "Промахи"]),
    ("全モード", ["All modes", "모든 모드", "所有模式", "所有模式", "Alla lägen", "Все режимы"]),
    ("この条件で集計できる譜面はありません。", ["No charts match these filters.", "이 조건에 맞는 채보가 없습니다.", "没有符合条件的谱面。", "沒有符合條件的譜面。", "Inga banor matchar filtren.", "Нет карт, соответствующих этим условиям."]),
    ("難易度", ["Difficulty", "난이도", "难度", "難度", "Svårighetsgrad", "Сложность"]),
    ("平均ベスト", ["Average best", "평균 최고 기록", "平均最佳成绩", "平均最佳成績", "Genomsnittligt bästa resultat", "Средний лучший результат"]),
    ("最高ランプの分布", ["Best lamp distribution", "최고 램프 분포", "最佳通关状态分布", "最佳通關狀態分佈", "Fördelning av bästa lampstatus", "Распределение лучших статусов прохождения"]),
    ("ランプ不明", ["Unknown lamp", "램프 알 수 없음", "通关状态未知", "通關狀態不明", "Okänd lampstatus", "Неизвестный статус прохождения"]),
    ("未記録", ["Not recorded", "기록 없음", "无记录", "未有紀錄", "Ej registrerad", "Нет записи"]),
    ("前の難易度ページ", ["Previous difficulty page", "이전 난이도 페이지", "上一难度页", "上一難度頁", "Föregående svårighetssida", "Предыдущая страница сложности"]),
    ("次の難易度ページ", ["Next difficulty page", "다음 난이도 페이지", "下一难度页", "下一難度頁", "Nästa svårighetssida", "Следующая страница сложности"]),
    ("前のページ", ["Previous page", "이전 페이지", "上一页", "上一頁", "Föregående sida", "Предыдущая страница"]),
    ("次のページ", ["Next page", "다음 페이지", "下一页", "下一頁", "Nästa sida", "Следующая страница"]),
    ("{page} / {pages} ページ", ["Page {page} / {pages}", "{page} / {pages} 페이지", "第 {page} / {pages} 页", "第 {page} / {pages} 頁", "Sida {page} / {pages}", "Страница {page} / {pages}"]),
    ("配信・スマホ表示の設定", ["Stream and mobile settings", "방송 및 모바일 설정", "直播和手机显示设置", "直播及手機顯示設定", "Inställningar för sändning och mobil", "Настройки трансляции и мобильного отображения"]),
    ("OBS オーバーレイに表示するゲーム（複数選択可）", ["Games shown in OBS overlay (select multiple)", "OBS 오버레이에 표시할 게임 (복수 선택 가능)", "OBS 叠加层显示的游戏（可多选）", "OBS 疊加層顯示的遊戲（可多選）", "Spel som visas i OBS-överlägget (flerval)", "Игры в оверлее OBS (можно выбрать несколько)"]),
    ("無効", ["Disabled", "사용 안 함", "禁用", "停用", "Inaktiverad", "Отключено"]),
    ("画面認識", ["Screen capture", "화면 인식", "画面识别", "畫面辨識", "Skärmigenkänning", "Распознавание экрана"]),
    ("sdvx_helper を起動", ["Launch sdvx_helper", "sdvx_helper 실행", "启动 sdvx_helper", "啟動 sdvx_helper", "Starta sdvx_helper", "Запустить sdvx_helper"]),
    ("oraja_helper フォルダー", ["oraja_helper folder", "oraja_helper 폴더", "oraja_helper 文件夹", "oraja_helper 資料夾", "oraja_helper-mapp", "Папка oraja_helper"]),
    ("OBS 出力フォルダーを開く", ["Open OBS output folder", "OBS 출력 폴더 열기", "打开 OBS 输出文件夹", "開啟 OBS 輸出資料夾", "Öppna OBS-mappen", "Открыть папку OBS"]),
    ("このプロフィールに playlog.orh を取り込む", ["Import playlog.orh into this profile", "이 프로필로 playlog.orh 가져오기", "将 playlog.orh 导入此配置文件", "將 playlog.orh 匯入此設定檔", "Importera playlog.orh till denna profil", "Импортировать playlog.orh в этот профиль"]),
    ("選曲時に osu!mania 7K・Walkure を表示", ["Show osu!mania 7K and Walkure on song select", "선곡 시 osu!mania 7K 및 Walkure 표시", "选曲时显示 osu!mania 7K 和 Walkure", "選曲時顯示 osu!mania 7K 和 Walkure", "Visa osu!mania 7K och Walkure vid låtval", "Показывать osu!mania 7K и Walkure при выборе песни"]),
    ("oraja_helper 連携", ["oraja_helper integration", "oraja_helper 연동", "oraja_helper 集成", "oraja_helper 整合", "oraja_helper-integration", "Интеграция oraja_helper"]),
    ("oraja_helper を起動", ["Launch oraja_helper", "oraja_helper 실행", "启动 oraja_helper", "啟動 oraja_helper", "Starta oraja_helper", "Запустить oraja_helper"]),
    ("履歴 DB を選択", ["Choose history database", "기록 DB 선택", "选择历史数据库", "選擇歷史資料庫", "Välj historikdatabas", "Выбрать базу данных истории"]),
    ("過去の履歴を取り込む", ["Import past history", "과거 기록 가져오기", "导入历史记录", "匯入過往紀錄", "Importera tidigare historik", "Импортировать прошлую историю"]),
    ("F6 でゲーム画面を保存します。", ["Press F6 to save the game screen.", "F6으로 게임 화면을 저장합니다.", "按 F6 保存游戏画面。", "按 F6 儲存遊戲畫面。", "Tryck på F6 för att spara spelskärmen.", "Нажмите F6, чтобы сохранить экран игры."]),
    ("SDVX スコア", ["SDVX scores", "SDVX 스코어", "SDVX 成绩", "SDVX 成績", "SDVX-resultat", "Результаты SDVX"]),
    ("SDVX のベストスコアと VOLFORCE", ["SDVX best scores and VOLFORCE", "SDVX 최고 점수 및 VOLFORCE", "SDVX 最佳成绩与 VOLFORCE", "SDVX 最佳成績同 VOLFORCE", "SDVX-bästaresultat och VOLFORCE", "Лучшие результаты SDVX и VOLFORCE"]),
    ("CSV を出力", ["Export CSV", "CSV 내보내기", "导出 CSV", "匯出 CSV", "Exportera CSV", "Экспортировать CSV"]),
    ("ゲームの実行ファイル", ["Game executable", "게임 실행 파일", "游戏可执行文件", "遊戲執行檔", "Spelets programfil", "Исполняемый файл игры"]),
    ("スクリーンショットのフォルダー", ["Screenshot folder", "스크린샷 폴더", "截图文件夹", "螢幕截圖資料夾", "Skärmbildsmapp", "Папка скриншотов"]),
    ("対象譜面の上位 50 件を合計します。", ["Total of the top 50 eligible charts.", "대상 채보 상위 50개의 합계입니다.", "统计符合条件的前 50 张谱面。", "計算合資格譜面頭 50 名嘅總和。", "Summan av de 50 bästa kvalificerade notkartorna.", "Сумма 50 лучших подходящих карт."]),
    ("VOLFORCE 対象のみ", ["VOLFORCE top 50", "VOLFORCE 대상만", "仅 VOLFORCE 对象", "只顯示 VOLFORCE 對象", "Endast VOLFORCE-topp 50", "Топ-50 VOLFORCE"]),
    ("ファイルを選択", ["Choose file", "파일 선택", "选择文件", "選擇檔案", "Välj fil", "Выбрать файл"]),
    ("ファイルを選択できませんでした。{error}", ["Could not select file. {error}", "파일을 선택할 수 없습니다. {error}", "无法选择文件。{error}", "無法選擇檔案。{error}", "Kunde inte välja fil. {error}", "Не удалось выбрать файл. {error}"]),
    ("フォルダーを選択", ["Choose folder", "폴더 선택", "选择文件夹", "選擇資料夾", "Välj mapp", "Выбрать папку"]),
    ("未設定", ["Not set", "미설정", "未设置", "未設定", "Inte inställt", "Не задано"]),
    ("使いたいゲームのフォルダーやファイルを選択してください。設定は自動保存されます。", ["Choose the folder or file for each game you want to track. Settings are saved automatically.", "기록할 게임의 폴더나 파일을 선택하세요. 설정은 자동으로 저장됩니다.", "请选择要追踪的游戏文件夹或文件。设置将自动保存。", "請揀選想記錄嘅遊戲資料夾或檔案。設定會自動儲存。", "Välj mapp eller fil för varje spel du vill följa. Inställningarna sparas automatiskt.", "Выберите папку или файл каждой игры, которую хотите отслеживать. Настройки сохраняются автоматически."]),
    ("プロフィール", ["Profile", "프로필", "配置文件", "個人檔案", "Profil", "Профиль"]),
    ("結果画面 OCR オン", ["Result screen OCR on", "결과 화면 OCR 켜짐", "成绩画面 OCR 已开启", "成績畫面 OCR 已開啟", "OCR för resultatskärm på", "OCR экрана результатов включён"]),
    ("結果画面 OCR オフ", ["Result screen OCR off", "결과 화면 OCR 꺼짐", "成绩画面 OCR 已关闭", "成績畫面 OCR 已關閉", "OCR för resultatskärm av", "OCR экрана результатов выключен"]),
    ("Steam スクリーンショットのフォルダー", ["Steam screenshots folder", "Steam 스크린샷 폴더", "Steam 截图文件夹", "Steam 螢幕截圖資料夾", "Mapp för Steam-skärmbilder", "Папка скриншотов Steam"]),
    ("取り込み済み  {plays} 件 / 譜面情報  {charts} 件", ["Imported: {plays} / Charts: {charts}", "가져온 기록: {plays}건 / 채보: {charts}개", "已导入 {plays} 条 / 谱面 {charts} 个", "已匯入 {plays} 項 / 譜面 {charts} 個", "Importerade: {plays} / Banor: {charts}", "Импортировано: {plays} / Карт: {charts}"]),
    ("ゲームを閉じると、日本時間の当日分を更新します。", ["Closing a game updates today's records in Japan time.", "게임을 종료하면 일본 시간 기준 오늘의 기록이 갱신됩니다.", "关闭游戏后更新日本时间当日的记录。", "關閉遊戲後會更新日本時間當日的紀錄。", "När spelet stängs uppdateras dagens resultat enligt japansk tid.", "При закрытии игры обновляются сегодняшние записи по японскому времени."]),
    ("保存されたプレー、自己ベスト、記録更新", ["Saved plays, personal bests, and record updates", "저장된 플레이, 최고 기록 및 기록 갱신", "已保存的游玩、个人最佳及记录更新", "已儲存的遊玩、個人最佳及紀錄更新", "Sparade spel, personliga rekord och rekorduppdateringar", "Сохранённые игры, личные рекорды и обновления рекордов"]),
    ("譜面ごとの自己ベストを平均し、最高ランプの分布を表示します。", ["Average personal bests per chart and show the distribution of best lamps.", "채보별 최고 기록의 평균과 최고 램프 분포를 표시합니다.", "显示各谱面个人最佳成绩的平均值及最佳通关状态分布。", "顯示各譜面個人最佳成績的平均值及最佳通關狀態分佈。", "Visar genomsnittet av personliga rekord per bana och fördelningen av bästa lampstatus.", "Среднее значение личных рекордов по картам и распределение лучших статусов прохождения."]),
    ("ゲームの保存先と取り込み状況", ["Game folders and import status", "게임 저장 위치 및 가져오기 현황", "游戏文件夹及导入状态", "遊戲資料夾及匯入狀態", "Spelmappar och importstatus", "Папки игр и состояние импорта"]),
    ("フォルダーを選択できませんでした。{error}", ["Could not select folder. {error}", "폴더를 선택할 수 없습니다. {error}", "无法选择文件夹。{error}", "無法選擇資料夾。{error}", "Kunde inte välja mapp. {error}", "Не удалось выбрать папку. {error}"]),
    ("設定を保存できません: {error}", ["Could not save settings: {error}", "설정을 저장할 수 없습니다: {error}", "无法保存设置：{error}", "無法儲存設定：{error}", "Kunde inte spara inställningarna: {error}", "Не удалось сохранить настройки: {error}"]),
    ("全ゲーム", ["All games", "모든 게임", "所有游戏", "所有遊戲", "Alla spel", "Все игры"]),
    ("BMS 両プレイヤー", ["Both BMS players", "두 BMS 플레이어", "两个 BMS 播放器", "兩個 BMS 播放器", "Båda BMS-spelarna", "Оба BMS-плеера"]),
    ("難易度不明", ["Unknown difficulty", "난이도 알 수 없음", "难度未知", "難度不明", "Okänd svårighetsgrad", "Неизвестная сложность"]),
    ("プレー", ["Play", "플레이", "游玩", "遊玩", "Spel", "Игра"]),
    ("ベスト記録", ["Personal best", "최고 기록", "最佳成绩", "最佳成績", "Personligt rekord", "Личный рекорд"]),
    ("記録更新", ["Record update", "기록 갱신", "记录更新", "紀錄更新", "Rekorduppdatering", "Обновление рекорда"]),
    ("言語", ["Language", "언어", "语言", "語言", "Språk", "Язык"]),
    ("ログイン時に起動", ["Start at login", "로그인 시 실행", "登录时启动", "登入時啟動", "Starta vid inloggning", "Запускать при входе"]),
    ("BMZ のルール", ["BMZ rule", "BMZ 규칙", "BMZ 规则", "BMZ 規則", "BMZ-regel", "Правило BMZ"]),
    ("入力方式", ["Input method", "입력 방식", "输入方式", "輸入方式", "Inmatningsmetod", "Способ ввода"]),
    ("すべて", ["All", "전체", "全部", "全部", "Alla", "Все"]),
    ("平均最小ミス率", ["Avg. lowest miss rate", "평균 최저 미스율", "平均最低失误率", "平均最低失誤率", "Lägsta missandel i snitt", "Средняя минимальная доля промахов"]),
    ("最小ミス率", ["Lowest miss rate", "최저 미스율", "最低失误率", "最低失誤率", "Lägsta missandel", "Минимальная доля промахов"]),
    ("オプション", ["Options", "옵션", "选项", "選項", "Alternativ", "Параметры"]),
    ("記録あり", ["Recorded", "기록 있음", "有记录", "有紀錄", "Registrerad", "Есть запись"]),
    ("不明", ["Unknown", "알 수 없음", "未知", "不明", "Okänd", "Неизвестно"]),
];
