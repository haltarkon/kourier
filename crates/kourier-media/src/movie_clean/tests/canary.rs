//! The table of what leaves and the view of it. THE CANARY: a marker in every place a clean must
//! empty. One test per marker, on the plan BEFORE its result is looked at ([`cleaned`]): a place that
//! survives then shows as its own marker's failure, not as every clip's refusal.

use std::ops::Range;

use super::*;
use crate::location::{Evidence, EvidenceKind, Look, LookFormat, look};
use crate::sample::clip::{keep, marker, tail};
use crate::sample::{PLACE_ISO6709, SAMPLE_CANARY, sample_clip};

use SampleLocated::{Clip as Mp4Clip, ClipMov, ClipStubborn};

fn holds(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// The table of the file, before its result is looked at.
fn table(f: &[u8]) -> MoviePlan {
    unlooked(&read(f).unwrap()).unwrap()
}

fn through(plan: &MoviePlan, f: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    plan.reader(Cursor::new(f)).read_to_end(&mut out).unwrap();
    out
}

fn cleaned(f: &[u8]) -> Vec<u8> {
    through(&table(f), f)
}

/// The boxes at `path` from the file's top level, each as its header.
fn at_path(f: &[u8], path: &[&[u8; 4]]) -> Vec<BoxHeader> {
    fn under(f: &[u8], mut walk: Boxes, path: &[&[u8; 4]], out: &mut Vec<BoxHeader>) {
        while let Some(b) = walk.next(&mut Slice(f)).unwrap() {
            if b.typ == *path[0] {
                if path.len() == 1 {
                    out.push(b);
                } else {
                    under(f, b.children().unwrap(), &path[1..], out);
                }
            }
        }
    }
    let mut out = Vec::new();
    under(f, Boxes::top(f.len() as u64), path, &mut out);
    out
}

fn bytes_of<'a>(f: &'a [u8], b: &BoxHeader) -> &'a [u8] {
    &f[b.payload as usize..b.end as usize]
}

fn types_in(f: &[u8], mut walk: Boxes) -> Vec<[u8; 4]> {
    let mut out = Vec::new();
    while let Some(b) = walk.next(&mut Slice(f)).unwrap() {
        out.push(b.typ);
    }
    out
}

/// Every test of a marker: the file has it, the cleaned file does not.
fn assert_gone(kind: SampleLocated, needle: &[u8]) {
    let f = sample_located(kind);
    assert!(holds(&f, needle), "the fixture has it");
    assert!(
        !holds(&cleaned(&f), needle),
        "{:?} is left",
        needle.escape_ascii().to_string()
    );
}

