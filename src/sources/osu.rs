use crate::model::{Import, Kind, Play, Source};
use anyhow::{bail, Context, Result};
use std::{collections::HashMap, fs, io::Cursor, path::Path};

fn decode_replay(data: &[u8], mode: u8, mods: i32) -> Option<(u64, u64)> {
    let mut r = Reader(&data);
    if r.byte().ok()? != mode {
        return None;
    }
    r.int().ok()?;
    r.string().ok()?;
    r.string().ok()?;
    r.string().ok()?;
    r.bytes(2 * 6 + 4 + 2 + 1).ok()?;
    if r.int().ok()? != mods {
        return None;
    }
    r.string().ok()?;
    r.long().ok()?;
    let size = usize::try_from(r.int().ok()?).ok()?;
    let compressed = r.bytes(size).ok()?;
    let mut decoded = Vec::new();
    struct Limited(Vec<u8>);
    impl std::io::Write for Limited {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            if self.0.len().saturating_add(data.len()) > 32 * 1024 * 1024 {
                return Err(std::io::Error::other("replay too large"));
            }
            self.0.extend_from_slice(data);
            Ok(data.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut limited = Limited(decoded);
    lzma_rs::lzma_decompress(&mut Cursor::new(compressed), &mut limited).ok()?;
    decoded = limited.0;
    let mut presses = 0u64;
    let mut previous = 0u32;
    let mut time = 0i64;
    let mut first = None;
    let mut last = 0;
    for frame in std::str::from_utf8(&decoded)
        .ok()?
        .split(',')
        .filter(|f| !f.is_empty())
    {
        let mut parts = frame.split('|');
        let delta: i64 = parts.next()?.parse().ok()?;
        if delta < 0 {
            continue;
        }
        let x = parts.next()?;
        parts.next()?;
        let mut keys: u32 = parts.next()?.parse().ok()?;
        if mode == 3 {
            let columns: f64 = x.parse().ok()?;
            if !columns.is_finite() || !(0.0..=u32::MAX as f64).contains(&columns) {
                return None;
            }
            keys = columns as u32;
        }
        if mode == 0 {
            keys = u32::from(keys & 5 != 0) | (u32::from(keys & 10 != 0) << 1);
        }
        time = time.checked_add(delta)?;
        first.get_or_insert(time);
        last = time;
        presses += u64::from((keys & !previous).count_ones());
        previous = keys;
    }
    let elapsed = last.checked_sub(first?)? as f64 / 1000.0;
    let speed = if mods & (1 << 6) != 0 {
        1.5
    } else if mods & (1 << 8) != 0 {
        0.75
    } else {
        1.0
    };
    let stats = (presses, (elapsed / speed).round() as u64);
    Some(stats)
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        let (head, tail) = self
            .0
            .split_at_checked(n)
            .context("osu! DB が途中で終わっています")?;
        self.0 = tail;
        Ok(head)
    }

    fn number<const N: usize>(&mut self) -> Result<[u8; N]> {
        Ok(self.bytes(N)?.try_into()?)
    }

    fn byte(&mut self) -> Result<u8> {
        Ok(self.number::<1>()?[0])
    }
    fn short(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.number()?))
    }
    fn int(&mut self) -> Result<i32> {
        Ok(i32::from_le_bytes(self.number()?))
    }
    fn long(&mut self) -> Result<i64> {
        Ok(i64::from_le_bytes(self.number()?))
    }

    fn count(&mut self) -> Result<usize> {
        let value = usize::try_from(self.int()?)?;
        if value > self.0.len() {
            bail!("osu! DB の件数が不正です");
        }
        Ok(value)
    }

    fn string(&mut self) -> Result<&'a str> {
        match self.byte()? {
            0 => Ok(""),
            0x0b => {
                let mut length = 0_usize;
                for shift in (0..28).step_by(7) {
                    let byte = self.byte()?;
                    length |= usize::from(byte & 0x7f) << shift;
                    if byte & 0x80 == 0 {
                        return Ok(std::str::from_utf8(self.bytes(length)?)?);
                    }
                }
                bail!("osu! DB の文字列が長すぎます")
            }
            _ => bail!("osu! DB の文字列形式が不正です"),
        }
    }
}

struct Beatmap<'a> {
    title: &'a str,
    artist: &'a str,
    difficulty: &'a str,
    keys: Option<u8>,
}

