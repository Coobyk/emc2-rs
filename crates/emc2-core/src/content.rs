use regex::Regex;

use crate::types::{Mail, MailAttachment};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;

pub const MAIL_HTML_LIMIT: usize = 256_000;
pub const MAIL_NODE_LIMIT: usize = 4_000;
pub const MAIL_DEPTH_LIMIT: usize = 96;
pub const PLAIN_QUOTE_DEPTH_LIMIT: usize = 8;
const QUOTE_WRAP_COLUMN: usize = 60;
const QUOTE_ATTRIBUTION_LIMIT: usize = 400;
const PREVIEW_LINE_BUDGET: usize = 2_000;
const PREVIEW_SCAN_LINES: usize = 20_000;

pub fn embedded_image_type(content_type: &str) -> bool {
    matches!(
        content_type.to_ascii_lowercase().as_str(),
        "image/png" | "image/jpeg" | "image/gif" | "image/webp" | "image/bmp" | "image/avif"
    )
}

fn percent_decode_cid(value: &str) -> Option<String> {
    let input = value.as_bytes();
    let mut output = Vec::with_capacity(input.len());
    let mut index = 0;
    while index < input.len() {
        if input[index] == b'%' {
            if index + 2 >= input.len() {
                return None;
            }
            let hex = std::str::from_utf8(&input[index + 1..index + 3]).ok()?;
            output.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            output.push(input[index]);
            index += 1;
        }
    }
    String::from_utf8(output).ok()
}

/// Resolve a CID image exactly as the Electron reader does: one unambiguous
/// matching attachment, an embedded image MIME type, and bytes marked as
/// available. Ambiguous or unavailable inline parts never fall back to a guess.
pub fn embedded_attachment<'a>(
    source: &str,
    attachments: &'a [MailAttachment],
) -> Option<&'a MailAttachment> {
    let cid = source
        .get(4..)
        .filter(|_| source[..4].eq_ignore_ascii_case("cid:"))?;
    let decoded = percent_decode_cid(cid)?;
    let mut matches = attachments.iter().filter(|attachment| {
        attachment
            .content_id
            .as_ref()
            .and_then(|value| value.as_deref())
            == Some(decoded.as_str())
    });
    let attachment = matches.next()?;
    if matches.next().is_some()
        || attachment.unavailable == Some(true)
        || !embedded_image_type(&attachment.content_type)
    {
        return None;
    }
    Some(attachment)
}

/// Collect the text the formatted-mail renderer will actually lay out. The
/// original formatter uses this readable-text test, together with supported
/// images, to decide whether HTML can replace the plain-text fallback.
pub fn content_parts(nodes: &[MailContentNode]) -> Vec<String> {
    let mut parts = Vec::new();
    fn visit(node: &MailContentNode, parts: &mut Vec<String>) {
        match node {
            MailContentNode::Text(text) => parts.push(text.clone()),
            MailContentNode::Element { tag, children, .. } => {
                for child in children {
                    visit(child, parts);
                }
                if matches!(
                    tag.as_str(),
                    "p" | "div"
                        | "tr"
                        | "table"
                        | "ul"
                        | "ol"
                        | "blockquote"
                        | "pre"
                        | "h1"
                        | "h2"
                        | "h3"
                        | "h4"
                        | "h5"
                        | "h6"
                ) {
                    parts.push("\n".to_string());
                }
            }
        }
    }
    for node in nodes {
        visit(node, &mut parts);
    }
    parts
}

fn normalized_spaces(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether the sanitized tree has at least one image the reader can present:
/// an explicit HTTP(S) source or an unambiguous embedded CID image.
pub fn has_supported_image(nodes: &[MailContentNode], attachments: &[MailAttachment]) -> bool {
    fn visit(node: &MailContentNode, attachments: &[MailAttachment], found: &mut bool) {
        if *found {
            return;
        }
        if let MailContentNode::Element {
            tag,
            attributes,
            children,
        } = node
        {
            if tag == "img"
                && let Some(source) = attributes.get("src")
            {
                let source = source.trim();
                if source.starts_with("https://")
                    || source.starts_with("http://")
                    || embedded_attachment(source, attachments).is_some()
                {
                    *found = true;
                    return;
                }
            }
            for child in children {
                visit(child, attachments, found);
            }
        }
    }
    let mut found = false;
    for node in nodes {
        visit(node, attachments, &mut found);
    }
    found
}

/// Formatted content is meaningful when it has readable text or a supported
/// image. Otherwise the reader uses the same plain-text fallback as the
/// Electron implementation instead of presenting a blank or separator-only
/// formatted surface.
pub fn is_formatted_content(nodes: &[MailContentNode], attachments: &[MailAttachment]) -> bool {
    let text = normalized_spaces(&content_parts(nodes).concat());
    !text.is_empty() || has_supported_image(nodes, attachments)
}

pub fn renders_formatted(html: &str, attachments: &[MailAttachment]) -> bool {
    parse_mail_content(html, false).is_some_and(|nodes| is_formatted_content(&nodes, attachments))
}

fn reference_keys(mail: &Mail) -> Vec<String> {
    let mut keys = Vec::new();
    if let Some(value) = &mail.message_id
        && !value.is_empty()
    {
        keys.push(value.clone());
    }
    if let Some(value) = &mail.in_reply_to
        && !value.is_empty()
    {
        keys.push(value.clone());
    }
    if let Some(values) = &mail.references {
        for value in values {
            if !value.is_empty() {
                keys.push(value.clone());
            }
        }
    }
    keys.sort();
    keys.dedup();
    keys
}

/// Return local conversation members using the same provider-independent
/// identity rule as the original service: thread ids and Message-ID
/// references are distinct token spaces, membership is breadth-first, and
/// messages never cross account boundaries.
pub fn conversation_members<'a>(source: &Mail, candidates: &'a [Mail]) -> Vec<&'a Mail> {
    use std::collections::{BTreeMap, BTreeSet, VecDeque};

    let candidates: Vec<&Mail> = candidates
        .iter()
        .filter(|mail| mail.account_id == source.account_id)
        .collect();
    let mut threads: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut references: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, mail) in candidates.iter().enumerate() {
        if let Some(thread) = &mail.thread_id
            && !thread.is_empty()
        {
            threads.entry(thread.clone()).or_default().push(index);
        }
        for key in reference_keys(mail) {
            references.entry(key).or_default().push(index);
        }
    }

    let mut selected = BTreeSet::new();
    let mut queue = VecDeque::new();
    if let Some(index) = candidates.iter().position(|mail| mail.id == source.id) {
        selected.insert(index);
        queue.push_back(index);
    }
    while let Some(index) = queue.pop_front() {
        let mail = candidates[index];
        if let Some(thread) = &mail.thread_id
            && !thread.is_empty()
            && let Some(matches) = threads.remove(thread)
        {
            for related in matches {
                if selected.insert(related) {
                    queue.push_back(related);
                }
            }
        }
        for key in reference_keys(mail) {
            if let Some(matches) = references.remove(&key) {
                for related in matches {
                    if selected.insert(related) {
                        queue.push_back(related);
                    }
                }
            }
        }
    }
    let mut output: Vec<&Mail> = selected
        .into_iter()
        .map(|index| candidates[index])
        .collect();
    output.sort_by(|a, b| a.date.cmp(&b.date).then_with(|| a.id.cmp(&b.id)));
    output
}
/// Explain local thread evidence gaps without inventing completeness. These
/// are the same missing-reference facts exposed by the original conversation
/// endpoint; provider expansion and sent-coverage caveats remain integration
/// responsibilities outside the reader surface.
pub fn conversation_gaps(members: &[&Mail]) -> Vec<String> {
    use std::collections::BTreeSet;
    let observed: BTreeSet<&str> = members
        .iter()
        .filter_map(|mail| mail.message_id.as_deref())
        .filter(|value| !value.is_empty())
        .collect();
    let mut missing = BTreeSet::new();
    for mail in members {
        if let Some(value) = &mail.in_reply_to
            && !value.is_empty()
            && !observed.contains(value.as_str())
        {
            missing.insert(value.clone());
        }
        if let Some(values) = &mail.references {
            for value in values {
                if !value.is_empty() && !observed.contains(value.as_str()) {
                    missing.insert(value.clone());
                }
            }
        }
    }
    missing
        .into_iter()
        .map(|value| format!("Referenced message unavailable: {value}"))
        .collect()
}

pub fn bounded_mail_html(value: Option<&str>) -> Option<&str> {
    value.filter(|html| html.len() <= MAIL_HTML_LIMIT && !html.trim().is_empty())
}

