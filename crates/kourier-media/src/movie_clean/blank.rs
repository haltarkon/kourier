//! The table of what leaves a movie: from what the reader found, the bytes that are zeroed and the
//! boxes whose type becomes `free`. Nothing moves, so every chunk offset in the file stays true.
//!
//! | Where | What happens |
//! |---|---|
//! | Top level | Allow-list: the first `ftyp`, `moov`, `mdat`; everything else becomes `free`, a second `ftyp` and `uuid`'s extended type included |
//! | `mdat` | Every byte no kept sample names is zeroed: a removed track's samples, gaps, what a size-0 `mdat` swallowed |
//! | `moov`, `trak`, `mdia` children | Allow-list: `mvhd`, `trak`, `iods` / `tkhd`, `edts`, `mdia`, `tref`, `tapt` / `mdhd`, `hdlr`, `minf`, `elng`; the rest becomes `free` |
//! | Below that (`edts`, `tapt`, `minf`, `dinf`, `stbl`, sample entries, `wave`) | A deny-list: `udta`, `meta`, `uuid`, `free`, `skip`, `wide` become `free`, a null box is emptied. These levels hold what decoders need, so an unknown box stays, unread |
//! | A `trak` the reader removed | The whole box becomes `free`; its samples fall under the `mdat` row |
//! | A kept track's `tref` that names anything but a kept track, or does not parse | Becomes `free` |
//! | Every `mvhd`, a kept track's every `tkhd`, `mdhd` | Creation and modification time zero |
//! | `hdlr` in `mdia` and in `minf` | All behind the handler type zero: QuickTime's manufacturer and flags, the name |
//! | A sample entry | Its vendor zero; in a visual one the `compressorname` too |
//! | Every walked container | What follows its last box (1 to 7 bytes no walk reads) zero |
//! | `stsc`, `stsz`, `stz2`, `stco`, `co64`, a sound track's `stts` | What follows their entries zero |
//!
//! Named gaps: an unknown box below `mdia` or in a sample entry is opaque and stays, slack in a leaf
//! the plan does not parse stays, `ftyp`'s brands stay, a 4-bit `stz2` of an odd count keeps its last
//! low nibble, a `dref` entry keeps its version and flags.

use std::ops::Range;

use super::NotCleanable::{self, Odd};
use super::{Reading, merged, payload_of, tables, whole};
use crate::bmff::{BoxHeader, Boxes};
use crate::location::Bound;

/// What the cleaning writes over the file.
pub(super) struct Blanks {
    /// Sorted, merged.
    pub(super) zero: Vec<Range<u64>>,
    /// Sorted: where a box's type stands.
    pub(super) free: Vec<u64>,
}

pub(super) fn blanks(reading: &Reading) -> Result<Blanks, NotCleanable> {
    let mut table = Table {
        buf: &reading.buf,
        base: 0,
        quicktime: reading.quicktime,
        ids: TrackIds::of(reading)?,
        zero: Vec::new(),
        free: Vec::new(),
    };
    table.top_level(reading);
    table.base = reading.moov.payload;
    table.moov(reading)?;
    let Table { zero, mut free, .. } = table;
    free.sort_unstable();
    Ok(Blanks {
        zero: merged(zero),
        free,
    })
}

/// The track ids of the tracks kept and removed, sorted.
struct TrackIds {
    kept: Vec<u32>,
    removed: Vec<u32>,
}

impl TrackIds {
    fn of(reading: &Reading) -> Result<Self, NotCleanable> {
        let (mut kept, mut removed) = (Vec::new(), Vec::new());
        for track in &reading.tracks {
            let mut boxes = track.at.children().map_err(|Bound| Odd("box"))?;
            while let Some(b) = whole(&reading.buf, &mut boxes, "box")? {
                if b.typ == *b"tkhd"
                    && let Some(id) = tables::track_id(payload_of(&reading.buf, &b))
                {
                    if track.kept { &mut kept } else { &mut removed }.push(id);
                }
            }
        }
        kept.sort_unstable();
        removed.sort_unstable();
        Ok(Self { kept, removed })
    }

    /// Only a kept track, and one no removed track claims to be too.
    fn names_a_kept_track(&self, id: u32) -> bool {
        self.kept.binary_search(&id).is_ok() && self.removed.binary_search(&id).is_err()
    }
}

struct Table<'a> {
    /// The `moov`'s payload.
    buf: &'a [u8],
    /// What is added to a box's offsets for the file's: the `moov`'s payload, 0 at the top level.
    base: u64,
    quicktime: bool,
    ids: TrackIds,
    zero: Vec<Range<u64>>,
    free: Vec<u64>,
}

