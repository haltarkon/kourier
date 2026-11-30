//! The picture a front-end draws inline or in a viewer (§5.8): decoded with the EXIF
//! orientation under the bomb limits of [`decode`](crate::decode), cut to a longest edge, and
//! encoded again without metadata; an animation is kept as the file's own bytes while it is
//! small, else it is shown as its first frame.

use crate::decode::MAX_ALLOC;
use crate::decode::{ImageInfo, decode_fixed, probe_fixed};
use crate::{Encoded, MediaError};

/// The largest animated GIF or WebP kept as its own bytes (a larger one is its first frame).
pub const MAX_KEPT_ANIMATION: usize = 4 * 1024 * 1024;
/// The largest edge a preview is cut to; a larger request is cut to this.
pub const MAX_PREVIEW_EDGE: u32 = 2048;
/// JPEG quality of a preview (0.0 to 1.0).
const PREVIEW_QUALITY: f32 = 0.85;

/// What [`preview`] made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    /// The bytes to show, with their MIME type and size.
    pub image: Encoded,
    /// The file's own bytes, kept because they are an animation.
    pub kept: bool,
}

/// The most bytes a preview's picture may have. The wire frame holds 16 MiB of JSON and the
/// picture travels as base64 (4/3), so 11.5 MiB raw keeps the frame under the limit.
pub const MAX_PREVIEW_BYTES: usize = 11 * 1024 * 1024 + 512 * 1024;
/// The largest canvas (pixels) of an animation kept as its own bytes: the front-end's decoder
/// gets no limit from here, so a bigger canvas is shown as its first frame.
const MAX_KEPT_CANVAS: u64 = (MAX_PREVIEW_EDGE as u64) * (MAX_PREVIEW_EDGE as u64);
/// The most pixels (frames times canvas) of a kept animation: [`MAX_ALLOC`] as RGBA.
const MAX_KEPT_PIXELS: u64 = MAX_ALLOC / 4;

/// The most pixels a preview decodes (width times height): above it the picture is not decoded
/// here and the caller answers from the core's thumbnail. [`MAX_ALLOC`] bounds only the output
/// buffer; a progressive JPEG also holds whole-image coefficient planes (2 B per sample, 4 planes
/// for CMYK) while it decodes, so the work area is a few times the output.
pub const MAX_PREVIEW_PIXELS: u64 = 48 * 1024 * 1024;
/// The same for a picture with alpha: the resize of image makes an `Rgba32F` intermediate (16 B
/// per pixel of the width of the result times the height of the source) and an alpha picture is
/// shrunk in one step, so the budget is lower.
pub const MAX_PREVIEW_ALPHA_PIXELS: u64 = 16 * 1024 * 1024;

/// What a walk over a GIF's blocks found (no pixel is decoded).
struct GifScan {
    /// Logical screen size.
    width: u32,
    height: u32,
    /// Frames whose image data is complete.
    frames: u64,
}

/// Skips the data sub-blocks at `pos`; the position after the terminator, `None` when the bytes
/// end first.
fn skip_sub_blocks(bytes: &[u8], mut pos: usize) -> Option<usize> {
    loop {
        let len = usize::from(*bytes.get(pos)?);
        pos += 1;
        if len == 0 {
            return Some(pos);
        }
        pos = pos.checked_add(len).filter(|p| *p <= bytes.len())?;
    }
}

fn le16(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from(*bytes.get(at)?) | (u32::from(*bytes.get(at + 1)?) << 8))
}