/// Plain-text conversion leaves image sources as `[url]`; previews drop them.
pub fn preview_text(text: &str) -> String {
    let bounded: String = text.chars().take(8_192).collect();
    let mut result = String::new();
    let mut at = 0usize;
    let bytes = bounded.as_bytes();
    while at < bounded.len() {
        let Some(open) = bounded[at..].find('[').map(|pos| at + pos) else {
            result.push_str(&bounded[at..]);
            break;
        };
        let prefix_end = bounded.len().min(open + 7);
        let prefix = bounded[open + 1..prefix_end].to_lowercase();
        let marker = if prefix.starts_with("https:") {
            7
        } else if prefix.starts_with("http:") {
            6
        } else if prefix.starts_with("cid:") {
            5
        } else {
            0
        };
        if marker == 0 {
            result.push_str(&bounded[at..open + 1]);
            at = open + 1;
            continue;
        }
        let mut close = open + marker;
        while close < bounded.len() && bytes[close] != b']' && !bytes[close].is_ascii_whitespace() {
            close += 1;
        }
        if close >= bounded.len() || bytes[close] == b']' {
            result.push_str(&bounded[at..open]);
            result.push(' ');
            at = close + 1;
        } else {
            result.push_str(&bounded[at..open + 1]);
            at = open + 1;
        }
    }
    result.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PlainTextBlock {
    #[serde(rename = "text")]
    Text {
        text: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        attribution: Option<bool>,
    },
    #[serde(rename = "quote")]
    Quote { blocks: Vec<PlainTextBlock> },
}

impl PlainTextBlock {
    fn text(text: String) -> Self {
        Self::Text {
            text,
            attribution: None,
        }
    }
    fn attribution(text: String) -> Self {
        Self::Text {
            text,
            attribution: Some(true),
        }
    }
    fn quote(blocks: Vec<PlainTextBlock>) -> Self {
        Self::Quote { blocks }
    }
}

#[derive(Debug, Clone)]
struct PlainLine {
    depth: usize,
    effective: usize,
    text: String,
    blank: bool,
}

fn reflow(lines: &[String], depth: usize) -> String {
    if depth == 0 {
        return lines.join("\n");
    }
    static LIST_MARKER: OnceLock<Regex> = OnceLock::new();
    let list_marker = LIST_MARKER.get_or_init(|| Regex::new(r"^(?:[-*•+]|\d{1,3}[.)])\s").unwrap());
    let mut parts = vec![lines.first().cloned().unwrap_or_default()];
    let mut joined_long = false;
    for i in 1..lines.len() {
        let previous = &lines[i - 1];
        let next = &lines[i];
        let join = !list_marker.is_match(next.trim_start())
            && (previous.ends_with(' ')
                || previous.trim_end().chars().count() >= QUOTE_WRAP_COLUMN
                || (joined_long
                    && previous.trim_end().chars().count() < QUOTE_WRAP_COLUMN
                    && next.chars().count() >= QUOTE_WRAP_COLUMN));
        if join {
            let last = parts.last_mut().expect("one part always exists");
            *last = last.trim_end().to_string();
            parts.push(format!(" {}", next.trim_start()));
        } else {
            parts.push(format!("\n{next}"));
        }
        joined_long = join && previous.trim_end().chars().count() >= QUOTE_WRAP_COLUMN;
    }
    parts.join("")
}

fn build_plain_blocks(
    lines: &[PlainLine],
    next_non_blank: &[isize],
    start: usize,
    end: usize,
    depth: usize,
) -> Vec<PlainTextBlock> {
    let mut blocks = Vec::new();
    let mut paragraph: Vec<String> = Vec::new();
    fn flush(blocks: &mut Vec<PlainTextBlock>, paragraph: &mut Vec<String>, depth: usize) {
        if !paragraph.is_empty() {
            blocks.push(PlainTextBlock::text(reflow(paragraph, depth)));
            paragraph.clear();
        }
    }
    let next_content = |index: usize| -> Option<&PlainLine> {
        if index < lines.len() {
            let found = next_non_blank[index];
            if found >= 0 && (found as usize) < end {
                return lines.get(found as usize);
            }
        }
        None
    };
    let mut i = start;
    while i < end {
        let line = &lines[i];
        if line.effective > depth {
            flush(&mut blocks, &mut paragraph, depth);
            let mut stop = i;
            while stop < end && lines[stop].effective > depth {
                stop += 1
            }
            let inner = build_plain_blocks(lines, next_non_blank, i, stop, depth + 1);
            if !inner.is_empty() {
                blocks.push(PlainTextBlock::quote(inner));
            }
            i = stop;
            continue;
        }
        if line.blank {
            flush(&mut blocks, &mut paragraph, depth);
            i += 1;
            continue;
        }
        let trimmed = line.text.trim();
        let following = next_content(i + 1);
        static WROTE: OnceLock<Regex> = OnceLock::new();
        let wrote = WROTE.get_or_init(|| Regex::new(r"(?i)\bwrote:$").unwrap());
        if trimmed.chars().count() <= QUOTE_ATTRIBUTION_LIMIT
            && wrote.is_match(trimmed)
            && following.is_some_and(|line| line.effective > depth)
        {
            let lead = paragraph.last().cloned();
            let attribution = if !trimmed.starts_with("On ")
                && lead
                    .as_deref()
                    .is_some_and(|lead| lead.trim().starts_with("On "))
            {
                let lead = lead.unwrap_or_default();
                let lead_trim = lead.trim();
                format!(
                    "{}{}{}",
                    lead_trim,
                    if lead_trim.ends_with('<') { "" } else { " " },
                    trimmed
                )
            } else {
                trimmed.to_string()
            };
            if attribution != trimmed {
                paragraph.pop();
            }
            flush(&mut blocks, &mut paragraph, depth);
            blocks.push(PlainTextBlock::attribution(attribution));
            i += 1;
            continue;
        }
        paragraph.push(line.text.clone());
        i += 1;
    }
    flush(&mut blocks, &mut paragraph, depth);
    blocks
}

/// Split a plain-text body into reply text and nested `>` quotes in one pass.
pub fn parse_plain_text_quotes(text: &str) -> (Vec<PlainTextBlock>, Vec<PlainTextBlock>) {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines: Vec<PlainLine> = normalized
        .split('\n')
        .map(|raw| {
            let bytes = raw.as_bytes();
            let mut depth = 0usize;
            let mut at = 0usize;
            loop {
                let mut scan = at;
                while scan < bytes.len() && (bytes[scan] == b' ' || bytes[scan] == b'\t') {
                    scan += 1
                }
                if scan < bytes.len() && bytes[scan] == b'>' {
                    depth += 1;
                    at = scan + 1;
                } else {
                    break;
                }
            }
            let mut content = &raw[at..];
            if at > 0 && content.starts_with(' ') {
                content = &content[1..]
            }
            PlainLine {
                depth: depth.min(PLAIN_QUOTE_DEPTH_LIMIT),
                effective: 0,
                text: content.to_string(),
                blank: content.trim().is_empty(),
            }
        })
        .collect();

    let mut previous_depth = vec![None::<usize>; lines.len()];
    let mut next_non_blank = vec![-1isize; lines.len()];
    let mut seen = None;
    for (index, line) in lines.iter().enumerate() {
        previous_depth[index] = seen;
        if !line.blank {
            seen = Some(line.depth)
        }
    }
    let mut next = -1isize;
    for index in (0..lines.len()).rev() {
        if !lines[index].blank {
            next = index as isize
        }
        next_non_blank[index] = next;
    }
    for index in 0..lines.len() {
        if !lines[index].blank {
            lines[index].effective = lines[index].depth;
            continue;
        }
        let previous = previous_depth[index];
        let following = if next_non_blank[index] >= 0 {
            Some(lines[next_non_blank[index] as usize].depth)
        } else {
            None
        };
        lines[index].effective = lines[index].depth.max(
            previous
                .unwrap_or(lines[index].depth)
                .min(following.unwrap_or(lines[index].depth)),
        );
    }

    let mut blocks = build_plain_blocks(&lines, &next_non_blank, 0, lines.len(), 0);
    let mut history = Vec::new();
    if matches!(blocks.last(), Some(PlainTextBlock::Quote { .. })) {
        if let Some(last) = blocks.pop() {
            history.insert(0, last)
        }
        if matches!(
            blocks.last(),
            Some(PlainTextBlock::Text {
                attribution: Some(true),
                ..
            })
        ) && let Some(attribution) = blocks.pop()
        {
            history.insert(0, attribution)
        }
        if blocks.is_empty() {
            blocks.append(&mut history);
        }
    }
    (blocks, history)
}

fn valediction_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^(?:cheers|thanks|thank you|many thanks|best|best regards|kind regards|warm regards|regards|all the best|sincerely|take care)[,.!]*$").unwrap())
}

