use std::{collections::HashMap, path::Path, sync::Arc};

use document::{Document, Format, Live, Restored, Seq, Unreadable};

/// Opens the documents of one format.
pub trait Opener: Send + Sync {
    fn opens(&self, file: &[u8]) -> bool;

    fn open(
        &self,
        file: Vec<u8>,
        epoch: u64,
        taken: HashMap<String, Seq>,
    ) -> Result<Box<dyn Live>, Unreadable>;

    fn restore(
        &self,
        original: Vec<u8>,
        restored: Restored,
        records: &[Vec<u8>],
    ) -> Result<Box<dyn Live>, Unreadable>;
}

impl<F: Format + Send + Sync> Opener for F {
    fn opens(&self, file: &[u8]) -> bool {
        <F as Format>::opens(file).is_ok()
    }

    fn open(
        &self,
        file: Vec<u8>,
        epoch: u64,
        taken: HashMap<String, Seq>,
    ) -> Result<Box<dyn Live>, Unreadable> {
        Ok(Box::new(Document::<F>::open(file, epoch, taken)?))
    }

    fn restore(
        &self,
        original: Vec<u8>,
        restored: Restored,
        records: &[Vec<u8>],
    ) -> Result<Box<dyn Live>, Unreadable> {
        let document = Document::<F>::restore(original, restored, records)?;
        Ok(Box::new(document))
    }
}

/// The formats by the extension of a file, in small letters.
#[derive(Clone, Default)]
pub struct Formats(HashMap<String, Arc<dyn Opener>>);

impl Formats {
    #[must_use]
    pub fn with(mut self, extension: &str, opener: impl Opener + 'static) -> Self {
        self.0.insert(extension.to_owned(), Arc::new(opener));
        self
    }

    pub(crate) fn of(&self, path: &Path) -> Option<Arc<dyn Opener>> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        self.0.get(&extension).cloned()
    }

    #[must_use]
    pub fn opens(&self, path: &Path, file: &[u8]) -> bool {
        self.of(path).is_some_and(|opener| opener.opens(file))
    }
}
