use super::{ImageData, StatsImageRow};
#[cfg(not(target_os = "macos"))]
use anyhow::anyhow;
use anyhow::{bail, Context, Result};
use std::{fmt::Write as _, process::Command};
#[cfg(not(target_os = "macos"))]
use std::{io::Write as _, process::Stdio};

// Render the same table on platforms where System.Drawing is unavailable. SVG is
// rasterized locally, with the system font database providing multilingual text.
pub fn export(data: ImageData) -> Result<bool> {
    let palette = serde_json::to_value(&data.palette)?;
    let color = |name: &str| -> String {
        format!("#{:06x}", palette[name].as_u64().unwrap_or(0) & 0xffffff)
    };
    let (background, panel, line, text, muted) = (
        color("background"),
        color("panel"),
        color("line"),
        color("text"),
        color("muted"),
    );
    let mut height: usize = 152;
    if let Some(rows) = &data.stats_rows {
        height += rows.iter().map(stats_height).sum::<usize>();
        if rows.is_empty() {
            height += 55;
        }
    } else {
        let mut section = "";
        for row in &data.rows {
            if !row.section.is_empty() && row.section != section {
                height += 36;
                section = &row.section;
            }
            height += 86;
        }
        if data.rows.is_empty() {
            height += 55;
        }
    }
    if height > 30000 {
        bail!("The table is too long to create a single image.");
    }

    let mut svg = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1200\" height=\"{height}\" viewBox=\"0 0 1200 {height}\"><rect width=\"1200\" height=\"{height}\" fill=\"{background}\"/>");
    let font = escape(&data.font);
    let title_width = if data.input_highlight.is_some() {
        790
    } else {
        1150
    };
    if let Some(highlight) = &data.input_highlight {
        rect(&mut svg, 840, 12, 344, 72, &panel);
        label(
            &mut svg,
            &highlight.label,
            858,
            18,
            308,
            13,
            &muted,
            &font,
            false,
        );
        label(
            &mut svg,
            &highlight.value,
            858,
            36,
            308,
            32,
            &text,
            &font,
            true,
        );
    }
    label(
        &mut svg,
        &data.title,
        24,
        18,
        title_width,
        24,
        &text,
        &font,
        true,
    );
    for (i, part) in data.subtitle.splitn(2, '\n').enumerate() {
        label(
            &mut svg,
            part,
            24,
            if data.subtitle.contains('\n') {
                53 + i * 20
            } else {
                61
            },
            title_width,
            13,
            &muted,
            &font,
            false,
        );
    }
    rect(&mut svg, 16, 96, 1168, height - 112, &panel);
    let mut y = 140;
    if let Some(rows) = &data.stats_rows {
        let xs = [24, 465, 635, 815];
        let widths = [425, 155, 165, 350];
        for i in 0..4 {
            if let Some(header) = data.headers.get(i) {
                label(
                    &mut svg, header, xs[i], 108, widths[i], 13, &muted, &font, false,
                );
            }
        }
        for row in rows {
            horizontal_line(&mut svg, y, &line);
            for (i, cell) in row.cells.iter().take(4).enumerate() {
                let indent = if row.detail && i == 0 { 16 } else { 0 };
                for (j, part) in cell.split('\n').enumerate() {
                    label(
                        &mut svg,
                        part,
                        xs[i] + indent,
                        y + 8 + j * 20,
                        widths[i] - indent,
                        13,
                        &text,
                        &font,
                        false,
                    );
                }
            }
            if !row.detail && !row.lamps.is_empty() {
                let total: usize = row.lamps.iter().map(|lamp| lamp.count).sum();
                let mut cumulative = 0;
                for lamp in &row.lamps {
                    let left = if total == 0 {
                        0
                    } else {
                        350 * cumulative / total
                    };
                    cumulative += lamp.count;
                    let right = if total == 0 {
                        0
                    } else {
                        350 * cumulative / total
                    };
                    rect(
                        &mut svg,
                        815 + left,
                        y + 8,
                        right - left,
                        9,
                        &format!("#{:06x}", lamp.color & 0xffffff),
                    );
                }
                let (mut x, mut label_y) = (815, y + 25);
                for lamp in &row.lamps {
                    let width = lamp_width(&lamp.label);
                    if x > 815 && x + width > 1165 {
                        x = 815;
                        label_y += 20;
                    }
                    rect(
                        &mut svg,
                        x,
                        label_y + 5,
                        8,
                        8,
                        &format!("#{:06x}", lamp.color & 0xffffff),
                    );
                    label(
                        &mut svg,
                        &lamp.label,
                        x + 12,
                        label_y,
                        width - 12,
                        13,
                        &muted,
                        &font,
                        false,
                    );
                    x += width;
                }
            }
            y += stats_height(row);
        }
        if rows.is_empty() {
            label(&mut svg, &data.empty, 24, y, 1100, 16, &muted, &font, false);
        }
    } else {
        let columns = [
            (0, 24, 65),
            (1, 90, 150),
            (2, 250, 94),
            (7, 347, 62),
            (3, 410, 320),
            (4, 745, 130),
            (5, 885, 150),
            (6, 1045, 130),
        ];
        for (i, x, width) in columns {
            if let Some(header) = data.headers.get(i) {
                label(&mut svg, header, x, 108, width, 13, &muted, &font, false);
            }
        }
        let mut section = "";
        for row in &data.rows {
            if !row.section.is_empty() && row.section != section {
                label(&mut svg, &row.section, 24, y, 1100, 16, &text, &font, false);
                y += 36;
                section = &row.section;
            }
            horizontal_line(&mut svg, y, &line);
            for (i, part) in row.time.split('\n').enumerate() {
                label(
                    &mut svg,
                    part,
                    24,
                    y + 8 + i * 20,
                    65,
                    13,
                    &muted,
                    &font,
                    false,
                );
            }
            for (value, x, dy, width, size, c) in [
                (&row.game, 90, 8, 150, 13, &muted),
                (&row.level, 250, 8, 94, 13, &muted),
                (&row.keys, 347, 8, 62, 13, &muted),
                (&row.title, 410, 6, 320, 16, &text),
                (&row.metadata, 410, 30, 320, 13, &muted),
                (&row.options, 410, 50, 320, 13, &muted),
                (&row.score, 745, 8, 130, 16, &text),
                (&row.lamp, 885, 8, 150, 13, &text),
                (&row.misses, 1045, 8, 130, 16, &text),
            ] {
                label(&mut svg, value, x, y + dy, width, size, c, &font, false);
            }
            let mut change_y = y + 33;
            if let Some(value) = &row.accuracy {
                label(
                    &mut svg, value, 745, change_y, 130, 13, &muted, &font, false,
                );
                change_y += 20;
            }
            for (value, x, yy, width) in [
                (&row.score_change, 745, change_y, 130),
                (&row.lamp_change, 885, y + 33, 150),
                (&row.misses_change, 1045, y + 33, 130),
            ] {
                if let Some(value) = value {
                    label(&mut svg, value, x, yy, width, 13, &muted, &font, false);
                }
            }
            y += 86;
        }
        if data.rows.is_empty() {
            label(&mut svg, &data.empty, 24, y, 1100, 16, &muted, &font, false);
        }
    }
    svg.push_str("</svg>");
    let mut options = resvg::usvg::Options::default();
    options.fontdb_mut().load_system_fonts();
    let tree = resvg::usvg::Tree::from_str(&svg, &options).context("Could not construct image")?;
    let mut pixmap =
        resvg::tiny_skia::Pixmap::new(1200, height as u32).context("Could not allocate image")?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::default(),
        &mut pixmap.as_mut(),
    );
    let png = pixmap.encode_png()?;
    if data.copy {
        copy_png(&png)?;
    } else {
        std::fs::write(data.path.context("Missing image path")?, png)
            .context("Could not save image")?;
    }
    Ok(true)
}

