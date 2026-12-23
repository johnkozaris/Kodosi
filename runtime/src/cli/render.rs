//! How a command prints lists and tables for a person.

use serde_json::Value;

/// The members of a list in an answer.
pub(super) fn rows<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> + Clone {
    value[key].as_array().into_iter().flatten()
}

pub(super) fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_owned()
}

pub(super) fn short(value: &Value, key: &str) -> String {
    crate::protocol::short_id(value[key].as_str().unwrap_or_default()).to_owned()
}

/// A table under its titles, or nothing without rows.
pub(super) fn titled<const N: usize>(
    titles: [&str; N],
    rows: impl Iterator<Item = [String; N]>,
) -> Option<String> {
    let titles = std::iter::once(titles.map(str::to_owned));
    let rows: Vec<_> = titles.chain(rows).collect();
    (rows.len() > 1).then(|| table(&rows))
}

pub(super) fn table<const N: usize>(rows: &[[String; N]]) -> String {
    let widths: [usize; N] = std::array::from_fn(|column| {
        let cells = rows.iter().map(|row| row[column].chars().count());
        cells.max().unwrap_or(0)
    });
    let lines = rows.iter().map(|row| {
        let cells = row.iter().zip(widths);
        let cells = cells.map(|(cell, width)| format!("{cell:<width$}"));
        let line = cells.collect::<Vec<_>>().join("  ");
        line.trim_end().to_owned()
    });
    lines.collect::<Vec<_>>().join("\n")
}

pub(super) fn countdown(left_ms: u64) -> String {
    const MINUTE_MS: u64 = 60_000;
    let minutes = left_ms.div_ceil(MINUTE_MS);
    let (amount, whole, part, names) = if minutes >= 24 * 60 {
        (left_ms.div_ceil(60 * MINUTE_MS), 24, "h", "d")
    } else {
        (minutes, 60, "m", "h")
    };
    match (amount / whole, amount % whole) {
        (0, rest) => format!("{rest}{part}"),
        (count, 0) => format!("{count}{names}"),
        (count, rest) => format!("{count}{names} {rest}{part}"),
    }
}
