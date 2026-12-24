//! Key names, virtual-key codes and the pure `SendInput` event sequence builder.

/// A key resolved from its config name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    /// Windows virtual-key code.
    pub vk: u16,
    /// Needs `KEYEVENTF_EXTENDEDKEY`.
    pub extended: bool,
}

/// One keyboard event to inject.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyEvent {
    pub vk: u16,
    pub extended: bool,
    /// `true` for a key release.
    pub up: bool,
}

/// Largest number of keys in one combination.
pub const MAX_COMBO: usize = 6;

/// Whether a virtual key must be sent with the extended-key flag.
pub fn is_extended(vk: u16) -> bool {
    matches!(vk,
        0x21..=0x28 // page up/down, end, home, arrows
        | 0x2C | 0x2D | 0x2E // print screen, insert, delete
        | 0x5B..=0x5D // windows keys, menu
        | 0x6F // numpad divide
        | 0x90 // num lock
        | 0xA3 | 0xA5 // right ctrl, right alt
        | 0xA6..=0xB3 // browser, volume and media keys
    )
}

fn key(vk: u16) -> Option<Key> {
    Some(Key {
        vk,
        extended: is_extended(vk),
    })
}

/// Resolves a key name (case-insensitive) such as `ctrl`, `esc`, `f13`, `a`, `numdivide`.
pub fn parse_key(name: &str) -> Option<Key> {
    let n = name.trim().to_ascii_lowercase();
    let b = n.as_bytes();
    match b {
        [c @ b'a'..=b'z'] => return key(u16::from(c.to_ascii_uppercase())),
        [c @ b'0'..=b'9'] => return key(u16::from(*c)),
        _ => {}
    }
    if let Some(num) = n.strip_prefix('f').and_then(|d| d.parse::<u16>().ok())
        && (1..=24).contains(&num)
        && !n.starts_with("f0")
    {
        return key(0x6F + num);
    }
    if let Some(d) = n.strip_prefix("num").and_then(|d| d.parse::<u16>().ok())
        && d <= 9
        && n.len() == 4
    {
        return key(0x60 + d);
    }
    let vk = match n.as_str() {
        "ctrl" | "control" | "lctrl" => 0xA2,
        "rctrl" => 0xA3,
        "shift" | "lshift" => 0xA0,
        "rshift" => 0xA1,
        "alt" | "lalt" => 0xA4,
        "ralt" | "altgr" => 0xA5,
        "win" | "meta" | "super" | "lwin" => 0x5B,
        "rwin" => 0x5C,
        "menu" | "apps" => 0x5D,
        "esc" | "escape" => 0x1B,
        "tab" => 0x09,
        "enter" | "return" => 0x0D,
        "space" => 0x20,
        "backspace" => 0x08,
        "capslock" => 0x14,
        "numlock" => 0x90,
        "scrolllock" => 0x91,
        "printscreen" | "prtsc" => 0x2C,
        "pause" => 0x13,
        "insert" | "ins" => 0x2D,
        "delete" | "del" => 0x2E,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" | "pgup" => 0x21,
        "pagedown" | "pgdn" => 0x22,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "nummultiply" => 0x6A,
        "numadd" => 0x6B,
        "numsubtract" => 0x6D,
        "numdecimal" => 0x6E,
        "numdivide" => 0x6F,
        "minus" | "-" => 0xBD,
        "equals" | "=" => 0xBB,
        "comma" | "," => 0xBC,
        "period" | "." => 0xBE,
        "slash" | "/" => 0xBF,
        "backslash" | "\\" => 0xDC,
        "semicolon" | ";" => 0xBA,
        "quote" | "'" => 0xDE,
        "backtick" | "`" => 0xC0,
        "lbracket" | "[" => 0xDB,
        "rbracket" | "]" => 0xDD,
        "mediaplaypause" => 0xB3,
        "medianext" => 0xB0,
        "mediaprevious" => 0xB1,
        "mediastop" => 0xB2,
        "volumeup" => 0xAF,
        "volumedown" => 0xAE,
        "volumemute" => 0xAD,
        _ => return None,
    };
    key(vk)
}

