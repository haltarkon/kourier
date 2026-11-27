//! Cleaning an ISO-BMFF movie for sending (M1, docs/architecture.md §5.8.1). THE INVARIANT: every
//! byte that leaves is `ftyp`, the kept structure of `moov`, a sample of a kept track, or zero.
//!
//! [`plan_movie_clean`] reads the file's structure and refuses, before a first byte could be
//! copied, everything that invariant cannot be proved for. A refusal is safe in every case: the
//! caller asks (a location was found) or sends the file as it is (none was). What it answers is the
//! table of [`blank`]: the bytes that are zeroed and the boxes whose type becomes `free`, nothing
//! moves, so every offset in the file stays true. [`MoviePlan::reader`] applies it while the file is
//! streamed and stops where the trailer starts: that is the only change of size.
//!
//! The plan looks at its own result, as [`crate::clean_still`] does: anything but
//! [`Look::None`] is a failed clean (`located`, `look`, or the clock), so a plan whose result still
//! looks located is never returned. That is what stops a `vide` track with a telemetry sample
//! entry, which keeps its handler and so stays.
//!
//! Two passes. The first walks the top level to the first invalid or cut box: that box and all
//! after it are the trailer (Samsung's, for one), never read, dropped from the result; every box
//! before it gets the normal rows, so a valid `moof` or second `moov` there refuses. The second
//! reads the `moov` whole and walks it: a track whose `mdia/hdlr` says `vide` or `soun` is kept,
//! and only a kept track's tables are read, so a removed track's cannot refuse or misdirect
//! anything. A kept range at or past the trailer refuses.
//!
//! The refusals, each a fixed word ([`NotCleanable::reason`]): the first box not in
//! [`ISO_FIRST`] ([`NotCleanable::NotMovie`]); `ftyp` over [`FTYP_MAX`] or too short; no `moov`,
//! two `moov`, `moov` over [`MOOV_MAX`]; more than [`HEADERS_MAX`] top-level boxes (`boxes`, every
//! box counts); `moof`, `mvex`, `cmov`; a cut, overflowing or too-short box inside a walked
//! container of `moov`; no kept track; a track whose `hdlr` cannot be told; a kept track with a
//! missing, short or unknown-version `tkhd` or `mdhd` (and the same `mvhd`), with a missing or
//! broken `hdlr`, `stsd`, `stsc`, `stsz`, `stz2`, `stco`, `co64`, or a broken sample entry, with a
//! `dref` that is not self-contained, with two of a table; `stsc` out of order; samples that do
//! not add up; a kept chunk outside an `mdat`; an offset that overflows; more than
//! [`KEPT_CHUNKS_MAX`] kept chunks; `saio`, `encv`, `enca` in a kept track; a kept `soun` track
//! with a broken or missing `stts`, or in the shape of legacy uncompressed sound (critic H1: a
//! non-zero uniform `stsz` and every `stts` run of duration 1, where the size may not be the
//! bytes per frame: sizing by it would zero real audio); a cut or invalid box in a kept `edts` or
//! `tapt`; a read that fails; the clock ([`NotCleanable::Clock`]).
//!
//! What it costs: a top-level walk of at most [`HEADERS_MAX`] boxes, one read of at most
//! [`MOOV_MAX`], then work and lists bound by that buffer: at most 100,000 top-level headers, what
//! a 16 MiB `moov` holds and 1,000,000 kept chunks. No allocation follows a length before it is
//! checked against those bounds. An import passes a clock that never moves: the counts bound it.
//! The `moov`'s buffer does not outlive the plan: what stays is the table.

use std::fmt;
use std::io::SeekFrom;
use std::ops::Range;
use std::time::Duration;

use crate::bmff::{BoxHeader, Boxes};
use crate::location::{
    Bound, Bytes, HEADERS_MAX, ISO_FIRST, Look, ReadSeek, Slice, TIME_MAX, look_clocked_why,
};

mod blank;
mod tables;
mod view;

use NotCleanable::Odd;
use tables::{Offsets, Sizes, Times};
pub use view::CleanedMovie;

