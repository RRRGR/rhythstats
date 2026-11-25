use crate::model::{Import, Kind, Play, Source};
use anyhow::{bail, Context, Result};
use std::{collections::HashMap, fs, path::Path};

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
    let mut result = HashMap::with_capacity(count);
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
fn scores(bytes: &[u8], maps: &HashMap<&str, Beatmap<'_>>, player: &str) -> Result<Vec<Play>> {
    let mut r = Reader(bytes);
    r.int()?;
    let charts = r.count()?;
    let mut plays = Vec::new();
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
            let hash = if md5.is_empty() { chart } else { md5 };
            let (earned, possible, ruleset) = match mode {
                0 => (
                    a * 300.0 + b * 100.0 + c * 50.0,
                    (a + b + c + misses) * 300.0,
                    "Standard",
                ),
                1 => (a + b * 0.5, a + b + misses, "Taiko"),
                2 => (a + b + c, a + b + c + e + misses, "Catch"),
                3 => (
                    (a + d) * 300.0 + e * 200.0 + b * 100.0 + c * 50.0,
                    (a + b + c + d + e + misses) * 300.0,
                    "Mania",
                ),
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
                accuracy: (possible > 0.0).then_some(earned * 100.0 / possible),
                lamp: None,
                kind: Kind::Attempt,
                misses: None,
                total_notes: None,
                options: mods_text(mods),
                bmz_rule: None,
                bmz_input: None,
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
            import
                .notices
                .push(format!("譜面名を取得できません: {error}"));
            (HashMap::new(), "")
        }
    };
    let score_file = root.join("scores.db");
    let contents =
        fs::read(&score_file).with_context(|| format!("読み込み: {}", score_file.display()))?;
    import.plays = scores(&contents, &maps, player)?;
    import.notices.push("stable がローカルに保存したスコアを表示します。途中終了など、保存対象外のプレーは取得できません。".into());
    Ok(import)
}
