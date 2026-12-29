use std::convert::Infallible;

use miniz_oxide::inflate::decompress_to_vec_zlib_with_limit;

/// All notes of a file together may take this much; those of real files stay far below it.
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
    /// What is left of [`MAX_BLOCK`].
    room: u64,
}

impl<S: Source> Reader<S> {
    pub fn new(source: S) -> Self {
        Self { source, window: Vec::new(), start: 0, room: MAX_BLOCK }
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
        let Some(end) = position.checked_add(8).filter(|end| *end <= self.source.size()) else {
            return Ok(false);
        };
        if position >= self.start && end <= self.start + self.window.len() as u64 {
            return Ok(self.bytes(position, 8)? == Some(expected));
        }
        self.source.read_exact_at(position, &mut found)?;
        Ok(found == *expected)
    }

    /// A block of notes, or what is left of it when the file is cut off; `None` when that is
    /// nothing, or more than there is room for.
    pub fn block(&mut self, position: u64, len: u64) -> Result<Option<Vec<u8>>, S::Error> {
        let len = len.min(self.source.size().saturating_sub(position));
        if len == 0 || len > self.room {
            return Ok(None);
        }
        self.room -= len;
        Ok(self.bytes(position, len as usize)?.map(<[u8]>::to_vec))
    }

    /// The words of a packed note. A small one can unpack to a very large one, and a file can hold
    /// many of them: one that is too long costs half of the room, as the work was done all the same.
    pub fn unpack(&mut self, packed: &[u8]) -> Option<Vec<u8>> {
        let words = decompress_to_vec_zlib_with_limit(packed, self.room as usize).ok();
        self.room = words.as_ref().map_or(self.room / 2, |words| self.room - words.len() as u64);
        words
    }
}