/// A `ftyp` box over this many bytes is refused: it is kept whole, so this bounds what can stay.
pub(crate) const FTYP_MAX: u64 = 4 << 10;
/// A `moov` box over this many bytes is refused without being read.
pub(crate) const MOOV_MAX: u64 = 16 << 20;
/// More kept chunks than this, over all kept tracks, are refused.
pub(crate) const KEPT_CHUNKS_MAX: u64 = 1_000_000;
/// One read of the `moov` is at most this many bytes, so the clock is looked at between them.
const READ_PIECE: usize = 1 << 20;
/// A kept `hdlr`'s payload holds at least this: version and flags, component type, handler type,
/// and the 12 reserved bytes.
const HDLR_MIN: usize = 24;

/// Why a movie cannot be cleaned. Log-safe: a fixed word, never a byte of the input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NotCleanable {
    /// The first box is none a movie starts with: an MKV, a WebM, an AVI, anything else.
    #[error("not an ISO-BMFF movie")]
    NotMovie,
    /// An ISO-BMFF movie this build does not clean; the word says what about it.
    #[error("an ISO-BMFF movie this build does not clean: {0}")]
    Odd(&'static str),
    /// The walk passed [`TIME_MAX`]. Apart from [`NotCleanable::Odd`], so the plan's caller can
    /// tell a slow disk from a file that will never be cleaned.
    #[error("the movie was not read within its time")]
    Clock,
}

impl NotCleanable {
    /// The reason as a fixed log word.
    pub const fn reason(&self) -> &'static str {
        match self {
            Self::NotMovie => "not a movie",
            Self::Odd(word) => word,
            Self::Clock => "clock",
        }
    }
}

/// What [`plan_movie_clean`] answers for a movie it can clean: the table of what leaves.
pub struct MoviePlan {
    /// The bytes that are zeroed: sorted, merged.
    zero: Vec<Range<u64>>,
    /// Where a box's type becomes `free`: sorted.
    free: Vec<u64>,
    /// Where the trailer starts: the cleaned file's length.
    end: u64,
}

impl MoviePlan {
    /// The cleaned file's length: the original's without its trailer.
    pub fn cleaned_len(&self) -> u64 {
        self.end
    }

    /// The cleaned file, read from `r`, which must stand at the original's first byte (the plan
    /// leaves the reader anywhere: rewind it first).
    pub fn reader<R>(&self, r: R) -> CleanedMovie<'_, R> {
        CleanedMovie::new(self, r)
    }
}

impl fmt::Debug for MoviePlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Lengths only.
        f.debug_struct("MoviePlan")
            .field("zero", &self.zero.len())
            .field("free", &self.free.len())
            .field("end", &self.end)
            .finish()
    }
}

/// What the reader found.
struct Reading {
    /// Every top-level box before the trailer, in file order; at most [`HEADERS_MAX`].
    top: Vec<BoxHeader>,
    /// The `moov` box.
    moov: BoxHeader,
    /// The `moov`'s payload. Offsets of [`Track::at`] are from its first byte.
    buf: Vec<u8>,
    /// Every `trak` in the `moov`.
    tracks: Vec<Track>,
    /// The bytes of the file that kept samples name: sorted, merged, inside `mdat` payloads.
    kept: Vec<Range<u64>>,
    /// The file is QuickTime's (no `ftyp`, or its major brand is `qt  `).
    quicktime: bool,
    /// Where the trailer starts: the end of the last valid top-level box.
    end: u64,
}

/// One `trak` of the `moov`.
struct Track {
    /// The box, in offsets of [`Reading::buf`].
    at: BoxHeader,
    /// Its handler is `vide` or `soun`.
    kept: bool,
    /// Its handler is `soun`.
    sound: bool,
}

/// Reads the first `len` bytes of `r` as a movie and answers whether it can be cleaned (the module
/// doc has the rules). `elapsed` says how long the plan has taken so far; past [`TIME_MAX`] it
/// ends in [`NotCleanable::Clock`]. Nothing is read at or past `len`. The reader's position
/// afterwards is unspecified. A plan whose result does not look clean is never returned.
pub fn plan_movie_clean(
    r: &mut dyn ReadSeek,
    len: u64,
    elapsed: &mut dyn FnMut() -> Duration,
) -> Result<MoviePlan, NotCleanable> {
    let reading = read_movie(&mut *r, len, &mut *elapsed)?;
    let plan = unlooked(&reading)?;
    drop(reading);
    let (answer, why) = look_clocked_why(&mut plan.reader(&mut *r), plan.end, &mut *elapsed);
    match answer {
        Look::None => Ok(plan),
        Look::Found(_) => Err(Odd("located")),
        Look::Unreadable if why.is_some_and(|w| w.time) => Err(NotCleanable::Clock),
        Look::Unreadable => Err(Odd("look")),
    }
}

