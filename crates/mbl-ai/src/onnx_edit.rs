//! A small change to an ONNX file, for DirectML: it refuses a `ConvTranspose` in one dimension
//! (`80070057`, seen with 1.15.4) that says `output_padding = [0]`. That is what is meant
//! without the attribute too, so taking it away changes nothing in what the network computes.
//!
//! Only the fields on the way there are read (protobuf's wire format); all else is copied.

const MODEL_GRAPH: u64 = 7;
const GRAPH_NODE: u64 = 1;
const NODE_OP: u64 = 4;
const NODE_ATTRIBUTE: u64 = 5;
const ATTRIBUTE_NAME: u64 = 1;
const ATTRIBUTE_INTS: u64 = 8;

struct Field<'a> {
    number: u64,
    /// The bytes of a text, a list or a message; a number's own bytes otherwise.
    value: &'a [u8],
    /// The whole field, with its key.
    raw: &'a [u8],
}

fn varint(bytes: &[u8]) -> Option<(u64, usize)> {
    let mut value = 0;
    for (i, byte) in bytes.iter().enumerate().take(10) {
        value |= u64::from(byte & 0x7f) << (7 * i);
        if byte & 0x80 == 0 {
            return Some((value, i + 1));
        }
    }
    None
}

fn fields(mut bytes: &[u8]) -> Option<Vec<Field<'_>>> {
    let mut found = Vec::new();
    while !bytes.is_empty() {
        let (key, start) = varint(bytes)?;
        let rest = bytes.get(start..)?;
        let (skip, length) = match key & 7 {
            0 => (0, varint(rest)?.1),
            1 => (0, 8),
            2 => {
                let (length, skip) = varint(rest)?;
                (skip, usize::try_from(length).ok()?)
            }
            5 => (0, 4),
            _ => return None,
        };
        let from = start + skip;
        let to = from.checked_add(length)?;
        found.push(Field { number: key >> 3, value: bytes.get(from..to)?, raw: bytes.get(..to)? });
        bytes = &bytes[to..];
    }
    Some(found)
}

fn put(out: &mut Vec<u8>, number: u64, value: &[u8]) {
    for mut n in [number << 3 | 2, value.len() as u64] {
        while n >= 0x80 {
            out.push(n as u8 | 0x80);
            n >>= 7;
        }
        out.push(n as u8);
    }
    out.extend_from_slice(value);
}

/// Whether an attribute is `output_padding` with only zeros.
fn no_padding(attribute: &[u8]) -> Option<bool> {
    let fields = fields(attribute)?;
    let named = fields.iter().any(|f| f.number == ATTRIBUTE_NAME && f.value == b"output_padding");
    // A zero is one zero byte, in a list and alone.
    let mut numbers = fields.iter().filter(|f| f.number == ATTRIBUTE_INTS).flat_map(|f| f.value);
    Some(named && numbers.all(|byte| *byte == 0))
}

/// The model without `output_padding = 0` on its `ConvTranspose`s; `None` when the bytes are
/// not a model.
pub(crate) fn without_zero_padding(model: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(model.len());
    for part in fields(model)? {
        if part.number != MODEL_GRAPH {
            out.extend_from_slice(part.raw);
            continue;
        }
        let mut graph = Vec::with_capacity(part.value.len());
        for item in fields(part.value)? {
            if item.number != GRAPH_NODE {
                graph.extend_from_slice(item.raw);
                continue;
            }
            let node = fields(item.value)?;
            if !node.iter().any(|f| f.number == NODE_OP && f.value == b"ConvTranspose") {
                graph.extend_from_slice(item.raw);
                continue;
            }
            let mut kept = Vec::with_capacity(item.value.len());
            for field in node {
                if field.number != NODE_ATTRIBUTE || !no_padding(field.value)? {
                    kept.extend_from_slice(field.raw);
                }
            }
            put(&mut graph, GRAPH_NODE, &kept);
        }
        put(&mut out, MODEL_GRAPH, &graph);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(parts: &[(u64, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        for (number, value) in parts {
            put(&mut out, *number, value);
        }
        out
    }

    fn model(op: &[u8], attributes: &[&[u8]]) -> Vec<u8> {
        let mut node: Vec<(u64, &[u8])> = vec![(1, b"in"), (2, b"out"), (NODE_OP, op)];
        node.extend(attributes.iter().map(|a| (NODE_ATTRIBUTE, *a)));
        let graph = message(&[(GRAPH_NODE, &message(&node)), (2, &[b'g'; 300])]);
        // The version, a number, comes first.
        [vec![0x08, 0x0a], message(&[(MODEL_GRAPH, &graph)])].concat()
    }

    #[test]
    fn only_a_padding_of_zero_is_taken_away() {
        let attribute = |name: &[u8], ints: &[u8]| {
            let mut out = message(&[(ATTRIBUTE_NAME, name)]);
            for int in ints {
                out.extend([(ATTRIBUTE_INTS << 3) as u8, *int]);
            }
            out
        };
        let (zero, one) =
            (attribute(b"output_padding", &[0]), attribute(b"output_padding", &[0, 1]));
        let pads = attribute(b"pads", &[0, 0]);
        assert_eq!(
            without_zero_padding(&model(b"ConvTranspose", &[&zero, &pads])),
            Some(model(b"ConvTranspose", &[&pads]))
        );
        for same in [model(b"ConvTranspose", &[&one, &pads]), model(b"Conv", &[&zero])] {
            assert_eq!(without_zero_padding(&same), Some(same));
        }
        assert_eq!(without_zero_padding(b"\x3a\xff\x01short"), None);
    }
}
