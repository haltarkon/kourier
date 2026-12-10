//! Pictures of videos (docs/architecture.md §8.6): a still frame, and a few frames for a moving
//! preview, made by the system's `ffmpeg` and `ffprobe`.
//!
//! A video is often bytes from the network, and FFmpeg is a large C code base, so:
//!
//! - it runs as its own process inside a lock (see `sandbox`): no files, no network, no keys;
//! - Kourier tells the container from the first bytes ([`Container`]) and forces that reader:
//!   FFmpeg's own guess takes a picture or a playlist in a video's clothes;
//! - only common video codecs are opened, and only one input kind (the descriptor given);
//! - the video goes in as standard input, from the user's file or from memory: a decrypted
//!   attachment is never written to disk;
//! - the frames come back as raw pixels, so nothing of FFmpeg's output reaches a decoder that
//!   guesses;
//! - FFmpeg's messages are thrown away (they quote the file's metadata).
//!
//! Without `ffmpeg`, `ffprobe` or a kernel that can hold the lock there are no previews
//! ([`available`]).

mod run;
mod sandbox;

use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsRawFd as _, FromRawFd as _};
use std::os::unix::fs::{FileExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use zeroize::Zeroizing;

/// The largest video kept in memory for a preview.
pub const MAX_IN_MEMORY: u64 = 300 << 20;
/// The longest edge of a still frame.
pub const POSTER_EDGE: u32 = 960;
/// Frames of a moving preview, and the longest edge of each.
pub const STRIP_FRAMES: usize = 8;
pub const STRIP_EDGE: u32 = 480;

/// The decoders a frame may be made with: common video codecs, no audio, no
/// pictures-in-disguise beyond Motion JPEG.
const DECODERS: &str =
    "h264,hevc,vp8,vp9,av1,libdav1d,mpeg4,mjpeg,mpeg1video,mpeg2video,h263,prores";
/// `ffprobe` opens the decoder of every track and gives up on one it may not open, so it also
/// gets the sound and subtitle formats common in videos. It decodes no sound.
const OTHER_DECODERS: &str = "aac,mp3float,mp3,mp2float,mp2,opus,libopus,vorbis,ac3,eac3,flac,\
     alac,amrnb,amrwb,pcm_s16le,pcm_s16be,pcm_s24le,pcm_u8,pcm_mulaw,pcm_alaw,mov_text,subrip,\
     webvtt";
/// The largest picture a decoder may make (8192 x 4320).
const MAX_PIXELS: &str = "35389440";
const MAX_SIDE: u32 = 16_384;
/// Frames looked at for the still one: a video often starts black.
const PICK_FROM: u32 = 24;

const PROBE_TIME: Duration = Duration::from_secs(10);
const FRAME_TIME: Duration = Duration::from_secs(20);
const STRIP_TIME: Duration = Duration::from_secs(25);

/// Why there is no picture. Log-safe: nothing of the video is in it.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// `ffmpeg` or `ffprobe` is not installed, or the kernel cannot lock them in.
    #[error("no ffmpeg that can be run safely")]
    Unavailable,
    /// Not a container this reads, or FFmpeg could not make a picture of it.
    #[error("not a video that can be pictured")]
    NotAVideo,
    /// The run was ended at its deadline.
    #[error("the video took too long to read")]
    Timeout,
    /// The machine: a file or a process could not be had.
    #[error("the video could not be read: {0}")]
    Io(#[from] io::Error),
}

/// A video's container, told by its first bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Container {
    /// ISO base media (MP4, MOV, 3GP).
    Mp4,
    /// Matroska and WebM.
    Matroska,
    Avi,
}

impl Container {
    /// The container `head` (the file's first 12 bytes or more) starts like.
    pub fn sniff(head: &[u8]) -> Option<Self> {
        let at = |range: std::ops::Range<usize>| head.get(range).unwrap_or_default();
        if matches!(
            at(4..8),
            b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free" | b"skip"
        ) {
            Some(Self::Mp4)
        } else if at(0..4) == [0x1A, 0x45, 0xDF, 0xA3] {
            Some(Self::Matroska)
        } else if at(0..4) == b"RIFF" && at(8..12) == b"AVI " {
            Some(Self::Avi)
        } else {
            None
        }
    }

