//! LSP-style framing: `Content-Length: <n>\r\n` (other headers ignored), an empty line, then
//! `n` bytes of UTF-8 JSON. The same framing `vscode-jsonrpc`'s stream readers and writers use.

/// The largest body the decoder takes (a page of a timeline is far smaller).
pub const MAX_BODY: usize = 16 << 20;

/// The longest header block the decoder waits for before it calls the stream broken.
pub const MAX_HEADER: usize = 4096;

/// Why a stream cannot be read further: the connection is closed after any of these.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CodecError {
    /// The header block is longer than [`MAX_HEADER`] without ending.
    #[error("header block too long")]
    HeaderTooLong,
    /// The header block names no `Content-Length`.
    #[error("no Content-Length header")]
    NoLength,
    /// `Content-Length` is not a number.
    #[error("bad Content-Length header")]
    BadLength,
    /// A header line is not `Name: value` in ASCII.
    #[error("bad header line")]
    BadHeader,
    /// The body is longer than [`MAX_BODY`].
    #[error("body too large")]
    TooLarge,
}

/// Frames `body`.
pub fn encode(body: &[u8]) -> Vec<u8> {
    let mut out = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    out.extend_from_slice(body);
    out
}

/// An incremental decoder: [`Decoder::push`] what the stream gave, then take the complete
/// bodies with [`Decoder::next_body`] until it says `None`.
#[derive(Default)]
pub struct Decoder {
    buf: Vec<u8>,
}

impl Decoder {
    /// An empty decoder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends bytes read from the stream.
    pub fn push(&mut self, data: &[u8]) {
        self.buf.extend_from_slice(data);
    }

    /// Bytes held that are not yet a whole message.
    pub fn pending(&self) -> usize {
        self.buf.len()
    }

    /// The next complete body, `None` while more bytes are needed.
    pub fn next_body(&mut self) -> Result<Option<Vec<u8>>, CodecError> {
        let Some(end) = find(&self.buf, b"\r\n\r\n") else {
            return if self.buf.len() > MAX_HEADER {
                Err(CodecError::HeaderTooLong)
            } else {
                Ok(None)
            };
        };
        if end > MAX_HEADER {
            return Err(CodecError::HeaderTooLong);
        }
        let len = content_length(&self.buf[..end])?;
        if len > MAX_BODY {
            return Err(CodecError::TooLarge);
        }
        let start = end + 4;
        if self.buf.len() < start + len {
            return Ok(None);
        }
        let body = self.buf[start..start + len].to_vec();
        self.buf.drain(..start + len);
        Ok(Some(body))
    }
}

fn content_length(header: &[u8]) -> Result<usize, CodecError> {
    let text = std::str::from_utf8(header).map_err(|_| CodecError::BadHeader)?;
    let mut length = None;
    for line in text.split("\r\n") {
        let (name, value) = line.split_once(':').ok_or(CodecError::BadHeader)?;
        if !name.is_ascii() || name.trim().is_empty() {
            return Err(CodecError::BadHeader);
        }
        if name.trim().eq_ignore_ascii_case("content-length") {
            let n = value
                .trim()
                .parse::<usize>()
                .map_err(|_| CodecError::BadLength)?;
            length = Some(n);
        }
    }
    length.ok_or(CodecError::NoLength)
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_round_trips() {
        let mut d = Decoder::new();
        d.push(&encode(br#"{"a":1}"#));
        assert_eq!(d.next_body().unwrap().unwrap(), br#"{"a":1}"#);
        assert_eq!(d.next_body().unwrap(), None);
        assert_eq!(d.pending(), 0);
    }

    #[test]
    fn bytes_may_come_one_at_a_time_and_frames_back_to_back() {
        let mut all = encode("{\"x\":\"é\"}".as_bytes());
        all.extend(encode(b"[]"));
        let mut d = Decoder::new();
        let mut got = Vec::new();
        for b in all {
            d.push(&[b]);
            while let Some(body) = d.next_body().unwrap() {
                got.push(body);
            }
        }
        assert_eq!(
            got,
            vec!["{\"x\":\"é\"}".as_bytes().to_vec(), b"[]".to_vec()]
        );
    }

    #[test]
    fn other_headers_are_ignored_and_names_are_case_blind() {
        let mut d = Decoder::new();
        d.push(b"Content-Type: application/vscode-jsonrpc; charset=utf-8\r\ncontent-length: 2\r\n\r\n{}");
        assert_eq!(d.next_body().unwrap().unwrap(), b"{}");
    }

    #[test]
    fn broken_headers_are_errors() {
        let mut d = Decoder::new();
        d.push(b"X: 1\r\n\r\n{}");
        assert_eq!(d.next_body(), Err(CodecError::NoLength));
        let mut d = Decoder::new();
        d.push(b"Content-Length: two\r\n\r\n{}");
        assert_eq!(d.next_body(), Err(CodecError::BadLength));
        let mut d = Decoder::new();
        d.push(b"garbage\r\n\r\n");
        assert_eq!(d.next_body(), Err(CodecError::BadHeader));
        let mut d = Decoder::new();
        d.push(format!("Content-Length: {}\r\n\r\n", MAX_BODY + 1).as_bytes());
        assert_eq!(d.next_body(), Err(CodecError::TooLarge));
        let mut d = Decoder::new();
        d.push(&vec![b'a'; MAX_HEADER + 1]);
        assert_eq!(d.next_body(), Err(CodecError::HeaderTooLong));
    }
}
