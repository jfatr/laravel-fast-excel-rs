//! A small DOM for the XML fragments `OpenSpout` expands, and its text rules.

use std::io::BufRead;

use quick_xml::Reader;
use quick_xml::events::{BytesRef, BytesStart, Event};

/// An element with its attributes and children, as `DOMElement` holds it.
#[derive(Debug, Default)]
pub(crate) struct Element {
    pub(crate) name: String,
    pub(crate) local: String,
    attributes: Vec<(String, String)>,
    children: Vec<Node>,
}

#[derive(Debug)]
enum Node {
    Element(Element),
    Text(String),
}

impl Element {
    /// The element's name and attributes, without children.
    pub(crate) fn head(start: &BytesStart<'_>) -> Self {
        let attributes = start
            .attributes()
            .flatten()
            .map(|attribute| {
                let key = String::from_utf8_lossy(attribute.key.as_ref()).into_owned();
                let value = attribute
                    .unescape_value()
                    .map_or_default(std::borrow::Cow::into_owned);
                (key, value)
            })
            .collect();
        Self {
            name: String::from_utf8_lossy(start.name().as_ref()).into_owned(),
            local: String::from_utf8_lossy(start.local_name().as_ref()).into_owned(),
            attributes,
            children: Vec::new(),
        }
    }

    /// The attribute by its qualified name.
    pub(crate) fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// The attribute by its name without a namespace prefix.
    pub(crate) fn attribute_local(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key.rsplit(':').next() == Some(name))
            .map(|(_, value)| value.as_str())
    }

    /// `nodeValue`: the text of every descendant, in document order.
    pub(crate) fn text(&self) -> String {
        let mut text = String::new();
        self.collect_text(&mut text);
        text
    }

    fn collect_text(&self, text: &mut String) {
        for child in &self.children {
            match child {
                Node::Text(part) => text.push_str(part),
                Node::Element(element) => element.collect_text(text),
            }
        }
    }

    /// `getElementsByTagName()`: the descendants with this qualified name, in document order.
    pub(crate) fn descendants(&self, name: &str) -> Vec<&Element> {
        let mut found = Vec::new();
        self.collect_descendants(name, &mut found);
        found
    }

    fn collect_descendants<'e>(&'e self, name: &str, found: &mut Vec<&'e Element>) {
        for child in &self.children {
            if let Node::Element(element) = child {
                if element.name == name {
                    found.push(element);
                }
                element.collect_descendants(name, found);
            }
        }
    }

    /// The child elements, with the parent of each.
    pub(crate) fn elements_with_parent(&self) -> Vec<(&Element, &Element)> {
        let mut found = Vec::new();
        self.collect_with_parent(&mut found);
        found
    }

    fn collect_with_parent<'e>(&'e self, found: &mut Vec<(&'e Element, &'e Element)>) {
        for child in &self.children {
            if let Node::Element(element) = child {
                found.push((element, self));
                element.collect_with_parent(found);
            }
        }
    }
}

/// `XMLReader::expand()`: the element that just started, read with its whole subtree.
pub(crate) fn expand<R: BufRead>(
    reader: &mut Reader<R>,
    start: &BytesStart<'_>,
    buffer: &mut Vec<u8>,
) -> laravel::Result<Element> {
    let mut stack = vec![Element::head(start)];
    loop {
        buffer.clear();
        match reader.read_event_into(buffer).map_err(xml_error)? {
            Event::Start(child) => stack.push(Element::head(&child)),
            Event::Empty(child) => push_child(&mut stack, Node::Element(Element::head(&child))),
            Event::End(_) => {
                let finished = stack.pop().unwrap_or_default();
                if stack.is_empty() {
                    return Ok(finished);
                }
                push_child(&mut stack, Node::Element(finished));
            }
            Event::Text(text) => {
                let content = text.xml_content().map_err(xml_error)?.into_owned();
                push_child(&mut stack, Node::Text(content));
            }
            Event::CData(data) => {
                let content = String::from_utf8_lossy(&data.into_inner()).into_owned();
                push_child(&mut stack, Node::Text(content));
            }
            Event::GeneralRef(reference) => {
                push_child(&mut stack, Node::Text(resolve_reference(&reference)));
            }
            Event::Eof => {
                return Err(laravel::Error::msg("the XML ended inside an element"));
            }
            _ => {}
        }
    }
}

fn push_child(stack: &mut [Element], node: Node) {
    if let Some(parent) = stack.last_mut() {
        parent.children.push(node);
    }
}

/// The text an entity or character reference stands for.
pub(crate) fn resolve_reference(reference: &BytesRef<'_>) -> String {
    if let Ok(Some(character)) = reference.resolve_char_ref() {
        return character.to_string();
    }
    match reference.decode().unwrap_or_default().as_ref() {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        _ => "",
    }
    .to_owned()
}

pub(crate) fn xml_error(error: impl std::fmt::Display) -> laravel::Error {
    laravel::Error::msg(format!("invalid XML: {error}"))
}

/// `OpenSpout`'s XLSX `unescape()`: `_xHHHH_` back to the control character it stands for.
pub(crate) fn unescape(text: &str) -> String {
    if !text.contains("_x") {
        return text.to_owned();
    }
    let bytes = text.as_bytes();
    let mut unescaped = String::with_capacity(text.len());
    let mut position = 0;
    while position < bytes.len() {
        if let Some(character) = control_escape(bytes, position)
            && !(position >= 6 && &bytes[position - 6..position] == b"_x005F")
        {
            unescaped.push(character);
            position += 7;
            continue;
        }
        let character = text[position..].chars().next().unwrap_or_default();
        unescaped.push(character);
        position += character.len_utf8();
    }
    unescape_escape_character(&unescaped)
}

/// The control character `_x00HH_` stands for at this position, when it is one `OpenSpout` escapes.
fn control_escape(bytes: &[u8], position: usize) -> Option<char> {
    let candidate = bytes.get(position..position + 7)?;
    if !candidate.starts_with(b"_x00") || candidate[6] != b'_' {
        return None;
    }
    let hex = std::str::from_utf8(&candidate[4..6]).ok()?;
    if hex.bytes().any(|digit| digit.is_ascii_lowercase()) {
        return None;
    }
    let code = u8::from_str_radix(hex, 16).ok()?;
    matches!(code, 0x00..=0x08 | 0x0B..=0x0C | 0x0E..=0x1F).then(|| char::from(code))
}

/// `_x005F_xHHHH_` back to the literal `_xHHHH_` it escapes.
fn unescape_escape_character(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut unescaped = String::with_capacity(text.len());
    let mut position = 0;
    while position < bytes.len() {
        if bytes[position..].starts_with(b"_x005F_x")
            && bytes.len() >= position + 13
            && bytes[position + 8..position + 12]
                .iter()
                .all(|digit| digit.is_ascii_digit() || (b'A'..=b'F').contains(digit))
            && bytes[position + 12] == b'_'
        {
            unescaped.push_str(&text[position + 6..position + 13]);
            position += 13;
            continue;
        }
        let character = text[position..].chars().next().unwrap_or_default();
        unescaped.push(character);
        position += character.len_utf8();
    }
    unescaped
}