/// Walks the blocks of the GIF `bytes` without decoding pixels: its screen and how many frames
/// have complete image data. A frame that lies outside the screen is refused (a 100 byte file
/// can declare a 65535 x 65535 frame, and the decoder would allocate for it). A file that ends
/// in the middle of a block just stops there.
fn scan_gif(bytes: &[u8]) -> Result<GifScan, MediaError> {
    let bad = || MediaError::Decode("malformed GIF".into());
    let (width, height) = (
        le16(bytes, 6).ok_or_else(bad)?,
        le16(bytes, 8).ok_or_else(bad)?,
    );
    let packed = *bytes.get(10).ok_or_else(bad)?;
    let mut pos = 13usize;
    if packed & 0x80 != 0 {
        pos += 3 << ((packed & 7) + 1);
    }
    let mut frames = 0u64;
    while let Some(&block) = bytes.get(pos) {
        match block {
            0x21 => match skip_sub_blocks(bytes, pos + 2) {
                Some(next) => pos = next,
                None => break,
            },
            0x2C => {
                let (Some(left), Some(top), Some(w), Some(h), Some(&flags)) = (
                    le16(bytes, pos + 1),
                    le16(bytes, pos + 3),
                    le16(bytes, pos + 5),
                    le16(bytes, pos + 7),
                    bytes.get(pos + 9),
                ) else {
                    break;
                };
                if w == 0 || h == 0 || left + w > width || top + h > height {
                    return Err(MediaError::Decode("GIF frame outside the screen".into()));
                }
                let mut next = pos + 10;
                if flags & 0x80 != 0 {
                    next += 3 << ((flags & 7) + 1);
                }
                // The minimum code size byte, then the LZW sub-blocks.
                match skip_sub_blocks(bytes, next + 1) {
                    Some(end) => {
                        frames += 1;
                        pos = end;
                    }
                    None => break,
                }
            }
            _ => break,
        }
    }
    Ok(GifScan {
        width,
        height,
        frames,
    })
}

/// How many frames (`ANMF` chunks) the RIFF chunks of the WebP `bytes` hold, from a walk over
/// the chunk headers (no pixel is decoded); a file that ends in the middle of a chunk counts
/// what it has.
fn webp_frames(bytes: &[u8]) -> u64 {
    let mut frames = 0u64;
    let mut pos = 12usize;
    while let (Some(kind), Some(len)) = (
        pos.checked_add(4).and_then(|e| bytes.get(pos..e)),
        pos.checked_add(8).and_then(|e| bytes.get(pos + 4..e)),
    ) {
        if kind == b"ANMF" {
            frames += 1;
        }
        let len = u32::from_le_bytes([len[0], len[1], len[2], len[3]]) as usize;
        // Chunks are padded to an even size.
        match pos
            .checked_add(8)
            .and_then(|p| p.checked_add(len))
            .and_then(|p| p.checked_add(len & 1))
        {
            Some(next) => pos = next,
            None => break,
        }
    }
    frames
}

/// A JPEG of `d` (alpha on white) for `edge`, lowered step by step until it is within
/// [`MAX_PREVIEW_BYTES`].
fn jpeg_within_budget(d: &crate::decode::Decoded, mut edge: u32) -> Result<Encoded, MediaError> {
    loop {
        let out = d.preview_jpeg(edge, PREVIEW_QUALITY)?;
        if out.bytes.len() <= MAX_PREVIEW_BYTES {
            return Ok(out);
        }
        if edge <= 16 {
            return Err(MediaError::TooLarge);
        }
        edge = edge * 3 / 4;
    }
}

/// The preview of the picture `bytes` for a longest edge of `edge` (at most
/// [`MAX_PREVIEW_EDGE`], at least 1): the picture is never made larger. A still picture is
/// JPEG (quality 85), or PNG when it has alpha and the PNG stays within [`MAX_PREVIEW_BYTES`]
/// (else a JPEG on white). An animated GIF, and an animated WebP, stay as they are while at most [`MAX_KEPT_ANIMATION`] bytes, a canvas of at most
/// [`MAX_PREVIEW_EDGE`] squared and, for a GIF, frames times canvas within the pixel budget (MIME
/// type from the bytes); any other is shown as its first frame. Fails like [`decode`] for bytes
/// that are no picture, or too large to decode (a picture needing more than the decode
/// allocation limit for its pixels, a GIF frame outside its screen).
pub fn preview(bytes: &[u8], edge: u32) -> Result<Preview, MediaError> {
    let edge = edge.clamp(1, MAX_PREVIEW_EDGE);
    let info = probe_fixed(bytes)?;
    if info.mime == "image/gif" {
        // The walk also refuses a frame outside the screen, before any decoder allocates for it.
        scan_gif(bytes)?;
    }
    if let Some(image) = keep_animation(bytes, &info)? {
        return Ok(Preview { image, kept: true });
    }
    let pixels = u64::from(info.width) * u64::from(info.height);
    // The one-step resize of an alpha picture is the costly one: it has the lower budget.
    let budget = if info.has_alpha {
        MAX_PREVIEW_ALPHA_PIXELS
    } else {
        MAX_PREVIEW_PIXELS
    };
    if pixels > budget {
        return Err(MediaError::TooLarge);
    }
    let d = decode_fixed(bytes)?;
    let image = if d.has_alpha() {
        let png = d.preview_png(edge)?;
        if png.bytes.len() <= MAX_PREVIEW_BYTES {
            png
        } else {
            jpeg_within_budget(&d, edge)?
        }
    } else {
        jpeg_within_budget(&d, edge)?
    };
    Ok(Preview { image, kept: false })
}

