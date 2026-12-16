use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Section { General, Games, Input, Diagnostics, Streaming }
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Field { History, Sdvx, From, To, Review, Page, Mode, Level, Lamp, ObsAddress, MobileBind, OrajaHost, OrajaPort, MonitorSource }
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Sort { Recent, Score, Level, Title, Vf }

fn contains_filter(value: &str, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty() || value.to_lowercase().contains(&query)
}

fn parse_date(value: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d").ok()
}

fn date_matches(at: Option<i64>, from: Option<NaiveDate>, to: Option<NaiveDate>) -> bool {
    if from.is_none() && to.is_none() { return true; }
    at.and_then(japan_time).is_some_and(|time| {
        let day = time.date_naive();
        from.is_none_or(|start| day >= start) && to.is_none_or(|end| day <= end)
    })
}

impl Dashboard {
    pub(super) fn switch_tab(&mut self, tab: Tab) {
        self.tab = tab;
        self.page = 0;
        self.editing = None;
        self.text_marked = None;
    }

    pub(super) fn open_today_review(&mut self) {
        self.switch_tab(Tab::Review);
        self.date = today();
        self.review_session = None;
        self.filter = Filter::All;
        self.history_chart = None;
        self.review_pending = false;
    }

    pub(super) fn request_refresh(&mut self) {
        if self.loading { return; }
        if self.commands.send(Command::Refresh).is_ok() {
            self.loading = true;
        } else {
            self.ui_error = Some(self.t("監視処理が停止しています。再起動してください。").into());
        }
    }

    pub(super) fn value(&self, field: Field) -> &str {
        match field {
            Field::History => &self.history_query,
            Field::Sdvx => &self.sdvx_query,
            Field::From => &self.from_date,
            Field::To => &self.to_date,
            Field::Review => &self.review_date_input,
            Field::Page => &self.page_input,
            Field::Mode => &self.history_mode,
            Field::Level => &self.history_level,
            Field::Lamp => &self.history_lamp,
            Field::ObsAddress => &self.stream_settings.as_ref().expect("streaming draft").obs_address,
            Field::MobileBind => &self.stream_settings.as_ref().expect("streaming draft").mobile_bind,
            Field::OrajaHost => &self.stream_settings.as_ref().expect("streaming draft").oraja_host,
            Field::OrajaPort => &self.stream_settings.as_ref().expect("streaming draft").oraja_port,
            Field::MonitorSource => &self.stream_settings.as_ref().expect("streaming draft").monitor_source,
        }
    }

    pub(super) fn value_mut(&mut self, field: Field) -> &mut String {
        match field {
            Field::History => &mut self.history_query,
            Field::Sdvx => &mut self.sdvx_query,
            Field::From => &mut self.from_date,
            Field::To => &mut self.to_date,
            Field::Review => &mut self.review_date_input,
            Field::Page => &mut self.page_input,
            Field::Mode => &mut self.history_mode,
            Field::Level => &mut self.history_level,
            Field::Lamp => &mut self.history_lamp,
            Field::ObsAddress => &mut self.stream_settings.as_mut().expect("streaming draft").obs_address,
            Field::MobileBind => &mut self.stream_settings.as_mut().expect("streaming draft").mobile_bind,
            Field::OrajaHost => &mut self.stream_settings.as_mut().expect("streaming draft").oraja_host,
            Field::OrajaPort => &mut self.stream_settings.as_mut().expect("streaming draft").oraja_port,
            Field::MonitorSource => &mut self.stream_settings.as_mut().expect("streaming draft").monitor_source,
        }
    }

