//! Markdown parsing: frontmatter, headings, links, tags, block boundaries and a
//! plain-text projection used for full-text search.
//!
//! Parsing is deliberately one pass over `pulldown-cmark` events. The AST is
//! never materialised, because indexing 50,000 notes cannot afford one allocation
//! graph per note; renderers that need an AST can build it later from the source.

use pulldown_cmark::{Event, Options, Parser, Tag};
use std::collections::HashSet;

/// Maximum number of lines the frontmatter block may span before we decide the
/// opening `---` was a thematic break after all.
const FRONTMATTER_MAX_LINES: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkKind {
    Wiki,
    Embed,
    Markdown,
}

impl LinkKind {
    pub fn as_i64(self) -> i64 {
        match self {
            LinkKind::Wiki => 0,
            LinkKind::Embed => 1,
            LinkKind::Markdown => 2,
        }
    }

    pub fn from_i64(v: i64) -> Self {
        match v {
            0 => LinkKind::Wiki,
            1 => LinkKind::Embed,
            _ => LinkKind::Markdown,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    Paragraph,
    Heading,
    ListItem,
    Quote,
    Code,
    TableRow,
    Html,
    Rule,
}

impl BlockKind {
    pub fn as_i64(self) -> i64 {
        match self {
            BlockKind::Paragraph => 0,
            BlockKind::Heading => 1,
            BlockKind::ListItem => 2,
            BlockKind::Quote => 3,
            BlockKind::Code => 4,
            BlockKind::TableRow => 5,
            BlockKind::Html => 6,
            BlockKind::Rule => 7,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Frontmatter {
    pub title: Option<String>,
    pub aliases: Vec<String>,
    pub tags: Vec<String>,
    pub fields: usize,
}

#[derive(Debug, Clone)]
pub struct Heading {
    pub level: u8,
    pub text: String,
    pub line: u32,
    pub block: String,
}

#[derive(Debug, Clone)]
pub struct LinkRef {
    /// Note part of the target, without `.md`, `#anchor` or `|label`.
    pub target: String,
    /// Heading/anchor after `#`, if any.
    pub anchor: Option<String>,
    pub kind: LinkKind,
    pub line: u32,
    pub block: String,
}

#[derive(Debug, Clone)]
pub struct Block {
    /// Zero-based position among this note's blocks.
    pub ordinal: u32,
    pub kind: BlockKind,
    pub line: u32,
    /// First 8 hex characters of BLAKE3 over the block's source slice. Stable
    /// across edits elsewhere in the note, which is what anchors need.
    pub id: String,
    pub text_len: u32,
}

#[derive(Debug, Clone, Default)]
pub struct ParsedNote {
    pub title: String,
    pub frontmatter: Frontmatter,
    pub headings: Vec<Heading>,
    pub links: Vec<LinkRef>,
    pub tags: Vec<String>,
    pub blocks: Vec<Block>,
    /// Plain text of the note, in reading order, used as the FTS body.
    pub body: String,
    /// First ~320 characters of prose. Search results for very large notes use
    /// this instead of `snippet()`, which would rescan megabytes per hit.
    pub preview: String,
    pub word_count: u32,
}

/// Parses a note. `rel_path` is only used to derive the fallback title.
pub fn parse(rel_path: &str, src: &str) -> ParsedNote {
    let (frontmatter, body_src, body_offset) = split_frontmatter(src);
    let lines = LineIndex::new(src);

    let mut out = ParsedNote {
        frontmatter,
        ..ParsedNote::default()
    };

    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    options.insert(Options::ENABLE_FOOTNOTES);
    options.insert(Options::ENABLE_DEFINITION_LIST);

    let parser = Parser::new_ext(body_src, options).into_offset_iter();

    // `frames` mirrors the open tag stack: every `Start` pushes, every `End`
    // pops. Transparent containers (lists, tables, footnote definitions) do not
    // consume block depth, which is what makes one list item one block.
    let mut frames: Vec<Frame> = Vec::with_capacity(16);
    let mut depth: usize = 0;
    let mut open_block: Option<OpenBlock> = None;
    let mut heading_capture: Option<Heading> = None;
    let mut block_depth_in_code: usize = 0;
    let mut body = String::with_capacity(body_src.len());
    let mut block_ids: HashSet<String> = HashSet::new();

    for (event, range) in parser {
        match event {
            Event::Start(tag) => {
                let frame = Frame::from_tag(&tag);
                if !frame.transparent {
                    if depth == 0 {
                        if let Some(kind) = frame.block {
                            open_block = Some(OpenBlock {
                                kind,
                                start: range.start,
                            });
                        }
                    }
                    depth += 1;
                }
                if frame.in_code {
                    block_depth_in_code += 1;
                }
                if let Tag::Heading { level, .. } = &tag {
                    if depth == 1 {
                        heading_capture = Some(Heading {
                            level: heading_level(*level),
                            text: String::new(),
                            line: lines.line_of(body_offset + range.start),
                            block: String::new(),
                        });
                    }
                }
                match &tag {
                    Tag::Link { dest_url, .. } => {
                        if let Some(link) =
                            markdown_link(dest_url, lines.line_of(body_offset + range.start))
                        {
                            out.links.push(link);
                        }
                    }
                    Tag::Image { dest_url, .. } => {
                        if let Some(mut link) =
                            markdown_link(dest_url, lines.line_of(body_offset + range.start))
                        {
                            link.kind = LinkKind::Embed;
                            out.links.push(link);
                        }
                    }
                    _ => {}
                }
                frames.push(frame);
            }
            Event::End(_) => {
                if let Some(frame) = frames.pop() {
                    if frame.in_code {
                        block_depth_in_code = block_depth_in_code.saturating_sub(1);
                    }
                    if !frame.transparent {
                        depth = depth.saturating_sub(1);
                    }
                    if frame.newline && block_depth_in_code == 0 {
                        body.push('\n');
                    }
                }
                if depth == 0 {
                    close_block(
                        &mut open_block,
                        range.end,
                        body_src,
                        &lines,
                        body_offset,
                        &mut out.blocks,
                        &mut out.headings,
                        &mut out.links,
                        &mut out.tags,
                        &mut block_ids,
                        &mut heading_capture,
                    );
                }
            }
            Event::Rule => {
                close_block(
                    &mut open_block,
                    range.start,
                    body_src,
                    &lines,
                    body_offset,
                    &mut out.blocks,
                    &mut out.headings,
                    &mut out.links,
                    &mut out.tags,
                    &mut block_ids,
                    &mut heading_capture,
                );
                let ord = out.blocks.len() as u32;
                out.blocks.push(Block {
                    ordinal: ord,
                    kind: BlockKind::Rule,
                    line: lines.line_of(body_offset + range.start),
                    id: block_id(&body_src[range.clone()]),
                    text_len: (range.end - range.start) as u32,
                });
            }
            Event::Text(text) => {
                if let Some(h) = heading_capture.as_mut() {
                    h.text.push_str(&text);
                }
                body.push_str(&text);
            }
            Event::Code(text) => {
                if let Some(h) = heading_capture.as_mut() {
                    h.text.push_str(&text);
                }
                body.push_str(&text);
            }
            Event::InlineMath(text) | Event::DisplayMath(text) => {
                body.push_str(&text);
            }
            Event::SoftBreak | Event::HardBreak => body.push(' '),
            Event::FootnoteReference(name) => {
                body.push('[');
                body.push_str(&name);
                body.push(']');
            }
            Event::Html(html) | Event::InlineHtml(html) => {
                // Raw HTML is not searchable prose, but stripping it entirely
                // makes `<br>` split words. A space is the safe middle ground.
                let _ = html;
                body.push(' ');
            }
            Event::TaskListMarker(done) => {
                body.push(if done { 'x' } else { ' ' });
                body.push(' ');
            }
        }

        // Links carry their anchor in the enclosing block's id; see `close_block`.
    }

    // Close a block that ran to the end of the input.
    close_block(
        &mut open_block,
        body_src.len(),
        body_src,
        &lines,
        body_offset,
        &mut out.blocks,
        &mut out.headings,
        &mut out.links,
        &mut out.tags,
        &mut block_ids,
        &mut heading_capture,
    );

    out.preview = make_preview(&out.body, 320);
    out.tags = frontmatter_tags(&out.frontmatter, std::mem::take(&mut out.tags));
    out.links
        .sort_by(|a, b| a.line.cmp(&b.line).then_with(|| a.target.cmp(&b.target)));
    out.body = body;
    out.word_count = out.body.split_whitespace().count() as u32;
    out.title = out
        .frontmatter
        .title
        .clone()
        .filter(|t| !t.trim().is_empty())
        .or_else(|| {
            out.headings
                .iter()
                .find(|h| h.level == 1)
                .map(|h| h.text.trim().to_string())
                .filter(|t| !t.is_empty())
        })
        .unwrap_or_else(|| file_stem(rel_path).to_string());

    out
}

struct Frame {
    transparent: bool,
    newline: bool,
    in_code: bool,
    block: Option<BlockKind>,
}

impl Frame {
    fn from_tag(tag: &Tag<'_>) -> Self {
        let (transparent, newline, in_code, block) = match tag {
            Tag::Paragraph => (false, true, false, Some(BlockKind::Paragraph)),
            Tag::Heading { .. } => (false, true, false, Some(BlockKind::Heading)),
            Tag::BlockQuote(..) => (false, true, false, Some(BlockKind::Quote)),
            Tag::CodeBlock(_) => (false, true, true, Some(BlockKind::Code)),
            Tag::HtmlBlock => (false, true, false, Some(BlockKind::Html)),
            Tag::Item => (false, true, false, Some(BlockKind::ListItem)),
            Tag::TableRow => (false, true, false, Some(BlockKind::TableRow)),
            Tag::DefinitionListTitle => (false, true, false, Some(BlockKind::Paragraph)),
            // Containers: structure, not blocks.
            Tag::List(_)
            | Tag::Table(_)
            | Tag::TableHead
            | Tag::TableCell
            | Tag::FootnoteDefinition(_)
            | Tag::DefinitionList
            | Tag::DefinitionListDefinition => (true, false, false, None),
            _ => (true, false, false, None),
        };
        Frame {
            transparent,
            newline,
            in_code,
            block,
        }
    }
}

struct OpenBlock {
    kind: BlockKind,
    start: usize,
}

#[allow(clippy::too_many_arguments)]
fn close_block(
    open: &mut Option<OpenBlock>,
    end: usize,
    src: &str,
    lines: &LineIndex,
    body_offset: usize,
    blocks: &mut Vec<Block>,
    headings: &mut Vec<Heading>,
    links: &mut Vec<LinkRef>,
    tags: &mut Vec<String>,
    block_ids: &mut HashSet<String>,
    heading: &mut Option<Heading>,
) {
    let Some(block) = open.take() else { return };
    if end <= block.start {
        return;
    }
    let ordinal = blocks.len() as u32;
    let slice = &src[block.start..end];
    let mut id = block_id(slice);
    // Two identical blocks in one note would collide. Only the duplicate pays
    // for a suffix, so ordinary edits elsewhere never shift an anchor. A set,
    // not a scan: the 20 MB adversarial note has >200k blocks.
    if !block_ids.insert(id.clone()) {
        let mut n = 2u32;
        loop {
            let candidate = format!("{id}-{n}");
            if block_ids.insert(candidate.clone()) {
                id = candidate;
                break;
            }
            n += 1;
        }
    }
    let line = lines.line_of(body_offset + block.start);

    // Link scanning happens on the raw block source: pulldown-cmark splits
    // `[[Alpha]]` into `[`, `[`, `Alpha`, ... as inline text, so event-level
    // scanning cannot see a wiki link.
    if block.kind != BlockKind::Code && block.kind != BlockKind::Html {
        scan_wikilinks(slice, body_offset + block.start, lines, &id, links);
        scan_tags(slice, tags);
    }

    if block.kind == BlockKind::Heading {
        if let Some(mut h) = heading.take() {
            h.line = line;
            h.block = id.clone();
            if !h.text.trim().is_empty() {
                headings.push(h);
            }
        }
    }

    blocks.push(Block {
        ordinal,
        kind: block.kind,
        line,
        id,
        text_len: slice.len() as u32,
    });
}

/// Turns a Markdown link destination into a note link, if it points inside the
/// vault. External URLs, mail links and anchors are not note links.
fn markdown_link(dest: &str, line: u32) -> Option<LinkRef> {
    let dest = dest.trim();
    if dest.is_empty() || dest.starts_with('#') {
        return None;
    }
    let lower = dest.to_ascii_lowercase();
    for scheme in [
        "http://",
        "https://",
        "mailto:",
        "tel:",
        "obsidian://",
        "helio://",
    ] {
        if lower.starts_with(scheme) {
            return None;
        }
    }
    if dest.contains("://") {
        return None;
    }
    let decoded = percent_decode(dest);
    let (target, anchor) = match decoded.split_once('#') {
        Some((t, a)) => (t, Some(a.to_string())),
        None => (decoded.as_str(), None),
    };
    let target = normalize_target(target);
    if target.is_empty() {
        return None;
    }
    Some(LinkRef {
        target,
        anchor: anchor.filter(|a| !a.is_empty()),
        kind: LinkKind::Markdown,
        line,
        block: String::new(),
    })
}

fn percent_decode(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn block_id(slice: &str) -> String {
    let hash = blake3::hash(slice.trim().as_bytes());
    hex8(hash.as_bytes())
}

fn hex8(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(8);
    for b in bytes.iter().take(4) {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0f) as usize] as char);
    }
    s
}

fn heading_level(level: pulldown_cmark::HeadingLevel) -> u8 {
    use pulldown_cmark::HeadingLevel;
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

fn frontmatter_tags(fm: &Frontmatter, inline: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(fm.tags.len() + inline.len());
    for tag in fm.tags.iter().chain(inline.iter()) {
        let t = tag.trim().trim_start_matches('#').to_lowercase();
        if t.is_empty() {
            continue;
        }
        if seen.insert(t.clone()) {
            out.push(t);
        }
    }
    out
}

/// `[[Target]]`, `[[Target|label]]`, `[[Target#Heading]]`, `![[embed]]`.
fn scan_wikilinks(
    slice: &str,
    abs_start: usize,
    lines: &LineIndex,
    block_id: &str,
    out: &mut Vec<LinkRef>,
) {
    let bytes = slice.as_bytes();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] != b'[' || bytes[i + 1] != b'[' {
            i += 1;
            continue;
        }
        let embed = i > 0 && bytes[i - 1] == b'!';
        let inner_start = i + 2;
        let Some(rel_end) = slice[inner_start..].find("]]") else {
            break;
        };
        let inner = &slice[inner_start..inner_start + rel_end];
        let line = lines.line_of(abs_start + i);
        i = inner_start + rel_end + 2;

        if inner.is_empty() || inner.contains('\n') {
            continue;
        }
        // `[[target|label]]`
        let target_part = inner.split('|').next().unwrap_or(inner).trim();
        if target_part.is_empty() {
            continue;
        }
        let (target, anchor) = match target_part.split_once('#') {
            Some((t, a)) => (t.trim(), Some(a.trim().to_string())),
            None => (target_part, None),
        };
        if target.is_empty() && anchor.is_none() {
            continue;
        }
        out.push(LinkRef {
            target: normalize_target(target),
            anchor: anchor.filter(|a| !a.is_empty()),
            kind: if embed {
                LinkKind::Embed
            } else {
                LinkKind::Wiki
            },
            line,
            block: block_id.to_string(),
        });
    }
}

/// `#tag`, `#nested/tag`. Skips `#` used for headings, anchors and hex colours.
fn scan_tags(text: &str, out: &mut Vec<String>) {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'#' {
            i += 1;
            continue;
        }
        let prev_ok = i == 0
            || matches!(
                bytes[i - 1],
                b' ' | b'\t' | b'\n' | b'(' | b'[' | b'{' | b',' | b';' | b':'
            );
        if !prev_ok {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        let mut has_alpha = false;
        while j < bytes.len() {
            let c = bytes[j];
            if c.is_ascii_alphanumeric() || c == b'_' || c == b'-' || c == b'/' {
                if c.is_ascii_alphabetic() {
                    has_alpha = true;
                }
                j += 1;
            } else if c >= 0x80 {
                // Non-ASCII tag characters (accented letters, CJK) are allowed.
                has_alpha = true;
                j += 1;
            } else {
                break;
            }
        }
        if has_alpha && j > i + 1 {
            let tag = text[i + 1..j].trim_matches('/').to_string();
            if !tag.is_empty() {
                out.push(tag);
            }
            i = j;
        } else {
            i += 1;
        }
    }
}

/// Link targets are compared case-insensitively, without `.md`, and with
/// backslashes normalised so Windows-authored links resolve on macOS and Linux.
pub fn normalize_target(raw: &str) -> String {
    let mut t = raw.trim().replace('\\', "/");
    if let Some(stripped) = t.strip_suffix(".md") {
        t = stripped.to_string();
    }
    while t.starts_with("./") {
        t.drain(..2);
    }
    t
}

/// Canonical lookup key for a vault path: lowercase, forward slashes, no `.md`.
/// Both note paths and link targets are compared through this, which is what
/// makes `[[Notes/Alpha]]` find `Notes/Alpha.md` on every platform.
pub fn path_key(rel: &str) -> String {
    let mut s = rel.trim().replace('\\', "/").to_lowercase();
    while s.starts_with("./") {
        s.drain(..2);
    }
    if let Some(stripped) = s.strip_suffix(".md") {
        s = stripped.to_string();
    }
    s
}

/// Whitespace-normalised leading text for result previews.
pub fn make_preview(body: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(max_chars + 8);
    let mut last_space = true;
    let mut written = 0usize;
    for c in body.chars() {
        if c.is_whitespace() {
            if !last_space && !out.is_empty() {
                out.push(' ');
                last_space = true;
                written += 1;
            }
            continue;
        }
        if written >= max_chars {
            out.push('…');
            break;
        }
        out.push(c);
        last_space = false;
        written += 1;
    }
    out.trim().to_string()
}

pub fn file_stem(rel_path: &str) -> &str {
    let name = rel_path.rsplit('/').next().unwrap_or(rel_path);
    name.strip_suffix(".md").unwrap_or(name)
}

/// Splits YAML frontmatter. Returns `(frontmatter, body, body_byte_offset)`.
pub fn split_frontmatter(src: &str) -> (Frontmatter, &str, usize) {
    let bytes = src.as_bytes();
    let Some(first_len) = line_end(src, 0) else {
        return (Frontmatter::default(), src, 0);
    };
    if src[..first_len].trim_end_matches(['\r', '\n']) != "---" {
        return (Frontmatter::default(), src, 0);
    }

    let mut pos = first_len;
    let mut fm_end = None;
    for _ in 0..FRONTMATTER_MAX_LINES {
        let Some(len) = line_end(src, pos) else { break };
        let line = &src[pos..len];
        let trimmed = line.trim_end_matches('\r').trim();
        if trimmed == "---" || trimmed == "..." {
            fm_end = Some((pos, len));
            break;
        }
        pos = len;
    }

    let Some((start, end)) = fm_end else {
        return (Frontmatter::default(), src, 0);
    };
    let _ = bytes;
    let fm_text = &src[first_len..start];
    let body = &src[end..];
    (parse_frontmatter(fm_text), body, end)
}

fn parse_frontmatter(text: &str) -> Frontmatter {
    let mut fm = Frontmatter::default();
    let mut pending_list_key: Option<String> = None;
    let mut pending_list: Vec<String> = Vec::new();

    let flush = |fm: &mut Frontmatter, key: &mut Option<String>, list: &mut Vec<String>| {
        if let Some(key) = key.take() {
            match key.as_str() {
                "tags" | "tag" => fm.tags.append(list),
                "aliases" | "alias" => fm.aliases.append(list),
                _ => list.clear(),
            }
        }
    };

    for raw in text.lines() {
        let line = raw.trim_end();
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(item) = trimmed.strip_prefix("- ") {
            if pending_list_key.is_some() {
                pending_list.push(unquote(item.trim()).to_string());
                continue;
            }
        }
        if !raw.starts_with(' ') && !raw.starts_with('\t') {
            flush(&mut fm, &mut pending_list_key, &mut pending_list);
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let key = key.trim().to_lowercase();
            let value = value.trim();
            fm.fields += 1;
            if value.is_empty() {
                pending_list_key = Some(key);
                continue;
            }
            match key.as_str() {
                "title" => {
                    let v = unquote(value).to_string();
                    if !v.is_empty() {
                        fm.title.get_or_insert(v);
                    }
                }
                "aliases" | "alias" => fm.aliases.extend(split_list(value)),
                "tags" | "tag" => fm.tags.extend(split_list(value)),
                _ => {}
            }
        }
    }
    flush(&mut fm, &mut pending_list_key, &mut pending_list);
    fm
}

fn split_list(value: &str) -> Vec<String> {
    let v = value.trim();
    let inner = if v.starts_with('[') && v.ends_with(']') {
        &v[1..v.len() - 1]
    } else {
        v
    };
    inner
        .split(',')
        .flat_map(|part| part.split_whitespace())
        .map(|part| unquote(part.trim()).to_string())
        .filter(|part| !part.is_empty())
        .collect()
}

fn unquote(v: &str) -> &str {
    let v = v.trim();
    for q in ['"', '\''] {
        if v.len() >= 2 && v.starts_with(q) && v.ends_with(q) {
            return &v[1..v.len() - 1];
        }
    }
    v
}

fn line_end(src: &str, from: usize) -> Option<usize> {
    if from >= src.len() {
        return None;
    }
    match src[from..].find('\n') {
        Some(i) => Some(from + i + 1),
        None => Some(src.len()),
    }
}

/// Byte offset of every line start, for turning event offsets into line numbers.
struct LineIndex {
    starts: Vec<usize>,
}

impl LineIndex {
    fn new(src: &str) -> Self {
        let mut starts = Vec::with_capacity(src.len() / 40 + 8);
        starts.push(0);
        for (i, b) in src.bytes().enumerate() {
            if b == b'\n' {
                starts.push(i + 1);
            }
        }
        Self { starts }
    }

    /// Zero-based line number of a byte offset.
    fn line_of(&self, offset: usize) -> u32 {
        match self.starts.binary_search(&offset) {
            Ok(i) => i as u32,
            Err(i) => (i.saturating_sub(1)) as u32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frontmatter_is_extracted() {
        let src = "---\ntitle: \"Plans\"\ntags: [a, b]\naliases:\n  - plan\n  - roadmap\n---\n\n# Heading\n\nBody\n";
        let n = parse("dir/Plans.md", src);
        assert_eq!(n.frontmatter.title.as_deref(), Some("Plans"));
        assert_eq!(n.frontmatter.aliases, vec!["plan", "roadmap"]);
        assert!(n.tags.contains(&"a".to_string()));
        assert!(n.tags.contains(&"b".to_string()));
        assert_eq!(n.title, "Plans");
        assert_eq!(n.headings.len(), 1);
        assert_eq!(n.headings[0].text, "Heading");
    }

    #[test]
    fn thematic_break_is_not_frontmatter_without_close() {
        let n = parse("x.md", "---\n\njust a break\n");
        assert_eq!(n.title, "x");
        assert!(n.frontmatter.title.is_none());
    }

    #[test]
    fn wiki_links_and_embeds() {
        let n = parse(
            "x.md",
            "See [[Alpha]] and [[Beta|the beta]] and [[Gamma#Section]]\n\n![[image.png]]\n",
        );
        assert_eq!(n.links.len(), 4);
        assert_eq!(n.links[0].target, "Alpha");
        assert_eq!(n.links[1].target, "Beta");
        assert_eq!(n.links[2].target, "Gamma");
        assert_eq!(n.links[2].anchor.as_deref(), Some("Section"));
        assert_eq!(n.links[3].kind, LinkKind::Embed);
    }

    #[test]
    fn markdown_links_are_internal_when_relative() {
        let n = parse(
            "x.md",
            "[a](Other.md) [b](https://example.com) [c](sub/Note%20Name.md#x)\n",
        );
        let md: Vec<_> = n
            .links
            .iter()
            .filter(|l| l.kind == LinkKind::Markdown)
            .collect();
        assert_eq!(md.len(), 2, "relative links only: {md:?}");
        assert_eq!(md[0].target, "Other");
        assert_eq!(md[1].target, "sub/Note Name");
    }

    #[test]
    fn tags_skip_headings_and_colours() {
        let n = parse(
            "x.md",
            "# Heading\n\nText #work and #nested/tag and #123 and a #hash.\n",
        );
        assert!(n.tags.contains(&"work".to_string()));
        assert!(n.tags.contains(&"nested/tag".to_string()));
        assert!(!n.tags.iter().any(|t| t == "123"));
        assert_eq!(n.tags.len(), 3, "work, nested/tag and hash: {:?}", n.tags);
    }

    #[test]
    fn tags_inside_code_are_ignored() {
        let n = parse("x.md", "```\n#notatag\n```\n\nBut #yes\n");
        assert_eq!(n.tags, vec!["yes"]);
    }

    #[test]
    fn list_items_are_blocks() {
        let n = parse("x.md", "- one\n- two\n- three\n");
        assert_eq!(n.blocks.len(), 3);
        assert!(n.blocks.iter().all(|b| b.kind == BlockKind::ListItem));
    }

    #[test]
    fn block_ids_are_stable_when_text_moves() {
        let a = parse("x.md", "para one\n\npara two\n");
        let b = parse("x.md", "added first\n\npara one\n\npara two\n");
        let id_a = a.blocks.last().unwrap().id.clone();
        let id_b = b.blocks.last().unwrap().id.clone();
        assert_eq!(id_a, id_b);
    }

    #[test]
    fn title_falls_back_to_path_stem() {
        let n = parse("folder/My Note.md", "no heading here\n");
        assert_eq!(n.title, "My Note");
    }

    #[test]
    fn body_is_searchable_prose() {
        let n = parse("x.md", "# T\n\nSome **bold** text and `code`.\n\n- item\n");
        assert!(n.body.contains("Some bold text and code."));
        assert!(n.body.contains("item"));
        assert!(n.word_count >= 5);
    }

    #[test]
    fn crlf_input_parses() {
        let n = parse("x.md", "# Title\r\n\r\nBody [[Link]]\r\n");
        assert_eq!(n.title, "Title");
        assert_eq!(n.links.len(), 1);
    }

    #[test]
    fn normalize_target_variants() {
        assert_eq!(normalize_target("./A/B.md"), "A/B");
        assert_eq!(normalize_target("A\\B.md"), "A/B");
        assert_eq!(normalize_target("  A.md  "), "A");
    }

    #[test]
    fn line_numbers_account_for_frontmatter() {
        let src = "---\ntitle: X\n---\n\n# Heading\n\nSee [[Link]]\n";
        let n = parse("x.md", src);
        assert_eq!(n.headings[0].line, 4, "heading is on the fifth line");
        assert_eq!(n.links[0].line, 6, "link is on the seventh line");
        assert_eq!(n.blocks[0].line, 4);
    }

    #[test]
    fn empty_note_is_safe() {
        let n = parse("empty.md", "");
        assert_eq!(n.title, "empty");
        assert!(n.blocks.is_empty());
        assert!(n.headings.is_empty());
    }
}
