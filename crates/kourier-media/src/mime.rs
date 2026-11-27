//! Content types: magic-byte sniffing and file-name extensions.

/// The MIME type of a file from its first bytes, for the formats a messenger sends: images,
/// audio, video, PDF and ZIP. `None` when unknown. Most formats need 16 bytes at most; an
/// ISO-BMFF file's compatible brands and a Matroska file's `DocType` are read as far as `head`
/// goes (the core passes 64 bytes), and a file whose head ends before they are found is unknown
/// (the file name's extension then decides, [`mime_from_extension`]).
pub fn sniff_mime(head: &[u8]) -> Option<&'static str> {
    let starts = |sig: &[u8]| head.starts_with(sig);
    let at = |offset: usize, sig: &[u8]| head.get(offset..offset + sig.len()) == Some(sig);
    if starts(&[0xff, 0xd8, 0xff]) {
        return Some("image/jpeg");
    }
    if starts(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        return Some("image/png");
    }
    if starts(b"GIF87a") || starts(b"GIF89a") {
        return Some("image/gif");
    }
    if starts(b"RIFF") && at(8, b"WEBP") {
        return Some("image/webp");
    }
    if starts(b"RIFF") && at(8, b"WAVE") {
        return Some("audio/wav");
    }
    // "BM" alone starts plenty of text files: also require the zero reserved field and a known
    // DIB header size (BITMAPCOREHEADER … BITMAPV5HEADER).
    if starts(b"BM")
        && at(6, &[0, 0, 0, 0])
        && head
            .get(14..18)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .is_some_and(|dib| matches!(dib, 12 | 16 | 40 | 52 | 56 | 64 | 108 | 124))
    {
        return Some("image/bmp");
    }
    if at(4, b"ftyp") {
        return ftyp_mime(head);
    }
    if starts(&EBML_ID) {
        return ebml_mime(head);
    }
    if starts(b"OggS") {
        return Some("audio/ogg");
    }
    if starts(b"fLaC") {
        return Some("audio/flac");
    }
    if starts(b"ID3") || starts(&[0xff, 0xfb]) || starts(&[0xff, 0xf3]) || starts(&[0xff, 0xf2]) {
        return Some("audio/mpeg");
    }
    if starts(&[0xff, 0xf1]) || starts(&[0xff, 0xf9]) {
        return Some("audio/aac");
    }
    if starts(b"%PDF-") {
        return Some("application/pdf");
    }
    if starts(b"PK\x03\x04") {
        return Some("application/zip");
    }
    None
}

/// What an ISO-BMFF brand says the file is, `None` for a brand this table does not know.
/// 3GPP and 3GPP2 files (`3gp4`-`3gp9`, `3gg6`, `3g2a`-`3g2c`) are their own types: they are
/// not MP4 to the networks that tell the two apart.
fn brand_mime(brand: &[u8]) -> Option<&'static str> {
    match brand {
        b"heic" | b"heix" | b"hevc" | b"heim" | b"heis" => Some("image/heic"),
        b"mif1" | b"msf1" => Some("image/heif"),
        b"avif" | b"avis" => Some("image/avif"),
        b"crx " => Some("image/x-canon-cr3"),
        b"jp2 " | b"jpx " => Some("image/jp2"),
        b"M4A " | b"M4B " => Some("audio/mp4"),
        b"qt  " => Some("video/quicktime"),
        [b'3', b'g', b'p', b'4'..=b'9'] | b"3gg6" => Some("video/3gpp"),
        b"3g2a" | b"3g2b" | b"3g2c" => Some("video/3gpp2"),
        // The ISO family (`isom`, `iso2` ... `iso9`, `isoa` ...) and the MP4 brands writers use.
        [b'i', b's', b'o', c] if c.is_ascii_alphanumeric() => Some("video/mp4"),
        b"mp41" | b"mp42" | b"mp71" | b"avc1" | b"av01" | b"dash" | b"msdh" | b"msix" | b"M4V "
        | b"M4VH" | b"M4VP" | b"f4v " | b"mmp4" | b"XAVC" | b"CAEP" | b"dby1" => Some("video/mp4"),
        _ => None,
    }
}

