//! Just enough XML to read the `project.xml` of a DAWproject file and write it back: elements,
//! attributes and text. Comments, processing instructions and the document type are skipped.

/// An element with what it holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Element {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<Element>,
    pub text: String,
}

impl Element {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// The attribute as a number.
    pub fn number(&self, name: &str) -> Option<f64> {
        self.attr(name)?
            .trim()
            .parse()
            .ok()
            .filter(|value: &f64| value.is_finite())
    }

    pub fn set(&mut self, name: &str, value: &str) {
        match self.attributes.iter_mut().find(|(key, _)| key == name) {
            Some((_, old)) => *old = value.to_string(),
            None => self.attributes.push((name.to_string(), value.to_string())),
        }
    }

    pub fn child(&self, name: &str) -> Option<&Element> {
        self.children.iter().find(|child| child.name == name)
    }

    pub fn child_mut(&mut self, name: &str) -> Option<&mut Element> {
        self.children.iter_mut().find(|child| child.name == name)
    }

    pub fn named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> + 'a {
        self.children.iter().filter(move |child| child.name == name)
    }

    /// This element and everything under it, parents first.
    pub fn walk<'a>(&'a self, visit: &mut impl FnMut(&'a Element)) {
        visit(self);
        for child in &self.children {
            child.walk(visit);
        }
    }

    /// The first element, this one included, that passes the test.
    pub fn find_mut(&mut self, test: &dyn Fn(&Element) -> bool) -> Option<&mut Element> {
        if test(self) {
            return Some(self);
        }
        self.children.iter_mut().find_map(|child| child.find_mut(test))
    }

    /// The whole document, with its declaration.
    pub fn document(&self) -> String {
        let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n");
        self.write(&mut out, 0);
        out
    }

    fn write(&self, out: &mut String, depth: usize) {
        let indent = "  ".repeat(depth);
        out.push_str(&indent);
        out.push('<');
        out.push_str(&self.name);
        for (key, value) in &self.attributes {
            out.push(' ');
            out.push_str(key);
            out.push_str("=\"");
            out.push_str(&escape(value));
            out.push('"');
        }
        if self.children.is_empty() && self.text.is_empty() {
            out.push_str("/>\n");
            return;
        }
        out.push('>');
        out.push_str(&escape(&self.text));
        if !self.children.is_empty() {
            out.push('\n');
            for child in &self.children {
                child.write(out, depth + 1);
            }
            out.push_str(&indent);
        }
        out.push_str("</");
        out.push_str(&self.name);
        out.push_str(">\n");
    }
}

