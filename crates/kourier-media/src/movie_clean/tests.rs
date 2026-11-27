//! Tests of the reader on movies written here (no binary fixtures, no real footage). Each refusal
//! has its test, on a clip that is valid but for what the test changes, and asserts the exact word:
//! so a refusal that is removed changes the answer even if another check would still refuse. The
//! table of what leaves and the view of it: [`canary`].

use std::io::{self, Cursor, Read, Seek, SeekFrom};

use super::*;
use crate::sample::{SampleLocated, bmff_box as bx, full_box, sample_located};

mod canary;

/// The kept ranges of the base clip, from the start of the `mdat`'s payload: two video chunks
/// (three samples of 10, 11 and 12 bytes, one of 20) and two sound chunks (two uniform samples of
/// 16 bytes, one). The bytes between them are named by no sample.
const BASE_RANGES: [Range<u64>; 4] = [0..33, 40..60, 64..96, 100..116];

fn plan(f: &[u8]) -> Result<MoviePlan, NotCleanable> {
    plan_movie_clean(&mut Cursor::new(f), f.len() as u64, &mut || Duration::ZERO)
}

/// What the reader found.
fn read(f: &[u8]) -> Result<Reading, NotCleanable> {
    read_movie(&mut Cursor::new(f), f.len() as u64, &mut || Duration::ZERO)
}

/// The answer's refusal, `None` when the file is planned.
fn refusal(f: &[u8]) -> Option<NotCleanable> {
    plan(f).err()
}

/// The file's kept ranges from `base`.
fn ranges(f: &[u8], base: u64) -> Vec<Range<u64>> {
    read(f)
        .unwrap()
        .kept
        .iter()
        .map(|r| r.start - base..r.end - base)
        .collect()
}

/// The clip's one kept range from its `mdat`'s payload.
fn one_range(c: &Clip) -> Range<u64> {
    let all = ranges(&c.bytes(), c.base());
    assert_eq!(all.len(), 1, "{all:?}");
    all[0].clone()
}

/// A box with a 64-bit size.
fn bx64(typ: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut b = 1u32.to_be_bytes().to_vec();
    b.extend(typ);
    b.extend((payload.len() as u64 + 16).to_be_bytes());
    b.extend(payload);
    b
}

/// A box whose size claims `more` bytes past what it holds.
fn cut_box(typ: &[u8; 4], payload: &[u8], more: u32) -> Vec<u8> {
    let mut b = (payload.len() as u32 + 8 + more).to_be_bytes().to_vec();
    b.extend(typ);
    b.extend(payload);
    b
}

/// A box whose size is below its own header.
fn short_box() -> Vec<u8> {
    let mut b = 4u32.to_be_bytes().to_vec();
    b.extend(b"abcd");
    b.extend([0; 8]);
    b
}

/// A box whose 64-bit size overflows.
fn overflowing_box() -> Vec<u8> {
    let mut b = 1u32.to_be_bytes().to_vec();
    b.extend(b"abcd");
    b.extend(u64::MAX.to_be_bytes());
    b.extend([0; 8]);
    b
}

fn cat(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

fn stsc(runs: &[(u32, u32)]) -> Vec<u8> {
    let mut p = (runs.len() as u32).to_be_bytes().to_vec();
    for (first, per_chunk) in runs {
        p.extend(first.to_be_bytes());
        p.extend(per_chunk.to_be_bytes());
        p.extend(1u32.to_be_bytes());
    }
    full_box(b"stsc", 0, &p)
}

fn stsz_each(sizes: &[u32]) -> Vec<u8> {
    let mut p = 0u32.to_be_bytes().to_vec();
    p.extend((sizes.len() as u32).to_be_bytes());
    for s in sizes {
        p.extend(s.to_be_bytes());
    }
    full_box(b"stsz", 0, &p)
}

fn stsz_uniform(size: u32, count: u32) -> Vec<u8> {
    let mut p = size.to_be_bytes().to_vec();
    p.extend(count.to_be_bytes());
    full_box(b"stsz", 0, &p)
}

fn stz2(bits: u8, sizes: &[u32]) -> Vec<u8> {
    let mut p = vec![0, 0, 0, bits];
    p.extend((sizes.len() as u32).to_be_bytes());
    match bits {
        16 => {
            for s in sizes {
                p.extend((*s as u16).to_be_bytes());
            }
        }
        8 => p.extend(sizes.iter().map(|s| *s as u8)),
        _ => {
            for pair in sizes.chunks(2) {
                let low = pair.get(1).copied().unwrap_or(0);
                p.push(((pair[0] as u8) << 4) | low as u8);
            }
        }
    }
    full_box(b"stz2", 0, &p)
}

fn stts(runs: &[(u32, u32)]) -> Vec<u8> {
    let mut p = (runs.len() as u32).to_be_bytes().to_vec();
    for (count, duration) in runs {
        p.extend(count.to_be_bytes());
        p.extend(duration.to_be_bytes());
    }
    full_box(b"stts", 0, &p)
}

fn stco(offsets: &[u64]) -> Vec<u8> {
    let mut p = (offsets.len() as u32).to_be_bytes().to_vec();
    for o in offsets {
        p.extend((*o as u32).to_be_bytes());
    }
    full_box(b"stco", 0, &p)
}

fn co64(offsets: &[u64]) -> Vec<u8> {
    let mut p = (offsets.len() as u32).to_be_bytes().to_vec();
    for o in offsets {
        p.extend(o.to_be_bytes());
    }
    full_box(b"co64", 0, &p)
}

/// A FullBox of `size` payload bytes, version and flags included.
fn sized_full(typ: &[u8; 4], version: u8, size: usize) -> Vec<u8> {
    full_box(typ, version, &vec![0; size - 4])
}

fn hdlr(handler: &[u8; 4]) -> Vec<u8> {
    let mut p = vec![0; 4];
    p.extend(handler);
    p.extend([0; 13]);
    full_box(b"hdlr", 0, &p)
}

/// A `dref` of `entries`.
fn dref(count: u32, entries: &[u8]) -> Vec<u8> {
    full_box(b"dref", 0, &cat(&[&count.to_be_bytes(), entries]))
}

/// The self-contained `dinf` every clip has.
fn dinf() -> Vec<u8> {
    bx(b"dinf", &dref(1, &bx(b"url ", &[0, 0, 0, 1])))
}

fn stsd(version: u8, entries: &[u8]) -> Vec<u8> {
    full_box(b"stsd", version, &cat(&[&1u32.to_be_bytes(), entries]))
}

/// A child no walk that starts at the wrong offset can read: `0xff` sizes all through.
fn esds() -> Vec<u8> {
    bx(b"esds", &[0xff; 40])
}

/// A visual sample entry: its 78 fixed bytes, `0xff` where they may be anything, so that a walk
/// starting anywhere else meets a size that does not fit.
fn visual(typ: &[u8; 4], children: &[u8]) -> Vec<u8> {
    let mut p = vec![0xff; 78];
    p[..8].copy_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]);
    p.extend(children);
    bx(typ, &p)
}

/// An audio sample entry whose children start at `at`, its fixed bytes `0xff` after the version.
fn audio_at(typ: &[u8; 4], version: u16, at: usize, children: &[u8]) -> Vec<u8> {
    let mut p = vec![0, 0, 0, 0, 0, 0, 0, 1];
    p.extend(version.to_be_bytes());
    p.resize(at, 0xff);
    p.extend(children);
    bx(typ, &p)
}

/// QuickTime's `wave`: a format, the codec's own boxes, the null box that ends it.
fn wave() -> Vec<u8> {
    bx(
        b"wave",
        &cat(&[
            &bx(b"frma", b"mp4a"),
            &bx(b"mp4a", &[0; 4]),
            &esds(),
            &bx(&[0; 4], &[]),
        ]),
    )
}

/// A track, each field a whole box (empty = missing).
#[derive(Clone)]
struct Tk {
    tkhd: Vec<u8>,
    mdhd: Vec<u8>,
    hdlr: Vec<u8>,
    dinf: Vec<u8>,
    stsd: Vec<u8>,
    stts: Vec<u8>,
    stsc: Vec<u8>,
    sizes: Vec<u8>,
    /// Chunk offsets from the start of the `mdat`'s payload.
    chunks: Vec<u64>,
    /// Write them as `co64`.
    wide: bool,
    /// A whole offsets box in place of `chunks` (empty = missing).
    offsets: Option<Vec<u8>>,
    more_trak: Vec<u8>,
    more_mdia: Vec<u8>,
    more_minf: Vec<u8>,
    more_stbl: Vec<u8>,
}

impl Tk {
    fn bytes(&self, base: u64) -> Vec<u8> {
        let offsets = self.offsets.clone().unwrap_or_else(|| {
            let at: Vec<u64> = self.chunks.iter().map(|c| base + c).collect();
            if self.wide { co64(&at) } else { stco(&at) }
        });
        let stbl = bx(
            b"stbl",
            &cat(&[
                &self.stsd,
                &self.stts,
                &self.stsc,
                &self.sizes,
                &offsets,
                &self.more_stbl,
            ]),
        );
        let minf = bx(b"minf", &cat(&[&self.dinf, &stbl, &self.more_minf]));
        let mdia = bx(
            b"mdia",
            &cat(&[&self.mdhd, &self.hdlr, &minf, &self.more_mdia]),
        );
        bx(b"trak", &cat(&[&self.tkhd, &mdia, &self.more_trak]))
    }
}