/// The marker tests and the list of what they name.
macro_rules! gone {
    ($($name:ident: $kind:ident, $needle:expr;)*) => {
        mod gone {
            use super::*;
            $(#[test] fn $name() { assert_gone($kind, &$needle); })*
        }
        fn listed() -> Vec<(SampleLocated, Vec<u8>)> {
            vec![$(($kind, $needle.to_vec()),)*]
        }
    };
}

gone! {
    // The top level: only `ftyp`, `moov` and `mdat` stay.
    top_uuid: Mp4Clip, marker("top/uuid");
    top_uuid_type: Mp4Clip, *b"CANARY:uuid-typ;";
    top_free: Mp4Clip, marker("top/free");
    top_skip: Mp4Clip, marker("top/skip");
    top_unknown: Mp4Clip, marker("top/sefd");
    top_meta: Mp4Clip, marker("top/meta");
    top_second_ftyp: Mp4Clip, marker("top/ftyp2");
    top_wide: ClipMov, marker("top/wide");
    top_pnot: ClipMov, marker("top/pnot");
    trailer: Mp4Clip, marker("trailer");
    // `mdat`: what no kept sample names.
    mdat_gap: Mp4Clip, marker("mdat/gap");
    mdat_end: Mp4Clip, marker("mdat/end");
    mov_mdat_gap: ClipMov, marker("mov/gap");
    samples_of_gpmd: Mp4Clip, marker("gpmd/samples");
    samples_of_tx3g: Mp4Clip, marker("tx3g/samples");
    samples_of_mebx: ClipMov, marker("mebx/samples");
    samples_of_tmcd: ClipMov, marker("tmcd/samples");
    // `moov`.
    moov_udta: Mp4Clip, marker("moov/udta");
    moov_meta: Mp4Clip, marker("moov/meta");
    moov_uuid: Mp4Clip, marker("moov/uuid");
    moov_ainf: Mp4Clip, marker("moov/ainf");
    moov_unknown: Mp4Clip, marker("moov/sefd");
    moov_free: Mp4Clip, marker("moov/free");
    moov_tail: Mp4Clip, tail(b'a');
    the_place: Mp4Clip, *PLACE_ISO6709;
    mov_moov_meta: ClipMov, marker("qt/moov-meta");
    mov_the_place: ClipMov, *PLACE_ISO6709;
    mov_moov_udta: ClipMov, marker("qt/moov-udta");
    // A kept `trak`.
    trak_udta: Mp4Clip, marker("trak/udta");
    trak_meta: Mp4Clip, marker("trak/meta");
    trak_uuid: Mp4Clip, marker("trak/uuid");
    trak_unknown: Mp4Clip, marker("trak/sefd");
    trak_tail: Mp4Clip, tail(b'b');
    edts_udta: Mp4Clip, marker("edts/udta");
    edts_tail: Mp4Clip, tail(b'k');
    tapt_udta: Mp4Clip, marker("tapt/udta");
    tapt_tail: Mp4Clip, tail(b'l');
    tref_tail: Mp4Clip, tail(b'm');
    // A kept `mdia`.
    mdia_udta: Mp4Clip, marker("mdia/udta");
    mdia_unknown: Mp4Clip, marker("mdia/sefd");
    mdia_tail: Mp4Clip, tail(b'c');
    // A kept `hdlr`.
    hdlr_name: Mp4Clip, marker("hdlr/name");
    hdlr_sound_name: Mp4Clip, marker("sound/hdlr");
    hdlr_manufacturer: Mp4Clip, *b"mFrV";
    hdlr_sound_manufacturer: Mp4Clip, *b"mFrA";
    mov_hdlr_name: ClipMov, marker("qt/hdlr");
    mov_hdlr_sound_name: ClipMov, marker("qt/sound-hdlr");
    mov_hdlr_manufacturer: ClipMov, *b"mFrQ";
    // A kept `minf`, `dinf`, `stbl`.
    minf_hdlr_name: Mp4Clip, marker("minf/hdlr");
    minf_hdlr_manufacturer: Mp4Clip, *b"mFrM";
    mov_data_hdlr_name: ClipMov, marker("qt/data-hdlr");
    mov_data_hdlr_manufacturer: ClipMov, *b"mFrD";
    minf_udta: Mp4Clip, marker("minf/udta");
    minf_tail: Mp4Clip, tail(b'd');
    dinf_tail: Mp4Clip, tail(b'e');
    dref_tail: Mp4Clip, tail(b'f');
    stbl_meta: Mp4Clip, marker("stbl/meta");
    stbl_uuid: Mp4Clip, marker("stbl/uuid");
    stbl_free: Mp4Clip, marker("stbl/free");
    stbl_tail: Mp4Clip, tail(b'g');
    // Slack after a table's entries.
    slack_stsc: Mp4Clip, marker("slack/stsc");
    slack_stsz: Mp4Clip, marker("slack/stsz");
    slack_uniform_stsz: Mp4Clip, marker("slack/uniform");
    slack_stz2: ClipMov, marker("slack/stz2");
    slack_stco: Mp4Clip, marker("slack/stco");
    slack_co64: Mp4Clip, marker("slack/co64");
    slack_sound_stts: Mp4Clip, marker("slack/stts");
    // `stsd` and sample entries.
    stsd_tail: Mp4Clip, tail(b'h');
    entry_uuid: Mp4Clip, marker("entry/uuid");
    entry_udta: Mp4Clip, marker("entry/udta");
    entry_tail: Mp4Clip, tail(b'i');
    entry_compressor: Mp4Clip, marker("compressor");
    entry_vendor: Mp4Clip, *b"vNdV";
    sound_entry_uuid: Mp4Clip, marker("sound/uuid");
    sound_entry_vendor: Mp4Clip, *b"vNdA";
    mov_entry_udta: ClipMov, marker("qt/entry-udta");
    mov_entry_compressor: ClipMov, marker("qt/compressor");
    mov_entry_vendor: ClipMov, *b"vNdQ";
    mov_sound_entry_vendor: ClipMov, *b"vNdR";
    // QuickTime's `wave`.
    wave_udta: ClipMov, marker("wave/udta");
    wave_uuid: ClipMov, marker("wave/uuid");
    wave_behind_its_null_box: ClipMov, marker("wave/null");
    // Removed tracks.
    removed_gpmd_track: Mp4Clip, marker("gpmd/hdlr");
    removed_tx3g_track: Mp4Clip, marker("tx3g/hdlr");
    removed_mebx_track: ClipMov, marker("mebx/hdlr");
    removed_tmcd_track: ClipMov, marker("tmcd/hdlr");
    // Times, of version 0 and 1 (T5).
    time_mvhd_v0_created: Mp4Clip, *b"TvV1";
    time_mvhd_v0_modified: Mp4Clip, *b"TvV2";
    time_tkhd_v0_created: Mp4Clip, *b"TkV1";
    time_tkhd_v0_modified: Mp4Clip, *b"TkV2";
    time_mdhd_v0_created: Mp4Clip, *b"TdV1";
    time_mdhd_v0_modified: Mp4Clip, *b"TdV2";
    time_tkhd_v1_created: Mp4Clip, *b"TkA1TkA2";
    time_tkhd_v1_modified: Mp4Clip, *b"TkA3TkA4";
    time_mdhd_v1_created: Mp4Clip, *b"TdA1TdA2";
    time_mdhd_v1_modified: Mp4Clip, *b"TdA3TdA4";
    time_mvhd_v1_created: ClipMov, *b"TvQ1TvQ2";
    time_mvhd_v1_modified: ClipMov, *b"TvQ3TvQ4";
    mov_time_tkhd: ClipMov, *b"TkQ1";
    mov_time_mdhd: ClipMov, *b"TdQ1";
    mov_time_sound_tkhd: ClipMov, *b"TkR1";
    mov_time_sound_mdhd: ClipMov, *b"TdR1";
}

/// How many times `needle` is in `hay`.
fn count(hay: &[u8], needle: &[u8]) -> usize {
    hay.windows(needle.len()).filter(|w| *w == needle).count()
}

#[test]
fn every_marker_of_the_clips_has_its_test() {
    let list = listed();
    for kind in [Mp4Clip, ClipMov] {
        let f = sample_located(kind);
        let of_kind: Vec<_> = list.iter().filter(|(k, _)| *k == kind).collect();
        for (_, needle) in &of_kind {
            assert_eq!(
                count(&f, needle),
                1,
                "{kind:?} {:?} is in one place",
                needle.escape_ascii().to_string()
            );
        }
        let canaries = of_kind
            .iter()
            .filter(|(_, needle)| needle.starts_with(SAMPLE_CANARY))
            .count();
        assert_eq!(count(&f, SAMPLE_CANARY), canaries, "{kind:?}");
    }
}

#[test]
fn no_canary_is_left_and_the_plan_gives_the_same_bytes_as_its_table() {
    for kind in [Mp4Clip, ClipMov] {
        let f = sample_located(kind);
        let out = through(&plan(&f).unwrap(), &f);
        assert!(!holds(&out, SAMPLE_CANARY), "{kind:?}");
        assert_eq!(out, cleaned(&f), "{kind:?}");
    }
}

#[test]
fn the_kept_samples_are_where_they_were_and_all_else_of_the_mdat_is_zero() {
    for kind in [Mp4Clip, ClipMov] {
        let clip = sample_clip(kind).unwrap();
        let f = clip.bytes;
        let out = cleaned(&f);
        for r in &clip.kept {
            let (from, to) = (r.start as usize, r.end as usize);
            assert_eq!(out[from..to], f[from..to], "{kind:?} {r:?}");
            assert!(f[from..to].iter().any(|b| *b != 0), "{kind:?} real bytes");
        }
        let mdat = at_path(&out, &[b"mdat"]);
        assert_eq!(mdat.len(), 1);
        for at in mdat[0].payload..mdat[0].end {
            if !clip.kept.iter().any(|r| r.contains(&at)) {
                assert_eq!(out[at as usize], 0, "{kind:?} {at}");
            }
        }
    }
}

#[test]
fn the_size_is_the_originals_less_its_trailer() {
    for kind in [Mp4Clip, ClipMov] {
        let clip = sample_clip(kind).unwrap();
        let plan = plan(&clip.bytes).unwrap();
        let whole = clip.bytes.len() as u64 - clip.trailer;
        assert_eq!(plan.cleaned_len(), whole, "{kind:?}");
        assert_eq!(through(&plan, &clip.bytes).len() as u64, whole, "{kind:?}");
    }
    assert_ne!(sample_clip(Mp4Clip).unwrap().trailer, 0);
}

#[test]
fn every_byte_that_changed_became_zero_or_a_type_of_free() {
    for kind in [Mp4Clip, ClipMov] {
        let f = sample_located(kind);
        let plan = table(&f);
        let out = through(&plan, &f);
        for (i, (was, now)) in f.iter().zip(&out).enumerate() {
            let in_a_type = plan
                .free
                .iter()
                .any(|at| (*at..*at + 4).contains(&(i as u64)));
            if in_a_type {
                assert!(b"free".contains(now), "{kind:?} {i}");
            } else if was != now {
                assert_eq!(*now, 0, "{kind:?} {i}");
            }
        }
    }
}

#[test]
fn the_output_walks_as_ftyp_moov_mdat_and_free() {
    for kind in [Mp4Clip, ClipMov] {
        let out = cleaned(&sample_located(kind));
        let top = types_in(&out, Boxes::top(out.len() as u64));
        for only in [b"ftyp", b"moov", b"mdat"] {
            assert_eq!(top.iter().filter(|t| *t == only).count(), 1, "{kind:?}");
        }
        assert!(
            top.iter()
                .all(|t| matches!(t, b"ftyp" | b"moov" | b"mdat" | b"free")),
            "{kind:?} {top:?}"
        );
        assert!(top.iter().any(|t| t == b"free"));
    }
}

/// Every `free` at `path` holds nothing.
fn frees_are_empty(out: &[u8], path: &[&[u8; 4]]) {
    for b in at_path(out, path) {
        assert!(bytes_of(out, &b).iter().all(|x| *x == 0), "{path:?}");
    }
}

#[test]
fn each_level_holds_only_what_its_list_allows_and_its_frees_are_empty() {
    for kind in [Mp4Clip, ClipMov] {
        let out = cleaned(&sample_located(kind));
        let moov = at_path(&out, &[b"moov"]);
        for t in types_in(&out, moov[0].children().unwrap()) {
            assert!(
                matches!(&t, b"mvhd" | b"trak" | b"iods" | b"free"),
                "{kind:?} {t:?}"
            );
        }
        let traks = at_path(&out, &[b"moov", b"trak"]);
        assert_eq!(
            traks.len(),
            2,
            "{kind:?}: only the kept tracks are still tracks"
        );
        for trak in &traks {
            for t in types_in(&out, trak.children().unwrap()) {
                assert!(
                    matches!(
                        &t,
                        b"tkhd" | b"edts" | b"mdia" | b"tref" | b"tapt" | b"free"
                    ),
                    "{kind:?} {t:?}"
                );
            }
        }
        for mdia in at_path(&out, &[b"moov", b"trak", b"mdia"]) {
            for t in types_in(&out, mdia.children().unwrap()) {
                assert!(
                    matches!(&t, b"mdhd" | b"hdlr" | b"minf" | b"elng" | b"free"),
                    "{kind:?} {t:?}"
                );
            }
        }
        for path in [
            &[b"free"][..],
            &[b"moov", b"free"],
            &[b"moov", b"trak", b"free"],
            &[b"moov", b"trak", b"mdia", b"free"],
            &[b"moov", b"trak", b"mdia", b"minf", b"free"],
            &[b"moov", b"trak", b"mdia", b"minf", b"stbl", b"free"],
        ] {
            frees_are_empty(&out, path);
        }
    }
}

#[test]
fn what_a_decoder_needs_stays() {
    let out = cleaned(&sample_located(Mp4Clip));
    for place in ["avcC", "esds", "elst", "stss", "vmhd", "clef", "iods"] {
        assert!(holds(&out, &keep(place)), "{place}");
    }
    assert!(holds(&out, b"isom\0\0\x02\0isomiso2mp41"), "the first ftyp");
    let hdlrs = at_path(&out, &[b"moov", b"trak", b"mdia", b"hdlr"]);
    let handlers: Vec<_> = hdlrs.iter().map(|h| &bytes_of(&out, h)[..12]).collect();
    assert_eq!(handlers, [b"\0\0\0\0mhlrvide", b"\0\0\0\0mhlrsoun"]);
    let ids: Vec<_> = at_path(&out, &[b"moov", b"trak", b"tkhd"])
        .iter()
        .map(|t| tables::track_id(bytes_of(&out, t)))
        .collect();
    assert_eq!(ids, [Some(1), Some(2)]);
    let mdhd = at_path(&out, &[b"moov", b"trak", b"mdia", b"mdhd"]);
    assert_eq!(bytes_of(&out, &mdhd[0])[12..16], 600u32.to_be_bytes());
    assert_eq!(bytes_of(&out, &mdhd[1])[20..24], 600u32.to_be_bytes());
    let mvhd = at_path(&out, &[b"moov", b"mvhd"]);
    assert_eq!(bytes_of(&out, &mvhd[0])[12..16], 1000u32.to_be_bytes());
    // The table's entries, not only what follows them.
    let stts = at_path(
        &out,
        &[b"moov", b"trak", b"mdia", b"minf", b"stbl", b"stts"],
    );
    assert_eq!(
        bytes_of(&out, &stts[1])[..16],
        [0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 3, 0, 0, 4, 0]
    );

    let out = cleaned(&sample_located(ClipMov));
    for place in ["hvcC", "wave-esds"] {
        assert!(holds(&out, &keep(place)), "{place}");
    }
    assert!(holds(&out, b"frmamp4a"), "the wave's format");
    let hdlrs = at_path(&out, &[b"moov", b"trak", b"mdia", b"minf", b"hdlr"]);
    assert_eq!(&bytes_of(&out, &hdlrs[0])[..12], b"\0\0\0\0mhlralis");
}

#[test]
fn a_times_field_is_zero_and_its_neighbours_are_not_touched() {
    for (kind, path, times, next) in [
        (Mp4Clip, &[b"moov", b"mvhd"][..], 4..12, 1000u32),
        (ClipMov, &[b"moov", b"mvhd"][..], 4..20, 1000),
        (Mp4Clip, &[b"moov", b"trak", b"tkhd"][..], 4..12, 1),
        (ClipMov, &[b"moov", b"trak", b"tkhd"][..], 4..12, 1),
        (
            Mp4Clip,
            &[b"moov", b"trak", b"mdia", b"mdhd"][..],
            4..12,
            600,
        ),
    ] {
        let out = cleaned(&sample_located(kind));
        let b = at_path(&out, path)[0];
        let p = bytes_of(&out, &b);
        assert!(
            p[times.clone()].iter().all(|x| *x == 0),
            "{kind:?} {path:?}"
        );
        assert_eq!(p[times.end..times.end + 4], next.to_be_bytes(), "{path:?}");
    }
    // Version 1 of a kept track's own boxes.
    let out = cleaned(&sample_located(Mp4Clip));
    let tkhd = at_path(&out, &[b"moov", b"trak", b"tkhd"]);
    assert_eq!(bytes_of(&out, &tkhd[1])[0], 1);
    assert!(bytes_of(&out, &tkhd[1])[4..20].iter().all(|x| *x == 0));
    assert_eq!(bytes_of(&out, &tkhd[1])[20..24], 2u32.to_be_bytes());
}

// Places the clips hold in one shape only: these vary it on the reader's own clip.

const MARK: &[u8] = b"PLANTED-MARKER-1";

/// `MARK` with a number, so a test can tell which is left.
fn mark(n: u8) -> Vec<u8> {
    let mut m = MARK.to_vec();
    m.push(b'a' + n);
    m
}

/// A whole `mvhd`, `tkhd` or `mdhd` whose times hold `MARK`'s first bytes.
fn with_times(typ: &[u8; 4], version: u8, size: usize) -> Vec<u8> {
    let mut p = vec![0; size - 4];
    let times = if version == 0 { 8 } else { 16 };
    p[..times].copy_from_slice(&MARK[..times]);
    full_box(typ, version, &p)
}

/// A whole `mvhd`, `tkhd` or `mdhd` of its standard length plus 8 bytes of canary (LOW-1).
fn with_tail(typ: &[u8; 4], version: u8, size: usize) -> Vec<u8> {
    let mut p = vec![0; size - 4];
    p.extend(b"KCANARY1");
    full_box(typ, version, &p)
}

#[test]
fn bytes_past_the_standard_length_of_a_times_box_are_zeroed() {
    for (version, at) in [(0, 0), (1, 1)] {
        let mut c = clip();
        c.mvhd = with_tail(b"mvhd", version, tables::MVHD[at]);
        c.tracks[0].tkhd = with_tail(b"tkhd", version, tables::TKHD[at]);
        c.tracks[0].mdhd = with_tail(b"mdhd", version, tables::MDHD[at]);
        let f = c.bytes();
        assert_eq!(count(&f, b"KCANARY1"), 3);
        assert!(plan(&f).is_ok(), "version {version}");
        let out = cleaned(&f);
        assert!(!holds(&out, b"KCANARY1"), "version {version}");
        assert!(
            plan(&out).is_ok(),
            "the cleaned file still plans, v{version}"
        );
    }
}

#[test]
fn every_occurrence_of_a_box_with_times_is_zeroed() {
    // M4: a second box of each kind, of either version, whichever comes first.
    for (version, at) in [(0, 0), (1, 1)] {
        let mut c = clip();
        c.moov_more = with_times(b"mvhd", version, tables::MVHD[at]);
        c.tracks[0].more_trak = with_times(b"tkhd", version, tables::TKHD[at]);
        c.tracks[0].more_mdia = with_times(b"mdhd", version, tables::MDHD[at]);
        let f = c.bytes();
        assert_eq!(count(&f, &MARK[..8]), 3);
        assert!(!holds(&cleaned(&f), &MARK[..8]), "version {version}");
    }
    // The first of two.
    let mut c = clip();
    c.mvhd = with_times(b"mvhd", 0, tables::MVHD[0]);
    c.moov_more = sized_full(b"mvhd", 0, tables::MVHD[0]);
    assert!(!holds(&cleaned(&c.bytes()), &MARK[..8]));
}

#[test]
fn a_box_of_a_64_bit_size_or_to_the_end_becomes_free_as_it_stands() {
    let mut c = clip();
    c.before = bx64(b"sefd", &mark(0));
    let f = c.bytes();
    let out = cleaned(&f);
    assert!(!holds(&out, &mark(0)));
    let head = c.ftyp.len();
    assert_eq!(
        out[head..head + 16],
        cat(&[&1u32.to_be_bytes(), b"free", &f[head + 8..head + 16]])
    );

    // A `uuid` of a 64-bit size: its extended type too.
    let mut c = clip();
    c.before = bx64(b"uuid", &cat(&[&mark(1), &[0; 2], &mark(2)]));
    let out = cleaned(&c.bytes());
    assert!(!holds(&out, &mark(1)) && !holds(&out, &mark(2)));

    let mut c = clip();
    c.after = sized(Form::ToEnd, b"sefd", &mark(3));
    let f = c.bytes();
    let plan = table(&f);
    let out = through(&plan, &f);
    assert!(!holds(&out, &mark(3)));
    assert_eq!(out.len(), f.len());
    assert_eq!(
        out[f.len() - mark(3).len() - 8..f.len() - mark(3).len()],
        *b"\0\0\0\0free"
    );
}

#[test]
fn what_a_size_0_mdat_swallowed_is_zero() {
    let mut c = clip();
    c.moov_first = true;
    c.mdat_form = Form::ToEnd;
    c.mdat.extend(mark(0));
    let f = c.bytes();
    let out = cleaned(&f);
    assert!(!holds(&out, &mark(0)));
    assert_eq!(out.len(), f.len());
}

#[test]
fn a_cut_mdat_behind_the_last_box_goes_with_the_trailer() {
    let mut c = clip();
    c.moov_first = true;
    c.after = cut_box(b"mdat", &mark(0), 1000);
    let f = c.bytes();
    let out = cleaned(&f);
    assert_eq!(out.len(), f.len() - c.after.len());
}

#[test]
fn two_mdats_are_each_zeroed_around_their_own_samples() {
    // The sound track's second chunk lies in a second `mdat`.
    let mut c = clip();
    c.mdat.truncate(90);
    c.mdat[80..90].copy_from_slice(&mark(0)[..10]);
    let second = bx(b"mdat", &cat(&[&mark(1), &[0x77; 16], &mark(2)]));
    let at = c.base() + 90 + 8 + mark(1).len() as u64;
    c.tracks[0].chunks = vec![0, 40];
    c.tracks[1].sizes = stsz_uniform(16, 2);
    c.tracks[1].stts = stts(&[(2, 1024)]);
    c.tracks[1].stsc = stsc(&[(1, 1)]);
    c.tracks[1].chunks = Vec::new();
    let base = c.base();
    c.tracks[1].offsets = Some(stco(&[base + 64, at]));
    // `mdat`, the second `mdat`, then the `moov`.
    let moov = c.moov_box(base);
    let f = cat(&[&c.ftyp, &bx(b"mdat", &c.mdat), &second, &moov]);
    let out = cleaned(&f);
    assert!(!holds(&out, &mark(1)) && !holds(&out, &mark(2)));
    assert!(!holds(&out, &mark(0)[..10]));
    let at = at as usize;
    assert_eq!(out[at..at + 16], [0x77; 16]);
    assert_eq!(out[at + 16], 0);
}

#[test]
fn a_null_box_of_8_bytes_ends_nothing_and_a_wave_keeps_its_tail_empty() {
    let wave = |rest: &[u8]| {
        bx(
            b"wave",
            &cat(&[&bx(b"frma", b"mp4a"), &bx(&[0; 4], &[]), rest]),
        )
    };
    // A box after the null box, a tail of 7 bytes.
    for (rest, needle) in [
        (bx(b"udta", &mark(0)), mark(0)),
        (mark(1)[..7].to_vec(), mark(1)[..7].to_vec()),
    ] {
        let entry = audio_at(b"mp4a", 1, 44, &wave(&rest));
        let c = with_sound(Some(b"qt  "), 0, &entry);
        let f = c.bytes();
        assert!(holds(&f, &needle));
        let out = cleaned(&f);
        assert!(!holds(&out, &needle), "{needle:?}");
        assert!(holds(&out, b"frmamp4a"));
    }
}

#[test]
fn the_children_of_a_quicktime_v2_entry_and_an_iso_v1_entry_are_found() {
    let child = bx(b"udta", &mark(0));
    let c = with_sound(Some(b"qt  "), 0, &audio_at(b"lpcm", 2, 64, &child));
    assert!(!holds(&cleaned(&c.bytes()), &mark(0)));
    let c = with_sound(Some(b"isom"), 1, &audio_at(b"mp4a", 1, 28, &child));
    assert!(!holds(&cleaned(&c.bytes()), &mark(0)));
    let c = with_sound(None, 0, &audio_at(b"sowt", 0, 28, &child));
    assert!(!holds(&cleaned(&c.bytes()), &mark(0)));
}

#[test]
fn slack_goes_at_each_width_of_stz2() {
    for (bits, sizes, chunk) in [
        (4, [1u32, 15, 2], 18),
        (8, [1, 200, 2], 203),
        (16, [1, 400, 2], 403),
    ] {
        let mut c = clip();
        c.tracks = vec![video()];
        c.mdat = vec![1; 500];
        c.tracks[0].stsc = stsc(&[(1, 3)]);
        c.tracks[0].chunks = vec![0];
        let table = stz2(bits, &sizes);
        c.tracks[0].sizes = bx(b"stz2", &cat(&[&table[8..], &mark(0)]));
        let f = c.bytes();
        let out = cleaned(&f);
        assert!(!holds(&out, &mark(0)), "{bits}");
        assert!(holds(&out, &table[8..]), "{bits}: the table stays");
        let base = c.base() as usize;
        assert_eq!(out[base..base + chunk], vec![1; chunk], "{bits}");
        assert_eq!(out[base + chunk], 0, "{bits}");
    }
}

#[test]
fn a_tables_entries_stay_and_all_behind_them_is_zero() {
    // Laid out by hand: entries of each table of the clips, in bytes of the payload.
    let stbl = &[b"moov", b"trak", b"mdia", b"minf", b"stbl"];
    for (kind, typ, track, used) in [
        (Mp4Clip, b"stsc", 0, 32),
        (Mp4Clip, b"stsz", 0, 28),
        (Mp4Clip, b"stco", 0, 16),
        (Mp4Clip, b"stts", 1, 16),
        (Mp4Clip, b"stsz", 1, 12),
        (Mp4Clip, b"co64", 0, 24),
        (ClipMov, b"stz2", 0, 16),
    ] {
        let f = sample_located(kind);
        let out = cleaned(&f);
        let path: Vec<&[u8; 4]> = stbl.iter().copied().chain([typ]).collect();
        let was = at_path(&f, &path)[track];
        let is = at_path(&out, &path)[track];
        assert_eq!(was, is, "nothing moves");
        let (was, is) = (bytes_of(&f, &was), bytes_of(&out, &is));
        let what = (kind, String::from_utf8_lossy(typ));
        assert_eq!(was[..used], is[..used], "{what:?}: its entries");
        assert!(was.len() > used, "{what:?}: it has slack");
        assert!(is[used..].iter().all(|x| *x == 0), "{what:?}: its slack");
    }
}

#[test]
fn padding_of_any_name_below_mdia_is_emptied_and_an_unknown_box_stays() {
    let mut c = clip();
    c.tracks[0].more_stbl = bx(b"skip", &mark(0));
    c.tracks[0].more_minf = cat(&[&bx(b"wide", &mark(1)), &bx(b"sefd", &mark(2))]);
    let out = cleaned(&c.bytes());
    assert!(!holds(&out, &mark(0)), "skip");
    assert!(!holds(&out, &mark(1)), "wide");
    assert!(
        holds(&out, &mark(2)),
        "an unknown box below mdia is a named gap"
    );
    let minf = at_path(&out, &[b"moov", b"trak", b"mdia", b"minf"])[0];
    assert!(types_in(&out, minf.children().unwrap()).contains(b"free"));
}

#[test]
fn a_visual_entrys_other_fields_stay() {
    let f = sample_located(Mp4Clip);
    let out = cleaned(&f);
    let stsd = at_path(
        &out,
        &[b"moov", b"trak", b"mdia", b"minf", b"stbl", b"stsd"],
    )[0];
    let was = at_path(&f, &[b"moov", b"trak", b"mdia", b"minf", b"stbl", b"stsd"])[0];
    // 8 of the `stsd`, 8 of the entry's header.
    let (entry, before) = (
        &bytes_of(&out, &stsd)[16..16 + 78],
        &bytes_of(&f, &was)[16..16 + 78],
    );
    assert_eq!(entry[..12], before[..12], "index and version");
    assert_eq!(entry[12..16], [0; 4], "vendor");
    assert_eq!(entry[16..42], before[16..42], "size, resolution");
    assert_eq!(entry[42..74], [0; 32], "compressor name");
    assert_eq!(entry[74..78], before[74..78], "depth");
    assert_eq!(entry[24..28], [0x01, 0x40, 0x00, 0xf0]);
}

#[test]
fn a_hdlr_of_no_name_stays_valid() {
    let mut c = clip();
    c.tracks[0].hdlr = full_box(b"hdlr", 0, &cat(&[&[0; 4], b"vide", &[0xab; 12]]));
    let f = c.bytes();
    let out = cleaned(&f);
    let hdlr = at_path(&out, &[b"moov", b"trak", b"mdia", b"hdlr"])[0];
    assert_eq!(bytes_of(&out, &hdlr), cat(&[&[0; 8], b"vide", &[0; 12]]));
}

#[test]
fn a_broken_box_in_a_known_container_the_reader_does_not_walk_is_refused() {
    for typ in [b"edts", b"tapt"] {
        let mut c = clip();
        c.tracks[0].more_trak = bx(typ, &short_box());
        assert_eq!(refusal(&c.bytes()), Some(Odd("box")), "{typ:?}");
        let mut c = clip();
        c.tracks[0].more_trak = bx(typ, &cut_box(b"elst", &[0; 4], 9));
        assert_eq!(refusal(&c.bytes()), Some(Odd("box")), "{typ:?}");
    }
    // A removed track's is not read.
    let mut gone = video();
    gone.hdlr = hdlr(b"meta");
    gone.more_trak = bx(b"edts", &short_box());
    let mut c = clip();
    c.tracks.push(gone);
    assert_eq!(refusal(&c.bytes()), None);
}

// `tref`.

fn tref(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    bx(b"tref", &bx(kind, payload))
}

fn ids(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// The base clip with track ids, its video track's `tref` as given, a removed track of id 3.
fn with_tref(tref_box: Vec<u8>, removed_id: u32) -> Vec<u8> {
    let mut c = clip();
    let tkhd = |id: u32| {
        let mut p = vec![0; tables::TKHD[0] - 4];
        p[8..12].copy_from_slice(&id.to_be_bytes());
        full_box(b"tkhd", 0, &p)
    };
    c.tracks[0].tkhd = tkhd(1);
    c.tracks[1].tkhd = tkhd(2);
    c.tracks[0].more_trak = tref_box;
    let mut gone = video();
    gone.tkhd = tkhd(removed_id);
    gone.hdlr = hdlr(b"meta");
    gone.chunks = vec![0, 40];
    c.tracks.push(gone);
    c.bytes()
}

fn tref_stays(f: &[u8]) -> bool {
    let out = cleaned(f);
    let trak = at_path(&out, &[b"moov", b"trak"])[0];
    let stayed = types_in(&out, trak.children().unwrap()).contains(b"tref");
    assert_eq!(cleaned(f).len(), f.len());
    stayed
}

#[test]
fn a_tref_stays_only_while_it_names_kept_tracks() {
    assert!(tref_stays(&with_tref(tref(b"sync", &ids(&[2])), 3)));
    assert!(tref_stays(&with_tref(tref(b"sync", &ids(&[2, 1])), 3)));
    assert!(tref_stays(&with_tref(tref(b"sync", &[]), 3)), "no id");

    assert!(
        !tref_stays(&with_tref(tref(b"tmcd", &ids(&[3])), 3)),
        "removed"
    );
    assert!(
        !tref_stays(&with_tref(tref(b"tmcd", &ids(&[2, 3])), 3)),
        "either"
    );
    assert!(
        !tref_stays(&with_tref(tref(b"tmcd", &ids(&[9])), 3)),
        "unknown"
    );
    assert!(
        !tref_stays(&with_tref(tref(b"tmcd", &ids(&[0])), 3)),
        "zero"
    );
    assert!(
        !tref_stays(&with_tref(tref(b"tmcd", &ids(&[2])), 2)),
        "claimed by both"
    );
    assert!(
        !tref_stays(&with_tref(tref(b"tmcd", &[0, 0, 0, 2, 9]), 3)),
        "not of 32 bits"
    );
    let broken = bx(b"tref", &short_box());
    assert!(!tref_stays(&with_tref(broken, 3)), "does not parse");
    let cut = bx(b"tref", &cut_box(b"tmcd", &ids(&[2]), 4));
    assert!(!tref_stays(&with_tref(cut, 3)), "cut");
    // The second reference kind counts too.
    let two = bx(
        b"tref",
        &cat(&[&bx(b"sync", &ids(&[2])), &bx(b"tmcd", &ids(&[3]))]),
    );
    assert!(!tref_stays(&with_tref(two, 3)), "the second kind");
}

#[test]
fn a_freed_tref_holds_nothing_and_a_kept_one_only_its_ids() {
    let f = sample_located(Mp4Clip);
    let out = cleaned(&f);
    let traks = at_path(&out, &[b"moov", b"trak"]);
    assert!(!types_in(&out, traks[0].children().unwrap()).contains(b"tref"));
    let tref = at_path(&out, &[b"moov", b"trak", b"tref"]);
    assert_eq!(tref.len(), 1, "the sound track's stays");
    let body = bytes_of(&out, &tref[0]);
    assert_eq!(
        body[..12],
        cat(&[&12u32.to_be_bytes(), b"sync", &1u32.to_be_bytes()])
    );
    assert!(body[12..].iter().all(|x| *x == 0), "its tail");
}

// The view.

/// A reader that hands out at most `piece` bytes at a time.
struct Pieces<R> {
    inner: R,
    piece: usize,
}

impl<R: Read> Read for Pieces<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = buf.len().min(self.piece);
        self.inner.read(&mut buf[..n])
    }
}

