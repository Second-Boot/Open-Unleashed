//! Positional reads of one open file shared by every reader of an archive. A picked document on Android is a
//! descriptor the system opened for the app; the path behind it (`/proc/self/fd/N`, or the provider's own) may not be
//! opened again (EACCES), so an archive keeps the descriptor and reads it at offsets instead of re-opening its path.

use std::fs::File;
use std::io::Read;
use std::sync::Arc;

/// A reader of `file` from `pos` on; many may share one file (no shared seek position).
pub(crate) struct At {
    file: Arc<File>,
    pos: u64,
}

impl At {
    pub(crate) fn new(file: Arc<File>, pos: u64) -> Self {
        Self { file, pos }
    }
}

#[cfg(unix)]
fn read_at(f: &File, buf: &mut [u8], off: u64) -> std::io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(f, buf, off)
}

#[cfg(windows)]
fn read_at(f: &File, buf: &mut [u8], off: u64) -> std::io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(f, buf, off)
}

impl Read for At {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = read_at(&self.file, buf, self.pos)?;
        self.pos += n as u64;
        Ok(n)
    }
}
