//! A safe, GTK-free reading of Markdown for display.
//!
//! Journal entries are Markdown written by the person, but they can contain
//! text pasted from anywhere (an issue, a web page, a stack trace), so the
//! source is treated as untrusted. This module turns it into a flat
//! [`Document`] of blocks and styled spans that a renderer can draw, and
//! enforces the rules in one place:
//!
//! - **Raw HTML is never interpreted.** It is shown as the literal text it is.
//! - **Images are never loaded.** They appear as `[image: alt text]`.
//! - **Only `http`, `https` and `mailto` links can be opened**, and only by
//!   an explicit click. Every other destination (`javascript:`, `file:`,
//!   `data:`, relative paths, …) is shown as plain, inert text.
//! - **Invisible direction overrides and control characters are removed**
//!   from the text, so a note cannot show one thing and mean another.
//! - **Size is bounded**: only the first [`MAX_SOURCE_BYTES`] are read and at
//!   most [`MAX_BLOCKS`] blocks are produced; the result says when it cut.
//!
//! Soft line breaks are spaces, as in `CommonMark`.

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

/// Only this much of a document is read.
pub const MAX_SOURCE_BYTES: usize = 1024 * 1024;
/// Only this many blocks are produced.
pub const MAX_BLOCKS: usize = 10_000;
/// Nested lists and quotes are indented at most this deep.
const MAX_INDENT: u8 = 8;
/// Longest link destination that can be opened.
const MAX_URL_BYTES: usize = 2048;

/// A readable, drawable form of a Markdown document.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Document {
    pub blocks: Vec<Block>,
    /// Destinations that may be opened, indexed by [`Span::link`].
    pub links: Vec<String>,
    /// Part of the source was not read or shown (see the limits above).
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockKind {
    Paragraph,
    /// Levels 1 to 6.
    Heading(u8),
    /// Preformatted text; its span is one block of text with newlines.
    Code,
    /// One list item. `marker` is what stands before it ("•", "3.", "☑").
    Item {
        marker: String,
    },
    Rule,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub kind: BlockKind,
    /// How deeply it is nested in lists and quotes (drawn as indentation).
    pub indent: u8,
    pub quoted: bool,
    pub spans: Vec<Span>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[allow(clippy::struct_excessive_bools)] // four independent inline styles
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    /// Index into [`Document::links`] when this text is an openable link.
    pub link: Option<usize>,
}

/// The destination of a link, if it is one that may be opened.
#[must_use]
pub fn safe_link(destination: &str) -> Option<String> {
    let url = destination.trim();
    if url.is_empty()
        || url.len() > MAX_URL_BYTES
        || url.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let (scheme, rest) = url.split_once(':')?;
    let allowed = ["http", "https", "mailto"]
        .iter()
        .any(|s| scheme.eq_ignore_ascii_case(s));
    // `http:` alone, or `https:///` with no host, is not a destination.
    let has_target = if scheme.eq_ignore_ascii_case("mailto") {
        !rest.is_empty()
    } else {
        rest.strip_prefix("//")
            .is_some_and(|after| after.split('/').next().is_some_and(|host| !host.is_empty()))
    };
    (allowed && has_target).then(|| url.to_owned())
}

/// Removes characters that can make text read differently from what it says:
/// bidirectional overrides and isolates, and control characters other than
/// newline and tab.
fn clean(text: &str) -> String {
    text.chars()
        .filter(|&c| {
            let bidi = matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}');
            !bidi && (!c.is_control() || c == '\n' || c == '\t')
        })
        .collect()
}

