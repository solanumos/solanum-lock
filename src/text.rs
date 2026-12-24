use pangocairo::FontMap;
use pangocairo::pango::prelude::FontMapExt;
use pangocairo::pango::{Layout, WrapMode};

const HIDDEN: [char; 12] = [
    '\u{061C}', '\u{200E}', '\u{200F}', '\u{202A}', '\u{202B}', '\u{202C}', '\u{202D}', '\u{202E}',
    '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
];

pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for letter in text.chars() {
        if HIDDEN.contains(&letter) {
            continue;
        }
        if letter.is_control() || letter.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(letter);
    }
    out
}

pub fn cut(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_string();
    }
    let mut out: String = text.chars().take(most.saturating_sub(1)).collect();
    out.push('…');
    out
}

pub fn line(text: &str, most: usize) -> String {
    cut(&plain(text), most)
}

fn broken(text: &str, wrap: WrapMode) -> Vec<&str> {
    let layout = Layout::new(&FontMap::default().create_context());
    layout.set_text(text);
    layout.set_width(1);
    layout.set_wrap(wrap);
    let lines = layout.lines_readonly().into_iter();
    lines
        .filter_map(|line| {
            let start = usize::try_from(line.start_index()).ok()?;
            let length = usize::try_from(line.length()).ok()?;
            text.get(start..start + length)
        })
        .collect()
}

pub fn pieces(word: &str, wide: impl Fn(&str) -> bool) -> Vec<&str> {
    if !wide(word) {
        return vec![word];
    }
    let pieces = broken(word, WrapMode::Word).into_iter();
    pieces
        .flat_map(|piece| {
            if wide(piece) {
                broken(piece, WrapMode::Char)
            } else {
                vec![piece]
            }
        })
        .collect()
}

pub fn apart(text: &str) -> String {
    format!("\u{2068}{text}\u{2069}")
}

pub fn side(text: &str) -> &'static str {
    match text.chars().find(|letter| letter.is_alphabetic()) {
        Some(
            '\u{590}'..='\u{8FF}'
            | '\u{FB1D}'..='\u{FDFF}'
            | '\u{FE70}'..='\u{FEFC}'
            | '\u{10800}'..='\u{10FFF}'
            | '\u{1E800}'..='\u{1EFFF}',
        ) => "\u{200F}",
        _ => "\u{200E}",
    }
}

pub fn untagged(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        let Some(close) = rest[open..].find('>') else {
            break;
        };
        out.push_str(&rest[..open]);
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    out.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}
