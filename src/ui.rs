use crate::{
    i18n::Language,
    model::{
        daily_updates, japan_time, summarize, today, BmzInput, BmzRule, Chart, Config, DailyUpdate,
        Kind, Play, Source, StatsGame,
    },
    startup,
    stats::{self, BmzFilter, Filter},
    worker::{self, Command, Data},
};
use chrono::{Days, NaiveDate};
use gpui::{
    div, prelude::*, px, relative, rgb, size, App, Application, Bounds, Context, Div,
    PathPromptOptions, Stateful, TitlebarOptions, Window, WindowBounds, WindowOptions,
};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::PathBuf,
    sync::mpsc::{Receiver, Sender, TryRecvError},
    time::Duration,
};

const BG: u32 = 0x10141e;
const SIDEBAR: u32 = 0x151b28;
const PANEL: u32 = 0x1a2232;
const LINE: u32 = 0x303b50;
const TEXT: u32 = 0xeaf0fa;
const MUTED: u32 = 0xa7b4ca;
const ACCENT: u32 = 0xa8eac9;
const PAGE_SIZE: usize = 40;
const HISTORY_DATE_WIDTH: f32 = 125.;
const HISTORY_LEVEL_WIDTH: f32 = 128.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Review,
    History,
    Stats,
    Settings,
}

impl Tab {
    fn title(self) -> &'static str {
        match self {
            Self::Review => "日次振り返り",
            Self::History => "プレー履歴",
            Self::Stats => "難易度別統計",
            Self::Settings => "設定",
        }
    }
}