/// The table of what the reader found, before its result is looked at.
fn unlooked(reading: &Reading) -> Result<MoviePlan, NotCleanable> {
    let blanks = blank::blanks(reading)?;
    Ok(MoviePlan {
        zero: blanks.zero,
        free: blanks.free,
        end: reading.end,
    })
}

/// The file's structure, and every refusal that does not need the table.
fn read_movie(
    r: &mut dyn ReadSeek,
    len: u64,
    elapsed: &mut dyn FnMut() -> Duration,
) -> Result<Reading, NotCleanable> {
    if len < 8 {
        return Err(NotCleanable::NotMovie);
    }
    let mut src = Source {
        r,
        len,
        elapsed,
        failed: None,
    };
    let mut head = [0; 8];
    src.fill(0, &mut head)?;
    if !ISO_FIRST.iter().any(|first| first[..] == head[4..]) {
        return Err(NotCleanable::NotMovie);
    }
    let top = walk_top(&mut src)?;
    let buf = read_payload(&mut src, &top.moov)?;
    let mut walk = MoovWalk {
        buf: &buf,
        quicktime: top.quicktime,
        mdats: top
            .boxes
            .iter()
            .filter(|b| b.typ == *b"mdat")
            .map(|b| b.payload..b.end)
            .collect(),
        trailer: (top.end < len).then_some(top.end),
        chunks: 0,
        kept: Vec::new(),
        tracks: Vec::new(),
    };
    walk.moov()?;
    let (tracks, kept) = (walk.tracks, merged(walk.kept));
    Ok(Reading {
        top: top.boxes,
        moov: top.moov,
        buf,
        tracks,
        kept,
        quicktime: top.quicktime,
        end: top.end,
    })
}

/// The file: no read budget (a movie's top level is many small reads, and the counts bound them),
/// the clock before each read.
struct Source<'a> {
    r: &'a mut dyn ReadSeek,
    len: u64,
    elapsed: &'a mut dyn FnMut() -> Duration,
    /// Why the last read failed: the walker only sees [`Bound`], which for it also means a box
    /// that does not fit, and that one is a trailer.
    failed: Option<NotCleanable>,
}

impl Source<'_> {
    /// Fills `buf` from `off`.
    fn fill(&mut self, off: u64, buf: &mut [u8]) -> Result<(), NotCleanable> {
        if (self.elapsed)() > TIME_MAX {
            return Err(NotCleanable::Clock);
        }
        self.r
            .seek(SeekFrom::Start(off))
            .and_then(|_| self.r.read_exact(buf))
            .map_err(|_| Odd("read"))
    }
}

impl Bytes for Source<'_> {
    fn len(&self) -> u64 {
        self.len
    }

    fn read(&mut self, off: u64, n: usize) -> Result<Vec<u8>, Bound> {
        match off.checked_add(n as u64) {
            Some(end) if end <= self.len => {}
            _ => return Err(Bound),
        }
        let mut buf = vec![0; n];
        match self.fill(off, &mut buf) {
            Ok(()) => Ok(buf),
            Err(why) => {
                self.failed = Some(why);
                Err(Bound)
            }
        }
    }
}

/// What the top level holds.
struct Top {
    boxes: Vec<BoxHeader>,
    moov: BoxHeader,
    quicktime: bool,
    end: u64,
}