/// The video track of the base clip: no `stts`, it is only read for sound.
fn video() -> Tk {
    Tk {
        tkhd: sized_full(b"tkhd", 0, tables::TKHD[0]),
        mdhd: sized_full(b"mdhd", 0, tables::MDHD[0]),
        hdlr: hdlr(b"vide"),
        dinf: dinf(),
        stsd: stsd(0, &visual(b"avc1", &bx(b"avcC", &[0xff; 20]))),
        stts: Vec::new(),
        stsc: stsc(&[(1, 3), (2, 1)]),
        sizes: stsz_each(&[10, 11, 12, 20]),
        chunks: vec![0, 40],
        wide: false,
        offsets: None,
        more_trak: Vec::new(),
        more_mdia: Vec::new(),
        more_minf: Vec::new(),
        more_stbl: Vec::new(),
    }
}

/// The sound track of the base clip: AAC's shape, a uniform `stsz` and 1024 per sample.
fn aac() -> Tk {
    Tk {
        hdlr: hdlr(b"soun"),
        stsd: stsd(0, &audio_at(b"mp4a", 0, 28, &esds())),
        stts: stts(&[(3, 1024)]),
        stsc: stsc(&[(1, 2), (2, 1)]),
        sizes: stsz_uniform(16, 3),
        chunks: vec![64, 100],
        ..video()
    }
}

/// How a box states its size.
#[derive(Clone, Copy, PartialEq)]
enum Form {
    Plain,
    Large,
    ToEnd,
    Cut,
}

fn sized(form: Form, typ: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    match form {
        Form::Plain => bx(typ, payload),
        Form::Large => bx64(typ, payload),
        Form::ToEnd => cat(&[&0u32.to_be_bytes(), typ, payload]),
        Form::Cut => cut_box(typ, payload, 1000),
    }
}

/// A movie: `ftyp`, `before`, then `mdat` and `moov` in either order, then `after`.
#[derive(Clone)]
struct Clip {
    ftyp: Vec<u8>,
    mvhd: Vec<u8>,
    tracks: Vec<Tk>,
    moov_more: Vec<u8>,
    moov_form: Form,
    mdat: Vec<u8>,
    mdat_form: Form,
    moov_first: bool,
    before: Vec<u8>,
    after: Vec<u8>,
}

impl Clip {
    fn moov_box(&self, base: u64) -> Vec<u8> {
        let mut p = self.mvhd.clone();
        for t in &self.tracks {
            p.extend(t.bytes(base));
        }
        p.extend(&self.moov_more);
        sized(self.moov_form, b"moov", &p)
    }

    /// Where the `mdat`'s payload starts: table sizes do not depend on it, so a first write with 0
    /// gives the `moov`'s length.
    fn base(&self) -> u64 {
        let head = if self.mdat_form == Form::Large { 16 } else { 8 };
        let moov = if self.moov_first {
            self.moov_box(0).len()
        } else {
            0
        };
        (self.ftyp.len() + self.before.len() + moov + head) as u64
    }

    fn bytes(&self) -> Vec<u8> {
        let moov = self.moov_box(self.base());
        let mdat = sized(self.mdat_form, b"mdat", &self.mdat);
        let (first, second) = if self.moov_first {
            (&moov, &mdat)
        } else {
            (&mdat, &moov)
        };
        cat(&[&self.ftyp, &self.before, first, second, &self.after])
    }
}

/// The base clip: `ftyp`, `mdat`, `moov` with a video and a sound track.
fn clip() -> Clip {
    Clip {
        ftyp: bx(b"ftyp", b"isom\0\0\x02\0isomiso2mp41"),
        mvhd: sized_full(b"mvhd", 0, tables::MVHD[0]),
        tracks: vec![video(), aac()],
        moov_more: Vec::new(),
        moov_form: Form::Plain,
        mdat: (0..128).collect(),
        mdat_form: Form::Plain,
        moov_first: false,
        before: Vec::new(),
        after: Vec::new(),
    }
}

/// The base clip with the sound track's `stsd` and a given major brand (`None` = no `ftyp`).
fn with_sound(major: Option<&[u8; 4]>, stsd_version: u8, entry: &[u8]) -> Clip {
    let mut c = clip();
    c.ftyp = major.map_or(Vec::new(), |m| bx(b"ftyp", &cat(&[m, &[0; 4]])));
    c.tracks[1].stsd = stsd(stsd_version, entry);
    c
}

// The reader: what it keeps.

#[test]
fn the_kept_ranges_are_the_hand_built_table_with_moov_last_and_first() {
    let mut c = clip();
    let f = c.bytes();
    assert_eq!(ranges(&f, c.base()), BASE_RANGES);
    assert_eq!(plan(&f).unwrap().cleaned_len(), f.len() as u64);

    c.moov_first = true;
    let f = c.bytes();
    assert_ne!(c.base(), clip().base());
    assert_eq!(ranges(&f, c.base()), BASE_RANGES);
    let reading = read(&f).unwrap();
    let types: Vec<_> = reading.top.iter().map(|b| b.typ).collect();
    assert_eq!(types, [*b"ftyp", *b"moov", *b"mdat"]);
    assert_eq!(reading.moov.typ, *b"moov");
    assert_eq!(reading.buf.len() as u64, reading.moov.payload_len());
    assert!(reading.tracks.iter().all(|t| t.kept));
    assert_eq!(reading.tracks.len(), 2);
    assert_eq!(reading.tracks[0].at.typ, *b"trak");
    assert!(!reading.quicktime);
}

#[test]
fn co64_gives_the_same_ranges() {
    let mut c = clip();
    c.tracks[0].wide = true;
    c.tracks[1].wide = true;
    assert_eq!(ranges(&c.bytes(), c.base()), BASE_RANGES);
}

#[test]
fn a_64_bit_offset_past_4_gib_is_read_whole() {
    // The offset's high half matters: read as 32 bits it would land in the `mdat`.
    let mut c = clip();
    let base = c.base();
    c.tracks[0].offsets = Some(co64(&[(1 << 32) + base, base + 40]));
    assert_eq!(refusal(&c.bytes()), Some(Odd("outside mdat")));
}

#[test]
fn stz2_reads_at_each_width() {
    for (bits, sizes, chunk1, chunk2) in [
        (4, [1, 15, 2, 8, 4], 18, 12),
        (8, [1, 200, 2, 8, 4], 203, 12),
        (16, [1, 40000, 2, 8, 4], 40003, 12),
    ] {
        let mut c = clip();
        c.tracks = vec![video()];
        c.mdat = vec![0; 41000];
        c.tracks[0].stsc = stsc(&[(1, 3), (2, 2)]);
        c.tracks[0].sizes = stz2(bits, &sizes);
        c.tracks[0].chunks = vec![0, 40500];
        assert_eq!(
            ranges(&c.bytes(), c.base()),
            [0..chunk1, 40500..40500 + chunk2],
            "{bits} bits"
        );
    }
}

#[test]
fn a_four_bit_table_of_an_even_count_ends_on_its_low_nibble() {
    let mut c = clip();
    c.tracks = vec![video()];
    c.tracks[0].stsc = stsc(&[(1, 2)]);
    c.tracks[0].sizes = stz2(4, &[3, 5, 7, 9]);
    assert_eq!(ranges(&c.bytes(), c.base()), [0..8, 40..56]);
}

#[test]
fn a_uniform_size_is_a_multiplication_per_chunk() {
    let mut c = clip();
    c.tracks = vec![video()];
    c.tracks[0].stsc = stsc(&[(1, 2), (2, 3)]);
    c.tracks[0].sizes = stsz_uniform(5, 5);
    assert_eq!(ranges(&c.bytes(), c.base()), [0..10, 40..55]);
}

#[test]
fn sizes_of_64_bits_and_to_the_end_walk_the_top_level() {
    let mut c = clip();
    c.mdat_form = Form::Large;
    assert_eq!(ranges(&c.bytes(), c.base()), BASE_RANGES);

    let mut c = clip();
    c.moov_form = Form::Large;
    assert_eq!(ranges(&c.bytes(), c.base()), BASE_RANGES);

    // Both last boxes to the end of the file.
    let mut c = clip();
    c.moov_form = Form::ToEnd;
    let f = c.bytes();
    assert_eq!(ranges(&f, c.base()), BASE_RANGES);
    assert_eq!(plan(&f).unwrap().cleaned_len(), f.len() as u64);

    let mut c = clip();
    c.moov_first = true;
    c.mdat_form = Form::ToEnd;
    let f = c.bytes();
    assert_eq!(ranges(&f, c.base()), BASE_RANGES);
    assert_eq!(plan(&f).unwrap().cleaned_len(), f.len() as u64);
}

#[test]
fn a_file_may_start_with_any_box_of_the_list() {
    for first in ISO_FIRST {
        let mut c = clip();
        c.ftyp = Vec::new();
        match first {
            b"mdat" => {}
            b"moov" => c.moov_first = true,
            b"ftyp" => c.ftyp = clip().ftyp,
            other => c.before = bx(other, &[0; 8]),
        }
        assert_eq!(
            ranges(&c.bytes(), c.base()),
            BASE_RANGES,
            "{:?}",
            first.escape_ascii().to_string()
        );
    }
}

#[test]
fn ranges_of_tracks_that_share_or_touch_bytes_are_merged() {
    let mut c = clip();
    c.tracks[1].chunks = vec![30, 60];
    // 0..33 and 30..62 overlap; 40..60 falls inside; 60..76 overlaps their end.
    assert_eq!(one_range(&c), 0..76);
    // 40..60 and 60..92 only touch.
    let mut c = clip();
    c.tracks[1].chunks = vec![60, 100];
    assert_eq!(ranges(&c.bytes(), c.base()), [0..33, 40..92, 100..116]);
}