impl Table<'_> {
    fn zero(&mut self, from: u64, to: u64) {
        if from < to {
            self.zero.push(self.base + from..self.base + to);
        }
    }

    /// The box becomes `free`: its type is written over, all behind its size is zero, `uuid`'s
    /// extended type included. The walk does not go inside it.
    fn free_box(&mut self, b: &BoxHeader) {
        self.free.push(self.base + b.start + 4);
        let body = b.payload - if b.uuid.is_some() { 16 } else { 0 };
        self.zero(body, b.end);
    }

    /// The boxes `boxes` gives, each to `row`; what follows the last of them, up to `to`, is zero.
    fn walk(
        &mut self,
        mut boxes: Boxes,
        from: u64,
        to: u64,
        mut row: impl FnMut(&mut Self, &BoxHeader) -> Result<(), NotCleanable>,
    ) -> Result<(), NotCleanable> {
        let mut last = from;
        while let Some(b) = whole(self.buf, &mut boxes, "box")? {
            last = b.end;
            row(self, &b)?;
        }
        self.zero(last, to);
        Ok(())
    }

    /// The children of `parent`, starting `skip` bytes into its payload.
    fn inside(
        &mut self,
        parent: &BoxHeader,
        skip: u64,
        row: impl FnMut(&mut Self, &BoxHeader) -> Result<(), NotCleanable>,
    ) -> Result<(), NotCleanable> {
        let boxes = parent.children_after(skip).map_err(|Bound| Odd("box"))?;
        self.walk(boxes, parent.payload + skip, parent.end, row)
    }

    fn top_level(&mut self, reading: &Reading) {
        let mut ftyp = false;
        for b in &reading.top {
            match &b.typ {
                b"moov" => {}
                b"ftyp" if !ftyp => ftyp = true,
                b"mdat" => self.mdat(b, &reading.kept),
                _ => self.free_box(b),
            }
        }
    }

    /// `kept` is sorted and merged, and a range of it lies inside one `mdat`.
    fn mdat(&mut self, mdat: &BoxHeader, kept: &[Range<u64>]) {
        let first = kept.partition_point(|r| r.end <= mdat.payload);
        let mut at = mdat.payload;
        for r in kept[first..].iter().take_while(|r| r.start < mdat.end) {
            self.zero(at, r.start);
            at = r.end;
        }
        self.zero(at, mdat.end);
    }

    fn moov(&mut self, reading: &Reading) -> Result<(), NotCleanable> {
        let end = self.buf.len() as u64;
        self.walk(Boxes::top(end), 0, end, |t, b| {
            match &b.typ {
                b"mvhd" => t.times(b, tables::MVHD),
                // Tracks one by one below.
                b"trak" | b"iods" => {}
                _ => t.free_box(b),
            }
            Ok(())
        })?;
        for track in &reading.tracks {
            if track.kept {
                self.trak(&track.at, track.sound)?;
            } else {
                self.free_box(&track.at);
            }
        }
        Ok(())
    }

    fn trak(&mut self, trak: &BoxHeader, sound: bool) -> Result<(), NotCleanable> {
        self.inside(trak, 0, |t, b| match &b.typ {
            b"tkhd" => {
                t.times(b, tables::TKHD);
                Ok(())
            }
            b"mdia" => t.mdia(b, sound),
            b"edts" | b"tapt" => t.below(b),
            b"tref" => t.tref(b),
            _ => {
                t.free_box(b);
                Ok(())
            }
        })
    }

    fn mdia(&mut self, mdia: &BoxHeader, sound: bool) -> Result<(), NotCleanable> {
        self.inside(mdia, 0, |t, b| match &b.typ {
            b"mdhd" => {
                t.times(b, tables::MDHD);
                Ok(())
            }
            b"hdlr" => {
                t.hdlr(b);
                Ok(())
            }
            b"minf" => t.minf(b, sound),
            b"elng" => Ok(()),
            _ => {
                t.free_box(b);
                Ok(())
            }
        })
    }

    fn minf(&mut self, minf: &BoxHeader, sound: bool) -> Result<(), NotCleanable> {
        self.inside(minf, 0, |t, b| match &b.typ {
            b"dinf" => t.dinf(b),
            b"stbl" => t.stbl(b, sound),
            // QuickTime's data handler: its name names the writer.
            b"hdlr" => {
                t.hdlr(b);
                Ok(())
            }
            _ => {
                t.deny(b);
                Ok(())
            }
        })
    }

    fn dinf(&mut self, dinf: &BoxHeader) -> Result<(), NotCleanable> {
        self.inside(dinf, 0, |t, b| match &b.typ {
            // Its entries say "in this file" and hold nothing else: the reader has checked.
            b"dref" => t.inside(b, 8, |_, _| Ok(())),
            _ => {
                t.deny(b);
                Ok(())
            }
        })
    }

    fn stbl(&mut self, stbl: &BoxHeader, sound: bool) -> Result<(), NotCleanable> {
        self.inside(stbl, 0, |t, b| match &b.typ {
            b"stsd" => t.stsd(b, sound),
            b"stsc" | b"stsz" | b"stz2" | b"stco" | b"co64" => t.slack(b),
            b"stts" if sound => t.slack(b),
            _ => {
                t.deny(b);
                Ok(())
            }
        })
    }

    fn stsd(&mut self, stsd: &BoxHeader, sound: bool) -> Result<(), NotCleanable> {
        let version = payload_of(self.buf, stsd).first().copied().unwrap_or(0);
        self.inside(stsd, 8, |t, entry| t.entry(entry, sound, version))
    }

    /// A sample entry of a kept track. A `wave` is QuickTime's sound extension, walked too.
    fn entry(
        &mut self,
        entry: &BoxHeader,
        sound: bool,
        stsd_version: u8,
    ) -> Result<(), NotCleanable> {
        self.zero(
            entry.payload + tables::VENDOR.start,
            entry.payload + tables::VENDOR.end,
        );
        let at = if sound {
            let v = payload_of(self.buf, entry)
                .get(8..10)
                .ok_or(Odd("sample entry"))?;
            let version = u16::from_be_bytes([v[0], v[1]]);
            tables::audio_children_at(self.quicktime, stsd_version, version)?
        } else {
            self.zero(
                entry.payload + tables::COMPRESSOR_NAME.start,
                entry.payload + tables::COMPRESSOR_NAME.end,
            );
            tables::VISUAL_CHILDREN
        };
        self.inside(entry, at, |t, b| match &b.typ {
            b"wave" => t.below(b),
            _ => {
                t.deny(b);
                Ok(())
            }
        })
    }

    /// A known container with no row of its own: the deny-list over its children.
    fn below(&mut self, parent: &BoxHeader) -> Result<(), NotCleanable> {
        self.inside(parent, 0, |t, b| {
            t.deny(b);
            Ok(())
        })
    }

    /// Below the allow-lists: what never holds what a decoder needs goes; a null box ends its
    /// container (QuickTime's `wave`), and what it reaches over is zero.
    fn deny(&mut self, b: &BoxHeader) {
        match &b.typ {
            b"udta" | b"meta" | b"uuid" | b"free" | b"skip" | b"wide" => self.free_box(b),
            [0, 0, 0, 0] => self.zero(b.payload, b.end),
            _ => {}
        }
    }

    /// The times, and what a longer payload holds past its standard length (`whole`, per version):
    /// nothing a player reads, so it is zero too (review R-M1 LOW-1).
    fn times(&mut self, b: &BoxHeader, whole: [usize; 2]) {
        let payload = payload_of(self.buf, b);
        let times = tables::times(payload);
        self.zero(b.payload + times.start, b.payload + times.end);
        let standard = match payload.first() {
            Some(1) => whole[1],
            _ => whole[0],
        } as u64;
        self.zero(b.payload + standard, b.end);
    }

    fn hdlr(&mut self, b: &BoxHeader) {
        self.zero(b.payload + tables::HDLR_STAYS, b.end);
    }

    fn slack(&mut self, b: &BoxHeader) -> Result<(), NotCleanable> {
        let used = tables::used(&b.typ, payload_of(self.buf, b))?;
        self.zero(b.payload + used, b.end);
        Ok(())
    }

    /// A kept track's references: all of them to kept tracks, or the box goes.
    fn tref(&mut self, tref: &BoxHeader) -> Result<(), NotCleanable> {
        if self.names_only_kept_tracks(tref) {
            self.inside(tref, 0, |_, _| Ok(()))
        } else {
            self.free_box(tref);
            Ok(())
        }
    }

    fn names_only_kept_tracks(&self, tref: &BoxHeader) -> bool {
        let Ok(mut boxes) = tref.children() else {
            return false;
        };
        loop {
            match whole(self.buf, &mut boxes, "box") {
                Ok(Some(kind)) => {
                    let (ids, rest) = payload_of(self.buf, &kind).as_chunks::<4>();
                    let named = |id: &[u8; 4]| self.ids.names_a_kept_track(u32::from_be_bytes(*id));
                    if !rest.is_empty() || !ids.iter().all(named) {
                        return false;
                    }
                }
                Ok(None) => return true,
                Err(_) => return false,
            }
        }
    }
}
