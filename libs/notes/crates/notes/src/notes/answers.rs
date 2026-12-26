//! What an agent answered, on the page that asked: below everything that is there, and off again as one piece.

use std::{io, mem};

use base64::{Engine as _, engine::general_purpose::STANDARD};

use super::{Answer, Notes, files::is_whole};
use crate::{
    body::{Body, FileMeta, SPACE},
    book::{self, File},
    chunks,
    contract::ToView,
    merge, sketch,
};

/// What an agent said to a question from a page.
#[derive(Debug)]
pub struct Reply {
    pub leaf: String,
    /// The name of the agent.
    pub name: String,
    pub words: String,
    /// What it showed for that. A sketch gets paper of its own, and any other picture comes along as a file.
    pub shown: Option<File>,
}

/// What became of a reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Landed {
    OnPage,
    /// Its page is gone.
    Nowhere,
    /// The page has no room for it.
    Full,
}

/// The last answer, as a page of its own, and the page that it came to.
#[derive(Debug)]
pub(super) struct Landing {
    leaf: String,
    rev: u32,
    answer: Body,
    before: Body,
}

impl Landing {
    /// What stands above the answer, as long as that is the last on the page and is as it came.
    fn above(&self, page: &Body) -> Option<Body> {
        let mut above = page.clone();
        let text = page.text.strip_suffix(&self.answer.text)?;
        let gap = format!("\n{SPACE}\n");
        above.replace_text(text.strip_suffix(&gap).unwrap_or(text).to_owned());
        above
            .ink
            .retain(|id, ink| self.answer.ink.get(id) != Some(ink));
        above
            .files
            .retain(|id, _| !self.answer.files.contains_key(id));
        let things = |page: &Body| page.ink.len() + page.files.len();
        (things(&above) + things(&self.answer) == things(page)).then_some(above)
    }
}

/// A page with an answer below all that is on it.
fn with_below(page: &Body, answer: &Body) -> Body {
    let mut both = page.clone();
    if page.is_blank() {
        both.text.clone_from(&answer.text);
    } else {
        both.text += &format!("\n{SPACE}\n{}", answer.text);
    }
    both.ink.extend(answer.ink.clone());
    both.files.extend(answer.files.clone());
    both
}

impl Notes {
    /// Writes a reply on its page as one change. Nothing that is there moves.
    pub fn answer(&mut self, reply: Reply) -> io::Result<(Landed, Answer)> {
        let Reply {
            leaf,
            name,
            words,
            shown,
        } = reply;
        if !self.holds(&leaf) {
            return Ok((Landed::Nowhere, Answer::default()));
        }
        let mut answer = Body::default();
        let mut lines = quoted(&words);
        if let Some(file) = shown {
            lines.extend(self.lay(file, &mut answer)?);
        }
        answer.text = lines.iter().flat_map(|line| [line, "\n"]).collect();
        let before = self.body(&leaf)?;
        let after = with_below(&before, &answer);
        if lines.is_empty() || !self.put(&leaf, after.clone(), None)? {
            self.drop_files(answer.files.into_keys())?;
            return Ok((Landed::Full, Answer::default()));
        }
        let mut out = vec![ToView::Leaf(self.state(leaf.clone())?)];
        self.tell_days(&leaf, &before, &after, &mut out);
        self.touch(&leaf, &mut out)?;
        let rev = self.past.rev(&leaf);
        self.landed = Some(Landing {
            leaf: leaf.clone(),
            rev,
            answer,
            before,
        });
        out.push(ToView::Answered { leaf, rev, name });
        let answer = Answer {
            frames: self.tell(&out),
            changed: mem::take(&mut self.wrote),
            outside: None,
        };
        Ok((Landed::OnPage, answer))
    }

    /// What a view makes of a page that is not as it knew it. An answer that it does not know of stays below all
    /// that it wrote.
    pub(super) fn merged(&self, leaf: &str, base: &Body, mine: &Body, now: &Body) -> Body {
        let last = self
            .landed
            .as_ref()
            .filter(|last| last.leaf == leaf && !base.text.contains(&last.answer.text));
        match last.and_then(|last| Some((last, last.above(now)?))) {
            Some((last, above)) => with_below(&merge::body(base, mine, &above), &last.answer),
            None => merge::body(base, mine, now),
        }
    }

    /// Takes the last answer off its page, and nothing that was written since.
    pub(super) fn take_off(
        &mut self,
        leaf: &str,
        rev: u32,
        out: &mut Vec<ToView>,
    ) -> io::Result<()> {
        let landing = self
            .landed
            .take_if(|last| last.leaf == leaf && last.rev == rev);
        let Some(last) = landing else {
            return Ok(());
        };
        let now = self.body(leaf)?;
        let body = last.above(&now).unwrap_or_else(|| {
            let came = with_below(&last.before, &last.answer);
            merge::body(&came, &last.before, &now)
        });
        if self.put(leaf, body.clone(), None)? {
            self.drop_files(last.answer.files.into_keys())?;
            out.push(ToView::Leaf(self.state(leaf.to_owned())?));
            self.tell_days(leaf, &now, &body, out);
        }
        Ok(())
    }

    fn holds(&self, leaf: &str) -> bool {
        match leaf.strip_prefix("page:") {
            Some(id) => self.list().pages.iter().any(|page| page.id == id),
            None => book::unit_of(leaf).is_some(),
        }
    }

    /// Puts what an agent showed on a page, if a note can take it, and gives the line for it.
    fn lay(&mut self, file: File, body: &mut Body) -> io::Result<Option<String>> {
        let id = chunks::random_name()?.split_off(22);
        let source = STANDARD.decode(&file.data).unwrap_or_default();
        if let Some(ink) = str::from_utf8(&source).ok().and_then(sketch::read) {
            body.ink.insert(id.clone(), ink);
            return Ok(Some(format!("![](ink:{id})")));
        }
        if !is_whole(&file) {
            return Ok(None);
        }
        let meta = FileMeta {
            name: file.name,
            mime: file.mime,
            size: file.size,
            local_path: None,
        };
        self.put_file(&id, &meta, file.data)?;
        body.files.insert(id.clone(), meta);
        Ok(Some(format!("![](file:{id})")))
    }
}

/// An answer in the one quiet style of a quote, whatever headings and lists the agent used. Code and tables keep
/// their own form.
fn quoted(words: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let (mut code, mut gap) = (false, false);
    for line in words.trim().lines().map(str::trim_end) {
        let text = line.trim_start();
        let fence = text.starts_with("```");
        if code || fence || text.starts_with('|') && text.ends_with('|') {
            lines.push(if fence { text } else { line }.to_owned());
            code ^= fence;
            continue;
        }
        if text.is_empty() || text.bytes().all(|byte| byte == b'-') {
            gap = !lines.is_empty();
            continue;
        }
        if mem::take(&mut gap) {
            lines.push("> ".to_owned());
        }
        let indent = &line[..line.len() - text.len()];
        let item = text.strip_prefix("- ").or_else(|| text.strip_prefix("* "));
        let title = text.trim_start_matches('#').strip_prefix(' ');
        lines.push(match (item, title) {
            (Some(item), _) => format!("> {indent}\u{2022} {item}"),
            (None, Some(title)) => format!("> **{}**", title.trim().replace("**", "")),
            (None, None) => format!("> {}", text.trim_start_matches("> ")),
        });
    }
    if code {
        lines.push("```".to_owned());
    }
    lines
}