#[test]
fn a_chunk_of_no_bytes_names_nothing_wherever_it_says_it_is() {
    let mut c = clip();
    c.tracks = vec![video()];
    c.tracks[0].stsc = stsc(&[(1, 2), (2, 1)]);
    c.tracks[0].sizes = stsz_each(&[0, 0, 7]);
    c.tracks[0].offsets = Some(stco(&[0xffff_fff0, c.base() + 3]));
    assert_eq!(one_range(&c), 3..10);
}

#[test]
fn an_empty_track_is_kept_and_names_nothing() {
    let mut c = clip();
    c.tracks[1].stts = stts(&[]);
    c.tracks[1].stsc = stsc(&[]);
    c.tracks[1].sizes = stsz_uniform(16, 0);
    c.tracks[1].chunks = Vec::new();
    assert_eq!(ranges(&c.bytes(), c.base()), [0..33, 40..60]);
}

#[test]
fn a_tables_slack_is_left_for_the_cleaner() {
    let mut c = clip();
    let slack = |b: Vec<u8>, typ: &[u8; 4]| bx(typ, &cat(&[&b[8..], &[0xee; 9]]));
    c.tracks[1].stts = slack(c.tracks[1].stts.clone(), b"stts");
    c.tracks[1].stsc = slack(c.tracks[1].stsc.clone(), b"stsc");
    c.tracks[0].sizes = slack(c.tracks[0].sizes.clone(), b"stsz");
    let base = c.base();
    c.tracks[0].offsets = Some(slack(stco(&[base, base + 40]), b"stco"));
    assert_eq!(ranges(&c.bytes(), c.base()), BASE_RANGES);
}

// A removed track.

#[test]
fn a_removed_tracks_tables_cannot_refuse_or_misdirect_anything() {
    for handler in [
        b"meta", b"mdta", b"text", b"sbtl", b"subt", b"tmcd", b"hint", b"auxv",
    ] {
        let mut gone = video();
        gone.hdlr = hdlr(handler);
        // No `tkhd`, no `mdhd`, tables that would each refuse, chunks that would each misdirect.
        gone.tkhd = Vec::new();
        gone.mdhd = Vec::new();
        gone.dinf = Vec::new();
        gone.stsd = bx(b"stsd", &[0xff; 3]);
        gone.stsc = stsc(&[(9, 0), (1, 1)]);
        gone.sizes = bx(b"stsz", &[0xff; 3]);
        gone.offsets = Some(bx(b"stco", &[0xff; 3]));
        gone.more_stbl = cat(&[&short_box(), &bx(b"saio", &[])]);
        let mut c = clip();
        c.tracks.insert(1, gone);
        let f = c.bytes();
        assert_eq!(ranges(&f, c.base()), BASE_RANGES);
        assert_eq!(refusal(&f), None);
        let kept: Vec<_> = read(&f).unwrap().tracks.iter().map(|t| t.kept).collect();
        assert_eq!(kept, [true, false, true]);
    }
}

// The refusals, in the order of the module's doc.

#[test]
fn a_first_box_off_the_list_is_no_movie() {
    for f in [
        vec![0x1a, 0x45, 0xdf, 0xa3, 0x01, 0, 0, 0, 0, 0, 0, 0x1f],
        b"RIFF\0\0\0\0AVI LIST".to_vec(),
        bx(b"uuid", &[0; 16]),
        bx(b"meta", &[0; 16]),
        cat(&[&bx(b"abcd", &[]), &clip().bytes()]),
    ] {
        assert_eq!(refusal(&f), Some(NotCleanable::NotMovie));
    }
}

#[test]
fn a_file_shorter_than_a_box_header_is_no_movie() {
    let f = clip().bytes();
    for n in 0..8 {
        assert_eq!(refusal(&f[..n]), Some(NotCleanable::NotMovie), "{n}");
    }
}

#[test]
fn a_ftyp_over_its_bound_is_refused() {
    let mut c = clip();
    c.ftyp = bx(b"ftyp", &vec![0; FTYP_MAX as usize - 8]);
    assert_eq!(refusal(&c.bytes()), None, "exactly the bound");
    c.ftyp = bx(b"ftyp", &vec![0; FTYP_MAX as usize - 7]);
    assert_eq!(refusal(&c.bytes()), Some(Odd("ftyp")));
    // Wherever it stands.
    let mut c = clip();
    c.after = bx(b"ftyp", &vec![0; FTYP_MAX as usize - 7]);
    assert_eq!(refusal(&c.bytes()), Some(Odd("ftyp")));
}

#[test]
fn a_ftyp_too_short_for_its_brand_is_refused() {
    let mut c = clip();
    c.ftyp = bx(b"ftyp", b"isom\0\0\0");
    assert_eq!(refusal(&c.bytes()), Some(Odd("ftyp")));
}

#[test]
fn a_file_without_moov_is_refused() {
    let f = cat(&[&bx(b"ftyp", b"isom\0\0\0\0"), &bx(b"mdat", &[0; 32])]);
    assert_eq!(refusal(&f), Some(Odd("no moov")));
    assert_eq!(
        refusal(&sample_located(SampleLocated::Heic)),
        Some(Odd("no moov"))
    );
}

#[test]
fn two_moov_are_refused() {
    let mut c = clip();
    c.after = c.moov_box(0);
    assert_eq!(refusal(&c.bytes()), Some(Odd("two moov")));
}

#[test]
fn a_moov_over_its_bound_is_refused_without_being_read() {
    let mut c = clip();
    c.moov_first = true;
    let header = 8;
    let without = c.moov_box(0).len() as u64 + header;
    c.moov_more = bx(b"free", &vec![0; (MOOV_MAX - without) as usize]);
    assert_eq!(c.moov_box(0).len() as u64, MOOV_MAX);
    assert_eq!(refusal(&c.bytes()), None, "exactly the bound");

    c.moov_more = bx(b"free", &vec![0; (MOOV_MAX - without) as usize + 1]);
    let f = c.bytes();
    assert_eq!(refusal(&f), Some(Odd("moov size")));
    // Reading its payload would answer "read".
    let at = c.ftyp.len() as u64 + 8;
    let mut r = FailsFrom {
        inner: Cursor::new(&f),
        at,
        to: at + MOOV_MAX - 8,
    };
    let answer = plan_movie_clean(&mut r, f.len() as u64, &mut || Duration::ZERO);
    assert_eq!(answer.err(), Some(Odd("moov size")));
}

#[test]
fn more_top_level_boxes_than_the_bound_are_refused_whichever_they_are() {
    // `ftyp`, `mdat`, `moov`, then 8-byte boxes the look's count would skip.
    let fill = HEADERS_MAX as usize - 3;
    for typ in [b"free", b"skip", b"mdat", b"abcd"] {
        let mut c = clip();
        c.after = bx(typ, &[]).repeat(fill);
        let f = c.bytes();
        assert_eq!(refusal(&f), None);
        let reading = read(&f).unwrap();
        assert_eq!(reading.top.len(), HEADERS_MAX as usize);
        assert_eq!(reading.end, f.len() as u64);
        c.after.extend(bx(typ, &[]));
        assert_eq!(refusal(&c.bytes()), Some(Odd("boxes")));
    }
}

#[test]
fn a_moof_is_refused() {
    let mut c = clip();
    c.after = bx(b"moof", &[]);
    assert_eq!(refusal(&c.bytes()), Some(Odd("moof")));
}

#[test]
fn a_mvex_is_refused() {
    let mut c = clip();
    c.moov_more = bx(b"mvex", &[]);
    assert_eq!(refusal(&c.bytes()), Some(Odd("mvex")));
}

#[test]
fn a_cmov_is_refused() {
    let mut c = clip();
    c.moov_more = bx(b"cmov", &[]);
    assert_eq!(refusal(&c.bytes()), Some(Odd("cmov")));
}

/// Each way a box in a walked container of the `moov` can be broken, placed last in a container.
fn broken_boxes() -> [Vec<u8>; 3] {
    [cut_box(b"abcd", &[0; 4], 9), short_box(), overflowing_box()]
}

#[test]
fn a_broken_box_in_the_moov_is_refused() {
    for broken in broken_boxes() {
        let mut c = clip();
        c.moov_more = broken;
        assert_eq!(refusal(&c.bytes()), Some(Odd("box")));
    }
}

#[test]
fn a_broken_box_in_a_trak_or_its_mdia_is_refused_whichever_the_track() {
    for broken in broken_boxes() {
        for handler in [b"vide", b"meta"] {
            let mut c = clip();
            c.tracks[0].hdlr = hdlr(handler);
            c.tracks[0].more_trak = broken.clone();
            assert_eq!(refusal(&c.bytes()), Some(Odd("box")));
            let mut c = clip();
            c.tracks[0].hdlr = hdlr(handler);
            c.tracks[0].more_mdia = broken.clone();
            assert_eq!(refusal(&c.bytes()), Some(Odd("box")));
        }
    }
}

#[test]
fn a_broken_box_in_a_kept_minf_or_stbl_is_refused() {
    for broken in broken_boxes() {
        let mut c = clip();
        c.tracks[0].more_minf = broken.clone();
        assert_eq!(refusal(&c.bytes()), Some(Odd("box")));
        let mut c = clip();
        c.tracks[0].more_stbl = broken.clone();
        assert_eq!(refusal(&c.bytes()), Some(Odd("box")));
    }
}

