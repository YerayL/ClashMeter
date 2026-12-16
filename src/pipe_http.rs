//! A single HTTP response from a local Mihomo named pipe. The caller owns
//! the transport timeout. This parser never waits for EOF on a framed body.
use crate::capture::Failure::{self, Http, Invalid, Offline};
use std::io::{BufRead, BufReader, Read};

const MAX_BODY: usize = 64 * 1024 * 1024;
const MAX_META: usize = 64 * 1024;

// Bound the read itself so a peer cannot grow a line indefinitely before CRLF.
fn line<'a>(
    reader: &mut impl BufRead,
    budget: &mut usize,
    buf: &'a mut Vec<u8>,
) -> Result<&'a str, Failure> {
    if *budget < 2 {
        return Err(Invalid);
    }
    buf.clear();
    let n = reader
        .take(*budget as u64)
        .read_until(b'\n', buf)
        .map_err(|_| Offline)?;
    *budget -= n;
    let bytes = buf.strip_suffix(b"\r\n").ok_or(Invalid)?;
    if bytes.iter().any(|&b| b.is_ascii_control() && b != b'\t') {
        return Err(Invalid);
    }
    std::str::from_utf8(bytes).map_err(|_| Invalid)
}

fn field(text: &str) -> Result<(&str, &str), Failure> {
    let (name, value) = text.split_once(':').ok_or(Invalid)?;
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
    {
        return Err(Invalid);
    }
    Ok((name, value.trim_matches([' ', '\t'])))
}

// Commit bytes only as they arrive. An advertised length never causes an
// allocation of that size. For close-delimited bodies only, EOF is required.
fn append(
    reader: &mut impl BufRead,
    body: &mut Vec<u8>,
    size: Option<usize>,
) -> Result<(), Failure> {
    let available = MAX_BODY - body.len();
    if size.is_some_and(|n| n > available) {
        return Err(Invalid);
    }
    let mut left = size.unwrap_or(available + 1);
    while left > 0 {
        let buf = reader.fill_buf().map_err(|_| Offline)?;
        if buf.is_empty() {
            return if size.is_none() { Ok(()) } else { Err(Invalid) };
        }
        let n = buf.len().min(left);
        if n > MAX_BODY - body.len() {
            return Err(Invalid);
        }
        body.extend_from_slice(&buf[..n]);
        reader.consume(n);
        left -= n;
    }
    Ok(())
}

