use super::*;
use crate::{
    image_export::ImageRow,
    model::{japan_day_start, suggest_sessions, summarize_range},
};
use chrono::Days;

struct ReviewRecords<'a> {
    range: ReviewRange,
    eligible: Vec<&'a Play>,
    plays: Vec<&'a Play>,
    updates: Vec<DailyUpdate<'a>>,
}

impl Dashboard {
    fn review_records(&self) -> ReviewRecords<'_> {
        let range = self
            .review_session
            .map_or(ReviewRange::Date(self.date), |(start, end)| {
                ReviewRange::Timestamps { start, end }
            });
        let eligible = self
            .data
            .plays
            .iter()
            .filter(|play| self.filter.matches(play.source))
            .collect::<Vec<_>>();
        // Earlier records still establish the best scores for the selected range.
        let updates = updates_for_range(&eligible, &range, self.config.review_include_first);
        let plays = eligible
            .iter()
            .copied()
            .filter(|play| {
                play.kind != Kind::Snapshot && play.at.is_some_and(|at| range.contains(at))
            })
            .collect();
        ReviewRecords {
            range,
            eligible,
            plays,
            updates,
        }
    }

    fn session_controls(&self, eligible: &[&Play], cx: &mut Context<Self>) -> Div {
        let mut controls = row().flex_wrap().gap_2();
        let attempts = || {
            eligible.iter().filter_map(|play| {
                let at = play.at?;
                (play.kind == Kind::Attempt && japan_time(at).is_some()).then_some(at)
            })
        };
        let Some((start, end)) = self.review_session else {
            for (index, range) in suggest_sessions(eligible, self.date)
                .into_iter()
                .enumerate()
            {
                if let ReviewRange::Timestamps { start, end } = range {
                    let label = format!(
                        "{}  {}",
                        self.t("日またぎセッションを見る"),
                        session_label(start, end)
                    );
                    controls = controls.child(
                        button("review-session", index, label, false).on_click(cx.listener(
                            move |state, _, _, cx| state.select_session(Some((start, end)), cx),
                        )),
                    );
                }
            }
            let day = ReviewRange::Date(self.date);
            let bounds =
                japan_day_start(self.date).zip(self.date.succ_opt().and_then(japan_day_start));
            if let Some((start, next_day)) =
                bounds.filter(|_| attempts().any(|at| day.contains(at)))
            {
                controls = controls.child(
                    button("manual-session", 0, self.t("範囲を手動で選ぶ"), false).on_click(
                        cx.listener(move |state, _, _, cx| {
                            state.select_session(Some((start, next_day - 1)), cx)
                        }),
                    ),
                );
            }
            return controls;
        };
        let day_end = japan_time(start)
            .and_then(|time| time.date_naive().succ_opt())
            .and_then(japan_day_start)
            .map(|at| at - 1);
        let previous =
            day_end.and_then(|day_end| attempts().filter(|at| day_end < *at && *at < end).max());
        let (previous_label, previous) = match previous {
            Some(at) => ("終了を前の曲へ", Some(at)),
            None => ("翌日以降を外す", day_end.filter(|at| *at < end)),
        };
        let next = attempts().filter(|at| *at > end).min();
        controls = controls
            .child(muted(format!(
                "{}  {}",
                self.t("日またぎセッション"),
                session_label(start, end)
            )))
            .child(
                button("review-session", 0, self.t("日別に戻る"), false)
                    .on_click(cx.listener(|state, _, _, cx| state.select_session(None, cx))),
            );
        controls.children(
            [(previous_label, previous), ("終了を次の曲へ", next)]
                .into_iter()
                .enumerate()
                .filter_map(|(index, (label, end))| {
                    let end = end?;
                    Some(
                        button("session-boundary", index, self.t(label), false).on_click(
                            cx.listener(move |state, _, _, cx| {
                                state.select_session(Some((start, end)), cx)
                            }),
                        ),
                    )
                }),
        )
    }

    fn select_session(&mut self, session: Option<(i64, i64)>, cx: &mut Context<Self>) {
        self.review_session = session;
        self.page = 0;
        cx.notify();
    }

    pub(super) fn select_review_date(&mut self, date: NaiveDate, cx: &mut Context<Self>) {
        self.date = date;
        self.select_session(None, cx);
    }

    pub(super) fn review(&self, cx: &mut Context<Self>) -> Div {
        let ReviewRecords {
            range,
            eligible,
            plays,
            updates,
        } = self.review_records();
        let mut summary = summarize_range(&eligible, &range);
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
                button("date", 0, self.t("前日"), false).on_click(cx.listener(
                    |state, _, _, cx| {
                        if let Some(date) = state.date.checked_sub_days(Days::new(1)) {
                            state.select_review_date(date, cx);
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
                        state.select_review_date(date, cx);
                    }
                }),
            ));
        }
        controls = controls.child(
            button("date", 2, self.t("今日"), self.date == today())
                .on_click(cx.listener(|state, _, _, cx| state.select_review_date(today(), cx))),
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
                .on_click(cx.listener(move |state, _, _, cx| state.select_review_date(date, cx))),
            );
        }
        controls = controls
            .when(self.image_busy, |row| row.child(muted(self.t("画像を作成中…"))))
            .when(!self.image_busy, |row| row.child(
                button("image", 0, self.t("画像を保存"), false).on_click(cx.listener(
                    |state, _, window, cx| {
                        state.export_review(false, window, cx);
                        cx.notify();
                    },
                )),
            ))
            .when(!self.image_busy, |row| row.child(
                button("image", 1, self.t("画像をコピー"), false).on_click(cx.listener(
                    |state, _, window, cx| {
                        state.export_review(true, window, cx);
                        cx.notify();
                    },
                )),
            ));
        let mut body = column()
            .gap_5()
            .child(controls)
            .child(self.review_date_controls(cx))
            .child(self.activity_overview(cx))
            .when_some(self.image_status.clone(), |body, status| {
                body.child(muted(status))
            })
            .child(self.filters(false, cx))
            .child(self.session_controls(&eligible, cx))
            .child(self.activity_summary(self.review_session, cx))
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
                    .flex_wrap()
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
                    }))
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
                            state.save_settings();
                            cx.notify();
                        })),
                    ),
            );
        if self.review_updates {
            body = body.child(row().flex_wrap().gap_2().children(
                ReviewSection::ALL.into_iter().map(|section| {
                    let enabled = self.config.review_sections.contains(&section);
                    button(
                        "review-section",
                        section as usize,
                        format!(
                            "{}  {}",
                            if enabled { "✓" } else { "□" },
                            self.t(section.label())
                        ),
                        enabled,
                    )
                    .on_click(cx.listener(move |state, _, _, cx| {
                        if !state.config.review_sections.remove(&section) {
                            state.config.review_sections.insert(section);
                        }
                        state.save_settings();
                        cx.notify();
                    }))
                }),
            ));
            if self.config.review_sections.is_empty() {
                body = body.child(muted(self.t("表示する更新項目を選んでください。")));
            }
            for &section in &self.config.review_sections {
                let selected = updates
                    .iter()
                    .filter(|update| section.matches(update))
                    .map(|update| update.play)
                    .collect::<Vec<_>>();
                body = body
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(self.t(section.label())),
                    )
                    .child(self.play_list(
                        &selected,
                        false,
                        Some(&updates),
                        section as usize + 1,
                        cx,
                    ));
            }
        } else {
            body = body.child(self.play_list(&plays, false, Some(&updates), 0, cx));
        }
        body
    }

    fn export_review(&mut self, copy: bool, window: &Window, cx: &mut Context<Self>) {
        if self.image_busy {
            return;
        }
        let ReviewRecords { plays, updates, .. } = self.review_records();
        let mut selected_tables = self
            .config
            .history_tables
            .iter()
            .cloned()
            .collect::<BTreeSet<_>>();
        if selected_tables.is_empty() && !self.config.history_table.is_empty() {
            selected_tables.insert(self.config.history_table.clone());
        }
        let levels = history_levels(&plays, &self.data.charts, &selected_tables);
        let lang = self.config.language;
        let make_row = |play: &Play, section: &str| {
            let update = updates.iter().find(|u| std::ptr::eq(u.play, play));
            let cells = play_cells(play, update, lang);
            let (mode, keys) = mode_columns(play);
            let options = if !play.options.is_empty() {
                &play.options
            } else if play.source != Source::Djmax && !play.variant.is_empty() {
                &play.variant
            } else {
                lang.text("不明")
            };
            ImageRow {
                section: section.to_owned(),
                game: play.source.label().to_owned(),
                time: play.at.and_then(japan_time).map_or_else(
                    || "—".into(),
                    |t| {
                        t.format(if self.review_session.is_some() {
                            "%m/%d%n%H:%M"
                        } else {
                            "%H:%M"
                        })
                        .to_string()
                    },
                ),
                level: levels
                    .get(&history_key(play.source, &play.chart))
                    .map_or_else(
                        || "—".into(),
                        |l| l.iter().cloned().collect::<Vec<_>>().join("  "),
                    ),
                title: chart_title(play, lang),
                keys,
                accuracy: supplemental_score(play),
                metadata: [
                    if play.source == Source::Osu {
                        &play.level
                    } else {
                        ""
                    },
                    play.artist.as_str(),
                    mode,
                    if play.source == Source::Djmax {
                        &play.variant
                    } else {
                        ""
                    },
                    lang.text(play.kind.label()),
                    play.bmz_rule.map_or("", BmzRule::label),
                    play.bmz_input.map_or("", |i| lang.text(i.label())),
                ]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("  ·  "),
                options: lang.format("オプション  {options}", &[("options", lang.text(options))]),
                score: cells[0].0.clone(),
                score_change: cells[0].1.clone(),
                lamp: cells[1].0.clone(),
                lamp_change: cells[1].1.clone(),
                misses: cells[2].0.clone(),
                misses_change: cells[2].1.clone(),
            }
        };
        let mut rows = Vec::new();
        if self.review_updates {
            for &section in &self.config.review_sections {
                rows.extend(
                    updates
                        .iter()
                        .filter(|update| section.matches(update))
                        .map(|u| make_row(u.play, lang.text(section.label()))),
                );
            }
        } else {
            rows.extend(plays.iter().map(|p| make_row(p, "")));
        }
        let (title, period) = self.review_session.map_or_else(
            || ("日次振り返り", self.date.format("%Y/%m/%d").to_string()),
            |(start, end)| ("日またぎセッション", session_label(start, end)),
        );
        let data = ImageData {
            palette: ImagePalette::new(self.config.light_theme),
            title: format!("{}  {}", lang.text(title), period),
            subtitle: format!(
                "{}  ·  {}\n{}",
                lang.text(self.filter.label()),
                lang.text(if self.review_updates {
                    "更新別"
                } else {
                    "プレー順"
                }),
                self.activity_line(self.review_session)
            ),
            input_highlight: Some(crate::image_export::ImageHighlight {
                label: lang
                    .text(if self.review_session.is_some() {
                        "セッションの打鍵数"
                    } else {
                        "その日の打鍵数"
                    })
                    .to_owned(),
                value: self.activity_values(self.review_session)[0].clone(),
            }),
            headers: vec![
                "",
                lang.text("ゲーム"),
                lang.text("難易度表"),
                lang.text("曲名"),
                lang.text("スコア"),
                lang.text("クリア"),
                lang.text("ミス数"),
                lang.text("キー数"),
            ]
            .into_iter()
            .map(str::to_owned)
            .collect(),
            empty: lang
                .text("該当するプレー・記録更新はありません。")
                .to_owned(),
            font: lang.font().to_owned(),
            path: None,
            rows,
            stats_rows: None,
            copy,
        };
        let name = self.review_session.map_or_else(
            || format!("RhythStats-{}.png", self.date),
            |(start, end)| format!("RhythStats-session-{start}-{end}.png"),
        );
        self.export_image(data, name, window, cx);
    }
}

fn session_label(start: i64, end: i64) -> String {
    let format = |at| {
        japan_time(at).map_or_else(
            || "—".into(),
            |time| time.format("%Y/%m/%d %H:%M").to_string(),
        )
    };
    format!("{} ～ {}", format(start), format(end))
}