fn read_in(view: &mut impl Read, piece: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = vec![0; piece];
    loop {
        match view.read(&mut buf).unwrap() {
            0 => return out,
            n => out.extend_from_slice(&buf[..n]),
        }
    }
}

#[test]
fn reads_in_any_piece_give_the_same_bytes() {
    for kind in [Mp4Clip, ClipMov] {
        let f = sample_located(kind);
        let plan = plan(&f).unwrap();
        let whole = through(&plan, &f);
        for piece in [1, 2, 3, 7, 64 << 10] {
            let mut view = plan.reader(Cursor::new(&f));
            assert_eq!(read_in(&mut view, piece), whole, "{kind:?} {piece}");
            let inner = Pieces {
                inner: Cursor::new(&f),
                piece,
            };
            assert_eq!(
                read_in(&mut plan.reader(inner), 1024),
                whole,
                "{kind:?} {piece}"
            );
        }
    }
}

#[test]
fn a_read_of_no_bytes_and_a_read_past_the_end_answer_nothing() {
    let f = sample_located(Mp4Clip);
    let plan = plan(&f).unwrap();
    let mut view = plan.reader(Cursor::new(&f));
    assert_eq!(view.read(&mut []).unwrap(), 0);
    let whole = read_in(&mut view, 1024);
    assert_eq!(
        view.read(&mut [0; 8]).unwrap(),
        0,
        "the trailer is not read"
    );
    assert_eq!(whole.len() as u64, plan.cleaned_len());
}