#[test]
fn a_box_cut_at_its_container_says_so() {
    let f = cat(&[&bx(b"free", &[]), &cut_box(b"mdat", &[0; 4], 1)]);
    let mut src = Slice(&f);
    let mut walk = Boxes::top(f.len() as u64);
    let whole_one = walk.next(&mut src).unwrap().unwrap();
    assert!(!whole_one.cut);
    let cut = walk.next(&mut src).unwrap().unwrap();
    assert!(cut.cut);
    assert_eq!(cut.end, f.len() as u64);
    // Exactly to the end, and to the end by size 0, are not cut.
    let f = cat(&[&bx(b"free", &[]), &bx(b"mdat", &[0; 4])]);
    let mut src = Slice(&f);
    let mut walk = Boxes::top(f.len() as u64);
    walk.next(&mut src).unwrap();
    assert!(!walk.next(&mut src).unwrap().unwrap().cut);
    let f = sized(Form::ToEnd, b"mdat", &[0; 4]);
    let mut walk = Boxes::top(f.len() as u64);
    assert!(!walk.next(&mut Slice(&f)).unwrap().unwrap().cut);
}

#[test]
fn no_kept_track_is_refused() {
    let mut c = clip();
    c.tracks.clear();
    assert_eq!(refusal(&c.bytes()), Some(Odd("no track")));
    let mut c = clip();
    c.tracks.truncate(1);
    c.tracks[0].hdlr = hdlr(b"meta");
    assert_eq!(refusal(&c.bytes()), Some(Odd("no track")));
    // What the located samples are, on purpose (they keep asking).
    for kind in [SampleLocated::Mp4, SampleLocated::Mov] {
        assert_eq!(refusal(&sample_located(kind)), Some(Odd("no track")));
    }
}

#[test]
fn a_track_whose_handler_cannot_be_told_is_refused() {
    // No `mdia`, so no `hdlr`.
    let mut f = clip();
    f.tracks.clear();
    f.moov_more = bx(b"trak", &sized_full(b"tkhd", 0, tables::TKHD[0]));
    assert_eq!(refusal(&f.bytes()), Some(Odd("hdlr")));
    // No `hdlr`, too short for a handler type.
    let mut c = clip();
    c.tracks[0].hdlr = Vec::new();
    assert_eq!(refusal(&c.bytes()), Some(Odd("hdlr")));
    let mut c = clip();
    c.tracks[0].hdlr = full_box(b"hdlr", 0, b"\0\0\0\0vid");
    assert_eq!(refusal(&c.bytes()), Some(Odd("hdlr")));
}

#[test]
fn a_kept_hdlr_that_is_short_is_refused_and_a_removed_one_is_not() {
    let short = full_box(b"hdlr", 0, b"\0\0\0\0vide\0\0\0\0\0\0\0\0\0\0\0");
    assert_eq!(short.len() - 8, 23);
    let mut c = clip();
    c.tracks[0].hdlr = short;
    assert_eq!(refusal(&c.bytes()), Some(Odd("hdlr")));
    let mut c = clip();
    c.tracks[0].hdlr = full_box(b"hdlr", 0, b"\0\0\0\0vide\0\0\0\0\0\0\0\0\0\0\0\0");
    assert_eq!(refusal(&c.bytes()), None, "exactly 24");
    let mut c = clip();
    c.tracks[0].hdlr = full_box(b"hdlr", 0, b"\0\0\0\0meta");
    assert_eq!(refusal(&c.bytes()), None);
}

/// A times box: `set` puts each form into the clip; missing, short and unknown versions refuse,
/// both whole versions are taken, and a second copy is judged like the first (the cleaner zeroes
/// every occurrence, M4).
fn times_box(typ: &[u8; 4], whole: [usize; 2], word: &'static str, set: fn(&mut Clip, Vec<u8>)) {
    let with = |b: Vec<u8>| {
        let mut c = clip();
        set(&mut c, b);
        c.bytes()
    };
    assert_eq!(refusal(&with(Vec::new())), Some(Odd(word)), "missing");
    for version in [0u8, 1] {
        let size = whole[usize::from(version)];
        let fits = sized_full(typ, version, size);
        assert_eq!(refusal(&with(fits.clone())), None, "{word} v{version}");
        let short = sized_full(typ, version, size - 1);
        assert_eq!(refusal(&with(short.clone())), Some(Odd(word)), "short");
        assert_eq!(
            refusal(&with(cat(&[&fits, &fits]))),
            None,
            "two whole {word}"
        );
        assert_eq!(
            refusal(&with(cat(&[&fits, &short]))),
            Some(Odd(word)),
            "a short second one"
        );
        assert_eq!(
            refusal(&with(cat(&[&short, &fits]))),
            Some(Odd(word)),
            "a short first one"
        );
    }
    for version in [2u8, 3, 255] {
        let big = sized_full(typ, version, whole[1] + 32);
        assert_eq!(refusal(&with(big)), Some(Odd(word)), "version {version}");
    }
    assert_eq!(refusal(&with(bx(typ, &[]))), Some(Odd(word)), "empty");
}

#[test]
fn a_mvhd_with_times_it_cannot_zero_is_refused() {
    times_box(b"mvhd", tables::MVHD, "mvhd", |c, b| c.mvhd = b);
}

#[test]
fn a_kept_tkhd_with_times_it_cannot_zero_is_refused() {
    times_box(b"tkhd", tables::TKHD, "tkhd", |c, b| c.tracks[0].tkhd = b);
}

#[test]
fn a_kept_mdhd_with_times_it_cannot_zero_is_refused() {
    times_box(b"mdhd", tables::MDHD, "mdhd", |c, b| c.tracks[1].mdhd = b);
}

#[test]
fn a_missing_stbl_or_minf_is_refused() {
    let mut f = clip();
    f.tracks.clear();
    let mdia = bx(b"mdia", &cat(&[&video().mdhd, &hdlr(b"vide")]));
    f.moov_more = bx(b"trak", &cat(&[&video().tkhd, &mdia]));
    assert_eq!(refusal(&f.bytes()), Some(Odd("stbl")), "no minf");
    let mut f = clip();
    f.tracks.clear();
    let mdia = bx(
        b"mdia",
        &cat(&[&video().mdhd, &hdlr(b"vide"), &bx(b"minf", &dinf())]),
    );
    f.moov_more = bx(b"trak", &cat(&[&video().tkhd, &mdia]));
    assert_eq!(refusal(&f.bytes()), Some(Odd("stbl")), "no stbl");
}

#[test]
fn two_of_a_table_are_refused() {
    let mut c = clip();
    let doubled: [fn(&mut Tk); 10] = [
        |t| t.more_trak = bx(b"mdia", &[]),
        |t| t.more_mdia = hdlr(b"vide"),
        |t| t.more_mdia = bx(b"minf", &[]),
        |t| t.more_minf = dinf(),
        |t| t.more_minf = bx(b"stbl", &[]),
        |t| t.more_stbl = stsd(0, &visual(b"avc1", &[])),
        |t| t.more_stbl = stsc(&[(1, 1)]),
        |t| t.more_stbl = stz2(8, &[1]),
        |t| t.more_stbl = co64(&[0]),
        |t| t.more_stbl = stts(&[(1, 1)]),
    ];
    for (i, change) in doubled.iter().enumerate() {
        let saved = c.tracks[0].clone();
        // The `stts` is only a table of a kept `soun`, the base's video has none: one more.
        if i == 9 {
            c.tracks[0].more_stbl = stts(&[(1, 1)]);
            c.tracks[0].stts = stts(&[(1, 1)]);
        } else {
            change(&mut c.tracks[0]);
        }
        assert_eq!(refusal(&c.bytes()), Some(Odd("tables")), "{i}");
        c.tracks[0] = saved;
    }
    let mut c = clip();
    c.tracks[0].more_minf = bx(b"dinf", &cat(&[&dref(0, &[]), &dref(0, &[])]));
    c.tracks[0].dinf = Vec::new();
    assert_eq!(refusal(&c.bytes()), Some(Odd("tables")), "two dref");
}

#[test]
fn a_missing_or_broken_stsd_is_refused() {
    let entry = visual(b"avc1", &[]);
    for broken in [
        Vec::new(),
        bx(b"stsd", &[0; 7]),
        // Fewer or more entries than it counts, and none at all.
        full_box(b"stsd", 0, &cat(&[&2u32.to_be_bytes(), &entry])),
        full_box(b"stsd", 0, &cat(&[&0u32.to_be_bytes(), &entry])),
        full_box(b"stsd", 0, &0u32.to_be_bytes()),
        full_box(b"stsd", 0, &cat(&[&1u32.to_be_bytes(), &entry, &entry])),
        // An entry that is cut, or too short a box.
        full_box(
            b"stsd",
            0,
            &cat(&[&1u32.to_be_bytes(), &cut_box(b"avc1", &[0; 78], 1)]),
        ),
        full_box(b"stsd", 0, &cat(&[&1u32.to_be_bytes(), &short_box()])),
    ] {
        let mut c = clip();
        c.tracks[0].stsd = broken;
        assert_eq!(refusal(&c.bytes()), Some(Odd("stsd")));
    }
}

