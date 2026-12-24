//! User names in search filters (RFC 4515) and distinguished names (RFC 4514), and comparing
//! distinguished names.

use super::ber::{self, OCTET_STRING, tlv};

/// Where the person's user name goes in a filter or a DN template.
pub const USERNAME: &str = "{username}";
/// Where the person's distinguished name goes in the group filter.
pub const DN: &str = "{dn}";

/// Escapes a value for a search filter: `*`, `(`, `)`, `\` and NUL as `\xx`, so a user name
/// can never change what the filter means.
pub fn escape_filter(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '*' => out.push_str("\\2a"),
            '(' => out.push_str("\\28"),
            ')' => out.push_str("\\29"),
            '\\' => out.push_str("\\5c"),
            '\0' => out.push_str("\\00"),
            _ => out.push(c),
        }
    }
    out
}

/// Escapes a value for one part of a distinguished name, so a user name can never add parts.
pub fn escape_dn(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let last = value.chars().count().saturating_sub(1);
    for (i, c) in value.chars().enumerate() {
        match c {
            '"' | '+' | ',' | ';' | '<' | '>' | '\\' | '=' => {
                out.push('\\');
                out.push(c);
            }
            '#' if i == 0 => out.push_str("\\#"),
            ' ' if i == 0 || i == last => out.push_str("\\ "),
            c if c.is_ascii_control() => out.push_str(&format!("\\{:02x}", c as u32)),
            _ => out.push(c),
        }
    }
    out
}

/// The parts of a distinguished name from the entry upwards, as `(type, value)` in lower case
/// without escapes; a part with several values (`a=1+b=2`) gives one string. `None` when it
/// is not a distinguished name.
pub fn parse_dn(raw: &str) -> Option<Vec<(String, String)>> {
    let mut parts = Vec::new();
    let mut kind: Option<String> = None;
    // Bytes, since `\C3\A5` is one letter in two escapes.
    let mut value: Vec<u8> = Vec::new();
    // How much of `value` is there because of an escape: such spaces are not trimmed.
    let mut keep = 0;
    let mut chars = raw.trim_start().chars().peekable();
    if chars.peek().is_none() {
        return None;
    }
    loop {
        let c = chars.next();
        match c {
            Some('\\') => {
                let first = chars.next()?;
                if let Some(high) = first.to_digit(16)
                    && let Some(low) = chars.peek().and_then(|c| c.to_digit(16))
                {
                    chars.next();
                    value.push((high * 16 + low) as u8);
                } else {
                    value.extend_from_slice(first.encode_utf8(&mut [0; 4]).as_bytes());
                }
                keep = value.len();
            }
            Some('=') if kind.is_none() => {
                let name = String::from_utf8(std::mem::take(&mut value)).ok()?;
                let name = name.trim().to_lowercase();
                if name.is_empty() {
                    return None;
                }
                kind = Some(name);
                keep = 0;
            }
            Some(',' | ';') | None => {
                while value.len() > keep && value.last() == Some(&b' ') {
                    value.pop();
                }
                let text = String::from_utf8(std::mem::take(&mut value)).ok()?;
                parts.push((kind.take()?, text.to_lowercase()));
                keep = 0;
                if c.is_none() {
                    return Some(parts);
                }
            }
            // Spaces before a type or value do not count.
            Some(' ') if value.is_empty() => {}
            Some(c) => value.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
}

/// Whether one of the person's groups is `wanted`: a full distinguished name, or just the
/// group's own name (`mbl` for `cn=mbl,ou=groups,dc=example,dc=com`). Case does not matter.
pub fn same_group(group: &str, wanted: &str) -> bool {
    if group.trim().to_lowercase() == wanted.trim().to_lowercase() {
        return true;
    }
    let Some(group) = parse_dn(group) else { return false };
    match parse_dn(wanted) {
        Some(wanted) => group == wanted,
        None => group.first().is_some_and(|(_, name)| *name == wanted.trim().to_lowercase()),
    }
}

/// Builds the BER form of a filter such as `(&(objectClass=person)(uid=anna))`.
pub fn filter(raw: &str) -> Result<Vec<u8>, String> {
    let raw = raw.trim();
    let mut parser = Parser { text: raw, at: 0 };
    // `uid=anna` without parentheses is common in examples.
    let out = if raw.starts_with('(') { parser.group(0)? } else { parser.item()? };
    if parser.at != raw.len() {
        return Err(format!("the filter has something after its end: {:?}", &raw[parser.at..]));
    }
    Ok(out)
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
}

const MAX_DEPTH: usize = 20;

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        self.text.get(self.at..).unwrap_or_default()
    }

    fn take(&mut self, c: char) -> bool {
        let found = self.rest().starts_with(c);
        if found {
            self.at += c.len_utf8();
        }
        found
    }

    /// `( … )`
    fn group(&mut self, depth: usize) -> Result<Vec<u8>, String> {
        if depth > MAX_DEPTH {
            return Err("the filter has too many levels".into());
        }
        if !self.take('(') {
            return Err("the filter lacks a ( somewhere".into());
        }
        let out = if self.take('&') {
            tlv(0xa0, &self.list(depth)?)
        } else if self.take('|') {
            tlv(0xa1, &self.list(depth)?)
        } else if self.take('!') {
            tlv(0xa2, &self.group(depth + 1)?)
        } else {
            self.item()?
        };
        if !self.take(')') {
            return Err("the filter lacks a ) somewhere".into());
        }
        Ok(out)
    }

    fn list(&mut self, depth: usize) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        while self.rest().starts_with('(') {
            out.extend(self.group(depth + 1)?);
        }
        if out.is_empty() { Err("the filter has an empty & or |".into()) } else { Ok(out) }
    }

    /// `attribute=value` and its relatives, up to the closing parenthesis.
    fn item(&mut self) -> Result<Vec<u8>, String> {
        let rest = self.rest();
        let end = rest.find(['(', ')']).unwrap_or(rest.len());
        let item = &rest[..end];
        self.at += end;
        let (left, value) =
            item.split_once('=').ok_or_else(|| format!("{item:?} has no = in the filter"))?;
        let (kind, tag) = match left.chars().last() {
            Some('>') => (&left[..left.len() - 1], 0xa5),
            Some('<') => (&left[..left.len() - 1], 0xa6),
            Some('~') => (&left[..left.len() - 1], 0xa8),
            Some(':') => return extensible(&left[..left.len() - 1], value),
            _ => (left, 0xa3),
        };
        let kind = kind.trim();
        if !is_attribute(kind) {
            return Err(format!("{kind:?} is not an attribute name"));
        }
        if tag != 0xa3 || !value.contains('*') {
            let mut pair = ber::text(kind);
            pair.extend(tlv(OCTET_STRING, &unescape(value)?));
            return Ok(tlv(tag, &pair));
        }
        if value == "*" {
            return Ok(tlv(0x87, kind.as_bytes()));
        }
        let pieces: Vec<&str> = value.split('*').collect();
        let last = pieces.len() - 1;
        let mut list = Vec::new();
        for (i, piece) in pieces.iter().enumerate().filter(|(_, p)| !p.is_empty()) {
            let tag = match i {
                0 => 0x80,
                i if i == last => 0x82,
                _ => 0x81,
            };
            list.extend(tlv(tag, &unescape(piece)?));
        }
        if list.is_empty() {
            return Err(format!("{item:?} has only * in the filter"));
        }
        let mut content = ber::text(kind);
        content.extend(tlv(ber::SEQUENCE, &list));
        Ok(tlv(0xa4, &content))
    }
}