/// The type of a file whose second box is `ftyp`: its major brand, else the first of its
/// compatible brands that this table knows, else `None` (a brand nobody knows is no MP4: the
/// extension decides). The list ends at the box's own size or the head's end, whichever comes
/// first; size zero (to the end of the file) reads to the head's end, a 64-bit size has no list.
fn ftyp_mime(head: &[u8]) -> Option<&'static str> {
    if let Some(known) = brand_mime(head.get(8..12)?) {
        return Some(known);
    }
    let size = u32::from_be_bytes(head.get(..4)?.try_into().ok()?);
    let end = match usize::try_from(size) {
        Ok(0) | Err(_) => head.len(),
        Ok(size) => size.min(head.len()),
    };
    let (brands, _cut_short) = head.get(16..end)?.as_chunks::<4>();
    brands.iter().find_map(|brand| brand_mime(brand))
}

/// The EBML header's element ID, the first four bytes of every Matroska and WebM file.
const EBML_ID: [u8; 4] = [0x1a, 0x45, 0xdf, 0xa3];
/// The element ID of `DocType` inside the EBML header.
const DOC_TYPE_ID: u32 = 0x4282;

/// Matroska or WebM, decided by the `DocType` child of the EBML header; `None` when it is not in
/// `head`, not a string this table knows, or the header does not parse. Bounded: every step
/// moves forward by at least two bytes inside `head`.
fn ebml_mime(head: &[u8]) -> Option<&'static str> {
    let (size, n) = ebml_vint(head.get(EBML_ID.len()..)?)?;
    let body = head.get(EBML_ID.len() + n..)?;
    let mut rest = &body[..usize::try_from(size).map_or(body.len(), |s| s.min(body.len()))];
    while !rest.is_empty() {
        let id_len = usize::try_from(rest[0].leading_zeros()).ok()? + 1;
        // An ID is one to four bytes and keeps its length marker (a first byte of zero is nine).
        if id_len > 4 {
            return None;
        }
        let id = rest
            .get(..id_len)?
            .iter()
            .fold(0u32, |id, b| (id << 8) | u32::from(*b));
        let (len, len_n) = ebml_vint(rest.get(id_len..)?)?;
        let data = id_len + len_n;
        let next = data.checked_add(usize::try_from(len).ok()?)?;
        if id == DOC_TYPE_ID {
            // An EBML string may be padded with zero bytes.
            let doc_type = rest.get(data..next)?;
            let end = doc_type.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1);
            return match &doc_type[..end] {
                b"webm" => Some("video/webm"),
                b"matroska" => Some("video/x-matroska"),
                _ => None,
            };
        }
        rest = rest.get(next..)?;
    }
    None
}

/// An EBML variable-length integer (its length marker removed): the value and the bytes it took.
/// `None` for a first byte of zero (longer than eight bytes) or a cut one.
fn ebml_vint(bytes: &[u8]) -> Option<(u64, usize)> {
    let first = *bytes.first()?;
    if first == 0 {
        return None;
    }
    let n = usize::try_from(first.leading_zeros()).ok()? + 1;
    let value = bytes
        .get(1..n)?
        .iter()
        .fold(u64::from(u32::from(first) & (0xff >> n)), |v, b| {
            (v << 8) | u64::from(*b)
        });
    Some((value, n))
}