/// Text made safe inside an element or an attribute in double quotes.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            // Kept as written: left bare, a reader would turn them into spaces.
            '\n' => out.push_str("&#10;"),
            '\t' => out.push_str("&#9;"),
            // Other control characters have no place in XML 1.0, escaped or not.
            c if (c as u32) < 0x20 => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest.find(';') else { break };
        let name = &rest[1..end];
        let known = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => name
                .strip_prefix("#x")
                .map(|hex| u32::from_str_radix(hex, 16))
                .or_else(|| name.strip_prefix('#').map(str::parse))
                .and_then(Result::ok)
                .and_then(char::from_u32),
        };
        match known {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Reader<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn error(&self, what: &str) -> String {
        let line = self.text[..self.at].matches('\n').count() + 1;
        format!("line {line}: {what}")
    }

    fn skip_space(&mut self) {
        self.at += self.rest().len() - self.rest().trim_start().len();
    }

    /// Skips to just after `end`.
    fn skip_past(&mut self, end: &str) -> Result<(), String> {
        match self.rest().find(end) {
            Some(found) => {
                self.at += found + end.len();
                Ok(())
            }
            None => Err(self.error("unfinished")),
        }
    }

    /// Skips what is not an element. True if something was skipped.
    fn skip_aside(&mut self) -> Result<bool, String> {
        let rest = self.rest();
        if rest.starts_with("<?") {
            self.skip_past("?>")?;
        } else if rest.starts_with("<!--") {
            self.skip_past("-->")?;
        } else if rest.starts_with("<!") && !rest.starts_with("<![CDATA[") {
            self.skip_past(">")?;
        } else {
            return Ok(false);
        }
        Ok(true)
    }

    fn name(&mut self) -> Result<String, String> {
        let rest = self.rest();
        let length = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '=' | '>' | '/'))
            .unwrap_or(rest.len());
        if length == 0 {
            return Err(self.error("a name is missing"));
        }
        self.at += length;
        Ok(rest[..length].to_string())
    }

    fn element(&mut self, depth: usize) -> Result<Element, String> {
        if depth > 200 {
            return Err(self.error("nested too deep"));
        }
        self.at += 1; // '<'
        let mut element = Element {
            name: self.name()?,
            ..Element::default()
        };
        loop {
            self.skip_space();
            let rest = self.rest();
            if rest.starts_with("/>") {
                self.at += 2;
                return Ok(element);
            }
            if rest.starts_with('>') {
                self.at += 1;
                break;
            }
            let key = self.name()?;
            self.skip_space();
            if !self.rest().starts_with('=') {
                return Err(self.error("an attribute has no value"));
            }
            self.at += 1;
            self.skip_space();
            let quote = self.rest().chars().next().filter(|c| matches!(c, '"' | '\''));
            let Some(quote) = quote else {
                return Err(self.error("an attribute value is not quoted"));
            };
            self.at += 1;
            let length = self.rest().find(quote).ok_or_else(|| self.error("unfinished"))?;
            let value = unescape(&self.rest()[..length]);
            self.at += length + 1;
            element.attributes.push((key, value));
        }
        loop {
            let rest = self.rest();
            if rest.is_empty() {
                return Err(self.error("unfinished"));
            }
            if let Some(after) = rest.strip_prefix("</") {
                if !after.starts_with(element.name.as_str()) {
                    return Err(self.error("an element is closed by another name"));
                }
                self.skip_past(">")?;
                element.text = element.text.trim().to_string();
                return Ok(element);
            }
            if let Some(after) = rest.strip_prefix("<![CDATA[") {
                let length = after.find("]]>").ok_or_else(|| self.error("unfinished"))?;
                element.text.push_str(&after[..length]);
                self.at += 9 + length + 3;
            } else if self.skip_aside()? {
            } else if rest.starts_with('<') {
                element.children.push(self.element(depth + 1)?);
            } else {
                let length = rest.find('<').unwrap_or(rest.len());
                element.text.push_str(&unescape(&rest[..length]));
                self.at += length;
            }
        }
    }
}

/// The root element of a document. An error says the line it happened on.
pub fn parse(text: &str) -> Result<Element, String> {
    let mut reader = Reader {
        text: text.trim_start_matches('\u{feff}'),
        at: 0,
    };
    loop {
        reader.skip_space();
        if !reader.skip_aside()? {
            break;
        }
    }
    if !reader.rest().starts_with('<') {
        return Err(reader.error("no element"));
    }
    reader.element(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_is_read_and_written_back_the_same() {
        let text = "\u{feff}<?xml version=\"1.0\"?>\n<!-- a note -->\n<Project version='1.0'>\n  <Track name=\"Voix &amp; &#233;cho &lt;1&gt;\" id=\"id1\"><Mute value=\"true\"/></Track>\n  <Title>A &quot;song&quot;<![CDATA[ <raw> ]]></Title>\n  <Empty/>\n</Project>\n";
        let root = parse(text).unwrap();
        assert_eq!(root.name, "Project");
        assert_eq!(root.attr("version"), Some("1.0"));
        assert_eq!(root.children.len(), 3);
        assert_eq!(root.children[0].attr("name"), Some("Voix & écho <1>"));
        assert_eq!(
            root.children[0].child("Mute").and_then(|mute| mute.attr("value")),
            Some("true")
        );
        assert_eq!(root.children[1].text, "A \"song\" <raw>");
        assert_eq!(parse(&root.document()).unwrap(), root);
    }

    #[test]
    fn a_broken_document_is_refused_with_its_line() {
        assert!(parse("<a>\n<b>\n</a>").unwrap_err().starts_with("line 3"));
        assert!(parse("<a b=c/>").is_err());
        assert!(parse("<a>").is_err());
        assert!(parse("no xml").is_err());
    }

    #[test]
    fn an_element_is_found_and_changed_in_place() {
        let mut root = parse("<a><b id=\"1\"/><c><b id=\"2\" value=\"x\"/></c></a>").unwrap();
        let found = root.find_mut(&|element| element.attr("id") == Some("2")).unwrap();
        found.set("value", "y");
        found.set("new", "z");
        assert!(root.document().contains("<b id=\"2\" value=\"y\" new=\"z\"/>"));
        assert_eq!(root.child("c").unwrap().children[0].number("id"), Some(2.0));
    }
}