fn truncate_at_char_boundary(text: &str, max: usize) -> (&str, bool) {
    if text.len() <= max {
        return (text, false);
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (&text[..end], true)
}

struct List {
    /// The number of the next item, for an ordered list.
    next: Option<u64>,
}

#[derive(Default)]
struct Builder {
    doc: Document,
    spans: Vec<Span>,
    bold: u32,
    italic: u32,
    strike: u32,
    /// Open links, innermost last (`None` for one that may not be opened).
    links: Vec<Option<usize>>,
    lists: Vec<List>,
    quote: u8,
    heading: Option<u8>,
    in_code_block: bool,
    code_text: String,
    /// While inside an image: its alternative text so far.
    image_alt: Option<String>,
    /// Markers waiting for the first text of each open item, outermost first.
    pending_markers: Vec<Option<String>>,
    full: bool,
}

impl Builder {
    fn indent(&self) -> u8 {
        let depth = self.lists.len() + usize::from(self.quote);
        u8::try_from(depth.saturating_sub(1))
            .unwrap_or(MAX_INDENT)
            .min(MAX_INDENT)
    }

    fn push_block(&mut self, kind: BlockKind, spans: Vec<Span>) {
        if self.doc.blocks.len() >= MAX_BLOCKS {
            self.doc.truncated = true;
            self.full = true;
            return;
        }
        self.doc.blocks.push(Block {
            kind,
            indent: self.indent(),
            quoted: self.quote > 0,
            spans,
        });
    }

    /// Turns the text gathered so far into a block of the right kind.
    fn flush(&mut self) {
        if self.spans.is_empty() {
            return;
        }
        let spans = std::mem::take(&mut self.spans);
        let kind = if let Some(level) = self.heading {
            BlockKind::Heading(level)
        } else if let Some(marker) = self.pending_markers.last_mut().and_then(Option::take) {
            BlockKind::Item { marker }
        } else {
            BlockKind::Paragraph
        };
        self.push_block(kind, spans);
    }

    fn text(&mut self, text: &str, code: bool) {
        let text = clean(text);
        if text.is_empty() {
            return;
        }
        if let Some(alt) = self.image_alt.as_mut() {
            alt.push_str(&text);
            return;
        }
        if self.in_code_block {
            self.code_text.push_str(&text);
            return;
        }
        self.spans.push(Span {
            text,
            bold: self.bold > 0,
            italic: self.italic > 0,
            strike: self.strike > 0,
            code,
            link: self.links.iter().rev().find_map(|link| *link),
        });
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => self.flush(),
            Tag::Heading { level, .. } => {
                self.flush();
                self.heading = Some(match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    HeadingLevel::H4 => 4,
                    HeadingLevel::H5 => 5,
                    HeadingLevel::H6 => 6,
                });
            }
            Tag::BlockQuote(_) => {
                self.flush();
                self.quote = self.quote.saturating_add(1);
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                self.in_code_block = true;
                self.code_text.clear();
                let _ = matches!(kind, CodeBlockKind::Fenced(_));
            }
            Tag::List(start) => {
                self.flush();
                self.lists.push(List { next: start });
            }
            Tag::Item => {
                self.flush();
                let marker = match self.lists.last_mut() {
                    Some(List { next: Some(number) }) => {
                        let marker = format!("{number}.");
                        *number += 1;
                        marker
                    }
                    _ => "•".to_owned(),
                };
                self.pending_markers.push(Some(marker));
            }
            Tag::Emphasis => self.italic += 1,
            Tag::Strong => self.bold += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Link { dest_url, .. } => {
                let index = safe_link(&dest_url).map(|url| {
                    self.doc.links.push(url);
                    self.doc.links.len() - 1
                });
                self.links.push(index);
            }
            Tag::Image { .. } => self.image_alt = Some(String::new()),
            // Tables, footnotes, definition lists and metadata are not
            // enabled; anything else is read through as ordinary text.
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => self.flush(),
            TagEnd::Heading(_) => {
                self.flush();
                self.heading = None;
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quote = self.quote.saturating_sub(1);
            }
            TagEnd::CodeBlock => {
                self.in_code_block = false;
                let code = std::mem::take(&mut self.code_text);
                let code = code.trim_end_matches('\n').to_owned();
                self.push_block(
                    BlockKind::Code,
                    vec![Span {
                        text: code,
                        code: true,
                        ..Span::default()
                    }],
                );
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
            }
            TagEnd::Item => {
                self.flush();
                self.pending_markers.pop();
            }
            TagEnd::Emphasis => self.italic = self.italic.saturating_sub(1),
            TagEnd::Strong => self.bold = self.bold.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link => {
                self.links.pop();
            }
            TagEnd::Image => {
                if let Some(alt) = self.image_alt.take() {
                    let alt = alt.trim();
                    let text = if alt.is_empty() {
                        "[image]".to_owned()
                    } else {
                        format!("[image: {alt}]")
                    };
                    self.spans.push(Span {
                        text,
                        italic: true,
                        ..Span::default()
                    });
                }
            }
            _ => {}
        }
    }

    fn event(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            // Raw HTML is never interpreted: it is shown as the text it is.
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                self.text(&text, false);
            }
            Event::Code(text) => self.text(&text, true),
            Event::SoftBreak => self.text(" ", false),
            Event::HardBreak => self.text("\n", false),
            Event::Rule => {
                self.flush();
                self.push_block(BlockKind::Rule, Vec::new());
            }
            Event::TaskListMarker(done) => {
                if let Some(Some(marker)) = self.pending_markers.last_mut() {
                    (if done { "☑" } else { "☐" }).clone_into(marker);
                }
            }
            _ => {}
        }
    }
}

