//! Numbers, dates, times and amounts as words.

use std::borrow::Cow;

use ptts::preprocess::{Lang, Rules, rewrite_word};

const ONES: &[&str] = &[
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
const TENS: &[&str] = &[
    "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];
const NTH: &[&str] = &[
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

const SCALES: [(u64, &str); 4] = [
    (1_000_000_000_000, "trillion"),
    (1_000_000_000, "billion"),
    (1_000_000, "million"),
    (1_000, "thousand"),
];

const MONTHS: &[&str] = &[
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

fn word_at(words: &[&'static str], at: u64) -> &'static str {
    words.get(at as usize).copied().unwrap_or_default()
}

fn tens(number: u64) -> String {
    let (ten, one) = (number / 10, number % 10);
    match (ten, one) {
        (0 | 1, _) => word_at(ONES, number).to_owned(),
        (_, 0) => word_at(TENS, ten - 2).to_owned(),
        _ => format!("{}-{}", word_at(TENS, ten - 2), word_at(ONES, one)),
    }
}

fn hundreds(number: u64) -> String {
    let (hundred, rest) = (number / 100, number % 100);
    match (hundred, rest) {
        (0, _) => tens(rest),
        (_, 0) => format!("{} hundred", word_at(ONES, hundred)),
        _ => format!("{} hundred {}", word_at(ONES, hundred), tens(rest)),
    }
}

fn cardinal(mut number: u64) -> String {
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
        (0 | 1, _) => word_at(NTH, last).to_owned(),
        (ten, 0) => format!("{}ieth", word_at(TENS, ten - 2).trim_end_matches('y')),
        (ten, one) => format!("{}-{}", word_at(TENS, ten - 2), word_at(NTH, one)),
    };
    match (before, number % 100) {
        (0, _) => last,
        (_, 0) => format!("{}th", cardinal(before)),
        _ => format!("{} {last}", cardinal(before)),
    }
}

pub(super) fn digit(value: u32) -> &'static str {
    word_at(ONES, value.into())
}

fn each_digit(digits: &str) -> String {
    let digits = digits.chars().filter_map(|sign| sign.to_digit(10));
    digits.map(digit).collect::<Vec<_>>().join(" ")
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

pub(super) struct Number<'a> {
    whole: Cow<'a, str>,
    fraction: Option<&'a str>,
}

impl<'a> Number<'a> {
    pub(super) fn read(text: &'a str) -> Option<Self> {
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
            let grouped = all_digits(first)
                && first.len() <= 3
                && groups.all(|group| group.len() == 3 && all_digits(group));
            if !grouped {
                return None;
            }
            Cow::Owned(whole.replace(',', ""))
        } else if whole.is_empty() && fraction.is_some() {
            Cow::Borrowed("0")
        } else if all_digits(whole) {
            Cow::Borrowed(whole)
        } else {
            return None;
        };
        Some(Self { whole, fraction })
    }

    pub(super) fn unit(&self, symbol: &str, separate: bool) -> Option<&'static str> {
        let (one, many) = match symbol {
            "ms" => ("millisecond", "milliseconds"),
            "s" | "sec" | "secs" => ("second", "seconds"),
            "m" if !separate => ("minute", "minutes"),
            "min" | "mins" => ("minute", "minutes"),
            "h" | "hr" | "hrs" => ("hour", "hours"),
            "KB" | "kB" => ("kilobyte", "kilobytes"),
            "MB" => ("megabyte", "megabytes"),
            "GB" => ("gigabyte", "gigabytes"),
            "TB" => ("terabyte", "terabytes"),
            "Hz" => return Some("hertz"),
            "kHz" => return Some("kilohertz"),
            "MHz" => return Some("megahertz"),
            "GHz" => return Some("gigahertz"),
            "px" => ("pixel", "pixels"),
            "fps" => ("frame per second", "frames per second"),
            "hp" => return Some("horsepower"),
            "mAh" => ("milliamp hour", "milliamp hours"),
            "kWh" => ("kilowatt hour", "kilowatt hours"),
            "ml" | "mL" => ("milliliter", "milliliters"),
            "L" => ("liter", "liters"),
            _ if separate => return None,
            "d" => ("day", "days"),
            "x" => return Some("times"),
            "k" | "K" => return Some("thousand"),
            "M" => return Some("million"),
            "B" => return Some("billion"),
            _ => return None,
        };
        let single = self.fraction.is_none() && self.whole.trim_start_matches('0') == "1";
        Some(if single { one } else { many })
    }

    pub(super) fn said(&self) -> String {
        self.fraction.map_or_else(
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
    let month = month_part.parse::<usize>().ok()?.checked_sub(1)?;
    let month = MONTHS.get(month)?;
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
    let cents = match number.fraction {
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
        let unit = number.unit(&rest[..letters], false)?;
        parts.push(format!("{} {unit}", number.said()));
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

/// Phonon distinguishes ratios from times, unambiguous dates from fractions
/// and long digit codes from round quantities. Keep grouped amounts as amounts.
pub(super) fn phonon_number(text: &str) -> Option<String> {
    let code = (text.starts_with('0') || text.len() >= 7) && all_digits(text);
    // A score such as 12/12 is not a date. Only give Phonon dates with a year.
    let pair = (text.contains(':') || text.matches('/').count() == 2)
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b':' | b'/' | b','));
    if !code && !pair {
        return None;
    }
    let read = rewrite_word(text, Lang::En, Rules::DEFAULT)?;
    if code && read.starts_with(|sign: char| sign.is_ascii_digit()) {
        return None;
    }
    Some(read)
}

pub(super) fn version(text: &str) -> Option<String> {
    let numbers = text.strip_prefix(['v', 'V']);
    let digits = numbers.unwrap_or(text);
    if !digits.starts_with(|sign: char| sign.is_ascii_digit()) {
        return None;
    }
    let parts: Vec<&str> = digits.split('.').collect();
    if !parts.iter().all(|part| all_digits(part)) || (numbers.is_none() && parts.len() < 3) {
        return None;
    }
    let said = parts
        .iter()
        .map(|part| {
            if part.len() <= 2 && !part.starts_with('0') {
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
    let mut numbers = ONES.iter().chain(TENS).copied();
    word.ends_with(|sign: char| sign.is_ascii_digit())
        || word.ends_with("o'clock")
        || numbers.any(|number| word.ends_with(number))
}
