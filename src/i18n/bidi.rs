// egui shapes each font run separately. Order the runs on a line before
// giving it to egui, leaving Arabic letters in logical order for joining.
use unicode_bidi::{BidiClass, BidiInfo, Level, bidi_class};

pub(super) fn for_display(text: &str) -> String {
    text.split('\n').map(line).collect::<Vec<_>>().join("\n")
}

fn line(text: &str) -> String {
    let info = BidiInfo::new(text, Some(Level::rtl()));
    let Some(para) = info.paragraphs.first() else {
        return String::new();
    };
    let levels = info.reordered_levels(para, para.range.clone());
    let mut pieces = Vec::new();
    let mut piece_levels = Vec::new();
    let mut letters = false;
    for (offset, ch) in text.char_indices() {
        if matches!(ch, '\u{2066}'..='\u{2069}') {
            letters = false;
            continue;
        }
        let joins = matches!(bidi_class(ch), BidiClass::AL | BidiClass::NSM);
        if !letters || !joins || piece_levels.last() != Some(&levels[offset]) {
            pieces.push(String::new());
            piece_levels.push(levels[offset]);
        }
        // Punctuation uses the LTR UI face, so mirror paired delimiters here.
        let ch = if levels[offset].is_rtl() {
            match ch {
                '(' => ')',
                ')' => '(',
                '[' => ']',
                ']' => '[',
                '{' => '}',
                '}' => '{',
                _ => ch,
            }
        } else {
            ch
        };
        pieces.last_mut().unwrap().push(ch);
        letters = joins;
    }
    BidiInfo::reorder_visual(&piece_levels)
        .into_iter()
        .map(|i| pieces[i].as_str())
        .collect()
}
