// Eternal: the small slice of markdown Modrinth descriptions use: headings,
// paragraphs, lists, quotes, code, bold, italic and links. Any HTML is
// dropped but for `<a href>`. Nothing here fetches or opens a link; the
// screen shows them and opens one in the system browser on a click.
// GPL-3.0-or-later.

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub link: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Block {
    Heading(u8, Vec<Span>),
    Paragraph(Vec<Span>),
    /// A list item at `depth` (0 is top), numbered when `number` is set.
    Item {
        depth: u8,
        number: Option<u32>,
        spans: Vec<Span>,
    },
    Quote(Vec<Span>),
    Code(String),
    Rule,
}

/// The blocks of `src`. Long inputs are cut: a description is never
/// megabytes of anything worth drawing.
pub(crate) fn parse(src: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut para: Vec<String> = Vec::new();
    let mut code: Option<String> = None;
    let flush = |para: &mut Vec<String>, blocks: &mut Vec<Block>| {
        if !para.is_empty() {
            let spans = inline(&para.join(" "));
            if !spans.is_empty() {
                blocks.push(Block::Paragraph(spans));
            }
            para.clear();
        }
    };
    for raw in src.lines().take(4000) {
        if let Some(buf) = code.as_mut() {
            if raw.trim_start().starts_with("```") {
                blocks.push(Block::Code(code.take().unwrap_or_default()));
            } else {
                if !buf.is_empty() {
                    buf.push('\n');
                }
                buf.push_str(raw);
            }
            continue;
        }
        let line = raw.trim_end();
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            flush(&mut para, &mut blocks);
            code = Some(String::new());
            continue;
        }
        if trimmed.is_empty() {
            flush(&mut para, &mut blocks);
            continue;
        }
        if let Some((level, rest)) = heading(trimmed) {
            flush(&mut para, &mut blocks);
            blocks.push(Block::Heading(level, inline(rest)));
            continue;
        }
        if is_rule(trimmed) {
            flush(&mut para, &mut blocks);
            blocks.push(Block::Rule);
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('>') {
            flush(&mut para, &mut blocks);
            let spans = inline(rest.trim_start());
            if !spans.is_empty() {
                blocks.push(Block::Quote(spans));
            }
            continue;
        }
        if let Some((number, rest)) = list_item(trimmed) {
            flush(&mut para, &mut blocks);
            let indent = line.len() - trimmed.len();
            blocks.push(Block::Item {
                depth: (indent / 2).min(4) as u8,
                number,
                spans: inline(rest),
            });
            continue;
        }
        para.push(trimmed.to_owned());
    }
    if let Some(buf) = code {
        blocks.push(Block::Code(buf));
    }
    flush(&mut para, &mut blocks);
    blocks
}

fn heading(line: &str) -> Option<(u8, &str)> {
    let hashes = line.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&hashes) {
        let rest = &line[hashes..];
        if rest.starts_with(' ') {
            return Some((hashes as u8, rest.trim().trim_end_matches('#').trim()));
        }
    }
    None
}

fn is_rule(line: &str) -> bool {
    let chars: Vec<char> = line.chars().filter(|c| !c.is_whitespace()).collect();
    chars.len() >= 3 && ['-', '*', '_'].iter().any(|m| chars.iter().all(|c| c == m))
}

fn list_item(line: &str) -> Option<(Option<u32>, &str)> {
    for marker in ["- ", "* ", "+ "] {
        if let Some(rest) = line.strip_prefix(marker) {
            return Some((None, rest));
        }
    }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    if (1..=9).contains(&digits) {
        let rest = &line[digits..];
        if let Some(rest) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
            return Some((line[..digits].parse().ok(), rest));
        }
    }
    None
}

