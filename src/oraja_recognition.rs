use image::{imageops::FilterType, DynamicImage};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Default, Deserialize)]
pub struct Condition {
    coordinates: Coordinates,
    hash: String,
    #[serde(default = "threshold")]
    threshold: u32,
}

fn threshold() -> u32 {
    10
}

#[derive(Default, Deserialize)]
struct Coordinates {
    x1: u32,
    y1: u32,
    x2: u32,
    y2: u32,
}

impl Condition {
    fn matches(&self, screen: &DynamicImage) -> bool {
        let Coordinates { x1, y1, x2, y2 } = self.coordinates;
        let (width, height) = (x1.abs_diff(x2), y1.abs_diff(y2));
        if width == 0
            || height == 0
            || x1.max(x2) > screen.width()
            || y1.max(y2) > screen.height()
            || self.hash.len() != 16
        {
            return false;
        }
        let Ok(reference) = u64::from_str_radix(&self.hash, 16) else {
            return false;
        };
        // Pillow's convert("L") uses ITU-R BT.601 luma.
        let crop = screen
            .crop_imm(x1.min(x2), y1.min(y2), width, height)
            .to_rgb8();
        let gray = image::GrayImage::from_fn(width, height, |x, y| {
            let [r, g, b] = crop.get_pixel(x, y).0.map(u32::from);
            image::Luma([((299 * r + 587 * g + 114 * b + 500) / 1000) as u8])
        });
        let reduced = image::imageops::resize(&gray, 8, 8, FilterType::Lanczos3);
        let sum: u32 = reduced.as_raw().iter().map(|&n| u32::from(n)).sum();
        let hash = reduced.as_raw().iter().fold(0u64, |hash, &n| {
            (hash << 1) | u64::from(u32::from(n) * 64 > sum)
        });
        (hash ^ reference).count_ones() <= self.threshold
    }
}

pub fn scene(
    screen: &DynamicImage,
    conditions: &BTreeMap<String, Condition>,
) -> Option<&'static str> {
    ["play", "result", "select"]
        .into_iter()
        .find(|stage| conditions.get(*stage).is_some_and(|c| c.matches(screen)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hash_uses_upstream_bit_order_and_scene_priority() {
        let image = DynamicImage::ImageLuma8(image::GrayImage::from_fn(8, 8, |x, _| {
            image::Luma([if x < 4 { 255 } else { 0 }])
        }));
        let condition = serde_json::json!({"hash":"f0f0f0f0f0f0f0f0","threshold":0,"coordinates":{"x1":8,"y1":8,"x2":0,"y2":0}});
        let conditions =
            serde_json::from_value(serde_json::json!({"select":condition,"play":condition}))
                .unwrap();
        assert_eq!(scene(&image, &conditions), Some("play"));
    }
}