    fn demuxer(self) -> &'static str {
        match self {
            Self::Mp4 => "mov",
            Self::Matroska => "matroska",
            Self::Avi => "avi",
        }
    }
}

/// The programs.
#[derive(Clone, Debug)]
struct Tools {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
}

impl Tools {
    fn find() -> Option<Self> {
        if !sandbox::supported() {
            return None;
        }
        let path = std::env::var_os("PATH")?;
        let dirs: Vec<PathBuf> = std::env::split_paths(&path)
            .filter(|d| d.is_absolute())
            .collect();
        let program = |name: &str| {
            dirs.iter().find_map(|dir| {
                let file = dir.join(name).canonicalize().ok()?;
                let meta = file.metadata().ok()?;
                (meta.is_file() && meta.permissions().mode() & 0o111 != 0).then_some(file)
            })
        };
        Some(Self {
            ffmpeg: program("ffmpeg")?,
            ffprobe: program("ffprobe")?,
        })
    }
}

/// Whether pictures of videos can be made on this computer.
pub fn available() -> bool {
    Tools::find().is_some()
}

/// What a video says about itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Info {
    /// The size it is shown at (rotation and pixel shape applied).
    pub width: u32,
    pub height: u32,
    pub duration_ms: Option<u64>,
}

/// Raw pixels, three bytes each (red, green, blue), rows from the top.
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgb: Zeroizing<Vec<u8>>,
}

impl std::fmt::Debug for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Frame({} x {})", self.width, self.height)
    }
}

/// A video ready to be pictured.
pub struct Video {
    file: File,
    container: Container,
    tools: Tools,
}

impl Video {
    /// A file the user chose.
    pub fn open(path: &Path) -> Result<Self, Error> {
        let tools = Tools::find().ok_or(Error::Unavailable)?;
        // Never a pipe or a device, whose open or read could wait for ever.
        if !path.metadata()?.is_file() {
            return Err(Error::NotAVideo);
        }
        Self::of(File::open(path)?, tools)
    }