/// Display-time preview: reply text without signatures or trailing quoted history.
pub fn reply_preview(body: &str, preview: &str) -> String {
    if !body.trim().is_empty() {
        fn line_at(body: &str, pos: usize) -> (String, isize) {
            let nl = body[pos..].find('\n').map(|at| pos + at);
            let end = nl.unwrap_or(body.len());
            let raw = body[pos..end].trim_end_matches('\r').to_string();
            (raw, nl.map_or(-1, |at| at as isize + 1))
        }
        fn next_is_quoted(body: &str, from: isize, spent: usize) -> bool {
            let mut pos = from;
            let mut look = spent;
            while look < PREVIEW_SCAN_LINES && pos >= 0 && (pos as usize) < body.len() {
                let (raw, next) = line_at(body, pos as usize);
                pos = next;
                look += 1;
                if raw.trim().is_empty() {
                    continue;
                }
                return raw.trim_start_matches([' ', '\t']).starts_with('>');
            }
            false
        }
        let mut lines: Vec<String> = Vec::new();
        let mut collected = 0usize;
        let mut pos = 0isize;
        let mut adjacent = false;
        let mut scanned = 0usize;
        while pos >= 0
            && (pos as usize) < body.len()
            && scanned < PREVIEW_SCAN_LINES
            && collected <= PREVIEW_LINE_BUDGET
        {
            let (raw, next) = line_at(body, pos as usize);
            pos = next;
            scanned += 1;
            let trimmed = raw.trim();
            if trimmed.is_empty() || raw.trim_start_matches([' ', '\t']).starts_with('>') {
                adjacent = false;
                continue;
            }
            static WROTE: OnceLock<Regex> = OnceLock::new();
            let wrote = WROTE.get_or_init(|| Regex::new(r"(?i)\bwrote:$").unwrap());
            if trimmed.chars().count() <= QUOTE_ATTRIBUTION_LIMIT
                && wrote.is_match(trimmed)
                && next_is_quoted(body, pos, scanned + 1)
            {
                if adjacent
                    && !trimmed.starts_with("On ")
                    && lines
                        .last()
                        .is_some_and(|line| line.trim().starts_with("On "))
                {
                    lines.pop();
                }
                adjacent = false;
                continue;
            }
            collected += raw.chars().count();
            lines.push(raw);
            adjacent = true;
        }
        let mut kept = Vec::new();
        for line in lines {
            if line == "--" || line == "-- " || line.starts_with("Sent from my ") {
                break;
            }
            kept.push(line);
        }
        for i in 0..kept.len() {
            if !valediction_re().is_match(kept[i].trim()) {
                continue;
            }
            let rest: Vec<&String> = kept
                .iter()
                .skip(i + 1)
                .filter(|line| !line.trim().is_empty())
                .collect();
            if rest.len() <= 4
                && rest
                    .iter()
                    .all(|line| line.chars().count() <= QUOTE_WRAP_COLUMN)
                && rest
                    .iter()
                    .all(|line| !line.trim().ends_with(['.', '?', '!', ':']))
                && kept[..i].iter().any(|line| !line.trim().is_empty())
            {
                kept.truncate(i);
                break;
            }
        }
        let result: String = preview_text(&kept.join("\n")).chars().take(220).collect();
        if !result.trim().is_empty() {
            return result;
        }
    }
    let mut flat = preview_text(preview);
    let mut cut: Option<usize> = None;
    let mut scan = 0usize;
    while let Some(on) = flat
        .get(scan..)
        .and_then(|tail| tail.find("On "))
        .map(|at| scan + at)
    {
        if let Some(wrote) = flat
            .get(on + 3..)
            .and_then(|tail| tail.find("wrote:"))
            .map(|at| on + 3 + at)
            && wrote >= on + 3
            && wrote - on <= 300
        {
            cut = Some(on);
            break;
        }
        scan = on + 3;
    }
    for marker in [" > ", " -- "] {
        if let Some(at) = flat.find(marker)
            && cut.is_none_or(|cut| at < cut)
        {
            cut = Some(if marker == " -- " { at + 1 } else { at });
        }
    }
    if let Some(cut) = cut {
        flat.truncate(cut)
    }
    static VALEDICTION_TAIL: OnceLock<Regex> = OnceLock::new();
    let valediction = VALEDICTION_TAIL.get_or_init(|| {
        Regex::new(
            r"(?i)(?:best regards,|kind regards,|cheers,|thanks,|best,|regards,)([\s\S]{0,60})$",
        )
        .unwrap()
    });
    if let Some(found) = valediction.captures(&flat) {
        let tail = found.get(1).map(|m| m.as_str()).unwrap_or("");
        let whole = found.get(0).expect("capture zero exists");
        if !tail.trim_end().ends_with(['.', '?', '!', ':'])
            && !flat[..whole.start()].trim().is_empty()
        {
            flat.truncate(whole.start());
        }
    }
    let result = flat.trim().to_string();
    if result.is_empty() {
        preview_text(preview)
    } else {
        result
    }
}

