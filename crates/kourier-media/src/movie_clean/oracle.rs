//! The oracle (M1 A6, was B5): real files written by FFmpeg, cleaned by [`plan_movie_clean`], then
//! judged by FFmpeg itself. Every test here is `#[ignore]`: it needs `ffmpeg` and `ffprobe` on the
//! PATH (the builder has 6.1.1) and is run by hand, never by ci:
//!
//! `cargo nextest run -p kourier-media --run-ignored only -E 'test(/oracle::/)'`
//!
//! The files are made silently by `lavfi` (a test picture, a sine, a made-up subtitle) into a
//! directory of the test's own under `TMPDIR`: no window, no sound, no input file, a made-up place
//! and time. For each case the source is looked at FIRST: its `ffprobe` shows the location and the
//! creation time, so a clean that "shows none" proves something. Then the cleaned file's kept
//! streams must have the SAME `framemd5` as the source's (the frames are untouched, the kept ranges
//! are right) and `ffprobe` must show neither tag.

use std::fs::{self, File};
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::process::Command;

use super::*;

/// A directory of the test's own, removed at its end.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("kourier-oracle-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Runs a tool and returns what it printed; a failure names the tool and its own message (the
/// inputs are synthetic).
fn run(tool: &str, args: &[&str]) -> String {
    let out = Command::new(tool)
        .arg("-hide_banner")
        .args(if tool == "ffmpeg" {
            &["-nostdin"][..]
        } else {
            &[]
        })
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("{tool} is not on the PATH: {e}"));
    assert!(
        out.status.success(),
        "{tool} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Every tag `ffprobe` shows, of the file and of its streams.
fn tags(f: &Path) -> String {
    run(
        "ffprobe",
        &[
            "-v",
            "error",
            "-show_entries",
            "format_tags:stream_tags",
            "-of",
            "flat",
            f.to_str().unwrap(),
        ],
    )
}

/// The `framemd5` of the first video and the first sound stream.
fn frames(f: &Path) -> String {
    run(
        "ffmpeg",
        &[
            "-v",
            "error",
            "-i",
            f.to_str().unwrap(),
            "-map",
            "0:v:0",
            "-map",
            "0:a:0",
            "-f",
            "framemd5",
            "-",
        ],
    )
}

/// How many streams `ffprobe` finds.
fn streams(f: &Path) -> usize {
    run(
        "ffprobe",
        &[
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type",
            "-of",
            "csv=p=0",
            f.to_str().unwrap(),
        ],
    )
    .lines()
    .filter(|l| !l.trim().is_empty())
    .count()
}

/// What a case is: how FFmpeg writes it.
struct Case {
    /// The extension, which picks the muxer.
    ext: &'static str,
    /// Muxer and codec options (the location and the creation time are always given).
    args: &'static [&'static str],
    /// A made-up subtitle track is an input.
    subtitle: bool,
    /// How many streams the source has: a subtitle or timecode track is the third.
    streams: usize,
}

const PLACE: &str = "+30.2096-040.1191/";
const WHEN: &str = "2020-01-02T03:04:05Z";

/// Writes the case's source into `dir`.
fn make(case: &Case, dir: &Dir) -> PathBuf {
    let src = dir.file(&format!("source.{}", case.ext));
    let sub = dir.file("subtitle.srt");
    fs::write(&sub, "1\n00:00:00,000 --> 00:00:00,800\nmade-up words\n").unwrap();
    let mut args = vec![
        "-y",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "testsrc=size=64x48:rate=10:duration=1",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=1",
    ];
    if case.subtitle {
        args.extend(["-i", sub.to_str().unwrap(), "-c:s", "mov_text"]);
    }
    let (place, when) = (format!("location={PLACE}"), format!("creation_time={WHEN}"));
    args.extend(["-metadata", &place, "-metadata", &when]);
    args.extend(case.args);
    args.push(src.to_str().unwrap());
    run("ffmpeg", &args);
    src
}

/// Cleans `src` with the crate's own plan, into `out`; the plan's answer when it refuses.
fn clean(src: &Path, out: &Path) -> Result<(), NotCleanable> {
    let mut file = File::open(src).unwrap();
    let len = file.metadata().unwrap().len();
    let plan = plan_movie_clean(&mut file, len, &mut || Duration::ZERO)?;
    file.rewind().unwrap();
    let mut bytes = Vec::new();
    plan.reader(&mut file).read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes.len() as u64, plan.cleaned_len());
    fs::write(out, bytes).unwrap();
    Ok(())
}

