use super::*;
use crate::input_overlay::{InputOverlay, SLOTS};

impl Drop for Dashboard {
    fn drop(&mut self) {
        self.live_input.stop();
    }
}

impl Dashboard {
    pub(super) fn publish_input_totals(&self) {
        if let Some(server) = &self.input_overlay {
            let (day, lifetime) = self.data.activity.totals(Filter::All, today());
            server.set_totals(self.config.raw_counts, day.presses, lifetime.presses);
        }
    }

    fn activity_values(&self) -> [String; 3] {
        let (day, lifetime) = self.data.activity.totals(self.filter, self.date);
        let (presses, all) = if self.config.raw_counts {
            (
                Some(self.live_input.count_on(self.date)),
                Some(self.live_input.snapshot().counts_total.values().sum()),
            )
        } else {
            (day.presses, lifetime.presses)
        };
        let number = |n: Option<u64>| n.map_or_else(|| "—".into(), |n| n.to_string());
        [
            number(presses),
            number(all),
            day.seconds.map_or_else(
                || "—".into(),
                |s| format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60),
            ),
        ]
    }

    pub(super) fn activity_line(&self) -> String {
        let [daily, total, time] = self.activity_values();
        let mode = self.t(if self.config.raw_counts {
            "実測（RAW）"
        } else {
            "履歴から推定"
        });
        format!(
            "{} · {} {} · {} {} · {} {}",
            mode,
            self.t("その日の打鍵数"),
            daily,
            self.t("累計打鍵数"),
            total,
            self.t("その日の演奏時間（推定）"),
            time
        )
    }

    pub(super) fn activity_summary(&self, cx: &mut Context<Self>) -> Div {
        let values = self.activity_values();
        let needs_setup = self.config.raw_counts && !self.live_input.snapshot().enabled;
        panel()
            .p_4()
            .gap_3()
            .child(
                row().gap_2().child(muted(self.t("打鍵数の表示"))).children(
                    [(false, "履歴から推定"), (true, "実測（RAW）")]
                        .into_iter()
                        .map(|(raw, label)| {
                            button(
                                "count-method",
                                usize::from(raw),
                                self.t(label),
                                self.config.raw_counts == raw,
                            )
                            .on_click(cx.listener(
                                move |state, _, _, cx| {
                                    state.config.raw_counts = raw;
                                    state.persist_preferences();
                                    state.publish_input_totals();
                                    cx.notify();
                                },
                            ))
                        }),
                ),
            )
            .child(
                row().flex_wrap().gap_5().children(
                    ["その日の打鍵数", "累計打鍵数", "その日の演奏時間（推定）"]
                        .into_iter()
                        .zip(values)
                        .map(|(label, value)| {
                            column()
                                .gap_1()
                                .child(muted(self.t(label)))
                                .child(div().text_size(px(22.)).child(value))
                        }),
                ),
            )
            .when(needs_setup, |card| {
                card.child(
                    row().child(
                        button(
                            "input-settings-shortcut",
                            0,
                            self.t("設定で入力計測を有効にする"),
                            false,
                        )
                        .on_click(cx.listener(|state, _, _, cx| {
                            state.tab = Tab::Settings;
                            cx.notify();
                        })),
                    ),
                )
            })
    }

    pub(super) fn input_settings(&self, cx: &mut Context<Self>) -> Div {
        let snapshot = self.live_input.snapshot();
        let enabled = snapshot.enabled;
        let mut card = panel()
            .p_4()
            .gap_3()
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(self.t("入力計測・配信")),
            )
            .child(
                row()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        button(
                            "capture-toggle",
                            0,
                            format!(
                                "{}  {}",
                                if enabled { "✓" } else { "□" },
                                self.t("起動中の入力を計測")
                            ),
                            enabled,
                        )
                        .on_click(cx.listener(move |state, _, _, cx| {
                            state.live_input.set_enabled(!enabled);
                            cx.notify();
                        })),
                    )
                    .child(
                        button(
                            "input-obs-toggle",
                            0,
                            format!(
                                "{}  {}",
                                if self.config.input_overlay_enabled {
                                    "✓"
                                } else {
                                    "□"
                                },
                                self.t("OBS ブラウザソース")
                            ),
                            self.config.input_overlay_enabled,
                        )
                        .on_click(cx.listener(|state, _, _, cx| {
                            if state.input_overlay.take().is_some()
                                || state.config.input_overlay_enabled
                            {
                                state.config.input_overlay_enabled = false;
                            } else {
                                match InputOverlay::start(state.live_input.clone()) {
                                    Ok(server) => {
                                        state.input_overlay = Some(server);
                                        state.config.input_overlay_enabled = true;
                                        state.ui_error = None;
                                    }
                                    Err(e) => state.ui_error = Some(format!("OBS: {e}")),
                                }
                            }
                            state.persist_preferences();
                            state.publish_input_totals();
                            cx.notify();
                        })),
                    ),
            );
        if let Some(server) = &self.input_overlay {
            card = card
                .child(muted(
                    self.t("OBS のブラウザソースに貼り付ける URL をコピー"),
                ))
                .child(
                    row().gap_2().flex_wrap().children(
                        [("合計のみ", "counts"), ("IIDX", "iidx"), ("SDVX", "sdvx")]
                            .into_iter()
                            .enumerate()
                            .map(|(index, (label, path))| {
                                let url = format!("{}/{}", server.url(), path);
                                button(
                                    "input-url",
                                    index,
                                    format!("{}  {}", self.t(label), url),
                                    false,
                                )
                                .on_click(cx.listener(
                                    move |_, _, _, cx| {
                                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                            url.clone(),
                                        ))
                                    },
                                ))
                            }),
                    ),
                );
        }
        if let Some(error) = snapshot.error {
            card = card.child(muted(error));
        }
        if !enabled {
            return card;
        }

        card = card
            .child(muted(self.t(
                "割り当て先を選び、計測するキー・ボタンを押すか、つまみを回してください。",
            )))
            .child(
                row().gap_2().children(
                    ["その他のキー", "IIDX", "SDVX"]
                        .into_iter()
                        .enumerate()
                        .map(|(index, label)| {
                            button(
                                "input-group",
                                index,
                                self.t(label),
                                index == self.binding_group,
                            )
                            .on_click(cx.listener(
                                move |state, _, _, cx| {
                                    state.binding_group = index;
                                    state.live_input.cancel_learn();
                                    cx.notify();
                                },
                            ))
                        }),
                ),
            );
        let mut slots: Vec<(String, String)> = Vec::new();
        if self.binding_group == 0 {
            for id in snapshot.bindings.keys().filter(|id| id.starts_with("key_")) {
                slots.push((id.clone(), self.t("キー・ボタン").into()));
            }
            let index = (1..)
                .find(|i| !snapshot.bindings.contains_key(&format!("key_{i}")))
                .unwrap();
            slots.push((format!("key_{index}"), self.t("入力を追加").into()));
        } else {
            let prefix = if self.binding_group == 1 {
                "iidx_"
            } else {
                "sdvx_"
            };
            slots.extend(
                SLOTS
                    .iter()
                    .filter(|(id, _)| id.starts_with(prefix))
                    .map(|(id, label)| (id.to_string(), label.to_string())),
            );
        }
        card.child(
            row()
                .flex_wrap()
                .gap_2()
                .children(slots.into_iter().enumerate().map(|(index, (id, label))| {
                    let listening = snapshot.learning.as_ref() == Some(&id);
                    let binding = snapshot.bindings.get(&id);
                    let label = if listening {
                        format!("{} · {}", label, self.t("入力待ち（取消）"))
                    } else if let Some(binding) = binding {
                        format!("{label} · {}", binding.label())
                    } else {
                        label
                    };
                    let clear_id = id.clone();
                    row()
                        .gap_1()
                        .child(
                            button("bind-input", index, label, listening).on_click(cx.listener(
                                move |state, _, _, cx| {
                                    state.last_input_display = None;
                                    if listening {
                                        state.live_input.cancel_learn();
                                    } else {
                                        state.live_input.learn(id.clone());
                                    }
                                    cx.notify();
                                },
                            )),
                        )
                        .when(binding.is_some(), |r| {
                            r.child(
                                button("unbind-input", index, self.t("解除"), false).on_click(
                                    cx.listener(move |state, _, _, cx| {
                                        state.live_input.clear_binding(&clear_id);
                                        cx.notify();
                                    }),
                                ),
                            )
                        })
                })),
        )
    }
}
