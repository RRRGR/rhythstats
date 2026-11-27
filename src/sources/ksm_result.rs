//! Recognition of the stock and bundled enhanced/vertical K-Shoot result layouts.
use crate::model::Lamp;
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct ResultFrame {
    pub title: String,
    pub native_title: Option<String>,
    pub artist: String,
    pub mode: String,
    pub level: String,
    pub score: i64,
    pub lamp: Option<Lamp>,
    pub misses: Option<i64>,
    pub total_notes: Option<i64>,
}

struct Line<'a> {
    text: &'a str,
    x: f64,
    y: f64,
}
#[derive(Clone, Copy)]
struct Layout {
    cx: f64,
    cy: f64,
    scale: f64,
    banner_x: f64,
    banner_y: f64,
    canvas_width: f64,
    canvas_height: f64,
    offset_x: f64,
    offset_y: f64,
    pixel_scale: f64,
}

fn layouts(data: &Value) -> Vec<Layout> {
    let (Some(w), Some(h)) = (
        data.get("width").and_then(Value::as_f64),
        data.get("height").and_then(Value::as_f64),
    ) else {
        return vec![];
    };
    if w <= 0.0 || h <= 0.0 {
        return vec![];
    }
    let s = h / 480.0;
    let width = w / s;
    let mut result: Vec<_> = [-2.0, -83.0]
        .into_iter()
        .map(|dx| Layout {
            cx: width / 2.0 + dx,
            cy: 265.0,
            scale: 0.5874,
            banner_x: width / 2.0,
            banner_y: 30.0,
            canvas_width: width,
            canvas_height: 480.0,
            offset_x: 0.0,
            offset_y: 0.0,
            pixel_scale: s,
        })
        .collect();
    // The vertical mod uses Contain, so its canvas can be letterboxed even
    // when the client window itself is landscape.
    let s = (w / 720.0).min(h / 1280.0);
    result.push(Layout {
        cx: 235.0,
        cy: 641.0,
        scale: 0.785,
        banner_x: 353.0,
        banner_y: 313.0,
        canvas_width: w / s,
        canvas_height: h / s,
        offset_x: (w - 720.0 * s) / 2.0,
        offset_y: (h - 1280.0 * s) / 2.0,
        pixel_scale: s,
    });
    result
}
fn lines<'a>(data: &'a Value, key: &str) -> Vec<Line<'a>> {
    data.get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| {
            Some(Line {
                text: v.get("text")?.as_str()?.trim(),
                x: v.get("x")?.as_f64()?,
                y: v.get("y")?.as_f64()?,
            })
        })
        .collect()
}
impl Layout {
    fn point(&self, line: &Line<'_>) -> (f64, f64) {
        (
            (line.x * self.canvas_width * self.pixel_scale - self.offset_x) / self.pixel_scale,
            (line.y * self.canvas_height * self.pixel_scale - self.offset_y) / self.pixel_scale,
        )
    }
    fn panel(&self, line: &Line<'_>, x1: f64, y1: f64, x2: f64, y2: f64) -> bool {
        let (x, y) = self.point(line);
        let x = (x - self.cx) / self.scale;
        let y = (y - self.cy) / self.scale;
        x >= x1 && x <= x2 && y >= y1 && y <= y2
    }
    fn banner(&self, line: &Line<'_>) -> bool {
        let (x, y) = self.point(line);
        let (half_width, half_height) = if self.scale > 0.7 {
            (304.0, 30.0)
        } else {
            (180.0, 18.0)
        };
        (x - self.banner_x).abs() <= half_width && (y - self.banner_y).abs() <= half_height
    }
}
fn normalized(s: &str) -> String {
    s.to_ascii_uppercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}
