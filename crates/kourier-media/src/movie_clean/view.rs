//! The cleaned file as it streams: the original's bytes with the plan written over them, up to where
//! the trailer starts.

use std::io::{self, Read, Seek, SeekFrom};

use super::MoviePlan;

/// The cleaned file ([`MoviePlan::reader`]): it reads the original and zeroes while it streams, and
/// stops at [`MoviePlan::cleaned_len`]. A file that ends before that is an error, never a short copy:
/// the plan's offsets no longer describe it.
pub struct CleanedMovie<'a, R> {
    plan: &'a MoviePlan,
    inner: R,
    pos: u64,
}

impl<'a, R> CleanedMovie<'a, R> {
    pub(super) fn new(plan: &'a MoviePlan, inner: R) -> Self {
        Self {
            plan,
            inner,
            pos: 0,
        }
    }
}

impl MoviePlan {
    /// Writes over `buf`, which holds the original's bytes from `at`, what the cleaning changes.
    fn write_over(&self, at: u64, buf: &mut [u8]) {
        let end = at + buf.len() as u64;
        let first = self.zero.partition_point(|r| r.end <= at);
        for r in self.zero[first..].iter().take_while(|r| r.start < end) {
            let from = (r.start.max(at) - at) as usize;
            let to = (r.end.min(end) - at) as usize;
            buf[from..to].fill(0);
        }
        let first = self.free.partition_point(|type_at| type_at + 4 <= at);
        for type_at in self.free[first..].iter().take_while(|t| **t < end) {
            // A read can end or start inside the four bytes.
            for (place, byte) in (*type_at..).zip(b"free") {
                if let Some(slot) = place.checked_sub(at).and_then(|i| buf.get_mut(i as usize)) {
                    *slot = *byte;
                }
            }
        }
    }
}

impl<R: Read> Read for CleanedMovie<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.plan.end.saturating_sub(self.pos);
        let n = usize::try_from(left).map_or(buf.len(), |left| left.min(buf.len()));
        if n == 0 {
            return Ok(0);
        }
        let got = self.inner.read(&mut buf[..n])?;
        if got == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.plan.write_over(self.pos, &mut buf[..got]);
        self.pos += got as u64;
        Ok(got)
    }
}

impl<R: Read + Seek> Seek for CleanedMovie<'_, R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let target = match to {
            SeekFrom::Start(at) => Some(at),
            // The cleaned file's end, not the original's.
            SeekFrom::End(by) => self.plan.end.checked_add_signed(by),
            SeekFrom::Current(by) => self.pos.checked_add_signed(by),
        }
        .ok_or(io::ErrorKind::InvalidInput)?;
        self.inner.seek(SeekFrom::Start(target))?;
        self.pos = target;
        Ok(target)
    }
}
