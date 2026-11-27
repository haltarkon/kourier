//! The leaves of a kept track, read straight from the `moov`'s buffer: the layouts of its boxes and
//! which bytes of the file its samples name.
//!
//! Nothing here allocates or loops by a length before that length is checked against the bytes in
//! the buffer: a table is cut to its count by [`slice::get`], and a table's slack is not read ([`used`]
//! says where it starts, the cleaner zeroes it). A uniform `stsz` costs a multiplication per chunk,
//! whatever the file says it counts.

use std::ops::Range;

use super::NotCleanable::{self, Odd};

// Table entries the cleaner has visited on this thread, counted in test builds only (critic M8: a
// test asserts a bound on the work, never on the wall clock).
#[cfg(test)]
thread_local! {
    pub(super) static VISITED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Counts `n` visited table entries (test builds).
#[cfg(test)]
fn visit(n: u64) {
    VISITED.with(|v| v.set(v.get().saturating_add(n)));
}

#[cfg(not(test))]
fn visit(_: u64) {}

/// The whole payload of `mvhd` in versions 0 and 1 (version and flags included).
pub(super) const MVHD: [usize; 2] = [100, 112];
/// The same of `tkhd`.
pub(super) const TKHD: [usize; 2] = [84, 96];
/// The same of `mdhd`.
pub(super) const MDHD: [usize; 2] = [24, 36];

/// In a `hdlr`'s payload, what stays: version and flags, component type, handler type. What follows
/// is QuickTime's manufacturer, its flags and mask (zero in ISO) and the name.
pub(super) const HDLR_STAYS: u64 = 12;
/// A sample entry's vendor in its payload, visual and audio (QuickTime; reserved in ISO).
pub(super) const VENDOR: Range<u64> = 12..16;
/// A visual sample entry's 32-byte `compressorname` in its payload.
pub(super) const COMPRESSOR_NAME: Range<u64> = 42..74;

/// Where a visual sample entry's children start in its payload.
pub(super) const VISUAL_CHILDREN: u64 = 78;
/// The same of an audio sample entry, ISO's and QuickTime's version 0.
const AUDIO_CHILDREN: u64 = 28;
/// The same of a QuickTime sound description, version 1.
const QUICKTIME_V1_CHILDREN: u64 = 44;
/// The same of a QuickTime sound description, version 2.
const QUICKTIME_V2_CHILDREN: u64 = 64;

/// Where an audio entry's children start: QuickTime's layout in a QuickTime file, and when `stsd`
/// is version 0 and the entry's version above 0 (ISO only writes that with a version 1 `stsd`).
/// From memory of FFmpeg's `mov_parse_stsd_audio`; a wrong pick fails to parse and refuses, it
/// cannot damage anything.
pub(super) fn audio_children_at(
    quicktime: bool,
    stsd_version: u8,
    entry_version: u16,
) -> Result<u64, NotCleanable> {
    if !quicktime && stsd_version != 0 {
        return Ok(AUDIO_CHILDREN);
    }
    match entry_version {
        0 => Ok(AUDIO_CHILDREN),
        1 => Ok(QUICKTIME_V1_CHILDREN),
        2 => Ok(QUICKTIME_V2_CHILDREN),
        _ => Err(Odd("sample entry")),
    }
}

/// Every occurrence of a box that holds times (critic M4): at least one, and each with times this
/// build knows how to zero, or nothing says the recording time is gone.
#[derive(Default)]
pub(super) struct Times {
    seen: bool,
    broken: bool,
}

impl Times {
    /// One occurrence, with its payload and its whole sizes per version.
    pub(super) fn saw(&mut self, payload: &[u8], whole: [usize; 2]) {
        self.seen = true;
        let fits = match payload.first() {
            Some(0) => payload.len() >= whole[0],
            Some(1) => payload.len() >= whole[1],
            _ => false,
        };
        self.broken |= !fits;
    }

    pub(super) fn check(&self, word: &'static str) -> Result<(), NotCleanable> {
        if self.seen && !self.broken {
            Ok(())
        } else {
            Err(Odd(word))
        }
    }
}

/// The creation and modification time of a whole `mvhd`, `tkhd` or `mdhd` ([`Times`] has checked its
/// version): 32 bits each in version 0, 64 in version 1.
pub(super) fn times(payload: &[u8]) -> Range<u64> {
    match payload.first() {
        Some(1) => 4..20,
        _ => 4..12,
    }
}

/// A `tkhd`'s track id, when the box is long enough to hold one and of a known version.
pub(super) fn track_id(payload: &[u8]) -> Option<u32> {
    let at = match payload.first() {
        Some(0) => 12,
        Some(1) => 20,
        _ => return None,
    };
    let id = payload.get(at..at + 4)?;
    Some(u32::from_be_bytes([id[0], id[1], id[2], id[3]]))
}

/// A FullBox's entry count: version and flags, then 32 bits.
pub(super) fn entry_count(payload: &[u8], word: &'static str) -> Result<u32, NotCleanable> {
    let (head, _) = payload.split_first_chunk::<8>().ok_or(Odd(word))?;
    Ok(u32::from_be_bytes([head[4], head[5], head[6], head[7]]))
}

/// A table box: version 0, an entry count, then that many entries of `N` bytes; what follows them
/// is slack.
fn table<'a, const N: usize>(
    payload: &'a [u8],
    word: &'static str,
) -> Result<&'a [[u8; N]], NotCleanable> {
    let count = entry_count(payload, word)?;
    let (head, rest) = payload.split_at_checked(8).ok_or(Odd(word))?;
    if head[0] != 0 {
        return Err(Odd(word));
    }
    let count = usize::try_from(count).map_err(|_| Odd(word))?;
    rest.as_chunks::<N>().0.get(..count).ok_or(Odd(word))
}