#[test]
fn a_missing_or_broken_stsc_is_refused() {
    for broken in [
        Vec::new(),
        bx(b"stsc", &[0; 7]),
        // A count past the table, a version that is not 0, a run with no samples.
        full_box(b"stsc", 0, &cat(&[&2u32.to_be_bytes(), &[0; 12]])),
        full_box(b"stsc", 1, &stsc(&[(1, 1)])[12..]),
        stsc(&[(1, 0)]),
        stsc(&[(1, 1), (2, 0)]),
    ] {
        let mut c = clip();
        c.tracks[0].stsc = broken;
        assert_eq!(refusal(&c.bytes()), Some(Odd("stsc")));
    }
    // Chunks with no run at all.
    let mut c = clip();
    c.tracks[0].stsc = stsc(&[]);
    assert_eq!(refusal(&c.bytes()), Some(Odd("stsc")));
}

#[test]
fn a_missing_or_broken_stsz_is_refused() {
    for broken in [
        Vec::new(),
        bx(b"stsz", &[0; 11]),
        // A count past the table, a version that is not 0.
        full_box(b"stsz", 0, &[0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 1]),
        full_box(b"stsz", 1, &[0, 0, 0, 1, 0, 0, 0, 4]),
    ] {
        let mut c = clip();
        c.tracks[0].sizes = broken;
        assert_eq!(refusal(&c.bytes()), Some(Odd("stsz")));
    }
}

#[test]
fn a_broken_stz2_is_refused() {
    let mut other_width = stz2(8, &[1, 1, 1, 1]);
    other_width[15] = 5;
    let mut version = stz2(8, &[1, 1, 1, 1]);
    version[8] = 1;
    for broken in [
        bx(b"stz2", &[0; 11]),
        other_width,
        version,
        // Counts past the table, at each width.
        full_box(b"stz2", 0, &[0, 0, 0, 8, 0, 0, 0, 2, 1]),
        full_box(b"stz2", 0, &[0, 0, 0, 16, 0, 0, 0, 1, 1]),
        full_box(b"stz2", 0, &[0, 0, 0, 4, 0, 0, 0, 3, 1]),
    ] {
        let mut c = clip();
        c.tracks[0].sizes = broken;
        assert_eq!(refusal(&c.bytes()), Some(Odd("stz2")));
    }
}

#[test]
fn a_missing_or_broken_stco_is_refused() {
    for broken in [
        Vec::new(),
        bx(b"stco", &[0; 7]),
        full_box(b"stco", 0, &[0, 0, 0, 2, 0, 0, 0, 1]),
        full_box(b"stco", 1, &[0, 0, 0, 0]),
    ] {
        let mut c = clip();
        c.tracks[0].offsets = Some(broken);
        assert_eq!(refusal(&c.bytes()), Some(Odd("stco")));
    }
}

#[test]
fn a_broken_co64_is_refused() {
    for broken in [
        bx(b"co64", &[0; 7]),
        full_box(b"co64", 0, &[0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]),
        full_box(b"co64", 1, &[0, 0, 0, 0]),
    ] {
        let mut c = clip();
        c.tracks[0].offsets = Some(broken);
        assert_eq!(refusal(&c.bytes()), Some(Odd("co64")));
    }
}

#[test]
fn a_dref_that_is_not_self_contained_is_refused() {
    let url = |flags: u8, text: &[u8]| bx(b"url ", &cat(&[&[0, 0, 0, flags], text]));
    for broken in [
        // Elsewhere, its text a path.
        bx(
            b"dinf",
            &dref(1, &url(0, b"file:///home/someone/clip.mov\0")),
        ),
        // Elsewhere, no text.
        bx(b"dinf", &dref(1, &url(0, &[]))),
        // Says "in this file", and holds a text all the same.
        bx(b"dinf", &dref(1, &url(1, b"file:///x\0"))),
        // QuickTime's and the URN form, elsewhere.
        bx(b"dinf", &dref(1, &bx(b"alis", &[0; 40]))),
        bx(b"dinf", &dref(1, &full_box(b"urn ", 0, b"urn:x\0"))),
        // One entry of two.
        bx(b"dinf", &dref(2, &cat(&[&url(1, &[]), &url(0, b"x\0")]))),
    ] {
        let mut c = clip();
        c.tracks[0].dinf = broken;
        assert_eq!(refusal(&c.bytes()), Some(Odd("dref")));
    }
}

#[test]
fn a_missing_or_malformed_dref_is_refused() {
    let url = bx(b"url ", &[0, 0, 0, 1]);
    for broken in [
        Vec::new(),
        bx(b"dinf", &[]),
        bx(b"dinf", &bx(b"dref", &[0; 7])),
        bx(b"dinf", &dref(0, &[])),
        bx(b"dinf", &dref(2, &url)),
        bx(b"dinf", &dref(1, &cat(&[&url, &url]))),
        bx(b"dinf", &dref(1, &cut_box(b"url ", &[0, 0, 0, 1], 9))),
        bx(b"dinf", &short_box()),
    ] {
        let mut c = clip();
        c.tracks[0].dinf = broken;
        assert_eq!(refusal(&c.bytes()), Some(Odd("dref")));
    }
}

#[test]
fn quicktimes_self_contained_alias_is_taken() {
    let mut c = clip();
    c.tracks[0].dinf = bx(b"dinf", &dref(1, &bx(b"alis", &[0, 0, 0, 1])));
    assert_eq!(ranges(&c.bytes(), c.base()), BASE_RANGES);
}

#[test]
fn a_stsc_out_of_order_is_refused() {
    for runs in [
        [(1, 2), (3, 1), (2, 1)],
        [(1, 2), (2, 1), (2, 1)],
        // Not starting at chunk 1.
        [(0, 2), (2, 1), (3, 1)],
        [(2, 2), (3, 1), (4, 1)],
    ] {
        let mut c = clip();
        c.tracks[0].stsc = stsc(&runs);
        assert_eq!(refusal(&c.bytes()), Some(Odd("stsc order")), "{runs:?}");
    }
}

#[test]
fn samples_that_do_not_add_up_are_refused() {
    for sizes in [
        // The runs hand out four: fewer in the table, more in the table.
        stsz_each(&[10, 11, 12]),
        stsz_each(&[10, 11, 12, 20, 1]),
        stsz_uniform(4, 3),
        stsz_uniform(4, 5),
        stz2(8, &[1, 1, 1]),
        stz2(4, &[1, 1, 1, 1, 1]),
    ] {
        let mut c = clip();
        c.tracks[0].sizes = sizes;
        assert_eq!(refusal(&c.bytes()), Some(Odd("samples")));
    }
    // Samples and no chunk.
    let mut c = clip();
    c.tracks[0].chunks = Vec::new();
    assert_eq!(refusal(&c.bytes()), Some(Odd("samples")));
}

#[test]
fn a_kept_chunk_outside_an_mdat_is_refused() {
    let c = clip();
    let base = c.base();
    let (ftyp_at, past_mdat) = (0, base + c.mdat.len() as u64 - 2);
    for offsets in [
        // In the `ftyp`, in the `moov`, past the file.
        [ftyp_at, base + 40],
        [past_mdat + 20, base + 40],
        [1 << 40, base + 40],
        // Starting in the `mdat`, ending past it.
        [past_mdat, base + 40],
        // Starting at the `mdat`'s header.
        [base - 8, base + 40],
    ] {
        let mut c = clip();
        c.tracks[0].wide = true;
        c.tracks[0].offsets = Some(co64(&offsets));
        assert_eq!(refusal(&c.bytes()), Some(Odd("outside mdat")));
    }
}

#[test]
fn a_chunk_across_two_mdats_is_refused_and_one_in_the_second_is_kept() {
    let mut c = clip();
    c.tracks = vec![video()];
    c.moov_first = true;
    c.mdat = vec![0; 40];
    // A second `mdat` right behind the first, its payload after 8 bytes of header.
    c.after = bx(b"mdat", &[0; 40]);
    let base = c.base();
    // The second chunk: 40..60 would run into the header.
    assert_eq!(refusal(&c.bytes()), Some(Odd("outside mdat")));
    c.tracks[0].offsets = Some(stco(&[base, base + 48]));
    assert_eq!(ranges(&c.bytes(), base), [0..33, 48..68]);
    // Only the first `mdat` holds its first chunk: 30..63 runs past it.
    c.tracks[0].offsets = Some(stco(&[base + 30, base + 48]));
    assert_eq!(refusal(&c.bytes()), Some(Odd("outside mdat")));
}

#[test]
fn an_offset_that_overflows_is_refused() {
    let mut c = clip();
    c.tracks[0].offsets = Some(co64(&[u64::MAX - 5, 0]));
    assert_eq!(refusal(&c.bytes()), Some(Odd("overflow")));
    // The largest that does not, which is past the file.
    let mut c = clip();
    c.tracks[0].offsets = Some(co64(&[u64::MAX - 33, 0]));
    assert_eq!(refusal(&c.bytes()), Some(Odd("outside mdat")));
}

#[test]
fn hostile_counts_cost_no_loop_and_no_overflow() {
    // A uniform size and a count near 2^32: the chunk's bytes are one multiplication.
    let mut c = clip();
    c.tracks = vec![video()];
    c.tracks[0].stsc = stsc(&[(1, u32::MAX - 1), (2, 1)]);
    c.tracks[0].sizes = stsz_uniform(u32::MAX, u32::MAX);
    assert_eq!(refusal(&c.bytes()), Some(Odd("outside mdat")));
    // Per-sample sizes: a run past the table ends before a sample is summed.
    let mut c = clip();
    c.tracks = vec![video()];
    c.tracks[0].stsc = stsc(&[(1, u32::MAX)]);
    assert_eq!(refusal(&c.bytes()), Some(Odd("samples")));
    // A uniform table: a run past it ends at once, before its bytes could misdirect anything.
    let mut c = clip();
    c.tracks = vec![video()];
    c.tracks[0].stsc = stsc(&[(1, 1000)]);
    c.tracks[0].sizes = stsz_uniform(16, 3);
    assert_eq!(refusal(&c.bytes()), Some(Odd("samples")));
    // A table's count past the buffer allocates nothing and is refused.
    let mut c = clip();
    c.tracks = vec![video()];
    c.tracks[0].sizes = full_box(b"stsz", 0, &[0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff]);
    assert_eq!(refusal(&c.bytes()), Some(Odd("stsz")));
}

