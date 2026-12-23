#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
}

pub fn spans(line: &str) -> Vec<Span> {
    let mut out = Vec::new();
    let mut rest = line;
    let mut text = String::new();
    let (mut bold, mut italic) = (false, false);
    while let Some(at) = rest.find('*') {
        let mark = if rest[at..].starts_with("**") {
            "**"
        } else {
            "*"
        };
        let after = &rest[at + mark.len()..];
        let open = if mark == "**" { bold } else { italic };
        if !open && !after.contains(mark) {
            text.push_str(&rest[..at + mark.len()]);
            rest = after;
            continue;
        }
        text.push_str(&rest[..at]);
        rest = after;
        if !text.is_empty() {
            out.push(Span {
                text: std::mem::take(&mut text),
                bold,
                italic,
            });
        }
        if mark == "**" {
            bold.toggle();
        } else {
            italic.toggle();
        }
    }
    text.push_str(rest);
    if !text.is_empty() {
        out.push(Span { text, bold, italic });
    }
    out
}
