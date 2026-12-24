//! The part of BER that LDAP uses (RFC 4511 §5.1): one-byte tags and definite lengths.
//!
//! Everything read here comes from the network, so nothing in this file may panic: MBL is
//! built with `panic = "abort"`, and a broken answer must not stop the server.

pub const INTEGER: u8 = 0x02;
pub const OCTET_STRING: u8 = 0x04;
pub const BOOLEAN: u8 = 0x01;
pub const ENUMERATED: u8 = 0x0a;
pub const SEQUENCE: u8 = 0x30;
pub const SET: u8 = 0x31;

/// A tag, the length and the content.
pub fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(content.len() + 6);
    out.push(tag);
    let len = content.len();
    if len < 0x80 {
        out.push(len as u8);
    } else {
        let bytes = len.to_be_bytes();
        let skip = bytes.iter().take_while(|b| **b == 0).count();
        out.push(0x80 | (bytes.len() - skip) as u8);
        out.extend_from_slice(&bytes[skip..]);
    }
    out.extend_from_slice(content);
    out
}

pub fn int(tag: u8, value: i32) -> Vec<u8> {
    let bytes = value.to_be_bytes();
    // The shortest form that keeps the sign.
    let mut skip = 0;
    while skip < 3
        && ((bytes[skip] == 0 && bytes[skip + 1] < 0x80)
            || (bytes[skip] == 0xff && bytes[skip + 1] >= 0x80))
    {
        skip += 1;
    }
    tlv(tag, &bytes[skip..])
}

pub fn text(value: &str) -> Vec<u8> {
    tlv(OCTET_STRING, value.as_bytes())
}

/// Reads elements one after another.
#[derive(Debug, Clone, Copy)]
pub struct Reader<'a>(&'a [u8]);

/// The tag and the content of an element, and how many bytes it took. `Ok(None)` when more
/// bytes are needed.
type Element<'a> = (u8, &'a [u8], usize);

/// The answer is not BER as LDAP uses it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Malformed;

fn element(data: &[u8]) -> Result<Option<Element<'_>>, Malformed> {
    let (Some(&tag), Some(&first)) = (data.first(), data.get(1)) else { return Ok(None) };
    // LDAP has no tag numbers above 30.
    if tag & 0x1f == 0x1f {
        return Err(Malformed);
    }
    let (len, header) = if first < 0x80 {
        (usize::from(first), 2)
    } else {
        let count = usize::from(first & 0x7f);
        if count == 0 || count > 4 {
            return Err(Malformed);
        }
        let Some(bytes) = data.get(2..2 + count) else { return Ok(None) };
        (bytes.iter().fold(0usize, |n, b| (n << 8) | usize::from(*b)), 2 + count)
    };
    let end = header.checked_add(len).ok_or(Malformed)?;
    Ok(data.get(header..end).map(|content| (tag, content, end)))
}

/// How long the message at the start of `data` is, once its header has arrived.
pub fn message_len(data: &[u8]) -> Result<Option<usize>, Malformed> {
    let (Some(&tag), Some(&first)) = (data.first(), data.get(1)) else { return Ok(None) };
    if tag != SEQUENCE {
        return Err(Malformed);
    }
    if first < 0x80 {
        return Ok(Some(2 + usize::from(first)));
    }
    let count = usize::from(first & 0x7f);
    if count == 0 || count > 4 {
        return Err(Malformed);
    }
    let Some(bytes) = data.get(2..2 + count) else { return Ok(None) };
    let len = bytes.iter().fold(0usize, |n, b| (n << 8) | usize::from(*b));
    len.checked_add(2 + count).ok_or(Malformed).map(Some)
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self(data)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The next element, whatever it is.
    pub fn any(&mut self) -> Result<(u8, &'a [u8]), Malformed> {
        let (tag, content, used) = element(self.0)?.ok_or(Malformed)?;
        self.0 = self.0.get(used..).unwrap_or_default();
        Ok((tag, content))
    }

    /// The next element, which must have this tag.
    pub fn expect(&mut self, tag: u8) -> Result<&'a [u8], Malformed> {
        let (found, content) = self.any()?;
        if found == tag { Ok(content) } else { Err(Malformed) }
    }

    pub fn int(&mut self, tag: u8) -> Result<i32, Malformed> {
        let bytes = self.expect(tag)?;
        if bytes.is_empty() || bytes.len() > 4 {
            return Err(Malformed);
        }
        let start = if bytes[0] >= 0x80 { -1 } else { 0 };
        Ok(bytes.iter().fold(start, |n: i32, b| (n << 8) | i32::from(*b)))
    }

    pub fn text(&mut self) -> Result<String, Malformed> {
        Ok(String::from_utf8_lossy(self.expect(OCTET_STRING)?).into_owned())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_lengths_are_written_the_short_way() {
        assert_eq!(int(INTEGER, 0), [2, 1, 0]);
        assert_eq!(int(INTEGER, 127), [2, 1, 127]);
        assert_eq!(int(INTEGER, 128), [2, 2, 0, 128]);
        assert_eq!(int(INTEGER, -1), [2, 1, 0xff]);
        assert_eq!(tlv(4, &[7; 127])[..2], [4, 127]);
        assert_eq!(tlv(4, &[7; 200])[..3], [4, 0x81, 200]);
        assert_eq!(tlv(4, &[7; 300])[..4], [4, 0x82, 1, 44]);
        for n in [0, 1, 127, 128, 255, 256, 65_535, 1 << 30, i32::MAX, -1, -129, i32::MIN] {
            assert_eq!(Reader::new(&int(INTEGER, n)).int(INTEGER), Ok(n), "{n}");
        }
        let long = tlv(OCTET_STRING, &[b'a'; 300]);
        assert_eq!(Reader::new(&long).text().unwrap().len(), 300);
        assert_eq!(message_len(&tlv(SEQUENCE, &[0; 300])[..4]), Ok(Some(304)));
    }

    #[test]
    fn broken_answers_are_errors_not_panics() {
        assert_eq!(message_len(b"HTTP/1.1 400 Bad Request"), Err(Malformed));
        assert_eq!(message_len(&[0x30]), Ok(None));
        assert_eq!(message_len(&[0x30, 0x80]), Err(Malformed));
        assert_eq!(message_len(&[0x30, 0x85, 1, 1, 1, 1, 1]), Err(Malformed));
        assert!(Reader::new(&[]).any().is_err());
        assert!(Reader::new(&[2, 0]).int(INTEGER).is_err());
        assert!(Reader::new(&[2, 5, 1, 1, 1, 1, 1]).int(INTEGER).is_err());
        assert!(Reader::new(&[4, 0x84, 0xff, 0xff, 0xff, 0xff, 1]).text().is_err());
        assert!(Reader::new(&[0x1f, 1, 1]).any().is_err());
    }

    proptest::proptest! {
        #[test]
        fn random_bytes_never_panic(data in proptest::collection::vec(proptest::num::u8::ANY, 0..64)) {
            let _ = message_len(&data);
            let mut r = Reader::new(&data);
            while !r.is_empty() && r.any().is_ok() {}
            let _ = Reader::new(&data).int(INTEGER);
        }
    }
}
