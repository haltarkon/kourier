use super::*;
use crate::{EvidenceKind, SampleFormat, SampleLocated, decode, sample_image, sample_located};

const LEVEL: ScaleLevel = ScaleLevel::THREE;

fn look_of(bytes: &[u8]) -> Look {
    look(&mut Cursor::new(bytes), bytes.len() as u64)
}

fn is_found(bytes: &[u8]) -> bool {
    matches!(look_of(bytes), Look::Found(_))
}

/// A big-endian TIFF: IFD0 with the orientation `o` and the GPS IFD pointer, the GPS IFD with a
/// made-up latitude and longitude (synthetic values).
fn gps_tiff_turned(o: u16) -> Vec<u8> {
    let entry = |tag: u16, typ: u16, count: u32, value: [u8; 4]| {
        let mut e = tag.to_be_bytes().to_vec();
        e.extend(typ.to_be_bytes());
        e.extend(count.to_be_bytes());
        e.extend(value);
        e
    };
    // Header 8; IFD0 at 8 (2 + 2 * 12 + 4 = 30); GPS IFD at 38 (30); values at 68 and 92.
    let mut t = b"MM\0*".to_vec();
    t.extend(8u32.to_be_bytes());
    t.extend(2u16.to_be_bytes());
    let mut ov = o.to_be_bytes().to_vec();
    ov.extend([0, 0]);
    t.extend(entry(0x0112, 3, 1, ov.try_into().unwrap()));
    t.extend(entry(0x8825, 4, 1, 38u32.to_be_bytes()));
    t.extend(0u32.to_be_bytes());
    t.extend(2u16.to_be_bytes());
    t.extend(entry(2, 5, 3, 68u32.to_be_bytes()));
    t.extend(entry(4, 5, 3, 92u32.to_be_bytes()));
    t.extend(0u32.to_be_bytes());
    for (n, d) in [(11u32, 1u32), (22, 1), (33, 1), (44, 1), (55, 1), (6, 1)] {
        t.extend(n.to_be_bytes());
        t.extend(d.to_be_bytes());
    }
    t
}

/// `jpeg` with an APP1 EXIF segment holding `tiff` right after SOI.
fn with_app1(jpeg: &[u8], tiff: &[u8]) -> Vec<u8> {
    let mut payload = b"Exif\0\0".to_vec();
    payload.extend(tiff);
    let mut out = jpeg[..2].to_vec();
    out.extend([0xff, 0xe1]);
    out.extend(u16::try_from(payload.len() + 2).unwrap().to_be_bytes());
    out.extend(payload);
    out.extend(&jpeg[2..]);
    out
}

/// `jpeg` with its baseline frame header (SOF0) turned into an arithmetic-coded one (SOF9): no
/// decoder here opens it.
fn arithmetic(jpeg: &[u8]) -> Vec<u8> {
    let mut out = jpeg.to_vec();
    let mut pos = 2;
    loop {
        assert_eq!(out[pos], 0xff, "a marker at {pos}");
        let marker = out[pos + 1];
        assert_ne!(marker, 0xda, "no SOF0 before the scan");
        if marker == 0xc0 {
            out[pos + 1] = 0xc9;
            return out;
        }
        pos += 2 + usize::from(u16::from_be_bytes([out[pos + 2], out[pos + 3]]));
    }
}

/// F11: an arithmetic-coded JPEG with EXIF GPS and orientation 6 leaves without its GPS, with
/// only the orientation kept, and with its display size turned.
#[test]
fn an_arithmetic_jpeg_with_gps_and_orientation_six_leaves_without_gps() {
    let plain = sample_image(64, 48, 3, SampleFormat::Jpeg).unwrap();
    let located = arithmetic(&with_app1(&plain, &gps_tiff_turned(6)));
    assert!(is_found(&located), "the input carries a location");
    assert!(decode(&located).is_err(), "no decoder here opens it");
    let out = clean_still(&located, LEVEL).expect("stripped, not refused");
    assert_eq!(out.mime, "image/jpeg");
    assert!(!is_found(&out.bytes), "no location leaves");
    assert_eq!(
        exif_blob(&out.bytes).and_then(tiff::orientation),
        Some(6),
        "the orientation stays"
    );
    assert_eq!(
        (out.width, out.height),
        (48, 64),
        "the display size, turned"
    );
    // The same through the stripper alone.
    let stripped = strip_metadata(&located).expect("strips");
    assert!(!stripped.reencoded);
    assert!(!is_found(&stripped.bytes));
    assert_eq!(
        exif_blob(&stripped.bytes).and_then(tiff::orientation),
        Some(6)
    );
}

