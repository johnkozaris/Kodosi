//! Numbers, dates, times and amounts as words.

pub(super) const ONES: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];

pub(super) const TENS: [&str; 10] = [
    "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];

pub(super) const NTH: [&str; 20] = [
    "zeroth",
    "first",
    "second",
    "third",
    "fourth",
    "fifth",
    "sixth",
    "seventh",
    "eighth",
    "ninth",
    "tenth",
    "eleventh",
    "twelfth",
    "thirteenth",
    "fourteenth",
    "fifteenth",
    "sixteenth",
    "seventeenth",
    "eighteenth",
    "nineteenth",
];

pub(super) const SCALES: [(u64, &str); 4] = [
    (1_000_000_000_000, "trillion"),
    (1_000_000_000, "billion"),
    (1_000_000, "million"),
    (1_000, "thousand"),
];

pub(super) const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

pub(super) const LONGEST_AMOUNT: usize = 15;

pub(super) const JOINED_UNITS: [(&str, &str, &str); 27] = [
    ("ms", "millisecond", "milliseconds"),
    ("s", "second", "seconds"),
    ("sec", "second", "seconds"),
    ("secs", "second", "seconds"),
    ("m", "minute", "minutes"),
    ("min", "minute", "minutes"),
    ("mins", "minute", "minutes"),
    ("h", "hour", "hours"),
    ("hr", "hour", "hours"),
    ("hrs", "hour", "hours"),
    ("d", "day", "days"),
    ("KB", "kilobyte", "kilobytes"),
    ("kB", "kilobyte", "kilobytes"),
    ("MB", "megabyte", "megabytes"),
    ("GB", "gigabyte", "gigabytes"),
    ("TB", "terabyte", "terabytes"),
    ("Hz", "hertz", "hertz"),
    ("kHz", "kilohertz", "kilohertz"),
    ("MHz", "megahertz", "megahertz"),
    ("GHz", "gigahertz", "gigahertz"),
    ("px", "pixel", "pixels"),
    ("fps", "frame per second", "frames per second"),
    ("x", "times", "times"),
    ("k", "thousand", "thousand"),
    ("K", "thousand", "thousand"),
    ("M", "million", "million"),
    ("B", "billion", "billion"),
];

pub(super) fn tens(number: u64) -> String {
    let (ten, one) = (number / 10, number % 10);
    match (ten, one) {
        (0 | 1, _) => digit_word(number, &ONES).to_owned(),
        (_, 0) => digit_word(ten, &TENS).to_owned(),
        _ => format!("{}-{}", digit_word(ten, &TENS), digit_word(one, &ONES)),
    }
}

pub(super) fn digit_word<'a>(number: u64, words: &[&'a str]) -> &'a str {
    usize::try_from(number)
        .ok()
        .and_then(|number| words.get(number))
        .copied()
        .unwrap_or_default()
}

pub(super) fn hundreds(number: u64) -> String {
    let (hundred, rest) = (number / 100, number % 100);
    match (hundred, rest) {
        (0, _) => tens(rest),
        (_, 0) => format!("{} hundred", digit_word(hundred, &ONES)),
        _ => format!("{} hundred {}", digit_word(hundred, &ONES), tens(rest)),
    }
}

pub(super) fn cardinal(mut number: u64) -> String {
    if number == 0 {
        return "zero".to_owned();
    }
    let mut parts = Vec::new();
    for (scale, name) in SCALES {
        if number >= scale {
            parts.push(format!("{} {name}", hundreds(number / scale % 1000)));
            number %= scale;
        }
    }
    if number > 0 {
        parts.push(hundreds(number));
    }
    parts.join(" ")
}

pub(super) fn ordinal(number: u64) -> String {
    let (before, last) = (number - number % 100, number % 100);
    let last = match (last / 10, last % 10) {
        (0 | 1, _) => digit_word(last, &NTH).to_owned(),
        (ten, 0) => format!("{}ieth", digit_word(ten, &TENS).trim_end_matches('y')),
        (ten, one) => format!("{}-{}", digit_word(ten, &TENS), digit_word(one, &NTH)),
    };
    match (before, number % 100) {
        (0, _) => last,
        (_, 0) => format!("{}th", cardinal(before)),
        _ => format!("{} {last}", cardinal(before)),
    }
}