fn banner_lamp(s: &str) -> Option<Lamp> {
    let s = normalized(s);
    let (rank, name) = if s.contains("FAILED") || s.contains("FRILED") {
        (1, "Failed")
    } else if s.contains("PERFECT") {
        (6, "Perfect")
    } else if s.contains("FULLCOMBO") {
        (5, "Full combo")
    } else if s.contains("CLEAR") || s.contains("CLERR") {
        if s.contains("HARD") {
            (4, "Hard clear")
        } else if s.contains("EASY") {
            (2, "Easy clear")
        } else {
            (3, "Clear")
        }
    } else {
        return None;
    };
    Some(Lamp {
        rank,
        name: name.into(),
    })
}
fn label_end(text: &str, label: &str) -> Option<usize> {
    let aliases: &[&str] = match label {
        "CRITICAL" => &["CRITICAL", "CRITICRL"],
        "NEAR" => &["NEAR", "NERR"],
        "ERROR" => &["ERROR"],
        _ => &[],
    };
    aliases
        .iter()
        .find_map(|alias| text.find(alias).map(|i| i + alias.len()))
}
fn has_label(lines: &[Line<'_>], layout: Layout, label: &str, y: f64) -> bool {
    lines.iter().any(|l| {
        layout.panel(l, -155.0, y - 25.0, 120.0, y + 20.0)
            && label_end(&normalized(l.text), label).is_some()
    })
}
fn valid_result(lines: &[Line<'_>], layout: Layout) -> bool {
    let labels = [
        has_label(lines, layout, "CRITICAL", 194.0),
        has_label(lines, layout, "NEAR", 248.0),
        has_label(lines, layout, "ERROR", 302.0),
    ]
    .into_iter()
    .filter(|x| *x)
    .count();
    labels == 3
        || (labels >= 2
            && lines
                .iter()
                .any(|l| layout.banner(l) && banner_lamp(l.text).is_some()))
}
pub fn is_result(data: &Value) -> bool {
    let ls = lines(data, "lines");
    layouts(data).into_iter().any(|l| valid_result(&ls, l))
}
fn number(s: &str, max: i64) -> Option<i64> {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '0'..='9' => out.push(c),
            'O' | 'o' => out.push('0'),
            'I' | 'l' | '|' => out.push('1'),
            ',' | ' ' | '.' => {}
            _ => return None,
        }
    }
    (!out.is_empty())
        .then(|| out.parse::<i64>().ok())
        .flatten()
        .filter(|n| *n <= max)
}
fn count(lines: &[Line<'_>], layout: Layout, label: &str, y: f64) -> Option<i64> {
    lines
        .iter()
        .filter(|l| layout.panel(l, -150.0, y - 23.0, 220.0, y + 20.0))
        .find_map(|l| {
            let upper = l.text.to_ascii_uppercase();
            if let Some(end) = label_end(&upper, label) {
                number(upper.get(end..)?.trim(), 100_000)
            } else if layout.panel(l, 40.0, y - 23.0, 220.0, y + 20.0) {
                number(l.text, 100_000)
            } else {
                None
            }
        })
}
pub fn parse(data: &Value) -> Option<ResultFrame> {
    let ls = lines(data, "lines");
    let native = lines(data, "native_lines");
    for layout in layouts(data) {
        if !valid_result(&ls, layout) {
            continue;
        }
        let pick = |x1, y1, x2, y2| {
            ls.iter()
                .find(|l| layout.panel(l, x1, y1, x2, y2))
                .map(|l| l.text)
        };
        let native_title = native
            .iter()
            .find(|l| layout.panel(l, -220.0, -345.0, 255.0, -305.0) && !l.text.is_empty())
            .map(|l| l.text);
        let Some(title) = pick(-220.0, -345.0, 255.0, -305.0)
            .filter(|s| !s.is_empty())
            .or(native_title)
        else {
            continue;
        };
        let artist = pick(-220.0, -305.0, 255.0, -275.0).unwrap_or("");
        // Score is the large central score, not the enhanced layout's best-score panel.
        let Some(score) = ls
            .iter()
            .filter(|l| layout.panel(l, -220.0, 45.0, 265.0, 115.0))
            .filter(|l| {
                (7..=8).contains(&l.text.chars().filter(|c| c.is_ascii_alphanumeric()).count())
            })
            .find_map(|l| number(l.text, 10_000_000))
        else {
            continue;
        };
        let mode = ls
            .iter()
            .filter(|l| layout.panel(l, -220.0, -5.0, -95.0, 48.0))
            .find_map(|line| {
                let s = normalized(line.text);
                ["LIGHT", "CHALLENGE", "EXTENDED", "INFINITE"]
                    .into_iter()
                    .find(|v| s.contains(v))
            })
            .unwrap_or("")
            .to_ascii_lowercase();
        // OCR may combine the difficulty badge and "Lv 19" into one line.
        let level = ls
            .iter()
            .filter(|l| layout.panel(l, -200.0, -30.0, 45.0, 50.0))
            .find_map(|l| {
                let upper = l.text.to_ascii_uppercase();
                upper
                    .find("LV")
                    .and_then(|i| number(upper[i + 2..].trim_start_matches([' ', '.', ':']), 99))
                    .or_else(|| {
                        layout
                            .panel(l, -100.0, -30.0, 45.0, 50.0)
                            .then(|| number(l.text, 99))
                            .flatten()
                    })
            })
            .filter(|n| *n > 0)
            .map(|n| n.to_string())
            .unwrap_or_default();
        let critical = count(&ls, layout, "CRITICAL", 194.0);
        let near = count(&ls, layout, "NEAR", 248.0);
        let misses = count(&ls, layout, "ERROR", 302.0);
        let lamp = ls
            .iter()
            .filter(|l| layout.banner(l))
            .find_map(|l| banner_lamp(l.text).filter(|_| !normalized(l.text).contains("ASSIST")));
        let total_notes = lamp
            .as_ref()
            .is_some_and(|lamp| lamp.rank > 1)
            .then(|| critical.zip(near).zip(misses).map(|((a, b), c)| a + b + c))
            .flatten()
            .filter(|n| *n > 0);
        return Some(ResultFrame {
            title: title.into(),
            native_title: native_title.map(str::to_owned),
            artist: artist.into(),
            mode,
            level,
            score,
            lamp,
            misses,
            total_notes,
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn fixture() -> Value {
        json!({"width":720,"height":1280,"lines":[
            {"text":"CLEARED","x":0.40,"y":0.237},
            {"text":"Song Title","x":0.14,"y":0.295},
            {"text":"Artist","x":0.14,"y":0.317},
            {"text":"EXHAUST","x":0.11,"y":0.505},
            {"text":"17","x":0.25,"y":0.498},
            {"text":"9876543","x":0.14,"y":0.54},
            {"text":"CRITICAL 900","x":0.19,"y":0.615},
            {"text":"NEAR 90","x":0.19,"y":0.648},
            {"text":"ERROR 10","x":0.19,"y":0.681},
            {"text":"9999999","x":0.70,"y":0.54}
        ]})
    }
    #[test]
    fn vertical_reads_attempt_and_judgements() {
        let data = fixture();
        let frame = parse(&data).unwrap();
        assert_eq!(frame.title, "Song Title");
        assert_eq!(frame.score, 9_876_543);
        assert_eq!(frame.misses, Some(10));
        assert_eq!(frame.total_notes, Some(1000));
        assert_eq!(frame.lamp.unwrap().rank, 3);
    }
    #[test]
    fn reads_level_with_label_or_combined_difficulty() {
        let mut data = fixture();
        data["lines"][4]["text"] = json!("Lv 19");
        assert_eq!(parse(&data).unwrap().level, "19");
        data["lines"][3]["text"] = json!("INFINITE Lv 19");
        data["lines"].as_array_mut().unwrap().remove(4);
        let frame = parse(&data).unwrap();
        assert_eq!(frame.mode, "infinite");
        assert_eq!(frame.level, "19");
    }
    #[test]
    fn recognizes_observed_stock_english_ocr_result() {
        let data = json!({"width":2560,"height":1440,"lines":[
            {"text":"FRILED...","x":0.4355,"y":0.0521},
            {"text":"Musical chairs in the train","x":0.3801,"y":0.1438},
            {"text":"BenzeneDog","x":0.4719,"y":0.1903},
            {"text":"Lv 18","x":0.4258,"y":0.5708},
            {"text":"09160694","x":0.3789,"y":0.6146},
            {"text":"CRITICRL asso","x":0.4082,"y":0.775},
            {"text":"NERR","x":0.4082,"y":0.8444},
            {"text":"ERROR","x":0.4082,"y":0.9104},
            {"text":"0137","x":0.5523,"y":0.8410}
        ]});
        let frame = parse(&data).unwrap();
        assert_eq!(frame.title, "Musical chairs in the train");
        assert_eq!(frame.score, 9_160_694);
        assert_eq!(frame.level, "18");
        assert_eq!(frame.lamp.unwrap().rank, 1);
        assert_eq!(frame.misses, None);
        assert_eq!(frame.total_notes, None);
    }
    #[test]
    fn requires_result_anchors() {
        let mut data = fixture();
        data["lines"][0]["text"] = json!("menu");
        let frame = parse(&data).unwrap();
        assert_eq!(frame.score, 9_876_543);
        assert!(frame.lamp.is_none());
        data["lines"][6]["text"] = json!("unreadable");
        assert!(!is_result(&data));
        assert!(parse(&data).is_none());
    }
    #[test]
    fn does_not_invent_incomplete_totals() {
        let mut data = fixture();
        data["lines"][7]["text"] = json!("NEAR");
        assert_eq!(parse(&data).unwrap().total_notes, None);
    }
    #[test]
    fn reads_zero_padded_low_scores() {
        let mut data = fixture();
        data["lines"][5]["text"] = json!("00000320");
        assert_eq!(parse(&data).unwrap().score, 320);
    }
    #[test]
    fn portrait_canvas_can_be_letterboxed() {
        let mut data = fixture();
        data["width"] = json!(1280);
        for line in data["lines"].as_array_mut().unwrap() {
            let x = line["x"].as_f64().unwrap();
            line["x"] = json!((280.0 + x * 720.0) / 1280.0);
        }
        assert_eq!(parse(&data).unwrap().score, 9_876_543);
    }
    #[test]
    fn stock_and_enhanced_landscape() {
        for cx in [318.0, 237.0] {
            let x = |local: f64| (cx + local * 0.5874) / 640.0;
            let y = |local: f64| (265.0 + local * 0.5874) / 480.0;
            let data = json!({"width":1280,"height":960,"lines":[
                {"text":"CLEARED","x":0.4,"y":0.04},
                {"text":"Song","x":x(-100.0),"y":y(-330.0)},
                {"text":"Artist","x":x(-100.0),"y":y(-295.0)},
                {"text":"09876543","x":x(-100.0),"y":y(60.0)},
                {"text":"CRITICAL 900","x":x(-100.0),"y":y(185.0)},
                {"text":"NEAR 90","x":x(-100.0),"y":y(239.0)},
                {"text":"ERROR 10","x":x(-100.0),"y":y(293.0)}
            ]});
            let frame = parse(&data).unwrap();
            assert_eq!(frame.score, 9_876_543);
            assert_eq!(frame.total_notes, Some(1000));
        }
    }
}