/// How many bytes of a leaf the plan parses its entries take: what follows them is slack.
pub(super) fn used(typ: &[u8; 4], payload: &[u8]) -> Result<u64, NotCleanable> {
    fn entries<const N: usize>(payload: &[u8], word: &'static str) -> Result<u64, NotCleanable> {
        Ok(8 + (table::<N>(payload, word)?.len() * N) as u64)
    }
    match typ {
        b"stsc" => entries::<12>(payload, "stsc"),
        b"stts" => entries::<8>(payload, "stts"),
        b"stco" => entries::<4>(payload, "stco"),
        b"co64" => entries::<8>(payload, "co64"),
        b"stsz" => stsz(payload).map(|s| 12 + s.table_len()),
        b"stz2" => stz2(payload).map(|s| 12 + s.table_len()),
        _ => Ok(payload.len() as u64),
    }
}

/// The `stsc` runs, checked: `first_chunk` starts at 1 and only rises, every run has samples.
pub(super) fn stsc(payload: &[u8]) -> Result<&[[u8; 12]], NotCleanable> {
    let runs = table::<12>(payload, "stsc")?;
    let mut last = 0;
    for (i, run) in runs.iter().enumerate() {
        let first = first_chunk(run);
        if first <= last || (i == 0 && first != 1) {
            return Err(Odd("stsc order"));
        }
        if samples_per_chunk(run) == 0 {
            return Err(Odd("stsc"));
        }
        last = first;
    }
    Ok(runs)
}

fn first_chunk(run: &[u8; 12]) -> u32 {
    u32::from_be_bytes([run[0], run[1], run[2], run[3]])
}

fn samples_per_chunk(run: &[u8; 12]) -> u32 {
    u32::from_be_bytes([run[4], run[5], run[6], run[7]])
}

