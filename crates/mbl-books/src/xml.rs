//! A small element tree over quick-xml, enough for OPF, NCX, nav documents and ComicInfo.
//! Names are local names (namespace prefixes dropped). Entities other than the five XML ones
//! and numeric references are left out; DTDs are never read.

use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

/// At most this many elements are kept, and no deeper than this.
const MAX_NODES: usize = 50_000;
const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone, Default)]
pub struct Node {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    /// Text directly inside this element (children's text not included).
    pub text: String,
    pub children: Vec<Node>,
}

impl Node {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    /// Every descendant (depth first) named `name`.
    pub fn find_all<'a>(&'a self, name: &str, out: &mut Vec<&'a Node>) {
        for child in &self.children {
            if child.name.eq_ignore_ascii_case(name) {
                out.push(child);
            }
            child.find_all(name, out);
        }
    }

    pub fn descendants(&self, name: &str) -> Vec<&Node> {
        let mut out = Vec::new();
        self.find_all(name, &mut out);
        out
    }

    pub fn first(&self, name: &str) -> Option<&Node> {
        if self.name.eq_ignore_ascii_case(name) {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.first(name))
    }

    /// This element's text and all its descendants' text.
    pub fn all_text(&self) -> String {
        let mut out = self.text.clone();
        for child in &self.children {
            out.push_str(&child.all_text());
        }
        out
    }
}

fn local(name: &str) -> String {
    match name.rsplit_once(':') {
        Some((_, l)) => l.to_owned(),
        None => name.to_owned(),
    }
}

fn element(e: &BytesStart<'_>) -> Node {
    let attrs = e
        .attributes()
        .flatten()
        .map(|a| {
            let value = a
                .normalized_value(quick_xml::XmlVersion::default())
                .map(|v| v.into_owned())
                .unwrap_or_else(|_| a.value.clone().into_owned());
            (local(a.key.as_ref()), value)
        })
        .collect();
    Node { name: local(e.name().as_ref()), attrs, ..Node::default() }
}

fn entity(name: &str) -> Option<String> {
    let c = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        n => {
            let code = if let Some(hex) = n.strip_prefix("#x").or_else(|| n.strip_prefix("#X")) {
                u32::from_str_radix(hex, 16).ok()?
            } else {
                n.strip_prefix('#')?.parse().ok()?
            };
            char::from_u32(code)?
        }
    };
    Some(c.to_string())
}

/// Parses `text` into a root node whose children are the document's top elements.
pub fn parse(text: &str) -> Node {
    let mut reader = Reader::from_str(text);
    let mut stack: Vec<Node> = vec![Node::default()];
    let mut count = 0usize;
    while let Ok(event) = reader.read_event() {
        match event {
            Event::Start(e) => {
                count += 1;
                if count > MAX_NODES || stack.len() > MAX_DEPTH {
                    break;
                }
                stack.push(element(&e));
            }
            Event::Empty(e) => {
                count += 1;
                if count > MAX_NODES {
                    break;
                }
                let node = element(&e);
                if let Some(top) = stack.last_mut() {
                    top.children.push(node);
                }
            }
            Event::End(_) => {
                if stack.len() > 1 {
                    let node = stack.pop().unwrap_or_default();
                    if let Some(top) = stack.last_mut() {
                        top.children.push(node);
                    }
                }
            }
            Event::Text(t) => {
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(&t.xml10_content());
                }
            }
            Event::CData(t) => {
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(&t);
                }
            }
            Event::GeneralRef(r) => {
                if let Some(top) = stack.last_mut()
                    && let Some(s) = entity(&r)
                {
                    top.text.push_str(&s);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    // Close anything left open (a cut-off document still gives what it had).
    while stack.len() > 1 {
        let node = stack.pop().unwrap_or_default();
        if let Some(top) = stack.last_mut() {
            top.children.push(node);
        }
    }
    stack.pop().unwrap_or_default()
}

/// `(name, text)` of every element that has no element children, trimmed and non-empty.
pub fn simple_fields(text: &str) -> Vec<(String, String)> {
    fn walk(node: &Node, out: &mut Vec<(String, String)>) {
        for child in &node.children {
            if child.children.is_empty() {
                let text = child.text.trim();
                if !text.is_empty() {
                    out.push((child.name.clone(), text.to_owned()));
                }
            } else {
                walk(child, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(&parse(text), &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elements_attributes_and_entities() {
        let root = parse(
            r#"<?xml version="1.0"?><!DOCTYPE x [<!ENTITY boom "BOOM">]><dc:a xmlns:dc="x" opf:k="v&amp;w"><b>One &amp; two &#233; &boom;</b><c/></dc:a>"#,
        );
        let a = root.first("a").unwrap();
        assert_eq!(a.attr("k"), Some("v&w"));
        assert_eq!(a.first("b").unwrap().text, "One & two é ");
        assert_eq!(a.children.len(), 2);
    }
}