/// The first pass: every top-level box up to the first invalid or cut one (critic M5).
fn walk_top(src: &mut Source<'_>) -> Result<Top, NotCleanable> {
    let mut walk = Boxes::top(src.len);
    let mut boxes = Vec::new();
    let (mut moov, mut major, mut end) = (None, None, 0);
    loop {
        let b = match walk.next(src) {
            Ok(Some(b)) if !b.cut => b,
            Ok(None) => break,
            Ok(Some(_)) | Err(Bound) => match src.failed.take() {
                Some(why) => return Err(why),
                None => break,
            },
        };
        // Before anything is stored (critic H2): `free`, `skip` and `mdat` count too.
        if boxes.len() >= HEADERS_MAX as usize {
            return Err(Odd("boxes"));
        }
        match &b.typ {
            b"moof" => return Err(Odd("moof")),
            b"moov" if moov.is_some() => return Err(Odd("two moov")),
            b"moov" => moov = Some(b),
            b"ftyp" => {
                if b.end - b.start > FTYP_MAX || b.payload_len() < 8 {
                    return Err(Odd("ftyp"));
                }
                if major.is_none() {
                    let mut brand = [0; 4];
                    src.fill(b.payload, &mut brand)?;
                    major = Some(brand);
                }
            }
            _ => {}
        }
        end = b.end;
        boxes.push(b);
    }
    let moov = moov.ok_or(Odd("no moov"))?;
    if moov.end - moov.start > MOOV_MAX {
        return Err(Odd("moov size"));
    }
    Ok(Top {
        boxes,
        moov,
        quicktime: major.is_none_or(|brand| brand == *b"qt  "),
        end,
    })
}

/// A box's payload, whole, in reads of at most [`READ_PIECE`].
fn read_payload(src: &mut Source<'_>, b: &BoxHeader) -> Result<Vec<u8>, NotCleanable> {
    let n = usize::try_from(b.payload_len()).map_err(|_| Odd("moov size"))?;
    let mut buf = vec![0; n];
    let mut at = b.payload;
    for piece in buf.chunks_mut(READ_PIECE) {
        src.fill(at, piece)?;
        at += piece.len() as u64;
    }
    Ok(buf)
}

/// The next box of a walk inside the `moov`, whole: a cut or invalid one refuses with `word`.
fn whole(
    buf: &[u8],
    walk: &mut Boxes,
    word: &'static str,
) -> Result<Option<BoxHeader>, NotCleanable> {
    match walk.next(&mut Slice(buf)) {
        Ok(Some(b)) if b.cut => Err(Odd(word)),
        Ok(found) => Ok(found),
        Err(Bound) => Err(Odd(word)),
    }
}

/// A box's payload in the `moov`'s buffer (its offsets are the buffer's, checked by the walk that
/// found it).
fn payload_of<'a>(buf: &'a [u8], b: &BoxHeader) -> &'a [u8] {
    let (Ok(from), Ok(to)) = (usize::try_from(b.payload), usize::try_from(b.end)) else {
        return &[];
    };
    buf.get(from..to).unwrap_or(&[])
}

/// Remembers the one box of a kind: with two, which of them a player takes is not known.
fn once(slot: &mut Option<BoxHeader>, b: BoxHeader) -> Result<(), NotCleanable> {
    if slot.replace(b).is_some() {
        return Err(Odd("tables"));
    }
    Ok(())
}

/// Sorted and merged.
fn merged(mut ranges: Vec<Range<u64>>) -> Vec<Range<u64>> {
    ranges.sort_unstable_by_key(|r| r.start);
    let mut out: Vec<Range<u64>> = Vec::new();
    for r in ranges {
        match out.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => out.push(r),
        }
    }
    out
}

/// What a kept track is kept for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Handler {
    Video,
    Sound,
}

/// The second pass: the `moov`'s payload, its tracks, the kept tracks' tables.
struct MoovWalk<'a> {
    buf: &'a [u8],
    quicktime: bool,
    /// The `mdat` payloads before the trailer, in file order.
    mdats: Vec<Range<u64>>,
    /// Where a trailer starts, when the file has one.
    trailer: Option<u64>,
    /// Kept chunks so far, over all tracks.
    chunks: u64,
    kept: Vec<Range<u64>>,
    tracks: Vec<Track>,
}