fn the_cleaned_file_is_the_same_movie_without_its_tags(name: &str, case: &Case) {
    let dir = Dir::new(name);
    let src = make(case, &dir);
    // The source holds what must go, or "none shown" proves nothing (critic M9).
    let before = tags(&src);
    assert!(before.contains("location"), "the source shows no location");
    assert!(
        before.contains("creation_time"),
        "the source shows no creation time"
    );
    let want = frames(&src);
    assert!(want.lines().count() > 10, "the source has frames");

    let out = dir.file(&format!("clean.{}", case.ext));
    if let Err(why) = clean(&src, &out) {
        panic!("{name}: refused: {}", why.reason());
    }
    let after = tags(&out);
    assert!(!after.contains("location"), "{name}: a location is left");
    assert!(!after.contains("creation_time"), "{name}: a time is left");
    assert_eq!(frames(&out), want, "{name}: the kept streams differ");
    // Only the picture and the sound are kept: a subtitle or timecode track is gone.
    assert_eq!(streams(&out), 2, "{name}: the kept streams");
    assert_eq!(streams(&src), case.streams, "{name}: the source streams");
}

macro_rules! cases {
    ($($name:ident: $case:expr;)*) => {
        $(
            #[test]
            #[ignore = "needs ffmpeg and ffprobe: run by hand"]
            fn $name() {
                the_cleaned_file_is_the_same_movie_without_its_tags(stringify!($name), &$case);
            }
        )*
    };
}

const H264_AAC: &[&str] = &[
    "-c:v",
    "libx264",
    "-pix_fmt",
    "yuv420p",
    "-c:a",
    "aac",
    "-shortest",
];

cases! {
    mp4_h264_aac: Case { ext: "mp4", args: H264_AAC, subtitle: false,
        streams: 2 };
    mp4_faststart: Case {
        ext: "mp4",
        args: &["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest",
            "-movflags", "+faststart"],
        subtitle: false,
        streams: 2,
    };
    mp4_metadata_tags: Case {
        ext: "mp4",
        args: &["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest",
            "-movflags", "+use_metadata_tags+faststart"],
        subtitle: false,
        streams: 2,
    };
    mov_h264_aac: Case { ext: "mov", args: H264_AAC, subtitle: false,
        streams: 2 };
    mov_faststart: Case {
        ext: "mov",
        args: &["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest",
            "-movflags", "+faststart"],
        subtitle: false,
        streams: 2,
    };
    mov_metadata_tags: Case {
        ext: "mov",
        args: &["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest",
            "-movflags", "+use_metadata_tags"],
        subtitle: false,
        streams: 2,
    };
    mp4_with_a_mov_text_track: Case { ext: "mp4", args: H264_AAC, subtitle: true,
        streams: 3 };
    mov_with_a_mov_text_track: Case { ext: "mov", args: H264_AAC, subtitle: true,
        streams: 3 };
    // A timecode track and AAC in a MOV, which FFmpeg writes with its `wave` extension.
    mov_with_a_tmcd_track_and_aac_wave: Case {
        ext: "mov",
        args: &["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest",
            "-write_tmcd", "1", "-timecode", "01:00:00:00"],
        subtitle: false,
        streams: 3,
    };
}

/// H1: FFmpeg writes uncompressed sound in a MOV with a uniform `stsz` whose size need not be the
/// bytes per frame; sizing by it would zero real audio, so it is refused, never damaged.
#[test]
#[ignore = "needs ffmpeg and ffprobe: run by hand"]
fn a_pcm_mov_is_refused() {
    let dir = Dir::new("pcm");
    let case = Case {
        ext: "mov",
        args: &[
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "pcm_s16le",
            "-shortest",
        ],
        subtitle: false,
        streams: 2,
    };
    let src = make(&case, &dir);
    assert!(
        tags(&src).contains("location"),
        "the source shows no location"
    );
    let out = dir.file("clean.mov");
    assert_eq!(clean(&src, &out), Err(Odd("legacy audio")));
    assert!(!out.exists());
}
