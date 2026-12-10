//! Convert supported 7-key BMS and BMSON charts into osu!mania beatmaps.
use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;
use std::{collections::HashMap, fs, path::Path};

#[derive(Clone)]
struct Note {
    lane: usize,
    beat: f64,
    end: Option<f64>,
}
#[derive(Clone, Copy)]
enum Change {
    Bpm(f64),
    Stop(f64),
}
struct Chart {
    title: String,
    artist: String,
    bpm: f64,
    changes: Vec<(f64, Change)>,
    notes: Vec<Note>,
}

/// Convert a single local chart. Unsupported chart layouts are rejected explicitly.
pub fn convert(path: &Path) -> Result<String> {
    if fs::metadata(path)?.len() > 16 * 1024 * 1024 {
        bail!("Chart too large");
    }
    let data =
        fs::read(path).with_context(|| format!("Failed to read chart: {}", path.display()))?;
    let ext = path
        .extension()
        .and_then(|x| x.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let chart = match ext.as_str() {
        "bmson" => parse_bmson(&data)?,
        "bms" | "bme" | "bml" => {
            let text = match std::str::from_utf8(&data) {
                Ok(s) => s.to_owned(),
                Err(_) => {
                    let (s, _, errors) = encoding_rs::SHIFT_JIS.decode(&data);
                    if errors {
                        bail!("Invalid BMS text encoding");
                    }
                    s.into_owned()
                }
            };
            parse_bms(&text)?
        }
        _ => bail!("Unsupported chart format"),
    };
    render(chart)
}
fn positive(n: f64, what: &str) -> Result<f64> {
    if !n.is_finite() || n <= 0.0 {
        bail!("Invalid {what}");
    }
    Ok(n)
}
fn base36(s: &str) -> Result<u32> {
    u32::from_str_radix(s, 36).map_err(|_| anyhow!("Invalid BMS object: {s}"))
}
fn lane(channel: &str) -> Option<usize> {
    match channel {
        "11" | "51" => Some(0),
        "12" | "52" => Some(1),
        "13" | "53" => Some(2),
        "14" | "54" => Some(3),
        "15" | "55" => Some(4),
        "18" | "58" => Some(5),
        "19" | "59" => Some(6),
        _ => None,
    }
}
fn parse_bms(text: &str) -> Result<Chart> {
    let mut title = String::new();
    let mut artist = String::new();
    let mut bpm = None;
    let mut bpms = HashMap::new();
    let mut stops = HashMap::new();
    let mut lengths = HashMap::new();
    let mut rows: Vec<(usize, String, String)> = Vec::new();
    let mut lnobj = None;
    for line in text.lines() {
        let line = line.trim_start_matches('\u{feff}').trim();
        if !line.starts_with('#') {
            continue;
        }
        let line = &line[1..];
        if line.len() >= 6
            && line.is_ascii()
            && line.as_bytes()[..3].iter().all(u8::is_ascii_digit)
            && line.as_bytes()[5] == b':'
        {
            let measure: usize = line[..3].parse()?;
            let channel = line[3..5].to_ascii_uppercase();
            let value = line[6..].trim();
            if channel == "02" {
                lengths.insert(measure, positive(value.parse()?, "measure length")?);
            } else {
                rows.push((measure, channel, value.to_owned()));
            }
            continue;
        }
        let (key, value) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let key = key.to_ascii_uppercase();
        let value = value.trim();
        match key.as_str() {
            "TITLE" => title = value.to_owned(),
            "ARTIST" => artist = value.to_owned(),
            "BPM" => bpm = Some(positive(value.parse()?, "BPM")?),
            "PLAYER" if value != "1" => bail!("Only single-player charts are supported"),
            "RANDOM" | "SETRANDOM" | "IF" | "ELSEIF" | "ELSE" | "ENDIF" | "ENDRANDOM" => {
                bail!("Randomized BMS charts are not supported")
            }
            "LNTYPE" if value != "1" => bail!("Unsupported long-note type"),
            "LNOBJ" => lnobj = Some(base36(value)?),
            _ if key.starts_with("BPM") && key.len() == 5 => {
                bpms.insert(base36(&key[3..])?, positive(value.parse()?, "BPM")?);
            }
            _ if key.starts_with("STOP") && key.len() == 6 => {
                stops.insert(base36(&key[4..])?, positive(value.parse()?, "STOP")? / 48.0);
            }
            _ => {}
        }
    }
    let max_measure = rows.iter().map(|r| r.0).max().unwrap_or(0);
    let mut starts = vec![0.0; max_measure + 1];
    for i in 1..starts.len() {
        starts[i] = starts[i - 1] + 4.0 * lengths.get(&(i - 1)).copied().unwrap_or(1.0);
    }
    let mut changes = Vec::new();
    let mut objects: Vec<(f64, String, u32)> = Vec::new();
    for (m, ch, data) in rows {
        if ch.starts_with('2') || ch.starts_with('6') {
            bail!("Double-play charts are not supported");
        }
        if !matches!(ch.as_str(), "03" | "08" | "09") && lane(&ch).is_none() {
            continue;
        }
        if !data.is_ascii() || data.len() % 2 != 0 {
            bail!("Invalid BMS object sequence");
        }
        let count = data.len() / 2;
        if count == 0 {
            continue;
        }
        for i in 0..count {
            let token = &data[2 * i..2 * i + 2];
            if token == "00" {
                continue;
            }
            let beat =
                starts[m] + 4.0 * lengths.get(&m).copied().unwrap_or(1.0) * i as f64 / count as f64;
            match ch.as_str() {
                "03" => changes.push((
                    beat,
                    Change::Bpm(positive(u32::from_str_radix(token, 16)? as f64, "BPM")?),
                )),
                "08" => changes.push((
                    beat,
                    Change::Bpm(
                        *bpms
                            .get(&base36(token)?)
                            .context("Undefined BPM reference")?,
                    ),
                )),
                "09" => changes.push((
                    beat,
                    Change::Stop(
                        *stops
                            .get(&base36(token)?)
                            .context("Undefined STOP reference")?,
                    ),
                )),
                _ => objects.push((beat, ch.clone(), base36(token)?)),
            }
        }
    }
    objects.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut notes: Vec<Note> = Vec::new();
    let mut long: [Option<f64>; 7] = [None; 7];
    let mut last: [Option<usize>; 7] = [None; 7];
    for (beat, ch, obj) in objects {
        let l = lane(&ch).unwrap();
        if ch.starts_with('5') {
            if let Some(start) = long[l].take() {
                if beat <= start {
                    bail!("Invalid long note");
                }
                notes.push(Note {
                    lane: l,
                    beat: start,
                    end: Some(beat),
                });
            } else {
                long[l] = Some(beat);
            }
        } else if Some(obj) == lnobj {
            let i = last[l].take().context("Long-note end without start")?;
            if notes[i].end.is_some() || notes[i].beat >= beat {
                bail!("Invalid long note");
            }
            notes[i].end = Some(beat);
        } else {
            last[l] = Some(notes.len());
            notes.push(Note {
                lane: l,
                beat,
                end: None,
            });
        }
    }
    if long.iter().any(Option::is_some) {
        bail!("Unterminated long note");
    }
    Ok(Chart {
        title,
        artist,
        bpm: bpm.context("Missing initial BPM")?,
        changes,
        notes,
    })
}

#[derive(Deserialize)]
struct Bmson {
    info: BmsonInfo,
    #[serde(default)]
    bpm_events: Vec<BpmEvent>,
    #[serde(default)]
    stop_events: Vec<StopEvent>,
    #[serde(default)]
    sound_channels: Vec<SoundChannel>,
}
#[derive(Deserialize)]
struct BmsonInfo {
    #[serde(default)]
    title: String,
    #[serde(default)]
    artist: String,
    init_bpm: f64,
    #[serde(default = "resolution")]
    resolution: f64,
    mode_hint: Option<String>,
}
fn resolution() -> f64 {
    240.0
}
#[derive(Deserialize)]
struct BpmEvent {
    y: f64,
    bpm: f64,
}
#[derive(Deserialize)]
struct StopEvent {
    y: f64,
    duration: f64,
}
#[derive(Deserialize)]
struct SoundChannel {
    #[serde(default)]
    notes: Vec<BmsonNote>,
}
#[derive(Deserialize)]
struct BmsonNote {
    x: u32,
    y: f64,
    #[serde(default)]
    l: f64,
}
fn parse_bmson(bytes: &[u8]) -> Result<Chart> {
    let doc: Bmson = serde_json::from_slice(bytes).context("Invalid BMSON")?;
    if doc.info.mode_hint.as_deref() != Some("beat-7k") {
        bail!("Only BMSON beat-7k charts are supported");
    }
    let res = positive(doc.info.resolution, "resolution")?;
    let bpm = positive(doc.info.init_bpm, "BPM")?;
    let mut changes = Vec::new();
    let mut notes = Vec::new();
    for e in doc.bpm_events {
        if !e.y.is_finite() || e.y < 0.0 {
            bail!("Invalid event position");
        }
        changes.push((e.y / res, Change::Bpm(positive(e.bpm, "BPM")?)));
    }
    for e in doc.stop_events {
        if !e.y.is_finite() || e.y < 0.0 {
            bail!("Invalid event position");
        }
        changes.push((e.y / res, Change::Stop(positive(e.duration, "STOP")? / res)));
    }
    for c in doc.sound_channels {
        for n in c.notes {
            if n.x == 0 || n.x == 8 {
                continue;
            }
            if n.x > 8 {
                bail!("Unsupported BMSON lane");
            }
            if !n.y.is_finite() || n.y < 0.0 || !n.l.is_finite() || n.l < 0.0 {
                bail!("Invalid note position");
            }
            notes.push(Note {
                lane: n.x as usize - 1,
                beat: n.y / res,
                end: if n.l > 0.0 {
                    Some((n.y + n.l) / res)
                } else {
                    None
                },
            });
        }
    }
    Ok(Chart {
        title: doc.info.title,
        artist: doc.info.artist,
        bpm,
        changes,
        notes,
    })
}
fn render(mut chart: Chart) -> Result<String> {
    if chart.notes.is_empty() {
        bail!("Chart contains no supported notes");
    }
    chart.changes.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut queries: Vec<f64> = chart
        .notes
        .iter()
        .flat_map(|n| std::iter::once(n.beat).chain(n.end))
        .collect();
    queries.extend(chart.changes.iter().map(|x| x.0));
    queries.sort_by(f64::total_cmp);
    queries.dedup_by(|a, b| *a == *b);
    let mut times = Vec::new();
    let mut timing = vec![(0.0, chart.bpm)];
    let mut beat = 0.0;
    let mut ms = 0.0;
    let mut bpm = chart.bpm;
    let mut idx = 0;
    for pos in queries {
        ms += (pos - beat) * 60000.0 / bpm;
        if !ms.is_finite() || ms > 3_600_000.0 {
            bail!("Unsupported chart duration");
        }
        beat = pos;
        times.push((pos, ms));
        while idx < chart.changes.len() && chart.changes[idx].0 == pos {
            if let Change::Bpm(b) = chart.changes[idx].1 {
                bpm = b;
                timing.push((ms, bpm));
            }
            idx += 1;
        }
        let mut j = idx;
        while j > 0 && chart.changes[j - 1].0 == pos {
            j -= 1;
            if let Change::Stop(duration) = chart.changes[j].1 {
                ms += duration * 60000.0 / bpm;
            }
        }
    }
    let time = |p: f64| -> f64 { times[times.binary_search_by(|x| x.0.total_cmp(&p)).unwrap()].1 };
    let clean = |s: &str| s.replace(['\r', '\n'], " ");
    let mut out = format!("osu file format v14\n\n[General]\nAudioFilename: audio.mp3\nMode: 3\n\n[Metadata]\nTitle:{}\nArtist:{}\nCreator:RhythStats\nVersion:7K\n\n[Difficulty]\nHPDrainRate:5\nCircleSize:7\nOverallDifficulty:8\nApproachRate:5\nSliderMultiplier:1.4\nSliderTickRate:1\n\n[TimingPoints]\n", clean(&chart.title), clean(&chart.artist));
    for (t, b) in timing {
        out.push_str(&format!("{t:.3},{:.9},4,2,0,100,1,0\n", 60000.0 / b));
    }
    out.push_str("\n[HitObjects]\n");
    chart
        .notes
        .sort_by(|a, b| a.beat.total_cmp(&b.beat).then(a.lane.cmp(&b.lane)));
    // BMSON may layer multiple sound samples on the same key.
    chart.notes.dedup_by(|later, first| {
        if later.beat == first.beat && later.lane == first.lane {
            if later.end > first.end {
                first.end = later.end;
            }
            true
        } else {
            false
        }
    });
    for n in chart.notes {
        let x = (2 * n.lane + 1) * 512 / 14;
        let start = time(n.beat).round() as i64;
        if let Some(end) = n.end {
            let end = time(end).round() as i64;
            if end <= start {
                bail!("Long note is too short to convert");
            }
            out.push_str(&format!("{x},192,{start},128,0,{end}:0:0:0:0:\n"));
        } else {
            out.push_str(&format!("{x},192,{start},1,0,0:0:0:0:\n"));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scratch_does_not_change_seven_key_estimate() {
        let mut chart = String::from("#BPM 180\n");
        for m in 1..=48 {
            for (i, lane) in [11, 12, 13, 14, 15, 18, 19].iter().enumerate() {
                let row = (0..16)
                    .map(|j| if (j + m) % 7 == i { "01" } else { "00" })
                    .collect::<String>();
                chart.push_str(&format!("#{m:03}{lane}:{row}\n"));
            }
        }
        let osu = render(parse_bms(&chart).unwrap()).unwrap();
        chart.push_str("#00116:01010101\n#00256:0101\n");
        assert_eq!(osu, render(parse_bms(&chart).unwrap()).unwrap());
        let result = dan_calc::estimate(&osu, &Default::default()).unwrap();
        assert_eq!(result.key_count, 7);
        assert!(result.primary.is_some(), "{result:?}");
    }
    #[test]
    fn bms_timing_and_long_notes() {
        let c = parse_bms("#TITLE Test\n#BPM 120\n#BPM01 240\n#STOP01 48\n#00108:0001\n#00109:0001\n#00111:0101\n#00251:0101\n").unwrap();
        let s = render(c).unwrap();
        assert!(s.contains("36,192,2000,1"));
        assert!(s.contains("36,192,3000,1"));
        assert!(s.contains("36,192,3750,128,0,4250:"));
    }
    #[test]
    fn bmson_parses_and_ignores_scratch() {
        let c = parse_bmson(br#"{"info":{"mode_hint":"beat-7k","init_bpm":120,"resolution":240},"sound_channels":[{"notes":[{"x":1,"y":240,"l":240},{"x":8,"y":0}]}]}"#).unwrap();
        let s = render(c).unwrap();
        assert!(s.contains("36,192,500,128,0,1000:"));
        assert_eq!(s.matches(",192,").count(), 1);
    }
    #[test]
    fn rejects_random_and_double_play() {
        assert!(parse_bms("#BPM 120\n#RANDOM 2").is_err());
        assert!(parse_bms("#BPM 120\n#00121:01").is_err());
    }
}