pub fn run() {
    Application::new().run(|cx: &mut App| {
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(1220.), px(800.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(860.), px(550.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("RhythStats".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            |window, cx| cx.new(|cx| Dashboard::new(window, cx)),
        )
        .expect("RhythStats window");
        cx.activate(true);
    });
}

struct Dashboard {
    tab: Tab,
    date: NaiveDate,
    filter: Filter,
    stats_filter: Filter,
    bmz_stats: BmzFilter,
    bmz_history: BmzFilter,
    table: String,
    choosing_table: bool,
    mode: String,
    expanded: Option<String>,
    only_attempts: bool,
    page: usize,
    level_page: usize,
    chart_page: usize,
    review_updates: bool,
    config: Config,
    saved: Config,
    commands: Sender<Command>,
    updates: Receiver<Data>,
    data: Data,
    loading: bool,
    ui_error: Option<String>,
    auto_start: Option<bool>,
}

impl Dashboard {
    fn new(window: &Window, cx: &mut Context<Self>) -> Self {
        let config = worker::load_config();
        let stats_filter = match config.stats_game {
            StatsGame::Bms => Filter::Bms,
            StatsGame::Game(source) => Filter::Game(source),
        };
        let bmz_stats = BmzFilter {
            rule: config.stats_bmz_rule,
            input: config.stats_bmz_input,
        };
        let (commands, updates) = worker::start(config.clone());
        cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            if this
                .update_in(cx, |state, window, cx| state.receive(window, cx))
                .is_err()
            {
                break;
            }
        })
        .detach();
        Self {
            tab: Tab::Review,
            date: today(),
            filter: Filter::All,
            stats_filter,
            bmz_stats,
            bmz_history: BmzFilter::default(),
            table: config.stats_table.clone(),
            choosing_table: false,
            mode: config.stats_mode.clone(),
            expanded: None,
            only_attempts: false,
            page: 0,
            level_page: 0,
            chart_page: 0,
            review_updates: false,
            saved: config.clone(),
            config,
            commands,
            updates,
            data: Data::default(),
            loading: true,
            ui_error: None,
            auto_start: None,
        }
    }

    fn t(&self, key: &'static str) -> &'static str {
        self.config.language.text(key)
    }

    fn receive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut review = false;
        let mut received = false;
        loop {
            match self.updates.try_recv() {
                Ok(data) => {
                    review |= data.review;
                    if let Some(config) = &data.saved_config {
                        self.saved.clone_from(config);
                    }
                    self.data = data;
                    self.loading = false;
                    received = true;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if self.loading {
                        self.loading = false;
                        received = true;
                    }
                    break;
                }
            }
        }
        if review {
            self.tab = Tab::Review;
            self.date = today();
            self.filter = Filter::All;
            self.page = 0;
            window.activate_window();
        }
        if received {
            cx.notify();
        }
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        let mut side = column()
            .w(px(184.))
            .flex_shrink_0()
            .h_full()
            .bg(rgb(SIDEBAR))
            .border_r_1()
            .border_color(rgb(LINE))
            .px_4()
            .py_6()
            .gap_3()
            .child(
                div()
                    .px_2()
                    .mb_4()
                    .text_size(px(24.))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(rgb(ACCENT))
                    .child("RhythStats"),
            );
        for (index, tab) in [Tab::Review, Tab::History, Tab::Stats, Tab::Settings]
            .into_iter()
            .enumerate()
        {
            side = side.child(
                button("nav", index, self.t(tab.title()), tab == self.tab)
                    .w_full()
                    .on_click(cx.listener(move |state, _, _, cx| {
                        state.tab = tab;
                        state.page = 0;
                        if tab == Tab::Settings {
                            state.auto_start = startup::enabled().ok();
                        }
                        cx.notify();
                    })),
            );
        }
        let status = if self.loading {
            "読み込み中"
        } else if self.data.running.is_empty() {
            "ゲームを監視中"
        } else {
            "プレーを検出中"
        };
        side.child(div().flex_1())
            .child(muted(self.t(status)).px_2())
            .child(
                button("refresh", 0, self.t("再読み込み"), false).on_click(cx.listener(
                    |state, _, _, cx| {
                        state.loading = state.commands.send(Command::Refresh).is_ok();
                        cx.notify();
                    },
                )),
            )
    }

    fn filters(&self, statistics: bool, cx: &mut Context<Self>) -> Div {
        let active = if statistics {
            self.stats_filter
        } else {
            self.filter
        };
        row()
            .flex_wrap()
            .gap_2()
            .children(
                Filter::choices(statistics)
                    .enumerate()
                    .map(|(index, filter)| {
                        button("game", index, self.t(filter.label()), filter == active).on_click(
                            cx.listener(move |state, _, _, cx| {
                                if statistics {
                                    if state.stats_filter != filter {
                                        state.stats_filter = filter;
                                        state.table = if filter == Filter::Game(Source::Ksm) {
                                            "OS/US v5".into()
                                        } else {
                                            String::new()
                                        };
                                        state.mode.clear();
                                        state.config.stats_game = match filter {
                                            Filter::Bms => StatsGame::Bms,
                                            Filter::Game(source) => StatsGame::Game(source),
                                            Filter::All => {
                                                unreachable!("statistics has no all filter")
                                            }
                                        };
                                        state.config.stats_table.clone_from(&state.table);
                                        state.config.stats_mode.clear();
                                        state.choosing_table = false;
                                        state.expanded = None;
                                        state.level_page = 0;
                                        state.persist_preferences();
                                    }
                                } else {
                                    state.filter = filter;
                                    state.page = 0;
                                }
                                cx.notify();
                            }),
                        )
                    }),
            )
    }

    fn bmz_filters(&self, statistics: bool, cx: &mut Context<Self>) -> Div {
        let selected = if statistics {
            self.bmz_stats
        } else {
            self.bmz_history
        };
        let rules = [None, Some(BmzRule::Beatoraja), Some(BmzRule::Lr2oraja)];
        let inputs = [None, Some(BmzInput::Keyboard), Some(BmzInput::Controller)];
        let all = self.t("すべて");
        column()
            .gap_2()
            .child(
                row()
                    .flex_wrap()
                    .gap_2()
                    .child(muted(self.t("BMZ のルール")))
                    .children(rules.into_iter().enumerate().map(|(index, rule)| {
                        button(
                            "bmz-rule",
                            index,
                            rule.map_or(all, BmzRule::label),
                            selected.rule == rule,
                        )
                        .on_click(cx.listener(move |state, _, _, cx| {
                            state.set_bmz_filter(statistics, BmzFilter { rule, ..selected });
                            cx.notify();
                        }))
                    })),
            )
            .child(
                row()
                    .flex_wrap()
                    .gap_2()
                    .child(muted(self.t("入力方式")))
                    .children(inputs.into_iter().enumerate().map(|(index, input)| {
                        let label = input.map_or(all, |input| self.t(input.label()));
                        button("bmz-input", index, label, selected.input == input).on_click(
                            cx.listener(move |state, _, _, cx| {
                                state.set_bmz_filter(statistics, BmzFilter { input, ..selected });
                                cx.notify();
                            }),
                        )
                    })),
            )
    }

    fn set_bmz_filter(&mut self, statistics: bool, selection: BmzFilter) {
        if statistics {
            self.bmz_stats = selection;
            self.config.stats_bmz_rule = selection.rule;
            self.config.stats_bmz_input = selection.input;
            self.expanded = None;
            self.level_page = 0;
            self.persist_preferences();
        } else {
            self.bmz_history = selection;
            self.page = 0;
        }
    }

    fn persist_preferences(&mut self) {
        let mut persisted = self.saved.clone();
        persisted.stats_game = self.config.stats_game;
        persisted.stats_table.clone_from(&self.config.stats_table);
        persisted.stats_mode.clone_from(&self.config.stats_mode);
        persisted.stats_bmz_rule = self.config.stats_bmz_rule;
        persisted.stats_bmz_input = self.config.stats_bmz_input;
        persisted.review_include_first = self.config.review_include_first;
        persisted
            .history_table
            .clone_from(&self.config.history_table);
        persisted
            .history_tables
            .clone_from(&self.config.history_tables);
        let _ = self
            .commands
            .send(Command::SavePreferences(Box::new(persisted)));
    }

    fn review(&self, cx: &mut Context<Self>) -> Div {
        let eligible = self
            .data
            .plays
            .iter()
            .filter(|play| self.filter.matches(play.source))
            .collect::<Vec<_>>();
        let mut summary = summarize(&eligible, self.date);
        let updates = daily_updates(&eligible, self.date, self.config.review_include_first);
        if self.config.review_include_first {
            summary.score_improvements = updates
                .iter()
                .filter(|u| u.score.is_some())
                .map(|u| (u.play.source, &u.play.chart))
                .collect::<HashSet<_>>()
                .len();
            summary.lamp_improvements = updates
                .iter()
                .filter(|u| u.lamp.is_some())
                .map(|u| (u.play.source, &u.play.chart))
                .collect::<HashSet<_>>()
                .len();
        }
        let day = |play: &Play| play.at.and_then(japan_time).map(|time| time.date_naive());
        let rows = eligible
            .iter()
            .copied()
            .filter(|play| play.kind != Kind::Snapshot && day(play) == Some(self.date))
            .collect::<Vec<_>>();
        let previous_record = eligible
            .iter()
            .filter(|play| play.kind != Kind::Snapshot)
            .filter_map(|play| day(play))
            .filter(|date| *date < self.date)
            .max();
        let mut controls = row()
            .flex_wrap()
            .gap_2()
            .child(
                button(
                    "include-first",
                    0,
                    format!(
                        "{}  {}",
                        if self.config.review_include_first {
                            "✓"
                        } else {
                            "□"
                        },
                        self.t("初回記録を更新に含める")
                    ),
                    self.config.review_include_first,
                )
                .on_click(cx.listener(|state, _, _, cx| {
                    state.config.review_include_first = !state.config.review_include_first;
                    state.persist_preferences();
                    cx.notify();
                })),
            )
            .child(
                button("date", 0, self.t("前日"), false).on_click(cx.listener(
                    |state, _, _, cx| {
                        if let Some(date) = state.date.checked_sub_days(Days::new(1)) {
                            state.date = date;
                            state.page = 0;
                            cx.notify();
                        }
                    },
                )),
            )
            .child(
                div()
                    .px_2()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(self.date.format("%Y/%m/%d").to_string()),
            );
        if self.date < today() {
            controls = controls.child(button("date", 1, self.t("翌日"), false).on_click(
                cx.listener(|state, _, _, cx| {
                    if let Some(date) = state.date.checked_add_days(Days::new(1)) {
                        state.date = date;
                        state.page = 0;
                        cx.notify();
                    }
                }),
            ));
        }
        controls = controls.child(
            button("date", 2, self.t("今日"), self.date == today()).on_click(cx.listener(
                |state, _, _, cx| {
                    state.date = today();
                    state.page = 0;
                    cx.notify();
                },
            )),
        );
        if let Some(date) = previous_record {
            controls = controls.child(
                button(
                    "date",
                    3,
                    self.config.language.format(
                        "前回の記録  {date}",
                        &[("date", &date.format("%m/%d").to_string())],
                    ),
                    false,
                )
                .on_click(cx.listener(move |state, _, _, cx| {
                    state.date = date;
                    state.page = 0;
                    cx.notify();
                })),
            );
        }
        let mut body = column()
            .gap_5()
            .child(controls)
            .child(self.filters(false, cx))
            .child(
                row().flex_wrap().gap_3().children(
                    [
                        ("保存されたプレー", summary.attempts),
                        ("記録更新ログ", summary.updates),
                        ("履歴上の初プレー譜面", summary.new_charts),
                        ("スコア更新譜面", summary.score_improvements),
                        ("ランプ更新譜面", summary.lamp_improvements),
                    ]
                    .into_iter()
                    .map(|(label, count)| {
                        panel()
                            .min_w(px(142.))
                            .flex_1()
                            .px_4()
                            .py_3()
                            .child(muted(self.t(label)))
                            .child(
                                div()
                                    .text_size(px(27.))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(count.to_string()),
                            )
                    }),
                ),
            )
            .child(
                row()
                    .gap_2()
                    .children([false, true].into_iter().map(|grouped| {
                        button(
                            "review-view",
                            usize::from(grouped),
                            self.t(if grouped { "更新別" } else { "プレー順" }),
                            self.review_updates == grouped,
                        )
                        .on_click(cx.listener(move |state, _, _, cx| {
                            state.review_updates = grouped;
                            state.page = 0;
                            cx.notify();
                        }))
                    })),
            );
        if self.review_updates {
            for (label, kind) in [("スコア更新", 0), ("クリア更新", 1), ("ミス数更新", 2)]
            {
                let selected = updates
                    .iter()
                    .filter(|update| match kind {
                        0 => update.score.is_some(),
                        1 => update.lamp.is_some(),
                        _ => update.misses.is_some(),
                    })
                    .map(|update| update.play)
                    .collect::<Vec<_>>();
                body = body
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(self.t(label)),
                    )
                    .child(self.play_list(&selected, false, Some(&updates), cx));
            }
        } else {
            body = body.child(self.play_list(&rows, false, Some(&updates), cx));
        }
        body
    }

    fn history(&self, cx: &mut Context<Self>) -> Div {
        let rows = self
            .data
            .plays
            .iter()
            .filter(|play| {
                self.bmz_history.matches(self.filter, play)
                    && (!self.only_attempts || play.kind == Kind::Attempt)
            })
            .collect::<Vec<_>>();
        column()
            .gap_4()
            .child(self.filters(false, cx))
            .when(self.filter == Filter::Game(Source::Bmz), |body| {
                body.child(self.bmz_filters(false, cx))
            })
            .child(
                row()
                    .gap_3()
                    .child(
                        button("attempts", 0, self.t("プレーのみ"), self.only_attempts).on_click(
                            cx.listener(|state, _, _, cx| {
                                state.only_attempts = !state.only_attempts;
                                state.page = 0;
                                cx.notify();
                            }),
                        ),
                    )
                    .child(muted(
                        self.config
                            .language
                            .format("{count} 件", &[("count", &rows.len().to_string())]),
                    )),
            )
            .child(self.play_list(&rows, true, None, cx))
    }

    fn play_list(
        &self,
        plays: &[&Play],
        dates: bool,
        updates: Option<&[DailyUpdate<'_>]>,
        cx: &mut Context<Self>,
    ) -> Div {
        if plays.is_empty() {
            return panel().p_5().child(muted(self.t(if self.loading {
                "ゲームの記録を読み込んでいます。"
            } else {
                "該当するプレー・記録更新はありません。"
            })));
        }
        let pages = plays.len().div_ceil(PAGE_SIZE);
        let page = self.page.min(pages - 1);
        let grouped = !dates && self.review_updates && updates.is_some();
        let visible = if grouped {
            plays
        } else {
            &plays[page * PAGE_SIZE..((page + 1) * PAGE_SIZE).min(plays.len())]
        };
        let mut selected_tables = self
            .config
            .history_tables
            .iter()
            .cloned()
            .collect::<BTreeSet<_>>();
        if selected_tables.is_empty() && !self.config.history_table.is_empty() {
            selected_tables.insert(self.config.history_table.clone());
        }
        let levels = history_levels(visible, &self.data.charts, &selected_tables);
        column()
            .gap_3()
            .when(!grouped, |body| {
                body.child(pagination(page, pages, false, self.config.language, cx))
            })
            .child(
                panel()
                    .child(
                        row()
                            .px_4()
                            .py_2()
                            .gap_3()
                            .border_b_1()
                            .border_color(rgb(LINE))
                            .child(
                                div()
                                    .w(px(if dates { HISTORY_DATE_WIDTH } else { 47. }))
                                    .flex_shrink_0(),
                            )
                            .child(
                                muted(self.t("難易度表"))
                                    .w(px(HISTORY_LEVEL_WIDTH))
                                    .flex_shrink_0(),
                            )
                            .child(muted(self.t("曲名")).flex_1()),
                    )
                    .children(visible.iter().map(|play| {
                        let at = play.at.and_then(japan_time).map_or_else(
                            || "—".to_owned(),
                            |time| {
                                time.format(if dates { "%Y/%m/%d %H:%M" } else { "%H:%M" })
                                    .to_string()
                            },
                        );
                        let metric = play.metric().map_or_else(
                            || "—".to_owned(),
                            |score| {
                                if matches!(play.source, Source::Ksm | Source::Osu) {
                                    format!("{score:.0}")
                                } else {
                                    format!("{score:.2}%")
                                }
                            },
                        );
                        let lang = self.config.language;
                        let lamp = play.lamp.as_ref().map_or("—", |lamp| lang.text(&lamp.name));
                        let metadata = [
                            play.source.label(),
                            &play.artist,
                            if dates && play.source == Source::Ksm {
                                ""
                            } else {
                                &play.mode
                            },
                            if !dates && play.source == Source::Djmax {
                                &play.variant
                            } else {
                                ""
                            },
                            "",
                            if dates && play.kind == Kind::Attempt {
                                ""
                            } else {
                                self.t(play.kind.label())
                            },
                            play.bmz_rule.map_or("", BmzRule::label),
                            play.bmz_input.map_or("", |input| self.t(input.label())),
                        ]
                        .into_iter()
                        .filter(|part| !part.is_empty())
                        .collect::<Vec<_>>()
                        .join("  ·  ");
                        let mut details = column()
                            .min_w_0()
                            .flex_1()
                            .child(div().truncate().child(play.title.clone()))
                            .child(muted(metadata).truncate());
                        let options = if !play.options.is_empty() {
                            &play.options
                        } else if play.source != Source::Djmax && !play.variant.is_empty() {
                            &play.variant
                        } else {
                            self.t("不明")
                        };
                        details =
                            details.child(muted(lang.format(
                                "オプション  {options}",
                                &[("options", lang.text(options))],
                            )));
                        if let Some(update) = updates.and_then(|items| {
                            items.iter().find(|item| std::ptr::eq(item.play, *play))
                        }) {
                            let mut changes = Vec::new();
                            if let Some((old, new)) = update.score {
                                let format_score = |value: f64| {
                                    if matches!(play.source, Source::Ksm | Source::Osu) {
                                        format!("{value:.0}")
                                    } else {
                                        format!("{value:.2}%")
                                    }
                                };
                                changes.push(format!(
                                    "{}  {} → {}",
                                    self.t("スコア更新"),
                                    old.map_or_else(|| self.t("未記録").to_owned(), format_score),
                                    format_score(new)
                                ));
                            }
                            if let Some((old, new)) = update.lamp {
                                changes.push(format!(
                                    "{}  {} → {}",
                                    self.t("クリア更新"),
                                    old.map_or(self.t("未記録"), |lamp| lang.text(&lamp.name)),
                                    lang.text(&new.name)
                                ));
                            }
                            if let Some((old, new)) = update.misses {
                                changes.push(format!(
                                    "{}  {} → {new}",
                                    self.t("ミス数更新"),
                                    old.map_or_else(
                                        || self.t("未記録").to_owned(),
                                        |value| value.to_string()
                                    )
                                ));
                            }
                            details = details.children(changes.into_iter().map(muted));
                        }
                        row()
                            .px_4()
                            .py_3()
                            .gap_3()
                            .border_b_1()
                            .border_color(rgb(LINE))
                            .child(
                                muted(at)
                                    .w(px(if dates { HISTORY_DATE_WIDTH } else { 47. }))
                                    .flex_shrink_0(),
                            )
                            .child({
                                let table_levels =
                                    levels.get(&history_key(play.source, &play.chart));
                                let mut difficulty = row()
                                    .flex_wrap()
                                    .gap_x_2()
                                    .gap_y_1()
                                    .w(px(HISTORY_LEVEL_WIDTH))
                                    .flex_shrink_0();
                                difficulty = if let Some(table_levels) = table_levels {
                                    difficulty.children(table_levels.iter().cloned().map(muted))
                                } else {
                                    difficulty.child(muted("—"))
                                };
                                difficulty
                            })
                            .child(details)
                            .child(div().w(px(90.)).flex_shrink_0().text_right().child(metric))
                            .child(
                                muted(lamp.to_owned())
                                    .w(px(104.))
                                    .flex_shrink_0()
                                    .text_right(),
                            )
                    })),
            )
    }

    fn statistics(&self, cx: &mut Context<Self>) -> Div {
        let mut tables = BTreeSet::new();
        let mut modes = BTreeSet::new();
        for chart in self
            .data
            .charts
            .iter()
            .filter(|chart| self.stats_filter.matches(chart.source))
        {
            if !chart.table.is_empty() {
                tables.insert(chart.table.as_str());
            }
            if !chart.mode.is_empty() {
                modes.insert(chart.mode.as_str());
            }
        }
        for play in self
            .data
            .plays
            .iter()
            .filter(|play| self.bmz_stats.matches(self.stats_filter, play))
        {
            if !play.mode.is_empty() {
                modes.insert(play.mode.as_str());
            }
        }
        let table = if tables.contains(self.table.as_str()) {
            &self.table
        } else {
            ""
        };
        let mode = if modes.contains(self.mode.as_str()) {
            &self.mode
        } else {
            ""
        };
        let levels = stats::difficulties(
            &self.data.charts,
            &self.data.plays,
            self.stats_filter,
            self.bmz_stats,
            table,
            mode,
        );
        let mut body = column().gap_4().child(self.filters(true, cx));
        if self.stats_filter == Filter::Game(Source::Bmz) {
            body = body.child(self.bmz_filters(true, cx));
        }
        if self.stats_filter == Filter::Game(Source::Ksm) {
            body = body.child(muted(
                self.t("KSM のミス数は、フルコンボとパーフェクトを記録した譜面が対象です。"),
            ));
        }
        if !tables.is_empty() {
            let title = if table.is_empty() {
                self.t("ゲーム内難易度")
            } else {
                table
            };
            body = body.child(
                row().gap_3().child(muted(self.t("難易度表"))).child(
                    button(
                        "choose-table",
                        0,
                        format!("{title}  ▾"),
                        self.choosing_table,
                    )
                    .on_click(cx.listener(|state, _, _, cx| {
                        state.choosing_table = !state.choosing_table;
                        cx.notify();
                    })),
                ),
            );
        }
        if self.choosing_table && !tables.is_empty() {
            body = body.child(
                row().flex_wrap().gap_2().children(
                    std::iter::once("")
                        .chain(tables)
                        .enumerate()
                        .map(|(index, name)| {
                            let value = name.to_owned();
                            let label = if name.is_empty() {
                                self.t("ゲーム内難易度").into()
                            } else {
                                value.clone()
                            };
                            button("table", index, label, name == table).on_click(cx.listener(
                                move |state, _, _, cx| {
                                    state.table.clone_from(&value);
                                    state.config.stats_table.clone_from(&value);
                                    state.choosing_table = false;
                                    state.expanded = None;
                                    state.level_page = 0;
                                    state.persist_preferences();
                                    cx.notify();
                                },
                            ))
                        }),
                ),
            );
        }
        if !modes.is_empty() {
            body = body.child(
                row().flex_wrap().gap_2().children(
                    std::iter::once("")
                        .chain(modes)
                        .enumerate()
                        .map(|(index, name)| {
                            let value = name.to_owned();
                            let label = if name.is_empty() {
                                self.t("全モード").into()
                            } else {
                                value.clone()
                            };
                            button("mode", index, label, name == mode).on_click(cx.listener(
                                move |state, _, _, cx| {
                                    state.mode.clone_from(&value);
                                    state.config.stats_mode.clone_from(&value);
                                    state.expanded = None;
                                    state.level_page = 0;
                                    state.persist_preferences();
                                    cx.notify();
                                },
                            ))
                        }),
                ),
            );
        }
        if levels.is_empty() {
            return body.child(
                panel()
                    .p_5()
                    .child(muted(self.t("この条件で集計できる譜面はありません。"))),
            );
        }
        let pages = levels.len().div_ceil(PAGE_SIZE);
        let page = self.level_page.min(pages - 1);
        let mut list = panel().child(
            row()
                .px_4()
                .py_3()
                .gap_4()
                .child(muted(self.t("難易度")).w(px(120.)).flex_shrink_0())
                .child(muted(self.t("平均ベスト")).w(px(105.)).flex_shrink_0())
                .child(muted(self.t("平均最小ミス率")).w(px(113.)).flex_shrink_0())
                .child(muted(self.t("最高ランプの分布")).flex_1()),
        );
        for (index, level) in levels
            .iter()
            .enumerate()
            .skip(page * PAGE_SIZE)
            .take(PAGE_SIZE)
        {
            let selected = self.expanded.as_deref() == Some(level.level.as_str());
            let name = level.level.clone();
            let display_level = self.config.language.text(&name);
            let total = level.charts.len();
            let bar = row()
                .h(px(9.))
                .w_full()
                .overflow_hidden()
                .rounded_full()
                .children(level.lamps.iter().rev().map(|((rank, _), count)| {
                    div()
                        .h_full()
                        .flex_shrink_0()
                        .w(relative(*count as f32 / total as f32))
                        .bg(rgb(lamp_color(*rank)))
                }));
            let labels =
                row()
                    .flex_wrap()
                    .gap_x_3()
                    .gap_y_1()
                    .children(level.lamps.iter().rev().map(|((rank, name), count)| {
                        row()
                            .gap_1()
                            .child(div().size(px(8.)).rounded_sm().bg(rgb(lamp_color(*rank))))
                            .child(muted(format!(
                                "{} {count} ({:.0}%)",
                                self.config.language.text(name),
                                *count as f64 * 100.0 / total as f64
                            )))
                    }));
            list = list.child(
                row()
                    .id(("level", index))
                    .cursor_pointer()
                    .hover(|item| item.bg(rgb(LINE)))
                    .px_4()
                    .py_3()
                    .gap_4()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .child(div().w(px(120.)).flex_shrink_0().child(format!(
                        "{}  {}",
                        if selected { "−" } else { "+" },
                        display_level
                    )))
                    .child(
                        div()
                            .w(px(105.))
                            .flex_shrink_0()
                            .text_color(rgb(ACCENT))
                            .child(level.average.map_or_else(
                                || "—".into(),
                                |score| self.stats_filter.metric(score),
                            )),
                    )
                    .child(
                        column()
                            .w(px(113.))
                            .flex_shrink_0()
                            .child(div().text_color(rgb(ACCENT)).child(
                                level.average_min_miss_percentage.map_or_else(
                                    || "—".into(),
                                    |percentage| format!("{percentage:.2}%"),
                                ),
                            ))
                            .when(level.miss_charts > 0, |cell| {
                                cell.child(muted(self.config.language.format(
                                    "{count} 譜面",
                                    &[("count", &level.miss_charts.to_string())],
                                )))
                            }),
                    )
                    .child(column().flex_1().min_w_0().gap_2().child(bar).child(labels))
                    .on_click(cx.listener(move |state, _, _, cx| {
                        state.expanded = if selected { None } else { Some(name.clone()) };
                        state.chart_page = 0;
                        cx.notify();
                    })),
            );
            if selected {
                let pages = total.div_ceil(PAGE_SIZE);
                let page = self.chart_page.min(pages - 1);
                list = list.child(
                    column()
                        .bg(rgb(BG))
                        .px_5()
                        .py_3()
                        .gap_2()
                        .children(
                            level
                                .charts
                                .iter()
                                .skip(page * PAGE_SIZE)
                                .take(PAGE_SIZE)
                                .map(|chart| {
                                    row()
                                        .gap_3()
                                        .py_1()
                                        .child(
                                            column()
                                                .flex_1()
                                                .min_w_0()
                                                .child(
                                                    div().truncate().child(chart.title.to_owned()),
                                                )
                                                .child(muted(chart.artist.to_owned()).truncate()),
                                        )
                                        .child(div().w(px(91.)).text_right().child(
                                            chart.score.map_or_else(
                                                || "—".into(),
                                                |score| self.stats_filter.metric(score),
                                            ),
                                        ))
                                        .child(
                                            muted(format!(
                                                "{}  {}",
                                                self.t("最小ミス率"),
                                                chart.min_miss_percentage.map_or_else(
                                                    || "—".into(),
                                                    |percentage| format!("{percentage:.2}%"),
                                                )
                                            ))
                                            .w(px(113.))
                                            .text_right(),
                                        )
                                        .child(
                                            muted(
                                                self.config
                                                    .language
                                                    .text(chart.lamp.map_or_else(
                                                        || {
                                                            if chart.played {
                                                                "ランプ不明"
                                                            } else {
                                                                "未記録"
                                                            }
                                                        },
                                                        |lamp| lamp.name.as_str(),
                                                    ))
                                                    .to_owned(),
                                            )
                                            .w(px(115.))
                                            .text_right(),
                                        )
                                }),
                        )
                        .child(pagination(page, pages, true, self.config.language, cx)),
                );
            }
        }
        let mut controls = row().gap_2();
        if page > 0 {
            controls = controls.child(
                button("level-pages", 0, self.t("前の難易度ページ"), false).on_click(cx.listener(
                    move |state, _, _, cx| {
                        state.level_page = page - 1;
                        state.expanded = None;
                        cx.notify();
                    },
                )),
            );
        }
        if pages > 1 {
            controls = controls.child(muted(page_label(self.config.language, page, pages)));
        }
        if page + 1 < pages {
            controls = controls.child(
                button("level-pages", 1, self.t("次の難易度ページ"), false).on_click(cx.listener(
                    move |state, _, _, cx| {
                        state.level_page = page + 1;
                        state.expanded = None;
                        cx.notify();
                    },
                )),
            );
        }
        body.child(controls).child(list)
    }

    fn settings(&self, cx: &mut Context<Self>) -> Div {
        let active_language = self.config.language;
        let mut table_choices = self
            .data
            .charts
            .iter()
            .filter(|chart| !chart.table.is_empty() && chart.table != "BMS Search")
            .map(|chart| chart.table.clone())
            .collect::<BTreeSet<_>>();
        if !self.config.history_table.is_empty() {
            table_choices.insert(self.config.history_table.clone());
        }
        for table in &self.config.history_tables {
            table_choices.insert(table.clone());
        }
        let all_history_tables =
            self.config.history_tables.is_empty() && self.config.history_table.is_empty();
        let mut selected_history_tables = self
            .config
            .history_tables
            .iter()
            .cloned()
            .collect::<BTreeSet<_>>();
        if selected_history_tables.is_empty() && !self.config.history_table.is_empty() {
            selected_history_tables.insert(self.config.history_table.clone());
        }
        let mut body = column().gap_4().child(
            panel()
                .p_4()
                .gap_3()
                .child(
                    row()
                        .flex_wrap()
                        .gap_2()
                        .child(muted(self.t("言語")))
                        .children(Language::ALL.into_iter().enumerate().map(
                            |(index, language)| {
                                button(
                                    "language",
                                    index,
                                    language.label(),
                                    language == active_language,
                                )
                                .on_click(cx.listener(
                                    move |state, _, _, cx| {
                                        state.config.language = language;
                                        state.ui_error = None;
                                        cx.notify();
                                    },
                                ))
                            },
                        )),
                )
                .child(
                    row().child(
                        button(
                            "auto-start",
                            0,
                            format!(
                                "{}  {}",
                                if self.auto_start == Some(true) {
                                    "✓"
                                } else {
                                    "□"
                                },
                                self.t("Windows 起動時に起動")
                            ),
                            self.auto_start == Some(true),
                        )
                        .on_click(cx.listener(|state, _, _, cx| {
                            let enable = state.auto_start != Some(true);
                            match startup::set_enabled(enable) {
                                Ok(()) => {
                                    state.auto_start = Some(enable);
                                    state.ui_error = None;
                                }
                                Err(error) => {
                                    state.ui_error = Some(state.config.language.format(
                                        "起動設定を変更できませんでした。{error}",
                                        &[("error", &format!("{error:#}"))],
                                    ));
                                }
                            }
                            cx.notify();
                        })),
                    ),
                )
                .child(
                    column()
                        .gap_2()
                        .child(muted(self.t("履歴に表示する難易度表")))
                        .child(
                            row().flex_wrap().gap_2().children(
                                std::iter::once(String::new())
                                    .chain(table_choices.iter().cloned())
                                    .enumerate()
                                    .map(|(index, table)| {
                                        let label = if table.is_empty() {
                                            self.t("すべての難易度表").to_owned()
                                        } else {
                                            table.clone()
                                        };
                                        let selected = if table.is_empty() {
                                            all_history_tables
                                        } else {
                                            all_history_tables
                                                || selected_history_tables.contains(&table)
                                        };
                                        button("history-table", index, label, selected).on_click(
                                            cx.listener(move |state, _, _, cx| {
                                                if table.is_empty() {
                                                    state.config.history_tables.clear();
                                                    state.config.history_table.clear();
                                                } else {
                                                    let select_all = state
                                                        .config
                                                        .history_tables
                                                        .is_empty()
                                                        && state.config.history_table.is_empty();
                                                    if select_all {
                                                        state.config.history_tables =
                                                            vec![table.clone()];
                                                    } else {
                                                        if state.config.history_tables.is_empty()
                                                            && !state
                                                                .config
                                                                .history_table
                                                                .is_empty()
                                                        {
                                                            state.config.history_tables =
                                                                vec![state
                                                                    .config
                                                                    .history_table
                                                                    .clone()];
                                                            state.config.history_table.clear();
                                                        }
                                                        if state
                                                            .config
                                                            .history_tables
                                                            .contains(&table)
                                                        {
                                                            state
                                                                .config
                                                                .history_tables
                                                                .retain(|item| item != &table);
                                                        } else {
                                                            state
                                                                .config
                                                                .history_tables
                                                                .push(table.clone());
                                                        }
                                                    }
                                                }
                                                state.persist_preferences();
                                                cx.notify();
                                            }),
                                        )
                                    }),
                            ),
                        ),
                ),
        );
        if self.config != self.saved {
            body = body.child(row().child(
                button("save", 0, self.t("設定を保存して再読み込み"), true).on_click(cx.listener(
                    |state, _, _, cx| {
                        state.loading = state
                            .commands
                            .send(Command::Configure(Box::new(state.config.clone())))
                            .is_ok();
                        cx.notify();
                    },
                )),
            ));
        }
        for (index, source) in Source::ALL.into_iter().enumerate() {
            let field = PathField::Game(source);
            let path = field.path(&self.config);
            let mut item = panel()
                .p_4()
                .gap_2()
                .child(
                    row()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(source.label()),
                        )
                        .child(
                            button("path", index, self.t("フォルダーを選択"), false).on_click(
                                cx.listener(move |state, _, window, cx| {
                                    pick_path(field, state.config.language, window, cx)
                                }),
                            ),
                        ),
                )
                .child(muted(path.display().to_string()));
            if let Some(profile) = profiles(&self.config, source) {
                let selected = match source {
                    Source::Bmz => &self.config.bmz_profile,
                    Source::Beatoraja => &self.config.beatoraja_profile,
                    Source::Ksm => &self.config.ksm_profile,
                    _ => unreachable!(),
                };
                item = item.child(
                    row()
                        .flex_wrap()
                        .gap_2()
                        .child(muted(self.t("プロフィール")))
                        .children(profile.into_iter().enumerate().map(|(idx, name)| {
                            let value = name.clone();
                            button("profile", index * 1000 + idx, name, &value == selected)
                                .on_click(cx.listener(move |state, _, _, cx| {
                                    match source {
                                        Source::Bmz => state.config.bmz_profile.clone_from(&value),
                                        Source::Beatoraja => {
                                            state.config.beatoraja_profile.clone_from(&value)
                                        }
                                        Source::Ksm => state.config.ksm_profile.clone_from(&value),
                                        _ => {}
                                    }
                                    cx.notify();
                                }))
                        })),
                );
            }
            if source == Source::Djmax {
                item = item
                    .child(
                        row()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                button(
                                    "capture",
                                    0,
                                    self.t(if self.config.djmax_capture {
                                        "結果画面 OCR オン"
                                    } else {
                                        "結果画面 OCR オフ"
                                    }),
                                    self.config.djmax_capture,
                                )
                                .on_click(cx.listener(
                                    |state, _, _, cx| {
                                        state.config.djmax_capture = !state.config.djmax_capture;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                button(
                                    "screenshots",
                                    0,
                                    self.t("Steam スクリーンショットのフォルダー"),
                                    false,
                                )
                                .on_click(cx.listener(
                                    |state, _, window, cx| {
                                        pick_path(
                                            PathField::Screenshots,
                                            state.config.language,
                                            window,
                                            cx,
                                        )
                                    },
                                )),
                            ),
                    )
                    .child(muted(self.config.djmax_screenshots.display().to_string()));
            }
            if let Some(status) = self.data.status.get(&source) {
                item = item.child(muted(active_language.format(
                    "取り込み済み  {plays} 件 / 譜面情報  {charts} 件",
                    &[
                        ("plays", &status.records.to_string()),
                        ("charts", &status.charts.to_string()),
                    ],
                )));
                if let Some(error) = &status.error {
                    item = item.child(
                        div()
                            .text_color(rgb(0xffa99e))
                            .child(active_language.notice(error).into_owned()),
                    );
                }
                item = item.children(
                    status
                        .notices
                        .iter()
                        .map(|notice| muted(active_language.notice(notice).into_owned())),
                );
            }
            body = body.child(item);
        }
        body
    }
}

impl Render for Dashboard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let description = match self.tab {
            Tab::Review => "ゲームを閉じると、日本時間の当日分を更新します。",
            Tab::History => "保存されたプレー、自己ベスト、記録更新",
            Tab::Stats => "譜面ごとのベストスコア、最小ミス率、最高ランプを集計します。",
            Tab::Settings => "言語、Windows 起動時の動作、ゲームの保存先",
        };
        let mut content = column().gap_5().w_full().max_w(px(1320.)).child(
            column()
                .gap_1()
                .child(
                    div()
                        .text_size(px(32.))
                        .font_weight(gpui::FontWeight::BOLD)
                        .child(self.t(self.tab.title())),
                )
                .child(muted(self.t(description))),
        );
        if let Some(error) = self.ui_error.as_ref().or(self.data.error.as_ref()) {
            content = content.child(
                panel()
                    .p_3()
                    .text_color(rgb(0xffa99e))
                    .child(self.config.language.notice(error).into_owned()),
            );
        }
        content = content.child(match self.tab {
            Tab::Review => self.review(cx),
            Tab::History => self.history(cx),
            Tab::Stats => self.statistics(cx),
            Tab::Settings => self.settings(cx),
        });
        div()
            .flex()
            .size_full()
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .font_family(self.config.language.font())
            .text_size(px(15.))
            .child(self.sidebar(cx))
            .child(
                div()
                    .id(self.tab.title())
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .overflow_y_scroll()
                    .px_7()
                    .py_6()
                    .child(content),
            )
    }
}