#[test]
fn a_file_that_ends_before_the_plan_does_is_an_error_never_a_short_copy() {
    let f = sample_located(Mp4Clip);
    let plan = plan(&f).unwrap();
    let cut = &f[..f.len() / 2];
    let mut out = Vec::new();
    let e = plan
        .reader(Cursor::new(cut))
        .read_to_end(&mut out)
        .unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::UnexpectedEof);
}

#[test]
fn seek_then_read_gives_the_same_bytes_from_every_offset() {
    for kind in [Mp4Clip, ClipMov] {
        let f = sample_located(kind);
        let plan = plan(&f).unwrap();
        let whole = through(&plan, &f);
        let mut view = plan.reader(Cursor::new(&f));
        for from in (0..whole.len()).rev() {
            assert_eq!(
                view.seek(SeekFrom::Start(from as u64)).unwrap(),
                from as u64
            );
            let mut buf = [0; 11];
            let want = &whole[from..whole.len().min(from + 11)];
            let mut got = Vec::new();
            while got.len() < want.len() {
                let n = view.read(&mut buf[..want.len() - got.len()]).unwrap();
                assert_ne!(n, 0, "{kind:?} {from}");
                got.extend_from_slice(&buf[..n]);
            }
            assert_eq!(got, want, "{kind:?} {from}");
        }
    }
}