pub(super) fn each_digit(digits: &str) -> String {
    digits
        .bytes()
        .filter(u8::is_ascii_digit)
        .map(|digit| ONES[usize::from(digit - b'0')])
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn amount(digits: &str) -> String {
    match digits.parse::<u64>() {
        Ok(number) if digits.len() <= LONGEST_AMOUNT => cardinal(number),
        _ => each_digit(digits),
    }
}

pub(super) fn label(digits: &str) -> String {
    let pair = |pair: &str| match pair.parse::<u64>() {
        Ok(0) => "hundred".to_owned(),
        Ok(number) if number < 10 => format!("oh {}", tens(number)),
        Ok(number) => tens(number),
        Err(_) => String::new(),
    };
    match (digits.len(), digits.parse::<u64>()) {
        (1 | 2, Ok(number)) => tens(number),
        (3, Ok(_)) => format!("{} {}", each_digit(&digits[..1]), pair(&digits[1..])),
        (4, Ok(number)) if number % 1000 == 0 => cardinal(number),
        (4, Ok(_)) if !digits.starts_with('0') => {
            format!("{} {}", amount(&digits[..2]), pair(&digits[2..]))
        }
        _ => each_digit(digits),
    }
}

pub(super) fn year(number: u64) -> String {
    let (century, rest) = (number / 100, number % 100);
    match (number, rest) {
        (2000..=2009, 0) => "two thousand".to_owned(),
        (2000..=2009, _) => format!("two thousand {}", tens(rest)),
        (_, 0) => format!("{} hundred", tens(century)),
        (_, 1..=9) => format!("{} oh {}", tens(century), tens(rest)),
        _ => format!("{} {}", tens(century), tens(rest)),
    }
}

pub(super) fn all_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

pub(super) struct Number {
    whole: String,
    fraction: Option<String>,
}

impl Number {
    pub(super) fn read(text: &str) -> Option<Self> {
        let (whole, fraction) = match text.split_once('.') {
            Some((whole, fraction)) => (whole, Some(fraction)),
            None => (text, None),
        };
        if fraction.is_some_and(|fraction| !all_digits(fraction)) {
            return None;
        }
        let whole = if whole.contains(',') {
            let mut groups = whole.split(',');
            let first = groups.next()?;
            let rest: Vec<&str> = groups.collect();
            let grouped = all_digits(first)
                && first.len() <= 3
                && rest
                    .iter()
                    .all(|group| group.len() == 3 && all_digits(group));
            if !grouped {
                return None;
            }
            whole.replace(',', "")
        } else if whole.is_empty() && fraction.is_some() {
            "0".to_owned()
        } else {
            whole.to_owned()
        };
        all_digits(&whole).then(|| Self {
            whole,
            fraction: fraction.map(str::to_owned),
        })
    }

    pub(super) fn is_one(&self) -> bool {
        self.fraction.is_none() && self.whole.trim_start_matches('0') == "1"
    }

    pub(super) fn said(&self) -> String {
        self.fraction.as_ref().map_or_else(
            || amount(&self.whole),
            |fraction| format!("{} point {}", amount(&self.whole), each_digit(fraction)),
        )
    }
}

pub(super) fn month(name: &str) -> Option<&'static str> {
    let name = name.trim_end_matches('.');
    if !name.starts_with(|sign: char| sign.is_ascii_uppercase()) || name.len() < 3 {
        return None;
    }
    MONTHS.iter().copied().find(|month| {
        *month == name
            || (name.len() <= 4 && month.starts_with(name))
            || name == "Sept" && *month == "September"
    })
}

pub(super) fn day(text: &str) -> Option<u64> {
    let digits = text.trim_end_matches(|sign: char| sign.is_ascii_alphabetic());
    let ending = &text[digits.len()..];
    if !matches!(ending, "" | "st" | "nd" | "rd" | "th") || digits.len() > 2 {
        return None;
    }
    digits.parse().ok().filter(|day| (1..=31).contains(day))
}

pub(super) fn calendar_year(text: &str) -> Option<u64> {
    (text.len() == 4)
        .then(|| text.parse().ok())
        .flatten()
        .filter(|year| (1900..=2099).contains(year))
}

pub(super) fn date(text: &str) -> Option<String> {
    let mut parts = text.splitn(3, '-');
    let (year_part, month_part, day_part) = (parts.next()?, parts.next()?, parts.next()?);
    if month_part.len() != 2 || day_part.len() != 2 {
        return None;
    }
    let month = MONTHS.get(month_part.parse::<usize>().ok()?.checked_sub(1)?)?;
    let day = day(day_part)?;
    Some(format!(
        "{month} {}, {}",
        ordinal(day),
        year(calendar_year(year_part)?)
    ))
}

pub(super) fn clock(text: &str, half: Option<&str>) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let (digits, joined) = ["am", "pm"]
        .iter()
        .find_map(|half| lower.strip_suffix(half).map(|digits| (digits, Some(*half))))
        .unwrap_or((lower.as_str(), None));
    let mut parts = digits.split(':');
    let (hour_part, minute_part) = (parts.next()?, parts.next()?);
    let seconds = parts.next();
    if parts.next().is_some()
        || hour_part.is_empty()
        || hour_part.len() > 2
        || minute_part.len() != 2
        || seconds.is_some_and(|seconds| seconds.len() != 2 || !all_digits(seconds))
    {
        return None;
    }
    let (hour, minute) = (
        hour_part.parse::<u64>().ok()?,
        minute_part.parse::<u64>().ok()?,
    );
    if hour > 23 || minute > 59 {
        return None;
    }
    let half = joined.or(half).map(|half| {
        if half.to_ascii_lowercase().starts_with('p') {
            "P M"
        } else {
            "A M"
        }
    });
    let half = half.or(match hour {
        0 => Some("A M"),
        13..=23 => Some("P M"),
        _ => None,
    });
    let hour = match hour {
        0 => 12,
        13..=23 => hour - 12,
        _ => hour,
    };
    let mut said = match (minute, half) {
        (0, Some(_)) => tens(hour),
        (0, None) => format!("{} o'clock", tens(hour)),
        (1..=9, _) => format!("{} oh {}", tens(hour), tens(minute)),
        _ => format!("{} {}", tens(hour), tens(minute)),
    };
    if let Some(seconds) = seconds
        .and_then(|seconds| seconds.parse::<u64>().ok())
        .filter(|seconds| *seconds > 0)
    {
        let unit = if seconds == 1 { "second" } else { "seconds" };
        said = format!("{said} and {} {unit}", tens(seconds));
    }
    if let Some(half) = half {
        said = format!("{said} {half}");
    }
    Some(said)
}