/// The sample sizes of a track.
pub(super) enum Sizes<'a> {
    /// `stsz`: one size for every sample.
    Uniform { size: u32, count: u32 },
    /// `stsz`: a size per sample.
    Each(&'a [[u8; 4]]),
    /// `stz2` with 16-bit sizes.
    Sixteen(&'a [[u8; 2]]),
    /// `stz2` with 8-bit sizes.
    Eight(&'a [u8]),
    /// `stz2` with 4-bit sizes, the high nibble first.
    Four { count: u32, nibbles: &'a [u8] },
}

/// A `stsz`: version 0, a uniform size, a count, and a size per sample when the uniform one is 0.
pub(super) fn stsz(payload: &[u8]) -> Result<Sizes<'_>, NotCleanable> {
    let (head, rest) = payload.split_first_chunk::<12>().ok_or(Odd("stsz"))?;
    if head[0] != 0 {
        return Err(Odd("stsz"));
    }
    let size = u32::from_be_bytes([head[4], head[5], head[6], head[7]]);
    let count = u32::from_be_bytes([head[8], head[9], head[10], head[11]]);
    if size != 0 {
        return Ok(Sizes::Uniform { size, count });
    }
    let n = usize::try_from(count).map_err(|_| Odd("stsz"))?;
    let each = rest.as_chunks::<4>().0.get(..n).ok_or(Odd("stsz"))?;
    Ok(Sizes::Each(each))
}

/// A `stz2`: version 0, 3 reserved bytes, a field size of 4, 8 or 16 bits, a count, the sizes.
pub(super) fn stz2(payload: &[u8]) -> Result<Sizes<'_>, NotCleanable> {
    let (head, rest) = payload.split_first_chunk::<12>().ok_or(Odd("stz2"))?;
    if head[0] != 0 {
        return Err(Odd("stz2"));
    }
    let count = u32::from_be_bytes([head[8], head[9], head[10], head[11]]);
    let n = usize::try_from(count).map_err(|_| Odd("stz2"))?;
    match head[7] {
        16 => Ok(Sizes::Sixteen(
            rest.as_chunks::<2>().0.get(..n).ok_or(Odd("stz2"))?,
        )),
        8 => Ok(Sizes::Eight(rest.get(..n).ok_or(Odd("stz2"))?)),
        4 => Ok(Sizes::Four {
            count,
            nibbles: rest.get(..n.div_ceil(2)).ok_or(Odd("stz2"))?,
        }),
        _ => Err(Odd("stz2")),
    }
}

impl Sizes<'_> {
    /// How many samples the table says the track has.
    pub(super) fn count(&self) -> u64 {
        match self {
            Self::Uniform { count, .. } | Self::Four { count, .. } => u64::from(*count),
            Self::Each(t) => t.len() as u64,
            Self::Sixteen(t) => t.len() as u64,
            Self::Eight(t) => t.len() as u64,
        }
    }

    /// How many bytes the sizes take after the box's 12 fixed bytes.
    fn table_len(&self) -> u64 {
        match self {
            Self::Uniform { .. } => 0,
            Self::Each(t) => t.len() as u64 * 4,
            Self::Sixteen(t) => t.len() as u64 * 2,
            Self::Eight(t) => t.len() as u64,
            Self::Four { nibbles, .. } => nibbles.len() as u64,
        }
    }

    /// The bytes of samples `from..to` (`to` at most [`Sizes::count`]). A sample count and a size
    /// are 32 bits each, so the product fits; a table's cost is its own entries, which the buffer
    /// bounds.
    fn bytes(&self, from: u64, to: u64) -> u64 {
        let (Ok(a), Ok(b)) = (usize::try_from(from), usize::try_from(to)) else {
            return 0;
        };
        match self {
            Self::Uniform { .. } => visit(1),
            _ => visit(to - from),
        }
        match self {
            Self::Uniform { size, .. } => (to - from) * u64::from(*size),
            Self::Each(t) => t
                .get(a..b)
                .unwrap_or_default()
                .iter()
                .map(|s| u64::from(u32::from_be_bytes(*s)))
                .sum(),
            Self::Sixteen(t) => t
                .get(a..b)
                .unwrap_or_default()
                .iter()
                .map(|s| u64::from(u16::from_be_bytes(*s)))
                .sum(),
            Self::Eight(t) => t
                .get(a..b)
                .unwrap_or_default()
                .iter()
                .map(|s| u64::from(*s))
                .sum(),
            Self::Four { nibbles, .. } => (a..b)
                .map(|i| {
                    let byte = nibbles.get(i / 2).copied().unwrap_or(0);
                    u64::from(if i % 2 == 0 { byte >> 4 } else { byte & 0x0f })
                })
                .sum(),
        }
    }
}