    pub(super) fn field(&self, field: Field, label: &'static str, cx: &mut Context<Self>) -> Stateful<Div> {
        let value = self.value(field);
        let active = self.editing == Some(field);
        let text = if value.is_empty() { self.t(label).to_owned() } else { value.to_owned() };
        let mut entry = div().id(("explore-field", field as usize)).cursor_pointer()
            .border_1().border_color(if active { ACCENT.color() } else { LINE.color() })
            .rounded_md().px_3().py_2().max_w(px(420.))
            .child(muted(self.t(label)))
            .child(row().gap_1().child(div().truncate().child(if active {
                self.entry_display(field)
            } else { text })))
            .on_click(cx.listener(move |state, _, window, cx| {
                state.begin_entry(field, window);
                cx.notify();
            }));
        if active {
            let entity = cx.entity();
            let focus = self.focus.clone();
            entry = entry.child(canvas(|_, _, _| (), move |bounds, _, window, cx| {
                window.handle_input(&focus, gpui::ElementInputHandler::new(bounds, entity), cx);
            }).w_full().h(px(1.)));
        }
        entry
    }

    pub(super) fn handle_shortcut(&mut self, event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let shortcut = key.modifiers.secondary();
        if shortcut {
            let tab = match key.key.as_str() {
                "1" => Some(Tab::Review), "2" => Some(Tab::History), "3" => Some(Tab::Stats),
                "4" => Some(Tab::Sdvx), "5" | "," => Some(Tab::Settings), _ => None,
            };
            if let Some(tab) = tab {
                self.switch_tab(tab);
                cx.notify();
                return;
            }
            if key.key == "f" {
                if self.tab != Tab::Sdvx { self.switch_tab(Tab::History); }
                self.begin_entry(if self.tab == Tab::Sdvx { Field::Sdvx } else { Field::History }, window);
                cx.notify();
                return;
            }
        }
        if key.key == "f5" {
            self.request_refresh();
            cx.notify();
            return;
        }
        if key.key == "tab" && !shortcut {
            let fields: &[Field] = match self.tab {
                Tab::History => &[Field::History, Field::From, Field::To, Field::Mode, Field::Level, Field::Lamp, Field::Page],
                Tab::Sdvx => &[Field::Sdvx, Field::Page],
                Tab::Review => &[Field::Review],
                Tab::Settings if self.section == Section::Streaming && self.stream_settings.is_some() => &[Field::ObsAddress, Field::MobileBind, Field::OrajaHost, Field::OrajaPort, Field::MonitorSource],
                _ => &[],
            };
            if !fields.is_empty() {
                let index = self.editing.and_then(|field| fields.iter().position(|f| *f == field));
                let next = match (index, key.modifiers.shift) {
                    (Some(i), false) => (i + 1) % fields.len(),
                    (Some(i), true) => (i + fields.len() - 1) % fields.len(),
                    (None, true) => fields.len() - 1,
                    (None, false) => 0,
                };
                self.begin_entry(fields[next], window);
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }
        let Some(field) = self.editing else { return };
        if self.text_marked.is_some() && matches!(key.key.as_str(), "enter" | "escape" | "backspace" | "delete" | "left" | "right" | "up" | "down") {
            return; // let the platform IME handle composition
        }
        match key.key.as_str() {
            "escape" => { self.editing = None; self.text_marked = None; },
            "enter" => {
                match field {
                    Field::Review => {
                        if let Some(date) = parse_date(&self.review_date_input).filter(|date| *date <= today()) {
                            self.select_review_date(date, cx);
                        } else {
                            self.feedback = Some(self.t("日付を確認してください。").into());
                        }
                    }
                    Field::Page => if let Ok(page) = self.page_input.trim().parse::<usize>() {
                        self.page = page.saturating_sub(1);
                    },
                    _ => self.page = 0,
                }
                self.editing = None;
            }
            "backspace" => self.delete_entry(false, cx),
            "delete" => self.delete_entry(true, cx),
            "left" | "right" | "home" | "end" => self.move_entry(key.key.as_str(), key.modifiers.shift),
            "a" if shortcut => { self.text_selection = 0..self.value(field).len(); }
            "c" | "x" if shortcut => {
                let selected = self.selected_entry().to_owned();
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(selected));
                if key.key == "x" { self.replace_entry(None, "", false, None, cx); }
            }
            "v" if shortcut => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.replace_entry(None, &text, false, None, cx);
                }
            }
            _ => return, // printable text arrives via EntityInputHandler, not raw key events
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn history_matches(&self, play: &Play) -> bool {
        let query = self.history_query.trim().to_lowercase();
        let matches = query.is_empty() || [&play.title, &play.artist, &play.mode, &play.level, &play.variant]
            .iter().any(|value| value.to_lowercase().contains(&query))
            || play.lamp.as_ref().is_some_and(|lamp| lamp.name.to_lowercase().contains(&query));
        let from = parse_date(&self.from_date);
        let to = parse_date(&self.to_date);
        if (!self.from_date.trim().is_empty() && from.is_none())
            || (!self.to_date.trim().is_empty() && to.is_none())
            || from.zip(to).is_some_and(|(a,b)| a > b) {
            return false;
        }
        matches
            && self.history_chart.as_ref().is_none_or(|(source, id, _)| *source == play.source && id == &play.chart)
            && contains_filter(&play.mode, &self.history_mode)
            && contains_filter(&play.level, &self.history_level)
            && contains_filter(play.lamp.as_ref().map_or("", |lamp| lamp.name.as_str()), &self.history_lamp)
            && date_matches(play.at, from, to)
    }

