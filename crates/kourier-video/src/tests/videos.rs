//! Synthetic videos made with the system's ffmpeg (outside the lock), then pictured.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{Error, Frame, POSTER_EDGE, STRIP_FRAMES, Video, available};

/// Whether these tests can run. `cargo xtask ci` requires it (`KOURIER_REQUIRE_FFMPEG`).
fn here() -> bool {
    if available() {
        return true;
    }
    assert!(
        std::env::var_os("KOURIER_REQUIRE_FFMPEG").is_none(),
        "ffmpeg and ffprobe are required here"
    );
    eprintln!("skipped: no ffmpeg that can be run safely");
    false
}

fn make(dir: &Path, name: &str, args: &[&str]) -> PathBuf {
    let file = dir.join(name);
    let ok = Command::new("ffmpeg")
        .args(["-nostdin", "-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .arg(&file)
        .status()
        .expect("ffmpeg starts")
        .success();
    assert!(ok, "ffmpeg made {name}");
    file
}

/// The mean colour.
fn mean(frame: &Frame) -> [u32; 3] {
    let mut sum = [0u64; 3];
    for pixel in frame.rgb.as_chunks::<3>().0 {
        for (s, p) in sum.iter_mut().zip(pixel) {
            *s += u64::from(*p);
        }
    }
    let count = u64::from(frame.width) * u64::from(frame.height);
    sum.map(|s| (s / count) as u32)
}

#[test]
fn a_movie_with_its_index_at_the_end_is_pictured() {
    if !here() {
        return;
    }
    let dir = tempfile::tempdir().expect("a folder");
    // Sound, and the index after the data (what a camera writes): the reader has to seek.
    let file = make(
        dir.path(),
        "a.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=1280x720:rate=25:duration=3",
            "-f",
            "lavfi",
            "-i",
            "sine=duration=3",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
        ],
    );
    let mut video = Video::open(&file).expect("opens");
    let info = video.info().expect("probed");
    assert_eq!((info.width, info.height), (1280, 720));
    assert!((2900..3200).contains(&info.duration_ms.expect("a length")));
    let still = video
        .poster(info.duration_ms, POSTER_EDGE)
        .expect("a still frame");
    assert_eq!((still.width, still.height), (960, 540));
    let length = info.duration_ms.expect("a length");
    let strip = video.strip(length, STRIP_FRAMES, 240).expect("a strip");
    assert_eq!(
        (strip.width, strip.height),
        (240 * STRIP_FRAMES as u32, 135)
    );

    // The same from memory.
    let bytes = std::fs::read(&file).expect("read");
    let mut video = Video::in_memory(|w| w.write_all(&bytes)).expect("opens");
    // The still frame needs no probe.
    assert_eq!(video.poster(None, 100).expect("a frame").width, 100);
}

#[test]
fn the_still_frame_is_not_the_black_first_one_and_is_not_enlarged() {
    if !here() {
        return;
    }
    let dir = tempfile::tempdir().expect("a folder");
    let file = make(
        dir.path(),
        "b.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "color=c=black:size=320x240:rate=25:duration=0.4[a];\
             color=c=red:size=320x240:rate=25:duration=2[b];[a][b]concat",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
        ],
    );
    let mut video = Video::open(&file).expect("opens");
    let info = video.info().expect("probed");
    let still = video
        .poster(info.duration_ms, POSTER_EDGE)
        .expect("a still frame");
    assert_eq!((still.width, still.height), (320, 240));
    let [r, g, b] = mean(&still);
    assert!(r > 200 && g < 60 && b < 60, "{r} {g} {b}");
}

#[test]
fn turned_short_and_other_containers() {
    if !here() {
        return;
    }
    let dir = tempfile::tempdir().expect("a folder");
    let source = ["-f", "lavfi", "-i", "testsrc2=size=320x180:rate=25"];
    let upright = make(
        dir.path(),
        "c.mp4",
        &[
            &source[..],
            &["-frames:v", "3", "-c:v", "libx264", "-pix_fmt", "yuv420p"],
        ]
        .concat(),
    );
    // A phone held upright writes a turn, not turned pixels.
    let turned = make(
        dir.path(),
        "turned.mp4",
        &[
            "-display_rotation",
            "90",
            "-i",
            upright.to_str().expect("a path"),
            "-c",
            "copy",
        ],
    );
    let webm = make(
        dir.path(),
        "d.webm",
        &[
            &source[..],
            &["-t", "1", "-c:v", "libvpx-vp9", "-deadline", "realtime"],
        ]
        .concat(),
    );
    let avi = make(
        dir.path(),
        "e.avi",
        &[&source[..], &["-t", "1", "-c:v", "mpeg4"]].concat(),
    );
    for (file, size) in [
        (&upright, (320, 180)),
        (&turned, (180, 320)),
        (&webm, (320, 180)),
        (&avi, (320, 180)),
    ] {
        let mut video = Video::open(file).expect("opens");
        let info = video.info().expect("probed");
        assert_eq!((info.width, info.height), size, "{}", file.display());
        let still = video
            .poster(info.duration_ms, POSTER_EDGE)
            .expect("a still frame");
        assert_eq!((still.width, still.height), size, "{}", file.display());
    }
}

#[test]
fn what_is_not_a_video_gives_nothing() {
    if !here() {
        return;
    }
    let dir = tempfile::tempdir().expect("a folder");
    let put = |name: &str, bytes: &[u8]| {
        let file = dir.path().join(name);
        std::fs::write(&file, bytes).expect("written");
        file
    };
    // Pictures and playlists in a video's clothes are not even handed to ffmpeg.
    for (name, bytes) in [
        (
            "svg.mp4",
            &b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>"[..],
        ),
        ("list.mp4", b"#EXTM3U\n#EXTINF:1,\nfile:///etc/passwd\n"),
        ("empty.mp4", b""),
    ] {
        assert!(
            matches!(Video::open(&put(name, bytes)), Err(Error::NotAVideo)),
            "{name}"
        );
    }
    let mut broken = b"\0\0\0\x18ftypisom\0\0\0\0isom".to_vec();
    broken.extend(std::iter::repeat_n(0xAB, 4096));
    let mut video = Video::open(&put("broken.mp4", &broken)).expect("looks like a video");
    assert!(matches!(video.info(), Err(Error::NotAVideo)));
    // A codec that is not on the list is not decoded.
    let odd = make(
        dir.path(),
        "odd.mkv",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=64x64:rate=5:duration=1",
            "-c:v",
            "ffv1",
        ],
    );
    let mut video = Video::open(&odd).expect("opens");
    let still = video.poster(None, POSTER_EDGE);
    assert!(matches!(still, Err(Error::NotAVideo)), "{still:?}");
    assert!(matches!(Video::open(dir.path()), Err(Error::NotAVideo)));
}