/// Names for the keys that are not letters, digits, `fN` or `numN` (the editor's key list).
const NAMED_KEYS: &[&str] = &[
    "ctrl",
    "shift",
    "alt",
    "win",
    "rctrl",
    "rshift",
    "ralt",
    "rwin",
    "menu",
    "esc",
    "tab",
    "enter",
    "space",
    "backspace",
    "capslock",
    "numlock",
    "scrolllock",
    "printscreen",
    "pause",
    "insert",
    "delete",
    "home",
    "end",
    "pageup",
    "pagedown",
    "left",
    "up",
    "right",
    "down",
    "nummultiply",
    "numadd",
    "numsubtract",
    "numdecimal",
    "numdivide",
    "minus",
    "equals",
    "comma",
    "period",
    "slash",
    "backslash",
    "semicolon",
    "quote",
    "backtick",
    "lbracket",
    "rbracket",
    "mediaplaypause",
    "medianext",
    "mediaprevious",
    "mediastop",
    "volumeup",
    "volumedown",
    "volumemute",
];

/// Canonical names of every key a combo may use, in the order the editor lists them.
pub fn key_names() -> Vec<String> {
    let letters = ('a'..='z').map(String::from);
    let digits = ('0'..='9').map(String::from);
    let functions = (1..=24).map(|n| format!("f{n}"));
    let numpad = (0..=9).map(|n| format!("num{n}"));
    let named = NAMED_KEYS.iter().map(|n| (*n).to_owned());
    letters
        .chain(digits)
        .chain(functions)
        .chain(numpad)
        .chain(named)
        .collect()
}

/// Names of a combo that cannot be used, plus a note when the combo as a whole is unusable
/// (empty or longer than [`MAX_COMBO`]). Empty result means the combo is valid.
pub fn invalid_in_combo(names: &[String]) -> Vec<String> {
    let mut bad: Vec<String> = names
        .iter()
        .filter(|n| parse_key(n).is_none())
        .map(|n| n.chars().take(32).collect())
        .collect();
    if bad.is_empty() && parse_combo(names).is_none() {
        bad.push(if names.is_empty() {
            "(empty)".to_owned()
        } else {
            "(too long)".to_owned()
        });
    }
    bad
}

// Resolves a whole combination; `None` when it is empty, too long or has an unknown name.
pub fn parse_combo(names: &[String]) -> Option<Vec<Key>> {
    if names.is_empty() || names.len() > MAX_COMBO {
        return None;
    }
    names.iter().map(|n| parse_key(n)).collect()
}

/// Presses the keys in order and releases them in reverse order, so modifiers surround the
/// main key: `ctrl+shift+esc` becomes ctrl down, shift down, esc down, esc up, shift up, ctrl up.
pub fn build_sequence(keys: &[Key]) -> Vec<KeyEvent> {
    let event = |k: &Key, up| KeyEvent {
        vk: k.vk,
        extended: k.extended,
        up,
    };
    keys.iter()
        .map(|k| event(k, false))
        .chain(keys.iter().rev().map(|k| event(k, true)))
        .collect()
}

/// Longest text a `text` action types, in characters.
pub const MAX_TEXT_CHARS: usize = 1000;

/// One keyboard event of typed text: a UTF-16 code unit, or a virtual key for Enter and Tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextStroke {
    pub code: u16,
    /// `code` is a UTF-16 code unit (`KEYEVENTF_UNICODE`), otherwise a virtual key.
    pub unicode: bool,
    pub up: bool,
}

/// Whether the text can be typed: 1 to [`MAX_TEXT_CHARS`] characters, no control characters
/// other than newline and tab.
pub fn valid_text(text: &str) -> bool {
    !text.is_empty()
        && text.chars().count() <= MAX_TEXT_CHARS
        && text
            .chars()
            .all(|c| c == '\n' || c == '\t' || !c.is_control())
}