    fn sort_controls(&self, sdvx: bool, cx: &mut Context<Self>) -> Div {
        let sort = if sdvx { self.sdvx_sort } else { self.history_sort };
        row().flex_wrap().gap_2().children([
            (Sort::Recent, "日時順"), (Sort::Score, "スコア順"),
            (Sort::Level, "難易度順"), (Sort::Title, "曲名順"), (Sort::Vf, "VOLFORCE")
        ].into_iter().filter(|(sort, _)| sdvx || *sort != Sort::Vf).enumerate().map(|(index, (value, label))| {
            button("explore-sort", index, self.t(label), sort == value).on_click(cx.listener(move |state, _, _, cx| {
                if sdvx { state.sdvx_sort = value; } else { state.history_sort = value; }
                state.page = 0;
                cx.notify();
            }))
        }))
    }

    pub(super) fn chart_link(&self, play: &Play, list_id: usize, index: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let source = play.source;
        let chart = play.chart.clone();
        let title = play.title.clone();
        div().id(("chart-history", list_id * 100_000 + index))
            .cursor_pointer().text_color(ACCENT.color())
            .hover(|item| item.bg(LINE.color()))
            .child(chart_title(play, self.config.language))
            .on_click(cx.listener(move |state, _, _, cx| {
                state.switch_tab(Tab::History);
                state.filter = Filter::Game(source);
                state.bmz_history = BmzFilter::default();
                state.history_query.clear();
                state.history_mode.clear();
                state.history_level.clear();
                state.history_lamp.clear();
                state.from_date.clear();
                state.to_date.clear();
                state.history_best_only = false;
                state.only_attempts = true;
                state.history_chart = Some((source, chart.clone(), title.clone()));
                cx.notify();
            }))
    }