const TABLE: &[(&str, &str)] = &[
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("png", "image/png"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("bmp", "image/bmp"),
    ("heic", "image/heic"),
    ("heif", "image/heif"),
    ("avif", "image/avif"),
    ("mp4", "video/mp4"),
    ("m4v", "video/mp4"),
    ("mov", "video/quicktime"),
    ("3gp", "video/3gpp"),
    ("3g2", "video/3gpp2"),
    ("webm", "video/webm"),
    ("mkv", "video/x-matroska"),
    ("mp3", "audio/mpeg"),
    ("m4a", "audio/mp4"),
    ("aac", "audio/aac"),
    ("ogg", "audio/ogg"),
    ("oga", "audio/ogg"),
    ("opus", "audio/ogg"),
    ("flac", "audio/flac"),
    ("wav", "audio/wav"),
    ("pdf", "application/pdf"),
    ("zip", "application/zip"),
    ("txt", "text/plain"),
    ("csv", "text/csv"),
    ("json", "application/json"),
];

/// The MIME type for a file-name extension (case-insensitive, without the dot).
pub fn mime_from_extension(ext: &str) -> Option<&'static str> {
    let ext = ext.to_ascii_lowercase();
    TABLE.iter().find(|(e, _)| *e == ext).map(|(_, m)| *m)
}