/// A turned PNG that does not re-encode keeps its orientation in an `eXIf` chunk (with a valid
/// CRC: the decoders read it back).
#[test]
fn a_minimal_orientation_exif_is_written_into_a_png_too() {
    let png = sample_image(20, 10, 1, SampleFormat::Png).unwrap();
    let out = crate::strip::with_orientation(png, 8);
    assert_eq!(exif_blob(&out).and_then(tiff::orientation), Some(8));
    let info = probe(&out).expect("still a PNG the decoder reads");
    assert_eq!(
        (info.width, info.height),
        (10, 20),
        "the decoder sees the orientation"
    );
}

/// `clean_still` never returns bytes whose look is Found, over the located samples; what it does
/// not clean is `NotMine`, by the magic.
#[test]
fn clean_still_never_returns_located_bytes() {
    for kind in SampleLocated::ALL {
        let located = sample_located(kind);
        assert!(is_found(&located), "{kind:?} is located");
        match clean_still(&located, LEVEL) {
            Ok(out) => {
                assert_eq!(
                    kind,
                    SampleLocated::Jpeg,
                    "only the JPEG is a picture it cleans"
                );
                assert!(!is_found(&out.bytes), "{kind:?}: no location leaves");
            }
            Err(e) => {
                assert_ne!(kind, SampleLocated::Jpeg, "the JPEG decodes: cleaned");
                assert_eq!(e, NotCleaned::NotMine, "{kind:?}");
            }
        }
    }
    // A located PNG (eXIf) and a turned located JPEG that decodes.
    let png = sample_image(30, 20, 2, SampleFormat::Png).unwrap();
    let png = with_exif_chunk(&png, &gps_tiff_turned(1));
    assert!(matches!(
        look_of(&png),
        Look::Found(e) if e.kind == EvidenceKind::ExifGps
    ));
    let out = clean_still(&png, LEVEL).unwrap();
    assert!(!is_found(&out.bytes));
    let jpeg = with_app1(
        &sample_image(40, 30, 2, SampleFormat::Jpeg).unwrap(),
        &gps_tiff_turned(6),
    );
    assert!(is_found(&jpeg));
    let out = clean_still(&jpeg, LEVEL).unwrap();
    assert!(!is_found(&out.bytes));
    assert_eq!(
        (out.width, out.height),
        (30, 40),
        "turned upright by the re-encode"
    );
    // GIF is not cleaned here (sent as it is).
    let gif = sample_image(8, 8, 1, SampleFormat::Gif).unwrap();
    assert_eq!(clean_still(&gif, LEVEL), Err(NotCleaned::NotMine));
}

/// A located picture of a cleaned type that neither re-encodes nor strips is refused, never
/// returned as it came.
#[test]
fn a_located_picture_that_cannot_be_cleaned_is_refused() {
    // A WebP whose image data is broken, with an EXIF chunk holding GPS.
    let mut chunks = Vec::new();
    let mut vp8x = vec![0x08, 0, 0, 0];
    vp8x.extend([0x0f, 0, 0, 0x0f, 0, 0]);
    for (typ, data) in [
        (b"VP8X", vp8x),
        (b"EXIF", gps_tiff_turned(1)),
        (b"VP8 ", vec![1, 2, 3, 4]),
    ] {
        chunks.extend(typ);
        chunks.extend(u32::try_from(data.len()).unwrap().to_le_bytes());
        chunks.extend(&data);
        if data.len() % 2 == 1 {
            chunks.push(0);
        }
    }
    let mut webp = b"RIFF".to_vec();
    webp.extend(u32::try_from(chunks.len() + 4).unwrap().to_le_bytes());
    webp.extend(b"WEBP");
    webp.extend(chunks);
    assert!(is_found(&webp), "the WebP carries a location");
    assert_eq!(clean_still(&webp, LEVEL), Err(NotCleaned::Refused));
    // A JPEG broken after its EXIF: no decode, no strip.
    let mut jpeg = with_app1(&[0xff, 0xd8], &gps_tiff_turned(1));
    jpeg.extend(b"not a marker");
    assert!(is_found(&jpeg));
    assert_eq!(clean_still(&jpeg, LEVEL), Err(NotCleaned::Refused));
    // The errors name no byte of the input.
    assert_eq!(
        NotCleaned::Refused.to_string(),
        "the picture could not be cleaned of its metadata"
    );
}