fn history_key(source: Source, chart: &str) -> (Source, &str) {
    (if source.is_bms() { Source::Bmz } else { source }, chart)
}

fn history_levels<'a>(
    visible: &[&'a Play],
    charts: &'a [Chart],
    selected_tables: &BTreeSet<String>,
) -> HashMap<(Source, &'a str), BTreeSet<String>> {
    let wanted = visible
        .iter()
        .map(|play| history_key(play.source, &play.chart))
        .collect::<HashSet<_>>();
    let mut result = HashMap::<_, BTreeSet<_>>::new();
    for chart in charts.iter().filter(|chart| {
        !chart.table.is_empty()
            && chart.table != "BMS Search"
            && (selected_tables.is_empty() || selected_tables.contains(&chart.table))
    }) {
        let key = history_key(chart.source, &chart.id);
        let level = chart.level.trim();
        if !wanted.contains(&key) || level.is_empty() {
            continue;
        }
        let symbol = chart.symbol.trim();
        let label = if symbol.is_empty() || level.starts_with(symbol) {
            level.to_owned()
        } else {
            format!("{symbol}{level}")
        };
        result.entry(key).or_default().insert(label);
    }
    result
}

#[derive(Clone, Copy)]
enum PathField {
    Game(Source),
    Screenshots,
}