#[test]
fn more_kept_chunks_than_the_bound_are_refused() {
    let many = |n: usize| {
        let mut t = video();
        t.stsc = stsc(&[(1, 1)]);
        t.sizes = stsz_uniform(1, n as u32);
        t.chunks = vec![0; n];
        t
    };
    let bound = KEPT_CHUNKS_MAX as usize;
    let mut c = clip();
    c.tracks = vec![many(bound)];
    assert_eq!(one_range(&c), 0..1, "exactly the bound");
    c.tracks = vec![many(bound + 1)];
    assert_eq!(refusal(&c.bytes()), Some(Odd("chunks")));
    // Over all kept tracks.
    c.tracks = vec![many(bound / 2 + 1), many(bound / 2)];
    assert_eq!(refusal(&c.bytes()), Some(Odd("chunks")));
    c.tracks = vec![many(bound / 2), many(bound / 2)];
    assert_eq!(refusal(&c.bytes()), None);
}

#[test]
fn a_removed_tracks_chunks_do_not_count() {
    let mut gone = video();
    gone.hdlr = hdlr(b"meta");
    gone.stsc = stsc(&[(1, 1)]);
    gone.sizes = stsz_uniform(1, KEPT_CHUNKS_MAX as u32 + 1);
    gone.chunks = vec![0; KEPT_CHUNKS_MAX as usize + 1];
    let mut c = clip();
    c.tracks.push(gone);
    assert_eq!(ranges(&c.bytes(), c.base()), BASE_RANGES);
}

// Sample entries (critic M6).

#[test]
fn audio_children_start_where_the_layout_says() {
    // (major brand, `stsd` version, entry version, where the children are)
    for (major, stsd_version, version, at) in [
        // ISO: version 0, and a version 1 entry in a version 1 `stsd` (`AudioSampleEntryV1`).
        (Some(b"isom"), 0, 0, 28),
        (Some(b"isom"), 1, 1, 28),
        // An ISO brand, `stsd` version 0 and an entry above 0: QuickTime's layout.
        (Some(b"isom"), 0, 1, 44),
        (Some(b"isom"), 0, 2, 64),
        // The major brand `qt  `.
        (Some(b"qt  "), 0, 0, 28),
        (Some(b"qt  "), 0, 1, 44),
        (Some(b"qt  "), 1, 1, 44),
        (Some(b"qt  "), 0, 2, 64),
        // No `ftyp`.
        (None, 0, 0, 28),
        (None, 0, 1, 44),
        (None, 1, 1, 44),
        (None, 0, 2, 64),
    ] {
        let good = audio_at(b"mp4a", version, at, &esds());
        let c = with_sound(major.map(|m: &[u8; 4]| m), stsd_version, &good);
        assert_eq!(
            ranges(&c.bytes(), c.base()),
            BASE_RANGES,
            "{major:?} {stsd_version} {version}"
        );
        // Children written at any other layout's offset do not parse there: the pick is what
        // this test proves, the fixed bytes are all `0xff`.
        for wrong in [28, 44, 64] {
            if wrong == at {
                continue;
            }
            let bad = audio_at(b"mp4a", version, wrong, &esds());
            let c = with_sound(major.map(|m: &[u8; 4]| m), stsd_version, &bad);
            assert_eq!(
                refusal(&c.bytes()),
                Some(Odd("sample entry")),
                "{major:?} {stsd_version} {version} at {wrong}"
            );
        }
    }
}

#[test]
fn a_quicktime_entry_of_an_unknown_version_is_refused() {
    for version in [3, 4, u16::MAX] {
        let entry = audio_at(b"mp4a", version, 64, &[]);
        for major in [Some(b"qt  "), None] {
            let c = with_sound(major, 0, &entry);
            assert_eq!(refusal(&c.bytes()), Some(Odd("sample entry")), "{version}");
        }
    }
}

#[test]
fn a_wave_is_walked_with_its_null_box_and_a_short_tail() {
    let entry = |children: &[u8]| audio_at(b"mp4a", 1, 44, children);
    for good in [
        wave(),
        // The terminator as FFmpeg writes it, in the entry too.
        cat(&[&wave(), &bx(&[0; 4], &[])]),
        // A tail of 1 to 7 bytes, in the `wave` and in the entry.
        cat(&[&wave(), &[0; 4]]),
        bx(b"wave", &cat(&[&esds(), &[0; 7]])),
        bx(b"wave", &cat(&[&esds(), &[0; 1]])),
        // A null box of size 0 and type 0: to the end of the `wave`.
        bx(b"wave", &cat(&[&esds(), &[0; 8]])),
    ] {
        let c = with_sound(Some(b"qt  "), 0, &entry(&good));
        assert_eq!(ranges(&c.bytes(), c.base()), BASE_RANGES);
    }
}

#[test]
fn a_broken_child_in_a_wave_is_refused() {
    for broken in broken_boxes() {
        let entry = audio_at(b"mp4a", 1, 44, &bx(b"wave", &cat(&[&esds(), &broken])));
        let c = with_sound(Some(b"qt  "), 0, &entry);
        assert_eq!(refusal(&c.bytes()), Some(Odd("sample entry")));
    }
}

#[test]
fn a_box_inside_another_child_is_not_walked() {
    // Only a `wave` is a container here: bytes in another child stay opaque.
    let entry = audio_at(b"mp4a", 0, 28, &bx(b"abcd", &short_box()));
    let c = with_sound(Some(b"isom"), 0, &entry);
    assert_eq!(ranges(&c.bytes(), c.base()), BASE_RANGES);
}

#[test]
fn lpcm_in_a_version_2_entry_is_read() {
    // QuickTime's way to say uncompressed sound, with a size per sample (no legacy shape).
    let c = {
        let mut c = with_sound(
            Some(b"qt  "),
            0,
            &audio_at(b"lpcm", 2, 64, &bx(b"chan", &[0; 12])),
        );
        c.tracks[1].sizes = stsz_each(&[16, 16, 16]);
        c.tracks[1].stts = stts(&[(3, 2)]);
        c
    };
    assert_eq!(ranges(&c.bytes(), c.base()), BASE_RANGES);
}

#[test]
fn a_visual_entry_too_short_or_with_a_broken_child_is_refused() {
    let mut short = visual(b"avc1", &[]);
    short.truncate(8 + 77);
    let n = short.len() as u32;
    short[..4].copy_from_slice(&n.to_be_bytes());
    let entries = [
        short,
        visual(b"avc1", &cut_box(b"avcC", &[0; 4], 1)),
        visual(b"avc1", &short_box()),
        visual(b"avc1", &overflowing_box()),
    ];
    for entry in entries {
        let mut c = clip();
        c.tracks[0].stsd = stsd(0, &entry);
        assert_eq!(refusal(&c.bytes()), Some(Odd("sample entry")));
    }
    // Exactly the fixed bytes, a tail of a few bytes (QuickTime's 32-bit zero).
    for good in [visual(b"avc1", &[]), visual(b"avc1", &[0; 4])] {
        let mut c = clip();
        c.tracks[0].stsd = stsd(0, &good);
        assert_eq!(refusal(&c.bytes()), None);
    }
}

#[test]
fn a_sound_entry_too_short_is_refused() {
    let short = bx(b"mp4a", &[0, 0, 0, 0, 0, 0, 0, 1, 0]);
    let c = with_sound(Some(b"isom"), 0, &short);
    assert_eq!(refusal(&c.bytes()), Some(Odd("sample entry")));
    let mut fixed = audio_at(b"mp4a", 0, 28, &[]);
    fixed.truncate(8 + 27);
    let n = fixed.len() as u32;
    fixed[..4].copy_from_slice(&n.to_be_bytes());
    let c = with_sound(Some(b"isom"), 0, &fixed);
    assert_eq!(refusal(&c.bytes()), Some(Odd("sample entry")));
    // A QuickTime version 1 entry with only ISO's fixed bytes.
    let c = with_sound(Some(b"qt  "), 0, &audio_at(b"mp4a", 1, 28, &[]));
    assert_eq!(refusal(&c.bytes()), Some(Odd("sample entry")));
}

#[test]
fn the_entry_layout_of_a_movie_file_is_kept_for_the_cleaner() {
    assert!(
        read(&with_sound(None, 0, &audio_at(b"sowt", 0, 28, &[])).bytes())
            .unwrap()
            .quicktime
    );
    let qt = with_sound(Some(b"qt  "), 0, &audio_at(b"sowt", 0, 28, &[]));
    assert!(read(&qt.bytes()).unwrap().quicktime);
    assert!(!read(&clip().bytes()).unwrap().quicktime);
}

// Protected content (critic L4).

#[test]
fn saio_in_a_kept_track_is_refused() {
    let mut c = clip();
    c.tracks[1].more_stbl = full_box(b"saio", 0, &[0; 8]);
    assert_eq!(refusal(&c.bytes()), Some(Odd("saio")));
}