fn escape(s: &str) -> String {
    s.chars()
        .filter(|c| matches!(*c, '\t' | '\n' | '\r') || *c >= ' ')
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn rect(svg: &mut String, x: usize, y: usize, w: usize, h: usize, color: &str) {
    let _ = write!(
        svg,
        "<rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" fill=\"{color}\"/>"
    );
}

fn horizontal_line(svg: &mut String, y: usize, color: &str) {
    rect(svg, 24, y, 1152, 1, color);
}

fn label(
    svg: &mut String,
    value: &str,
    x: usize,
    y: usize,
    width: usize,
    size: usize,
    color: &str,
    font: &str,
    bold: bool,
) {
    // A nested SVG clips long strings to the same column boundaries as Windows.
    let _ = write!(svg, "<svg x=\"{x}\" y=\"{y}\" width=\"{width}\" height=\"{}\" overflow=\"hidden\"><text x=\"0\" y=\"{}\" font-family=\"{font}, sans-serif\" font-size=\"{size}\" font-weight=\"{}\" fill=\"{color}\">{}</text></svg>", size + 5, size, if bold { "bold" } else { "normal" }, escape(value));
}

fn lamp_width(label: &str) -> usize {
    // Keep the height and drawing layout in sync, including wide CJK characters.
    (label
        .chars()
        .map(|c| if c.is_ascii() { 7 } else { 13 })
        .sum::<usize>()
        + 20)
        .min(350)
}

fn stats_height(row: &StatsImageRow) -> usize {
    let lines = row
        .cells
        .iter()
        .map(|cell| cell.split('\n').count())
        .max()
        .unwrap_or(1);
    let mut height = 20 + 20 * lines;
    if !row.detail && !row.lamps.is_empty() {
        let (mut lines, mut used) = (1, 0);
        for lamp in &row.lamps {
            let width = lamp_width(&lamp.label);
            if used > 0 && used + width > 350 {
                lines += 1;
                used = 0;
            }
            used += width;
        }
        height = height.max(38 + 20 * lines);
    }
    height
}

#[cfg(target_os = "macos")]
fn copy_png(png: &[u8]) -> Result<()> {
    // osascript accepts the path as an argument, so filenames cannot become script code.
    let path = std::env::temp_dir().join(format!(
        "rhythstats-{}-{}.png",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    std::fs::write(&path, png)?;
    let result = Command::new("osascript").args(["-e", "on run argv\nset the clipboard to (read (POSIX file (item 1 of argv)) as «class PNGf»)\nend run", "--"]).arg(&path).output();
    let _ = std::fs::remove_file(&path);
    let output = result.context("Could not start osascript")?;
    if !output.status.success() {
        bail!(
            "Clipboard: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn copy_png(png: &[u8]) -> Result<()> {
    let candidates: &[(&str, &[&str])] = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        &[
            ("wl-copy", &["--type", "image/png"]),
            (
                "xclip",
                &["-selection", "clipboard", "-t", "image/png", "-i"],
            ),
        ]
    } else {
        &[
            (
                "xclip",
                &["-selection", "clipboard", "-t", "image/png", "-i"],
            ),
            ("wl-copy", &["--type", "image/png"]),
        ]
    };
    let mut errors = Vec::new();
    for (program, args) in candidates {
        let child = Command::new(program)
            .args(*args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            // Clipboard owners can fork and retain their standard streams.
            .stderr(Stdio::null())
            .spawn();
        match child {
            Ok(mut child) => {
                let write_result = child
                    .stdin
                    .take()
                    .context("Clipboard stdin")?
                    .write_all(png);
                let status = child.wait()?;
                if status.success() && write_result.is_ok() {
                    return Ok(());
                }
                errors.push(format!("{program}: {status}"));
            }
            Err(error) => errors.push(format!("{program}: {error}")),
        }
    }
    Err(anyhow!(
        "Could not copy image. Install wl-copy (Wayland) or xclip (X11): {}",
        errors.join("; ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_png_with_multilingual_and_xml_text() {
        let path =
            std::env::temp_dir().join(format!("rhythstats-export-test-{}.png", std::process::id()));
        let data = ImageData {
            palette: crate::theme::ImagePalette::new(false),
            title: "日本語 & <test>".into(),
            subtitle: "first\nsecond".into(),
            input_highlight: None,
            headers: vec!["header".into(); 4],
            empty: "empty".into(),
            font: "sans-serif".into(),
            path: Some(path.clone()),
            rows: Vec::new(),
            stats_rows: Some(vec![StatsImageRow {
                cells: vec!["one\ntwo".into(), "1".into(), "2".into(), String::new()],
                detail: false,
                lamps: vec![super::super::StatsLamp {
                    label: "クリア".into(),
                    count: 1,
                    color: 0x00ff00,
                }],
            }]),
            copy: false,
        };
        assert!(export(data).unwrap());
        let png = std::fs::read(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 1200);
        assert!(u32::from_be_bytes(png[20..24].try_into().unwrap()) > 152);
    }
}
