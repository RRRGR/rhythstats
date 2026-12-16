use image::{imageops::FilterType, GenericImageView};

fn ocr_lines(file: &Path, language: &str) -> Result<Vec<Value>> {
    let (width, height) = image::image_dimensions(file).context("reading OCR image dimensions")?;
    let output = Command::new("tesseract")
        .arg(file)
        .args(["stdout", "-l", language, "--psm", "11", "tsv"])
        .output_with_timeout(std::time::Duration::from_secs(15))
        .context("starting Tesseract OCR")?;
    if !output.status.success() {
        anyhow::bail!(
            "Tesseract OCR: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let tsv = String::from_utf8_lossy(&output.stdout);
    let mut lines: Vec<((String, String, String), String, u32, u32)> = Vec::new();
    for row in tsv.lines().skip(1) {
        let cols: Vec<_> = row.splitn(12, '\t').collect();
        if cols.len() != 12 || cols[0] != "5" || cols[11].trim().is_empty() {
            continue;
        }
        let (Ok(x), Ok(y)) = (cols[6].parse::<u32>(), cols[7].parse::<u32>()) else {
            continue;
        };
        let key = (cols[2].to_owned(), cols[3].to_owned(), cols[4].to_owned());
        if let Some((_, text, left, top)) = lines.iter_mut().find(|(k, _, _, _)| *k == key) {
            text.push(' ');
            text.push_str(cols[11].trim());
            *left = (*left).min(x);
            *top = (*top).min(y);
        } else {
            lines.push((key, cols[11].trim().to_owned(), x, y));
        }
    }
    Ok(lines.into_iter().map(|(_, text, x, y)| serde_json::json!({"text":text,"x":x as f64 / width as f64,"y":y as f64 / height as f64})).collect())
}

fn run_ocr(file: Option<&Path>, exe: &Path, text_only: bool) -> Result<Option<Value>> {
    let temp = std::env::temp_dir().join(format!(
        "rhythstats-ocr-{}-{}.png",
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
    ));
    let input = if let Some(file) = file {
        file
    } else {
        if !super::sdvx_capture::capture(exe, &temp)? {
            return Ok(None);
        }
        &temp
    };
    let result = (|| -> Result<Value> {
        let lines = ocr_lines(input, "eng")?;
        let picture = image::open(input).context("opening OCR image")?;
        let (w, h) = picture.dimensions();
        let mut result = serde_json::json!({"lines":lines,"native_lines":[],"width":w,"height":h});
        if text_only && super::ksm_result::is_result(&result) {
            // Keep numeric recognition in English. Use Japanese for the song
            // banner when the optional language data is installed.
            if let Ok(native) = ocr_lines(input, "jpn+eng") {
                result["native_lines"] = Value::Array(native);
            }
        }
        if !text_only && w >= 100 && h >= 100 {
            let pixel = |x: f64, y: f64| {
                picture
                    .get_pixel(
                        (x * w as f64 / 1920.0) as u32,
                        (y * h as f64 / 1080.0) as u32,
                    )
                    .0
            };
            let p = pixel(62.0, 40.0);
            let (r, g, b) = (p[0] as f32, p[1] as f32, p[2] as f32);
            let mode = if g > 150.0 && g > r * 1.3 && g > b * 1.1 {
                "4B"
            } else if r > 170.0 && r > g * 1.15 && g > b * 1.3 {
                "6B"
            } else if b > 150.0 && b > g * 1.15 && b > r * 1.15 {
                "8B"
            } else {
                ""
            };
            result["mode"] = mode.into();
            let crop = picture
                .crop_imm(
                    (705.0 * w as f64 / 1920.0) as u32,
                    (81.0 * h as f64 / 1080.0) as u32,
                    ((100.0 * w as f64 / 1920.0) as u32).max(1),
                    ((28.0 * h as f64 / 1080.0) as u32).max(1),
                )
                .resize_exact(400, 112, FilterType::Lanczos3);
            let crop_path = temp.with_extension("badge.png");
            crop.save(&crop_path)?;
            let badge = ocr_lines(&crop_path, "eng");
            let _ = std::fs::remove_file(&crop_path);
            let badge = badge?
                .iter()
                .filter_map(|v| v["text"].as_str())
                .collect::<String>()
                .to_uppercase()
                .replace(' ', "");
            let difficulty = match badge.as_str() {
                "MAXIMUM" | "MX" => "MX",
                "HARD" | "HD" => "HD",
                "NORMAL" | "NM" => "NM",
                "SC" => "SC",
                _ => "",
            };
            result["difficulty"] = difficulty.into();
            let mut level = 0;
            if difficulty == "SC" || difficulty == "MX" {
                for i in 0..15 {
                    let mut matches = 0;
                    for dx in (0..20).step_by(2) {
                        for dy in (0..22).step_by(2) {
                            let p = pixel((814 + 27 * i + dx) as f64, (83 + dy) as f64);
                            let (r, g, b) = (p[0] as f32, p[1] as f32, p[2] as f32);
                            let sc = (r > 110.0 && b > 80.0 && g < r * 0.65 && g < b * 0.65)
                                || (b > 150.0 && b > r * 2.0 && b > g * 1.4);
                            let mx = r > 160.0 && r > b * 1.4 && (g > 50.0 || b > 40.0);
                            if (difficulty == "SC" && sc) || (difficulty == "MX" && mx) {
                                matches += 1;
                            }
                        }
                    }
                    if matches < 4 {
                        break;
                    }
                    level += 1;
                }
            }
            result["level"] = level.into();
        }
        Ok(result)
    })();
    if file.is_none() {
        let _ = std::fs::remove_file(&temp);
    }
    result.map(Some)
}

fn recognize(file: Option<&Path>, exe: &Path) -> Result<Option<Value>> {
    run_ocr(file, exe, false)
}
pub(super) fn recognize_text(file: &Path) -> Result<Option<Value>> {
    run_ocr(Some(file), Path::new(""), true)
}