    pub(super) fn history_controls(&self, cx: &mut Context<Self>) -> Div {
        let invalid = (!self.from_date.is_empty() && parse_date(&self.from_date).is_none())
            || (!self.to_date.is_empty() && parse_date(&self.to_date).is_none())
            || parse_date(&self.from_date).zip(parse_date(&self.to_date)).is_some_and(|(a,b)| a>b);
        column().gap_2()
            .child(row().flex_wrap().gap_2()
                .child(self.field(Field::History, "曲名・アーティスト検索", cx))
                .child(self.field(Field::From, "開始日 YYYY-MM-DD", cx))
                .child(self.field(Field::To, "終了日 YYYY-MM-DD", cx))
                .child(button("clear-explore", 0, self.t("クリア"), false).on_click(cx.listener(|state, _, _, cx| {
                    state.history_query.clear(); state.from_date.clear(); state.to_date.clear(); state.history_mode.clear(); state.history_level.clear(); state.history_lamp.clear(); state.history_chart = None; state.history_best_only = false; state.editing = None; state.page = 0; cx.notify();
                }))))
            .when(invalid, |body| body.child(muted(self.t("日付を確認してください。"))))
            .child(row().flex_wrap().gap_2()
                .child(self.field(Field::Mode, "モード", cx))
                .child(self.field(Field::Level, "難易度", cx))
                .child(self.field(Field::Lamp, "クリアランプ", cx)))
            .when_some(self.history_chart.as_ref(), |body, (_, _, title)| body.child(
                row().flex_wrap().gap_2().child(muted(title.clone()))
                    .child(button("clear-chart", 0, self.t("すべての譜面"), false).on_click(cx.listener(|state, _, _, cx| {
                        state.history_chart = None;
                        state.page = 0;
                        cx.notify();
                    })))))
            .child(self.sort_controls(false, cx))
            .child(row().flex_wrap().gap_2()
                .child(button("pb-only", 0, self.t("自己ベスト更新のみ"), self.history_best_only).on_click(cx.listener(|state, _, _, cx| { state.history_best_only = !state.history_best_only; state.page = 0; cx.notify(); })))
                .when(!self.narrow_window, |body| body.child(button("compact", 0, self.t("コンパクト表示"), self.compact_history).on_click(cx.listener(|state, _, _, cx| { state.compact_history = !state.compact_history; cx.notify(); }))))
                .child(self.field(Field::Page, "ページ番号", cx)))
            .when(self.editing.is_some(), |body| body.child(muted(self.t("入力して Enter で確定"))))
    }

    pub(super) fn sdvx_controls(&self, cx: &mut Context<Self>) -> Div {
        column().gap_2()
            .child(row().flex_wrap().gap_2()
                .child(self.field(Field::Sdvx, "曲名・アーティスト検索", cx))
                .child(self.field(Field::Page, "ページ番号", cx)))
            .child(self.sort_controls(true, cx))
    }

    pub(super) fn review_date_controls(&self, cx: &mut Context<Self>) -> Div {
        use chrono::Datelike;
        let mut body = column().gap_2().child(row().flex_wrap().gap_2()
            .child(self.field(Field::Review, "日付 YYYY-MM-DD", cx))
            .child(button("calendar", 0, self.t("カレンダー"), self.calendar_open).on_click(cx.listener(|state, _, _, cx| {
                state.calendar_open = !state.calendar_open;
                state.calendar_month = state.date;
                cx.notify();
            }))));
        if !self.calendar_open { return body; }
        let month = self.calendar_month.with_day(1).unwrap_or(self.calendar_month);
        let mut card = panel().p_3().gap_2().child(row().gap_2()
            .child(button("calendar-month", 0, "‹", false).on_click(cx.listener(move |state, _, _, cx| {
                state.calendar_month = month.checked_sub_months(chrono::Months::new(1)).unwrap_or(month);
                cx.notify();
            })))
            .child(div().child(month.format("%Y/%m").to_string()))
            .child(button("calendar-month", 1, "›", false).on_click(cx.listener(move |state, _, _, cx| {
                if let Some(next) = month.checked_add_months(chrono::Months::new(1)).filter(|next| *next <= today()) {
                    state.calendar_month = next;
                }
                cx.notify();
            }))));
        let dates: BTreeSet<_> = self.data.plays.iter().filter(|p| p.kind == Kind::Attempt && self.filter.matches(p.source))
            .filter_map(|p| p.at.and_then(japan_time).map(|time| time.date_naive())).collect();
        card = card.child(row().gap_1().children(["Mo","Tu","We","Th","Fr","Sa","Su"].map(|day| muted(day).w(px(44.)).text_center())));
        let offset = month.weekday().num_days_from_monday();
        for week in 0..6u32 {
            card = card.child(row().gap_1().children((0..7u32).map(|weekday| {
                let slot = week * 7 + weekday;
                let day = slot.checked_sub(offset).and_then(|i| month.checked_add_days(chrono::Days::new(u64::from(i))))
                    .filter(|day| day.month() == month.month());
                match day {
                    Some(day) if day <= today() => div().w(px(44.)).child(button("calendar-day", slot as usize,
                        format!("{}{}", day.day(), if dates.contains(&day) { "·" } else { "" }), day == self.date)
                        .on_click(cx.listener(move |state, _, _, cx| {
                            state.select_review_date(day, cx);
                            state.calendar_open = false;
                        }))),
                    Some(day) => muted(day.day().to_string()).w(px(44.)).text_center(),
                    None => div().w(px(44.)),
                }
            })));
        }
        body = body.child(card);
        body
    }

