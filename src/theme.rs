use serde::Serialize;

#[derive(Clone, Copy)]
pub struct ThemeColor(pub u32, pub u32);

impl ThemeColor {
    pub fn value(self, light: bool) -> u32 {
        if light {
            self.1
        } else {
            self.0
        }
    }
}

pub const BG: ThemeColor = ThemeColor(0x10141e, 0xf5f7fa);
pub const PANEL: ThemeColor = ThemeColor(0x1a2232, 0xffffff);
pub const LINE: ThemeColor = ThemeColor(0x303b50, 0xd1dae3);
pub const TEXT: ThemeColor = ThemeColor(0xeaf0fa, 0x192638);
pub const MUTED: ThemeColor = ThemeColor(0xa7b4ca, 0x4c5e70);

#[derive(Serialize)]
pub struct ImagePalette {
    background: u32,
    panel: u32,
    line: u32,
    text: u32,
    muted: u32,
}

impl ImagePalette {
    pub fn new(light: bool) -> Self {
        Self {
            background: BG.value(light),
            panel: PANEL.value(light),
            line: LINE.value(light),
            text: TEXT.value(light),
            muted: MUTED.value(light),
        }
    }
}
