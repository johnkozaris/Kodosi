use std::io;

use super::Notes;
use crate::{
    body::Body,
    book::Unit,
    contract::{MOST_FILE_BYTES, MOST_NAME_CHARS, ToView},
    store::Replica,
};

const MOST_FILE_UNIT_BYTES: usize = 34 * 1024;

const MOST_RECLAIMED_FILES: usize = 12;

impl Notes {
    fn file_referenced(&self, id: &str) -> bool {
        self.units.values().any(|replica| match &replica.local {
            Unit::Page { body } => body.files.contains_key(id),
            Unit::Week { days } => days.values().any(|body| body.files.contains_key(id)),
            _ => false,
        })
    }

    pub(super) fn stage_reclaimed_files(
        &self,
        now: &Body,
        merged: &Body,
    ) -> Result<Vec<(String, Unit)>, Vec<String>> {
        let mut staged = Vec::new();
        let mut missing = Vec::new();
        for (id, meta) in &merged.files {
            if now.files.contains_key(id) {
                continue;
            }
            let unit_name = format!("file:{id}");
            let unit = self.units.get(&unit_name);
            if unit.is_some_and(|replica| !replica.local.is_blank()) {
                continue;
            }
            if let Some((_, saved)) = self.reclaimed_files.iter().find(|(kept, _)| kept == id) {
                staged.push((id.clone(), saved.clone()));
                continue;
            }
            // Intentionally path-only attachments never had a blob unit; blob-backed or tombstoned ones require bytes.
            if meta.local_path.is_some() && unit.is_none() {
                continue;
            }
            missing.push(id.clone());
        }
        if missing.is_empty() {
            Ok(staged)
        } else {
            Err(missing)
        }
    }

    pub(super) fn commit_reclaimed_files(
        &mut self,
        staged: Vec<(String, Unit)>,
    ) -> io::Result<Vec<String>> {
        let mut restored = Vec::with_capacity(staged.len());
        for (id, saved) in staged {
            let unit_name = format!("file:{id}");
            let Some(blank) = Unit::blank(&unit_name) else {
                continue;
            };
            let next = self
                .units
                .get(&unit_name)
                .cloned()
                .unwrap_or_else(|| Replica::new(blank));
            self.write_local(unit_name, next, saved)?;
            self.reclaimed_files.retain(|(kept, _)| kept != &id);
            restored.push(id);
        }
        Ok(restored)
    }

    pub(super) fn reclaim_files(&mut self, ids: &[String]) -> io::Result<()> {
        for id in ids {
            if self.file_referenced(id) {
                continue;
            }
            let unit_name = format!("file:{id}");
            let Some(next) = self.units.get(&unit_name).cloned() else {
                continue;
            };
            if !next.local.is_blank() {
                self.reclaimed_files.retain(|(kept, _)| kept != id);
                if self.reclaimed_files.len() >= MOST_RECLAIMED_FILES {
                    self.reclaimed_files.pop_front();
                }
                self.reclaimed_files
                    .push_back((id.clone(), next.local.clone()));
            }
            if next.version == 0 && next.unanswered.is_empty() {
                self.store.forget(&unit_name)?;
                self.units.remove(&unit_name);
                self.refused.remove(&unit_name);
                continue;
            }
            if next.local.is_blank() {
                continue;
            }
            let empty = Unit::File {
                name: String::new(),
                mime: String::new(),
                size: 0,
                data: String::new(),
            };
            self.write_local(unit_name, next, empty)?;
        }
        Ok(())
    }

    pub(super) fn put_file(
        &mut self,
        id: &str,
        name: String,
        mime: String,
        size: u64,
        data: String,
    ) -> io::Result<bool> {
        let unit_name = format!("file:{id}");
        let Some(blank) = Unit::blank(&unit_name) else {
            return Ok(false);
        };
        if !valid_file(size, &data) {
            return Ok(false);
        }
        let local = Unit::File {
            name: name.chars().take(MOST_NAME_CHARS).collect(),
            mime: mime.chars().take(128).collect(),
            size,
            data,
        };
        if local.encode().len() > MOST_FILE_UNIT_BYTES {
            return Ok(false);
        }
        let next = self
            .units
            .get(&unit_name)
            .cloned()
            .unwrap_or_else(|| Replica::new(blank));
        if next.local != local {
            self.write_local(unit_name, next, local)?;
            self.reclaimed_files.retain(|(kept, _)| kept != id);
        }
        Ok(true)
    }

    pub(super) fn get_file(&self, view: String, id: &str, out: &mut Vec<ToView>) {
        let unit_name = format!("file:{id}");
        if let Some(Unit::File {
            name,
            mime,
            size,
            data,
        }) = self.units.get(&unit_name).map(|replica| &replica.local)
        {
            out.push(ToView::File {
                to: view,
                id: id.to_owned(),
                name: name.clone(),
                mime: mime.clone(),
                size: *size,
                data: data.clone(),
            });
        } else {
            out.push(ToView::File {
                to: view,
                id: id.to_owned(),
                name: String::new(),
                mime: String::new(),
                size: 0,
                data: String::new(),
            });
        }
    }
}

pub(super) fn valid_file(size: u64, data: &str) -> bool {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    (1..=MOST_FILE_BYTES as u64).contains(&size)
        && data.len() == (size as usize).div_ceil(3) * 4
        && STANDARD
            .decode(data)
            .is_ok_and(|bytes| bytes.len() as u64 == size)
}
