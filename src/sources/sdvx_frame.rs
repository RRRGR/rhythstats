//! Screen recognition based on sdvx_helper's Apache-2.0 templates and layout.
use crate::model::Lamp;
use anyhow::Result;
use image::{imageops::FilterType, DynamicImage};
use std::{
    collections::HashMap,
    path::Path,
    sync::{Mutex, OnceLock},
};

#[derive(Default, Debug)]
pub struct Recognition {
    pub scene: Option<String>,
    pub orientation: Option<u16>,
    pub title: Option<String>,
    pub difficulty: Option<String>,
    pub artist: Option<String>,
    pub level: Option<i64>,
    pub lamp: Option<Lamp>,
    pub score: Option<i64>,
    pub exscore: Option<i64>,
}

type Rect = (u32, u32, u32, u32);
fn hash(img: &DynamicImage, rect: Rect) -> u64 {
    let pixels = img
        .crop_imm(rect.0, rect.1, rect.2, rect.3)
        .resize_exact(8, 8, FilterType::Lanczos3)
        .to_luma8();
    let mean = pixels.as_raw().iter().map(|v| *v as u32).sum::<u32>() as f64 / 64.0;
    pixels
        .as_raw()
        .iter()
        .fold(0, |h, v| (h << 1) | u64::from(*v as f64 > mean))
}
fn template(bytes: &[u8]) -> u64 {
    static HASHES: OnceLock<Mutex<HashMap<usize, u64>>> = OnceLock::new();
    let mut hashes = HASHES
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap();
    *hashes.entry(bytes.as_ptr() as usize).or_insert_with(|| {
        let img = image::load_from_memory(bytes).expect("bundled SDVX template");
        hash(&img, (0, 0, img.width(), img.height()))
    })
}
macro_rules! asset {
    ($name:expr) => {
        include_bytes!(concat!("../../data/sdvx/", $name, ".png")) as &[u8]
    };
}
fn distance(img: &DynamicImage, rect: Rect, bytes: &[u8]) -> u32 {
    (hash(img, rect) ^ template(bytes)).count_ones()
}
fn scene(img: &DynamicImage) -> Option<&'static str> {
    if distance(img, (340, 1600, 200, 40), asset!("onresult")) < 10
        && distance(img, (30, 1390, 210, 40), asset!("onresult2")) < 10
    {
        return Some("result");
    }
    if distance(img, (0, 420, 131, 88), asset!("onplay1")) < 10
        && distance(img, (15, 876, 296, 16), asset!("onplay2")) < 10
    {
        return Some("play");
    }
    if distance(img, (340, 250, 400, 35), asset!("ondetect")) < 5 {
        return Some("detect");
    }
    if distance(img, (50, 650, 40, 150), asset!("onselect")) < 5 {
        return Some("select");
    }
    None
}
fn rgb_sum(img: &DynamicImage, r: Rect) -> [u64; 3] {
    let mut sum = [0; 3];
    for p in img.crop_imm(r.0, r.1, r.2, r.3).to_rgb8().pixels() {
        for i in 0..3 {
            sum[i] += p[i] as u64;
        }
    }
    sum
}
fn diff(img: &DynamicImage, scene: &str) -> usize {
    if scene == "select" {
        let areas = [
            (68, 1044, 62, 12),
            (182, 1044, 62, 12),
            (297, 1044, 62, 12),
            (411, 1044, 62, 12),
        ];
        return areas
            .iter()
            .enumerate()
            .max_by_key(|(_, r)| rgb_sum(img, **r).iter().sum::<u64>())
            .map_or(3, |(i, _)| i);
    }
    if scene == "detect" {
        return [
            asset!("difficulty_nov"),
            asset!("difficulty_adv"),
            asset!("difficulty_exh"),
        ]
        .iter()
        .enumerate()
        .map(|(i, t)| (i, distance(img, (917, 1172, 73, 12), t)))
        .min_by_key(|v| v.1)
        .filter(|v| v.1 < 10)
        .map_or(3, |v| v.0);
    }
    let [r, g, b] = rgb_sum(img, (55, 870, 70, 30));
    if r < 190000 && g < 180000 && b > 300000 {
        0
    } else if r > 300000 && g > 260000 && b < 180000 {
        1
    } else if r > 300000 && g < 180000 && b < 180000 {
        2
    } else {
        3
    }
}
fn read_lamp(img: &DynamicImage, select: bool) -> Option<Lamp> {
    let (rect, candidates): (Rect, Vec<(&[u8], i32, &str)>) = if select {
        (
            (344, 840, 56, 50),
            vec![
                (asset!("select_lamp_puc"), 6, "PUC"),
                (asset!("select_lamp_uc"), 5, "UC"),
                (asset!("select_lamp_exh"), 4, "MAXXIVE"),
                (asset!("select_lamp_hard"), 3, "EXC-COMP"),
                (asset!("select_lamp_clear"), 2, "COMP"),
                (asset!("select_lamp_failed"), 1, "PLAYED"),
            ],
        )
    } else {
        (
            (630, 930, 230, 50),
            vec![
                (asset!("lamp_puc"), 6, "PUC"),
                (asset!("lamp_uc"), 5, "UC"),
                (asset!("lamp_clear"), 2, "COMP"),
                (asset!("lamp_failed"), 1, "PLAYED"),
            ],
        )
    };
    let (_, mut rank, mut name, d) = candidates
        .into_iter()
        .map(|(a, r, n)| (a, r, n, distance(img, rect, a)))
        .min_by_key(|v| v.3)?;
    if d >= 10 {
        return None;
    }
    if !select && rank == 2 {
        let [r, g, _] = rgb_sum(img, (730, 1200, 100, 16));
        if (r as f64) < (g as f64) * 0.75 {
        } else if r > g {
            rank = 3;
            name = "EXC-COMP";
        } else {
            rank = 4;
            name = "MAXXIVE";
        }
    }
    if select && matches!(rank, 3 | 4) {
        let [r, g, b] = rgb_sum(img, rect);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        if max > 0 && (max - min) as f64 / max as f64 > 0.25 {
            rank = 3;
            name = "EXC-COMP";
        } else {
            rank = 4;
            name = "MAXXIVE";
        }
    }
    Some(Lamp {
        rank,
        name: name.into(),
    })
}
macro_rules! digit_assets {
    ($prefix:literal) => {
        [
            asset!(concat!($prefix, "0")),
            asset!(concat!($prefix, "1")),
            asset!(concat!($prefix, "2")),
            asset!(concat!($prefix, "3")),
            asset!(concat!($prefix, "4")),
            asset!(concat!($prefix, "5")),
            asset!(concat!($prefix, "6")),
            asset!(concat!($prefix, "7")),
            asset!(concat!($prefix, "8")),
            asset!(concat!($prefix, "9")),
        ]
    };
}
fn digits(img: &DynamicImage, rects: &[Rect], templates: &[&[u8]], threshold: u32) -> Option<i64> {
    digits_with_correction(img, rects, templates, threshold, true)
}
fn digits_with_correction(
    img: &DynamicImage,
    rects: &[Rect],
    templates: &[&[u8]],
    threshold: u32,
    correction_68: bool,
) -> Option<i64> {
    let mut value = 0;
    for rect in rects {
        let digit_hash = hash(img, *rect);
        let mut distances: Vec<_> = templates
            .iter()
            .enumerate()
            .map(|(i, t)| (i, (digit_hash ^ template(t)).count_ones()))
            .collect();
        distances.sort_by_key(|v| v.1);
        let (mut digit, dist) = *distances.first()?;
        if dist >= threshold {
            return None;
        }
        let brightness = |rx: f64, ry: f64| {
            let x = rect.0 + ((rect.2 as f64 * rx) as u32).max(1);
            let y = rect.1 + ((rect.3 as f64 * ry) as u32).max(1);
            let p = img.crop_imm(x, y, 3, 3).to_luma8();
            p.as_raw().iter().map(|v| *v as f64).sum::<f64>() / 9.0
        };
        if distances.len() > 1
            && [distances[0].0, distances[1].0].contains(&0)
            && [distances[0].0, distances[1].0].contains(&8)
            && distances[0].1.abs_diff(distances[1].1) <= 4
        {
            digit = if brightness(0.5, 0.5) > 80.0 { 8 } else { 0 };
        } else if correction_68 && matches!(digit, 6 | 8) && dist >= 2 {
            let d6 = distances.iter().find(|v| v.0 == 6).map_or(99, |v| v.1);
            let d8 = distances.iter().find(|v| v.0 == 8).map_or(99, |v| v.1);
            if d6.abs_diff(d8) <= 14 {
                let tr = brightness(0.8, 0.2);
                let base =
                    (brightness(0.2, 0.2) + brightness(0.2, 0.5) + brightness(0.5, 0.5)) / 3.0;
                digit = if tr > 185.0 || (tr > base * 0.9 && tr > 150.0) {
                    8
                } else {
                    6
                };
            }
        }
        value = value * 10 + digit as i64;
    }
    Some(value)
}
#[derive(serde::Deserialize)]
struct CatalogRow(String, String, String, serde_json::Value, String);
fn catalog() -> &'static Vec<CatalogRow> {
    static CATALOG: OnceLock<Vec<CatalogRow>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("../../data/sdvx/catalog.json"))
            .expect("bundled SDVX catalog")
    })
}
fn find_jacket(img: &DynamicImage, rect: Rect, difficulty: usize) -> Option<&'static CatalogRow> {
    let h = hash(img, rect);
    let key = ["nov", "adv", "exh", "APPEND"][difficulty];
    let mut matches: Vec<_> = catalog()
        .iter()
        .filter(|r| r.2 == key)
        .filter_map(|r| {
            u64::from_str_radix(&r.4, 16)
                .ok()
                .map(|v| (r, (h ^ v).count_ones()))
        })
        .filter(|v| v.1 < 10)
        .collect();
    matches.sort_by_key(|v| v.1);
    let best = matches.first()?;
    if matches
        .iter()
        .skip(1)
        .any(|other| other.1 == best.1 && other.0 .0 != best.0 .0)
    {
        return None;
    }
    Some(best.0)
}