/// `attribute:rule:=value`, such as Active Directory's nested groups
/// (`member:1.2.840.113556.1.4.1941:=…`).
fn extensible(left: &str, value: &str) -> Result<Vec<u8>, String> {
    let mut parts = left.split(':');
    let kind = parts.next().unwrap_or_default().trim();
    let (mut dn, mut rule) = (false, "");
    for part in parts {
        if part.eq_ignore_ascii_case("dn") && !dn && rule.is_empty() {
            dn = true;
        } else if rule.is_empty() && is_attribute(part) {
            rule = part;
        } else {
            return Err(format!("{left:?} is not a matching rule"));
        }
    }
    if (kind.is_empty() && rule.is_empty()) || (!kind.is_empty() && !is_attribute(kind)) {
        return Err(format!("{left:?} is not a matching rule"));
    }
    let mut content = Vec::new();
    if !rule.is_empty() {
        content.extend(tlv(0x81, rule.as_bytes()));
    }
    if !kind.is_empty() {
        content.extend(tlv(0x82, kind.as_bytes()));
    }
    content.extend(tlv(0x83, &unescape(value)?));
    if dn {
        content.extend(tlv(0x84, &[0xff]));
    }
    Ok(tlv(0xa9, &content))
}

/// An attribute name or a numeric OID, with options (`cn;lang-sv`).
pub fn is_attribute(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "-.;_".contains(c))
}

