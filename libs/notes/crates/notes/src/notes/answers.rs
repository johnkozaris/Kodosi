//! What an agent answered, on the page that asked: below everything that is there, and off again as one piece.

use std::{io, mem};

use base64::{Engine as _, engine::general_purpose::STANDARD};

use super::{Answer, Notes, files::is_whole};
use crate::{
    body::{Body, FileMeta, SPACE},
    book::{self, File},
    chunks,
    contract::ToView,
    ink::PAGE,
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

/// The last reply, with its page before and after.
#[derive(Debug)]
pub(super) struct Landing {
    leaf: String,
    rev: u32,
    before: Body,
    after: Body,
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
        let before = self.body(&leaf)?;
        let mut after = before.clone();
        let mut lines = quoted(&words);
        if let Some(file) = shown {
            lines.extend(self.lay(file, &mut after)?);
        }
        after.text = below(&before, &lines);
        if lines.is_empty() || !self.put(&leaf, after.clone(), None)? {
            self.drop_files(after.files.into_keys())?;
            return Ok((Landed::Full, Answer::default()));
        }
        let mut out = vec![ToView::Leaf(self.state(leaf.clone())?)];
        self.tell_days(&leaf, &before, &after, &mut out);
        let rev = self.past.rev(&leaf);
        self.landed = Some(Landing {
            leaf: leaf.clone(),
            rev,
            before,
            after,
        });
        out.push(ToView::Answered { leaf, rev, name });
        let answer = Answer {
            frames: self.tell(&out),
            changed: mem::take(&mut self.wrote),
            outside: None,
        };
        Ok((Landed::OnPage, answer))
    }

    /// Takes the last reply off its page, and nothing that was written since.
    pub(super) fn take_off(
        &mut self,
        leaf: &str,
        rev: u32,
        out: &mut Vec<ToView>,
    ) -> io::Result<()> {
        let landing = self
            .landed
            .take_if(|last| last.leaf == leaf && last.rev == rev);
        let Some(Landing { before, after, .. }) = landing else {
            return Ok(());
        };
        let now = self.body(leaf)?;
        let body = merge::body(&after, &before, &now);
        if self.put(leaf, body.clone(), None)? {
            self.drop_files(now.files.keys().cloned().collect::<Vec<_>>())?;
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

/// The text of a page with these lines below all that is on it, and an empty one to go on with.
fn below(page: &Body, lines: &[String]) -> String {
    let lines = lines.join("\n");
    if page.is_blank() {
        return format!("{lines}\n");
    }
    let ink = page.ink.get(PAGE);
    let written = ink.is_some_and(|ink| !ink.strokes.is_empty());
    // Ink has its place by the number of its line, so all that stands above stays as it is.
    let gap = if written { SPACE } else { "" };
    format!("{}\n{gap}\n{lines}\n", page.text)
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
