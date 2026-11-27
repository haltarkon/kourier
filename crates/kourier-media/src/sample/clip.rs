//! The clips of [`SampleLocated`]: a movie's real structure (tracks, tables, samples at the offsets
//! the tables name), a made-up location, a distinct marker in every place a clean must empty, and a
//! marker of what must stay in what a decoder needs. No real footage, no binary fixture.

use std::ops::Range;

use super::{PLACE_ISO6709, SampleLocated, XYZ, bmff_box as bx, full_box as fb, quicktime_meta};

/// The first bytes of a clip's markers: a cleaned clip holds these nowhere. (Four-byte fields a clean
/// empties hold shorter markers of their own, which only this crate's tests name.)
pub const SAMPLE_CANARY: &[u8] = b"CANARY";

/// A clip and what a test of its cleaning compares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SampleClip {
    /// The file: what [`super::sample_located`] gives.
    pub bytes: Vec<u8>,
    /// The bytes of the kept tracks' samples, laid out by hand, not read from the tables. A clean
    /// leaves them as they are, where they are.
    pub kept: Vec<Range<u64>>,
    /// How many bytes at the end a clean drops.
    pub trailer: u64,
}

/// The clip of `kind`, `None` for a kind that is no clip.
pub fn sample_clip(kind: SampleLocated) -> Option<SampleClip> {
    match kind {
        SampleLocated::Clip => Some(mp4()),
        SampleLocated::ClipMov => Some(mov()),
        SampleLocated::ClipStubborn => Some(stubborn()),
        SampleLocated::Jpeg | SampleLocated::Heic | SampleLocated::Mp4 | SampleLocated::Mov => None,
        SampleLocated::M4a => None,
    }
}

/// The marker of a place a clean must empty.
pub(crate) fn marker(place: &str) -> Vec<u8> {
    format!("CANARY:{place};").into_bytes()
}

/// A marker that fits the 1 to 7 bytes at the end of a container, which no walk reads as a box.
pub(crate) fn tail(which: u8) -> [u8; 7] {
    let mut t = *b"CANARY?";
    t[6] = which;
    t
}

/// The marker of what a clean must leave as it is.
pub(crate) fn keep(place: &str) -> Vec<u8> {
    format!("KEEP:{place};").into_bytes()
}