/// `png` with an `eXIf` chunk of `tiff` after IHDR.
fn with_exif_chunk(png: &[u8], tiff: &[u8]) -> Vec<u8> {
    let mut chunk = u32::try_from(tiff.len()).unwrap().to_be_bytes().to_vec();
    chunk.extend(b"eXIf");
    chunk.extend(tiff);
    let mut crc = flate2::Crc::new();
    crc.update(&chunk[4..]);
    chunk.extend(crc.sum().to_be_bytes());
    let mut out = png[..33].to_vec();
    out.extend(chunk);
    out.extend(&png[33..]);
    out
}

// Animated pictures (M1 A5, 5(c)): they stay animated; only their metadata goes.

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut c = u32::try_from(data.len()).unwrap().to_be_bytes().to_vec();
    c.extend(kind);
    c.extend(data);
    let mut crc = flate2::Crc::new();
    crc.update(&c[4..]);
    c.extend(crc.sum().to_be_bytes());
    c
}

/// The chunks of a PNG, in order: (type, whole chunk).
fn png_chunks(png: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
    let mut pos = 8;
    let mut out = Vec::new();
    while pos < png.len() {
        let n = u32::from_be_bytes(png[pos..pos + 4].try_into().unwrap()) as usize;
        out.push((
            png[pos + 4..pos + 8].try_into().unwrap(),
            png[pos..pos + 12 + n].to_vec(),
        ));
        pos += 12 + n;
    }
    out
}

/// An animated PNG with two frames, and every kind of metadata a writer puts in: EXIF with GPS
/// (orientation `o`), a text chunk, an `iTXt`, `tIME`, a private chunk, between the frames too.
fn apng(o: u16) -> Vec<u8> {
    let png = sample_image(20, 10, 3, SampleFormat::Png).unwrap();
    let chunks = png_chunks(&png);
    let mut out = png[..8].to_vec();
    for (kind, whole) in &chunks {
        out.extend(whole);
        match kind {
            b"IHDR" => {
                out.extend(png_chunk(b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0]));
                out.extend(png_chunk(b"eXIf", &gps_tiff_turned(o)));
                out.extend(png_chunk(b"tEXt", b"Comment\0a made-up place"));
                out.extend(png_chunk(b"iTXt", b"XML:com.adobe.xmp\0\0\0\0\0<x/>"));
                out.extend(png_chunk(b"tIME", &[7, 232, 11, 2, 1, 2, 3]));
                out.extend(png_chunk(b"prVt", b"private device data"));
                out.extend(png_chunk(b"gAMA", &[0, 1, 134, 160]));
                out.extend(png_chunk(b"fcTL", &[0; 26]));
            }
            b"IDAT" => {
                out.extend(png_chunk(b"tEXt", b"Software\0a camera"));
                out.extend(png_chunk(b"fcTL", &[1; 26]));
                out.extend(png_chunk(b"fdAT", &[0, 0, 0, 1, 9, 9, 9, 9]));
            }
            _ => {}
        }
    }
    out
}

/// The chunks of an animated PNG that are frames, whole.
fn frames(png: &[u8]) -> Vec<Vec<u8>> {
    png_chunks(png)
        .into_iter()
        .filter(|(k, _)| matches!(k, b"acTL" | b"fcTL" | b"IDAT" | b"fdAT"))
        .map(|(_, c)| c)
        .collect()
}

fn kinds(png: &[u8]) -> Vec<String> {
    png_chunks(png)
        .iter()
        .map(|(k, _)| String::from_utf8_lossy(k).into_owned())
        .collect()
}

