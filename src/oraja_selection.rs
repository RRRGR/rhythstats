//! Keep selection analysis off both the statistics worker and the pipe reader.
use crate::{model::Source, oraja_live::Live, oraja_window::show};
use serde_json::Value;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex},
    time::Duration,
};

#[derive(Default, Clone)]
pub struct Listener(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    current: Option<Live>,
    worker: Option<Worker>,
}

struct Worker {
    send: mpsc::Sender<Option<Live>>,
    // Serialize invalidation and publication so a late result can never restore a hidden HUD.
    revision: Arc<Mutex<u64>>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.update(None);
    }
}

impl Worker {
    fn update(&self, live: Option<Live>) {
        let mut rev = self.revision.lock().unwrap();
        *rev += 1;
        show(None);
        let _ = self.send.send(live);
    }
}

impl Listener {
    pub fn configure(&self, enabled: bool, source: Source, root: &Path, out: &Path, exited: bool) {
        let mut state = self.0.lock().unwrap();
        if exited {
            state.current = None;
            state.worker = None;
        }
        if !enabled {
            state.worker = None;
        } else if state.worker.is_none() {
            let (send, rx) = mpsc::channel();
            let revision = Arc::new(Mutex::new(0));
            let counter = revision.clone();
            let root = root.to_owned();
            let model = out.join("walkure-recommendation-model.json.gz");
            if std::thread::Builder::new()
                .name("mania-7k".into())
                .stack_size(8 * 1024 * 1024)
                .spawn(move || run(source, root, model, rx, counter))
                .is_ok()
            {
                let worker = Worker { send, revision };
                if state.current.is_some() {
                    worker.update(state.current.clone());
                }
                state.worker = Some(worker);
            }
        }
    }

    pub fn event(&self, event: &Value) {
        let next = match Live::from_event(event) {
            Some(live)
                if live.scene == "select" && (!live.sha256.is_empty() || !live.md5.is_empty()) =>
            {
                Some(live)
            }
            Some(_) => None,
            None if matches!(
                event["event"].as_str(),
                Some("song_play" | "song_play_end" | "song_result")
            ) =>
            {
                None
            }
            None if event["scene"].is_string() => None,
            None => return,
        };
        let mut state = self.0.lock().unwrap();
        if state.current != next {
            state.current = next;
            if let Some(worker) = &state.worker {
                worker.update(state.current.clone());
            }
        }
    }
}

fn run(
    source: Source,
    root: PathBuf,
    model: PathBuf,
    rx: mpsc::Receiver<Option<Live>>,
    revision: Arc<Mutex<u64>>,
) {
    let mut ratings = HashMap::new();
    if let Ok(Value::Array(entries)) = crate::oraja_walkure::load_model(&model) {
        for e in entries {
            if e["entryType"] == "chart" {
                if let Some(md5) = e["md5"].as_str() {
                    ratings.insert(
                        md5.to_ascii_lowercase(),
                        walkure(&e["clearDifficultyStarRatings"]),
                    );
                }
            }
        }
    }
    let mut cache = HashMap::new();
    let mut seen = 0;
    while let Ok(mut next) = rx.recv() {
        seen += 1;
        while let Ok(newer) = rx.recv_timeout(Duration::from_millis(120)) {
            next = newer;
            seen += 1;
        }
        let Some(live) = next else { continue };
        if *revision.lock().unwrap() != seen {
            continue;
        }
        let (md5, path) = crate::oraja_lookup::lookup(source, &root, &live.sha256, &live.md5)
            .unwrap_or_else(|_| (live.md5.clone(), None));
        let stars = ratings
            .get(if md5.is_empty() { &live.md5 } else { &md5 })
            .map(String::as_str)
            .unwrap_or("Walkure    —");
        let title = live.title.replace(['\n', '\r'], " ");
        let publish = |dan: &str| {
            let rev = revision.lock().unwrap();
            if *rev == seen {
                show(Some(format!("{title}\n{dan}\n{stars}")));
            }
        };
        let key = if live.sha256.is_empty() {
            &live.md5
        } else {
            &live.sha256
        };
        if let Some(dan) = cache.get(key) {
            publish(String::as_str(dan));
        } else if let Some(path) = path {
            publish(&details("…", &[], &[], None));
            if let Some(dan) = estimate(&path) {
                publish(&dan);
                cache.insert(key.clone(), dan);
            } else {
                publish(&details("—", &[], &[], None));
            }
        } else {
            publish(&details("—", &[], &[], None));
        }
    }
}

fn walkure(stars: &Value) -> String {
    let rating = |k: &str| {
        stars[k]
            .as_f64()
            .map_or_else(|| "—".into(), |v| format!("★{v:.2}"))
    };
    format!(
        "Walkure    EASY {}     NORMAL {}\n                  HARD {}     FC {}",
        rating("easy"),
        rating("normal"),
        rating("hard"),
        rating("fullCombo")
    )
}