    /// Bytes `fill` writes into memory (a decrypted attachment; never on disk).
    pub fn in_memory(fill: impl FnOnce(&mut dyn Write) -> io::Result<()>) -> Result<Self, Error> {
        let tools = Tools::find().ok_or(Error::Unavailable)?;
        // SAFETY: a NUL-terminated name; the call answers a new descriptor or -1.
        let fd = unsafe {
            libc::memfd_create(
                c"kourier-video".as_ptr(),
                libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error().into());
        }
        // SAFETY: a new descriptor that nothing else owns.
        let mut file = unsafe { File::from_raw_fd(fd) };
        fill(&mut Bounded {
            file: &mut file,
            left: MAX_IN_MEMORY,
        })?;
        // Nobody writes into it from now on, ffmpeg included.
        let seals =
            libc::F_SEAL_WRITE | libc::F_SEAL_GROW | libc::F_SEAL_SHRINK | libc::F_SEAL_SEAL;
        // SAFETY: fcntl on a descriptor this function owns.
        if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_ADD_SEALS, seals) } != 0 {
            return Err(io::Error::last_os_error().into());
        }
        Self::of(file, tools)
    }

    fn of(file: File, tools: Tools) -> Result<Self, Error> {
        let mut head = [0u8; 12];
        file.read_exact_at(&mut head, 0)
            .map_err(|_| Error::NotAVideo)?;
        let container = Container::sniff(&head).ok_or(Error::NotAVideo)?;
        Ok(Self {
            file,
            container,
            tools,
        })
    }

    /// The arguments that name the input: which reader, which decoders, the descriptor only.
    fn input_args(&self, decoders: &str) -> Vec<String> {
        [
            "-codec_whitelist",
            decoders,
            "-protocol_whitelist",
            "fd",
            "-f",
            self.container.demuxer(),
            "-fd",
            "0",
            "-i",
            "fd:",
        ]
        .map(str::to_owned)
        .to_vec()
    }

    /// Its size and length.
    pub fn info(&mut self) -> Result<Info, Error> {
        let mut args: Vec<String> = [
            "-v",
            "quiet",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height,sample_aspect_ratio:stream_side_data=rotation:format=duration",
            "-of",
            "default=noprint_wrappers=1",
        ]
        .map(str::to_owned)
        .to_vec();
        args.extend(self.input_args(&format!("{DECODERS},{OTHER_DECODERS}")));
        let out = run::run(
            &self.tools.ffprobe,
            &args,
            Some(&mut self.file),
            64 * 1024,
            PROBE_TIME,
        )?;
        if !out.success {
            return Err(Error::NotAVideo);
        }
        parse_info(&String::from_utf8_lossy(&out.stdout)).ok_or(Error::NotAVideo)
    }

    /// One frame at `at_ms`, its longest edge at most `edge`; `pick` looks at that many frames
    /// and takes the most telling one.
    fn frame(
        &mut self,
        at_ms: u64,
        edge: u32,
        pick: u32,
        timeout: Duration,
    ) -> Result<Frame, Error> {
        let mut args: Vec<String> = [
            "-nostdin",
            "-hide_banner",
            "-loglevel",
            "quiet",
            "-filter_threads",
            "1",
            "-threads",
            "1",
            "-max_pixels",
            MAX_PIXELS,
        ]
        .map(str::to_owned)
        .to_vec();
        if at_ms > 0 {
            args.push("-ss".into());
            args.push(format!("{}.{:03}", at_ms / 1000, at_ms % 1000));
        }
        args.extend(self.input_args(DECODERS));
        // Square the pixels, fit the box without growing, then choose.
        let mut filters = format!(
            "scale=w='trunc(max(iw*sar,1))':h=ih,setsar=1,\
             scale=w='min(iw,{edge})':h='min(ih,{edge})':force_original_aspect_ratio=decrease"
        );
        if pick > 1 {
            filters.push_str(&format!(",thumbnail=n={pick}"));
        }
        args.extend(
            [
                "-map",
                "0:v:0",
                "-an",
                "-sn",
                "-dn",
                "-vf",
                &filters,
                "-frames:v",
                "1",
                "-pix_fmt",
                "rgb24",
                "-vcodec",
                "ppm",
                "-f",
                "image2pipe",
                "-",
            ]
            .map(str::to_owned),
        );
        let limit = edge as usize * edge as usize * 3 + 64;
        let out = run::run(
            &self.tools.ffmpeg,
            &args,
            Some(&mut self.file),
            limit,
            timeout,
        )?;
        // A complete frame counts even when the program then complained about the rest.
        parse_ppm(&out.stdout, edge).ok_or(Error::NotAVideo)
    }

    /// The still picture of the video. `duration_ms` is what is known of its length; the
    /// picture is made without it too.
    pub fn poster(&mut self, duration_ms: Option<u64>, edge: u32) -> Result<Frame, Error> {
        // A little way in, past a fade from black; from the start when that gives nothing.
        let at = duration_ms.map_or(0, |d| (d / 10).min(1000));
        match self.frame(at, edge, PICK_FROM, FRAME_TIME) {
            Err(Error::NotAVideo) if at > 0 => self.frame(0, edge, PICK_FROM, FRAME_TIME),
            other => other,
        }
    }

    /// `frames` pictures from along the whole video, side by side, for a moving preview. A place
    /// that gives no picture repeats the one before it (at the start, the first one there is).
    /// A video of which fewer than two can be taken has none.
    pub fn strip(&mut self, duration_ms: u64, frames: usize, edge: u32) -> Result<Frame, Error> {
        let duration = Some(duration_ms)
            .filter(|d| *d > 0)
            .ok_or(Error::NotAVideo)?;
        let wanted = u64::try_from(frames).unwrap_or(1).max(1);
        let deadline = Instant::now() + STRIP_TIME;
        let mut got: Vec<Option<Frame>> = Vec::with_capacity(frames);
        let mut shape = None;
        for i in 0..wanted {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let at = duration.saturating_mul(2 * i + 1) / (2 * wanted);
            match self.frame(at, edge, 1, left.min(FRAME_TIME)) {
                Ok(frame) => {
                    let size = (frame.width, frame.height);
                    got.push((*shape.get_or_insert(size) == size).then_some(frame));
                }
                Err(Error::NotAVideo | Error::Timeout) => got.push(None),
                Err(other) => return Err(other),
            }
        }
        if got.iter().flatten().count() < 2 {
            return Err(Error::NotAVideo);
        }
        let mut last = got.iter().flatten().next().ok_or(Error::NotAVideo)?;
        let row: Vec<&Frame> = (0..frames)
            .map(|i| {
                if let Some(Some(frame)) = got.get(i) {
                    last = frame;
                }
                last
            })
            .collect();
        Ok(side_by_side(&row))
    }
}

