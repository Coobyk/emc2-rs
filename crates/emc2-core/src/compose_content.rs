//! Canonical outbound compose markup, matching the Electron client's sanitizer.

pub const COMPOSE_HTML_LIMIT: usize = 256_000;
const NODE_BUDGET: usize = 4_000;
const DEPTH_LIMIT: usize = 48;

#[derive(Clone, Debug, PartialEq, Eq)]
enum ComposeNode {
    Text(String),
    Element {
        tag: String,
        href: Option<String>,
        children: Vec<ComposeNode>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComposeMarkup {
    pub html: String,
    pub body: String,
}

pub fn escape_compose_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn plain_compose_html(text: &str) -> String {
    escape_compose_text(text)
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', "<br>")
}

pub fn compose_link(value: &str) -> Option<String> {
    if value.len() > 2048
        || value
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return None;
    }
    let url = url::Url::parse(value).ok()?;
    if !matches!(url.scheme(), "https" | "http" | "mailto")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    Some(url.to_string())
}

fn decode_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp + 1..];
        let Some(semi) = rest[..rest.len().min(33)].find(';') else {
            out.push('&');
            continue;
        };
        let entity = &rest[..semi];
        let decoded = if let Some(hex) = entity
            .strip_prefix("#x")
            .or_else(|| entity.strip_prefix("#X"))
        {
            u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
        } else if let Some(dec) = entity.strip_prefix('#') {
            dec.parse::<u32>().ok().and_then(char::from_u32)
        } else {
            match entity {
                "amp" | "AMP" => Some('&'),
                "lt" | "LT" => Some('<'),
                "gt" | "GT" => Some('>'),
                "quot" | "QUOT" => Some('"'),
                "apos" => Some('\''),
                "nbsp" | "NBSP" => Some('\u{00a0}'),
                _ => None,
            }
        };
        if let Some(ch) = decoded {
            out.push(ch);
            rest = &rest[semi + 1..];
        } else {
            out.push('&');
        }
    }
    out.push_str(rest);
    out
}

fn attr_value(tag: &str, wanted: &str) -> Option<String> {
    let mut rest = tag;
    while let Some(eq) = rest.find('=') {
        let before = rest[..eq].trim_end();
        let name = before
            .rsplit(|ch: char| ch.is_whitespace())
            .next()
            .unwrap_or(before);
        rest = &rest[eq + 1..];
        let trimmed = rest.trim_start();
        let (value, consumed) = if trimmed.starts_with('"') || trimmed.starts_with('\'') {
            let quote = trimmed.as_bytes()[0] as char;
            let inner = &trimmed[1..];
            let end = inner.find(quote)?;
            (inner[..end].to_string(), end + 2)
        } else {
            let end = trimmed
                .find(|ch: char| ch.is_whitespace())
                .unwrap_or(trimmed.len());
            (trimmed[..end].to_string(), end)
        };
        if name.eq_ignore_ascii_case(wanted) {
            return Some(decode_entities(&value));
        }
        rest = &trimmed[consumed.min(trimmed.len())..];
    }
    None
}

fn allowed_tag(tag: &str) -> bool {
    matches!(
        tag,
        "div" | "p" | "br" | "strong" | "em" | "u" | "a" | "ul" | "ol" | "li" | "blockquote"
    )
}

fn active_tag(tag: &str) -> bool {
    matches!(
        tag,
        "script"
            | "style"
            | "iframe"
            | "object"
            | "embed"
            | "svg"
            | "math"
            | "form"
            | "input"
            | "button"
            | "textarea"
            | "select"
            | "link"
            | "meta"
            | "base"
            | "img"
            | "audio"
            | "video"
            | "source"
            | "template"
            | "head"
    )
}