#[test]
fn encrypted_sample_entries_are_refused() {
    let mut c = clip();
    c.tracks[0].stsd = stsd(0, &visual(b"encv", &[]));
    assert_eq!(refusal(&c.bytes()), Some(Odd("encrypted")));
    let c = with_sound(Some(b"isom"), 0, &audio_at(b"enca", 0, 28, &[]));
    assert_eq!(refusal(&c.bytes()), Some(Odd("encrypted")));
    // The second entry too.
    let mut c = clip();
    c.tracks[0].stsd = full_box(
        b"stsd",
        0,
        &cat(&[
            &2u32.to_be_bytes(),
            &visual(b"avc1", &[]),
            &visual(b"encv", &[]),
        ]),
    );
    assert_eq!(refusal(&c.bytes()), Some(Odd("encrypted")));
}

// Legacy sound (critic H1).

/// The sound track with 8 samples in two chunks, of `stsz` and `stts`.
fn sound(entry: &[u8], sizes: Vec<u8>, runs: &[(u32, u32)]) -> Clip {
    let mut c = with_sound(Some(b"qt  "), 0, entry);
    c.tracks[1].stsc = stsc(&[(1, 4)]);
    c.tracks[1].sizes = sizes;
    c.tracks[1].stts = stts(runs);
    c
}

#[test]
fn legacy_sound_with_a_uniform_size_is_refused() {
    let sowt = audio_at(b"sowt", 0, 28, &[]);
    // Old writers' 1, and the bytes per frame as FFmpeg writes them: the same shape.
    for size in [1, 2, 4] {
        let c = sound(&sowt, stsz_uniform(size, 8), &[(8, 1)]);
        assert_eq!(refusal(&c.bytes()), Some(Odd("legacy audio")), "{size}");
    }
    // Every run counts.
    let c = sound(&sowt, stsz_uniform(1, 8), &[(4, 1), (4, 1)]);
    assert_eq!(refusal(&c.bytes()), Some(Odd("legacy audio")));
}

#[test]
fn legacy_sound_with_a_size_per_sample_is_refused_too() {
    // FFmpeg's chunk path ignores the `stsz` entries whichever way they are given (LOW-2).
    let sowt = audio_at(b"sowt", 0, 28, &[]);
    for sizes in [[4u32; 8], [2, 2, 4, 2, 2, 2, 2, 2]] {
        let c = sound(&sowt, stsz_each(&sizes), &[(8, 1)]);
        assert_eq!(refusal(&c.bytes()), Some(Odd("legacy audio")), "{sizes:?}");
    }
    // Not of duration 1: kept.
    let c = sound(&sowt, stsz_each(&[4; 8]), &[(8, 2)]);
    assert_eq!(
        ranges(&c.bytes(), c.base()),
        [0..33, 40..60, 64..80, 100..116]
    );
}

#[test]
fn the_aac_shape_with_a_uniform_size_is_kept() {
    let mp4a = audio_at(b"mp4a", 0, 28, &esds());
    let c = sound(&mp4a, stsz_uniform(4, 8), &[(8, 1024)]);
    assert_eq!(
        ranges(&c.bytes(), c.base()),
        [0..33, 40..60, 64..80, 100..116]
    );
    // One run that is not of duration 1 is enough.
    let c = sound(&mp4a, stsz_uniform(4, 8), &[(4, 1), (4, 2)]);
    assert_eq!(refusal(&c.bytes()), None);
}

#[test]
fn a_kept_sound_track_without_a_whole_stts_is_refused() {
    for broken in [
        Vec::new(),
        bx(b"stts", &[0; 7]),
        // A count past the table, a version that is not 0.
        full_box(b"stts", 0, &[0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 4, 0]),
        full_box(b"stts", 1, &stts(&[(3, 1024)])[12..]),
        // Runs that do not add up to the samples.
        stts(&[(2, 1024)]),
        stts(&[(4, 1024)]),
        stts(&[]),
    ] {
        let mut c = clip();
        c.tracks[1].stts = broken;
        assert_eq!(refusal(&c.bytes()), Some(Odd("stts")));
    }
}

#[test]
fn a_video_track_needs_no_stts_and_a_removed_sound_track_none_either() {
    let mut c = clip();
    assert!(c.tracks[0].stts.is_empty());
    c.tracks[1].hdlr = hdlr(b"meta");
    c.tracks[1].stts = Vec::new();
    assert_eq!(ranges(&c.bytes(), c.base()), [0..33, 40..60]);
}

// The trailer (critic M5).

/// Trailers whose first bytes read as no whole box.
fn trailers() -> Vec<Vec<u8>> {
    vec![
        // A size past the end of the file.
        vec![0xde; 40],
        cut_box(b"SEFT", b"made by a phone", 1),
        // A size below its header, a 64-bit size that overflows.
        short_box(),
        overflowing_box(),
        // Fewer than 8 bytes.
        vec![0xde],
        vec![0xde; 7],
        // A `uuid` too short for its own extended type.
        cut_box(b"uuid", &[0; 4], 0),
    ]
}

#[test]
fn what_follows_the_last_valid_box_is_a_trailer_and_is_dropped() {
    for trailer in trailers() {
        for moov_first in [false, true] {
            let mut c = clip();
            c.moov_first = moov_first;
            c.after = trailer.clone();
            let f = c.bytes();
            assert_eq!(ranges(&f, c.base()), BASE_RANGES);
            let whole = f.len() - trailer.len();
            assert_eq!(plan(&f).unwrap().cleaned_len(), whole as u64);
            assert_eq!(read(&f).unwrap().top.len(), 3);
        }
    }
}

#[test]
fn a_kept_range_at_or_past_the_trailer_is_refused() {
    // The `mdat` itself is cut: its samples lie in what is now a trailer.
    let mut c = clip();
    c.moov_first = true;
    c.mdat_form = Form::Cut;
    assert_eq!(refusal(&c.bytes()), Some(Odd("trailer")));
    // A chunk behind an invalid box, one that ends in it, one that starts in it.
    for offset in [c.mdat.len() as u64 + 9, 100] {
        let mut c = clip();
        c.moov_first = true;
        c.mdat = vec![0; 120];
        c.after = vec![0xde; 200];
        let base = c.base();
        c.tracks[1].offsets = Some(stco(&[base + 64, base + offset]));
        c.tracks[1].sizes = stsz_uniform(16, 3);
        c.tracks[1].stts = stts(&[(3, 1024)]);
        let f = c.bytes();
        if offset == 100 {
            assert_eq!(refusal(&f), None, "16 bytes inside the mdat");
            let mut c = c.clone();
            c.tracks[1].sizes = stsz_uniform(16, 3);
            c.mdat = vec![0; 110];
            c.tracks[1].offsets = Some(stco(&[base + 64, base + 100]));
            assert_eq!(refusal(&c.bytes()), Some(Odd("trailer")), "ends in it");
        } else {
            assert_eq!(refusal(&f), Some(Odd("trailer")), "starts past it");
        }
    }
}

#[test]
fn a_cut_mdat_with_no_kept_sample_is_a_trailer() {
    let mut c = clip();
    c.moov_first = true;
    c.after = cut_box(b"mdat", &[0xab; 32], 1000);
    let f = c.bytes();
    assert_eq!(ranges(&f, c.base()), BASE_RANGES);
    assert_eq!(plan(&f).unwrap().cleaned_len(), f.len() as u64 - 40);
}

#[test]
fn no_moov_before_the_first_invalid_box_is_refused() {
    let mut c = clip();
    c.before = short_box();
    assert_eq!(refusal(&c.bytes()), Some(Odd("no moov")));
    // A `moov` that is cut is no `moov`.
    let mut c = clip();
    c.moov_form = Form::Cut;
    assert_eq!(refusal(&c.bytes()), Some(Odd("no moov")));
}

#[test]
fn a_valid_box_before_the_trailer_gets_the_normal_rows() {
    let mut c = clip();
    c.after = cat(&[&bx(b"moof", &[]), &[0xde; 40]]);
    assert_eq!(refusal(&c.bytes()), Some(Odd("moof")));
    let mut c = clip();
    c.after = cat(&[&c.moov_box(0), &[0xde; 40]]);
    assert_eq!(refusal(&c.bytes()), Some(Odd("two moov")));
    // One the walk reaches, of an unknown type, is no trailer.
    let mut c = clip();
    c.after = cat(&[&bx(b"sefd", &[1; 16]), &[0xde; 40]]);
    let f = c.bytes();
    assert_eq!(plan(&f).unwrap().cleaned_len(), f.len() as u64 - 40);
}

#[test]
fn what_follows_the_first_invalid_box_is_never_read() {
    // A `moof` and a second `moov` behind it would refuse; they are the trailer.
    for hidden in [bx(b"moof", &[]), clip().moov_box(0)] {
        let mut c = clip();
        c.after = cat(&[&short_box(), &hidden]);
        let f = c.bytes();
        assert_eq!(ranges(&f, c.base()), BASE_RANGES);
        let at = (f.len() - c.after.len()) as u64;
        assert_eq!(plan(&f).unwrap().cleaned_len(), at);
        // A read there would fail.
        let mut r = FailsFrom {
            inner: Cursor::new(&f),
            at: at + 8,
            to: u64::MAX,
        };
        let answer = plan_movie_clean(&mut r, f.len() as u64, &mut || Duration::ZERO);
        assert_eq!(answer.map(|p| p.cleaned_len()), Ok(at));
    }
}

// The clock and the reads.