impl<'a> MoovWalk<'a> {
    fn payload(&self, b: &BoxHeader) -> &'a [u8] {
        payload_of(self.buf, b)
    }

    fn moov(&mut self) -> Result<(), NotCleanable> {
        let mut mvhd = Times::default();
        let mut walk = Boxes::top(self.buf.len() as u64);
        while let Some(b) = whole(self.buf, &mut walk, "box")? {
            match &b.typ {
                b"mvhd" => mvhd.saw(self.payload(&b), tables::MVHD),
                b"trak" => {
                    let handler = self.trak(&b)?;
                    self.tracks.push(Track {
                        at: b,
                        kept: handler.is_some(),
                        sound: handler == Some(Handler::Sound),
                    });
                }
                b"cmov" => return Err(Odd("cmov")),
                b"mvex" => return Err(Odd("mvex")),
                _ => {}
            }
        }
        mvhd.check("mvhd")?;
        if !self.tracks.iter().any(|t| t.kept) {
            return Err(Odd("no track"));
        }
        Ok(())
    }

    /// A track, and the handler it is kept for (`None`: it is removed). Its own and its `mdia`'s
    /// children are walked whichever it is, to find the one `hdlr`; a removed track is read no
    /// further.
    fn trak(&mut self, trak: &BoxHeader) -> Result<Option<Handler>, NotCleanable> {
        let (mut tkhd, mut mdia) = (Times::default(), None);
        let mut walk = trak.children().map_err(|Bound| Odd("box"))?;
        while let Some(b) = whole(self.buf, &mut walk, "box")? {
            match &b.typ {
                b"tkhd" => tkhd.saw(self.payload(&b), tables::TKHD),
                b"mdia" => once(&mut mdia, b)?,
                _ => {}
            }
        }
        let mdia = mdia.ok_or(Odd("hdlr"))?;
        let (mut mdhd, mut hdlr, mut minf) = (Times::default(), None, None);
        let mut walk = mdia.children().map_err(|Bound| Odd("box"))?;
        while let Some(b) = whole(self.buf, &mut walk, "box")? {
            match &b.typ {
                b"mdhd" => mdhd.saw(self.payload(&b), tables::MDHD),
                b"hdlr" => once(&mut hdlr, b)?,
                b"minf" => once(&mut minf, b)?,
                _ => {}
            }
        }
        let hdlr = self.payload(&hdlr.ok_or(Odd("hdlr"))?);
        let handler = match hdlr.get(8..12).ok_or(Odd("hdlr"))? {
            b"vide" => Handler::Video,
            b"soun" => Handler::Sound,
            _ => return Ok(None),
        };
        if hdlr.len() < HDLR_MIN {
            return Err(Odd("hdlr"));
        }
        tkhd.check("tkhd")?;
        mdhd.check("mdhd")?;
        self.kept_track(&minf.ok_or(Odd("stbl"))?, handler == Handler::Sound)?;
        Ok(Some(handler))
    }

    /// A kept track's `minf`: every table, and the bytes its samples name.
    fn kept_track(&mut self, minf: &BoxHeader, sound: bool) -> Result<(), NotCleanable> {
        let (mut dinf, mut stbl) = (None, None);
        let mut walk = minf.children().map_err(|Bound| Odd("box"))?;
        while let Some(b) = whole(self.buf, &mut walk, "box")? {
            match &b.typ {
                b"dinf" => once(&mut dinf, b)?,
                b"stbl" => once(&mut stbl, b)?,
                _ => {}
            }
        }
        self.self_contained(&dinf.ok_or(Odd("dref"))?)?;
        let (mut stsd, mut stts, mut stsc, mut sizes, mut offsets) = (None, None, None, None, None);
        let mut walk = stbl
            .ok_or(Odd("stbl"))?
            .children()
            .map_err(|Bound| Odd("box"))?;
        while let Some(b) = whole(self.buf, &mut walk, "box")? {
            match &b.typ {
                b"stsd" => once(&mut stsd, b)?,
                b"stts" => once(&mut stts, b)?,
                b"stsc" => once(&mut stsc, b)?,
                b"stsz" | b"stz2" => once(&mut sizes, b)?,
                b"stco" | b"co64" => once(&mut offsets, b)?,
                b"saio" => return Err(Odd("saio")),
                _ => {}
            }
        }
        self.sample_entries(&stsd.ok_or(Odd("stsd"))?, sound)?;
        let runs = tables::stsc(self.payload(&stsc.ok_or(Odd("stsc"))?))?;
        let sizes = sizes.ok_or(Odd("stsz"))?;
        let sizes = match &sizes.typ {
            b"stz2" => tables::stz2(self.payload(&sizes))?,
            _ => tables::stsz(self.payload(&sizes))?,
        };
        let offsets = offsets.ok_or(Odd("stco"))?;
        let offsets = match &offsets.typ {
            b"co64" => Offsets::co64(self.payload(&offsets))?,
            _ => Offsets::stco(self.payload(&offsets))?,
        };
        if sound {
            tables::sound_is_sized(self.payload(&stts.ok_or(Odd("stts"))?), &sizes)?;
        }
        self.chunks += offsets.count();
        if self.chunks > KEPT_CHUNKS_MAX {
            return Err(Odd("chunks"));
        }
        self.keep_chunks(runs, &sizes, &offsets)
    }

    /// Every chunk of a kept track must lie inside one `mdat`, before the trailer.
    fn keep_chunks(
        &mut self,
        runs: &[[u8; 12]],
        sizes: &Sizes<'_>,
        offsets: &Offsets<'_>,
    ) -> Result<(), NotCleanable> {
        let (mdats, trailer, kept) = (&self.mdats, self.trailer, &mut self.kept);
        tables::each_chunk(runs, sizes, offsets, |start, end| {
            // A chunk of no bytes names nothing, wherever it says it is.
            if start == end {
                return Ok(());
            }
            if trailer.is_some_and(|at| end > at) {
                return Err(Odd("trailer"));
            }
            let after = mdats.partition_point(|m| m.start <= start);
            let inside = after
                .checked_sub(1)
                .and_then(|i| mdats.get(i))
                .is_some_and(|m| end <= m.end);
            if !inside {
                return Err(Odd("outside mdat"));
            }
            kept.push(start..end);
            Ok(())
        })
    }

    /// A `dinf`'s `dref`: every entry must say "in this file" and hold nothing else. An entry that
    /// does not means the track's chunks are elsewhere, and its text is a path.
    fn self_contained(&self, dinf: &BoxHeader) -> Result<(), NotCleanable> {
        let mut dref = None;
        let mut walk = dinf.children().map_err(|Bound| Odd("dref"))?;
        while let Some(b) = whole(self.buf, &mut walk, "dref")? {
            if b.typ == *b"dref" {
                once(&mut dref, b)?;
            }
        }
        let dref = dref.ok_or(Odd("dref"))?;
        let count = tables::entry_count(self.payload(&dref), "dref")?;
        let mut walk = dref.children_after(8).map_err(|Bound| Odd("dref"))?;
        let mut seen = 0;
        while let Some(entry) = whole(self.buf, &mut walk, "dref")? {
            seen += 1;
            match self.payload(&entry) {
                [_, _, _, flags] if flags & 1 == 1 => {}
                _ => return Err(Odd("dref")),
            }
        }
        if seen == 0 || seen != count {
            return Err(Odd("dref"));
        }
        Ok(())
    }

    /// A kept track's sample descriptions: each entry's children must parse.
    fn sample_entries(&self, stsd: &BoxHeader, sound: bool) -> Result<(), NotCleanable> {
        let payload = self.payload(stsd);
        let count = tables::entry_count(payload, "stsd")?;
        let version = payload.first().copied().ok_or(Odd("stsd"))?;
        let mut walk = stsd.children_after(8).map_err(|Bound| Odd("stsd"))?;
        let mut seen = 0;
        while let Some(entry) = whole(self.buf, &mut walk, "stsd")? {
            seen += 1;
            if matches!(&entry.typ, b"encv" | b"enca") {
                return Err(Odd("encrypted"));
            }
            let at = if sound {
                let fixed = self.payload(&entry);
                let v = fixed.get(8..10).ok_or(Odd("sample entry"))?;
                tables::audio_children_at(
                    self.quicktime,
                    version,
                    u16::from_be_bytes([v[0], v[1]]),
                )?
            } else {
                tables::VISUAL_CHILDREN
            };
            self.entry_children(&entry, at)?;
        }
        if seen == 0 || seen != count {
            return Err(Odd("stsd"));
        }
        Ok(())
    }

    /// The boxes after an entry's fixed fields, and inside a `wave` (QuickTime's sound extension,
    /// whose null box and a tail of 1 to 7 bytes are legal: the walk takes both).
    fn entry_children(&self, entry: &BoxHeader, at: u64) -> Result<(), NotCleanable> {
        const WORD: &str = "sample entry";
        let mut walk = entry.children_after(at).map_err(|Bound| Odd(WORD))?;
        while let Some(child) = whole(self.buf, &mut walk, WORD)? {
            if child.typ == *b"wave" {
                let mut inner = child.children().map_err(|Bound| Odd(WORD))?;
                while whole(self.buf, &mut inner, WORD)?.is_some() {}
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod oracle;
#[cfg(test)]
mod tests;