/// The own bytes of an animation that [`preview`] keeps, cleaned of metadata, when `bytes` are
/// one (an animated GIF or WebP within the byte, canvas and frame budgets); `None` for anything
/// else. Nothing is decoded, so it is cheap to ask before reading or decoding a whole file.
/// Fails like [`preview`] for a GIF that is malformed or has a frame outside its screen.
pub fn kept_animation(bytes: &[u8]) -> Result<Option<Encoded>, MediaError> {
    if bytes.len() > MAX_KEPT_ANIMATION {
        return Ok(None);
    }
    let info = probe_fixed(bytes)?;
    if info.mime == "image/gif" {
        scan_gif(bytes)?;
    }
    keep_animation(bytes, &info)
}

/// The kept animation of `bytes` (see [`kept_animation`]), `info` being their probe. A GIF has
/// been through [`scan_gif`] already.
fn keep_animation(bytes: &[u8], info: &ImageInfo) -> Result<Option<Encoded>, MediaError> {
    if bytes.len() > MAX_KEPT_ANIMATION {
        return Ok(None);
    }
    let canvas = u64::from(info.width) * u64::from(info.height);
    let clean = match info.mime {
        "image/gif" => {
            let scan = scan_gif(bytes)?;
            let fits = scan.frames > 1
                && u64::from(scan.width) * u64::from(scan.height) <= MAX_KEPT_CANVAS
                && scan.frames * u64::from(scan.width) * u64::from(scan.height) <= MAX_KEPT_PIXELS;
            if !fits {
                return Ok(None);
            }
            clean_gif(bytes)
        }
        // Only an animated WebP is kept (a still one is re-encoded), within the canvas and the
        // frames times canvas budgets.
        "image/webp" => {
            let fits = canvas <= MAX_KEPT_CANVAS
                && crate::is_animated(bytes)
                && webp_frames(bytes).saturating_mul(canvas) <= MAX_KEPT_PIXELS;
            if !fits {
                return Ok(None);
            }
            // EXIF and XMP (a location) go; a file that cannot be cleaned is not kept.
            crate::strip::strip_animated(bytes).ok().map(|s| s.bytes)
        }
        _ => return Ok(None),
    };
    Ok(clean.map(|bytes| Encoded {
        bytes,
        mime: info.mime,
        width: info.width,
        height: info.height,
    }))
}

/// The GIF `bytes` without its comment, plain text and unknown application extensions (an XMP
/// packet may hold a location); the frames, the graphic control and the `NETSCAPE2.0` loop
/// count stay as they were. A tail that is cut off is dropped and the stream ended. `None` for
/// bytes that are no GIF header.
fn clean_gif(bytes: &[u8]) -> Option<Vec<u8>> {
    let packed = *bytes.get(10)?;
    let mut pos = 13usize;
    if packed & 0x80 != 0 {
        pos += 3 << ((packed & 7) + 1);
    }
    let mut out = bytes.get(..pos)?.to_vec();
    while let Some(&block) = bytes.get(pos) {
        match block {
            0x21 => {
                let label = *bytes.get(pos + 1)?;
                let Some(next) = skip_sub_blocks(bytes, pos + 2) else {
                    break;
                };
                let first = bytes.get(pos + 3..pos + 3 + 11);
                let keep = match label {
                    0xF9 => true,
                    0xFF => matches!(first, Some(b"NETSCAPE2.0" | b"ANIMEXTS1.0")),
                    _ => false,
                };
                if keep {
                    out.extend_from_slice(&bytes[pos..next]);
                }
                pos = next;
            }
            0x2C => {
                let flags = *bytes.get(pos + 9)?;
                let mut data = pos + 10;
                if flags & 0x80 != 0 {
                    data += 3 << ((flags & 7) + 1);
                }
                let Some(end) = skip_sub_blocks(bytes, data + 1) else {
                    break;
                };
                out.extend_from_slice(&bytes[pos..end]);
                pos = end;
            }
            _ => break,
        }
    }
    out.push(0x3B);
    Some(out)
}