#[test]
fn an_animated_png_stays_animated_with_its_frames_as_they_were() {
    let input = apng(1);
    assert!(is_animated(&input));
    assert!(is_found(&input), "the input carries a location");
    let out = clean_still(&input, LEVEL).unwrap();
    assert_eq!(out.mime, "image/png");
    assert_eq!((out.width, out.height), (20, 10));
    assert!(is_animated(&out.bytes));
    assert_eq!(frames(&out.bytes), frames(&input), "frames byte for byte");
    assert_eq!(
        kinds(&out.bytes),
        [
            "IHDR", "acTL", "gAMA", "fcTL", "IDAT", "fcTL", "fdAT", "IEND"
        ]
    );
    assert_eq!(look_of(&out.bytes), Look::None);
    assert!(!out.bytes.windows(4).any(|w| w == b"made"));
}

#[test]
fn a_rotated_animated_png_keeps_only_its_orientation() {
    let input = apng(6);
    let out = clean_still(&input, LEVEL).unwrap();
    assert!(is_animated(&out.bytes));
    assert_eq!(frames(&out.bytes), frames(&input));
    assert_eq!(look_of(&out.bytes), Look::None);
    let blob = exif_blob(&out.bytes).expect("the orientation stays");
    assert_eq!(tiff::orientation(blob), Some(6));
    assert!(
        blob.len() < 30,
        "only the orientation: {} bytes",
        blob.len()
    );
    assert_eq!(kinds(&out.bytes).iter().filter(|k| *k == "eXIf").count(), 1);
    assert!(
        !kinds(&out.bytes)
            .iter()
            .any(|k| k == "tEXt" || k == "iTXt" || k == "tIME")
    );
}

/// The allow-list of the animated PNG path (critic L6): every kind in it stays, any other goes.
#[test]
fn the_animated_png_allow_list_keeps_what_it_names_and_drops_the_rest() {
    let input = apng(1);
    let mut with = input[..33].to_vec();
    for kind in [
        b"PLTE", b"tRNS", b"gAMA", b"cHRM", b"sRGB", b"iCCP", b"sBIT", b"pHYs",
    ] {
        with.extend(png_chunk(kind, &[1, 2, 3, 4]));
    }
    for kind in [
        b"tEXt", b"zTXt", b"iTXt", b"tIME", b"eXIf", b"caBX", b"vpAg", b"dSIG",
    ] {
        with.extend(png_chunk(kind, b"Comment\0x"));
    }
    with.extend(&input[33..]);
    let out = clean_still(&with, LEVEL);
    let kept = kinds(&strip_for_list(&with));
    for kind in ["PLTE", "tRNS", "cHRM", "sRGB", "iCCP", "sBIT", "pHYs"] {
        assert!(kept.iter().any(|k| k == kind), "{kind} stays: {kept:?}");
    }
    for kind in [
        "tEXt", "zTXt", "iTXt", "tIME", "eXIf", "caBX", "vpAg", "dSIG",
    ] {
        assert!(!kept.iter().any(|k| k == kind), "{kind} goes: {kept:?}");
    }
    assert!(out.is_ok());
}

fn strip_for_list(png: &[u8]) -> Vec<u8> {
    crate::strip::strip_animated(png).unwrap().bytes
}

fn riff_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut c = kind.to_vec();
    c.extend(u32::try_from(data.len()).unwrap().to_le_bytes());
    c.extend(data);
    if data.len() % 2 == 1 {
        c.push(0);
    }
    c
}

fn le24(v: u32) -> [u8; 3] {
    [v as u8, (v >> 8) as u8, (v >> 16) as u8]
}

/// A lossless still WebP (the image crate's encoder): its one image chunk, whole.
fn webp_still(w: u32, h: u32) -> Vec<u8> {
    let img = image::DynamicImage::ImageRgba8(image::RgbaImage::from_fn(w, h, |x, y| {
        image::Rgba([(x * 7) as u8, (y * 11) as u8, 90, 255])
    }));
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::WebP).unwrap();
    out.into_inner()
}

/// The image chunk of a still WebP (the first chunk after the RIFF header, padded).
fn webp_image_chunk(webp: &[u8]) -> Vec<u8> {
    let n = u32::from_le_bytes(webp[16..20].try_into().unwrap()) as usize;
    webp[12..20 + n + (n & 1)].to_vec()
}

