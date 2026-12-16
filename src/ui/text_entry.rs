//! Platform text input bridge for the dashboard's single-line fields.
//! GPUI routes native keyboard and IME input through this handler.
use super::*;
use gpui::{EntityInputHandler, Pixels, Point, UTF16Selection};
use std::ops::Range;

fn byte_at_utf16(text: &str, offset: usize) -> usize {
    let mut units = 0;
    for (byte, c) in text.char_indices() {
        if units >= offset || units + c.len_utf16() > offset { return byte; }
        units += c.len_utf16();
    }
    text.len()
}

fn utf16_range(text: &str, range: Range<usize>) -> Range<usize> {
    text[..range.start].encode_utf16().count()..text[..range.end].encode_utf16().count()
}

fn bytes_for(text: &str, range: Range<usize>) -> Range<usize> {
    let start = byte_at_utf16(text, range.start);
    start..byte_at_utf16(text, range.end).max(start)
}

fn safe_range(text: &str, range: Range<usize>) -> Range<usize> {
    let boundary = |mut i: usize| {
        i = i.min(text.len());
        while !text.is_char_boundary(i) { i -= 1; }
        i
    };
    let start = boundary(range.start);
    start..boundary(range.end).max(start)
}

impl Dashboard {
    pub(super) fn begin_entry(&mut self, field: explore::Field, window: &mut Window) {
        let end = self.value(field).len();
        self.editing = Some(field);
        self.text_selection = end..end;
        self.text_marked = None;
        self.focus.focus(window);
    }

    pub(super) fn entry_display(&self, field: explore::Field) -> String {
        let text = self.value(field);
        let selection = safe_range(text, self.text_selection.clone());
        if selection.is_empty() {
            format!("{}▏{}", &text[..selection.start], &text[selection.start..])
        } else {
            format!("{}[{}]{}", &text[..selection.start], &text[selection.clone()], &text[selection.end..])
        }
    }

    pub(super) fn selected_entry(&self) -> &str {
        let Some(field) = self.editing else { return "" };
        let text = self.value(field);
        &text[safe_range(text, self.text_selection.clone())]
    }

    pub(super) fn replace_entry(&mut self, range: Option<Range<usize>>, text: &str, mark: bool, selection: Option<Range<usize>>, cx: &mut Context<Self>) {
        let Some(field) = self.editing else { return };
        let current = self.value(field);
        let range = range.map(|range| bytes_for(current, range))
            .or_else(|| self.text_marked.clone()).unwrap_or_else(|| self.text_selection.clone());
        let range = safe_range(current, range);
        let capacity = 4096usize.saturating_sub(current.len() - range.len());
        let mut new = String::new();
        for c in text.chars().filter(|c| !c.is_control()) {
            if new.len() + c.len_utf8() > capacity { break; }
            new.push(c);
        }
        let end = range.start + new.len();
        let selected = selection.map(|r| bytes_for(&new, r)).map(|r| range.start+r.start..range.start+r.end).unwrap_or(end..end);
        self.value_mut(field).replace_range(range.clone(), &new);
        self.text_selection = selected;
        self.text_marked = (mark && !new.is_empty()).then_some(range.start..end);
        if field != explore::Field::Page { self.page = 0; }
        cx.notify();
    }

    pub(super) fn delete_entry(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(field) = self.editing else { return };
        let text = self.value(field);
        let mut range = safe_range(text, self.text_selection.clone());
        if range.is_empty() {
            if forward {
                range.end += text[range.end..].chars().next().map_or(0, char::len_utf8);
            } else {
                range.start -= text[..range.start].chars().next_back().map_or(0, char::len_utf8);
            }
        }
        self.text_selection = range;
        self.replace_entry(None, "", false, None, cx);
    }

    pub(super) fn move_entry(&mut self, key: &str, extend: bool) {
        let Some(field) = self.editing else { return };
        let text = self.value(field);
        let range = safe_range(text, self.text_selection.clone());
        let left = range.start - text[..range.start].chars().next_back().map_or(0, char::len_utf8);
        let right = range.end + text[range.end..].chars().next().map_or(0, char::len_utf8);
        self.text_selection = match (key, extend) {
            ("left", true) => left..range.end,
            ("right", true) => range.start..right,
            ("home", true) => 0..range.end,
            ("end", true) => range.start..text.len(),
            ("left", false) if !range.is_empty() => range.start..range.start,
            ("right", false) if !range.is_empty() => range.end..range.end,
            ("left", false) => left..left,
            ("right", false) => right..right,
            ("home", false) => 0..0,
            ("end", false) => text.len()..text.len(),
            _ => range,
        };
    }
}

impl EntityInputHandler for Dashboard {
    fn text_for_range(&mut self, range: Range<usize>, adjusted_range: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let text = self.value(self.editing?);
        let range = bytes_for(text, range);
        *adjusted_range = Some(utf16_range(text, range.clone()));
        Some(text[range].to_owned())
    }
    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let text = self.value(self.editing?);
        Some(UTF16Selection { range: utf16_range(text, safe_range(text, self.text_selection.clone())), reversed: false })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let text = self.value(self.editing?);
        Some(utf16_range(text, safe_range(text, self.text_marked.clone()?)))
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.text_marked = None;
        cx.notify();
    }
    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        self.replace_entry(range, text, false, None, cx);
    }
    fn replace_and_mark_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, selection: Option<Range<usize>>, _: &mut Window, cx: &mut Context<Self>) {
        self.replace_entry(range, text, true, selection, cx);
    }
    fn bounds_for_range(&mut self, _: Range<usize>, bounds: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        self.editing.map(|_| bounds)
    }
    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        None // click-to-position within a shaped text run is not implemented
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn utf16_ranges_do_not_split_unicode_scalars() {
        let text = "あ🎵B";
        assert_eq!(bytes_for(text, 1..3), 3..7);
        assert_eq!(utf16_range(text, 3..7), 1..3);
        assert_eq!(bytes_for(text, 2..3), 3..7);
        assert_eq!(safe_range(text, 4..999), 3..8);
    }
}
