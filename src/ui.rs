mod explore;
mod text_entry;
mod streaming;
mod input_activity;
mod review;
use crate::{
    i18n::Language,
    image_export::{self, ImageData, StatsImageRow, StatsLamp},
    model::{
        japan_time, today, updates_for_range, BmzInput, BmzRule, Chart, Config, DailyUpdate, Kind,
        OrajaMode, Play, ReviewRange, ReviewSection, SdvxMode, Source, StatsGame,
    },
    sdvx_reports, startup,
    stats::{self, BmzFilter, Filter},
    theme::{ImagePalette, ThemeColor, BG, LINE, MUTED, PANEL, TEXT},
    worker::{self, Command, Data},
};
use chrono::NaiveDate;
use gpui::{
    canvas, div, point, prelude::*, px, relative, rgb, size, Animation, AnimationExt, App,
    Application, Bounds, Context, Div, FocusHandle, PathBuilder, PathPromptOptions, Stateful, TitlebarOptions,
    Window, WindowBounds, WindowOptions,
};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::PathBuf,
    sync::mpsc::{Receiver, Sender, TryRecvError},
    time::Duration,
};

// GPUI constructs and paints dashboard elements on its UI thread.
thread_local! {
    static LIGHT_THEME: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl ThemeColor {
    fn color(self) -> gpui::Rgba {
        rgb(self.value(LIGHT_THEME.get()))
    }
}

const SIDEBAR: ThemeColor = ThemeColor(0x151b28, 0xeaf0f5);
const ACCENT: ThemeColor = ThemeColor(0xa8eac9, 0x11603f);
const ACTIVE: ThemeColor = ThemeColor(0x243b38, 0xdaf1e4);
const ERROR: ThemeColor = ThemeColor(0xffa99e, 0xa02d24);
const PAGE_SIZE: usize = 40;
const HISTORY_DATE_WIDTH: f32 = 125.;
const HISTORY_LEVEL_WIDTH: f32 = 128.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Review,
    History,
    Stats,
    Sdvx,
    Settings,
}