/// An animated WebP: canvas, animation, two frames, and EXIF with GPS, XMP, a text-like chunk of
/// odd size, and bytes after the RIFF.
fn animated_webp() -> Vec<u8> {
    let frame = webp_image_chunk(&webp_still(16, 12));
    let anmf = |x: u32| {
        let mut p = [le24(x), le24(0), le24(15), le24(11), le24(40)].concat();
        p.push(0);
        p.extend(&frame);
        riff_chunk(b"ANMF", &p)
    };
    let mut vp8x = vec![0x08 | 0x04 | 0x02 | 0x10, 0, 0, 0];
    vp8x.extend(le24(31));
    vp8x.extend(le24(11));
    let mut body = b"WEBP".to_vec();
    for chunk in [
        riff_chunk(b"VP8X", &vp8x),
        riff_chunk(b"ICCP", &[5; 9]),
        riff_chunk(b"ANIM", &[0, 0, 0, 0, 0, 0]),
        anmf(0),
        riff_chunk(b"EXIF", &gps_tiff_turned(1)),
        anmf(16),
        riff_chunk(b"XMP ", b"<x:xmpmeta>a made-up place</x:xmpmeta>"),
        riff_chunk(b"TEXT", b"a comment"),
    ] {
        body.extend(chunk);
    }
    let mut out = b"RIFF".to_vec();
    out.extend(u32::try_from(body.len()).unwrap().to_le_bytes());
    out.extend(body);
    out.extend(b"trailing bytes after the RIFF");
    out
}

/// An animated WebP whose second `ANMF` holds, behind its image, an `EXIF` and an odd-sized `XMP `
/// sub-chunk that carry canaries (the spec's "unknown chunks" of a frame, review R-M1 LOW-3).
fn animated_webp_with_frame_metadata() -> Vec<u8> {
    let frame = webp_image_chunk(&webp_still(16, 12));
    let anmf = |x: u32, extra: &[u8]| {
        let mut p = [le24(x), le24(0), le24(15), le24(11), le24(40)].concat();
        p.push(0);
        p.extend(&frame);
        p.extend(extra);
        riff_chunk(b"ANMF", &p)
    };
    let extra = [
        riff_chunk(b"EXIF", b"FRAMECANARY-exif"),
        riff_chunk(b"XMP ", b"FRAMECANARY-xmp"),
    ]
    .concat();
    let mut vp8x = vec![0x02 | 0x10, 0, 0, 0];
    vp8x.extend(le24(31));
    vp8x.extend(le24(11));
    let mut body = b"WEBP".to_vec();
    for chunk in [
        riff_chunk(b"VP8X", &vp8x),
        riff_chunk(b"ANIM", &[0, 0, 0, 0, 0, 0]),
        anmf(0, &[]),
        anmf(16, &extra),
    ] {
        body.extend(chunk);
    }
    let mut out = b"RIFF".to_vec();
    out.extend(u32::try_from(body.len()).unwrap().to_le_bytes());
    out.extend(body);
    out
}

fn riff_kinds(webp: &[u8]) -> Vec<String> {
    let mut pos = 12;
    let mut out = Vec::new();
    while pos + 8 <= webp.len() {
        out.push(String::from_utf8_lossy(&webp[pos..pos + 4]).into_owned());
        let n = u32::from_le_bytes(webp[pos + 4..pos + 8].try_into().unwrap()) as usize;
        pos += 8 + n + (n & 1);
    }
    out
}

fn anmf_chunks(webp: &[u8]) -> Vec<Vec<u8>> {
    let mut pos = 12;
    let mut out = Vec::new();
    while pos + 8 <= webp.len() {
        let n = u32::from_le_bytes(webp[pos + 4..pos + 8].try_into().unwrap()) as usize;
        if &webp[pos..pos + 4] == b"ANMF" {
            out.push(webp[pos..pos + 8 + n + (n & 1)].to_vec());
        }
        pos += 8 + n + (n & 1);
    }
    out
}