/// Reads `source` as Markdown. See the module documentation for the rules.
#[must_use]
pub fn parse(source: &str) -> Document {
    let (source, cut) = truncate_at_char_boundary(source, MAX_SOURCE_BYTES);
    let options = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut builder = Builder::default();
    for event in Parser::new_ext(source, options) {
        builder.event(event);
        if builder.full {
            break;
        }
    }
    builder.flush();
    builder.doc.truncated |= cut;
    builder.doc
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(doc: &Document) -> Vec<String> {
        doc.blocks
            .iter()
            .map(|b| b.spans.iter().map(|s| s.text.as_str()).collect::<String>())
            .collect()
    }

    fn all_text(doc: &Document) -> String {
        plain(doc).join("\n")
    }

    // ----------------------------------------------------------- structure

    #[test]
    fn headings_and_paragraphs() {
        let doc = parse("# Title\n\nFirst paragraph\nsame paragraph.\n\n### Smaller\n\nSecond.");
        assert_eq!(
            doc.blocks
                .iter()
                .map(|b| b.kind.clone())
                .collect::<Vec<_>>(),
            [
                BlockKind::Heading(1),
                BlockKind::Paragraph,
                BlockKind::Heading(3),
                BlockKind::Paragraph
            ]
        );
        assert_eq!(
            plain(&doc)[1],
            "First paragraph same paragraph.",
            "a soft break is a space"
        );
    }

    #[test]
    fn inline_styles_nest_and_apply_to_the_right_text() {
        let doc = parse("plain **bold *both* bold** ~~gone~~ `code`");
        let spans = &doc.blocks[0].spans;
        let find = |text: &str| spans.iter().find(|s| s.text == text).unwrap();
        assert!(!find("plain ").bold);
        assert!(find("bold ").bold && !find("bold ").italic);
        assert!(find("both").bold && find("both").italic);
        assert!(find("gone").strike);
        assert!(find("code").code);
    }

    #[test]
    fn lists_are_bulleted_or_numbered_and_nest() {
        let doc = parse("- one\n- two\n  - inner\n\n3. three\n4. four\n\n- [x] done\n- [ ] todo");
        let items: Vec<(String, String, u8)> = doc
            .blocks
            .iter()
            .filter_map(|b| match &b.kind {
                BlockKind::Item { marker } => Some((
                    marker.clone(),
                    b.spans.iter().map(|s| s.text.as_str()).collect(),
                    b.indent,
                )),
                _ => None,
            })
            .collect();
        assert_eq!(
            items,
            [
                ("•".to_owned(), "one".to_owned(), 0),
                ("•".to_owned(), "two".to_owned(), 0),
                ("•".to_owned(), "inner".to_owned(), 1),
                ("3.".to_owned(), "three".to_owned(), 0),
                ("4.".to_owned(), "four".to_owned(), 0),
                ("☑".to_owned(), "done".to_owned(), 0),
                ("☐".to_owned(), "todo".to_owned(), 0),
            ]
        );
    }

    #[test]
    fn quotes_code_blocks_and_rules() {
        let doc = parse("> quoted\n\n```rust\nfn main() {}\n\n  indented\n```\n\n---\n\nafter");
        assert!(doc.blocks[0].quoted);
        assert_eq!(doc.blocks[1].kind, BlockKind::Code);
        assert_eq!(doc.blocks[1].spans[0].text, "fn main() {}\n\n  indented");
        assert_eq!(doc.blocks[2].kind, BlockKind::Rule);
        assert!(!doc.blocks[3].quoted);
    }

    #[test]
    fn empty_and_whitespace_documents_are_empty() {
        assert_eq!(parse(""), Document::default());
        assert!(parse("  \n\n \n").blocks.is_empty());
    }

    // -------------------------------------------------------------- safety

    #[test]
    fn only_web_and_mail_links_can_be_opened() {
        let doc = parse(
            "[a](https://example.com/x) [b](HTTP://EXAMPLE.com) [m](mailto:me@example.com) \
             [js](javascript:alert(1)) [file](file:///etc/passwd) [data](data:text/html,hi) \
             [rel](../secret) [anchor](#x) [ftp](ftp://example.com) [empty]() [nohost](https:///x) \
             [sp](https://exa mple.com)",
        );
        assert_eq!(
            doc.links,
            [
                "https://example.com/x",
                "HTTP://EXAMPLE.com",
                "mailto:me@example.com"
            ]
        );
        let linked: Vec<&str> = doc.blocks[0]
            .spans
            .iter()
            .filter(|s| s.link.is_some())
            .map(|s| s.text.as_str())
            .collect();
        assert_eq!(linked, ["a", "b", "m"]);
        // The unsafe ones are still readable, just inert.
        let text = all_text(&doc);
        for label in ["js", "file", "data", "rel", "anchor", "ftp"] {
            assert!(text.contains(label), "{label}");
        }
    }

    #[test]
    fn destinations_with_whitespace_or_control_characters_are_not_links() {
        for bad in [
            "java\nscript:alert(1)",
            " javascript:alert(1)",
            "https://example.com/a b",
            "https://example.com/\u{0}",
            "https://example.com/\u{7}",
            "https:",
            "http://",
            "mailto:",
        ] {
            assert_eq!(safe_link(bad), None, "{bad:?}");
        }
        // Schemes that are dangerous even when the rest looks like a web
        // address, so only the scheme allowlist can refuse them.
        for scheme in [
            "javascript://example.com/%0Aalert(1)",
            "JavaScript://example.com/%0Aalert(1)",
            "file://server/share/secret",
            "data://example.com/text",
            "vbscript://example.com/x",
            "ftp://example.com/file",
            "ssh://example.com",
            "tel://5551234",
            "blob://example.com/uuid",
            "about://blank",
        ] {
            assert_eq!(safe_link(scheme), None, "{scheme}");
        }
        assert_eq!(
            safe_link("  https://example.com/path?q=1#frag ").as_deref(),
            Some("https://example.com/path?q=1#frag")
        );
        assert_eq!(
            safe_link(&format!("https://e.com/{}", "a".repeat(2100))),
            None
        );
    }

    #[test]
    fn autolinks_work_and_bare_urls_are_left_alone() {
        let doc = parse("<https://example.com/auto> and https://example.com/bare");
        assert_eq!(doc.links, ["https://example.com/auto"]);
    }

    #[test]
    fn raw_html_is_shown_as_text_and_never_interpreted() {
        let doc = parse(
            "<script>alert(1)</script>\n\n<img src=x onerror=alert(1)>\n\ninline <b onclick=x>bold</b> here\n\n<a href=\"javascript:alert(1)\">click</a>",
        );
        let text = all_text(&doc);
        assert!(text.contains("<script>alert(1)</script>"), "{text}");
        assert!(text.contains("<img src=x onerror=alert(1)>"), "{text}");
        assert!(text.contains("<b onclick=x>"), "{text}");
        assert!(doc.links.is_empty(), "HTML anchors are not links");
        assert!(
            doc.blocks
                .iter()
                .flat_map(|b| &b.spans)
                .all(|s| s.link.is_none() && !s.bold),
            "HTML must not style or link anything"
        );
    }

    #[test]
    fn images_are_never_loaded_and_never_links() {
        let doc = parse("![a cat](https://example.com/cat.png) and ![](x.png)");
        let text = all_text(&doc);
        assert!(
            text.contains("[image: a cat]") && text.contains("[image]"),
            "{text}"
        );
        assert!(
            !text.contains("cat.png"),
            "the address is not shown or used"
        );
        assert!(doc.links.is_empty());
    }

    #[test]
    fn an_image_inside_a_link_keeps_the_link_but_not_the_image() {
        let doc = parse("[![logo](https://example.com/logo.png)](https://example.com/home)");
        assert_eq!(doc.links, ["https://example.com/home"]);
        let span = &doc.blocks[0].spans[0];
        assert_eq!(span.text, "[image: logo]");
    }

    #[test]
    fn direction_overrides_and_control_characters_are_removed() {
        let doc = parse("safe\u{202E}evil \u{2066}x\u{2069} \u{200F}y bell\u{7}ring tab\tok");
        let text = all_text(&doc);
        assert_eq!(text, "safeevil x y bellring tab\tok");
    }

    #[test]
    fn entities_decode_to_text_not_markup() {
        let doc = parse("&lt;script&gt; &amp; &#60;b&#62;");
        assert_eq!(all_text(&doc), "<script> & <b>");
        assert!(doc.links.is_empty());
    }

    // -------------------------------------------------------------- limits

    #[test]
    fn oversized_documents_are_cut_on_a_character_boundary_and_say_so() {
        let source = format!("{}é", "x".repeat(MAX_SOURCE_BYTES - 1));
        let doc = parse(&source);
        assert!(doc.truncated);
        assert!(all_text(&doc).len() < MAX_SOURCE_BYTES);
        assert!(!parse("small").truncated);
    }

    #[test]
    fn the_number_of_blocks_is_bounded() {
        let source = "- x\n".repeat(MAX_BLOCKS + 500);
        let doc = parse(&source);
        assert_eq!(doc.blocks.len(), MAX_BLOCKS);
        assert!(doc.truncated);
    }

    #[test]
    fn pathological_nesting_neither_panics_nor_runs_away() {
        let started = std::time::Instant::now();
        let quotes = parse(&">".repeat(50_000));
        let mut lists = String::new();
        for n in 0..3_000 {
            lists.push_str(&" ".repeat(n % 40));
            lists.push_str("- x\n");
        }
        let nested = parse(&lists);
        let emphasis = parse(&"*a ".repeat(20_000));
        let brackets = parse(&"[".repeat(30_000));
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
        for doc in [&quotes, &nested, &emphasis, &brackets] {
            assert!(doc.blocks.iter().all(|b| b.indent <= MAX_INDENT));
        }
    }

    #[test]
    fn links_and_styles_do_not_leak_past_their_end() {
        let doc = parse("[one](https://a.example) two **b** three");
        let spans = &doc.blocks[0].spans;
        assert_eq!(spans.iter().filter(|s| s.link.is_some()).count(), 1);
        let after = spans.iter().find(|s| s.text.contains("two")).unwrap();
        assert!(after.link.is_none() && !after.bold);
        let three = spans.iter().find(|s| s.text.contains("three")).unwrap();
        assert!(!three.bold);
    }
}