impl Tab {
    fn title(self) -> &'static str {
        match self {
            Self::Review => "日次振り返り",
            Self::History => "プレー履歴",
            Self::Stats => "難易度別統計",
            Self::Sdvx => "SDVX スコア",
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
    live_input: crate::live_input::LiveInput,
    input_overlay: Option<crate::input_overlay::InputOverlay>,
    binding_group: usize,
    last_input_display: Option<(u64, Option<String>, Option<String>, NaiveDate)>,
    tab: Tab,
    initial_setup: bool,
    setup_step: u8,
    calendar_open: bool,
    calendar_month: NaiveDate,
    section: explore::Section,
    stream_settings: Option<streaming::Draft>,
    focus: FocusHandle,
    editing: Option<explore::Field>,
    text_selection: std::ops::Range<usize>,
    text_marked: Option<std::ops::Range<usize>>,
    history_query: String,
    history_mode: String,
    history_level: String,
    history_lamp: String,
    history_chart: Option<(Source, String, String)>,
    sdvx_query: String,
    from_date: String,
    to_date: String,
    review_date_input: String,
    page_input: String,
    history_sort: explore::Sort,
    sdvx_sort: explore::Sort,
    history_best_only: bool,
    compact_history: bool,
    narrow_window: bool,
    activity_days: u32,
    review_pending: bool,
    feedback: Option<String>,
    date: NaiveDate,
    review_session: Option<(i64, i64)>,
    filter: Filter,
    stats_filter: Filter,
    stats_cache: stats::StatsCache,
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
    sdvx_vf_only: bool,
    review_updates: bool,
    config: Config,
    committed: Config,
    commands: Sender<Command>,
    updates: Receiver<Data>,
    worker_thread: Option<std::thread::JoinHandle<()>>,
    data: Data,
    loading: bool,
    ui_error: Option<String>,
    auto_start: Option<bool>,
    image_results: Receiver<Result<bool, String>>,
    image_sender: Sender<Result<bool, String>>,
    image_status: Option<String>,
    image_busy: bool,
    image_copy: bool,
    csv_busy: bool,
    csv_results: Receiver<Result<(), String>>,
    csv_sender: Sender<Result<(), String>>,
}

impl Drop for Dashboard {
    fn drop(&mut self) {
        self.live_input.stop();
        let _ = self.commands.send(Command::Shutdown);
        if let Some(thread) = self.worker_thread.take() {
            // Give normal shutdown a chance to flush records and close IPC, but
            // do not block the window's destructor indefinitely on an external tool.
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while !thread.is_finished() && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            if thread.is_finished() {
                let _ = thread.join();
            }
        }
    }
}

impl Dashboard {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window);
        let (mut config, first_run) = worker::load_config();
        if config.oraja_mode == OrajaMode::Bmz {
            if let Some(name) = crate::sources::bms::active_bmz_profile(&config.bmz) {
                config.bmz_profile = name;
            }
        }
        let initial_setup = first_run
            && Source::ALL.into_iter().any(|source| {
                let field = if source == Source::Sdvx && config.sdvx_mode == SdvxMode::Capture {
                    PathField::SdvxExe
                } else {
                    PathField::Game(source)
                };
                field.path(&config).as_os_str().is_empty()
            });
        let stats_filter = match config.stats_game {
            StatsGame::Bms => Filter::Bms,
            StatsGame::Game(source) => Filter::Game(source),
        };
        let bmz_stats = BmzFilter {
            rule: config.stats_bmz_rule,
            input: config.stats_bmz_input,
        };
        let live_input = crate::live_input::LiveInput::start();
        let (input_overlay, overlay_error) = if config.input_overlay_enabled {
            match crate::input_overlay::InputOverlay::start(live_input.clone()) {
                Ok(overlay) => (Some(overlay), None),
                Err(e) => (None, Some(format!("OBS: {e}"))),
            }
        } else {
            (None, None)
        };
        let (commands, updates, worker_thread) = worker::start(config.clone());
        let (image_sender, image_results) = std::sync::mpsc::channel();
        let (csv_sender, csv_results) = std::sync::mpsc::channel();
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
            live_input,
            input_overlay,
            binding_group: 0,
            last_input_display: None,
            tab: if initial_setup {
                Tab::Settings
            } else {
                Tab::Review
            },
            initial_setup,
            setup_step: 0,
            calendar_open: false,
            calendar_month: today(),
            section: if initial_setup { explore::Section::Games } else { explore::Section::General },
            stream_settings: None,
            focus,
            editing: None,
            text_selection: 0..0,
            text_marked: None,
            history_query: String::new(),
            history_mode: String::new(),
            history_level: String::new(),
            history_lamp: String::new(),
            history_chart: None,
            sdvx_query: String::new(),
            from_date: String::new(),
            to_date: String::new(),
            review_date_input: String::new(),
            page_input: String::new(),
            history_sort: explore::Sort::Recent,
            sdvx_sort: explore::Sort::Vf,
            history_best_only: false,
            compact_history: false,
            narrow_window: false,
            activity_days: 7,
            review_pending: false,
            feedback: None,
            date: today(),
            review_session: None,
            filter: Filter::All,
            stats_filter,
            stats_cache: stats::StatsCache::default(),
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
            sdvx_vf_only: false,
            review_updates: false,
            worker_thread: Some(worker_thread),
            committed: config.clone(),
            config,
            commands,
            updates,
            data: Data::default(),
            loading: true,
            ui_error: overlay_error,
            auto_start: if initial_setup {
                startup::enabled().ok()
            } else {
                None
            },
            image_results,
            image_sender,
            image_status: None,
            image_busy: false,
            image_copy: false,
            csv_busy: false,
            csv_results,
            csv_sender,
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
                    self.data = data;
                    self.loading = self.data.loading;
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
        while let Ok(result) = self.image_results.try_recv() {
            self.image_busy = false;
            match result {
                Ok(true) => {
                    self.image_status = Some(
                        self.t(if self.image_copy {
                            "画像をコピーしました。"
                        } else {
                            "画像を保存しました。"
                        })
                        .to_owned(),
                    );
                }
                Ok(false) => { self.image_status = None; }
                Err(error) => {
                    self.image_status = Some(
                        self.config
                            .language
                            .format("画像を作成できませんでした: {error}", &[("error", &error)]),
                    );
                }
            }
            received = true;
        }
        while let Ok(result) = self.csv_results.try_recv() {
            self.csv_busy = false;
            match result {
                Ok(()) => self.feedback = Some(self.t("CSV を保存しました。").into()),
                Err(error) => self.ui_error = Some(error),
            }
            received = true;
        }
        if review {
            if self.config.auto_review && !self.initial_setup && self.editing.is_none() && self.tab != Tab::Settings {
                self.open_today_review();
                window.activate_window();
            } else {
                self.review_pending = true;
            }
        }
        self.publish_input_totals();
        if self.tab == Tab::Settings
            || (self.config.raw_counts && matches!(self.tab, Tab::Review | Tab::History))
        {
            let snapshot = self.live_input.snapshot();
            let display = (
                snapshot.counts_total.values().sum(),
                snapshot.learning,
                snapshot.error,
                today(),
            );
            received |= self.last_input_display.as_ref() != Some(&display);
            self.last_input_display = Some(display);
        }
        if received {
            cx.notify();
        }
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        let mut side = column()
            .w(px(if self.narrow_window { 148. } else { 184. }))
            .flex_shrink_0()
            .h_full()
            .bg(SIDEBAR.color())
            .border_r_1()
            .border_color(LINE.color())
            .px_4()
            .py_6()
            .gap_3()
            .child(
                div()
                    .px_2()
                    .mb_4()
                    .text_size(px(24.))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(ACCENT.color())
                    .child("RhythStats"),
            );
        for (index, tab) in [
            Tab::Review,
            Tab::History,
            Tab::Stats,
            Tab::Sdvx,
            Tab::Settings,
        ]
        .into_iter()
        .enumerate()
        {
            side = side.child(
                button("nav", index, self.t(tab.title()), tab == self.tab)
                    .w_full()
                    .on_click(cx.listener(move |state, _, _, cx| {
                        state.switch_tab(tab);
                        if tab == Tab::Settings {
                            state.auto_start = startup::enabled().ok();
                        }
                        cx.notify();
                    })),
            );
        }
        let issues = self.data.status.values().filter(|status| status.error.is_some()).count();
        if issues > 0 {
            side = side.child(button("issues", 0, self.config.language.format("要確認 {count} 件", &[("count", &issues.to_string())]), false)
                .on_click(cx.listener(|state, _, _, cx| {
                    state.switch_tab(Tab::Settings);
                    state.section = explore::Section::Diagnostics;
                    cx.notify();
                })));
        }
        let status = if self.loading {
            "読み込み中"
        } else if self.data.running.is_empty() {
            "ゲームを監視中"
        } else {
            "プレーを検出中"
        };
        let status = row()
            .gap_2()
            .when(self.loading, |row| {
                row.child(self.spinner("sidebar-spinner"))
            })
            .child(muted(self.t(status)));
        let status = column()
            .px_2()
            .gap_1()
            .child(status)
            .children(self.data.running.iter().map(|source| muted(source.label())));
        side.child(div().flex_1()).child(status).child(
            button("refresh", 0, self.t("再読み込み"), false).on_click(cx.listener(
                |state, _, _, cx| {
                    state.request_refresh();
                    cx.notify();
                },
            )),
        )
    }

    fn spinner(&self, id: &'static str) -> impl IntoElement {
        let color = ACCENT.color();
        spinner_canvas(0., color).with_animation(
            id,
            Animation::new(Duration::from_millis(900)).repeat(),
            move |_, progress| spinner_canvas(progress, color),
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
                                        state.save_settings();
                                    }
                                } else {
                                    if state.filter != filter {
                                        state.history_chart = None;
                                    }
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
            self.save_settings();
        } else {
            self.bmz_history = selection;
            self.page = 0;
        }
    }

    fn save_settings(&mut self) -> bool {
        if self.config == self.committed {
            return true;
        }
        if let Err(error) = worker::save_config(&self.config) {
            self.config.clone_from(&self.committed);
            self.stats_filter = match self.config.stats_game {
                StatsGame::Bms => Filter::Bms,
                StatsGame::Game(source) => Filter::Game(source),
            };
            self.table.clone_from(&self.config.stats_table);
            self.mode.clone_from(&self.config.stats_mode);
            self.bmz_stats = BmzFilter {
                rule: self.config.stats_bmz_rule,
                input: self.config.stats_bmz_input,
            };
            self.ui_error = Some(self.config.language.format(
                "設定を保存できません: {error}",
                &[("error", &format!("{error:#}"))],
            ));
            return false;
        }
        self.committed.clone_from(&self.config);
        self.ui_error = None;
        if self.commands.send(Command::Configure(Box::new(self.config.clone()))).is_err() {
            self.ui_error = Some(self.t("監視処理が停止しています。再起動してください。").into());
        } else {
            self.feedback = Some(self.t("設定を保存しました。").into());
        }
        true
    }

    fn sdvx_scores(&self, cx: &mut Context<Self>) -> Div {
        let ranking = sdvx_reports::ranking(&self.data.plays);
        let total = crate::sdvx_reports::total_vf(&ranking) as f64 / 1000.0;
        let mut bests = if self.sdvx_vf_only {
            ranking
        } else {
            sdvx_reports::bests(&self.data.plays)
        };
        let query = self.sdvx_query.trim().to_lowercase();
        bests.retain(|best| query.is_empty() || best.title.to_lowercase().contains(&query) || best.difficulty.to_lowercase().contains(&query));
        match self.sdvx_sort {
            explore::Sort::Vf => bests.sort_by(|a, b| b.vf.cmp(&a.vf)),
            explore::Sort::Score => bests.sort_by(|a, b| b.score.cmp(&a.score)),
            explore::Sort::Level => bests.sort_by(|a, b| b.level.cmp(&a.level)),
            explore::Sort::Recent => bests.sort_by(|a, b| b.last_played.cmp(&a.last_played)),
            explore::Sort::Title => bests.sort_by_cached_key(|best| best.title.to_lowercase()),
        }
        let pages = bests.len().div_ceil(PAGE_SIZE).max(1);
        let page = self.page.min(pages - 1);
        let mut body = column()
            .gap_3()
            .child(
                row()
                    .gap_4()
                    .child(
                        div()
                            .text_size(px(24.))
                            .child(format!("VOLFORCE {total:.3}")),
                    )
                    .child(
                        button("sdvx-vf", 0, self.t("VOLFORCE 対象のみ"), self.sdvx_vf_only)
                            .on_click(cx.listener(|state, _, _, cx| {
                                state.sdvx_vf_only = !state.sdvx_vf_only;
                                state.page = 0;
                                cx.notify();
                            })),
                    )
                    .child(if self.csv_busy {
                        muted(self.t("CSV を出力中…"))
                    } else {
                        div().child(button("sdvx-csv", 0, self.t("CSV を出力"), false).on_click(
                            cx.listener(|state, _, window, cx| state.export_csv(window, cx)),
                        ))
                    }),
            )
            .child(muted(self.t("対象譜面の上位 50 件を合計します。")))
            .child(self.sdvx_controls(cx))
            .child(muted(self.config.language.format("{count} 件", &[("count", &bests.len().to_string())])));
        if bests.is_empty() {
            body = body.child(panel().p_4().child(muted(self.t("該当するプレー・記録更新はありません。"))));
        }
        for best in bests.iter().skip(page * PAGE_SIZE).take(PAGE_SIZE) {
            body = body.child(
                panel().p_3().child(
                    row()
                        .gap_3()
                        .child(div().flex_1().child(format!(
                            "{}  {}  {}",
                            best.level.map_or_else(|| "—".into(), |v| v.to_string()),
                            best.title,
                            best.difficulty
                        )))
                        .child(muted(
                            best.lamp
                                .as_ref()
                                .map_or("—", |lamp| lamp.name.as_str())
                                .to_owned(),
                        ))
                        .child(muted(
                            best.score.map_or_else(|| "—".into(), |v| v.to_string()),
                        ))
                        .child(muted(
                            best.exscore
                                .map_or_else(|| "EX —".into(), |v| format!("EX {v}")),
                        ))
                        .child(muted(best.grade))
                        .child(muted(format!("VF {:.3}", best.vf as f64 / 1000.0))),
                ),
            );
        }
        body.child(pagination(page, pages, false, self.config.language, cx))
    }
    fn export_csv(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.csv_busy { return; }
        self.csv_busy = true;
        self.feedback = None;
        let plays = self.data.plays.clone();
        let sender = self.csv_sender.clone();
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false, directories: true, multiple: false,
            prompt: Some(self.t("フォルダーを選択").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            match prompt.await {
                Ok(Ok(Some(paths))) if !paths.is_empty() => {
                    let path = paths.into_iter().next().unwrap();
                    std::thread::spawn(move || {
                        let _ = sender.send(sdvx_reports::export(&path, &plays).map_err(|e| format!("CSV: {e:#}")));
                    });
                }
                result => {
                    let _ = this.update_in(cx, |state, _, cx| {
                        state.csv_busy = false;
                        if let Ok(Err(error)) = result {
                            state.ui_error = Some(format!("CSV: {error}"));
                        }
                        cx.notify();
                    });
                }
            }
        }).detach();
        cx.notify();
    }

    fn export_image(
        &mut self,
        data: ImageData,
        name: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.image_busy {
            return;
        }
        let copy = data.copy;
        self.image_status = Some(self.t("画像を作成中…").into());
        self.image_busy = true;
        self.image_copy = copy;
        let sender = self.image_sender.clone();
        if copy {
            std::thread::spawn(move || {
                let _ = sender.send(image_export::export(data).map_err(|e| format!("{e:#}")));
            });
        } else {
            let directory = std::env::var_os("USERPROFILE")
                .map(PathBuf::from)
                .unwrap_or_default();
            let prompt = cx.prompt_for_new_path(&directory, Some(&name));
            cx.spawn_in(window, async move |this, cx| match prompt.await {
                Ok(Ok(Some(path))) => {
                    if !path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
                    {
                        let _ = this.update_in(cx, |state, _, cx| {
                            state.image_busy = false;
                            state.image_status = Some(
                                state
                                    .t("ファイル名の末尾を .png にしてください。")
                                    .to_owned(),
                            );
                            cx.notify();
                        });
                        return;
                    }
                    let mut data = data;
                    data.path = Some(path);
                    std::thread::spawn(move || {
                        let _ =
                            sender.send(image_export::export(data).map_err(|e| format!("{e:#}")));
                    });
                }
                result => {
                    let _ = this.update_in(cx, |state, _, cx| {
                        state.image_busy = false;
                        state.image_status = None;
                        if let Ok(Err(error)) = result {
                            state.image_status = Some(state.config.language.format(
                                "画像を作成できませんでした: {error}",
                                &[("error", &error.to_string())],
                            ));
                        }
                        cx.notify();
                    });
                }
            })
            .detach();
        }
    }
    fn history(&self, cx: &mut Context<Self>) -> Div {
        let eligible = self
            .data
            .plays
            .iter()
            .filter(|play| self.bmz_history.matches(self.filter, play))
            .collect::<Vec<_>>();
        let mut rows = eligible.iter().copied().filter(|play| {
            (!self.only_attempts || play.kind == Kind::Attempt)
                && self.history_matches(play)
        }).collect::<Vec<_>>();
        if self.history_best_only {
            let dates = rows.iter().filter_map(|play| play.at.and_then(japan_time).map(|at| at.date_naive())).collect::<BTreeSet<_>>();
            let changes = updates_for_range(&eligible, &ReviewRange::Dates(dates), self.config.review_include_first);
            let ids = changes.iter().map(|update| (update.play.source, update.play.id.as_str())).collect::<HashSet<_>>();
            rows.retain(|play| ids.contains(&(play.source, play.id.as_str())));
        }
        match self.history_sort {
            explore::Sort::Score => rows.sort_by(|a,b| b.metric().unwrap_or(f64::NEG_INFINITY).total_cmp(&a.metric().unwrap_or(f64::NEG_INFINITY))),
            explore::Sort::Level => rows.sort_by(|a,b| b.level.parse::<f64>().unwrap_or(0.).total_cmp(&a.level.parse::<f64>().unwrap_or(0.))),
            explore::Sort::Title => rows.sort_by_cached_key(|play| play.title.to_lowercase()),
            _ => rows.sort_by(|a,b| b.at.cmp(&a.at)),
        }
        let pages = rows.len().div_ceil(PAGE_SIZE);
        let page = self.page.min(pages.saturating_sub(1));
        let dates = rows
            .iter()
            .skip(page * PAGE_SIZE)
            .take(PAGE_SIZE)
            .filter_map(|play| play.at.and_then(japan_time).map(|at| at.date_naive()))
            .collect::<BTreeSet<_>>();
        let updates = updates_for_range(
            &eligible,
            &ReviewRange::Dates(dates),
            self.config.review_include_first,
        );
        column()
            .gap_4()
            .child(self.filters(false, cx))
            .child(self.history_controls(cx))
            .when(self.filter == Filter::Game(Source::Bmz), |body| {
                body.child(self.bmz_filters(false, cx))
            })
            .child(
                panel().px_4().py_3().child(
                    row().gap_3().child(muted(self.t("累計打鍵数"))).child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(self.activity_values(None)[1].clone()),
                    ),
                ),
            )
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
            .child(self.play_list(
                &rows,
                true,
                Some(&updates),
                ReviewSection::ALL.len() + 1,
                cx,
            ))
    }

    fn play_list(
        &self,
        plays: &[&Play],
        dates: bool,
        updates: Option<&[DailyUpdate<'_>]>,
        list_id: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        if plays.is_empty() {
            return panel().p_5().child(
                row()
                    .gap_2()
                    .when(self.loading, |row| row.child(self.spinner("list-spinner")))
                    .child(muted(self.t(if self.loading {
                        "ゲームの記録を読み込んでいます。"
                    } else {
                        "該当するプレー・記録更新はありません。"
                    }))),
            );
        }
        let pages = plays.len().div_ceil(PAGE_SIZE);
        let page = self.page.min(pages - 1);
        let grouped = !dates && self.review_updates && updates.is_some();
        let show_dates = dates || self.review_session.is_some();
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
        if self.compact_history || self.narrow_window {
            return column().gap_2()
                .when(!grouped, |body| body.child(pagination(page, pages, false, self.config.language, cx)))
                .children(visible.iter().enumerate().map(|(index, play)| {
                    let update = updates.and_then(|items| items.iter().find(|item| std::ptr::eq(item.play, *play)));
                    let cells = play_cells(play, update, self.config.language);
                    let at = play.at.and_then(japan_time).map_or_else(|| "—".into(), |time| time.format("%Y/%m/%d %H:%M JST").to_string());
                    panel().p_3().gap_2()
                        .child(muted(format!("{at} · {} · {} · {}", play.source.label(), play.mode, play.level)))
                        .child(self.chart_link(play, list_id, index, cx))
                        .child(muted(format!("{} · {} · {}", play.artist, self.t(play.kind.label()), play.options)))
                        .child(row().flex_wrap().gap_3().children(cells.into_iter().zip(["スコア", "クリア", "ミス数"]).map(|((value, change), label)| {
                            column().child(muted(self.t(label))).child(div().child(value)).when_some(change, |cell, change| cell.child(muted(change)))
                        })))
                }))
                .when(!grouped, |body| body.child(pagination(page, pages, false, self.config.language, cx)));
        }
        column()
            .gap_3()
            .when(!grouped, |body| {
                body.child(pagination(page, pages, false, self.config.language, cx))
            })
            .child(
                div()
                    .id(("play-list-scroll", list_id))
                    .w_full()
                    .overflow_x_scroll()
                    .child(
                        panel()
                            .min_w(px(1100.))
                            .child(
                                row()
                                    .px_4()
                                    .py_2()
                                    .gap_3()
                                    .border_b_1()
                                    .border_color(LINE.color())
                                    .child(
                                        div()
                                            .w(px(if show_dates {
                                                HISTORY_DATE_WIDTH
                                            } else {
                                                47.
                                            }))
                                            .flex_shrink_0(),
                                    )
                                    .child(muted(self.t("ゲーム")).w(px(160.)).flex_shrink_0())
                                    .child(
                                        muted(self.t("難易度表"))
                                            .w(px(HISTORY_LEVEL_WIDTH))
                                            .flex_shrink_0(),
                                    )
                                    .child(muted(self.t("キー数")).w(px(56.)).flex_shrink_0())
                                    .child(muted(self.t("曲名")).flex_1().min_w_0())
                                    .children(
                                        [("スコア", 110.), ("クリア", 120.), ("ミス数", 100.)]
                                            .into_iter()
                                            .map(|(label, width)| {
                                                muted(self.t(label))
                                                    .w(px(width))
                                                    .flex_shrink_0()
                                                    .text_right()
                                            }),
                                    ),
                            )
                            .children(visible.iter().enumerate().map(|(index, play)| {
                                let at = play.at.and_then(japan_time).map_or_else(
                                    || "—".to_owned(),
                                    |time| {
                                        time.format(if dates {
                                            "%Y/%m/%d %H:%M"
                                        } else if show_dates {
                                            "%m/%d %H:%M"
                                        } else {
                                            "%H:%M"
                                        })
                                        .to_string()
                                    },
                                );
                                let lang = self.config.language;
                                let update = updates.and_then(|items| {
                                    items.iter().find(|item| std::ptr::eq(item.play, *play))
                                });
                                let cells = play_cells(play, update, lang);
                                let (mode, keys) = mode_columns(play);
                                let metadata = [
                                    play.artist.as_str(),
                                    if dates && play.source == Source::Ksm {
                                        ""
                                    } else {
                                        mode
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
                                    .child(self.chart_link(play, list_id, index, cx))
                                    .child(muted(metadata).truncate());
                                let options = if !play.options.is_empty() {
                                    &play.options
                                } else if play.source != Source::Djmax && !play.variant.is_empty() {
                                    &play.variant
                                } else {
                                    self.t("不明")
                                };
                                details = details.child(muted(lang.format(
                                    "オプション  {options}",
                                    &[("options", lang.text(options))],
                                )));
                                row()
                                    .px_4()
                                    .py_3()
                                    .gap_3()
                                    .border_b_1()
                                    .border_color(LINE.color())
                                    .child(
                                        muted(at)
                                            .w(px(if show_dates {
                                                HISTORY_DATE_WIDTH
                                            } else {
                                                47.
                                            }))
                                            .flex_shrink_0(),
                                    )
                                    .child(muted(play.source.label()).w(px(160.)).flex_shrink_0())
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
                                            difficulty
                                                .children(table_levels.iter().cloned().map(muted))
                                        } else {
                                            difficulty.child(muted("—"))
                                        };
                                        difficulty
                                    })
                                    .child(muted(keys).w(px(56.)).flex_shrink_0())
                                    .child(details)
                                    .children(
                                        cells.into_iter().zip([110., 120., 100.]).enumerate().map(
                                            |(index, ((value, change), width))| {
                                                column()
                                                    .w(px(width))
                                                    .flex_shrink_0()
                                                    .text_right()
                                                    .child(div().child(value))
                                                    .when(index == 0, |cell| {
                                                        cell.children(
                                                            supplemental_score(play).map(muted),
                                                        )
                                                    })
                                                    .when_some(change, |cell, change| {
                                                        cell.child(muted(change))
                                                    })
                                            },
                                        ),
                                    )
                            })),
                    ),
            )
    }

    fn statistics(&mut self, cx: &mut Context<Self>) -> Div {
        let view = self.stats_cache.get(
            &self.data.charts,
            &self.data.plays,
            self.stats_filter,
            self.bmz_stats,
            &self.table,
            &self.mode,
        );
        let tables = &view.tables;
        let modes = &view.modes;
        let table = view.table.as_str();
        let mode = view.mode.as_str();
        let levels = &view.levels;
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
                        .chain(tables.iter().map(String::as_str))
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
                                    state.save_settings();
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
                        .chain(modes.iter().map(String::as_str))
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
                                    state.save_settings();
                                    cx.notify();
                                },
                            ))
                        }),
                ),
            );
        }
        let table_name = table.to_owned();
        let mode_name = mode.to_owned();
        body = body
            .child(
                row()
                    .gap_2()
                    .when(self.image_busy, |row| row.child(muted(self.t("画像を作成中…"))))
                    .when(!self.image_busy, |row| row.child(
                        button("stats-image", 0, self.t("画像を保存"), false).on_click(
                            cx.listener({
                                let table = table_name.clone();
                                let mode = mode_name.clone();
                                move |state, _, window, cx| {
                                    state.export_statistics(false, &table, &mode, window, cx);
                                    cx.notify();
                                }
                            }),
                        ),
                    ))
                    .when(!self.image_busy, |row| row.child(
                        button("stats-image", 1, self.t("画像をコピー"), false).on_click(
                            cx.listener(move |state, _, window, cx| {
                                state.export_statistics(true, &table_name, &mode_name, window, cx);
                                cx.notify();
                            }),
                        ),
                    )),
            )
            .when_some(self.image_status.clone(), |body, status| {
                body.child(muted(status))
            });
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
                    .hover(|item| item.bg(LINE.color()))
                    .px_4()
                    .py_3()
                    .gap_4()
                    .border_t_1()
                    .border_color(LINE.color())
                    .child(div().w(px(120.)).flex_shrink_0().child(format!(
                        "{}  {}",
                        if selected { "−" } else { "+" },
                        display_level
                    )))
                    .child(
                        div()
                            .w(px(105.))
                            .flex_shrink_0()
                            .text_color(ACCENT.color())
                            .child(level.average.map_or_else(
                                || "—".into(),
                                |score| self.stats_filter.metric(score),
                            )),
                    )
                    .child(
                        column()
                            .w(px(113.))
                            .flex_shrink_0()
                            .child(div().text_color(ACCENT.color()).child(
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
                        .bg(BG.color())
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
                                                    .text(chart.lamp.as_ref().map_or_else(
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

    fn export_statistics(
        &mut self,
        copy: bool,
        table: &str,
        mode: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.image_busy {
            return;
        }
        let view = self.stats_cache.get(
            &self.data.charts,
            &self.data.plays,
            self.stats_filter,
            self.bmz_stats,
            table,
            mode,
        );
        let levels = &view.levels;
        let lang = self.config.language;
        let mut rows = Vec::new();
        for level in levels {
            let total = level.charts.len();
            let lamps = level
                .lamps
                .iter()
                .rev()
                .map(|((rank, name), count)| StatsLamp {
                    label: format!(
                        "{} {} ({:.0}%)",
                        lang.text(name),
                        count,
                        *count as f64 * 100.0 / total as f64
                    ),
                    count: *count,
                    color: lamp_color(*rank),
                })
                .collect::<Vec<_>>();
            let miss = level
                .average_min_miss_percentage
                .map_or_else(|| "—".to_owned(), |value| format!("{value:.2}%"));
            let count = if level.miss_charts > 0 {
                format!(
                    "\n{}",
                    lang.format("{count} 譜面", &[("count", &level.miss_charts.to_string())])
                )
            } else {
                String::new()
            };
            rows.push(StatsImageRow {
                cells: vec![
                    lang.text(&level.level).to_owned(),
                    level
                        .average
                        .map_or_else(|| "—".into(), |v| self.stats_filter.metric(v)),
                    format!("{miss}{count}"),
                    String::new(),
                ],
                detail: false,
                lamps,
            });
            if self.expanded.as_deref() == Some(level.level.as_str()) {
                for chart in &level.charts {
                    let lamp = chart.lamp.as_ref().map_or_else(
                        || {
                            if chart.played {
                                "ランプ不明"
                            } else {
                                "未記録"
                            }
                        },
                        |lamp| lamp.name.as_str(),
                    );
                    rows.push(StatsImageRow {
                        cells: vec![
                            format!("{}\n{}", chart.title, chart.artist),
                            chart
                                .score
                                .map_or_else(|| "—".into(), |v| self.stats_filter.metric(v)),
                            chart
                                .min_miss_percentage
                                .map_or_else(|| "—".into(), |v| format!("{v:.2}%")),
                            lang.text(lamp).to_owned(),
                        ],
                        detail: true,
                        lamps: Vec::new(),
                    });
                }
            }
        }
        let mut subtitle = vec![
            lang.text(self.stats_filter.label()).to_owned(),
            if table.is_empty() {
                lang.text("ゲーム内難易度").to_owned()
            } else {
                table.to_owned()
            },
            if mode.is_empty() {
                lang.text("全モード").to_owned()
            } else {
                mode.to_owned()
            },
        ];
        if self.stats_filter == Filter::Game(Source::Bmz) {
            subtitle.push(
                self.bmz_stats
                    .rule
                    .map_or(lang.text("すべて"), |rule| rule.label())
                    .to_owned(),
            );
            subtitle.push(
                self.bmz_stats
                    .input
                    .map_or(lang.text("すべて"), |input| lang.text(input.label()))
                    .to_owned(),
            );
        }
        let data = ImageData {
            palette: ImagePalette::new(self.config.light_theme),
            title: lang.text("難易度別統計").to_owned(),
            subtitle: subtitle.join("  ·  "),
            input_highlight: None,
            headers: ["難易度", "平均ベスト", "平均最小ミス率", "最高ランプの分布"]
                .into_iter()
                .map(|s| lang.text(s).to_owned())
                .collect(),
            empty: lang
                .text("この条件で集計できる譜面はありません。")
                .to_owned(),
            font: lang.font().to_owned(),
            path: None,
            rows: Vec::new(),
            stats_rows: Some(rows),
            copy,
        };
        self.export_image(data, "RhythStats-statistics.png".to_owned(), window, cx);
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
        let preferences = column().gap_4().child(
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
                                        state.save_settings();
                                        cx.notify();
                                    },
                                ))
                            },
                        )),
                )
                .child(
                    row().gap_2().child(muted(self.t("テーマ"))).children(
                        [(false, "ダーク"), (true, "ライト")]
                            .into_iter()
                            .map(|(light, label)| {
                                button(
                                    "theme",
                                    usize::from(light),
                                    self.t(label),
                                    self.config.light_theme == light,
                                )
                                .on_click(cx.listener(
                                    move |state, _, _, cx| {
                                        state.config.light_theme = light;
                                        state.save_settings();
                                        cx.notify();
                                    },
                                ))
                            }),
                    ),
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
                                self.t("ログイン時に起動")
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
                        .child(muted(
                            self.t("OBS オーバーレイに表示するゲーム（複数選択可）"),
                        ))
                        .child(
                            row().flex_wrap().gap_2().children(
                                std::iter::once(None)
                                    .chain(Source::ALL.into_iter().map(Some))
                                    .enumerate()
                                    .map(|(index, source)| {
                                        let label = source.map_or_else(
                                            || self.t("無効"),
                                            |source| source.label(),
                                        );
                                        button(
                                            "generic-overlay",
                                            index,
                                            label,
                                            source.map_or(
                                                self.config.generic_overlay.is_empty(),
                                                |game| self.config.generic_overlay.contains(&game),
                                            ),
                                        )
                                        .on_click(
                                            cx.listener(move |state, _, _, cx| {
                                                let games = &mut state.config.generic_overlay;
                                                if let Some(game) = source {
                                                    if !games.remove(&game) {
                                                        games.insert(game);
                                                    }
                                                } else {
                                                    games.clear();
                                                }
                                                state.save_settings();
                                                cx.notify();
                                            }),
                                        )
                                    }),
                            ),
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
                                                state.save_settings();
                                                cx.notify();
                                            }),
                                        )
                                    }),
                            ),
                        ),
                ),
        );
        let mut body = column().gap_4().child(self.settings_navigation(cx));
        match self.section {
            explore::Section::General => return body.child(preferences).child(self.review_setting(cx)),
            explore::Section::Input => return body.child(self.input_settings(cx)),
            explore::Section::Diagnostics => return body.child(self.diagnostics(cx)),
            explore::Section::Streaming => return body.child(self.streaming_settings(cx)),
            explore::Section::Games => {}
        }
        if self.initial_setup {
            body = body.child(panel().p_4().child(muted(self.t(
                "使いたいゲームのフォルダーやファイルを選択してください。設定は自動保存されます。",
            ))));
        }
        for (index, source) in Source::ALL.into_iter().enumerate() {
            let field = PathField::Game(source);
            let path = field.path(&self.config);
            let mut item = panel().p_4().gap_2().child(
                row()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(source.label()),
                    )
                    .when(
                        source != Source::Sdvx || self.config.sdvx_mode == SdvxMode::Helper,
                        |row| {
                            row.child(
                                button(
                                    "path",
                                    index,
                                    self.t(if source == Source::Sdvx {
                                        "ファイルを選択"
                                    } else {
                                        "フォルダーを選択"
                                    }),
                                    false,
                                )
                                .on_click(cx.listener(
                                    move |state, _, window, cx| {
                                        pick_path(field, state.config.language, window, cx)
                                    },
                                )),
                            )
                        },
                    ),
            );
            if source != Source::Sdvx || self.config.sdvx_mode == SdvxMode::Helper {
                let label = if path.as_os_str().is_empty() {
                    self.t("未設定").to_owned()
                } else {
                    path.display().to_string()
                };
                item = item.child(muted(label));
            }
            if source == Source::Sdvx {
                item = item.child(
                    row()
                        .gap_2()
                        .child(
                            button(
                                "sdvx-mode-capture",
                                0,
                                self.t("画面認識"),
                                self.config.sdvx_mode == SdvxMode::Capture,
                            )
                            .on_click(cx.listener(
                                |state, _, _, cx| {
                                    state.config.sdvx_mode = SdvxMode::Capture;
                                    state.save_settings();
                                    cx.notify();
                                },
                            )),
                        )
                        .child(
                            button(
                                "sdvx-mode-helper",
                                0,
                                self.t("sdvx_helper"),
                                self.config.sdvx_mode == SdvxMode::Helper,
                            )
                            .on_click(cx.listener(
                                |state, _, _, cx| {
                                    state.config.sdvx_mode = SdvxMode::Helper;
                                    if state.config.sdvx_path.as_os_str().is_empty() {
                                        let helper = crate::sources::sdvx::bundled_dir();
                                        if helper.join("sdvx_helper.exe").is_file() {
                                            state.config.sdvx_path = helper;
                                        }
                                    }
                                    state.save_settings();
                                    cx.notify();
                                },
                            )),
                        ),
                );
                if self.config.sdvx_mode == SdvxMode::Helper {
                    item = item.child(
                        button("sdvx-launch", 0, self.t("sdvx_helper を起動"), false).on_click(
                            cx.listener(|state, _, _, cx| {
                                state.ui_error =
                                    crate::sources::sdvx::launch(&state.config.sdvx_path)
                                        .err()
                                        .map(|e| format!("sdvx_helper: {e:#}"));
                                cx.notify();
                            }),
                        ),
                    );
                }
            }
            if source == Source::Beatoraja {
                item = item.child(muted(self.t("oraja_helper 連携"))).child(
                    row().flex_wrap().gap_2().children(
                        [
                            (OrajaMode::Off, self.t("無効")),
                            (OrajaMode::Beatoraja, "Rust · beatoraja / LR2oraja"),
                            (OrajaMode::Bmz, "Rust · BMZ Player"),
                            (OrajaMode::Helper, "Python · oraja_helper"),
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(idx, (mode, label))| {
                            button("oraja-mode", idx, label, self.config.oraja_mode == mode)
                                .on_click(cx.listener(move |state, _, _, cx| {
                                    if mode == OrajaMode::Bmz {
                                        reconcile_profile(&mut state.config, Source::Bmz);
                                    }
                                    state.config.oraja_mode = mode;
                                    state.save_settings();
                                    cx.notify();
                                }))
                        }),
                    ),
                );
                if let Some((game, root, profile)) = crate::oraja_runtime::selected(&self.config) {
                    item = item.child(
                        button(
                            "oraja-selection",
                            0,
                            self.t("選曲時に osu!mania 7K・Walkure を表示"),
                            self.config.oraja_selection_overlay,
                        )
                        .on_click(cx.listener(|state, _, _, cx| {
                            state.config.oraja_selection_overlay =
                                !state.config.oraja_selection_overlay;
                            state.save_settings();
                            cx.notify();
                        })),
                    );
                    item = item.child(
                        button("oraja-folder", 0, self.t("OBS 出力フォルダーを開く"), false)
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.reveal_path(&worker::data_dir().join("oraja"))
                            })),
                    );
                    if !root.as_os_str().is_empty() {
                        let label = format!(
                            "{} ({}, {})",
                            self.t("このプロフィールに playlog.orh を取り込む"),
                            game.label(),
                            profile
                        );
                        item = item.child(button("oraja-import", 0, label, false).on_click(
                            cx.listener(|state, _, window, cx| {
                                let Some((source, root, profile)) =
                                    crate::oraja_runtime::selected(&state.config)
                                else {
                                    return;
                                };
                                let (root, profile) = (root.to_owned(), profile.to_owned());
                                let result = cx.prompt_for_paths(PathPromptOptions {
                                    files: false,
                                    directories: true,
                                    multiple: false,
                                    prompt: Some(state.t("oraja_helper フォルダー").into()),
                                });
                                cx.spawn_in(window, async move |this, cx| {
                                    if let Ok(result) = result.await {
                                        let _ = this.update_in(cx, |state, _, cx| {
                                            match result {
                                                Ok(Some(paths)) => {
                                                    if let Some(dir) = paths.into_iter().next() {
                                                        state.loading = state
                                                            .commands
                                                            .send(Command::ImportOraja {
                                                                source,
                                                                root,
                                                                profile,
                                                                dir,
                                                            })
                                                            .is_ok();
                                                    }
                                                }
                                                Err(e) => {
                                                    state.ui_error =
                                                        Some(format!("oraja_helper: {e:#}"))
                                                }
                                                Ok(None) => {}
                                            }
                                            cx.notify();
                                        });
                                    }
                                })
                                .detach();
                            }),
                        ));
                    }
                }
                if self.config.oraja_mode == OrajaMode::Helper {
                    let helper_path = &self.config.oraja_helper_path;
                    let label = if helper_path.as_os_str().is_empty() {
                        self.t("未設定").to_owned()
                    } else {
                        helper_path.display().to_string()
                    };
                    item = item
                        .child(muted(self.t("oraja_helper フォルダー")))
                        .child(muted(label))
                        .child(
                            row()
                                .gap_2()
                                .child(
                                    button("oraja-path", 0, self.t("フォルダーを選択"), false)
                                        .on_click(cx.listener(|state, _, window, cx| {
                                            pick_path(
                                                PathField::OrajaHelper,
                                                state.config.language,
                                                window,
                                                cx,
                                            )
                                        })),
                                )
                                .child(
                                    button("oraja-launch", 0, self.t("oraja_helper を起動"), false)
                                        .on_click(cx.listener(|state, _, _, cx| {
                                            state.ui_error = launch_oraja_helper(
                                                &state.config.oraja_helper_path,
                                            )
                                            .err()
                                            .map(|e| format!("oraja_helper: {e:#}"));
                                            cx.notify();
                                        })),
                                ),
                        );
                }
            }
            if let Some(profile) = profiles(&self.config, source) {
                let selected = match source {
                    Source::Bmz => &self.config.bmz_profile,
                    Source::Beatoraja => &self.config.beatoraja_profile,
                    Source::Ksm => &self.config.ksm_profile,
                    Source::Etterna => &self.config.etterna_profile,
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
                                        Source::Etterna => {
                                            state.config.etterna_profile.clone_from(&value)
                                        }
                                        _ => {}
                                    }
                                    state.save_settings();
                                    cx.notify();
                                }))
                        })),
                );
            }
            if source == Source::Ksm {
                item = item.child(
                    button(
                        "ksm-capture",
                        0,
                        self.t(if self.config.ksm_capture {
                            "結果画面 OCR オン"
                        } else {
                            "結果画面 OCR オフ"
                        }),
                        self.config.ksm_capture,
                    )
                    .on_click(cx.listener(|state, _, _, cx| {
                        state.config.ksm_capture = !state.config.ksm_capture;
                        state.save_settings();
                        cx.notify();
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
                                        state.save_settings();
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
            if source == Source::Sdvx && self.config.sdvx_mode == SdvxMode::Capture {
                let executable = if self.config.sdvx_exe.as_os_str().is_empty() {
                    self.t("未設定").to_owned()
                } else {
                    self.config.sdvx_exe.display().to_string()
                };
                item = item
                    .child(
                        row()
                            .gap_2()
                            .child(
                                button("sdvx-history-db", 0, self.t("履歴 DB を選択"), false)
                                    .on_click(cx.listener(|state, _, window, cx| {
                                        pick_path(
                                            PathField::Game(Source::Sdvx),
                                            state.config.language,
                                            window,
                                            cx,
                                        )
                                    })),
                            )
                            .child(
                                button(
                                    "sdvx-history-import",
                                    0,
                                    self.t("過去の履歴を取り込む"),
                                    false,
                                )
                                .on_click(cx.listener(
                                    |state, _, _, _| {
                                        let _ = state.commands.send(Command::ImportSdvx);
                                    },
                                )),
                            ),
                    )
                    .child(muted(self.config.sdvx_path.display().to_string()))
                    .child(
                        row()
                            .gap_2()
                            .child(
                                button("sdvx-exe", 0, self.t("ゲームの実行ファイル"), false)
                                    .on_click(cx.listener(|state, _, window, cx| {
                                        pick_path(
                                            PathField::SdvxExe,
                                            state.config.language,
                                            window,
                                            cx,
                                        )
                                    })),
                            )
                            .child(muted(executable)),
                    )
                    .child(
                        row()
                            .gap_2()
                            .child(
                                button(
                                    "sdvx-screenshots",
                                    0,
                                    self.t("スクリーンショットのフォルダー"),
                                    false,
                                )
                                .on_click(cx.listener(
                                    |state, _, window, cx| {
                                        pick_path(
                                            PathField::SdvxScreenshots,
                                            state.config.language,
                                            window,
                                            cx,
                                        )
                                    },
                                )),
                            )
                            .child(muted(self.config.sdvx_screenshots.display().to_string())),
                    )
                    .child(muted(self.t("F6 でゲーム画面を保存します。")))
                    .child(
                        button(
                            "sdvx-stream-settings",
                            0,
                            self.t("配信・スマホ表示の設定"),
                            false,
                        )
                        .on_click(cx.listener(|state, _, _, cx| {
                            state.open_streaming();
                            cx.notify();
                        })),
                    );
            }
            if source == Source::Etterna {
                item = item.child(button("etterna-time", 0, self.t("Etterna の日時をローカル時刻として読む"), self.config.etterna_local_time)
                    .on_click(cx.listener(|state, _, _, cx| {
                        state.config.etterna_local_time = !state.config.etterna_local_time;
                        state.save_settings();
                        cx.notify();
                    })));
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
                            .text_color(ERROR.color())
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.narrow_window = window.viewport_size().width < px(1340.);
        LIGHT_THEME.set(self.config.light_theme);
        let description = match self.tab {
            Tab::Review => "ゲームを閉じると、日本時間の当日分を更新します。",
            Tab::History => "保存されたプレー、自己ベスト、記録更新",
            Tab::Stats => "譜面ごとのベストスコア、最小ミス率、最高ランプを集計します。",
            Tab::Sdvx => "SDVX のベストスコアと VOLFORCE",
            Tab::Settings => "言語、ログイン時の動作、ゲームの保存先",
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
                    .text_color(ERROR.color())
                    .child(self.config.language.notice(error).into_owned()),
            );
        }
        if self.review_pending {
            content = content.child(panel().p_3().child(row().flex_wrap().gap_2()
                .child(div().flex_1().child(self.t("新しい振り返りがあります。")))
                .child(button("open-review", 0, self.t("日次振り返り"), false).on_click(cx.listener(|state, _, _, cx| {
                    state.open_today_review();
                    cx.notify();
                })))
                .child(button("dismiss-review", 0, self.t("閉じる"), false).on_click(cx.listener(|state, _, _, cx| {
                    state.review_pending = false;
                    cx.notify();
                })))));
        }
        if let Some(message) = &self.feedback {
            content = content.child(panel().p_3().child(row().gap_2().child(div().flex_1().child(message.clone()))
                .child(button("dismiss-feedback", 0, self.t("閉じる"), false).on_click(cx.listener(|state, _, _, cx| {
                    state.feedback = None;
                    cx.notify();
                })))));
        }
        content = content.child(match self.tab {
            Tab::Review => self.review(cx),
            Tab::History => self.history(cx),
            Tab::Stats => self.statistics(cx),
            Tab::Sdvx => self.sdvx_scores(cx),
            Tab::Settings => self.settings(cx),
        });
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|state, event, window, cx| state.handle_shortcut(event, window, cx)))
            .flex()
            .size_full()
            .bg(BG.color())
            .text_color(TEXT.color())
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
    let mut selected_names = selected_tables.clone();
    for (symbol, table) in [
        ("★", "発狂BMS難易度表"),
        ("sl", "Satellite"),
        ("st", "Stella"),
    ] {
        if selected_tables.contains(symbol) {
            selected_names.insert(table.to_owned());
        }
    }
    for chart in charts.iter().filter(|chart| {
        chart.source.is_bms()
            && !chart.symbol.trim().is_empty()
            && selected_tables.contains(chart.symbol.trim())
    }) {
        selected_names.insert(chart.table.clone());
    }
    let wanted = visible
        .iter()
        .filter(|play| !play.is_course())
        .map(|play| history_key(play.source, &play.chart))
        .collect::<HashSet<_>>();
    let mut result = HashMap::<_, BTreeSet<_>>::new();
    for chart in charts.iter().filter(|chart| {
        !chart.table.is_empty()
            && chart.table != "BMS Search"
            && (selected_tables.is_empty() || selected_names.contains(&chart.table))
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

#[cfg(test)]
mod history_level_tests {
    use super::*;

    #[test]
    fn selected_symbols_match_bms_table_names_across_players() {
        let play = Play {
            previous_best: None,
            source: Source::Beatoraja,
            id: "play".into(),
            chart: "hash".into(),
            title: String::new(),
            artist: String::new(),
            mode: String::new(),
            level: String::new(),
            variant: String::new(),
            options: String::new(),
            misses: None,
            estimated_presses: None,
            estimated_seconds: None,
            total_notes: None,
            bmz_rule: None,
            bmz_input: None,
            at: None,
            score: None,
            exscore: None,
            max_score: None,
            chart_score: None,
            accuracy: None,
            lamp: None,
            kind: Kind::Attempt,
        };
        let chart = Chart {
            source: Source::Bmz,
            id: "hash".into(),
            title: String::new(),
            artist: String::new(),
            mode: String::new(),
            level: "12".into(),
            table: "Satellite".into(),
            symbol: "sl".into(),
        };
        let charts = [chart];
        let chosen = BTreeSet::from(["sl".to_owned()]);
        let levels = history_levels(&[&play], &charts, &chosen);
        assert_eq!(
            levels.get(&history_key(play.source, &play.chart)),
            Some(&BTreeSet::from(["sl12".to_owned()]))
        );
        let unrelated = BTreeSet::from(["st".to_owned()]);
        assert!(history_levels(&[&play], &charts, &unrelated).is_empty());

        let mut beatoraja_chart = charts[0].clone();
        beatoraja_chart.source = Source::Beatoraja;
        beatoraja_chart.symbol.clear();
        beatoraja_chart.level = "sl12".into();
        let levels = history_levels(&[&play], std::slice::from_ref(&beatoraja_chart), &chosen);
        assert_eq!(
            levels.get(&history_key(play.source, &play.chart)),
            Some(&BTreeSet::from(["sl12".to_owned()]))
        );
    }
}

#[derive(Clone, Copy)]
enum PathField {
    Game(Source),
    Screenshots,
    SdvxExe,
    SdvxScreenshots,
    OrajaHelper,
}

fn launch_oraja_helper(dir: &std::path::Path) -> anyhow::Result<()> {
    anyhow::ensure!(dir.is_dir(), "oraja_helper folder: {}", dir.display());
    let exe = dir.join("oraja_helper.exe");
    let script = dir.join("oraja_helper.pyw");
    #[cfg(windows)]
    let mut command = if exe.is_file() {
        std::process::Command::new(exe)
    } else {
        anyhow::ensure!(
            script.is_file(),
            "oraja_helper.exe / oraja_helper.pyw: {}",
            dir.display()
        );
        let local_python = dir.join(".venv").join("Scripts").join("pythonw.exe");
        let mut command = if local_python.is_file() {
            std::process::Command::new(local_python)
        } else {
            let mut command = std::process::Command::new("pyw.exe");
            command.arg("-3");
            command
        };
        command.arg(script);
        command
    };
    #[cfg(unix)]
    let mut command = if script.is_file() {
        let local = dir.join(".venv/bin/python3");
        let mut command = std::process::Command::new(if local.is_file() {
            local
        } else {
            "python3".into()
        });
        command.arg(script);
        command
    } else {
        anyhow::ensure!(
            exe.is_file(),
            "oraja_helper.pyw / oraja_helper.exe: {}",
            dir.display()
        );
        let mut command = std::process::Command::new("wine");
        command.arg(exe);
        command
    };
    command.current_dir(dir).spawn()?;
    Ok(())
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
            Self::Game(Source::Etterna) => &config.etterna,
            Self::Game(Source::Sdvx) => &config.sdvx_path,
            Self::Screenshots => &config.djmax_screenshots,
            Self::SdvxExe => &config.sdvx_exe,
            Self::SdvxScreenshots => &config.sdvx_screenshots,
            Self::OrajaHelper => &config.oraja_helper_path,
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
            Self::Game(Source::Etterna) => {
                if path != config.etterna {
                    config.etterna_profile = crate::sources::etterna::default_profile(&path);
                    config.etterna = path;
                }
            }
            Self::Game(Source::Sdvx) => {
                // Keep the existing directory scope when selecting its standard database.
                if !(config.sdvx_path.is_dir()
                    && path.parent() == Some(config.sdvx_path.as_path())
                    && path
                        .file_name()
                        .is_some_and(|name| name == "sdvx_helper.db"))
                {
                    config.sdvx_path = path;
                }
            }
            Self::Screenshots => config.djmax_screenshots = path,
            Self::SdvxExe => config.sdvx_exe = path,
            Self::SdvxScreenshots => config.sdvx_screenshots = path,
            Self::OrajaHelper => config.oraja_helper_path = path,
        }
    }
}

fn pick_path(field: PathField, language: Language, window: &Window, cx: &mut Context<Dashboard>) {
    let is_file = matches!(field, PathField::Game(Source::Sdvx) | PathField::SdvxExe);
    let result = cx.prompt_for_paths(PathPromptOptions {
        files: is_file,
        directories: !is_file,
        multiple: false,
        prompt: Some(
            language
                .text(if is_file {
                    "ファイルを選択"
                } else {
                    "フォルダーを選択"
                })
                .into(),
        ),
    });
    cx.spawn_in(window, async move |this, cx| {
        if let Ok(result) = result.await {
            let _ = this.update_in(cx, |state, _, cx| {
                match result {
                    Ok(Some(paths)) => {
                        if let Some(path) = paths.into_iter().next() {
                            if field.path(&state.config) != path.as_path() {
                                field.set(&mut state.config, path);
                                if let PathField::Game(source) = field {
                                    reconcile_profile(&mut state.config, source);
                                }
                                state.save_settings();
                            }
                        }
                    }
                    Ok(None) => {}
                    Err(error) => {
                        state.ui_error = Some(state.config.language.format(
                            if is_file {
                                "ファイルを選択できませんでした。{error}"
                            } else {
                                "フォルダーを選択できませんでした。{error}"
                            },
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

fn reconcile_profile(config: &mut Config, source: Source) {
    if source == Source::Bmz {
        if let Some(name) = crate::sources::bms::active_bmz_profile(&config.bmz) {
            config.bmz_profile = name;
            return;
        }
    }
    let available = profiles(config, source).unwrap_or_default();
    let (selected, default) = match source {
        Source::Bmz => (&mut config.bmz_profile, "default"),
        Source::Beatoraja => (&mut config.beatoraja_profile, "player1"),
        Source::Ksm => (&mut config.ksm_profile, "PLAYER"),
        _ => return,
    };
    if !available.contains(selected) {
        *selected = available
            .iter()
            .find(|name| name.as_str() == default)
            .or_else(|| available.first())
            .cloned()
            .unwrap_or_else(|| default.to_owned());
    }
}

fn profiles(config: &Config, source: Source) -> Option<Vec<String>> {
    let root = match source {
        Source::Bmz => crate::sources::bms::bmz_root(&config.bmz).join("profiles"),
        Source::Beatoraja => config.beatoraja.join("player"),
        Source::Ksm => config.ksm.join("score"),
        Source::Etterna if !config.etterna.as_os_str().is_empty() => {
            crate::sources::etterna::profiles_dir(&config.etterna)
        }
        _ => return None,
    };
    let mut names = std::fs::read_dir(root)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| source != Source::Etterna || crate::sources::etterna::valid_profile(name))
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
    controls = controls.child(button(id, 2, language.text("先頭"), false).on_click(cx.listener(move |state, _, _, cx| {
        if charts { state.chart_page = 0; } else { state.page = 0; }
        cx.notify();
    })));
    controls = controls.child(muted(page_label(language, page, pages)));
    controls = controls.child(button(id, 3, language.text("末尾"), false).on_click(cx.listener(move |state, _, _, cx| {
        if charts { state.chart_page = pages - 1; } else { state.page = pages - 1; }
        cx.notify();
    })));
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

fn mode_columns(play: &Play) -> (&str, String) {
    let mode = play.mode.trim();
    match play.source {
        Source::Bmz | Source::Beatoraja | Source::Djmax | Source::Etterna
            if mode
                .strip_suffix(['K', 'B'])
                .and_then(|n| n.parse::<u8>().ok())
                .is_some_and(|n| n > 0) =>
        {
            ("", mode.to_owned())
        }
        Source::Rizu
            if mode
                .split_once("key")
                .is_some_and(|(n, _)| n.parse::<u8>().is_ok()) =>
        {
            ("", mode.replace("key", "K").replace("scratch", "S"))
        }
        Source::Osu if mode.starts_with("Mania ") => {
            ("Mania", mode.trim_start_matches("Mania ").into())
        }
        _ => (mode, "-".into()),
    }
}

fn chart_title(play: &Play, language: Language) -> String {
    if play.is_course() {
        if play.title.is_empty() {
            if let Some(count) = play.course_stage_count() {
                let count = count.to_string();
                language.format("名称不明のコース（{count}譜面）", &[("count", &count)])
            } else {
                language.text("名称不明のコース").to_owned()
            }
        } else {
            format!("{}  [{}]", play.title, language.text("コース"))
        }
    } else if play.source == Source::Osu && !play.level.is_empty() {
        format!("{}  [{}]", play.title, play.level)
    } else {
        play.title.clone()
    }
}

fn supplemental_score(play: &Play) -> Option<String> {
    if play.source == Source::Osu {
        play.accuracy.map(|accuracy| format!("{accuracy:.2}%"))
    } else {
        play.chart_score.as_ref().map(ToString::to_string)
    }
}

fn play_cells(
    play: &Play,
    update: Option<&DailyUpdate<'_>>,
    lang: Language,
) -> [(String, Option<String>); 3] {
    let score = |value: f64| {
        if matches!(play.source, Source::Ksm | Source::Osu | Source::Sdvx) {
            format!("{value:.0}")
        } else {
            format!("{value:.2}%")
        }
    };
    let missing = || lang.text("未記録").to_owned();
    let score_change = update
        .and_then(|u| u.score)
        .map(|(old, new)| format!("{} → {}", old.map_or_else(missing, score), score(new)));
    let lamp_change = update.and_then(|u| u.lamp).map(|(old, new)| {
        format!(
            "{} → {}",
            old.map_or(lang.text("未記録"), |lamp| lang.text(&lamp.name)),
            lang.text(&new.name)
        )
    });
    let miss_change = update.and_then(|u| u.misses).map(|(old, new)| {
        format!(
            "{} → {}",
            old.map_or_else(missing, |value| value.to_string()),
            new
        )
    });
    [
        (
            play.metric().map_or_else(|| "—".into(), score),
            score_change,
        ),
        (
            play.lamp
                .as_ref()
                .map_or("—", |lamp| lang.text(&lamp.name))
                .to_owned(),
            lamp_change,
        ),
        (
            play.misses
                .filter(|value| *value >= 0)
                .map_or_else(|| "—".into(), |value| value.to_string()),
            miss_change,
        ),
    ]
}

fn spinner_canvas(progress: f32, color: gpui::Rgba) -> gpui::Canvas<()> {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let center = bounds.center();
            let mut path = PathBuilder::stroke(px(2.));
            for step in 0..=24 {
                let angle = (progress + step as f32 / 32.) * std::f32::consts::TAU;
                let position = point(
                    center.x + px(angle.cos() * 5.),
                    center.y + px(angle.sin() * 5.),
                );
                if step == 0 {
                    path.move_to(position);
                } else {
                    path.line_to(position);
                }
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
    .w(px(14.))
    .h(px(14.))
}

fn row() -> Div {
    div().flex().items_center()
}

fn panel() -> Div {
    column()
        .bg(PANEL.color())
        .rounded_lg()
        .border_1()
        .border_color(LINE.color())
        .overflow_hidden()
}

fn muted(label: impl Into<gpui::SharedString>) -> Div {
    div()
        .text_color(MUTED.color())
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
        .border_color((if active { ACCENT } else { LINE }).color())
        .bg((if active { ACTIVE } else { PANEL }).color())
        .text_color((if active { ACCENT } else { TEXT }).color())
        .px_3()
        .py_2()
        .text_size(px(13.))
        .hover(|element| element.bg(LINE.color()))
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
