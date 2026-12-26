use std::convert::Infallible;

/// Blocks of notes above this size are skipped; real ones stay far below it.
pub(crate) const MAX_BLOCK: u64 = 16 * 1024 * 1024;

/// Where the bytes of a picture come from: memory, a disk or a bucket.
pub trait Source {
    type Error;

    /// The size of the file in bytes.
    fn size(&self) -> u64;

    /// Fill `buffer` from `position`. Only called for ranges inside the file.
    fn read_exact_at(&mut self, position: u64, buffer: &mut [u8]) -> Result<(), Self::Error>;

    /// How much to fetch at least, so that walking from header to header needs few reads. Worth
    /// more where every read is a trip over the network.
    fn least_read(&self) -> u64 {
        8 * 1024
    }
}

impl Source for &[u8] {
    type Error = Infallible;

    fn size(&self) -> u64 {
        self.len() as u64
    }

    fn read_exact_at(&mut self, position: u64, buffer: &mut [u8]) -> Result<(), Infallible> {
        let start = position as usize;
        buffer.copy_from_slice(&self[start..start + buffer.len()]);
        Ok(())
    }
}

/// Checks every range against the end of the file and keeps the bytes around the last read.
pub(crate) struct Reader<S> {
    source: S,
    window: Vec<u8>,
    start: u64,
}

impl<S: Source> Reader<S> {
    pub fn new(source: S) -> Self {
        Self { source, window: Vec::new(), start: 0 }
    }

    pub fn size(&self) -> u64 {
        self.source.size()
    }

    /// `len` bytes at `position`, or `None` when the file ends before them.
    pub fn bytes(&mut self, position: u64, len: usize) -> Result<Option<&[u8]>, S::Error> {
        let size = self.source.size();
        let Some(end) = position.checked_add(len as u64).filter(|end| *end <= size) else {
            return Ok(None);
        };
        if len == 0 {
            return Ok(Some(&[]));
        }
        if position < self.start || end > self.start + self.window.len() as u64 {
            let wanted = self.source.least_read().max(len as u64).min(size - position);
            self.window.resize(wanted as usize, 0);
            self.start = position;
            self.source.read_exact_at(position, &mut self.window)?;
        }
        let offset = (position - self.start) as usize;
        Ok(Some(&self.window[offset..offset + len]))
    }

    /// Whether `expected` stands at `position`. Fetches nothing else, for looks far ahead.
    pub fn has(&mut self, position: u64, expected: &[u8; 8]) -> Result<bool, S::Error> {
        let mut found = [0; 8];
        if position.checked_add(8).is_none_or(|end| end > self.source.size()) {
            return Ok(false);
        }
        self.source.read_exact_at(position, &mut found)?;
        Ok(found == *expected)
    }

    /// A block of notes, or what is left of it when the file is cut off; `None` when that is
    /// nothing, or more than [`MAX_BLOCK`].
    pub fn block(&mut self, position: u64, len: u64) -> Result<Option<Vec<u8>>, S::Error> {
        let len = len.min(self.source.size().saturating_sub(position));
        if len == 0 || len > MAX_BLOCK {
            return Ok(None);
        }
        Ok(self.bytes(position, len as usize)?.map(<[u8]>::to_vec))
    }
}