impl PathField {
    fn path(self, config: &Config) -> &PathBuf {
        match self {
            Self::Game(Source::Bmz) => &config.bmz,
            Self::Game(Source::Beatoraja) => &config.beatoraja,
            Self::Game(Source::Ksm) => &config.ksm,
            Self::Game(Source::Osu) => &config.osu,
            Self::Game(Source::Djmax) => &config.djmax,
            Self::Game(Source::Rizu) => &config.rizu,
            Self::Screenshots => &config.djmax_screenshots,
        }
    }

    fn set(self, config: &mut Config, path: PathBuf) {
        match self {
            Self::Game(Source::Bmz) => config.bmz = path,
            Self::Game(Source::Beatoraja) => config.beatoraja = path,
            Self::Game(Source::Ksm) => config.ksm = path,
            Self::Game(Source::Osu) => config.osu = path,
            Self::Game(Source::Djmax) => config.djmax = path,
            Self::Game(Source::Rizu) => config.rizu = path,
            Self::Screenshots => config.djmax_screenshots = path,
        }
    }
}

fn pick_path(field: PathField, language: Language, window: &Window, cx: &mut Context<Dashboard>) {
    let result = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(language.text("フォルダーを選択").into()),
    });
    cx.spawn_in(window, async move |this, cx| {
        if let Ok(result) = result.await {
            let _ = this.update_in(cx, |state, _, cx| {
                match result {
                    Ok(Some(paths)) => {
                        if let Some(path) = paths.into_iter().next() {
                            field.set(&mut state.config, path);
                            state.ui_error = None;
                        }
                    }
                    Ok(None) => {}
                    Err(error) => {
                        state.ui_error = Some(state.config.language.format(
                            "フォルダーを選択できませんでした。{error}",
                            &[("error", &format!("{error:#}"))],
                        ))
                    }
                }
                cx.notify();
            });
        }
    })
    .detach();
}