fn normalize(img: DynamicImage) -> DynamicImage {
    let (w, h) = (img.width(), img.height());
    if (w, h) == (1080, 1920) {
        return img;
    }
    let gray = img.to_luma8();
    let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
    for (x, y, p) in gray.enumerate_pixels() {
        if p[0] > 20 {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + 1);
            bottom = bottom.max(y + 1);
        }
    }
    let crop = right > left
        && bottom > top
        && (left > w / 20 || right < w * 19 / 20 || top > h / 20 || bottom < h * 19 / 20);
    let img = if crop {
        img.crop_imm(left, top, right - left, bottom - top)
    } else {
        img
    };
    img.resize_exact(1080, 1920, FilterType::Lanczos3)
}

/// Apply the same rotation and black-bar normalization used by recognition.
pub fn normalized_frame(path: &Path, orientation: u16) -> Result<DynamicImage> {
    let img = image::open(path)?;
    Ok(normalize(match orientation {
        90 => img.rotate90(),
        270 => img.rotate270(),
        _ => img,
    }))
}
pub fn recognize(path: &Path) -> Result<Recognition> {
    let raw = image::open(path)?;
    for orientation in [0, 90, 270] {
        let img = normalize(match orientation {
            90 => raw.rotate90(),
            270 => raw.rotate270(),
            _ => raw.clone(),
        });
        let Some(kind) = scene(&img) else { continue };
        let mut out = Recognition {
            scene: Some(kind.into()),
            orientation: Some(orientation),
            ..Default::default()
        };
        if kind == "play" {
            out.lamp = read_lamp(&img, false);
            return Ok(out);
        }
        let d = diff(&img, kind);
        out.difficulty = Some(["NOV", "ADV", "EXH", "APPEND"][d].into());
        let jacket = match kind {
            "select" => (94, 242, 352, 352),
            "detect" => (237, 387, 607, 607),
            _ => (57, 916, 263, 263),
        };
        if let Some(row) = find_jacket(&img, jacket, d) {
            out.title = Some(row.0.clone());
            out.artist = Some(row.1.clone());
            out.level = row.3.as_i64().filter(|v| *v > 0).or_else(|| {
                row.3
                    .as_str()
                    .and_then(|v| v.parse().ok())
                    .filter(|v| *v > 0)
            });
        }
        if kind == "result" {
            out.lamp = read_lamp(&img, false);
            let large = digit_assets!("result_score_l");
            let small = digit_assets!("result_score_s");
            let ex = digit_assets!("result_exscore_");
            if distance(&img, (816, 1069, 107, 13), asset!("result_mode_score")) < 10 {
                let a = digits(
                    &img,
                    &[
                        (431, 1069, 52, 51),
                        (489, 1069, 52, 51),
                        (547, 1069, 52, 51),
                        (605, 1069, 52, 51),
                    ],
                    &large,
                    10,
                );
                let b = digits(
                    &img,
                    &[
                        (662, 1089, 32, 31),
                        (698, 1089, 32, 31),
                        (734, 1089, 32, 31),
                        (770, 1089, 32, 31),
                    ],
                    &small,
                    10,
                );
                out.score = a.zip(b).map(|(a, b)| a * 10000 + b);
                out.exscore = digits_with_correction(
                    &img,
                    &[
                        (532, 1145, 16, 19),
                        (550, 1145, 16, 19),
                        (568, 1145, 16, 19),
                        (586, 1145, 16, 19),
                        (604, 1145, 16, 19),
                    ],
                    &ex,
                    16,
                    false,
                );
            } else {
                out.score = digits(
                    &img,
                    &[
                        (843, 1138, 16, 19),
                        (863, 1138, 16, 19),
                        (883, 1138, 16, 19),
                        (903, 1138, 16, 19),
                        (923, 1138, 16, 19),
                        (943, 1138, 16, 19),
                        (963, 1138, 16, 19),
                        (983, 1138, 16, 19),
                    ],
                    &ex,
                    16,
                );
                let ex_rects = [
                    (438, 1069, 52, 51),
                    (495, 1069, 52, 51),
                    (552, 1069, 52, 51),
                    (609, 1069, 52, 51),
                    (666, 1069, 52, 51),
                ];
                out.exscore = (0..ex_rects.len()).find_map(|start| {
                    digits_with_correction(&img, &ex_rects[start..], &large, 10, false)
                });
            }
            if out.lamp.as_ref().is_some_and(|l| l.rank == 6) {
                out.score = Some(10_000_000);
            }
        }
        if kind == "select" {
            out.lamp = read_lamp(&img, true);
            let templates = digit_assets!("select_score_s");
            let a = digits(
                &img,
                &[
                    (18, 823, 42, 40),
                    (63, 823, 42, 40),
                    (108, 823, 42, 40),
                    (153, 823, 42, 40),
                ],
                &templates,
                10,
            );
            let b = digits(
                &img,
                &[
                    (199, 840, 24, 24),
                    (227, 840, 24, 24),
                    (255, 840, 24, 24),
                    (283, 840, 24, 24),
                ],
                &templates,
                10,
            );
            out.score = a.zip(b).map(|(a, b)| a * 10000 + b);
            if distance(&img, (440, 1148, 77, 15), asset!("has_exscore")) < 10 {
                let ex = digit_assets!("select_exscore_");
                out.exscore = digits_with_correction(
                    &img,
                    &[
                        (125, 879, 12, 14),
                        (138, 879, 12, 14),
                        (151, 879, 12, 14),
                        (164, 879, 12, 14),
                        (177, 879, 12, 14),
                    ],
                    &ex,
                    16,
                    false,
                );
            }
        }
        return Ok(out);
    }
    Ok(Recognition::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::GenericImage;

    fn paste(canvas: &mut DynamicImage, rect: Rect, bytes: &[u8]) {
        let tile = image::load_from_memory(bytes).unwrap().resize_exact(
            rect.2,
            rect.3,
            FilterType::Lanczos3,
        );
        canvas.copy_from(&tile, rect.0, rect.1).unwrap();
    }

    #[test]
    fn recognizes_composited_result_markers_and_digits() {
        let mut frame = DynamicImage::new_rgb8(1080, 1920);
        paste(&mut frame, (340, 1600, 200, 40), asset!("onresult"));
        paste(&mut frame, (30, 1390, 210, 40), asset!("onresult2"));
        assert_eq!(scene(&frame), Some("result"));
        let large = digit_assets!("result_score_l");
        let small = digit_assets!("result_score_s");
        let a = [
            (431, 1069, 52, 51),
            (489, 1069, 52, 51),
            (547, 1069, 52, 51),
            (605, 1069, 52, 51),
        ];
        let b = [
            (662, 1089, 32, 31),
            (698, 1089, 32, 31),
            (734, 1089, 32, 31),
            (770, 1089, 32, 31),
        ];
        for (i, rect) in a.iter().enumerate() {
            paste(&mut frame, *rect, large[i + 1]);
        }
        for (i, rect) in b.iter().enumerate() {
            paste(&mut frame, *rect, small[i + 5]);
        }
        assert_eq!(digits(&frame, &a, &large, 10), Some(1234));
        assert_eq!(digits(&frame, &b, &small, 10), Some(5678));
    }

    #[test]
    fn recognizes_select_and_detect_markers() {
        for (rect, marker, expected) in [
            ((50, 650, 40, 150), asset!("onselect"), "select"),
            ((340, 250, 400, 35), asset!("ondetect"), "detect"),
        ] {
            let mut frame = DynamicImage::new_rgb8(1080, 1920);
            paste(&mut frame, rect, marker);
            assert_eq!(scene(&frame), Some(expected));
        }
    }

    #[test]
    fn strips_black_bars_before_normalizing() {
        let mut frame = DynamicImage::new_rgb8(200, 200);
        for y in 10..190 {
            for x in 50..150 {
                frame.put_pixel(x, y, image::Rgba([200, 200, 200, 255]));
            }
        }
        let normalized = normalize(frame).to_rgb8();
        assert!(normalized.get_pixel(0, 0)[0] > 100);
        assert_eq!(normalized.dimensions(), (1080, 1920));
    }

    #[test]
    fn recognizes_full_result_from_file_even_rotated_and_letterboxed() {
        let row = catalog()
            .iter()
            .find(|candidate| {
                candidate.2 == "nov"
                    && candidate.3.as_i64().is_some_and(|v| v > 0)
                    && catalog()
                        .iter()
                        .filter(|other| other.2 == "nov" && other.4 == candidate.4)
                        .count()
                        == 1
            })
            .unwrap();
        let bits = u64::from_str_radix(&row.4, 16).unwrap();
        let mut frame = DynamicImage::new_rgb8(1080, 1920);
        for y in 0..1920 {
            for x in 0..1080 {
                frame.put_pixel(x, y, image::Rgba([35, 35, 35, 255]));
            }
        }
        paste(&mut frame, (340, 1600, 200, 40), asset!("onresult"));
        paste(&mut frame, (30, 1390, 210, 40), asset!("onresult2"));
        paste(
            &mut frame,
            (816, 1069, 107, 13),
            asset!("result_mode_score"),
        );
        paste(&mut frame, (630, 930, 230, 50), asset!("lamp_uc"));
        for y in 870..900 {
            for x in 55..125 {
                frame.put_pixel(x, y, image::Rgba([0, 0, 255, 255]));
            }
        }
        for y in 0..263 {
            for x in 0..263 {
                let bit = 63 - ((y * 8 / 263) * 8 + x * 8 / 263);
                let v = if bits & (1u64 << bit) != 0 { 255 } else { 0 };
                frame.put_pixel(57 + x, 916 + y, image::Rgba([v, v, v, 255]));
            }
        }
        let large = digit_assets!("result_score_l");
        let small = digit_assets!("result_score_s");
        for (rect, digit) in [(431, 0), (489, 9), (547, 8), (605, 7)] {
            paste(&mut frame, (rect, 1069, 52, 51), large[digit]);
        }
        for (rect, digit) in [(662, 6), (698, 5), (734, 4), (770, 3)] {
            paste(&mut frame, (rect, 1089, 32, 31), small[digit]);
        }
        let path =
            std::env::temp_dir().join(format!("rhythstats-sdvx-frame-{}.png", std::process::id()));
        frame.save(&path).unwrap();
        let assert_result = |result: Recognition| {
            assert_eq!(result.scene.as_deref(), Some("result"));
            assert_eq!(result.title.as_deref(), Some(row.0.as_str()));
            assert_eq!(result.difficulty.as_deref(), Some("NOV"));
            assert_eq!(result.level, row.3.as_i64());
            assert_eq!(result.score, Some(9_876_543));
            assert_eq!(result.lamp.as_ref().map(|v| v.rank), Some(5));
        };
        assert_result(recognize(&path).unwrap());
        let rotated = frame.rotate90();
        let mut boxed = DynamicImage::new_rgb8(2320, 1080);
        boxed.copy_from(&rotated, 200, 0).unwrap();
        boxed.save(&path).unwrap();
        assert_result(recognize(&path).unwrap());
        std::fs::remove_file(path).unwrap();
    }
}