/// Styled runs of one block's text.
pub(crate) fn inline(src: &str) -> Vec<Span> {
    let chars: Vec<char> = src.chars().collect();
    let mut out: Vec<Span> = Vec::new();
    let (mut bold, mut italic) = (false, false);
    let mut link: Option<String> = None;
    let mut text = String::new();
    let mut i = 0;
    macro_rules! push {
        ($code:expr) => {
            if !text.is_empty() {
                out.push(Span {
                    text: std::mem::take(&mut text),
                    bold,
                    italic,
                    code: $code,
                    link: link.clone(),
                });
            }
        };
    }
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match c {
            '\\' if next.is_some_and(|n| n.is_ascii_punctuation()) => {
                text.push(chars[i + 1]);
                i += 2;
                continue;
            }
            '`' => {
                if let Some(end) = chars[i + 1..].iter().position(|c| *c == '`') {
                    push!(false);
                    text = chars[i + 1..i + 1 + end].iter().collect();
                    push!(true);
                    i += end + 2;
                    continue;
                }
            }
            '*' | '_' => {
                // `_` inside a word (snake_case) stays text.
                let word_inside = c == '_'
                    && i > 0
                    && chars[i - 1].is_alphanumeric()
                    && next.is_some_and(char::is_alphanumeric);
                if !word_inside {
                    push!(false);
                    if next == Some(c) {
                        bold = !bold;
                        i += 2;
                    } else {
                        italic = !italic;
                        i += 1;
                    }
                    continue;
                }
            }
            '!' | '[' => {
                let open = if c == '!' && next == Some('[') {
                    i + 1
                } else {
                    i
                };
                if chars[open] == '['
                    && let Some((label, url, end)) = bracket_link(&chars, open)
                {
                    push!(false);
                    let label = if label.is_empty() && c == '!' {
                        "image".to_owned()
                    } else {
                        label
                    };
                    let shown = if c == '!' {
                        format!("[{label}]")
                    } else {
                        label
                    };
                    let url = url.split_whitespace().next().unwrap_or("").to_owned();
                    out.push(Span {
                        text: shown,
                        bold,
                        italic,
                        code: false,
                        link: (!url.is_empty()).then_some(url),
                    });
                    i = end;
                    continue;
                }
            }
            '<' => {
                if let Some(end) = chars[i..].iter().position(|c| *c == '>') {
                    let tag: String = chars[i + 1..i + end].iter().collect();
                    let lower = tag.trim().to_ascii_lowercase();
                    if lower.starts_with("http://") || lower.starts_with("https://") {
                        push!(false);
                        out.push(Span {
                            text: tag.trim().to_owned(),
                            bold,
                            italic,
                            code: false,
                            link: Some(tag.trim().to_owned()),
                        });
                    } else if lower.starts_with("a ") {
                        push!(false);
                        link = attr(&tag, "href");
                    } else if lower == "/a" {
                        push!(false);
                        link = None;
                    } else if lower.starts_with("br")
                        || lower == "/p"
                        || lower == "/h1"
                        || lower == "/h2"
                        || lower == "/h3"
                    {
                        text.push(' ');
                    } else if lower.starts_with("img") {
                        // Pictures aren't drawn; their alt text isn't worth a
                        // run.
                    }
                    if lower.starts_with('/')
                        || lower
                            .chars()
                            .next()
                            .is_some_and(|c| c.is_ascii_alphabetic() || c == '!')
                        || lower.starts_with("http")
                    {
                        i += end + 1;
                        continue;
                    }
                }
            }
            _ => {}
        }
        if c == 'h' && link.is_none() && starts_with_at(&chars, i, "http") {
            let url: String = chars[i..]
                .iter()
                .take_while(|c| !c.is_whitespace() && **c != ')' && **c != '<')
                .collect();
            if url.starts_with("http://") || url.starts_with("https://") {
                push!(false);
                let n = url.chars().count();
                out.push(Span {
                    text: url.clone(),
                    bold,
                    italic,
                    code: false,
                    link: Some(url),
                });
                i += n;
                continue;
            }
        }
        text.push(c);
        i += 1;
    }
    push!(false);
    // Collapse the whitespace of text runs and trim the ends.
    for span in &mut out {
        if !span.code {
            span.text = collapse_spaces(&span.text);
        }
    }
    out.retain(|s| !s.text.is_empty());
    if let Some(first) = out.first_mut() {
        first.text = first.text.trim_start().to_owned();
    }
    if let Some(last) = out.last_mut() {
        last.text = last.text.trim_end().to_owned();
    }
    out.retain(|s| !s.text.is_empty());
    out
}