fn maps(bytes: &[u8]) -> Result<(HashMap<&str, Beatmap<'_>>, &str)> {
    let mut r = Reader(bytes);
    let version = r.int()?;
    r.bytes(13)?;
    let player = r.string()?;
    let count = r.count()?;
    let mut result = HashMap::new();
    // A malformed count must not trigger a huge allocation before parsing.
    result.try_reserve(count.min(100_000))?;
    for _ in 0..count {
        if version < 20191106 {
            r.bytes(4)?;
        }
        let artist_ascii = r.string()?;
        let artist = r.string()?;
        let title_ascii = r.string()?;
        let title = r.string()?;
        r.string()?;
        let difficulty = r.string()?;
        r.string()?;
        let md5 = r.string()?;
        r.string()?;
        r.bytes(15)?; // Ranked status, object counts and last modification time.
        let circle_size = if version >= 20140609 {
            r.bytes(4)?;
            let size = f32::from_le_bytes(r.number()?).round() as u8;
            r.bytes(16)?;
            size
        } else {
            r.byte()?;
            let size = r.byte()?;
            r.bytes(10)?;
            size
        };
        if version >= 20140609 {
            for _ in 0..4 {
                let stars = r.count()?;
                r.bytes(stars * if version >= 20250107 { 10 } else { 14 })?;
            }
        }
        r.bytes(12)?;
        let points = r.count()?;
        r.bytes(points * 17)?;
        r.bytes(22)?;
        let mode = r.byte()?;
        if !md5.is_empty() {
            result.insert(
                md5,
                Beatmap {
                    title: if title.is_empty() { title_ascii } else { title },
                    artist: if artist.is_empty() {
                        artist_ascii
                    } else {
                        artist
                    },
                    difficulty,
                    keys: (mode == 3 && (1..=18).contains(&circle_size)).then_some(circle_size),
                },
            );
        }
        r.string()?;
        r.string()?;
        r.bytes(2)?;
        r.string()?;
        r.bytes(10)?;
        r.string()?;
        r.bytes(13)?;
        if version < 20140609 {
            r.bytes(2)?;
        }
        r.bytes(5)?;
    }
    Ok((result, player))
}