#[test]
fn the_end_a_seek_counts_from_is_the_cleaned_files() {
    let clip_file = sample_clip(Mp4Clip).unwrap();
    let f = clip_file.bytes;
    let plan = plan(&f).unwrap();
    let whole = through(&plan, &f);
    let len = plan.cleaned_len();
    assert_ne!(len, f.len() as u64);
    let mut view = plan.reader(Cursor::new(&f));
    assert_eq!(view.seek(SeekFrom::End(0)).unwrap(), len);
    assert_eq!(view.read(&mut [0; 8]).unwrap(), 0);
    assert_eq!(view.seek(SeekFrom::End(-4)).unwrap(), len - 4);
    let mut tail_of = [0; 4];
    view.read_exact(&mut tail_of).unwrap();
    assert_eq!(tail_of, whole[whole.len() - 4..]);
    // From where it stands, both ways.
    view.seek(SeekFrom::Start(20)).unwrap();
    assert_eq!(view.seek(SeekFrom::Current(10)).unwrap(), 30);
    assert_eq!(view.seek(SeekFrom::Current(-5)).unwrap(), 25);
    assert_eq!(view.stream_position().unwrap(), 25);
    let mut one = [0];
    view.read_exact(&mut one).unwrap();
    assert_eq!(one[0], whole[25]);
    // Before the start, and past the end.
    assert!(view.seek(SeekFrom::Current(-100)).is_err());
    assert_eq!(
        view.stream_position().unwrap(),
        26,
        "a refused seek moves nothing"
    );
    assert!(view.seek(SeekFrom::End(-(len as i64) - 1)).is_err());
    assert_eq!(view.seek(SeekFrom::Start(len + 100)).unwrap(), len + 100);
    assert_eq!(view.read(&mut [0; 8]).unwrap(), 0);
}