fn parse_children(
    input: &str,
    pos: &mut usize,
    closing: Option<&str>,
    depth: usize,
    budget: &mut usize,
) -> Result<(Vec<ComposeNode>, bool), String> {
    let mut nodes = Vec::new();
    loop {
        if *pos >= input.len() {
            return Ok((nodes, false));
        }
        let rest = &input[*pos..];
        if let Some(end) = closing
            && rest.len() >= end.len() + 3
            && rest[..2].eq_ignore_ascii_case("</")
            && rest[2..2 + end.len()].eq_ignore_ascii_case(end)
        {
            let after = input[*pos + 2 + end.len()..]
                .find('>')
                .map(|n| *pos + 2 + end.len() + n + 1);
            if let Some(after) = after {
                *pos = after;
                return Ok((nodes, true));
            }
        }
        if rest.starts_with("</") {
            let Some(gt) = rest.find('>') else {
                return Ok((nodes, false));
            };
            *pos += gt + 1;
            continue;
        }
        if !rest.starts_with('<') {
            let len = rest.find('<').unwrap_or(rest.len());
            *budget += 1;
            if *budget > NODE_BUDGET {
                return Err("Formatted message is too complex.".into());
            }
            let text = decode_entities(&rest[..len])
                .replace("\r\n", "\n")
                .replace('\r', "\n");
            if !text.is_empty() {
                nodes.push(ComposeNode::Text(text));
            }
            *pos += len;
            continue;
        }
        if rest.starts_with("<!--") {
            let Some(end) = rest.find("-->") else {
                return Ok((nodes, false));
            };
            *pos += end + 3;
            continue;
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            let Some(end) = rest.find('>') else {
                return Ok((nodes, false));
            };
            *pos += end + 1;
            continue;
        }
        let Some(gt) = rest.find('>') else {
            return Ok((nodes, false));
        };
        let raw_tag = &rest[1..gt];
        *pos += gt + 1;
        *budget += 1;
        if *budget > NODE_BUDGET || depth >= DEPTH_LIMIT {
            return Err("Formatted message is too complex.".into());
        }
        let self_closing = raw_tag.trim_end().ends_with('/');
        let tag_content = raw_tag.trim_end_matches('/').trim();
        let name = tag_content
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if name.is_empty() {
            continue;
        }
        let canonical = match name.as_str() {
            "b" => "strong",
            "i" => "em",
            other => other,
        };
        if active_tag(&name) {
            if !self_closing {
                let _ = parse_children(input, pos, Some(&name), depth + 1, budget)?;
            }
            continue;
        }
        if canonical == "br" {
            nodes.push(ComposeNode::Element {
                tag: "br".into(),
                href: None,
                children: Vec::new(),
            });
            continue;
        }
        let (children, _) = if self_closing {
            (Vec::new(), true)
        } else {
            parse_children(input, pos, Some(&name), depth + 1, budget)?
        };
        if allowed_tag(canonical) {
            let href = if canonical == "a" {
                attr_value(tag_content, "href").and_then(|value| compose_link(&value))
            } else {
                None
            };
            if canonical != "a" || href.is_some() {
                nodes.push(ComposeNode::Element {
                    tag: canonical.into(),
                    href,
                    children,
                });
            } else {
                nodes.extend(children);
            }
        } else {
            nodes.extend(children);
        }
    }
}

fn parse(input: &str) -> Result<Vec<ComposeNode>, String> {
    if input.len() > COMPOSE_HTML_LIMIT {
        return Err("Formatted message is too large.".into());
    }
    let mut pos = 0;
    let mut budget = 0;
    Ok(parse_children(input, &mut pos, None, 0, &mut budget)?.0)
}

fn serialize(nodes: &[ComposeNode], out: &mut String) {
    for node in nodes {
        match node {
            ComposeNode::Text(text) => out.push_str(&plain_compose_html(text)),
            ComposeNode::Element {
                tag,
                href,
                children,
            } if tag == "br" => out.push_str("<br>"),
            ComposeNode::Element {
                tag,
                href,
                children,
            } => {
                out.push('<');
                out.push_str(tag);
                if let Some(href) = href {
                    out.push_str(" href=\"");
                    out.push_str(&escape_compose_text(href));
                    out.push('"');
                }
                out.push('>');
                serialize(children, out);
                out.push_str("</");
                out.push_str(tag);
                out.push('>');
            }
        }
    }
}

fn block_tag(tag: &str) -> bool {
    matches!(tag, "div" | "p" | "li" | "ul" | "ol" | "blockquote")
}