/// A writer that stops at the limit of what is kept in memory.
struct Bounded<'a> {
    file: &'a mut File,
    left: u64,
}

impl Write for Bounded<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let len = bytes.len() as u64;
        if len > self.left {
            return Err(io::Error::from(io::ErrorKind::FileTooLarge));
        }
        let written = self.file.write(bytes)?;
        self.left -= written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// `ffprobe`'s `key=value` lines.
fn parse_info(text: &str) -> Option<Info> {
    let (mut width, mut height, mut duration) = (None, None, None);
    let (mut shape, mut rotation) = (None, 0i64);
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key {
            "width" => width = value.parse::<u32>().ok(),
            "height" => height = value.parse::<u32>().ok(),
            "sample_aspect_ratio" => {
                shape = value.split_once(':').and_then(|(n, d)| {
                    let (n, d) = (n.parse::<u64>().ok()?, d.parse::<u64>().ok()?);
                    (n > 0 && d > 0).then_some((n, d))
                });
            }
            "rotation" => {
                rotation = value.parse::<f64>().map_or(0, |r| r.round() as i64);
            }
            "duration" => {
                duration = value
                    .parse::<f64>()
                    .ok()
                    .filter(|d| d.is_finite() && *d > 0.0 && *d < 1.0e7)
                    .map(|d| (d * 1000.0).round() as u64);
            }
            _ => {}
        }
    }
    let (mut width, mut height) = (width?, height?);
    if let Some((n, d)) = shape {
        width = u32::try_from(u64::from(width).saturating_mul(n) / d).ok()?;
    }
    if rotation.rem_euclid(180) == 90 {
        (width, height) = (height, width);
    }
    let sides = 1..=MAX_SIDE;
    (sides.contains(&width) && sides.contains(&height)).then_some(Info {
        width,
        height,
        duration_ms: duration,
    })
}

/// The one picture format asked of FFmpeg: `P6\n<w> <h>\n255\n` and the pixels, no more.
fn parse_ppm(bytes: &[u8], edge: u32) -> Option<Frame> {
    let rest = bytes.strip_prefix(b"P6\n")?;
    let line = rest.iter().position(|b| *b == b'\n')?;
    let (size, rest) = rest.split_at(line);
    let (w, h) = std::str::from_utf8(size).ok()?.split_once(' ')?;
    let (width, height) = (w.parse::<u32>().ok()?, h.parse::<u32>().ok()?);
    let pixels = rest.strip_prefix(b"\n255\n")?;
    let sides = 1..=edge;
    if !sides.contains(&width) || !sides.contains(&height) {
        return None;
    }
    let len = width as usize * height as usize * 3;
    (pixels.len() == len).then(|| Frame {
        width,
        height,
        rgb: Zeroizing::new(pixels.to_vec()),
    })
}

/// Frames of one size in one row.
fn side_by_side(frames: &[&Frame]) -> Frame {
    let (width, height) = (frames[0].width, frames[0].height);
    let row = width as usize * 3;
    let total = row * frames.len() * height as usize;
    let mut rgb = Zeroizing::new(Vec::with_capacity(total));
    for y in 0..height as usize {
        for frame in frames {
            rgb.extend_from_slice(&frame.rgb[y * row..(y + 1) * row]);
        }
    }
    Frame {
        width: width * frames.len() as u32,
        height,
        rgb,
    }
}

#[cfg(test)]
mod tests;