// The look at the result (M3, L1).

#[test]
fn every_clip_is_located_and_what_a_plan_gives_is_not() {
    for kind in [Mp4Clip, ClipMov] {
        let f = sample_located(kind);
        assert!(matches!(
            look(&mut Cursor::new(&f), f.len() as u64),
            Look::Found(_)
        ));
        let plan = plan(&f).unwrap();
        let out = through(&plan, &f);
        assert_eq!(
            look(&mut Cursor::new(&out), out.len() as u64),
            Look::None,
            "{kind:?}"
        );
        // The plan's own reader says the same as the bytes it gives.
        let mut view = plan.reader(Cursor::new(&f));
        assert_eq!(look(&mut view, plan.cleaned_len()), Look::None, "{kind:?}");
    }
}

#[test]
fn a_plan_whose_result_still_looks_located_is_refused() {
    let f = sample_located(ClipStubborn);
    // The reader and the table have no word against it.
    let out = cleaned(&f);
    assert_eq!(
        look(&mut Cursor::new(&out), out.len() as u64),
        Look::Found(Evidence {
            format: LookFormat::Bmff,
            kind: EvidenceKind::Track
        })
    );
    assert_eq!(refusal(&f), Some(Odd("located")));
}

/// A clean file whose result the look cannot judge: more headers in a kept `stbl` than it walks.
fn too_many_headers() -> Vec<u8> {
    let mut c = clip();
    c.tracks[0].more_stbl = bx(b"abcd", &[]).repeat(HEADERS_MAX as usize + 1);
    c.bytes()
}