fn append_text(nodes: &[ComposeNode], out: &mut String) {
    for node in nodes {
        match node {
            ComposeNode::Text(text) => out.push_str(text),
            ComposeNode::Element { tag, children, .. } if tag == "ul" || tag == "ol" => {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                let mut ordinal = 0;
                for item in children {
                    match item {
                        ComposeNode::Text(text) if text.trim().is_empty() => {}
                        ComposeNode::Element { tag, children, .. } if tag == "li" => {
                            ordinal += 1;
                            let marker = if node_tag(node) == "ol" {
                                format!("{ordinal}. ")
                            } else {
                                "- ".to_string()
                            };
                            let mut inner = String::new();
                            append_text(children, &mut inner);
                            while inner.ends_with('\n') {
                                inner.pop();
                            }
                            let indent = " ".repeat(marker.chars().count());
                            out.push_str(&marker);
                            out.push_str(&inner.replace('\n', &format!("\n{indent}")));
                            out.push('\n');
                        }
                        other => append_text(std::slice::from_ref(other), out),
                    }
                }
            }
            ComposeNode::Element { tag, children, .. } => {
                if block_tag(tag) && !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                if tag == "br" {
                    out.push('\n');
                } else if tag == "a" {
                    let mut inner = String::new();
                    append_text(children, &mut inner);
                    if let ComposeNode::Element {
                        href: Some(href), ..
                    } = node
                    {
                        if inner == *href {
                            out.push_str(&inner);
                        } else {
                            out.push_str(&format!("{inner} ({href})"));
                        }
                    }
                } else if tag == "blockquote" {
                    let mut inner = String::new();
                    append_text(children, &mut inner);
                    while inner.ends_with('\n') {
                        inner.pop();
                    }
                    for line in inner.split('\n') {
                        out.push_str("> ");
                        out.push_str(line);
                        out.push('\n');
                    }
                } else if block_tag(tag) {
                    append_text(children, out);
                    out.push('\n');
                } else {
                    append_text(children, out);
                }
            }
        }
    }
}

fn node_tag(node: &ComposeNode) -> &str {
    match node {
        ComposeNode::Text(_) => "",
        ComposeNode::Element { tag, .. } => tag,
    }
}

pub fn compose_markup(html: &str) -> Result<ComposeMarkup, String> {
    let nodes = parse(html)?;
    let mut canonical = String::new();
    serialize(&nodes, &mut canonical);
    if canonical.len() > COMPOSE_HTML_LIMIT {
        return Err("Formatted message is too large.".into());
    }
    let canonical_nodes = parse(&canonical)?;
    let mut body = String::new();
    append_text(&canonical_nodes, &mut body);
    if let Some(ComposeNode::Element { tag, .. }) = canonical_nodes.last()
        && block_tag(tag)
        && body.ends_with('\n')
    {
        body.pop();
    }
    if body.len() > 1_000_000 {
        return Err("Formatted message is too large.".into());
    }
    Ok(ComposeMarkup {
        html: canonical,
        body,
    })
}

pub fn valid_compose_markup(html: Option<&str>, body: &str) -> bool {
    let Some(html) = html else { return true };
    compose_markup(html).is_ok_and(|content| content.html == html && content.body == body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonicalizes_allowed_markup_and_derives_plain_body() {
        let content =
            compose_markup("<div>Hello <b>world</b><script>bad()</script></div>").unwrap();
        assert_eq!(content.html, "<div>Hello <strong>world</strong></div>");
        assert_eq!(content.body, "Hello world");
    }

    #[test]
    fn derives_list_quote_and_link_plain_text() {
        let content = compose_markup(
            "<ul><li>One</li><li>Two</li></ul><blockquote>note</blockquote><p><a href=\"https://example.com\">site</a></p>",
        )
        .unwrap();
        assert_eq!(
            content.body,
            "- One\n- Two\n> note\nsite (https://example.com/)"
        );
    }

    #[test]
    fn rejects_active_payloads_and_bad_links() {
        let content =
            compose_markup("<p><a href=\"javascript:alert(1)\">click</a><img src=x/>ok</p>")
                .unwrap();
        assert_eq!(content.html, "<p>clickok</p>");
        assert!(valid_compose_markup(Some(&content.html), &content.body));
    }
}