/// Collapse sender padding made from invisible characters, while preserving
/// single shaping characters and emoji joiner sequences.
pub fn collapse_invisible_padding(text: &str) -> String {
    static PADDING: OnceLock<Regex> = OnceLock::new();
    let padding = PADDING.get_or_init(|| Regex::new("(?:[\u{034F}\u{200B}\u{200C}\u{2060}\u{FEFF}\u{00AD}]+[\\s\u{00A0}\u{2002}-\u{200A}\u{202F}]*){3,}").unwrap());
    padding.replace_all(text, " ").into_owned()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum MailContentNode {
    Text(String),
    Element {
        tag: String,
        attributes: BTreeMap<String, String>,
        children: Vec<MailContentNode>,
    },
}

fn allowed_tag(tag: &str) -> bool {
    matches!(
        tag,
        "div"
            | "span"
            | "p"
            | "br"
            | "hr"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "strong"
            | "b"
            | "em"
            | "i"
            | "u"
            | "s"
            | "del"
            | "center"
            | "blockquote"
            | "pre"
            | "code"
            | "ul"
            | "ol"
            | "li"
            | "table"
            | "thead"
            | "tbody"
            | "tfoot"
            | "tr"
            | "td"
            | "th"
            | "caption"
            | "colgroup"
            | "col"
            | "a"
            | "img"
            | "font"
    )
}

fn dropped_tag(tag: &str) -> bool {
    matches!(
        tag,
        "head"
            | "script"
            | "style"
            | "title"
            | "iframe"
            | "frame"
            | "frameset"
            | "object"
            | "embed"
            | "svg"
            | "math"
            | "form"
            | "input"
            | "button"
            | "select"
            | "option"
            | "textarea"
            | "template"
            | "noscript"
            | "audio"
            | "video"
            | "source"
            | "link"
            | "meta"
            | "base"
    )
}

fn allowed_attribute(name: &str) -> bool {
    matches!(
        name,
        "style"
            | "href"
            | "src"
            | "alt"
            | "width"
            | "height"
            | "align"
            | "valign"
            | "bgcolor"
            | "color"
            | "size"
            | "colspan"
            | "rowspan"
            | "cellpadding"
            | "cellspacing"
            | "border"
            | "start"
    )
}

fn void_tag(tag: &str) -> bool {
    matches!(
        tag,
        "area"
            | "base"
            | "basefont"
            | "br"
            | "col"
            | "command"
            | "embed"
            | "frame"
            | "hr"
            | "img"
            | "input"
            | "isindex"
            | "keygen"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

fn decode_entity(entity: &str) -> Option<String> {
    if let Some(hex) = entity
        .strip_prefix("#x")
        .or_else(|| entity.strip_prefix("#X"))
    {
        let value = u32::from_str_radix(hex, 16).ok()?;
        return char::from_u32(value).map(|ch| ch.to_string());
    }
    if let Some(decimal) = entity.strip_prefix('#') {
        let value = decimal.parse::<u32>().ok()?;
        return char::from_u32(value).map(|ch| ch.to_string());
    }
    Some(
        match entity {
            "amp" => "&",
            "lt" => "<",
            "gt" => ">",
            "quot" => "\"",
            "apos" => "'",
            "nbsp" => "\u{00a0}",
            "copy" => "©",
            "reg" => "®",
            "trade" => "™",
            "hellip" => "…",
            "mdash" => "—",
            "ndash" => "–",
            "lsquo" => "‘",
            "rsquo" => "’",
            "ldquo" => "“",
            "rdquo" => "”",
            "times" => "×",
            "divide" => "÷",
            "plusmn" => "±",
            "euro" => "€",
            "pound" => "£",
            "yen" => "¥",
            "cent" => "¢",
            "sect" => "§",
            "para" => "¶",
            "middot" => "·",
            "bull" => "•",
            "dagger" => "†",
            "Dagger" => "‡",
            "permil" => "‰",
            "prime" => "′",
            "Prime" => "″",
            "larr" => "←",
            "uarr" => "↑",
            "rarr" => "→",
            "darr" => "↓",
            "harr" => "↔",
            "minus" => "−",
            "lowast" => "∗",
            "radic" => "√",
            "infin" => "∞",
            "cap" => "∩",
            "cup" => "∪",
            "ne" => "≠",
            "equiv" => "≡",
            "le" => "≤",
            "ge" => "≥",
            "sum" => "∑",
            "prod" => "∏",
            "sub" => "⊂",
            "sup" => "⊃",
            "part" => "∂",
            "int" => "∫",
            "there4" => "∴",
            "perp" => "⊥",
            "dot" => "․",
            "zwnj" => "\u{200c}",
            "zwj" => "\u{200d}",
            "lrm" => "\u{200e}",
            "rlm" => "\u{200f}",
            "shy" => "\u{ad}",
            "ensp" => " ",
            "emsp" => " ",
            "thinsp" => " ",
            _ => return None,
        }
        .to_string(),
    )
}

pub fn decode_html_entities(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut at = 0usize;
    while let Some(pos) = text[at..].find('&').map(|found| at + found) {
        output.push_str(&text[at..pos]);
        let tail = &text[pos + 1..];
        let mut end = None;
        for (offset, ch) in tail.char_indices().take(34) {
            if ch == ';' {
                end = Some(offset);
                break;
            }
            if ch.is_whitespace() || ch == '&' || ch == '<' {
                break;
            }
        }
        if let Some(end) = end {
            let entity = &tail[..end];
            if let Some(decoded) = decode_entity(entity) {
                output.push_str(&decoded);
                at = pos + 1 + end + 1;
                continue;
            }
        }
        output.push('&');
        at = pos + 1;
    }
    output.push_str(text.get(at..).unwrap_or(""));
    output
}

#[derive(Debug)]
enum ChildRef {
    Text(String),
    Element(usize),
}

#[derive(Debug)]
struct ElementBuilder {
    source_tag: String,
    tag: String,
    attributes: BTreeMap<String, String>,
    children: Vec<ChildRef>,
    dropped: bool,
}

fn push_text(children: &mut Vec<ChildRef>, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(ChildRef::Text(last)) = children.last_mut() {
        last.push_str(text);
    } else {
        children.push(ChildRef::Text(text.to_string()));
    }
}

fn open_implies_close(open: &str, current: &str) -> bool {
    let form = matches!(
        current,
        "input" | "option" | "optgroup" | "select" | "button" | "datalist" | "textarea"
    );
    let paragraph = current == "p";
    let heading_or_paragraph = matches!(current, "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p");
    match open {
        "tr" => matches!(current, "tr" | "th" | "td"),
        "th" => current == "th",
        "td" => matches!(current, "thead" | "th" | "td"),
        "body" => matches!(current, "head" | "link" | "script"),
        "a" => current == "a",
        "li" => current == "li",
        "p" => paragraph,
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => heading_or_paragraph,
        "select" | "input" | "output" | "button" | "datalist" | "textarea" => form,
        "option" => current == "option",
        "optgroup" => matches!(current, "optgroup" | "option"),
        "dd" | "dt" => matches!(current, "dd" | "dt"),
        "address" | "article" | "aside" | "blockquote" | "details" | "div" | "dl" | "fieldset"
        | "figcaption" | "figure" | "footer" | "form" | "header" | "hr" | "main" | "nav" | "ol"
        | "pre" | "section" | "table" | "ul" => paragraph,
        "rt" | "rp" => matches!(current, "rt" | "rp"),
        "tbody" | "tfoot" => matches!(current, "thead" | "tbody"),
        _ => false,
    }
}

fn find_special_close(html: &str, tag: &str) -> Option<usize> {
    let lower = html.to_ascii_lowercase();
    let needle = format!("</{tag}");
    let mut at = 0usize;
    while let Some(found) = lower[at..].find(&needle).map(|pos| at + pos) {
        let after = found + needle.len();
        if after >= lower.len()
            || lower.as_bytes()[after].is_ascii_whitespace()
            || matches!(lower.as_bytes()[after], b'/' | b'>')
        {
            return Some(found);
        }
        at = found + 1;
    }
    None
}

fn find_tag_end(html: &str, start: usize) -> Option<usize> {
    let bytes = html.as_bytes();
    let mut quote = None::<u8>;
    let mut at = start;
    while at < bytes.len() {
        let byte = bytes[at];
        if let Some(active) = quote {
            if byte == active {
                quote = None;
            }
        } else if byte == b'"' || byte == b'\'' {
            quote = Some(byte);
        } else if byte == b'>' {
            return Some(at);
        }
        at += 1;
    }
    None
}

fn parse_tag(input: &str) -> Option<(String, BTreeMap<String, String>, bool)> {
    let bytes = input.as_bytes();
    let mut at = 0usize;
    while at < bytes.len() && bytes[at].is_ascii_whitespace() {
        at += 1;
    }
    if at >= bytes.len() || !bytes[at].is_ascii_alphabetic() {
        return None;
    }
    let start = at;
    while at < bytes.len() && !bytes[at].is_ascii_whitespace() && bytes[at] != b'/' {
        at += 1;
    }
    let tag = input[start..at].to_ascii_lowercase();
    let mut attributes = BTreeMap::new();
    let mut self_closing = false;

    while at < bytes.len() {
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        if at >= bytes.len() {
            break;
        }
        if bytes[at] == b'/' {
            at += 1;
            let slash_at = at;
            while at < bytes.len() && bytes[at].is_ascii_whitespace() {
                at += 1;
            }
            if at >= bytes.len() {
                self_closing = true;
                break;
            }
            // In HTML a slash followed by more input is ignored as syntax and
            // attribute parsing resumes at the next attribute name.
            at = slash_at;
            continue;
        }

        let name_start = at;
        while at < bytes.len()
            && bytes[at] != b'='
            && bytes[at] != b'/'
            && !bytes[at].is_ascii_whitespace()
        {
            at += 1;
        }
        if name_start == at {
            at += 1;
            continue;
        }
        let name = input[name_start..at].to_ascii_lowercase();
        let mut value = String::new();
        let mut scan = at;
        while scan < bytes.len() && bytes[scan].is_ascii_whitespace() {
            scan += 1;
        }
        if scan < bytes.len() && bytes[scan] == b'=' {
            scan += 1;
            while scan < bytes.len() && bytes[scan].is_ascii_whitespace() {
                scan += 1;
            }
            if scan < bytes.len() && (bytes[scan] == b'"' || bytes[scan] == b'\'') {
                let quote = bytes[scan];
                scan += 1;
                let value_start = scan;
                while scan < bytes.len() && bytes[scan] != quote {
                    scan += 1;
                }
                value = input[value_start..scan].to_string();
                if scan < bytes.len() {
                    scan += 1;
                }
            } else {
                let value_start = scan;
                while scan < bytes.len() && !bytes[scan].is_ascii_whitespace() {
                    scan += 1;
                }
                value = input[value_start..scan].to_string();
            }
            at = scan;
        }
        // htmlparser2 keeps the first duplicate attribute.
        attributes
            .entry(name)
            .or_insert_with(|| decode_html_entities(&value));
    }
    Some((tag, attributes, self_closing))
}

fn materialize(index: usize, arena: &[ElementBuilder]) -> MailContentNode {
    let element = &arena[index];
    MailContentNode::Element {
        tag: element.tag.clone(),
        attributes: element.attributes.clone(),
        children: element
            .children
            .iter()
            .filter_map(|child| match child {
                ChildRef::Text(text) => {
                    Some(MailContentNode::Text(collapse_invisible_padding(text)))
                }
                ChildRef::Element(index) if !arena[*index].dropped => {
                    Some(materialize(*index, arena))
                }
                ChildRef::Element(_) => None,
            })
            .collect(),
    }
}

/// Parse sender HTML into the exact safe tree shape used by the renderer.
/// Unknown wrappers become spans; active content and its children are discarded.
pub fn parse_mail_content(html: &str, selectors: bool) -> Option<Vec<MailContentNode>> {
    bounded_mail_html(Some(html))?;
    let mut arena: Vec<ElementBuilder> = Vec::new();
    let mut roots: Vec<ChildRef> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    let mut count = 0usize;
    let mut at = 0usize;

    while at < html.len() {
        if let Some(top) = stack.last().copied() {
            let source_tag = arena[top].source_tag.as_str();
            if source_tag == "plaintext" {
                let raw = &html[at..];
                if !raw.is_empty() {
                    count += 1;
                    if count > MAIL_NODE_LIMIT || stack.len() >= MAIL_DEPTH_LIMIT {
                        return None;
                    }
                    if !arena[top].dropped {
                        push_text(&mut arena[top].children, raw);
                    }
                }
                break;
            }
            if matches!(
                source_tag,
                "script"
                    | "style"
                    | "title"
                    | "textarea"
                    | "iframe"
                    | "noembed"
                    | "noframes"
                    | "xmp"
            ) {
                let close_at = find_special_close(&html[at..], source_tag);
                if close_at != Some(0) {
                    let relative_close = close_at.unwrap_or(html.len() - at);
                    let raw = &html[at..at + relative_close];
                    if !raw.is_empty() {
                        count += 1;
                        if count > MAIL_NODE_LIMIT || stack.len() >= MAIL_DEPTH_LIMIT {
                            return None;
                        }
                        if !arena[top].dropped {
                            push_text(&mut arena[top].children, raw);
                        }
                    }
                    at += relative_close;
                    continue;
                }
            }
        }
        if html[at..].starts_with("<!--") {
            let end = html[at + 4..]
                .find("-->")
                .map(|pos| at + 4 + pos + 3)
                .unwrap_or(html.len());
            at = end;
            continue;
        }
        if html[at..].starts_with("<!") || html[at..].starts_with("<?") {
            let end = html[at + 2..]
                .find('>')
                .map(|pos| at + 2 + pos + 1)
                .unwrap_or(html.len());
            at = end;
            continue;
        }
        if html[at..].starts_with("</") {
            let close_end = find_tag_end(html, at + 2)
                .map(|pos| pos + 1)
                .unwrap_or(html.len());
            let inside = &html[at + 2..close_end.saturating_sub(1).max(at + 2)];
            let name = inside
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_end_matches('/')
                .to_ascii_lowercase();
            if let Some(pos) = stack
                .iter()
                .rposition(|index| arena[*index].source_tag == name)
            {
                stack.truncate(pos);
            } else if name == "p" || name == "br" {
                // htmlparser2 creates an implied empty element for a stray
                // paragraph or line-break end tag.
                count += 1;
                if count > MAIL_NODE_LIMIT || stack.len() >= MAIL_DEPTH_LIMIT {
                    return None;
                }
                let dropped = stack.last().is_some_and(|index| arena[*index].dropped);
                let index = arena.len();
                arena.push(ElementBuilder {
                    source_tag: name.clone(),
                    tag: name.clone(),
                    attributes: BTreeMap::new(),
                    children: Vec::new(),
                    dropped,
                });
                if !dropped {
                    let target = stack
                        .last()
                        .map(|parent| &mut arena[*parent].children)
                        .unwrap_or(&mut roots);
                    target.push(ChildRef::Element(index));
                }
            }
            at = close_end;
            continue;
        }
        if html[at..].starts_with('<') {
            let Some(close) = find_tag_end(html, at + 1) else {
                // A trailing lone tag opener is text in HTML.
                let target = stack
                    .last()
                    .map(|index| &mut arena[*index].children)
                    .unwrap_or(&mut roots);
                count += 1;
                if count > MAIL_NODE_LIMIT || stack.len() >= MAIL_DEPTH_LIMIT {
                    return None;
                }
                push_text(target, decode_html_entities(&html[at..]).as_str());
                break;
            };
            let inside = &html[at + 1..close];
            if let Some((mut tag, attrs, self_closing)) = parse_tag(inside) {
                if tag == "image" {
                    tag = "img".into();
                }
                // HTML mode ignores the self-closing slash outside foreign
                // content. Top-level svg/math are the common foreign boundary.
                let self_closing = self_closing && matches!(tag.as_str(), "svg" | "math");
                count += 1;
                if count > MAIL_NODE_LIMIT || stack.len() >= MAIL_DEPTH_LIMIT {
                    return None;
                }
                while stack
                    .last()
                    .is_some_and(|index| open_implies_close(&tag, &arena[*index].source_tag))
                {
                    stack.pop();
                }
                let parent_dropped = stack.last().is_some_and(|index| arena[*index].dropped);
                let dropped = parent_dropped || dropped_tag(&tag);
                let kept_tag = if allowed_tag(&tag) {
                    tag.clone()
                } else {
                    "span".into()
                };
                let attributes = attrs
                    .into_iter()
                    .filter(|(key, _)| {
                        allowed_attribute(key) || (selectors && (key == "class" || key == "id"))
                    })
                    .collect();
                let index = arena.len();
                arena.push(ElementBuilder {
                    source_tag: tag.clone(),
                    tag: kept_tag,
                    attributes,
                    children: Vec::new(),
                    dropped,
                });
                if !dropped {
                    let target = stack
                        .last()
                        .map(|parent| &mut arena[*parent].children)
                        .unwrap_or(&mut roots);
                    target.push(ChildRef::Element(index));
                }
                if !self_closing && !void_tag(&tag) {
                    stack.push(index);
                }
                at = close + 1;
                continue;
            }
            // `<` not followed by an ASCII letter is text in HTML. Emit it
            // separately; adjacent text is merged into the same node.
            count += 1;
            if count > MAIL_NODE_LIMIT || stack.len() >= MAIL_DEPTH_LIMIT {
                return None;
            }
            if !stack.last().is_some_and(|index| arena[*index].dropped) {
                let target = stack
                    .last()
                    .map(|index| &mut arena[*index].children)
                    .unwrap_or(&mut roots);
                push_text(target, "<");
            }
            at += 1;
            continue;
        }
        let next_tag = html[at..]
            .find('<')
            .map(|pos| at + pos)
            .unwrap_or(html.len());
        let raw = &html[at..next_tag];
        if !raw.is_empty() {
            count += 1;
            if count > MAIL_NODE_LIMIT || stack.len() >= MAIL_DEPTH_LIMIT {
                return None;
            }
            let in_dropped = stack.last().is_some_and(|index| arena[*index].dropped);
            if !in_dropped {
                let decoded = decode_html_entities(raw);
                let target = stack
                    .last()
                    .map(|index| &mut arena[*index].children)
                    .unwrap_or(&mut roots);
                push_text(target, &decoded);
            }
        }
        at = next_tag;
    }

    if count > MAIL_NODE_LIMIT {
        return None;
    }
    let nodes = roots
        .into_iter()
        .filter_map(|child| match child {
            ChildRef::Text(text) => {
                let collapsed = collapse_invisible_padding(&text);
                (!collapsed.is_empty()).then_some(MailContentNode::Text(collapsed))
            }
            ChildRef::Element(index) if !arena[index].dropped => Some(materialize(index, &arena)),
            ChildRef::Element(_) => None,
        })
        .collect();
    Some(nodes)
}

fn color(value: &str) -> Option<String> {
    static COLOR: OnceLock<Regex> = OnceLock::new();
    let color = COLOR.get_or_init(|| Regex::new(r"^(#[\da-f]{3,4}|#[\da-f]{6}|#[\da-f]{8}|[a-z]{1,20}|(?:rgb|rgba|hsl|hsla)\([\d.,%\s+-]+\))$").unwrap());
    (value.len() <= 80 && color.is_match(value)).then(|| value.to_string())
}

fn length(value: &str, maximum: f64, percent: bool) -> Option<String> {
    if value == "0" {
        return Some("0".into());
    }
    static LENGTH: OnceLock<Regex> = OnceLock::new();
    let length = LENGTH
        .get_or_init(|| Regex::new(r"^(\d+(?:\.\d+)?|\.\d+)(px|pt|em|rem|ex|ch|%)$").unwrap());
    if value.len() > 32 {
        return None;
    }
    let found = length.captures(value)?;
    let amount: f64 = found.get(1)?.as_str().parse().ok()?;
    let unit = found.get(2)?.as_str();
    if unit == "%" {
        return (percent && amount <= 100.0).then(|| value.to_string());
    }
    let scale = match unit {
        "px" => 1.0,
        "pt" => 4.0 / 3.0,
        "em" | "rem" => 16.0,
        "ex" | "ch" => 8.0,
        _ => return None,
    };
    let pixels = (amount * scale * 100.0).round() / 100.0;
    (pixels <= maximum).then(|| format!("{}px", trim_float(pixels)))
}

fn trim_float(value: f64) -> String {
    let mut text = format!("{value:.2}");
    while text.contains('.') && text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    text
}

fn border(value: &str) -> Option<String> {
    if value.len() > 128 {
        return None;
    }
    static FUNCTIONAL: OnceLock<Regex> = OnceLock::new();
    let functional_re = FUNCTIONAL.get_or_init(|| Regex::new(r"(?:rgba?|hsla?)\([^)]*\)").unwrap());
    let functional = functional_re.find(value);
    let mut color_value = functional.and_then(|found| color(found.as_str()));
    if functional.is_some() && color_value.is_none() {
        return None;
    }
    let mut width: Option<String> = None;
    let mut style: Option<&str> = None;
    let rest = if let Some(found) = functional {
        value.replacen(found.as_str(), " ", 1)
    } else {
        value.to_string()
    };
    for token in rest.split_whitespace() {
        if style.is_none() && matches!(token, "solid" | "dashed" | "dotted") {
            style = Some(token);
        } else if width.is_none()
            && token.chars().any(|ch| ch.is_ascii_digit())
            && length(token, 4.0, false).is_some()
        {
            width = length(token, 4.0, false);
        } else if color_value.is_none() && color(token).is_some() {
            color_value = Some(token.to_string());
        } else {
            return None;
        }
    }
    let style = style?;
    let color_value = color_value?;
    let width = match width.as_deref() {
        Some("0") => "0px".into(),
        Some(width) => width.to_string(),
        None => "1px".into(),
    };
    Some(format!("{width} {style} {color_value}"))
}

fn camel_case(property: &str) -> String {
    let mut output = String::new();
    let mut upper = false;
    for ch in property.chars() {
        if ch == '-' {
            upper = true;
        } else if upper {
            output.extend(ch.to_uppercase());
            upper = false;
        } else {
            output.push(ch);
        }
    }
    output
}

/// Internal sanitized-tree attribute carrying stylesheet declarations which
/// won their cascade for one element. It is produced after sanitization and is
/// never copied from sender input.
pub const CASCADE_ATTRIBUTE: &str = "x-emc2-cascade";

#[derive(Debug, Clone, PartialEq)]
pub struct StyledMailContent {
    pub nodes: Vec<MailContentNode>,
    pub root_style: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
struct SenderRule {
    selector: String,
    declarations: BTreeMap<String, String>,
    order: usize,
    min_width: Option<f32>,
    max_width: Option<f32>,
}

fn stylesheet_source(html: &str) -> Option<String> {
    bounded_mail_html(Some(html))?;
    let lower = html.to_ascii_lowercase();
    let mut source = String::new();
    let mut at = 0usize;
    while let Some(open) = lower[at..].find("<style").map(|pos| at + pos) {
        let Some(tag_end) = lower[open..].find('>').map(|pos| open + pos) else {
            break;
        };
        let Some(close) = lower[tag_end + 1..]
            .find("</style")
            .map(|pos| tag_end + 1 + pos)
        else {
            break;
        };
        source.push_str(&html[tag_end + 1..close]);
        source.push('\n');
        at = close + 8;
        if source.len() > 32_000 {
            return None;
        }
    }
    static COMMENTS: OnceLock<Regex> = OnceLock::new();
    let comments = COMMENTS.get_or_init(|| Regex::new(r"(?s)/\*.*?\*/").unwrap());
    Some(comments.replace_all(&source, "").into_owned())
}

fn stylesheet_declarations(raw: &str) -> BTreeMap<String, String> {
    mail_style(raw)
        .into_iter()
        .filter(|(name, value)| {
            if matches!(name.as_str(), "height" | "maxHeight") {
                return false;
            }
            if matches!(name.as_str(), "fontSize" | "lineHeight") {
                if value.ends_with("px") {
                    return value
                        .trim_end_matches("px")
                        .parse::<f32>()
                        .is_ok_and(|v| v >= 6.0);
                }
                return value.parse::<f32>().is_ok_and(|v| v >= 1.0);
            }
            true
        })
        .collect()
}

fn valid_selector(raw: &str) -> bool {
    static VALID: OnceLock<Regex> = OnceLock::new();
    let valid = VALID.get_or_init(|| {
        Regex::new(r"^(?:(?:html|body)(?:\s*>\s*|\s+))?((?:[a-zA-Z][\w-]*|\*)?(?:[.#][a-zA-Z_][\w-]*)*)(?:\s+((?:[a-zA-Z][\w-]*|\*)?(?:[.#][a-zA-Z_][\w-]*)*))*$").unwrap()
    });
    if raw.len() > 500 || !valid.is_match(raw.trim()) {
        return false;
    }
    raw.split_whitespace().all(|part| {
        let element = part.split(['.', '#']).next().unwrap_or("");
        element.is_empty() || element == "*" || allowed_tag(&element.to_ascii_lowercase())
    })
}

fn collect_sender_rules(
    input: &str,
    min_width: Option<f32>,
    max_width: Option<f32>,
    rules: &mut Vec<SenderRule>,
) {
    let mut at = 0usize;
    while at < input.len() && rules.len() < 128 {
        let Some(open) = input[at..].find('{').map(|pos| at + pos) else {
            break;
        };
        let mut close = open + 1;
        let mut depth = 1usize;
        while close < input.len() && depth > 0 {
            match input.as_bytes()[close] {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                _ => {}
            }
            close += 1;
        }
        if depth > 0 {
            break;
        }
        let head = input[at..open].trim();
        let body = &input[open + 1..close - 1];
        at = close;
        if head.to_ascii_lowercase().starts_with("@media") {
            static WIDTH: OnceLock<Regex> = OnceLock::new();
            let width =
                WIDTH.get_or_init(|| Regex::new(r"\((min|max)-width:\s*(\d{1,4})px\)").unwrap());
            let mut min = min_width;
            let mut max = max_width;
            for capture in width.captures_iter(&head.to_ascii_lowercase()) {
                let value = capture[2].parse::<f32>().ok();
                if &capture[1] == "min" {
                    min = value.or(min)
                } else {
                    max = value.or(max)
                }
            }
            collect_sender_rules(body, min, max, rules);
            continue;
        }
        if head.starts_with('@') || body.contains(['{', '}']) {
            continue;
        }
        let declarations = stylesheet_declarations(body);
        if declarations.is_empty() {
            continue;
        }
        for raw in head.split(',') {
            let selector = raw.trim();
            if valid_selector(selector) {
                let order = rules.len();
                rules.push(SenderRule {
                    selector: selector.into(),
                    declarations: declarations.clone(),
                    order,
                    min_width,
                    max_width,
                });
            }
        }
    }
}

fn compound_parts(raw: &str) -> (Option<String>, Vec<String>, Vec<String>) {
    static TOKEN: OnceLock<Regex> = OnceLock::new();
    let token = TOKEN.get_or_init(|| Regex::new(r"^[a-zA-Z_][\w-]*$").unwrap());
    let mut tag = None;
    let mut classes = Vec::new();
    let mut ids = Vec::new();
    let mut rest = raw;
    if let Some(first) = raw
        .split(['.', '#'])
        .next()
        .filter(|part| !part.is_empty() && *part != "*")
    {
        let lower = first.to_ascii_lowercase();
        if !allowed_tag(&lower) {
            return (Some("__never__".into()), classes, ids);
        }
        tag = Some(lower);
        rest = &raw[first.len()..];
    } else if let Some(stripped) = raw.strip_prefix('*') {
        rest = stripped;
    }
    for capture in Regex::new(r"([.#])([\w-]+)").unwrap().captures_iter(rest) {
        if !token.is_match(&capture[2]) {
            continue;
        }
        if &capture[1] == "." {
            classes.push(capture[2].to_string())
        } else {
            ids.push(capture[2].to_string())
        }
    }
    (tag, classes, ids)
}

fn compound_matches(raw: &str, tag: &str, attributes: &BTreeMap<String, String>) -> bool {
    let (wanted_tag, classes, ids) = compound_parts(raw);
    if wanted_tag.as_deref().is_some_and(|wanted| wanted != tag) {
        return false;
    }
    let own_classes: Vec<&str> = attributes
        .get("class")
        .map(|value| value.split_whitespace().collect())
        .unwrap_or_default();
    classes
        .iter()
        .all(|class| own_classes.contains(&class.as_str()))
        && ids.iter().all(|id| attributes.get("id") == Some(id))
}

fn selector_matches(
    selector: &str,
    tag: &str,
    attributes: &BTreeMap<String, String>,
    ancestors: &[(String, BTreeMap<String, String>)],
) -> bool {
    let selector = selector.trim().replace('>', " ");
    let mut parts: Vec<&str> = selector.split_whitespace().collect();
    if parts
        .first()
        .is_some_and(|part| part.starts_with("html") || part.starts_with("body"))
    {
        parts.remove(0);
    }
    if parts.is_empty() {
        return false;
    }
    if parts
        .iter()
        .skip(1)
        .any(|part| part.starts_with("html") || part.starts_with("body"))
    {
        return false;
    }
    if !compound_matches(parts[parts.len() - 1], tag, attributes) {
        return false;
    }
    if parts.len() == 1 {
        return true;
    }
    // The Rust reader does not expose live DOM sibling/structural queries. For
    // the bounded tag/class/id subset it does support, require every ancestor
    // compound to occur in document order. This keeps descendant and direct
    // child rules useful without pretending sibling selectors can match.
    let mut index = 0usize;
    for wanted in &parts[..parts.len() - 1] {
        let mut found = false;
        while index < ancestors.len() {
            let (ancestor_tag, ancestor_attributes) = &ancestors[index];
            index += 1;
            if compound_matches(wanted, ancestor_tag, ancestor_attributes) {
                found = true;
                break;
            }
        }
        if !found {
            return false;
        }
    }
    true
}

fn specificity(selector: &str) -> (usize, usize, usize) {
    (
        selector.matches('#').count(),
        selector.matches('.').count(),
        selector
            .split_whitespace()
            .filter(|part| {
                part.chars()
                    .next()
                    .is_some_and(|ch| ch.is_ascii_alphabetic())
            })
            .count(),
    )
}

type DeclarationWinners = BTreeMap<String, ((usize, usize, usize), usize, String)>;

fn camel_to_kebab(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        if ch.is_ascii_uppercase() {
            out.push('-');
            out.push(ch.to_ascii_lowercase())
        } else {
            out.push(ch)
        }
    }
    out
}

fn apply_sender_rules(
    nodes: &mut [MailContentNode],
    rules: &[SenderRule],
    width: f32,
    ancestors: &mut Vec<(String, BTreeMap<String, String>)>,
) {
    for node in nodes {
        let MailContentNode::Element {
            tag,
            attributes,
            children,
        } = node
        else {
            continue;
        };
        let mut winners: DeclarationWinners = BTreeMap::new();
        for rule in rules {
            if rule.min_width.is_some_and(|min| width < min)
                || rule.max_width.is_some_and(|max| width > max)
                || !selector_matches(&rule.selector, tag, attributes, ancestors)
            {
                continue;
            }
            let specificity = specificity(&rule.selector);
            for (name, value) in &rule.declarations {
                if winners
                    .get(name)
                    .is_none_or(|(old, order, _)| (specificity, rule.order) >= (*old, *order))
                {
                    winners.insert(name.clone(), (specificity, rule.order, value.clone()));
                }
            }
        }
        if !winners.is_empty() {
            let css = winners
                .into_iter()
                .map(|(name, (_, _, value))| format!("{}:{value}", camel_to_kebab(&name)))
                .collect::<Vec<_>>()
                .join(";");
            attributes.insert(CASCADE_ATTRIBUTE.into(), css);
        }
        ancestors.push((tag.clone(), attributes.clone()));
        apply_sender_rules(children, rules, width, ancestors);
        ancestors.pop();
    }
}

/// Parse formatted mail and apply the bounded sanitized sender stylesheet to
/// the sanitized tree. Width media queries are evaluated against the reader
/// measure rather than the window; unsupported selector forms are dropped.
pub fn parse_styled_mail_content(html: &str, width: f32) -> Option<StyledMailContent> {
    let source = stylesheet_source(html).unwrap_or_default();
    let mut rules = Vec::new();
    collect_sender_rules(&source, None, None, &mut rules);
    let mut nodes = parse_mail_content(html, !rules.is_empty())?;
    let mut ancestors = Vec::new();
    apply_sender_rules(&mut nodes, &rules, width, &mut ancestors);
    Some(StyledMailContent {
        nodes,
        root_style: BTreeMap::new(),
    })
}

/// CSS values use a small grammar so escapes, fetching functions and custom
/// properties never pass. Keys use the renderer's camelCase style names.
pub fn mail_style(value: &str) -> BTreeMap<String, String> {
    static FONT_WEIGHT: OnceLock<Regex> = OnceLock::new();
    let font_weight = FONT_WEIGHT.get_or_init(|| Regex::new(r"^(normal|bold|[1-9]00)$").unwrap());
    let mut style = BTreeMap::new();
    for declaration in value.chars().take(8_000).collect::<String>().split(';') {
        let Some(colon) = declaration.find(':') else {
            continue;
        };
        let name = declaration[..colon].trim().to_lowercase();
        let mut input = declaration[colon + 1..].trim().to_lowercase();
        if let Some(priority) = input.rfind('!')
            && input[priority + 1..].trim() == "important"
        {
            input = input[..priority].trim_end().to_string();
        }
        let mut output: Option<String> = None;
        if matches!(name.as_str(), "color" | "background-color" | "border-color") {
            output = color(&input)
        }
        if name == "background" {
            output = color(&input)
        }
        if name == "font-size" {
            output = length(&input, 72.0, false)
        }
        if name == "font-weight" && font_weight.is_match(&input) {
            output = Some(input.clone())
        }
        if name == "font-style" && matches!(input.as_str(), "normal" | "italic" | "oblique") {
            output = Some(input.clone())
        }
        if name == "text-align" && matches!(input.as_str(), "left" | "center" | "right" | "justify")
        {
            output = Some(input.clone())
        }
        if name == "vertical-align"
            && matches!(input.as_str(), "top" | "middle" | "bottom" | "baseline")
        {
            output = Some(input.clone())
        }
        if name == "text-decoration"
            && matches!(input.as_str(), "none" | "underline" | "line-through")
        {
            output = Some(input.clone())
        }
        if name == "white-space" && matches!(input.as_str(), "normal" | "pre-wrap" | "pre-line") {
            output = Some(input.clone())
        }
        if name == "border-collapse" && matches!(input.as_str(), "collapse" | "separate") {
            output = Some(input.clone())
        }
        if name == "display"
            && matches!(
                input.as_str(),
                "block"
                    | "inline"
                    | "inline-block"
                    | "inline-table"
                    | "table"
                    | "table-row"
                    | "table-cell"
            )
        {
            output = Some(input.clone())
        }
        if name == "float" && matches!(input.as_str(), "left" | "right" | "none") {
            output = Some(input.clone())
        }
        if name == "clear" && matches!(input.as_str(), "left" | "right" | "both" | "none") {
            output = Some(input.clone())
        }
        if name == "line-height" {
            static LINE_HEIGHT: OnceLock<Regex> = OnceLock::new();
            let numeric = LINE_HEIGHT.get_or_init(|| Regex::new(r"^\d+(?:\.\d+)?$").unwrap());
            if numeric.is_match(&input)
                && input
                    .parse::<f64>()
                    .is_ok_and(|number| (1.0..=3.0).contains(&number))
            {
                output = Some(input.clone());
            } else {
                output = length(&input, 96.0, false);
            }
        }
        if matches!(
            name.as_str(),
            "width" | "min-width" | "max-width" | "height" | "max-height"
        ) {
            output = length(&input, 1200.0, name.contains("width"));
            if output.as_deref().is_some_and(|value| {
                value == "0"
                    || value.starts_with("0px")
                    || value.starts_with("0%")
                    || value.starts_with("0em")
                    || value.starts_with("0rem")
                    || value.starts_with("0ex")
                    || value.starts_with("0ch")
                    || value.starts_with("0pt")
            }) {
                output = None;
            }
        }
        static SPACING: OnceLock<Regex> = OnceLock::new();
        let spacing = SPACING
            .get_or_init(|| Regex::new(r"^(margin|padding)(-(top|right|bottom|left))?$").unwrap());
        if spacing.is_match(&name) {
            let parts: Vec<Option<String>> = input
                .split_whitespace()
                .map(|part| {
                    if part == "auto" && name.starts_with("margin") {
                        Some(part.to_string())
                    } else {
                        length(part, 48.0, false)
                    }
                })
                .collect();
            if parts.len() <= 4 && parts.iter().all(Option::is_some) {
                output = Some(
                    parts
                        .into_iter()
                        .map(Option::unwrap)
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            }
        }
        static BORDER_NAME: OnceLock<Regex> = OnceLock::new();
        let border_name =
            BORDER_NAME.get_or_init(|| Regex::new(r"^border-(top|right|bottom|left)$").unwrap());
        if name == "border" || border_name.is_match(&name) {
            output = border(&input)
        }
        if let Some(output) = output {
            let property = if name == "background" {
                "background-color".to_string()
            } else {
                name
            };
            style.insert(camel_case(&property), output);
        }
    }
    style
}

pub fn mail_link(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let malformed_percent = bytes.iter().enumerate().any(|(index, byte)| {
        *byte == b'%'
            && !bytes
                .get(index + 1..index + 3)
                .is_some_and(|tail| tail.len() == 2 && tail.iter().all(u8::is_ascii_hexdigit))
    });
    if value.len() > 2048
        || !value.to_ascii_lowercase().starts_with("http")
        || value
            .chars()
            .any(|ch| ch == '\\' || ch.is_whitespace() || ch.is_control() || ch == '\u{7f}')
        || malformed_percent
    {
        return None;
    }
    if !(value
        .get(..5)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http:"))
        || value
            .get(..6)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https:")))
    {
        return None;
    }
    let url = url::Url::parse(value).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && !url.host_str().unwrap_or("").is_empty()
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| url.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_text_drops_image_markers_and_collapses_space() {
        assert_eq!(
            preview_text("hello [https://example.com/a.png]  world"),
            "hello world"
        );
        assert_eq!(preview_text("before [cid:x] after"), "before after");
        assert_eq!(preview_text("[not-a-marker]"), "[not-a-marker]");
    }

    #[test]
    fn invisible_padding_collapses_only_runs() {
        assert_eq!(
            collapse_invisible_padding("a\u{200b}\u{200b}\u{200b} b"),
            "a b"
        );
        assert_eq!(collapse_invisible_padding("a\u{200c}b"), "a\u{200c}b");
    }

    #[test]
    fn plain_quotes_nest_and_trailing_history_collapses() {
        let (blocks, history) =
            parse_plain_text_quotes("Reply\n\nOn Tue, Jane wrote:\n> quoted\n>> nested\n");
        assert!(
            matches!(blocks.first(), Some(PlainTextBlock::Text { text, .. }) if text == "Reply")
        );
        assert_eq!(history.len(), 2);
        assert!(matches!(history.last(), Some(PlainTextBlock::Quote { .. })));
    }

    #[test]
    fn reply_preview_skips_signatures_quotes_and_attribution() {
        let body = "Sounds good.\n\nThanks,\nAlex\n\nOn Tue, Jane wrote:\n> old";
        assert_eq!(reply_preview(body, ""), "Sounds good.");
        assert_eq!(
            reply_preview("", "Sounds good. On Tue, Jane wrote: old"),
            "Sounds good."
        );
    }

    #[test]
    fn parser_sanitizes_tags_attributes_and_entities() {
        let parsed = parse_mail_content(r#"<div onclick="evil" style="color:red"><script>bad()</script><custom x="1">A &amp; B</custom><br><img src="https://example.com/x.png" onerror="x"></div>"#, false).unwrap();
        assert_eq!(parsed.len(), 1);
        let MailContentNode::Element {
            tag,
            attributes,
            children,
        } = &parsed[0]
        else {
            panic!("root element")
        };
        assert_eq!(tag, "div");
        assert_eq!(
            attributes.get("style").map(String::as_str),
            Some("color:red")
        );
        assert!(!attributes.contains_key("onclick"));
        assert!(
            children
                .iter()
                .any(|node| matches!(node, MailContentNode::Element { tag, .. } if tag == "span"))
        );
        assert!(!format!("{children:?}").contains("bad()"));
        assert!(format!("{children:?}").contains("A & B"));
    }

    #[test]
    fn parser_enforces_html_bound() {
        assert_eq!(
            parse_mail_content(&"a".repeat(MAIL_HTML_LIMIT + 1), false),
            None
        );
        let mut deep = String::new();
        for _ in 0..MAIL_DEPTH_LIMIT + 1 {
            deep.push_str("<div>");
        }
        assert_eq!(parse_mail_content(&deep, false), None);
    }

    #[test]
    fn parser_closes_implied_html_elements_like_htmlparser2() {
        let parsed =
            parse_mail_content("<div><p>one<p>two<ul><li>a<li>b</ul></div>", false).unwrap();
        let MailContentNode::Element { children, .. } = &parsed[0] else {
            panic!("root element")
        };
        let tags: Vec<&str> = children
            .iter()
            .filter_map(|node| match node {
                MailContentNode::Element { tag, .. } => Some(tag.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(tags, ["p", "p", "ul"]);
        let MailContentNode::Element {
            children: items, ..
        } = &children[2]
        else {
            panic!("list element")
        };
        assert_eq!(items.len(), 2);
        assert!(items.iter().all(|node| matches!(
            node,
            MailContentNode::Element { tag, .. } if tag == "li"
        )));
    }

    #[test]
    fn parser_matches_html_mode_tokenizer_edges() {
        let parsed = parse_mail_content(
            r#"<div><img alt="a > b" src="https://example.com/x.png"><div/>inside</div><1></div></p></br>"#,
            false,
        )
        .unwrap();
        let debug = format!("{parsed:?}");
        assert!(debug.contains("a > b"));
        assert!(debug.contains("inside"));
        assert!(debug.contains("<1>"));
        assert!(debug.matches("tag: \"p\"").count() <= 2);
    }

    #[test]
    fn parser_treats_xmp_and_plaintext_as_raw_text() {
        let parsed = parse_mail_content("<xmp><b>literal</b></xmp><p>after</p>", false).unwrap();
        assert!(format!("{parsed:?}").contains("<b>literal</b>"));
        assert!(format!("{parsed:?}").contains("after"));

        let parsed = parse_mail_content("<plaintext><b>literal</b>", false).unwrap();
        assert!(format!("{parsed:?}").contains("<b>literal</b>"));
    }

    #[test]
    fn mail_style_uses_small_safe_grammar() {
        let style = mail_style(
            "color: #abc; font-size: 12pt; width: 50%; height: 0; margin: 0 auto; border: 1px #ccc solid; background: url(evil); position: fixed",
        );
        assert_eq!(style.get("color").map(String::as_str), Some("#abc"));
        assert_eq!(style.get("fontSize").map(String::as_str), Some("16px"));
        assert_eq!(style.get("width").map(String::as_str), Some("50%"));
        assert!(!style.contains_key("height"));
        assert_eq!(style.get("margin").map(String::as_str), Some("0 auto"));
        assert_eq!(
            style.get("border").map(String::as_str),
            Some("1px solid #ccc")
        );
        assert!(!style.contains_key("backgroundColor"));
        assert!(!style.contains_key("position"));
    }

    #[test]
    fn formatted_content_detection_distinguishes_text_images_and_empty_markup() {
        assert!(renders_formatted("<p>Hello</p>", &[]));
        assert!(!renders_formatted("<div><br><hr></div>", &[]));
        assert!(renders_formatted(
            r#"<img src="https://images.example.com/x.png">"#,
            &[]
        ));
    }

    #[test]
    fn entities_include_joiner_controls_and_dimensions_drop_zero_percent() {
        let parsed = parse_mail_content("<p>a&zwnj;b&zwj;c&shy;</p>", false).unwrap();
        let MailContentNode::Element { children, .. } = &parsed[0] else {
            panic!("element")
        };
        assert!(
            matches!(&children[0], MailContentNode::Text(text) if text == "a\u{200c}b\u{200d}c\u{ad}")
        );
        let style = mail_style("width:0%;height:0px;max-width:10%");
        assert!(!style.contains_key("width"));
        assert!(!style.contains_key("height"));
        assert_eq!(style.get("maxWidth").map(String::as_str), Some("10%"));
    }

    #[test]
    fn mail_link_rejects_active_malformed_and_credential_urls() {
        for value in [
            "javascript:alert(1)",
            "data:text/html,x",
            "file:///etc/passwd",
            "//example.com/x",
            "mailto:a@example.com",
            "https://user@example.com/x",
            "https://example.com/%zz",
            "https://example.com/a b",
        ] {
            assert_eq!(mail_link(value), None, "{value}");
        }
        assert_eq!(
            mail_link("HTTPS://EXAMPLE.COM/x").as_deref(),
            Some("https://example.com/x")
        );
    }

    #[test]
    fn conversation_members_use_thread_and_references_without_crossing_accounts() {
        let mut base = Mail::new(
            "base",
            "a",
            "base",
            "Sender",
            "s@example.com",
            "me@example.com",
            "Subject",
            "",
            "",
            2_000,
        );
        base.thread_id = Some("thread".into());
        base.message_id = Some("base@example.com".into());
        let mut older = Mail::new(
            "older",
            "a",
            "older",
            "Sender",
            "s@example.com",
            "me@example.com",
            "Subject",
            "",
            "",
            1_000,
        );
        older.thread_id = Some("thread".into());
        older.message_id = Some("older@example.com".into());
        let mut foreign = Mail::new(
            "foreign",
            "b",
            "foreign",
            "Sender",
            "s@example.com",
            "me@example.com",
            "Subject",
            "",
            "",
            500,
        );
        foreign.thread_id = Some("thread".into());
        let unrelated = Mail::new(
            "unrelated",
            "a",
            "unrelated",
            "Sender",
            "s@example.com",
            "me@example.com",
            "Subject",
            "",
            "",
            100,
        );
        let messages = vec![base.clone(), older, foreign, unrelated];
        let members = conversation_members(&base, &messages);
        assert_eq!(
            members
                .iter()
                .map(|mail| mail.id.as_str())
                .collect::<Vec<_>>(),
            ["older", "base"]
        );
        assert!(conversation_gaps(&members).is_empty());
    }

    #[test]
    fn conversation_gaps_report_missing_references() {
        let mut base = Mail::new(
            "base",
            "a",
            "base",
            "Sender",
            "s@example.com",
            "me@example.com",
            "Subject",
            "",
            "",
            2_000,
        );
        base.message_id = Some("base@example.com".into());
        base.references = Some(vec!["missing@example.com".into()]);
        let members = conversation_members(&base, std::slice::from_ref(&base));
        assert_eq!(
            conversation_gaps(&members),
            ["Referenced message unavailable: missing@example.com"]
        );
    }

    #[test]
    fn stylesheet_cascade_adds_safe_declarations_and_media_widths() {
        let html = r#"<style>.note{color:#ff0000;font-size:2px;height:1px}@media screen and (max-width:600px){.note{font-size:12px}}</style><div class="note" style="color:#0000ff">Hi</div>"#;
        let styled = parse_styled_mail_content(html, 560.0).unwrap();
        let MailContentNode::Element { attributes, .. } = &styled.nodes[0] else {
            panic!("element")
        };
        let cascade = attributes.get(CASCADE_ATTRIBUTE).expect("cascade");
        assert!(cascade.contains("color:#ff0000"), "{cascade}");
        assert!(cascade.contains("font-size:12px"), "{cascade}");
        assert!(!cascade.contains("height"), "{cascade}");
        let styled_wide = parse_styled_mail_content(html, 700.0).unwrap();
        let MailContentNode::Element { attributes, .. } = &styled_wide.nodes[0] else {
            panic!("element")
        };
        assert!(
            !attributes
                .get(CASCADE_ATTRIBUTE)
                .is_some_and(|css| css.contains("font-size:12px"))
        );
    }
}