#[test]
fn an_animated_webp_stays_animated_with_its_frames_as_they_were() {
    let input = animated_webp();
    assert!(is_animated(&input));
    assert!(is_found(&input), "the input carries a location");
    let out = clean_still(&input, LEVEL).unwrap();
    assert_eq!(out.mime, "image/webp");
    assert_eq!((out.width, out.height), (32, 12), "the canvas");
    let b = &out.bytes;
    assert!(is_animated(b));
    assert_eq!(anmf_chunks(b).len(), 2);
    assert_eq!(anmf_chunks(b), anmf_chunks(&input), "frames byte for byte");
    assert_eq!(riff_kinds(b), ["VP8X", "ICCP", "ANIM", "ANMF", "ANMF"]);
    // Metadata flags cleared, animation and alpha flags kept.
    assert_eq!(b[20], 0x02 | 0x10);
    // The RIFF size is the file's own, the trailing bytes are gone.
    assert_eq!(
        u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize,
        b.len() - 8
    );
    assert_eq!(look_of(b), Look::None);
    assert!(!b.windows(4).any(|w| w == b"made" || w == b"trai"));
}

#[test]
fn metadata_inside_an_animated_webps_frame_goes() {
    let input = animated_webp_with_frame_metadata();
    assert!(input.windows(11).any(|w| w == b"FRAMECANARY"));
    assert!(is_animated(&input));
    let out = clean_still(&input, LEVEL).unwrap();
    let b = &out.bytes;
    assert!(
        !b.windows(11).any(|w| w == b"FRAMECANARY"),
        "a frame's sub-chunk is left"
    );
    assert!(is_animated(b));
    assert_eq!(riff_kinds(b), ["VP8X", "ANIM", "ANMF", "ANMF"]);
    // Both frames are now the same bytes but for their offsets: the image chunk stays whole.
    let frames = anmf_chunks(b);
    assert_eq!(frames[0].len(), frames[1].len());
    assert_eq!(
        u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize,
        b.len() - 8
    );
    assert_eq!((out.width, out.height), (32, 12));
    assert!(image::load_from_memory_with_format(b, image::ImageFormat::WebP).is_ok());
}

#[test]
fn a_frame_sub_chunk_that_runs_past_the_frame_refuses_the_clean() {
    let mut f = animated_webp_with_frame_metadata();
    // The EXIF sub-chunk's size field: past the frame.
    let at = f.windows(4).position(|w| w == b"EXIF").unwrap();
    f[at + 4..at + 8].copy_from_slice(&1000u32.to_le_bytes());
    assert!(clean_still(&f, LEVEL).is_err());
}

#[test]
fn a_still_webp_is_re_encoded_as_before() {
    let still = webp_still(24, 16);
    assert!(!is_animated(&still));
    let out = clean_still(&still, LEVEL).unwrap();
    let before = crate::scale_to_level(&still, LEVEL).unwrap();
    assert_eq!(out, before);
    assert!(!is_animated(&out.bytes));
}

#[test]
fn is_animated_reads_only_what_it_says() {
    let a = apng(1);
    assert!(is_animated(&a));
    // `acTL` after the first `IDAT` is no animation; a plain PNG and a plain WebP are none either.
    let plain = sample_image(20, 10, 3, SampleFormat::Png).unwrap();
    assert!(!is_animated(&plain));
    let mut late = plain.clone();
    let end = late.len() - 12;
    late.splice(end..end, png_chunk(b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0]));
    assert!(!is_animated(&late));
    assert!(!is_animated(&webp_still(8, 8)));
    assert!(!is_animated(&[]));
    assert!(!is_animated(b"RIFF"));
    // The flag, not the chunks, says it.
    let mut flagless = animated_webp();
    flagless[20] &= !0x02;
    assert!(!is_animated(&flagless));
    assert!(!is_animated(
        &sample_image(8, 8, 1, SampleFormat::Gif).unwrap()
    ));
}

#[test]
fn no_cut_or_flipped_byte_of_an_animation_panics_or_returns_a_location() {
    for f in [apng(6), animated_webp()] {
        for n in 0..f.len() {
            if let Ok(out) = clean_still(&f[..n], LEVEL) {
                assert!(!is_found(&out.bytes), "cut at {n}");
            }
        }
        for at in 0..f.len() {
            let mut g = f.clone();
            g[at] ^= 0xff;
            if let Ok(out) = clean_still(&g, LEVEL) {
                assert!(!is_found(&out.bytes), "flip at {at}");
            }
        }
    }
}

#[test]
fn the_cleaned_types_do_not_change_and_the_doc_says_why() {
    assert_eq!(
        CLEANED_TYPES,
        &["image/jpeg", "image/png", "image/webp", "image/bmp"]
    );
}