/// A reader that fails every read that touches `at..to`.
struct FailsFrom<R> {
    inner: R,
    at: u64,
    to: u64,
}

impl<R: Read + Seek> Read for FailsFrom<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let pos = self.inner.stream_position()?;
        if pos + buf.len() as u64 > self.at && pos < self.to {
            return Err(io::Error::other("no"));
        }
        self.inner.read(buf)
    }
}

impl<R: Seek> Seek for FailsFrom<R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.inner.seek(to)
    }
}

#[test]
fn the_clock_is_looked_at_before_each_read() {
    // A `moov` of three pieces.
    let mut c = clip();
    c.moov_more = bx(b"free", &vec![0; 5 << 19]);
    let f = c.bytes();
    let mut reads = 0;
    let reading = read_movie(&mut Cursor::new(&f), f.len() as u64, &mut || {
        reads += 1;
        Duration::ZERO
    });
    assert!(reading.is_ok());
    // The first bytes, three top-level headers, the major brand, the three pieces.
    assert_eq!(reads, 8);
    // And the look at the result, which is on the same clock.
    let mut reads = 0;
    plan_movie_clean(&mut Cursor::new(&f), f.len() as u64, &mut || {
        reads += 1;
        Duration::ZERO
    })
    .unwrap();
    assert!(reads > 8, "{reads}");
    for passes_at in 0..reads {
        let mut seen = 0;
        let answer = plan_movie_clean(&mut Cursor::new(&f), f.len() as u64, &mut || {
            seen += 1;
            if seen > passes_at {
                TIME_MAX + Duration::from_millis(1)
            } else {
                Duration::ZERO
            }
        });
        assert_eq!(answer.err(), Some(NotCleanable::Clock), "{passes_at}");
    }
    // Exactly the bound has not passed it.
    let answer = plan_movie_clean(&mut Cursor::new(&f), f.len() as u64, &mut || TIME_MAX);
    assert_eq!(answer.err(), None);
}

#[test]
fn a_read_that_fails_is_refused_wherever_it_fails() {
    let f = clip().bytes();
    let len = f.len() as u64;
    // Every prefix the walk reads: the head, a header, the brand, the `moov`.
    for at in 0..clip().ftyp.len() as u64 + 16 {
        let mut r = FailsFrom {
            inner: Cursor::new(&f),
            at,
            to: u64::MAX,
        };
        let answer = plan_movie_clean(&mut r, len, &mut || Duration::ZERO);
        assert_eq!(answer.err(), Some(Odd("read")), "{at}");
    }
    let mut r = FailsFrom {
        inner: Cursor::new(&f),
        at: len - 1,
        to: u64::MAX,
    };
    let answer = plan_movie_clean(&mut r, len, &mut || Duration::ZERO);
    assert_eq!(answer.err(), Some(Odd("read")), "the last byte of the moov");
}

#[test]
fn a_file_shorter_than_it_was_said_to_be_is_refused() {
    let f = clip().bytes();
    let answer = plan_movie_clean(
        &mut Cursor::new(&f[..f.len() - 1]),
        f.len() as u64,
        &mut || Duration::ZERO,
    );
    assert_eq!(answer.err(), Some(Odd("read")));
}

#[test]
fn a_reason_is_a_fixed_word_and_says_nothing_of_the_file() {
    assert_eq!(NotCleanable::NotMovie.reason(), "not a movie");
    assert_eq!(NotCleanable::Clock.reason(), "clock");
    assert_eq!(Odd("moof").reason(), "moof");
    assert_eq!(
        format!("{}", Odd("moof")),
        "an ISO-BMFF movie this build does not clean: moof"
    );
    let plan = plan(&clip().bytes()).unwrap();
    let debug = format!("{plan:?}");
    assert!(debug.contains("end") && !debug.contains("moov"), "{debug}");
}

#[test]
fn no_cut_or_flipped_byte_panics() {
    let mut c = clip();
    c.moov_first = true;
    let f = c.bytes();
    for n in 0..f.len() {
        let _ = plan(&f[..n]);
    }
    for at in 0..f.len() {
        for byte in [0, 1, 0x7f, 0x80, 0xff] {
            let mut g = f.clone();
            g[at] = byte;
            let _ = plan(&g);
        }
    }
}

// Hostile files (A4): the work is bound by the tables, the reads by `len`.

/// A reader that remembers the furthest byte it handed out.
struct Watch<'a> {
    inner: Cursor<&'a [u8]>,
    high: u64,
}

impl<'a> Watch<'a> {
    fn new(f: &'a [u8]) -> Self {
        Self {
            inner: Cursor::new(f),
            high: 0,
        }
    }
}

impl Read for Watch<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let pos = self.inner.stream_position()?;
        let n = self.inner.read(buf)?;
        self.high = self.high.max(pos + n as u64);
        Ok(n)
    }
}

impl Seek for Watch<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.inner.seek(to)
    }
}

fn visited_by<T>(work: impl FnOnce() -> T) -> (T, u64) {
    tables::VISITED.with(|v| v.set(0));
    let out = work();
    (out, tables::VISITED.with(|v| v.get()))
}

fn many_chunks(n: usize, stsc: Vec<u8>, sizes: Vec<u8>) -> Clip {
    let mut t = video();
    t.stsc = stsc;
    t.sizes = sizes;
    t.chunks = vec![0; n];
    let mut c = clip();
    c.tracks = vec![t];
    c
}

#[test]
fn the_work_is_bound_by_the_tables_never_by_a_count_the_file_claims() {
    // 3.9 M chunk offsets (a `moov` of 15.6 MiB), runs and a uniform size at the top of 32 bits:
    // refused by the chunk bound before one entry is visited.
    let c = many_chunks(
        3_900_000,
        stsc(&[(1, u32::MAX - 1)]),
        stsz_uniform(u32::MAX, u32::MAX),
    );
    let f = c.bytes();
    assert!(f.len() as u64 <= MOOV_MAX + 1000);
    let (answer, seen) = visited_by(|| read(&f).err());
    assert_eq!(answer, Some(Odd("chunks")));
    assert!(seen <= 4, "{seen}");
    // At the chunk bound the first chunk's run overshoots the samples: ended at once.
    let c = many_chunks(
        KEPT_CHUNKS_MAX as usize,
        stsc(&[(1, u32::MAX - 1)]),
        stsz_uniform(u32::MAX, u32::MAX),
    );
    let f = c.bytes();
    let (answer, seen) = visited_by(|| read(&f).err());
    assert_eq!(
        answer,
        Some(Odd("outside mdat")),
        "the first chunk is far past the file"
    );
    assert!(seen <= 4, "{seen}");
    // A whole walk of the most chunks that are allowed: one visit per chunk and run.
    let n = KEPT_CHUNKS_MAX as usize;
    let c = many_chunks(n, stsc(&[(1, 1)]), stsz_uniform(1, n as u32));
    let f = c.bytes();
    let (answer, seen) = visited_by(|| read(&f).err());
    assert_eq!(answer, None);
    assert!(seen <= 3 * n as u64, "{seen}");
}

#[test]
fn many_runs_are_walked_once_not_once_per_chunk() {
    // 10,000 runs of one sample each, then one run for the rest: 20,000 chunks.
    let mut runs: Vec<(u32, u32)> = (1..=10_000).map(|i| (i, 1)).collect();
    runs.push((10_001, 1));
    let c = many_chunks(20_000, stsc(&runs), stsz_uniform(1, 20_000));
    let f = c.bytes();
    let (answer, seen) = visited_by(|| read(&f).err());
    assert_eq!(answer, None);
    // Chunks, runs, and the per-chunk sums: a walk that starts its runs again would be near 10^8.
    assert!(seen <= 4 * 20_000, "{seen}");
}

#[test]
fn no_cut_or_flipped_byte_reads_past_len() {
    use crate::sample::{SampleLocated, sample_clip};
    let mut files = vec![clip().bytes(), {
        let mut c = clip();
        c.moov_first = true;
        c.bytes()
    }];
    for kind in [SampleLocated::Clip, SampleLocated::ClipMov] {
        files.push(sample_clip(kind).unwrap().bytes);
    }
    for f in &files {
        for n in 0..f.len() {
            let mut r = Watch::new(f);
            let _ = plan_movie_clean(&mut r, n as u64, &mut || Duration::ZERO);
            assert!(r.high <= n as u64, "cut at {n}: read to {}", r.high);
        }
        for at in 0..f.len() {
            for byte in [0, 1, 0x7f, 0x80, 0xff] {
                let mut g = f.clone();
                g[at] = byte;
                let mut r = Watch::new(&g);
                let _ = plan_movie_clean(&mut r, g.len() as u64, &mut || Duration::ZERO);
                assert!(r.high <= g.len() as u64);
            }
        }
    }
}

#[test]
fn a_refusal_holds_no_byte_of_the_input_in_its_debug_or_reason() {
    let f = crate::sample::sample_clip(crate::sample::SampleLocated::Clip)
        .unwrap()
        .bytes;
    let mut seen = 0;
    let mut check = |g: &[u8]| {
        if let Err(why) = plan(g) {
            seen += 1;
            let text = format!("{why:?}|{why}|{}", why.reason());
            assert!(!text.contains("CANARY") && text.len() < 120, "{text}");
            assert_eq!(format!("{why:?}"), format!("{:?}", why.clone()));
        }
    };
    for n in 0..f.len() {
        check(&f[..n]);
    }
    for at in 0..f.len() {
        let mut g = f.clone();
        g[at] ^= 0xff;
        check(&g);
    }
    assert!(seen > 100, "{seen}");
}