    pub(super) fn activity_overview(&self, cx: &mut Context<Self>) -> Div {
        let end = self.date;
        let start = end.checked_sub_days(chrono::Days::new(u64::from(self.activity_days - 1))).unwrap_or(end);
        let mut counts = std::collections::BTreeMap::<NaiveDate, usize>::new();
        for play in self.data.plays.iter().filter(|p| p.kind == Kind::Attempt && self.filter.matches(p.source)) {
            if let Some(day) = play.at.and_then(japan_time).map(|time| time.date_naive()).filter(|day| *day >= start && *day <= end) {
                *counts.entry(day).or_default() += 1;
            }
        }
        let total = counts.values().sum::<usize>();
        let peak = counts.values().copied().max().unwrap_or(1);
        panel().p_3().gap_2()
            .child(row().flex_wrap().gap_2().child(div().child(self.t("アクティビティ")))
                .children([7u32,30,365].into_iter().enumerate().map(|(i, days)| {
                    button("activity-days", i, self.config.language.format("直近 {count} 日", &[("count", &days.to_string())]), self.activity_days == days)
                        .on_click(cx.listener(move |state, _, _, cx| { state.activity_days = days; cx.notify(); }))
                })))
            .child(div().text_size(px(24.)).child(self.config.language.format("{count} 件", &[("count", &total.to_string())])))
            .child(muted(self.t("日次プレー数")))
            .child(row().flex_wrap().gap_1().children((0..self.activity_days).filter_map(|i| start.checked_add_days(chrono::Days::new(u64::from(i)))).map(|day| {
                let n = counts.get(&day).copied().unwrap_or(0);
                div().id(("activity-day", day.signed_duration_since(start).num_days() as usize))
                    .w(px(if self.activity_days == 365 { 10. } else { 22. })).h(px(22.))
                    .rounded_sm().bg(if n == 0 { LINE.color() } else if n * 2 >= peak { ACCENT.color() } else { ACTIVE.color() })
                    .cursor_pointer().on_click(cx.listener(move |state, _, _, cx| {
                        state.select_review_date(day, cx);
                    }))
            })))
            .child(muted(format!("{} — {} · {}: {peak}", start.format("%Y/%m/%d"), end.format("%Y/%m/%d"), self.t("最多プレー数"))))
            .when(self.activity_days <= 30, |body| body.child(column().gap_1().children(
                (0..self.activity_days).filter_map(|i| start.checked_add_days(chrono::Days::new(u64::from(i)))).map(|day| {
                    let n = counts.get(&day).copied().unwrap_or(0);
                    row().gap_2().child(muted(day.format("%m/%d").to_string()).w(px(48.)))
                        .child(div().flex_1().h(px(8.)).bg(LINE.color())
                            .child(div().h_full().w(relative(n as f32 / peak.max(1) as f32)).bg(ACCENT.color())))
                        .child(muted(n.to_string()).w(px(48.)).text_right())
                })
            )))
    }