fn starts_with_at(chars: &[char], at: usize, pat: &str) -> bool {
    pat.chars()
        .enumerate()
        .all(|(k, p)| chars.get(at + k) == Some(&p))
}

fn collapse_spaces(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = false;
    for c in s.chars() {
        let space = c.is_whitespace();
        if !(space && prev_space) {
            out.push(if space { ' ' } else { c });
        }
        prev_space = space;
    }
    out
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let at = lower.find(&format!("{name}="))? + name.len() + 1;
    let rest = &tag[at..];
    let quote = rest.chars().next()?;
    if quote == '"' || quote == '\'' {
        let inner = &rest[1..];
        Some(inner[..inner.find(quote)?].to_owned())
    } else {
        Some(rest.split_whitespace().next()?.to_owned())
    }
}

/// `[label](url)` at `open`: its label, url and the index past it.
fn bracket_link(chars: &[char], open: usize) -> Option<(String, String, usize)> {
    let mut depth = 0;
    let mut close = None;
    for (k, c) in chars.iter().enumerate().skip(open) {
        match c {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(k);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    if chars.get(close + 1) != Some(&'(') {
        return None;
    }
    let mut parens = 0;
    for k in close + 1..chars.len() {
        match chars[k] {
            '(' => parens += 1,
            ')' => {
                parens -= 1;
                if parens == 0 {
                    let label: String = chars[open + 1..close].iter().collect();
                    let url: String = chars[close + 2..k].iter().collect();
                    return Some((strip_inline_marks(&label), url, k + 1));
                }
            }
            _ => {}
        }
    }
    None
}

fn strip_inline_marks(s: &str) -> String {
    inline(s)
        .iter()
        .map(|s| s.text.as_str())
        .collect::<Vec<_>>()
        .join("")
}

/// Only http(s) links ever open.
pub(crate) fn openable(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://"))
        && !url.chars().any(char::is_control)
}

/// One word of a wrapped line.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Run {
    pub x: f32,
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub link: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Line {
    /// 0 for body text, 1 to 3 for heading sizes.
    pub heading: u8,
    pub rule: bool,
    pub quote: bool,
    pub runs: Vec<Run>,
    /// Space above this line, in lines.
    pub gap: f32,
}

/// The lines of `blocks` wrapped to `width`; `measure` gives a text's width,
/// and a bold glyph is `bold_extra` wider than a plain one.
pub(crate) fn layout(
    blocks: &[Block],
    width: f32,
    bold_extra: f32,
    measure: &dyn Fn(&str) -> f32,
) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    let space = measure(" ");
    for block in blocks {
        let first = lines.len();
        match block {
            Block::Heading(level, spans) => wrap(
                &mut lines,
                spans,
                0.0,
                width,
                space,
                bold_extra,
                measure,
                (*level).min(3),
                false,
                None,
            ),
            Block::Paragraph(spans) => wrap(
                &mut lines, spans, 0.0, width, space, bold_extra, measure, 0, false, None,
            ),
            Block::Quote(spans) => wrap(
                &mut lines,
                spans,
                measure("| "),
                width,
                space,
                bold_extra,
                measure,
                0,
                true,
                None,
            ),
            Block::Item {
                depth,
                number,
                spans,
            } => {
                let indent = f32::from(*depth) * 2.0 * space.max(2.0) + measure("- ");
                let bullet = number.map_or_else(|| "-".to_owned(), |n| format!("{n}."));
                wrap(
                    &mut lines,
                    spans,
                    indent,
                    width,
                    space,
                    bold_extra,
                    measure,
                    0,
                    false,
                    Some((bullet, indent - measure("- "))),
                );
            }
            Block::Code(text) => {
                for line in text.lines().take(60) {
                    lines.push(Line {
                        heading: 0,
                        rule: false,
                        quote: false,
                        runs: vec![Run {
                            x: space * 2.0,
                            text: line.to_owned(),
                            bold: false,
                            italic: false,
                            code: true,
                            link: None,
                        }],
                        gap: 0.0,
                    });
                }
            }
            Block::Rule => lines.push(Line {
                heading: 0,
                rule: true,
                quote: false,
                runs: Vec::new(),
                gap: 0.0,
            }),
        }
        if let Some(line) = lines.get_mut(first) {
            let in_list = matches!(block, Block::Item { .. });
            let after_item = first > 0 && in_list;
            line.gap = if first == 0 || after_item {
                0.0
            } else if line.heading > 0 {
                0.7
            } else {
                0.5
            };
        }
    }
    lines
}

#[allow(clippy::too_many_arguments)]
fn wrap(
    lines: &mut Vec<Line>,
    spans: &[Span],
    indent: f32,
    width: f32,
    space: f32,
    bold_extra: f32,
    measure: &dyn Fn(&str) -> f32,
    heading: u8,
    quote: bool,
    bullet: Option<(String, f32)>,
) {
    let mut cur = Line {
        heading,
        rule: false,
        quote,
        runs: Vec::new(),
        gap: 0.0,
    };
    let mut x = indent;
    if let Some((mark, at)) = bullet {
        cur.runs.push(Run {
            x: at,
            text: mark,
            bold: false,
            italic: false,
            code: false,
            link: None,
        });
    }
    for span in spans {
        for (n, word) in span.text.split(' ').enumerate() {
            if word.is_empty() {
                continue;
            }
            let bold = span.bold || heading > 0;
            let w = measure(word)
                + if bold {
                    word.chars().count() as f32 * bold_extra
                } else {
                    0.0
                };
            let needs_space =
                x > indent && (n > 0 || span.text.starts_with(' ') || !cur.runs.is_empty());
            let gap = if needs_space { space } else { 0.0 };
            if x + gap + w > width && x > indent {
                lines.push(std::mem::replace(
                    &mut cur,
                    Line {
                        heading,
                        rule: false,
                        quote,
                        runs: Vec::new(),
                        gap: 0.0,
                    },
                ));
                x = indent;
            } else {
                x += gap;
            }
            cur.runs.push(Run {
                x,
                text: word.to_owned(),
                bold,
                italic: span.italic,
                code: span.code,
                link: span.link.clone(),
            });
            x += w;
        }
    }
    if !cur.runs.is_empty() || lines.is_empty() {
        lines.push(cur);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(spans: &[Span]) -> String {
        spans.iter().map(|s| s.text.as_str()).collect()
    }

    #[test]
    fn headings_paragraphs_and_lists() {
        let blocks = parse(
            "# Title\n\nSome text\nover two lines.\n\n- one\n- two\n  - nested\n1. first\n\n---\n> quoted",
        );
        assert!(matches!(&blocks[0], Block::Heading(1, s) if text(s) == "Title"));
        assert!(
            matches!(&blocks[1], Block::Paragraph(s) if text(s) == "Some text over two lines.")
        );
        assert!(matches!(
            &blocks[2],
            Block::Item {
                depth: 0,
                number: None,
                ..
            }
        ));
        assert!(matches!(&blocks[4], Block::Item { depth: 1, .. }));
        assert!(matches!(
            &blocks[5],
            Block::Item {
                number: Some(1),
                ..
            }
        ));
        assert!(matches!(&blocks[6], Block::Rule));
        assert!(matches!(&blocks[7], Block::Quote(s) if text(s) == "quoted"));
    }

    #[test]
    fn bold_italic_and_code() {
        let spans = inline("a **bold** and *it* and `x_y` and snake_case_word");
        let bold: Vec<_> = spans
            .iter()
            .filter(|s| s.bold)
            .map(|s| s.text.as_str())
            .collect();
        let italic: Vec<_> = spans
            .iter()
            .filter(|s| s.italic)
            .map(|s| s.text.as_str())
            .collect();
        assert_eq!(bold, ["bold"]);
        assert_eq!(italic, ["it"]);
        assert!(spans.iter().any(|s| s.code && s.text == "x_y"));
        assert!(text(&spans).ends_with("snake_case_word"));
    }

    #[test]
    fn links_keep_their_url_and_html_is_dropped() {
        let spans = inline(
            "see [the **site**](https://example.com/a) <b>now</b> or <a href=\"https://b.example\">here</a>.",
        );
        let links: Vec<_> = spans.iter().filter_map(|s| s.link.as_deref()).collect();
        assert_eq!(links, ["https://example.com/a", "https://b.example"]);
        assert_eq!(text(&spans), "see the site now or here.");
        let image = inline("![shot](https://cdn.modrinth.com/a.png)");
        assert_eq!(image[0].text, "[shot]");
    }

    #[test]
    fn bare_urls_become_links() {
        let spans = inline("go to https://modrinth.com/x now");
        assert!(
            spans
                .iter()
                .any(|s| s.link.as_deref() == Some("https://modrinth.com/x"))
        );
    }

    #[test]
    fn only_web_links_open() {
        assert!(openable("https://modrinth.com"));
        assert!(openable("http://example.com"));
        assert!(!openable("file:///etc/passwd"));
        assert!(!openable("javascript:alert(1)"));
        assert!(!openable("ms-msdt:/x"));
        assert!(!openable("https://a.example/\u{7}"));
    }

    #[test]
    fn code_fences_are_kept_verbatim() {
        let blocks = parse("```\nlet a = *1*;\n```\nafter");
        assert!(matches!(&blocks[0], Block::Code(c) if c == "let a = *1*;"));
        assert!(matches!(&blocks[1], Block::Paragraph(_)));
    }

    #[test]
    fn layout_wraps_to_the_width() {
        let blocks = parse("one two three four five six");
        let lines = layout(&blocks, 70.0, 0.0, &|s| s.chars().count() as f32 * 6.0);
        assert!(lines.len() >= 2);
        for line in &lines {
            let end = line
                .runs
                .last()
                .map(|r| r.x + r.text.chars().count() as f32 * 6.0)
                .unwrap();
            assert!(end <= 70.0, "{end}");
        }
        let words: Vec<_> = lines
            .iter()
            .flat_map(|l| l.runs.iter().map(|r| r.text.as_str()))
            .collect();
        assert_eq!(words, ["one", "two", "three", "four", "five", "six"]);
    }

    #[test]
    fn headings_are_bold_and_list_items_get_a_bullet() {
        let lines = layout(&parse("## Head\n\n- item"), 200.0, 0.0, &|s| {
            s.chars().count() as f32 * 6.0
        });
        assert_eq!(lines[0].heading, 2);
        assert!(lines[0].runs[0].bold);
        assert_eq!(lines[1].runs[0].text, "-");
        assert!(lines[1].runs[1].x > lines[1].runs[0].x);
    }

    #[test]
    fn rubbish_does_not_panic() {
        for s in [
            "[", "![", "[a](", "**", "`", "<", "<a href=", "\\", "[a]((b)", "<<>>", "https://", "_",
        ] {
            let _ = parse(s);
            let _ = layout(&parse(s), 10.0, 1.0, &|s| s.len() as f32);
        }
    }
}
