mod lock;
mod videos;

use super::*;

#[test]
fn the_container_is_told_by_the_first_bytes() {
    let cases: [(&[u8], Option<Container>); 6] = [
        (b"\0\0\0\x20ftypisom\0\0\0\0", Some(Container::Mp4)),
        (b"\0\0\0\x08wide\0\0\0\0", Some(Container::Mp4)),
        (
            b"\x1A\x45\xDF\xA3\x01\0\0\0\0\0\0\0",
            Some(Container::Matroska),
        ),
        (b"RIFF\0\0\0\0AVI LIST", Some(Container::Avi)),
        (b"RIFF\0\0\0\0WEBPVP8 ", None),
        (b"<svg xmlns=\"http", None),
    ];
    for (head, expected) in cases {
        assert_eq!(Container::sniff(head), expected, "{head:?}");
    }
    assert_eq!(Container::sniff(b""), None);
}

#[test]
fn the_probe_answer_gives_the_size_as_shown() {
    let plain = "width=640\nheight=360\nsample_aspect_ratio=1:1\nduration=3.000000\n";
    assert_eq!(
        parse_info(plain),
        Some(Info {
            width: 640,
            height: 360,
            duration_ms: Some(3000)
        })
    );
    let turned = "width=720\nheight=576\nsample_aspect_ratio=64:45\nrotation=-90\nduration=N/A\n";
    assert_eq!(
        parse_info(turned),
        Some(Info {
            width: 576,
            height: 1024,
            duration_ms: None
        })
    );
    assert_eq!(parse_info("width=0\nheight=360\n"), None);
    assert_eq!(parse_info("width=99999\nheight=360\n"), None);
    assert_eq!(parse_info("duration=1.0\n"), None);
}

#[test]
fn only_a_whole_picture_of_the_size_asked_is_taken() {
    let mut ppm = b"P6\n2 1\n255\n".to_vec();
    ppm.extend_from_slice(&[1, 2, 3, 4, 5, 6]);
    let frame = parse_ppm(&ppm, 2).expect("a picture");
    assert_eq!((frame.width, frame.height), (2, 1));
    assert_eq!(&frame.rgb[..], [1, 2, 3, 4, 5, 6]);
    assert!(parse_ppm(&ppm, 1).is_none(), "larger than asked");
    assert!(parse_ppm(&ppm[..ppm.len() - 1], 2).is_none(), "cut");
    ppm.push(0);
    assert!(parse_ppm(&ppm, 2).is_none(), "more than one picture");
    assert!(parse_ppm(b"P6\n-1 1\n255\n", 2).is_none());
}

#[test]
fn frames_stand_side_by_side() {
    let frame = |value: u8| Frame {
        width: 1,
        height: 2,
        rgb: Zeroizing::new(vec![value; 6]),
    };
    let row = side_by_side(&[&frame(1), &frame(2)]);
    assert_eq!((row.width, row.height), (2, 2));
    assert_eq!(&row.rgb[..], [1, 1, 1, 2, 2, 2, 1, 1, 1, 2, 2, 2]);
}