fn profiles(config: &Config, source: Source) -> Option<Vec<String>> {
    let root = match source {
        Source::Bmz => {
            let portable = config.bmz.join("profiles");
            if portable.is_dir() {
                portable
            } else {
                PathBuf::from(std::env::var_os("APPDATA")?)
                    .join("BMZ Player")
                    .join("profiles")
            }
        }
        Source::Beatoraja => config.beatoraja.join("player"),
        Source::Ksm => config.ksm.join("score"),
        _ => return None,
    };
    let mut names = std::fs::read_dir(root)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    names.sort();
    (!names.is_empty()).then_some(names)
}

fn page_label(language: Language, page: usize, pages: usize) -> String {
    language.format(
        "{page} / {pages} ページ",
        &[
            ("page", &(page + 1).to_string()),
            ("pages", &pages.to_string()),
        ],
    )
}

fn pagination(
    page: usize,
    pages: usize,
    charts: bool,
    language: Language,
    cx: &mut Context<Dashboard>,
) -> Div {
    let mut controls = row().gap_2();
    if pages <= 1 {
        return controls;
    }
    let id = if charts { "chart-pages" } else { "play-pages" };
    if page > 0 {
        controls = controls.child(button(id, 0, language.text("前のページ"), false).on_click(
            cx.listener(move |state, _, _, cx| {
                if charts {
                    state.chart_page = page - 1;
                } else {
                    state.page = page - 1;
                }
                cx.notify();
            }),
        ));
    }
    controls = controls.child(muted(page_label(language, page, pages)));
    if page + 1 < pages {
        controls = controls.child(button(id, 1, language.text("次のページ"), false).on_click(
            cx.listener(move |state, _, _, cx| {
                if charts {
                    state.chart_page = page + 1;
                } else {
                    state.page = page + 1;
                }
                cx.notify();
            }),
        ));
    }
    controls
}

