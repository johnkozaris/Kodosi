//! The sketch of an agent. Its file comes from outside, so only what the drawing pen of Kodosi writes gets into a
//! note: lines and fills, and no other markup.

use crate::ink::{Ink, SketchPath};

const MOST_BYTES: usize = 160 * 1024;
const MOST_PATHS: usize = 2048;
const PEN: &[u8] = b"MLHVQCSTZmlhvqcstz0123456789., -";

fn opening(height: u32) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="{height}" viewBox="0 0 1000 {height}" fill="none" stroke-linecap="round" stroke-linejoin="round">"#
    )
}

/// The sketch in this file, if it is one from its first line to its last.
pub(crate) fn read(source: &str) -> Option<Ink> {
    let mut lines = source.trim().lines().collect::<Vec<_>>();
    if source.len() > MOST_BYTES || lines.pop() != Some("</svg>") {
        return None;
    }
    let (first, paths) = lines.split_first()?;
    let height = first.split_once("height=\"")?.1.split_once('"')?.0;
    let height = height
        .parse()
        .ok()
        .filter(|height| (80..=4000).contains(height))?;
    if *first != opening(height) || !(1..=MOST_PATHS).contains(&paths.len()) {
        return None;
    }
    Some(Ink {
        height,
        sketch: Some(paths.iter().map(|line| path(line)).collect::<Option<_>>()?),
        ..Ink::default()
    })
}

fn path(line: &str) -> Option<SketchPath> {
    let (d, style) = line
        .strip_circumfix("<path d=\"", "\"/>")?
        .split_once("\" ")?;
    if !d.starts_with('M') || !d.bytes().all(|byte| PEN.contains(&byte)) {
        return None;
    }
    let (color, tenths) = match style.strip_prefix("fill=\"#") {
        Some(color) => (color, 0),
        None => {
            let line = style.strip_prefix("stroke=\"#")?;
            let (color, width) = line.split_once("\" stroke-width=\"")?;
            (color, tenths(width)?)
        }
    };
    let hex = color.len() == 6 && color.bytes().all(|byte| byte.is_ascii_hexdigit());
    Some(SketchPath {
        d: d.to_owned(),
        rgb: u32::from_str_radix(color, 16).ok().filter(|_| hex)?,
        tenths,
    })
}

/// A width with at most one digit behind the point.
fn tenths(width: &str) -> Option<u16> {
    let (whole, part) = width.split_once('.').unwrap_or((width, "0"));
    let digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    let known = part.len() == 1 && digits(whole) && digits(part);
    let tenths = format!("{whole}{part}").parse().ok().filter(|_| known)?;
    (1..=1000).contains(&tenths).then_some(tenths)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_lines_and_fills_of_the_pen_get_out_of_the_file_of_an_agent() {
        let file = |body: &str| format!("{}\n{body}\n</svg>\n", opening(260));
        let good = r##"<path d="M80 60C180 56 240 62 300 60" stroke="#282523" stroke-width="1.5"/>
<path d="M10 10L20 20Z" fill="#b05320"/>"##;
        let ink = read(&file(good)).unwrap();
        let paths = ink.sketch.unwrap();
        assert_eq!((ink.height, paths.len()), (260, 2));
        assert_eq!((paths[0].tenths, paths[1].tenths), (15, 0));
        assert_eq!((paths[0].rgb, paths[1].rgb), (0x28_2523, 0xb0_5320));
        assert_eq!(paths[1].d, "M10 10L20 20Z");

        for bad in [
            "",
            "<script>alert(1)</script>",
            r##"<path d="M1 1L2 2" fill="#ffffff" onload="alert(1)"/>"##,
            r##"<path d="M1 1L2 2" fill="url(https://example.com/a)"/>"##,
            r##"<path d="M1 1L2 2" stroke="#ffffff" stroke-width="101"/>"##,
            r##"<path d="M1 1&#x22;" fill="#ffffff"/>"##,
            r#"<image href="https://example.com/a.png"/>"#,
        ] {
            assert_eq!(read(&file(bad)), None, "{bad}");
            assert_eq!(read(&file(&format!("{good}\n{bad}"))), None, "{bad}");
        }
        assert_eq!(read(&file(good).replace("viewBox", "onload")), None);
        assert_eq!(read(&"x".repeat(MOST_BYTES + 1)), None);
    }
}