/// The usual extension for a MIME type (without the dot), for plaintext media files Qt opens by
/// name.
pub fn extension_for_mime(mime: &str) -> Option<&'static str> {
    let mime = mime.split(';').next().unwrap_or("").trim();
    if mime.eq_ignore_ascii_case("image/jpg") {
        return Some("jpg");
    }
    TABLE
        .iter()
        .find(|(_, m)| m.eq_ignore_ascii_case(mime))
        .map(|(e, _)| *e)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_common_formats() {
        assert_eq!(sniff_mime(&[0xff, 0xd8, 0xff, 0xe0]), Some("image/jpeg"));
        assert_eq!(sniff_mime(b"\x89PNG\r\n\x1a\n...."), Some("image/png"));
        assert_eq!(sniff_mime(b"GIF89a.."), Some("image/gif"));
        assert_eq!(sniff_mime(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(sniff_mime(b"\0\0\0\x18ftypisom"), Some("video/mp4"));
        assert_eq!(sniff_mime(b"\0\0\0\x18ftypheic"), Some("image/heic"));
        assert_eq!(sniff_mime(b"\0\0\0\x18ftypM4A "), Some("audio/mp4"));
        assert_eq!(sniff_mime(b"OggS\0"), Some("audio/ogg"));
        assert_eq!(sniff_mime(b"%PDF-1.7"), Some("application/pdf"));
        assert_eq!(sniff_mime(b"hello"), None);
        let mut bmp = Vec::new();
        image::RgbImage::new(2, 2)
            .write_to(&mut std::io::Cursor::new(&mut bmp), image::ImageFormat::Bmp)
            .expect("bmp");
        assert_eq!(sniff_mime(&bmp), Some("image/bmp"));
        assert_eq!(sniff_mime(b"BMI results for the week: fine"), None);
        assert_eq!(sniff_mime(b""), None);
    }

    #[test]
    fn extensions_both_ways() {
        assert_eq!(mime_from_extension("JPG"), Some("image/jpeg"));
        assert_eq!(mime_from_extension("exe"), None);
        assert_eq!(extension_for_mime("image/jpeg"), Some("jpg"));
        assert_eq!(extension_for_mime("audio/ogg; codecs=opus"), Some("ogg"));
        assert_eq!(extension_for_mime("application/x-unknown"), None);
    }

    #[test]
    fn three_gpp_files_are_known_by_their_extension() {
        assert_eq!(mime_from_extension("3gp"), Some("video/3gpp"));
        assert_eq!(mime_from_extension("3G2"), Some("video/3gpp2"));
        assert_eq!(extension_for_mime("video/3gpp"), Some("3gp"));
        assert_eq!(extension_for_mime("video/3gpp2"), Some("3g2"));
        // A Matroska file sniffs as itself, and its type has its extension.
        assert_eq!(extension_for_mime("video/x-matroska"), Some("mkv"));
        assert_eq!(mime_from_extension("mkv"), Some("video/x-matroska"));
    }

    /// An EBML element with a one-byte size (`data` is shorter than 127 bytes).
    fn element(id: &[u8], data: &[u8]) -> Vec<u8> {
        let mut e = id.to_vec();
        e.push(0x80 | u8::try_from(data.len()).expect("a short element"));
        e.extend(data);
        e
    }

    const DOC_TYPE: [u8; 2] = [0x42, 0x82];

    /// What every writer puts in the EBML header, with `doc_type` in its place.
    fn usual_children(doc_type: &[u8]) -> Vec<Vec<u8>> {
        vec![
            element(&[0x42, 0x86], &[1]),
            element(&[0x42, 0xf7], &[1]),
            element(&[0x42, 0xf2], &[4]),
            element(&[0x42, 0xf3], &[8]),
            element(&DOC_TYPE, doc_type),
            element(&[0x42, 0x87], &[4]),
            element(&[0x42, 0x85], &[2]),
        ]
    }

    /// A file's head: the EBML header holding `children`, then the Segment's ID.
    fn ebml_head(children: &[Vec<u8>]) -> Vec<u8> {
        let mut head = element(&EBML_ID, &children.concat());
        head.extend([0x18, 0x53, 0x80, 0x67]);
        head
    }

    #[test]
    fn ebml_names_webm_and_matroska_by_their_doc_type() {
        assert_eq!(
            sniff_mime(&ebml_head(&usual_children(b"webm"))),
            Some("video/webm")
        );
        assert_eq!(
            sniff_mime(&ebml_head(&usual_children(b"matroska"))),
            Some("video/x-matroska")
        );
        // Only the head counts, not what the header's size says is behind it.
        let head = ebml_head(&usual_children(b"matroska"));
        assert!(head.len() < 64);
        assert_eq!(sniff_mime(&head[..40]), Some("video/x-matroska"));
        // A string padded with zero bytes (EBML allows it) is the same string.
        assert_eq!(
            sniff_mime(&ebml_head(&usual_children(b"webm\0\0"))),
            Some("video/webm")
        );
    }

    #[test]
    fn ebml_skips_a_void_and_unknown_children_before_the_doc_type() {
        let mut children = usual_children(b"webm");
        children.insert(0, element(&[0xec], &[0; 5]));
        children.insert(3, element(&[0xec], &[]));
        children.insert(2, element(&[0x2a, 0xd7, 0xb1], &[7, 7]));
        assert_eq!(sniff_mime(&ebml_head(&children)), Some("video/webm"));
        // Matroska behind a Void and nothing else.
        let children = vec![element(&[0xec], &[0; 9]), element(&DOC_TYPE, b"matroska")];
        assert_eq!(sniff_mime(&ebml_head(&children)), Some("video/x-matroska"));
    }

    #[test]
    fn ebml_sizes_may_be_longer_than_one_byte() {
        // The header's size as an 8-byte integer, the DocType's as a 2-byte one.
        let mut doc_type = DOC_TYPE.to_vec();
        doc_type.extend([0x40, 0x08]);
        doc_type.extend(b"matroska");
        let mut head = EBML_ID.to_vec();
        head.extend([
            0x01,
            0,
            0,
            0,
            0,
            0,
            0,
            u8::try_from(doc_type.len()).expect("short"),
        ]);
        head.extend(&doc_type);
        assert_eq!(sniff_mime(&head), Some("video/x-matroska"));
        // A size that names more than the head holds is cut to the head.
        let mut head = EBML_ID.to_vec();
        head.extend([0x01, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]);
        head.extend(element(&DOC_TYPE, b"webm"));
        assert_eq!(sniff_mime(&head), Some("video/webm"));
    }

    #[test]
    fn ebml_without_a_doc_type_in_the_head_is_unknown() {
        // The head ends before the whole string: unknown, then the whole string: found.
        let head = ebml_head(&usual_children(b"webm"));
        let found_at = 4 + 1 + 16 + DOC_TYPE.len() + 1 + 4;
        for n in 0..found_at {
            assert_eq!(sniff_mime(&head[..n]), None, "cut at {n}");
        }
        assert_eq!(sniff_mime(&head[..found_at]), Some("video/webm"));
        // No DocType child at all.
        let mut children = usual_children(b"webm");
        children.remove(4);
        assert_eq!(sniff_mime(&ebml_head(&children)), None);
        // A DocType nobody here knows (or an empty one).
        for doc_type in [&b"foo"[..], b"webmx", b"matrosk", b"", b"\0\0\0\0"] {
            assert_eq!(sniff_mime(&ebml_head(&usual_children(doc_type))), None);
        }
        // A DocType after the header's own end is not in the header.
        let mut head = element(&EBML_ID, &[]);
        head.extend(element(&DOC_TYPE, b"webm"));
        assert_eq!(sniff_mime(&head), None);
        // A header that does not parse: a size or an ID with a first byte of zero.
        let mut head = EBML_ID.to_vec();
        head.extend([0x00; 12]);
        assert_eq!(sniff_mime(&head), None);
        let mut head = EBML_ID.to_vec();
        head.extend([0x90, 0x00, 0x81, 0x01]);
        head.extend(element(&DOC_TYPE, b"webm"));
        assert_eq!(sniff_mime(&head), None);
        // An element that claims more than the head holds.
        let mut head = EBML_ID.to_vec();
        head.extend([0x90, 0xec, 0x7f, 0, 0]);
        assert_eq!(sniff_mime(&head), None);
        assert_eq!(sniff_mime(&EBML_ID), None);
    }

    /// An `ftyp` box with a major brand, minor version 0 and the compatible `brands`.
    fn ftyp(major: &[u8; 4], brands: &[&[u8; 4]]) -> Vec<u8> {
        let mut b = vec![0; 4];
        b.extend(b"ftyp");
        b.extend(major);
        b.extend([0; 4]);
        for brand in brands {
            b.extend(*brand);
        }
        let size = u32::try_from(b.len()).expect("short");
        b[..4].copy_from_slice(&size.to_be_bytes());
        b
    }

    #[test]
    fn a_major_brand_names_the_type() {
        let cases: &[(&[&[u8; 4]], &str)] = &[
            (&[b"isom", b"iso2", b"iso9", b"isoa"], "video/mp4"),
            (
                &[b"mp41", b"mp42", b"avc1", b"dash", b"M4V ", b"f4v "],
                "video/mp4",
            ),
            (
                &[
                    b"3gp4", b"3gp5", b"3gp6", b"3gp7", b"3gp8", b"3gp9", b"3gg6",
                ],
                "video/3gpp",
            ),
            (&[b"3g2a", b"3g2b", b"3g2c"], "video/3gpp2"),
            (&[b"heic", b"heix", b"hevc", b"heim", b"heis"], "image/heic"),
            (&[b"mif1", b"msf1"], "image/heif"),
            (&[b"avif", b"avis"], "image/avif"),
            (&[b"crx "], "image/x-canon-cr3"),
            (&[b"jp2 ", b"jpx "], "image/jp2"),
            (&[b"M4A ", b"M4B "], "audio/mp4"),
            (&[b"qt  "], "video/quicktime"),
        ];
        for (majors, mime) in cases {
            for major in *majors {
                let name = String::from_utf8_lossy(*major).into_owned();
                assert_eq!(sniff_mime(&ftyp(major, &[])), Some(*mime), "{name}");
                // The major brand wins over what follows it.
                let with = ftyp(major, &[b"qt  ", b"heic", b"3gp6"]);
                assert_eq!(sniff_mime(&with), Some(*mime), "{name} with brands");
            }
        }
        // The name of a 3GP is its brand, not its sibling's.
        assert_ne!(
            sniff_mime(&ftyp(b"3gp6", &[])),
            sniff_mime(&ftyp(b"3g2a", &[]))
        );
    }

    #[test]
    fn an_unknown_major_brand_takes_the_first_known_compatible_brand() {
        let case = |brands: &[&[u8; 4]]| sniff_mime(&ftyp(b"zzzz", brands));
        assert_eq!(case(&[b"isom"]), Some("video/mp4"));
        assert_eq!(case(&[b"yyyy", b"xxxx", b"mp42"]), Some("video/mp4"));
        // The first brand this table knows wins.
        assert_eq!(case(&[b"yyyy", b"3gp6", b"isom"]), Some("video/3gpp"));
        assert_eq!(case(&[b"mif1", b"isom"]), Some("image/heif"));
        assert_eq!(case(&[b"qt  "]), Some("video/quicktime"));
        assert_eq!(case(&[b"3g2b"]), Some("video/3gpp2"));
        // The list ends where the box does, not where the head does.
        let mut head = ftyp(b"zzzz", &[b"yyyy"]);
        head.extend(b"isom");
        assert_eq!(sniff_mime(&head), None);
        // A box that says more than the head holds is read to the head's end; a brand cut
        // short is no brand.
        let whole = ftyp(b"zzzz", &[b"yyyy", b"3gp6"]);
        assert_eq!(sniff_mime(&whole), Some("video/3gpp"));
        assert_eq!(sniff_mime(&whole[..23]), None);
        assert_eq!(sniff_mime(&whole[..24]), Some("video/3gpp"));
        // Size zero (to the end of the file) reads the head's brands; a 64-bit size has no list.
        let mut zero = whole.clone();
        zero[..4].copy_from_slice(&0u32.to_be_bytes());
        assert_eq!(sniff_mime(&zero), Some("video/3gpp"));
        let mut large = whole.clone();
        large[..4].copy_from_slice(&1u32.to_be_bytes());
        assert_eq!(sniff_mime(&large), None);
    }

    #[test]
    fn an_unknown_major_brand_without_a_known_compatible_brand_is_unknown() {
        // The extension decides then; the old answer for every brand was video/mp4.
        assert_eq!(sniff_mime(&ftyp(b"zzzz", &[])), None);
        assert_eq!(sniff_mime(&ftyp(b"zzzz", &[b"yyyy", b"xxxx"])), None);
        // Not in the list (the 3GP brands from 4 up and `3gg6` are): the extension decides.
        assert_eq!(sniff_mime(&ftyp(b"3gp1", &[b"3gp1"])), None);
        // The ISO family ends in a letter or a digit.
        assert_eq!(sniff_mime(&ftyp(b"isoz", &[])), Some("video/mp4"));
        assert_eq!(sniff_mime(&ftyp(b"iso-", &[])), None);
        // Not enough head to hold a brand.
        assert_eq!(sniff_mime(b"\0\0\0\x18ftyp"), None);
        assert_eq!(sniff_mime(b"\0\0\0\x18ftypzz"), None);
        assert_eq!(sniff_mime(b"\0\0\0\x18ftypzzzz"), None);
    }

    #[test]
    fn no_head_makes_the_sniffer_panic() {
        let mut heads = vec![
            ebml_head(&usual_children(b"webm")),
            ebml_head(&usual_children(b"matroska")),
            ftyp(b"zzzz", &[b"yyyy", b"3gp6"]),
            ftyp(b"3gp6", &[b"isom"]),
        ];
        let mut with_void = usual_children(b"webm");
        with_void.insert(0, element(&[0xec], &[0; 5]));
        heads.push(ebml_head(&with_void));
        for head in heads {
            for n in 0..=head.len() {
                let _ = sniff_mime(&head[..n]);
            }
            for at in 0..head.len() {
                for byte in [0x00, 0x01, 0x7f, 0x80, 0xff, 0xec, 0x42] {
                    let mut hostile = head.clone();
                    hostile[at] = byte;
                    let _ = sniff_mime(&hostile);
                }
            }
        }
    }
}