fn column() -> Div {
    div().flex().flex_col()
}

fn row() -> Div {
    div().flex().items_center()
}

fn panel() -> Div {
    column()
        .bg(rgb(PANEL))
        .rounded_lg()
        .border_1()
        .border_color(rgb(LINE))
        .overflow_hidden()
}

fn muted(label: impl Into<gpui::SharedString>) -> Div {
    div()
        .text_color(rgb(MUTED))
        .text_size(px(13.))
        .child(label.into())
}

fn button(
    group: &'static str,
    index: usize,
    label: impl Into<gpui::SharedString>,
    active: bool,
) -> Stateful<Div> {
    div()
        .id((group, index))
        .cursor_pointer()
        .rounded_md()
        .border_1()
        .border_color(rgb(if active { ACCENT } else { LINE }))
        .bg(rgb(if active { 0x243b38 } else { PANEL }))
        .text_color(rgb(if active { ACCENT } else { TEXT }))
        .px_3()
        .py_2()
        .text_size(px(13.))
        .hover(|element| element.bg(rgb(LINE)))
        .child(label.into())
}

fn lamp_color(rank: i32) -> u32 {
    match rank {
        -2 => 0x3a4353,
        -1 => 0x626c83,
        0 => 0x868b9b,
        1 => 0xe18791,
        2 => 0xa87ddd,
        3 => 0x72acbf,
        4 => 0x73c69c,
        5 => 0x6f94db,
        6 => 0xdd875e,
        7 => 0xe2af68,
        _ => 0xf5dc9c,
    }
}