    pub(super) fn settings_navigation(&self, cx: &mut Context<Self>) -> Div {
        if self.initial_setup {
            return panel().p_3().gap_2()
                .child(div().child(format!("{}/3 · {}", self.setup_step + 1, self.t(match self.setup_step {
                    0 => "ゲーム管理", 1 => "システム診断", _ => "完了"
                }))))
                .child(row().flex_wrap().gap_2()
                    .when(self.setup_step > 0, |row| row.child(button("setup-back", 0, "‹", false).on_click(cx.listener(|state, _, _, cx| {
                        state.setup_step -= 1;
                        state.section = if state.setup_step == 0 { Section::Games } else { Section::Diagnostics };
                        cx.notify();
                    }))))
                    .child(button("setup-next", 0, self.t(if self.setup_step == 2 { "完了" } else { "次へ" }), false).on_click(cx.listener(|state, _, _, cx| {
                        if state.setup_step == 2 {
                            if let Err(error) = worker::save_config(&state.config) {
                                state.ui_error = Some(format!("{error:#}"));
                            } else {
                                state.initial_setup = false;
                                state.open_today_review();
                            }
                        } else {
                            state.setup_step += 1;
                            state.section = Section::Diagnostics;
                            if state.setup_step == 1 { state.request_refresh(); }
                        }
                        cx.notify();
                    })))
                    .child(button("setup-skip", 0, self.t("後で設定"), false).on_click(cx.listener(|state, _, _, cx| {
                        if let Err(error) = worker::save_config(&state.config) {
                            state.ui_error = Some(format!("{error:#}"));
                        } else {
                            state.initial_setup = false;
                            state.open_today_review();
                        }
                        cx.notify();
                    }))));
        }
        column().gap_2().child(row().flex_wrap().gap_2().children([
            (Section::General, "一般"), (Section::Games, "ゲーム管理"),
            (Section::Input, "入力計測・配信"), (Section::Diagnostics, "システム診断"), (Section::Streaming, "配信・スマホ表示の設定")
        ].into_iter().enumerate().map(|(i,(section,label))| {
            button("settings-section", i, self.t(label), self.section == section).on_click(cx.listener(move |state,_,_,cx| { state.editing = None; state.text_marked = None; if section == Section::Streaming { state.open_streaming(); } else { state.section = section; } cx.notify(); }))
        })))
    }

    pub(super) fn review_setting(&self, cx: &mut Context<Self>) -> Div {
        panel().p_3().child(button("auto-review", 0, self.t("ゲーム終了時に自動で振り返りを開く"), self.config.auto_review)
            .on_click(cx.listener(|state,_,_,cx| { state.config.auto_review = !state.config.auto_review; state.save_settings(); cx.notify(); })))
    }

    pub(super) fn diagnostics(&self, cx: &mut Context<Self>) -> Div {
        column().gap_2().child(div().child(self.t("接続状態")))
            .children(Source::ALL.into_iter().map(|source| {
                let field = if source == Source::Sdvx && self.config.sdvx_mode == SdvxMode::Capture { PathField::SdvxExe } else { PathField::Game(source) };
                let path = field.path(&self.config);
                let status = self.data.status.get(&source);
                let label = if path.as_os_str().is_empty() { self.t("未設定") } else if self.loading { self.t("読み込み中") } else if self.data.running.contains(&source) { self.t("プレーを検出中") } else { self.t("ゲームを監視中") };
                panel().p_3().gap_1().child(div().child(source.label())).child(muted(label))
                    .when_some(status.and_then(|status| status.error.as_ref()), |body, error| body.child(div().text_color(ERROR.color()).child(self.config.language.notice(error).into_owned())))
                    .children(status.into_iter().flat_map(|status| status.notices.iter()).map(|notice| muted(self.config.language.notice(notice).into_owned())))
            }))
            .child(button("diagnostics-refresh", 0, self.t("再読み込み"), false).on_click(cx.listener(|state,_,_,cx| { state.request_refresh(); cx.notify(); })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filters_are_case_insensitive_and_empty_is_unrestricted() {
        assert!(contains_filter("EXH", " exh "));
        assert!(contains_filter("", ""));
        assert!(!contains_filter("EXH", "MXM"));
    }

    #[test]
    fn inclusive_jst_dates_and_unknown_time() {
        let day = parse_date("2026-12-16").unwrap();
        let start = crate::model::japan_day_start(day).unwrap();
        assert!(date_matches(Some(start), Some(day), Some(day)));
        assert!(!date_matches(Some(start - 1), Some(day), Some(day)));
        assert!(!date_matches(None, Some(day), None));
        assert!(date_matches(None, None, None));
        assert!(parse_date("2026-02-30").is_none());
    }
}