#[test]
fn a_result_the_look_cannot_judge_is_a_failed_clean() {
    let f = too_many_headers();
    assert_eq!(
        look(&mut Cursor::new(cleaned(&f)), table(&f).cleaned_len()),
        Look::Unreadable
    );
    assert_eq!(refusal(&f), Some(Odd("look")));
}

#[test]
fn a_read_that_fails_only_in_the_look_is_a_failed_clean() {
    let f = sample_located(Mp4Clip);
    /// Fails from the `n`th read on.
    struct FailsAfter<'a> {
        inner: Cursor<&'a [u8]>,
        reads: &'a mut usize,
        n: usize,
    }
    impl Read for FailsAfter<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            *self.reads += 1;
            if *self.reads > self.n {
                return Err(io::Error::other("no"));
            }
            self.inner.read(buf)
        }
    }
    impl Seek for FailsAfter<'_> {
        fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
            self.inner.seek(to)
        }
    }
    let run = |n: usize, reads: &mut usize| {
        let mut r = FailsAfter {
            inner: Cursor::new(&f[..]),
            reads,
            n,
        };
        plan_movie_clean(&mut r, f.len() as u64, &mut || Duration::ZERO).err()
    };
    let (mut read_only, mut whole) = (0, 0);
    {
        let mut r = FailsAfter {
            inner: Cursor::new(&f[..]),
            reads: &mut read_only,
            n: usize::MAX,
        };
        assert!(read_movie(&mut r, f.len() as u64, &mut || Duration::ZERO).is_ok());
    }
    assert_eq!(run(usize::MAX, &mut whole), None);
    assert!(whole > read_only);
    let mut reads = 0;
    assert_eq!(run(read_only, &mut reads), Some(Odd("look")));
    let mut reads = 0;
    assert_eq!(run(read_only - 1, &mut reads), Some(Odd("read")));
}

#[test]
fn the_buffer_of_the_moov_does_not_outlive_the_plan() {
    let f = sample_located(Mp4Clip);
    let plan = plan(&f).unwrap();
    let debug = format!("{plan:?}");
    assert!(debug.contains("zero") && debug.contains("free"), "{debug}");
    assert!(!holds(debug.as_bytes(), b"moov"), "{debug}");
    // Sorted and merged: what the reader's binary searches stand on.
    assert!(plan.zero.windows(2).all(|w| w[0].end < w[1].start));
    assert!(plan.zero.iter().all(|r: &Range<u64>| r.start < r.end));
    assert!(plan.free.windows(2).all(|w| w[0] + 4 <= w[1]));
}
