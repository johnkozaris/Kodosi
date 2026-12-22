use serde_json::json;

use crate::{Failed, Mark, Schema};

/// The look of a run of text in an Office file, which the documents hold as marks. A schema without one of
/// these marks leaves it out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunLook {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub superscript: bool,
    pub subscript: bool,
    pub color: Option<String>,
    pub size: Option<String>,
    pub font: Option<String>,
    pub highlight: Option<String>,
}

impl RunLook {
    pub fn of(schema: &Schema, marks: &[Mark]) -> Self {
        let on = |name: &str| schema.mark_in(name, marks).is_some();
        let style = schema.mark_in("textStyle", marks);
        let value = |name: &str| {
            style
                .and_then(|mark| mark.text_attr(name))
                .map(str::to_owned)
        };
        Self {
            bold: on("bold"),
            italic: on("italic"),
            underline: on("underline"),
            strike: on("strike"),
            superscript: on("superscript"),
            subscript: on("subscript"),
            color: value("color"),
            size: value("size"),
            font: value("font"),
            highlight: value("highlight"),
        }
    }

    pub fn marks(&self, schema: &Schema) -> Result<Vec<Mark>, Failed> {
        let mut marks = Vec::new();
        for (on, name) in [
            (self.bold, "bold"),
            (self.italic, "italic"),
            (self.underline, "underline"),
            (self.strike, "strike"),
            (self.superscript, "superscript"),
            (self.subscript, "subscript"),
        ] {
            if on {
                marks.push(Mark::named(schema, name, None)?);
            }
        }
        let values = [&self.color, &self.size, &self.font, &self.highlight];
        if values.into_iter().any(Option::is_some) {
            let style = json!({
                "color": self.color,
                "size": self.size,
                "font": self.font,
                "highlight": self.highlight,
            });
            marks.push(Mark::named(schema, "textStyle", Some(&style))?);
        }
        Ok(marks)
    }
}