fn cat(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

fn be32s(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

fn count_of(n: usize) -> [u8; 4] {
    u32::try_from(n).unwrap_or(0).to_be_bytes()
}

/// A `uuid` box.
fn uuid(id: &[u8; 16], payload: &[u8]) -> Vec<u8> {
    bx(b"uuid", &cat(&[id, payload]))
}

const SOME_UUID: [u8; 16] = [0x11; 16];

fn mvhd(version: u8, created: &[u8], modified: &[u8]) -> Vec<u8> {
    let mut p = cat(&[created, modified]);
    p.extend(1000u32.to_be_bytes());
    p.resize(if version == 0 { 96 } else { 108 }, 0);
    fb(b"mvhd", version, &p)
}

fn tkhd(version: u8, created: &[u8], modified: &[u8], id: u32) -> Vec<u8> {
    let mut p = cat(&[created, modified]);
    p.extend(id.to_be_bytes());
    p.resize(if version == 0 { 80 } else { 92 }, 0);
    fb(b"tkhd", version, &p)
}

fn mdhd(version: u8, created: &[u8], modified: &[u8]) -> Vec<u8> {
    let mut p = cat(&[created, modified]);
    p.extend(600u32.to_be_bytes());
    p.resize(if version == 0 { 20 } else { 32 }, 0);
    fb(b"mdhd", version, &p)
}

/// A `hdlr`: component type, handler type, manufacturer, flags, flags mask, name.
fn hdlr(handler: &[u8; 4], manufacturer: &[u8; 4], name: &[u8]) -> Vec<u8> {
    fb(
        b"hdlr",
        0,
        &cat(&[b"mhlr", handler, manufacturer, &[0; 8], name]),
    )
}

/// The self-contained `dinf` of a track, with `dinf_more` after its `dref`, whose own end is `end`.
fn dinf(end: &[u8], dinf_more: &[u8]) -> Vec<u8> {
    let dref = fb(
        b"dref",
        0,
        &cat(&[&count_of(1), &bx(b"url ", &[0, 0, 0, 1]), end]),
    );
    bx(b"dinf", &cat(&[&dref, dinf_more]))
}

fn stsd(version: u8, entries: &[u8], end: &[u8]) -> Vec<u8> {
    fb(b"stsd", version, &cat(&[&count_of(1), entries, end]))
}

/// A visual sample entry: its 78 fixed bytes, then `children`.
fn visual(typ: &[u8; 4], vendor: &[u8; 4], name: &[u8], children: &[u8]) -> Vec<u8> {
    let mut p = vec![0; 78];
    p[7] = 1;
    p[12..16].copy_from_slice(vendor);
    p[24..28].copy_from_slice(&[0x01, 0x40, 0x00, 0xf0]);
    p[42] = u8::try_from(name.len()).unwrap_or(31).min(31);
    p[43..43 + name.len().min(31)].copy_from_slice(&name[..name.len().min(31)]);
    p[74..78].copy_from_slice(&[0, 24, 0xff, 0xff]);
    p.extend(children);
    bx(typ, &p)
}

/// An audio sample entry with `at` fixed bytes, then `children`.
fn audio(typ: &[u8; 4], version: u16, vendor: &[u8; 4], at: usize, children: &[u8]) -> Vec<u8> {
    let mut p = vec![0, 0, 0, 0, 0, 0, 0, 1];
    p.extend(version.to_be_bytes());
    p.extend([0, 0]);
    p.extend(vendor);
    p.extend([0, 2, 0, 16, 0, 0, 0, 0, 0xac, 0x44, 0, 0]);
    p.resize(at, 0);
    p.extend(children);
    bx(typ, &p)
}

fn stts(runs: &[u32], slack: &[u8]) -> Vec<u8> {
    fb(
        b"stts",
        0,
        &cat(&[&count_of(runs.len() / 2), &be32s(runs), slack]),
    )
}

fn stsc(runs: &[u32], slack: &[u8]) -> Vec<u8> {
    fb(
        b"stsc",
        0,
        &cat(&[&count_of(runs.len() / 3), &be32s(runs), slack]),
    )
}

fn stsz_each(sizes: &[u32], slack: &[u8]) -> Vec<u8> {
    fb(
        b"stsz",
        0,
        &cat(&[&[0; 4], &count_of(sizes.len()), &be32s(sizes), slack]),
    )
}

fn stsz_uniform(size: u32, count: usize, slack: &[u8]) -> Vec<u8> {
    fb(
        b"stsz",
        0,
        &cat(&[&size.to_be_bytes(), &count_of(count), slack]),
    )
}

fn stz2_16(sizes: &[u16], slack: &[u8]) -> Vec<u8> {
    let table: Vec<u8> = sizes.iter().flat_map(|s| s.to_be_bytes()).collect();
    fb(
        b"stz2",
        0,
        &cat(&[&[0, 0, 0, 16], &count_of(sizes.len()), &table, slack]),
    )
}

fn stco(offsets: &[u64], slack: &[u8]) -> Vec<u8> {
    let table: Vec<u8> = offsets
        .iter()
        .flat_map(|o| u32::try_from(*o).unwrap_or(0).to_be_bytes())
        .collect();
    fb(b"stco", 0, &cat(&[&count_of(offsets.len()), &table, slack]))
}

fn co64(offsets: &[u64], slack: &[u8]) -> Vec<u8> {
    let table: Vec<u8> = offsets.iter().flat_map(|o| o.to_be_bytes()).collect();
    fb(b"co64", 0, &cat(&[&count_of(offsets.len()), &table, slack]))
}

/// An `edts` with its `elst`.
fn edts(more: &[u8]) -> Vec<u8> {
    let elst = fb(b"elst", 0, &keep("elst"));
    bx(b"edts", &cat(&[&elst, more]))
}

/// A `tref` of one reference kind.
fn tref(kind: &[u8; 4], ids: &[u32], end: &[u8]) -> Vec<u8> {
    bx(b"tref", &cat(&[&bx(kind, &be32s(ids)), end]))
}

/// A track of a kind a clean removes: its table points at one sample at `at`.
fn removed(id: u32, handler: &[u8; 4], place: &str, entry: &[u8], at: u64, size: u32) -> Vec<u8> {
    let stbl = bx(
        b"stbl",
        &cat(&[
            &stsd(0, entry, &[]),
            &stts(&[1, 1], &[]),
            &stsc(&[1, 1, 1], &[]),
            &stsz_each(&[size], &[]),
            &stco(&[at], &[]),
        ]),
    );
    let minf = bx(
        b"minf",
        &cat(&[&fb(b"nmhd", 0, &[]), &dinf(&[], &[]), &stbl]),
    );
    let mdia = bx(
        b"mdia",
        &cat(&[
            &mdhd(0, &[0; 4], &[0; 4]),
            &hdlr(handler, &[0; 4], &marker(place)),
            &minf,
        ]),
    );
    bx(b"trak", &cat(&[&tkhd(0, &[0; 4], &[0; 4], id), &mdia]))
}

/// A sample entry nothing in this file walks: 8 fixed bytes.
fn plain_entry(typ: &[u8; 4]) -> Vec<u8> {
    bx(typ, &[0, 0, 0, 0, 0, 0, 0, 1])
}

/// The `mdat`'s payload as it is laid out.
struct Mdat {
    base: u64,
    bytes: Vec<u8>,
    kept: Vec<Range<u64>>,
}

impl Mdat {
    fn at(base: usize) -> Self {
        Self {
            base: base as u64,
            bytes: Vec::new(),
            kept: Vec::new(),
        }
    }

    fn here(&self) -> u64 {
        self.base + self.bytes.len() as u64
    }

    /// `n` bytes of a kept chunk, at the offset it answers: no value says "marker".
    fn chunk(&mut self, n: u64) -> u64 {
        let at = self.here();
        let start = (at % 199) as u8;
        self.bytes.extend((0..n).map(|i| start ^ (i % 251) as u8));
        self.kept.push(at..at + n);
        at
    }

    /// Bytes no kept sample names, at the offset it answers.
    fn other(&mut self, bytes: &[u8]) -> u64 {
        let at = self.here();
        self.bytes.extend(bytes);
        at
    }
}

/// An MP4 as a phone's muxer writes it, with every place a clean must empty filled. Its `moov` is
/// last, so its tables hold the offsets of an `mdat` already laid out.
fn mp4() -> SampleClip {
    let ftyp = bx(b"ftyp", b"isom\0\0\x02\0isomiso2mp41");
    let before = [
        uuid(b"CANARY:uuid-typ;", &marker("top/uuid")),
        bx(b"free", &marker("top/free")),
        bx(b"skip", &marker("top/skip")),
        bx(b"sefd", &marker("top/sefd")),
        fb(b"meta", 0, &marker("top/meta")),
        bx(b"ftyp", &cat(&[b"isom\0\0\0\0", &marker("top/ftyp2")])),
    ]
    .concat();
    let mut mdat = Mdat::at(ftyp.len() + before.len() + 8);
    let v0 = mdat.chunk(33);
    mdat.other(&marker("mdat/gap"));
    let a0 = mdat.chunk(32);
    let gpmd_sample = marker("gpmd/samples");
    let gpmd_at = mdat.other(&gpmd_sample);
    let v1 = mdat.chunk(20);
    let tx3g_sample = marker("tx3g/samples");
    let tx3g_at = mdat.other(&tx3g_sample);
    let a1 = mdat.chunk(16);
    mdat.other(&marker("mdat/end"));

    let avc1 = visual(
        b"avc1",
        b"vNdV",
        &marker("compressor"),
        &cat(&[
            &bx(b"avcC", &keep("avcC")),
            &uuid(&SOME_UUID, &marker("entry/uuid")),
            &bx(b"udta", &marker("entry/udta")),
            &tail(b'i'),
        ]),
    );
    let video_stbl = bx(
        b"stbl",
        &cat(&[
            &stsd(0, &avc1, &tail(b'h')),
            &stts(&[4, 512], &[]),
            &fb(b"stss", 0, &keep("stss")),
            &stsc(&[1, 3, 1, 2, 1, 1], &marker("slack/stsc")),
            &stsz_each(&[10, 11, 12, 20], &marker("slack/stsz")),
            &stco(&[v0, v1], &marker("slack/stco")),
            &fb(b"meta", 0, &marker("stbl/meta")),
            &uuid(&SOME_UUID, &marker("stbl/uuid")),
            &bx(b"free", &marker("stbl/free")),
            &tail(b'g'),
        ]),
    );
    let video_minf = bx(
        b"minf",
        &cat(&[
            &fb(b"vmhd", 1, &keep("vmhd")),
            &hdlr(b"url ", b"mFrM", &marker("minf/hdlr")),
            &dinf(&tail(b'f'), &tail(b'e')),
            &video_stbl,
            &bx(b"udta", &marker("minf/udta")),
            &tail(b'd'),
        ]),
    );
    let video = bx(
        b"trak",
        &cat(&[
            &tkhd(0, b"TkV1", b"TkV2", 1),
            &edts(&cat(&[&bx(b"udta", &marker("edts/udta")), &tail(b'k')])),
            // The `gpmd` track: this box goes with it.
            &tref(b"cdsc", &[3], &[]),
            &bx(
                b"tapt",
                &cat(&[
                    &fb(b"clef", 0, &keep("clef")),
                    &bx(b"udta", &marker("tapt/udta")),
                    &tail(b'l'),
                ]),
            ),
            &bx(
                b"mdia",
                &cat(&[
                    &mdhd(0, b"TdV1", b"TdV2"),
                    &hdlr(b"vide", b"mFrV", &marker("hdlr/name")),
                    &fb(b"elng", 0, b"en\0"),
                    &video_minf,
                    &bx(b"udta", &marker("mdia/udta")),
                    &bx(b"sefd", &marker("mdia/sefd")),
                    &tail(b'c'),
                ]),
            ),
            &bx(b"udta", &marker("trak/udta")),
            &fb(b"meta", 0, &marker("trak/meta")),
            &uuid(&SOME_UUID, &marker("trak/uuid")),
            &bx(b"sefd", &marker("trak/sefd")),
            &tail(b'b'),
        ]),
    );

    let mp4a = audio(
        b"mp4a",
        0,
        b"vNdA",
        28,
        &cat(&[
            &bx(b"esds", &keep("esds")),
            &uuid(&SOME_UUID, &marker("sound/uuid")),
        ]),
    );
    let sound_stbl = bx(
        b"stbl",
        &cat(&[
            &stsd(0, &mp4a, &[]),
            &stts(&[3, 1024], &marker("slack/stts")),
            &stsc(&[1, 2, 1, 2, 1, 1], &[]),
            &stsz_uniform(16, 3, &marker("slack/uniform")),
            &co64(&[a0, a1], &marker("slack/co64")),
        ]),
    );
    let sound = bx(
        b"trak",
        &cat(&[
            &tkhd(1, b"TkA1TkA2", b"TkA3TkA4", 2),
            // The video track: this box stays, its end goes.
            &tref(b"sync", &[1], &tail(b'm')),
            &bx(
                b"mdia",
                &cat(&[
                    &mdhd(1, b"TdA1TdA2", b"TdA3TdA4"),
                    &hdlr(b"soun", b"mFrA", &marker("sound/hdlr")),
                    &bx(
                        b"minf",
                        &cat(&[&fb(b"smhd", 0, &[0; 4]), &dinf(&[], &[]), &sound_stbl]),
                    ),
                ]),
            ),
        ]),
    );

    let gpmd = removed(
        3,
        b"meta",
        "gpmd/hdlr",
        &plain_entry(b"gpmd"),
        gpmd_at,
        u32::try_from(gpmd_sample.len()).unwrap_or(0),
    );
    let tx3g = removed(
        4,
        b"sbtl",
        "tx3g/hdlr",
        &plain_entry(b"tx3g"),
        tx3g_at,
        u32::try_from(tx3g_sample.len()).unwrap_or(0),
    );

    let mut xyz = u16::try_from(PLACE_ISO6709.len())
        .unwrap_or(0)
        .to_be_bytes()
        .to_vec();
    xyz.extend(0x15c7u16.to_be_bytes());
    xyz.extend(PLACE_ISO6709);
    let moov = bx(
        b"moov",
        &cat(&[
            &mvhd(0, b"TvV1", b"TvV2"),
            &fb(b"iods", 0, &keep("iods")),
            &video,
            &sound,
            &gpmd,
            &tx3g,
            &bx(
                b"udta",
                &cat(&[&bx(&XYZ, &xyz), &bx(b"\xa9cmt", &marker("moov/udta"))]),
            ),
            &fb(b"meta", 0, &marker("moov/meta")),
            &uuid(&SOME_UUID, &marker("moov/uuid")),
            &bx(b"ainf", &marker("moov/ainf")),
            &bx(b"sefd", &marker("moov/sefd")),
            &bx(b"free", &marker("moov/free")),
            &tail(b'a'),
        ]),
    );
    // Reads as a box whose size is past the end of the file: a phone's trailer.
    let trailer = marker("trailer");
    SampleClip {
        bytes: cat(&[&ftyp, &before, &bx(b"mdat", &mdat.bytes), &moov, &trailer]),
        kept: mdat.kept,
        trailer: trailer.len() as u64,
    }
}

/// A MOV as an iPhone writes it: no box before `wide` but `ftyp`, `moov` last, sound in a QuickTime
/// version 1 entry with its `wave`, the location in `moov/meta` and a `mebx` track.
fn mov() -> SampleClip {
    let ftyp = bx(b"ftyp", b"qt  \0\0\x02\0qt  ");
    let before = [
        bx(b"wide", &marker("top/wide")),
        bx(b"pnot", &marker("top/pnot")),
    ]
    .concat();
    let mut mdat = Mdat::at(ftyp.len() + before.len() + 8);
    let v0 = mdat.chunk(30);
    let a0 = mdat.chunk(32);
    let mebx_sample = marker("mebx/samples");
    let mebx_at = mdat.other(&mebx_sample);
    let tmcd_sample = marker("tmcd/samples");
    let tmcd_at = mdat.other(&tmcd_sample);
    mdat.other(&marker("mov/gap"));

    let hvc1 = visual(
        b"hvc1",
        b"vNdQ",
        &marker("qt/compressor"),
        &cat(&[
            &bx(b"hvcC", &keep("hvcC")),
            &bx(b"udta", &marker("qt/entry-udta")),
        ]),
    );
    let video = bx(
        b"trak",
        &cat(&[
            &tkhd(0, b"TkQ1", b"TkQ2", 1),
            // The `tmcd` track, as Apple's files name theirs.
            &tref(b"tmcd", &[4], &[]),
            &bx(
                b"mdia",
                &cat(&[
                    &mdhd(0, b"TdQ1", b"TdQ2"),
                    &hdlr(b"vide", b"mFrQ", &marker("qt/hdlr")),
                    &bx(
                        b"minf",
                        &cat(&[
                            &fb(b"vmhd", 1, &[0; 8]),
                            &hdlr(b"alis", b"mFrD", &marker("qt/data-hdlr")),
                            &dinf(&[], &[]),
                            &bx(
                                b"stbl",
                                &cat(&[
                                    &stsd(0, &hvc1, &[]),
                                    &stts(&[2, 512], &[]),
                                    &stsc(&[1, 2, 1], &[]),
                                    &stz2_16(&[12, 18], &marker("slack/stz2")),
                                    &stco(&[v0], &[]),
                                ]),
                            ),
                        ]),
                    ),
                ]),
            ),
        ]),
    );

    // A null box of size 0 runs to the end of its `wave`: what it reaches over goes.
    let null_box = cat(&[&[0; 8], &marker("wave/null")]);
    let wave = bx(
        b"wave",
        &cat(&[
            &bx(b"frma", b"mp4a"),
            &bx(b"mp4a", &[0; 4]),
            &bx(b"esds", &keep("wave-esds")),
            &bx(b"udta", &marker("wave/udta")),
            &uuid(&SOME_UUID, &marker("wave/uuid")),
            &null_box,
        ]),
    );
    let mp4a = audio(b"mp4a", 1, b"vNdR", 44, &wave);
    let sound = bx(
        b"trak",
        &cat(&[
            &tkhd(0, b"TkR1", b"TkR2", 2),
            &bx(
                b"mdia",
                &cat(&[
                    &mdhd(0, b"TdR1", b"TdR2"),
                    &hdlr(b"soun", b"mFrR", &marker("qt/sound-hdlr")),
                    &bx(
                        b"minf",
                        &cat(&[
                            &fb(b"smhd", 0, &[0; 4]),
                            &dinf(&[], &[]),
                            &bx(
                                b"stbl",
                                &cat(&[
                                    &stsd(0, &mp4a, &[]),
                                    &stts(&[2, 1024], &[]),
                                    &stsc(&[1, 2, 1], &[]),
                                    &stsz_uniform(16, 2, &[]),
                                    &stco(&[a0], &[]),
                                ]),
                            ),
                        ]),
                    ),
                ]),
            ),
        ]),
    );

    // A `mebx` whose key table names the ISO 6709 key, the shape of an iPhone's location track.
    let keyd = bx(b"keyd", b"mdtacom.apple.quicktime.location.ISO6709");
    let keys = bx(b"keys", &bx(&1u32.to_be_bytes(), &keyd));
    let mebx_entry = bx(b"mebx", &cat(&[&[0, 0, 0, 0, 0, 0, 0, 1], &keys]));
    let mebx = removed(
        3,
        b"meta",
        "mebx/hdlr",
        &mebx_entry,
        mebx_at,
        u32::try_from(mebx_sample.len()).unwrap_or(0),
    );
    let tmcd = removed(
        4,
        b"tmcd",
        "tmcd/hdlr",
        &plain_entry(b"tmcd"),
        tmcd_at,
        u32::try_from(tmcd_sample.len()).unwrap_or(0),
    );

    let moov = bx(
        b"moov",
        &cat(&[
            &mvhd(1, b"TvQ1TvQ2", b"TvQ3TvQ4"),
            &quicktime_meta(&bx(b"\xa9mak", &marker("qt/moov-meta"))),
            &video,
            &sound,
            &mebx,
            &tmcd,
            &bx(b"udta", &marker("qt/moov-udta")),
        ]),
    );
    SampleClip {
        bytes: cat(&[&ftyp, &before, &bx(b"mdat", &mdat.bytes), &moov]),
        kept: mdat.kept,
        trailer: 0,
    }
}

/// One track a clean keeps by its handler, whose sample entry still says telemetry.
fn stubborn() -> SampleClip {
    let ftyp = bx(b"ftyp", b"isom\0\0\x02\0isomiso2mp41");
    let mut mdat = Mdat::at(ftyp.len() + 8);
    let v0 = mdat.chunk(24);
    let stbl = bx(
        b"stbl",
        &cat(&[
            &stsd(0, &visual(b"gpmd", &[0; 4], &[], &[]), &[]),
            &stsc(&[1, 2, 1], &[]),
            &stsz_each(&[10, 14], &[]),
            &stco(&[v0], &[]),
        ]),
    );
    let trak = bx(
        b"trak",
        &cat(&[
            &tkhd(0, &[0; 4], &[0; 4], 1),
            &bx(
                b"mdia",
                &cat(&[
                    &mdhd(0, &[0; 4], &[0; 4]),
                    &hdlr(b"vide", &[0; 4], &[0]),
                    &bx(
                        b"minf",
                        &cat(&[&fb(b"vmhd", 1, &[0; 8]), &dinf(&[], &[]), &stbl]),
                    ),
                ]),
            ),
        ]),
    );
    let moov = bx(b"moov", &cat(&[&mvhd(0, &[0; 4], &[0; 4]), &trak]));
    SampleClip {
        bytes: cat(&[&ftyp, &bx(b"mdat", &mdat.bytes), &moov]),
        kept: mdat.kept,
        trailer: 0,
    }
}