/// The chunk offsets of a track.
pub(super) enum Offsets<'a> {
    /// `stco`.
    Narrow(&'a [[u8; 4]]),
    /// `co64`.
    Wide(&'a [[u8; 8]]),
}

impl<'a> Offsets<'a> {
    pub(super) fn stco(payload: &'a [u8]) -> Result<Self, NotCleanable> {
        Ok(Self::Narrow(table::<4>(payload, "stco")?))
    }

    pub(super) fn co64(payload: &'a [u8]) -> Result<Self, NotCleanable> {
        Ok(Self::Wide(table::<8>(payload, "co64")?))
    }

    /// How many chunks the track has.
    pub(super) fn count(&self) -> u64 {
        match self {
            Self::Narrow(t) => t.len() as u64,
            Self::Wide(t) => t.len() as u64,
        }
    }

    fn at(&self, chunk: usize) -> Option<u64> {
        match self {
            Self::Narrow(t) => t.get(chunk).map(|o| u64::from(u32::from_be_bytes(*o))),
            Self::Wide(t) => t.get(chunk).map(|o| u64::from_be_bytes(*o)),
        }
    }
}

/// Gives `place` the bytes of every chunk (`start`, `end`), in chunk order. The samples must add
/// up: the runs must hand out exactly the samples the size table counts. The cost is the chunks,
/// the runs and the size table's entries, never a count the file only claims.
pub(super) fn each_chunk(
    runs: &[[u8; 12]],
    sizes: &Sizes<'_>,
    offsets: &Offsets<'_>,
    mut place: impl FnMut(u64, u64) -> Result<(), NotCleanable>,
) -> Result<(), NotCleanable> {
    let samples = sizes.count();
    let (mut sample, mut run) = (0u64, 0);
    let mut chunk = 0;
    while let Some(start) = offsets.at(chunk) {
        // `first_chunk` is 1-based, so `chunk + 1` is this chunk's number.
        visit(1);
        while runs
            .get(run + 1)
            .is_some_and(|next| first_chunk(next) as usize <= chunk + 1)
        {
            visit(1);
            run += 1;
        }
        let per_chunk = runs.get(run).map(samples_per_chunk).ok_or(Odd("stsc"))?;
        let next = sample + u64::from(per_chunk);
        if next > samples {
            return Err(Odd("samples"));
        }
        // A hostile count: the one sum a file can overflow, a `co64` offset near the top of u64.
        let end = start
            .checked_add(sizes.bytes(sample, next))
            .ok_or(Odd("overflow"))?;
        place(start, end)?;
        sample = next;
        chunk += 1;
    }
    if sample != samples {
        return Err(Odd("samples"));
    }
    Ok(())
}

/// A kept `soun` track's `stts` must be whole and add up to its samples, and the track must not be
/// in the shape of legacy uncompressed sound (critic H1, from memory of FFmpeg's `mov_read_stsz`
/// and `mov_build_index`): `stsc` counts audio frames there, and the chunk path sizes by the `stsd`,
/// not by the `stsz` entries (old writers put 1 in a uniform one, a per-sample one may disagree).
/// Sizing chunks by it would name a part of each, and the rest would be zeroed: garbage sound, no
/// refusal, no log. So that shape refuses, however it is sized (review R-M1 LOW-2).
pub(super) fn sound_is_sized(stts: &[u8], sizes: &Sizes<'_>) -> Result<(), NotCleanable> {
    let runs = table::<8>(stts, "stts")?;
    let (mut total, mut all_of_one) = (0u64, true);
    for run in runs {
        total += u64::from(u32::from_be_bytes([run[0], run[1], run[2], run[3]]));
        all_of_one &= u32::from_be_bytes([run[4], run[5], run[6], run[7]]) == 1;
    }
    if total != sizes.count() {
        return Err(Odd("stts"));
    }
    if total > 0 && all_of_one {
        return Err(Odd("legacy audio"));
    }
    Ok(())
}