fn mods_text(mods: i32) -> String {
    let names = [
        "NF", "EZ", "TD", "HD", "HR", "SD", "DT", "RX", "HT", "NC", "FL", "AT", "SO", "AP", "PF",
        "4K", "5K", "6K", "7K", "8K", "FI", "RD", "CN", "TP", "9K", "CO", "1K", "3K", "2K", "V2",
        "MR",
    ];
    let mut result = Vec::new();
    for (bit, name) in names.iter().enumerate() {
        if mods & (1 << bit) != 0
            && !(bit == 6 && mods & (1 << 9) != 0)
            && !(bit == 5 && mods & (1 << 14) != 0)
        {
            result.push(*name);
        }
    }
    if result.is_empty() {
        "NM".into()
    } else {
        result.join(" ")
    }
}
fn scores(
    bytes: &[u8],
    maps: &HashMap<&str, Beatmap<'_>>,
    player: &str,
    replay_dir: &Path,
) -> Result<Vec<Play>> {
    let mut r = Reader(bytes);
    r.int()?;
    let charts = r.count()?;
    let mut plays = Vec::new();
    let mut inferred_player: Option<&str> = None;
    for _ in 0..charts {
        let chart = r.string()?;
        let count = r.count()?;
        for _ in 0..count {
            let mode = r.byte()?;
            let version = r.int()?;
            let md5 = r.string()?;
            let name = r.string()?;
            let replay_hash = r.string()?;
            let a = f64::from(r.short()?);
            let b = f64::from(r.short()?);
            let c = f64::from(r.short()?);
            let d = f64::from(r.short()?);
            let e = f64::from(r.short()?);
            let misses = f64::from(r.short()?);
            let score = r.int()?;
            let combo = r.short()?;
            r.byte()?;
            let mods = r.int()?;
            r.string()?;
            let ticks = r.long()?;
            let replay_size = r.int()?;
            if replay_size > 0 {
                r.bytes(usize::try_from(replay_size)?)?;
            }
            let online_id = if version >= 20140721 {
                r.long()?
            } else {
                i64::from(r.int()?)
            };
            if mods & (1 << 23) != 0 {
                r.bytes(8)?;
            }
            if !player.is_empty() && !player.eq_ignore_ascii_case(name) {
                continue;
            }
            if mods & ((1 << 11) | (1 << 12)) != 0 {
                continue;
            }
            if player.is_empty() {
                if name.is_empty()
                    || inferred_player.is_some_and(|prior| !prior.eq_ignore_ascii_case(name))
                {
                    bail!("Cannot determine osu! player: restore osu!.db before importing scores");
                }
                inferred_player = Some(name);
            }
            let hash = if md5.is_empty() { chart } else { md5 };
            let stats = ticks
                .checked_sub(504_911_232_000_000_000)
                .filter(|_| hash.len() == 32 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
                .and_then(|filetime| {
                    super::replay_cache::Game::Osu
                        .get(&replay_dir.join(format!("{hash}-{filetime}.osr")), |data| {
                            decode_replay(data, mode, mods)
                        })
                });
            let (earned, possible, ruleset) = match mode {
                0 => (
                    a * 300.0 + b * 100.0 + c * 50.0,
                    (a + b + c + misses) * 300.0,
                    "Standard",
                ),
                1 => (a + b * 0.5, a + b + misses, "Taiko"),
                2 => (a + b + c, a + b + c + e + misses, "Catch"),
                3 => {
                    let max_weight = if mods & (1 << 29) != 0 { 305.0 } else { 300.0 };
                    (
                        a * 300.0 + d * max_weight + e * 200.0 + b * 100.0 + c * 50.0,
                        (a + b + c + d + e + misses) * max_weight,
                        "Mania",
                    )
                }
                _ => continue,
            };
            let seconds = ticks
                .checked_sub(621_355_968_000_000_000)
                .map(|value| value / 10_000_000);
            let map = maps.get(hash);
            let keys = (mode == 3)
                .then(|| {
                    [
                        (15, 4),
                        (16, 5),
                        (17, 6),
                        (18, 7),
                        (19, 8),
                        (24, 9),
                        (26, 1),
                        (27, 3),
                        (28, 2),
                    ]
                    .into_iter()
                    .find_map(|(bit, keys)| (mods & (1 << bit) != 0).then_some(keys))
                    .or_else(|| map.and_then(|map| map.keys))
                })
                .flatten();
            plays.push(Play {
                previous_best: None,
                source: Source::Osu,
                id: format!(
                    "{hash}:{name}:{ticks}:{mode}:{mods}:{score}:{combo}:{replay_hash}:{online_id}"
                ),
                chart: hash.to_owned(),
                title: map.map_or_else(
                    || format!("譜面 {}", hash.get(..8).unwrap_or(hash)),
                    |map| map.title.to_owned(),
                ),
                artist: map.map_or("", |map| map.artist).to_owned(),
                mode: keys.map_or_else(|| ruleset.to_owned(), |keys| format!("{ruleset} {keys}K")),
                level: map.map_or("", |map| map.difficulty).to_owned(),
                variant: if mods == 0 {
                    String::new()
                } else {
                    format!("MOD {mods:#x}")
                },
                at: seconds,
                score: Some(i64::from(score)),
                exscore: None,
                max_score: None,
                chart_score: None,
                accuracy: (possible > 0.0).then_some(earned * 100.0 / possible),
                lamp: None,
                kind: Kind::Attempt,
                misses: None,
                total_notes: None,
                options: mods_text(mods),
                bmz_rule: None,
                bmz_input: None,
                estimated_presses: stats.map(|s| s.0),
                estimated_seconds: stats.map(|s| s.1),
            });
        }
    }
    Ok(plays)
}

pub fn read(path: &Path) -> Result<Import> {
    let root = if path
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("Screenshots"))
    {
        path.parent()
            .context("osu! フォルダーの親が見つかりません")?
    } else {
        path
    };
    let mut import = Import::default();
    let metadata = fs::read(root.join("osu!.db")).unwrap_or_default();
    let (maps, player) = match maps(&metadata) {
        Ok(result) => result,
        Err(error) => {
            import.incomplete = true;
            import
                .notices
                .push(format!("譜面名を取得できません: {error}"));
            (HashMap::new(), "")
        }
    };
    let score_file = root.join("scores.db");
    let contents =
        fs::read(&score_file).with_context(|| format!("読み込み: {}", score_file.display()))?;
    import.plays = scores(&contents, &maps, player, &root.join("Data").join("r"))?;
    super::replay_cache::Game::Osu.save();
    import.notices.push("stable がローカルに保存したスコアを表示します。途中終了など、保存対象外のプレーは取得できません。".into());
    Ok(import)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn replay(mode: u8, mods: i32, frames: &str) -> Vec<u8> {
        let mut compressed = Vec::new();
        lzma_rs::lzma_compress(&mut Cursor::new(frames.as_bytes()), &mut compressed).unwrap();
        let mut data = vec![mode];
        data.extend(20200101_i32.to_le_bytes());
        data.extend([0, 0, 0]); // chart, player, replay hash
        data.extend([0; 19]); // hit counts, score, combo, perfect
        data.extend(mods.to_le_bytes());
        data.push(0); // life bar
        data.extend(0_i64.to_le_bytes());
        data.extend((compressed.len() as i32).to_le_bytes());
        data.extend(compressed);
        data
    }

    #[test]
    fn counts_key_transitions_and_ignores_sentinel() {
        let frames = "0|0|0|0,1000|5|0|5,500|4|0|4,500|0|0|0,1000|10|0|10,-12345|0|0|123,";
        assert_eq!(decode_replay(&replay(0, 0, frames), 0, 0), Some((2, 3)));
        assert_eq!(decode_replay(&replay(3, 0, frames), 3, 0), Some((4, 3)));
        assert_eq!(decode_replay(&replay(3, 64, frames), 3, 64), Some((4, 2)));
    }

    #[test]
    #[ignore = "requires a local osu! stable installation"]
    fn installed_replays() {
        let start = std::time::Instant::now();
        let path = std::env::var_os("RHYTHSTATS_TEST_OSU").expect("set RHYTHSTATS_TEST_OSU");
        let import = read(Path::new(&path)).unwrap();
        let count = import
            .plays
            .iter()
            .filter(|p| p.estimated_presses.is_some())
            .count();
        eprintln!(
            "osu: {count}/{} replays in {:?}",
            import.plays.len(),
            start.elapsed()
        );
        assert!(count > 0);
    }
}
