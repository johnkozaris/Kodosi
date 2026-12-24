//! In which language a text is, because its voice needs to know that.

/// The East Asian language that a letter belongs to.
pub(crate) const fn cjk(letter: char) -> Option<&'static str> {
    match letter {
        '\u{3041}'..='\u{3096}' | '\u{30a1}'..='\u{30fa}' | '\u{ff66}'..='\u{ff9d}' => Some("ja"),
        '\u{1100}'..='\u{11ff}' | '\u{ac00}'..='\u{d7a3}' => Some("ko"),
        '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{2fa1f}' => Some("zh"),
        _ => None,
    }
}

pub(super) fn language<'a>(text: &str, hint: &'a str) -> &'a str {
    const GREEK: usize = 0;
    const CJK: usize = 1;
    const OTHER: usize = 2;
    let hint = if hint.is_empty() { "en" } else { hint };
    let mut east_asian = if matches!(hint, "ja" | "ko") {
        hint
    } else {
        "zh"
    };

    // Soniox uses the primary language for accent. Count words, not the letters
    // in a product name. Han characters need no spaces between them.
    let mut votes = [0usize; 3];
    let mut first = None;
    let mut previous = None;
    for letter in text.chars() {
        let script = match letter {
            '\u{0300}'..='\u{036f}' => continue,
            c if !c.is_alphabetic() => {
                previous = None;
                continue;
            }
            '\u{0370}'..='\u{03ff}' | '\u{1f00}'..='\u{1fff}' => GREEK,
            _ => match cjk(letter) {
                Some("zh") => CJK,
                Some(language) => {
                    east_asian = language;
                    CJK
                }
                None => OTHER,
            },
        };
        first.get_or_insert(script);
        if script == CJK || previous != Some(script) {
            votes[script] += 1;
        }
        previous = Some(script);
    }
    let Some(mut primary) = first else {
        return hint;
    };
    // A matching hint helps on short phrases. Break ties with the opening script.
    match hint {
        "el" if votes[GREEK] > 0 => votes[GREEK] += 1,
        "zh" | "ja" | "ko" if votes[CJK] > 0 => votes[CJK] += 1,
        _ => {}
    }
    for (script, count) in votes.iter().enumerate() {
        if *count > votes[primary] {
            primary = script;
        }
    }
    match primary {
        GREEK => "el",
        CJK => east_asian,
        _ if matches!(hint, "el" | "zh" | "ja" | "ko") => "en",
        _ => hint,
    }
}