pub(super) fn read_response(reader: impl Read) -> Result<Vec<u8>, Failure> {
    let mut reader = BufReader::with_capacity(8192, reader);
    let mut budget = MAX_META;
    let mut buf = Vec::new();
    let mut status = line(&mut reader, &mut budget, &mut buf)?.split(' ');
    let http10 = match status.next() {
        Some("HTTP/1.0") => true,
        Some("HTTP/1.1") => false,
        _ => return Err(Invalid),
    };
    let code = status.next().ok_or(Invalid)?;
    if code.len() != 3 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Invalid);
    }
    match code.parse::<u32>().map_err(|_| Invalid)? {
        200 => {}
        n @ 100..=599 => return Err(Http(n)),
        _ => return Err(Invalid),
    }

    let (mut length, mut chunked, mut close, mut keep_alive) = (None, false, false, false);
    loop {
        let text = line(&mut reader, &mut budget, &mut buf)?;
        if text.is_empty() {
            break;
        }
        let (name, value) = field(text)?;
        if name.eq_ignore_ascii_case("Content-Length") {
            if length.is_some() || !value.bytes().all(|b| b.is_ascii_digit()) {
                return Err(Invalid);
            }
            length = Some(value.parse::<usize>().map_err(|_| Invalid)?);
        } else if name.eq_ignore_ascii_case("Transfer-Encoding") {
            if chunked || !value.eq_ignore_ascii_case("chunked") {
                return Err(Invalid);
            }
            chunked = true;
        } else if name.eq_ignore_ascii_case("Connection") {
            for token in value.split(',').map(str::trim) {
                close |= token.eq_ignore_ascii_case("close");
                keep_alive |= token.eq_ignore_ascii_case("keep-alive");
            }
        }
    }

    let mut body = Vec::with_capacity(8192);
    if !chunked {
        if length.is_none() && !(close || (http10 && !keep_alive)) {
            return Err(Invalid);
        }
        append(&mut reader, &mut body, length)?;
        return Ok(body);
    }
    if length.is_some() || http10 {
        return Err(Invalid);
    }

    loop {
        let text = line(&mut reader, &mut budget, &mut buf)?;
        let digits = text
            .split_once(';')
            .map_or(text, |(size, _)| size.trim_end());
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Invalid);
        }
        let n = usize::from_str_radix(digits, 16).map_err(|_| Invalid)?;
        if n == 0 {
            break;
        }
        append(&mut reader, &mut body, Some(n))?;
        let mut crlf = 2;
        if !line(&mut reader, &mut crlf, &mut buf)?.is_empty() {
            return Err(Invalid);
        }
    }
    loop {
        let text = line(&mut reader, &mut budget, &mut buf)?;
        if text.is_empty() {
            return Ok(body);
        }
        let (name, _) = field(text)?;
        if name.eq_ignore_ascii_case("Content-Length")
            || name.eq_ignore_ascii_case("Transfer-Encoding")
        {
            return Err(Invalid);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{self, Cursor};

    // Model a persistent pipe with short reads. An extra read after the
    // response would block, so report a timeout instead of EOF.
    struct Fragments<'a>(&'a [u8], usize);
    impl Read for Fragments<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.0.is_empty() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            let n = self.1.min(buf.len());
            self.0.read(&mut buf[..n])
        }
    }

    #[test]
    fn framed_responses_finish_without_waiting_for_close() {
        for step in [1, 3, 1024] {
            let bytes =
                b"HTTP/1.1 200 OK\r\ncontent-LENGTH:\t5 \r\nConnection: close\r\n\r\na\r\nb!";
            assert_eq!(read_response(Fragments(bytes, step)).unwrap(), b"a\r\nb!");
            let bytes = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: Chunked\r\n\r\n3;key=value\r\nabc\r\nA;hint=\"a;b\"\r\n0123456789\r\n0;end=yes\r\nX-Result: ok\r\n\r\n";
            assert_eq!(
                read_response(Fragments(bytes, step)).unwrap(),
                b"abc0123456789"
            );
        }
        let empty = b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n";
        assert!(read_response(Fragments(empty, 2)).unwrap().is_empty());
    }

    #[test]
    fn close_delimited_and_http10() {
        for header in [
            "HTTP/1.1 200 OK\r\nConnection: foo, Close",
            "HTTP/1.0 200 OK",
        ] {
            let wire = format!("{header}\r\n\r\nhello");
            assert_eq!(read_response(wire.as_bytes()).unwrap(), b"hello");
        }
        let bad = b"HTTP/1.1 200 OK\r\nConnection: keep-alive\r\n\r\n";
        assert_eq!(read_response(Fragments(bad, 1)), Err(Invalid));
    }

    #[test]
    fn distinguishes_status_io_and_bad_framing() {
        assert_eq!(
            read_response(Fragments(b"HTTP/1.1 401 Unauthorized\r\n", 1)),
            Err(Http(401))
        );
        assert_eq!(
            read_response(Fragments(b"HTTP/1.1 200 OK\r\n", 1)),
            Err(Offline)
        );
        assert_eq!(
            read_response(Fragments(
                b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nx",
                1
            )),
            Err(Offline)
        );
        for wire in [
            "nope\r\n",
            "HTTP/1.1 20 OK\r\n",
            "HTTP/1.1 200 OK\n\n",
            "HTTP/1.1 200 OK\r\nmalformed\r\n\r\n",
            "HTTP/1.1 200 OK\r\nContent-Length: +1\r\n\r\nx",
            "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nx",
            "HTTP/1.1 200 OK\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nx",
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Length: 0\r\n\r\n0\r\n\r\n",
        ] {
            assert_eq!(read_response(wire.as_bytes()), Err(Invalid));
        }
        for body in [
            "x\r\n",
            "+a\r\n",
            "1\r\nx!!0\r\n\r\n",
            "0\r\n",
            "0\r\nbad\r\n\r\n",
            "0\r\nContent-Length: 0\r\n\r\n",
        ] {
            let wire = format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{body}");
            assert_eq!(read_response(wire.as_bytes()), Err(Invalid));
        }
    }

    #[test]
    fn checks_limits_before_requesting_body_bytes() {
        let too_long = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
            MAX_BODY + 1
        );
        assert_eq!(
            read_response(Fragments(too_long.as_bytes(), 7)),
            Err(Invalid)
        );
        let oversized = format!("HTTP/1.1 200 OK\r\nX-Padding: {}", "a".repeat(MAX_META));
        let mut reader = Cursor::new(oversized.as_bytes());
        assert_eq!(read_response(&mut reader), Err(Invalid));
        assert_eq!(reader.position(), MAX_META as u64);
        for body in [
            "1\r\nx\r\n4000000\r\n".to_owned(),
            format!("0\r\nX-Info: {}", "a".repeat(MAX_META)),
        ] {
            let wire = format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{body}");
            assert_eq!(read_response(Fragments(wire.as_bytes(), 128)), Err(Invalid));
        }
    }
}