pub(super) fn money(text: &str) -> Option<String> {
    let mut signs = text.chars();
    let (one, many, part) = match signs.next()? {
        '$' => ("dollar", "dollars", "cents"),
        '\u{20ac}' => ("euro", "euros", "cents"),
        '\u{a3}' => ("pound", "pounds", "pence"),
        _ => return None,
    };
    let rest = signs.as_str();
    let digits = rest.trim_end_matches(|sign: char| sign.is_ascii_alphabetic());
    let scale = match &rest[digits.len()..] {
        "" => None,
        "k" | "K" => Some("thousand"),
        "M" => Some("million"),
        "B" => Some("billion"),
        _ => return None,
    };
    let number = Number::read(digits)?;
    if let Some(scale) = scale {
        return Some(format!("{} {scale} {many}", number.said()));
    }
    let whole = number.whole.parse::<u64>().ok()?;
    let name = if whole == 1 { one } else { many };
    let cents = match number.fraction.as_deref() {
        None => return Some(format!("{} {name}", amount(&number.whole))),
        Some(cents) if cents.len() == 2 => cents.parse::<u64>().ok()?,
        Some(_) => return Some(format!("{} {many}", number.said())),
    };
    Some(match (whole, cents) {
        (0, 0) => format!("zero {many}"),
        (0, 1) if part == "cents" => "one cent".to_owned(),
        (0, _) => format!("{} {part}", tens(cents)),
        (_, 0) => format!("{} {name}", amount(&number.whole)),
        _ => format!("{} {name} {}", amount(&number.whole), tens(cents)),
    })
}

pub(super) fn measure(text: &str) -> Option<String> {
    let mut rest = text;
    let mut parts = Vec::new();
    while !rest.is_empty() {
        let digits = rest
            .find(|sign: char| !sign.is_ascii_digit() && !matches!(sign, '.' | ','))
            .unwrap_or(rest.len());
        let number = Number::read(&rest[..digits])?;
        rest = &rest[digits..];
        let letters = rest
            .find(|sign: char| sign.is_ascii_digit())
            .unwrap_or(rest.len());
        let (_, one, many) = JOINED_UNITS
            .iter()
            .find(|(unit, _, _)| *unit == &rest[..letters])?;
        parts.push(format!(
            "{} {}",
            number.said(),
            if number.is_one() { one } else { many }
        ));
        rest = &rest[letters..];
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

pub(super) fn percent(text: &str) -> Option<String> {
    let numbers = text.strip_suffix('%')?;
    let said = range(numbers).or_else(|| Some(Number::read(numbers)?.said()))?;
    Some(format!("{said} percent"))
}

pub(super) fn range(text: &str) -> Option<String> {
    let (from, to) = text.split_once(['-', '\u{2013}'])?;
    let (from, to) = (Number::read(from)?, Number::read(to)?);
    Some(format!("{} to {}", from.said(), to.said()))
}

/// A range, a part of a whole, or a size.
pub(super) fn two_numbers(text: &str) -> Option<String> {
    let part = || {
        let (part, whole) = text.split_once('/')?;
        let (part, whole) = (Number::read(part)?, Number::read(whole)?);
        Some(format!("{} of {}", part.said(), whole.said()))
    };
    let size = || {
        let (width, height) = text.split_once(['x', '\u{d7}'])?;
        let sizes = all_digits(width) && all_digits(height);
        sizes.then(|| format!("{} by {}", label(width), label(height)))
    };
    range(text).or_else(part).or_else(size)
}

pub(super) fn version(text: &str) -> Option<String> {
    let numbers = text.strip_prefix(['v', 'V']);
    let parts: Vec<&str> = numbers.unwrap_or(text).split('.').collect();
    if !parts.iter().all(|part| all_digits(part)) || (numbers.is_none() && parts.len() < 3) {
        return None;
    }
    let said = parts
        .iter()
        .map(|part| {
            if part.len() <= 2 {
                amount(part)
            } else {
                each_digit(part)
            }
        })
        .collect::<Vec<_>>()
        .join(" point ");
    Some(match numbers {
        Some(_) => format!("version {said}"),
        None => said,
    })
}

pub(super) fn ends_a_time(word: &str) -> bool {
    word.chars()
        .last()
        .is_some_and(|sign| sign.is_ascii_digit())
        || word.ends_with("o'clock")
        || ONES
            .iter()
            .chain(&TENS)
            .any(|number| !number.is_empty() && word.ends_with(number))
}