fn estimate(path: &Path) -> Option<String> {
    let osu = crate::oraja_chart::convert(path).ok()?;
    let result = dan_calc::estimate(&osu, &Default::default()).ok()?;
    let dan = result.primary.as_ref().map_or_else(
        || "—".to_owned(),
        |dan| {
            let ln = if dan.family == dan_calc::Family::Ln {
                "LN "
            } else {
                ""
            };
            format!("{ln}{}", label(&dan.label, dan.variant))
        },
    );
    Some(details(
        &dan,
        &result.tiles,
        &result.tile_tags,
        result.msd.as_deref(),
    ))
}

fn skill_name(id: &str) -> String {
    match id {
        "lngeneral" => "LN General".into(),
        "lnrelease" => "LN Release".into(),
        "lninverse" => "LN Inverse".into(),
        "lntech" => "LN Tech".into(),
        "lnhybrid" => "LN Hybrid".into(),
        "lntechnical" => "LN Technical".into(),
        "lnwalls" => "LN Walls".into(),
        "lnspeed" => "LN Speed".into(),
        "chordjack" => "Chordjack".into(),
        "speedjack" => "Speedjack".into(),
        "chordstream" => "Chordstream".into(),
        _ => {
            let mut chars = id.chars();
            format!(
                "{}{}",
                chars
                    .next()
                    .map(|c| c.to_uppercase().to_string())
                    .unwrap_or_default(),
                chars.as_str()
            )
        }
    }
}

fn details(
    dan: &str,
    tiles: &[String],
    tags: &[(String, Vec<String>)],
    msd: Option<&[(String, f64)]>,
) -> String {
    let types = if tiles.is_empty() {
        "—".into()
    } else {
        tiles
            .iter()
            .map(|id| skill_name(id))
            .collect::<Vec<_>>()
            .join(" / ")
    };
    let mut patterns = Vec::new();
    for (_, values) in tags {
        for value in values {
            let name = skill_name(value);
            if !patterns.contains(&name) {
                patterns.push(name);
            }
        }
    }
    let pattern = if patterns.is_empty() {
        "—".into()
    } else {
        patterns.join(" / ")
    };
    let overall = msd
        .and_then(|values| {
            values
                .iter()
                .find(|(key, value)| key.eq_ignore_ascii_case("overall") && value.is_finite())
        })
        .map_or_else(|| "—".into(), |(_, value)| format!("{value:.2}"));
    format!("osu!mania 7K    {dan}\nType    {types}\nPattern    {pattern}\nMSD    {overall}")
}

fn label(base: &str, variant: Option<&str>) -> String {
    let tier = match variant {
        Some("--") => "Low",
        Some("-") => "Mid/Low",
        Some("+") => "Mid/High",
        Some("++") => "High",
        _ => "Mid",
    };
    if let Ok(n) = base.parse::<u32>() {
        let suffix = match (n % 100, n % 10) {
            (11..=13, _) => "th",
            (_, 1) => "st",
            (_, 2) => "nd",
            (_, 3) => "rd",
            _ => "th",
        };
        return format!("{n}{suffix} {tier}");
    }
    let mut chars = base.chars();
    let initial = chars
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default();
    format!("{initial}{} {tier}", chars.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn readable_tiers_and_missing_ratings() {
        assert_eq!(label("5", Some("--")), "5th Low");
        assert_eq!(label("gamma", None), "Gamma Mid");
        assert_eq!(
            walkure(&serde_json::json!({"easy":0.73,"normal":2.56,"hard":4.34,"fullCombo":null})),
            "Walkure    EASY ★0.73     NORMAL ★2.56\n                  HARD ★4.34     FC —"
        );
    }

    #[test]
    fn details_render_types_patterns_and_overall_msd() {
        let tiles = vec!["lngeneral".into(), "lnrelease".into()];
        let tags = vec![
            (
                "lngeneral".into(),
                vec!["chordstream".into(), "delay".into()],
            ),
            ("lnrelease".into(), vec!["delay".into()]),
        ];
        let msd = vec![("Stream".into(), 14.0), ("Overall".into(), 17.456)];
        assert_eq!(details("LN 5th Mid", &tiles, &tags, Some(&msd)), "osu!mania 7K    LN 5th Mid\nType    LN General / LN Release\nPattern    Chordstream / Delay\nMSD    17.46");
    }

    #[test]
    fn details_show_missing_values() {
        let msd = vec![("Overall".into(), f64::NAN)];
        assert_eq!(
            details("—", &[], &[], Some(&msd)),
            "osu!mania 7K    —\nType    —\nPattern    —\nMSD    —"
        );
    }
}