/// Undoes `\xx` in a filter value.
fn unescape(value: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(value.len());
    let mut bytes = value.bytes();
    while let Some(b) = bytes.next() {
        if b != b'\\' {
            out.push(b);
            continue;
        }
        let mut digit = || bytes.next().and_then(|b| char::from(b).to_digit(16));
        match (digit(), digit()) {
            (Some(high), Some(low)) => out.push((high * 16 + low) as u8),
            _ => return Err("a \\ in the filter must be followed by two hex digits".into()),
        }
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn eq(kind: &str, value: &str) -> Vec<u8> {
        let mut pair = ber::text(kind);
        pair.extend(ber::text(value));
        tlv(0xa3, &pair)
    }

    #[test]
    fn user_names_cannot_change_a_filter() {
        assert_eq!(escape_filter("anna"), "anna");
        assert_eq!(escape_filter("*"), "\\2a");
        assert_eq!(escape_filter("a)(uid=*"), "a\\29\\28uid=\\2a");
        assert_eq!(escape_filter("a\\b\0"), "a\\5cb\\00");
        assert_eq!(escape_filter("åsa"), "åsa");
        for name in ["*", "a)(uid=*", "x)(|(uid=*)", "a\\b", "å*", "nul\0", "admin)(&"] {
            let made = filter(&format!("(uid={})", escape_filter(name))).unwrap();
            assert_eq!(made, eq("uid", name), "{name}");
        }
    }

    #[test]
    fn user_names_cannot_change_a_dn() {
        assert_eq!(escape_dn("anna"), "anna");
        assert_eq!(escape_dn("anna,ou=admins"), "anna\\,ou\\=admins");
        assert_eq!(escape_dn(" #a "), "\\ #a\\ ");
        assert_eq!(escape_dn("#a"), "\\#a");
        assert_eq!(escape_dn(" "), "\\ ");
        assert_eq!(escape_dn("a\0\n"), "a\\00\\0a");
        for name in
            ["anna,ou=admins", "a+uid=b", " x ", "\"q\"", "a;b<c>", "#1", "\\", "å,ä", "a\0"]
        {
            let dn = format!("uid={},ou=people,dc=example", escape_dn(name));
            let parts = parse_dn(&dn).unwrap();
            assert_eq!(parts.len(), 3, "{dn}");
            assert_eq!(parts[0], ("uid".into(), name.to_lowercase()), "{dn}");
        }
    }

    #[test]
    fn distinguished_names_compare_without_case_spaces_or_escapes() {
        let parts = parse_dn("CN=Film, Folk\\2C Inc ,OU=G\\C3\\A5rd,DC=example");
        assert_eq!(parts, None, "a comma without an escape ends the part");
        assert_eq!(
            parse_dn("CN=Folk\\2C Inc , OU = G\\C3\\A5rd,DC=Example").unwrap(),
            [("cn", "folk, inc"), ("ou", "gård"), ("dc", "example")]
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
        );
        for bad in ["", "  ", "mbl", "cn=a,,dc=b", "=x", "cn=a\\"] {
            assert_eq!(parse_dn(bad), None, "{bad}");
        }
    }

    #[test]
    fn groups_match_by_name_or_full_dn() {
        let group = "cn=MBL,ou=groups,dc=example,dc=com";
        assert!(same_group(group, "mbl"));
        assert!(same_group(group, "CN=mbl, OU=Groups, DC=example, DC=com"));
        assert!(same_group("mbl", "MBL"));
        assert!(!same_group(group, "groups"));
        assert!(!same_group(group, "cn=mbl,ou=other,dc=example,dc=com"));
        assert!(!same_group(group, "cn=mbl"));
        assert!(!same_group("cn=mbl-admins,dc=example", "mbl"));
        assert!(!same_group(group, ""));
    }

    #[test]
    fn filters_become_ber() {
        assert_eq!(filter("(uid=anna)").unwrap(), eq("uid", "anna"));
        assert_eq!(filter(" uid=anna ").unwrap(), eq("uid", "anna"));
        // (&(objectClass=person)(!(uid=a))) by hand, from RFC 4511's definitions.
        let not = tlv(0xa2, &eq("uid", "a"));
        let and = [eq("objectClass", "person"), not].concat();
        assert_eq!(filter("(&(objectClass=person)(!(uid=a)))").unwrap(), tlv(0xa0, &and));
        assert_eq!(filter("(mail=*)").unwrap(), b"\x87\x04mail");
        assert_eq!(
            filter("(cn=a*b*c)").unwrap(),
            b"\xa4\x0f\x04\x02cn\x30\x09\x80\x01a\x81\x01b\x82\x01c"
        );
        assert_eq!(filter("(age>=5)").unwrap(), b"\xa5\x08\x04\x03age\x04\x015");
        assert_eq!(
            filter("(member:1.2.3:=x)").unwrap(),
            b"\xa9\x12\x81\x051.2.3\x82\x06member\x83\x01x"
        );
        assert!(filter("(|(uid=a)(mail=a))").is_ok());
        for bad in ["", "(uid=a", "uid", "(uid=a))", "(&)", "(=a)", "(uid=\\zz)", "(uid=a)(uid=b)"]
        {
            assert!(filter(bad).is_err(), "{bad}");
        }
        let deep = format!("{}(a=b){}", "(!".repeat(500), ")".repeat(500));
        assert!(filter(&deep).is_err());
    }

    proptest::proptest! {
        #[test]
        fn any_name_stays_one_value(name in "\\PC{1,40}") {
            let made = filter(&format!("(uid={})", escape_filter(&name))).unwrap();
            proptest::prop_assert_eq!(made, eq("uid", &name));
            let parts = parse_dn(&format!("uid={},dc=x", escape_dn(&name))).unwrap();
            proptest::prop_assert_eq!(parts.len(), 2);
            proptest::prop_assert_eq!(&parts[0].1, &name.to_lowercase());
        }

        #[test]
        fn odd_filters_and_names_never_panic(raw in "\\PC{0,60}") {
            let _ = filter(&raw);
            let _ = parse_dn(&raw);
        }
    }
}