/// A PNG of RGBA8888 `pixels` (`width * height * 4` bytes): what a front-end sends for a
/// blurhash stand-in. Fails for a size that does not match the bytes, or beyond the decode
/// limits.
pub fn rgba_png(width: u32, height: u32, pixels: Vec<u8>) -> Result<Encoded, MediaError> {
    let img = image::RgbaImage::from_raw(width, height, pixels)
        .ok_or_else(|| MediaError::Encode("pixels do not fit the size".into()))?;
    crate::decode::encode_png(&image::DynamicImage::ImageRgba8(img))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strip::with_orientation;
    use crate::{SampleFormat, sample_image};

    fn dims(p: &Preview) -> (u32, u32) {
        let d = crate::decode(&p.image.bytes).unwrap();
        (d.width(), d.height())
    }

    fn gif(frames: usize) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = image::codecs::gif::GifEncoder::new(&mut out);
            for i in 0..frames {
                let img =
                    image::RgbaImage::from_pixel(16, 8, image::Rgba([i as u8 * 90, 0, 0, 255]));
                enc.encode_frame(image::Frame::new(img)).unwrap();
            }
        }
        out
    }

    #[test]
    fn a_photo_is_cut_to_the_edge_and_never_upscaled() {
        let jpeg = sample_image(1200, 800, 3, SampleFormat::Jpeg).unwrap();
        let p = preview(&jpeg, 300).unwrap();
        assert!(!p.kept);
        assert_eq!(p.image.mime, "image/jpeg");
        assert_eq!(dims(&p), (300, 200));
        assert_eq!((p.image.width, p.image.height), (300, 200));
        // A small picture keeps its size, whatever the edge.
        let small = sample_image(120, 80, 3, SampleFormat::Jpeg).unwrap();
        assert_eq!(dims(&preview(&small, 2048).unwrap()), (120, 80));
        // The edge is capped at 2048 and floored at 1.
        let big = sample_image(3000, 1000, 3, SampleFormat::Jpeg).unwrap();
        assert_eq!(dims(&preview(&big, 100_000).unwrap()), (2048, 683));
        assert_eq!(dims(&preview(&big, 0).unwrap()).0, 1);
    }

    #[test]
    fn alpha_stays_a_png() {
        let sticker = sample_image(600, 600, 4, SampleFormat::PngAlpha).unwrap();
        let p = preview(&sticker, 256).unwrap();
        assert_eq!(p.image.mime, "image/png");
        assert_eq!(dims(&p), (256, 256));
        assert!(crate::decode(&p.image.bytes).unwrap().has_alpha());
        // An opaque PNG becomes a JPEG.
        let opaque = sample_image(600, 400, 4, SampleFormat::Png).unwrap();
        assert_eq!(preview(&opaque, 256).unwrap().image.mime, "image/jpeg");
    }

    #[test]
    fn the_exif_orientation_is_applied_and_no_metadata_is_written() {
        let jpeg = sample_image(400, 200, 5, SampleFormat::Jpeg).unwrap();
        let rotated = with_orientation(crate::strip_metadata(&jpeg).unwrap().bytes, 6);
        let p = preview(&rotated, 100).unwrap();
        // A quarter turn swaps the sides: 200 x 400 cut to 100 on the long side.
        assert_eq!(dims(&p), (50, 100));
        assert!(!p.image.bytes.windows(4).any(|w| w == b"Exif"));
    }

    #[test]
    fn a_decompression_bomb_and_garbage_are_refused() {
        let mut bomb = sample_image(8, 8, 1, SampleFormat::Png).unwrap();
        crate::sample::patch_png_size(&mut bomb, 100_000, 100_000);
        assert!(matches!(preview(&bomb, 256), Err(MediaError::TooLarge)));
        // Anything but the five formats is refused, whatever a guess would make of it.
        assert!(matches!(
            preview(b"II*\0\x08\0\0\0rest", 256),
            Err(MediaError::Unsupported)
        ));
        assert!(preview(b"not a picture at all", 256).is_err());
        assert!(preview(b"", 256).is_err());
    }

    #[test]
    fn an_animated_gif_is_kept_when_small_else_its_first_frame() {
        let animated = gif(3);
        let p = preview(&animated, 4).unwrap();
        assert!(p.kept);
        assert_eq!(
            (p.image.mime, p.image.bytes.as_slice()),
            ("image/gif", animated.as_slice())
        );
        assert_eq!((p.image.width, p.image.height), (16, 8));
        // A still GIF is an ordinary picture: cut to the edge, as a PNG or JPEG.
        let still = preview(&gif(1), 4).unwrap();
        assert!(!still.kept);
        assert_eq!(dims(&still).0, 4);
        // Over 4 MiB the animation is its first frame (a trailer keeps the file a GIF).
        let mut huge = animated.clone();
        let trailer = huge.pop().unwrap();
        huge.extend(std::iter::repeat_n(0u8, MAX_KEPT_ANIMATION));
        huge.push(trailer);
        let first = preview(&huge, 4).unwrap();
        assert!(!first.kept);
        assert_eq!(dims(&first).0, 4);
    }

    /// A GIF of `screen` size with one image descriptor per entry of `frames` (w, h), each with
    /// an empty LZW block (clear code, end of information).
    fn crafted_gif(screen: (u16, u16), frames: &[(u16, u16)]) -> Vec<u8> {
        let mut g = b"GIF89a".to_vec();
        g.extend(screen.0.to_le_bytes());
        g.extend(screen.1.to_le_bytes());
        g.extend([0, 0, 0]);
        for (w, h) in frames {
            g.push(0x2C);
            g.extend([0, 0, 0, 0]);
            g.extend(w.to_le_bytes());
            g.extend(h.to_le_bytes());
            g.push(0);
            g.extend([2, 1, 0x2C, 0]);
        }
        g.push(0x3B);
        g
    }

    #[test]
    fn a_gif_with_frames_far_outside_its_screen_is_refused_without_decoding() {
        let bomb = crafted_gif((1, 1), &[(65535, 65535), (65535, 65535)]);
        assert!(bomb.len() < 200);
        assert!(preview(&bomb, 256).is_err());
        // The same screen with frames that fit still works.
        let ok = crafted_gif((4, 4), &[(4, 4), (2, 2)]);
        assert!(preview(&ok, 256).unwrap().kept);
    }

    #[test]
    fn a_gif_with_a_huge_screen_and_tiny_frames_is_not_kept_and_not_decoded() {
        let big = crafted_gif((16384, 16384), &[(1, 1), (1, 1)]);
        assert_eq!(
            preview(&big, 256).unwrap_err().to_string(),
            MediaError::TooLarge.to_string()
        );
        // A canvas over the kept budget but within the decode limit is its first frame.
        let wide = crafted_gif((4096, 4096), &[(1, 1), (1, 1)]);
        assert!(preview(&wide, 256).map(|p| !p.kept).unwrap_or(true));
    }

    #[test]
    fn a_still_gif_with_a_broken_tail_is_not_kept() {
        let mut broken = gif(1);
        broken.pop();
        // A second image descriptor whose data is cut off.
        broken.extend([0x2C, 0, 0, 0, 0, 16, 0, 8, 0, 0, 2, 5, 1, 2, 3]);
        let p = preview(&broken, 4).unwrap();
        assert!(!p.kept);
        assert_eq!(dims(&p).0, 4);
        // Counting stops at complete frames: the cut-off one is no frame.
        assert_eq!(scan_gif(&broken).unwrap().frames, 1);
    }

    #[test]
    fn a_noisy_alpha_picture_stays_within_the_wire_budget() {
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        let mut px = vec![0u8; 2048 * 2048 * 4];
        for b in &mut px {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            *b = (state >> 24) as u8;
        }
        let png = rgba_png(2048, 2048, px).unwrap();
        assert!(
            png.bytes.len() > MAX_PREVIEW_BYTES,
            "the source must be too big for the test to mean anything"
        );
        let p = preview(&png.bytes, 2048).unwrap();
        assert!(p.image.bytes.len() <= MAX_PREVIEW_BYTES);
        assert!(p.image.bytes.len() * 4 / 3 + 4096 < 16 * 1024 * 1024);
    }

    #[test]
    fn a_picture_whose_pixels_exceed_the_alloc_limit_is_refused_before_decoding() {
        let mut jpeg = sample_image(64, 64, 3, SampleFormat::Jpeg).unwrap();
        // The SOF0 segment: marker, length, precision, height, width.
        let sof = jpeg.windows(2).position(|w| w == [0xFF, 0xC0]).unwrap();
        jpeg[sof + 5..sof + 7].copy_from_slice(&16_000u16.to_be_bytes());
        jpeg[sof + 7..sof + 9].copy_from_slice(&16_000u16.to_be_bytes());
        assert_eq!(
            (
                crate::probe(&jpeg).unwrap().width,
                crate::probe(&jpeg).unwrap().height
            ),
            (16_000, 16_000)
        );
        assert!(matches!(preview(&jpeg, 256), Err(MediaError::TooLarge)));
        assert!(matches!(crate::decode(&jpeg), Err(MediaError::TooLarge)));
    }

    /// A WebP with a `VP8X` header and `anmf` ANMF chunks of an empty body, hand-built (the
    /// walk reads chunk headers only, `probe` reads the canvas from the VP8X chunk).
    fn webp_chunks(canvas: (u32, u32), animated: bool, anmf: usize) -> Vec<u8> {
        let mut body = b"WEBP".to_vec();
        body.extend(b"VP8X");
        body.extend(10u32.to_le_bytes());
        body.extend([if animated { 0x02 } else { 0 }, 0, 0, 0]);
        body.extend(&(canvas.0 - 1).to_le_bytes()[..3]);
        body.extend(&(canvas.1 - 1).to_le_bytes()[..3]);
        for _ in 0..anmf {
            body.extend(b"ANMF");
            body.extend(0u32.to_le_bytes());
        }
        let mut out = b"RIFF".to_vec();
        out.extend((body.len() as u32).to_le_bytes());
        out.extend(body);
        out
    }

    #[test]
    fn the_webp_chunk_walk_counts_frames_without_decoding() {
        assert_eq!(webp_frames(&webp_chunks((8, 8), true, 3)), 3);
        assert_eq!(webp_frames(&webp_chunks((8, 8), false, 0)), 0);
        // A chunk that claims more bytes than the file has stops the walk.
        let mut cut = webp_chunks((8, 8), true, 2);
        cut.extend(b"ANMF");
        cut.extend(u32::MAX.to_le_bytes());
        cut.extend(b"ANMF");
        assert_eq!(webp_frames(&cut), 3);
    }

    #[test]
    fn a_still_webp_is_re_encoded_and_never_passed_raw() {
        use image::ImageEncoder as _;
        let mut still = Vec::new();
        image::codecs::webp::WebPEncoder::new_lossless(&mut still)
            .write_image(
                &vec![90u8; 64 * 48 * 3],
                64,
                48,
                image::ExtendedColorType::Rgb8,
            )
            .unwrap();
        assert_eq!(&still[8..12], b"WEBP");
        let p = preview(&still, 2048).unwrap();
        assert!(!p.kept, "a still WebP may carry EXIF/XMP: never raw");
        assert_ne!(p.image.bytes, still);
        assert!(matches!(p.image.mime, "image/jpeg" | "image/png"));
        assert_eq!(dims(&p), (64, 48));
    }

    #[test]
    fn an_animated_webp_is_kept_within_the_canvas_and_frame_budgets() {
        // The header of an animated WebP is enough for the keep decision's inputs; the keep
        // path itself needs the decoder to read the canvas, so the budgets are checked on the
        // functions that decide.
        let small = webp_chunks((64, 64), true, 3);
        assert!(crate::is_animated(&small));
        assert!(webp_frames(&small) * 64 * 64 <= MAX_KEPT_PIXELS);
        // 2048 x 2048 canvas and 17 frames: over the frames x canvas budget (64 Mi pixels).
        let heavy = webp_chunks((2048, 2048), true, 17);
        assert!(webp_frames(&heavy) * 2048 * 2048 > MAX_KEPT_PIXELS);
        assert_eq!(MAX_KEPT_PIXELS, 64 * 1024 * 1024);
    }

    /// `bytes` (a GIF) with `extra` blocks put right after the logical screen descriptor and
    /// the global colour table.
    fn gif_with_blocks(bytes: &[u8], extra: &[u8]) -> Vec<u8> {
        let mut at = 13usize;
        if bytes[10] & 0x80 != 0 {
            at += 3 << ((bytes[10] & 7) + 1);
        }
        [&bytes[..at], extra, &bytes[at..]].concat()
    }

    #[test]
    fn a_kept_gif_loses_its_comment_and_xmp_but_keeps_its_frames_and_loop() {
        let mut extra = vec![0x21, 0xFE, 7];
        extra.extend(b"secret!");
        extra.push(0);
        extra.extend([0x21, 0xFF, 11]);
        extra.extend(b"XMP DataXMP");
        extra.extend([4, 1, 2, 3, 4, 0]);
        extra.extend([0x21, 0xFF, 11]);
        extra.extend(b"NETSCAPE2.0");
        extra.extend([3, 1, 0, 0, 0]);
        let dirty = gif_with_blocks(&gif(3), &extra);
        assert!(dirty.windows(7).any(|w| w == b"secret!"));
        let p = preview(&dirty, 4).unwrap();
        assert!(p.kept);
        let out = &p.image.bytes;
        assert!(!out.windows(7).any(|w| w == b"secret!"));
        assert!(!out.windows(8).any(|w| w == b"XMP Data"));
        assert!(out.windows(11).any(|w| w == b"NETSCAPE2.0"));
        assert_eq!(scan_gif(out).unwrap().frames, 3);
        assert_eq!(out.last(), Some(&0x3B));
        // It is still the same animation to a decoder.
        assert_eq!(crate::decode(out).unwrap().width(), 16);
        // `kept_animation` gives the same bytes without a decode, and nothing for a still.
        assert_eq!(kept_animation(&dirty).unwrap().unwrap().bytes, *out);
        assert!(kept_animation(&gif(1)).unwrap().is_none());
    }

    /// An animated WebP of `frames` lossless frames of 16 x 8 with an EXIF chunk after them.
    fn animated_webp(frames: usize) -> Vec<u8> {
        use image::ImageEncoder as _;
        let mut still = Vec::new();
        image::codecs::webp::WebPEncoder::new_lossless(&mut still)
            .write_image(&[200u8; 16 * 8 * 3], 16, 8, image::ExtendedColorType::Rgb8)
            .unwrap();
        // The still's chunks after "RIFF" size and "WEBP" (a lone VP8L chunk).
        let frame_chunks = &still[12..];
        let chunk = |kind: &[u8; 4], body: &[u8]| {
            let mut c = kind.to_vec();
            c.extend((body.len() as u32).to_le_bytes());
            c.extend(body);
            if body.len() % 2 == 1 {
                c.push(0);
            }
            c
        };
        let mut body = b"WEBP".to_vec();
        body.extend(chunk(b"VP8X", &[0x02 | 0x08, 0, 0, 0, 15, 0, 0, 7, 0, 0]));
        body.extend(chunk(b"ANIM", &[0, 0, 0, 0, 0, 0]));
        for _ in 0..frames {
            let mut anmf = vec![0, 0, 0, 0, 0, 0, 15, 0, 0, 7, 0, 0, 100, 0, 0, 0];
            anmf.extend(frame_chunks);
            body.extend(chunk(b"ANMF", &anmf));
        }
        body.extend(chunk(b"EXIF", b"GPS-here!"));
        let mut out = b"RIFF".to_vec();
        out.extend((body.len() as u32).to_le_bytes());
        out.extend(body);
        out
    }

    #[test]
    fn an_animated_webp_is_kept_without_its_exif() {
        let webp = animated_webp(2);
        assert!(crate::is_animated(&webp));
        let p = preview(&webp, 64).unwrap();
        assert!(p.kept);
        assert_eq!(p.image.mime, "image/webp");
        assert!(webp.windows(9).any(|w| w == b"GPS-here!"));
        assert!(!p.image.bytes.windows(9).any(|w| w == b"GPS-here!"));
        assert_eq!(webp_frames(&p.image.bytes), 2);
        assert!((p.image.width, p.image.height) == (16, 8));
    }

    #[test]
    fn a_picture_over_the_preview_pixel_budget_is_refused_before_decoding() {
        // 7300 x 7300 is 53 Mpx: within MAX_ALLOC as RGB, over the preview budget.
        let mut png = sample_image(8, 8, 1, SampleFormat::Png).unwrap();
        crate::sample::patch_png_size(&mut png, 7300, 7300);
        let r = preview(&png, 256);
        assert!(
            matches!(r, Err(MediaError::TooLarge)),
            "{:?}",
            r.map(|p| p.kept)
        );
        // An alpha picture has the lower budget: 4200 x 4200 is 17.6 Mpx.
        let mut alpha = sample_image(8, 8, 1, SampleFormat::PngAlpha).unwrap();
        crate::sample::patch_png_size(&mut alpha, 4200, 4200);
        assert!(probe_fixed(&alpha).unwrap().has_alpha);
        assert!(matches!(preview(&alpha, 256), Err(MediaError::TooLarge)));
    }
}