/// Press and release of every UTF-16 code unit in order (surrogate pairs stay adjacent);
/// newline is the Enter key and tab the Tab key.
pub fn text_sequence(text: &str) -> Vec<TextStroke> {
    let mut strokes = Vec::with_capacity(text.len() * 2);
    let mut tap = |code, unicode| {
        for up in [false, true] {
            strokes.push(TextStroke { code, unicode, up });
        }
    };
    for c in text.chars() {
        match c {
            '\n' => tap(0x0D, false),
            '\t' => tap(0x09, false),
            _ => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    tap(*unit, true);
                }
            }
        }
    }
    strokes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_uses_code_units_and_keys_for_newline_and_tab() {
        let got: Vec<(u16, bool, bool)> = text_sequence("\u{e9}\u{1F600}\n\t")
            .iter()
            .map(|s| (s.code, s.unicode, s.up))
            .collect();
        let tap = |code, unicode| [(code, unicode, false), (code, unicode, true)];
        let want: Vec<_> = [
            tap(0x00E9, true),
            tap(0xD83D, true),
            tap(0xDE00, true),
            tap(0x0D, false),
            tap(0x09, false),
        ]
        .concat();
        assert_eq!(got, want);
    }

    #[test]
    fn text_limits() {
        assert!(valid_text("hello\n\tworld \u{1F600}"));
        assert!(!valid_text(""));
        // The limit counts characters, not bytes or code units.
        assert!(valid_text(&"\u{1F600}".repeat(MAX_TEXT_CHARS)));
        assert!(!valid_text(&"a".repeat(MAX_TEXT_CHARS + 1)));
        for bad in ["\r", "a\0", "\u{8}", "\u{1b}[31m", "\u{7f}", "\u{85}"] {
            assert!(!valid_text(bad), "{bad:?}");
        }
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn resolves_common_names() {
        assert_eq!(parse_key("A").unwrap().vk, 0x41);
        assert_eq!(parse_key("7").unwrap().vk, 0x37);
        assert_eq!(parse_key("F1").unwrap().vk, 0x70);
        assert_eq!(parse_key("f24").unwrap().vk, 0x87);
        assert_eq!(parse_key("Esc").unwrap().vk, 0x1B);
        assert_eq!(parse_key("num5").unwrap().vk, 0x65);
        assert_eq!(parse_key(" Ctrl ").unwrap().vk, 0xA2);
        assert_eq!(parse_key("win").unwrap().vk, 0x5B);
    }

    #[test]
    fn rejects_unknown_names() {
        for bad in ["", "f0", "f25", "f01", "num10", "ctl", "aa", "é", "ctrl+c"] {
            assert!(parse_key(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn extended_flag_only_where_needed() {
        for name in [
            "up",
            "left",
            "home",
            "end",
            "pageup",
            "pagedown",
            "insert",
            "delete",
            "numdivide",
            "rctrl",
            "ralt",
            "rwin",
            "volumemute",
            "medianext",
            "printscreen",
        ] {
            assert!(parse_key(name).unwrap().extended, "{name}");
        }
        for name in ["a", "ctrl", "shift", "esc", "enter", "f5", "num1", "space"] {
            assert!(!parse_key(name).unwrap().extended, "{name}");
        }
    }

    #[test]
    fn combo_limits() {
        assert!(parse_combo(&[]).is_none());
        assert!(parse_combo(&names(&["ctrl", "nope"])).is_none());
        assert!(parse_combo(&names(&["a", "b", "c", "d", "e", "f", "g"])).is_none());
        assert_eq!(parse_combo(&names(&["ctrl", "c"])).unwrap().len(), 2);
    }

    #[test]
    fn sequence_presses_in_order_and_releases_in_reverse() {
        let keys = parse_combo(&names(&["ctrl", "shift", "esc"])).unwrap();
        let seq = build_sequence(&keys);
        let flat: Vec<(u16, bool)> = seq.iter().map(|e| (e.vk, e.up)).collect();
        assert_eq!(
            flat,
            vec![
                (0xA2, false),
                (0xA0, false),
                (0x1B, false),
                (0x1B, true),
                (0xA0, true),
                (0xA2, true),
            ]
        );
        let seq = build_sequence(&parse_combo(&names(&["ralt", "left"])).unwrap());
        assert!(seq.iter().all(|e| e.extended));
        assert_eq!(seq.len(), 4);
    }

    #[test]
    fn listed_key_names_all_parse_and_are_unique() {
        let all = key_names();
        for name in &all {
            assert!(parse_key(name).is_some(), "{name}");
        }
        let mut sorted = all.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), all.len());
        assert!(all.len() > 100);
    }

    #[test]
    fn invalid_names_are_reported() {
        assert!(invalid_in_combo(&names(&["ctrl", "c"])).is_empty());
        assert_eq!(invalid_in_combo(&names(&["ctrl", "nope"])), ["nope"]);
        assert_eq!(invalid_in_combo(&[]), ["(empty)"]);
        let long = names(&["a", "b", "c", "d", "e", "f", "g"]);
        assert_eq!(invalid_in_combo(&long), ["(too long)"]);
    }
}
