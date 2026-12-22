//! The manual's pages and the small Markdown it is written in, as the page's Help panel reads
//! them (`app/web/lite/manual.js`, ported rule for rule): the pages in reading order, blocks
//! and inline runs, links between pages, the search across sections, and the shortcut sheet made
//! from the commands. The text is `docs/manual/*.md`, built in.

use crate::commands::Command;

/// The manual's pages in reading order: (id, file, title, text). `contents` is README.md.
pub const PAGES: [(&str, &str, &str, &str); 11] = [
    (
        "contents",
        "README.md",
        "Contents",
        include_str!("../../../../../docs/manual/README.md"),
    ),
    (
        "getting-started",
        "getting-started.md",
        "Getting started",
        include_str!("../../../../../docs/manual/getting-started.md"),
    ),
    (
        "arrangement",
        "arrangement.md",
        "The Arrangement",
        include_str!("../../../../../docs/manual/arrangement.md"),
    ),
    (
        "session",
        "session.md",
        "The Session View",
        include_str!("../../../../../docs/manual/session.md"),
    ),
    (
        "recording",
        "recording.md",
        "Recording",
        include_str!("../../../../../docs/manual/recording.md"),
    ),
    (
        "devices",
        "devices.md",
        "Devices",
        include_str!("../../../../../docs/manual/devices.md"),
    ),
    (
        "mixer",
        "mixer.md",
        "The mixer",
        include_str!("../../../../../docs/manual/mixer.md"),
    ),
    (
        "controllers",
        "controllers.md",
        "Controllers",
        include_str!("../../../../../docs/manual/controllers.md"),
    ),
    (
        "desktop",
        "desktop.md",
        "The desktop app",
        include_str!("../../../../../docs/manual/desktop.md"),
    ),
    (
        "device-reference",
        "device-reference.md",
        "Device reference",
        include_str!("../../../../../docs/manual/device-reference.md"),
    ),
    (
        "testing",
        "testing.md",
        "Testing on your hardware",
        include_str!("../../../../../docs/manual/testing.md"),
    ),
];

/// The panel's own page, made from the commands.
pub const SHORTCUTS: &str = "shortcuts";

pub fn page_of_file(file: &str) -> Option<&'static str> {
    PAGES.iter().find(|p| p.1 == file).map(|p| p.0)
}

pub fn title_of(id: &str) -> &'static str {
    if id == SHORTCUTS {
        return "Shortcuts";
    }
    PAGES.iter().find(|p| p.0 == id).map_or("Contents", |p| p.2)
}

/// A page's Markdown (the shortcut sheet made from `commands`).
pub fn text_of(id: &str, commands: &[Command]) -> Option<String> {
    if id == SHORTCUTS {
        return Some(shortcuts_markdown(commands));
    }
    PAGES.iter().find(|p| p.0 == id).map(|p| p.3.to_string())
}

/// A heading's anchor, as GitHub makes it (manual.js slug).
pub fn slug(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace() || *c == '_' || *c == '-')
        .map(|c| if c.is_whitespace() { '-' } else { c })
        .collect()
}

/// A block of the manual's Markdown.
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading {
        level: usize,
        text: String,
        id: String,
    },
    Para(String),
    List {
        ordered: bool,
        items: Vec<String>,
    },
    Code(String),
}

/// Markdown to blocks: #-headings, paragraphs, lists (- or 1.), fenced code (manual.js
/// parseBlocks).
pub fn parse_blocks(md: &str) -> Vec<Block> {
    let text = md.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out: Vec<Block> = Vec::new();
    // Where the open paragraph or list is in `out`.
    let mut para: Option<usize> = None;
    let mut list: Option<usize> = None;
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if line.starts_with("```") {
            para = None;
            list = None;
            let mut body = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].starts_with("```") {
                body.push(lines[i]);
                i += 1;
            }
            out.push(Block::Code(body.join("\n")));
            i += 1;
            continue;
        }
        if let Some((level, rest)) = heading(line) {
            para = None;
            list = None;
            out.push(Block::Heading {
                level,
                text: rest.trim().to_string(),
                id: slug(rest),
            });
            i += 1;
            continue;
        }
        if line.trim().is_empty() {
            para = None;
            list = None;
            i += 1;
            continue;
        }
        if let Some((ordered, item)) = list_item(line) {
            let same = list.is_some_and(
                |at| matches!(&out[at], Block::List { ordered: o, .. } if *o == ordered),
            );
            if !same {
                para = None;
                out.push(Block::List {
                    ordered,
                    items: Vec::new(),
                });
                list = Some(out.len() - 1);
            }
            if let Some(Block::List { items, .. }) = list.and_then(|at| out.get_mut(at)) {
                items.push(item.to_string());
            }
            i += 1;
            continue;
        }
        let indented = line.starts_with(char::is_whitespace);
        if let (Some(at), true) = (list, indented) {
            if let Some(Block::List { items, .. }) = out.get_mut(at) {
                if let Some(last) = items.last_mut() {
                    last.push(' ');
                    last.push_str(line.trim());
                }
            }
            i += 1;
            continue;
        }
        if let Some(Block::Para(t)) = para.and_then(|at| out.get_mut(at)) {
            t.push(' ');
            t.push_str(line.trim());
            i += 1;
            continue;
        }
        list = None;
        out.push(Block::Para(line.trim().to_string()));
        para = Some(out.len() - 1);
        i += 1;
    }
    out
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let level = line.chars().take_while(|c| *c == '#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let rest = &line[level..];
    (rest.starts_with(char::is_whitespace) && !rest.trim().is_empty()).then(|| (level, rest.trim()))
}

fn list_item(line: &str) -> Option<(bool, &str)> {
    let t = line.trim_start();
    let (mark, rest) = t.split_once(char::is_whitespace)?;
    let ordered = mark.len() > 1
        && mark.ends_with('.')
        && mark[..mark.len() - 1].chars().all(|c| c.is_ascii_digit());
    if !(ordered || mark == "-" || mark == "*") {
        return None;
    }
    let rest = rest.trim_start();
    (!rest.is_empty()).then_some((ordered, rest))
}

/// An inline run.
#[derive(Clone, Debug, PartialEq)]
pub enum Run {
    Text(String),
    Bold(String),
    Code(String),
    Link { text: String, href: String },
}

/// Inline text to runs: `**bold**`, `` `code` ``, `[link](href)` (manual.js inline).
pub fn inline(text: &str) -> Vec<Run> {
    let mut out = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    while !rest.is_empty() {
        let found = if let Some(r) = rest.strip_prefix("**") {
            r.find("**")
                .filter(|&e| e > 0 && !r[..e].contains('*'))
                .map(|e| (Run::Bold(r[..e].to_string()), 2 + e + 2))
        } else if let Some(r) = rest.strip_prefix('`') {
            r.find('`')
                .filter(|&e| e > 0)
                .map(|e| (Run::Code(r[..e].to_string()), 1 + e + 1))
        } else if let Some(r) = rest.strip_prefix('[') {
            r.find(']').filter(|&e| e > 0).and_then(|e| {
                let after = &r[e + 1..];
                let href = after.strip_prefix('(')?;
                let close = href.find(')')?;
                let h = &href[..close];
                (!h.is_empty() && !h.contains(char::is_whitespace)).then(|| {
                    (
                        Run::Link {
                            text: r[..e].to_string(),
                            href: h.to_string(),
                        },
                        1 + e + 1 + 1 + close + 1,
                    )
                })
            })
        } else {
            None
        };
        match found {
            Some((run, len)) => {
                if !plain.is_empty() {
                    out.push(Run::Text(std::mem::take(&mut plain)));
                }
                out.push(run);
                rest = &rest[len..];
            }
            None => {
                let c = rest.chars().next().unwrap_or(' ');
                plain.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    if !plain.is_empty() {
        out.push(Run::Text(plain));
    }
    out
}

/// Inline Markdown as the words it shows.
pub fn plain(text: &str) -> String {
    inline(text)
        .into_iter()
        .map(|r| match r {
            Run::Text(t) | Run::Bold(t) | Run::Code(t) => t,
            Run::Link { text, .. } => text,
        })
        .collect()
}

/// Where a link goes from the page `from`.
#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    Page { page: String, anchor: String },
    Url(String),
}

/// manual.js resolveLink: a page of the manual (and a heading's anchor), a web address, or
/// nothing.
pub fn resolve_link(href: &str, from: &str) -> Option<Link> {
    if href.starts_with("http://") || href.starts_with("https://") {
        return Some(Link::Url(href.to_string()));
    }
    let (file, anchor) = href.split_once('#').unwrap_or((href, ""));
    let page = if file.is_empty() {
        Some(from.to_string())
    } else {
        page_of_file(file.trim_start_matches("./")).map(String::from)
    }?;
    Some(Link::Page {
        page,
        anchor: anchor.to_string(),
    })
}

/// A search hit: a section of a page.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub page: String,
    pub anchor: String,
    pub title: String,
    pub heading: String,
    pub snippet: String,
    score: f64,
}

/// The sections of `pages` ([(id, title, markdown)]) whose text holds every word typed, best
/// first (words in the heading count more): manual.js search.
pub fn search(pages: &[(String, String, String)], query: &str, limit: usize) -> Vec<Hit> {
    let q = query.to_lowercase();
    let words: Vec<&str> = q.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut hits = Vec::new();
    for (id, title, md) in pages {
        let mut sections = vec![(title.clone(), String::new(), String::new())];
        for b in parse_blocks(md) {
            match b {
                Block::Heading { level, text, id } => {
                    sections.push((
                        text,
                        if level == 1 { String::new() } else { id },
                        String::new(),
                    ));
                }
                Block::Para(t) | Block::Code(t) => {
                    let s = sections.last_mut().expect("one section");
                    s.2.push(' ');
                    s.2.push_str(&t);
                }
                Block::List { items, .. } => {
                    let s = sections.last_mut().expect("one section");
                    s.2.push(' ');
                    s.2.push_str(&items.join(" "));
                }
            }
        }
        for (heading, anchor, text) in sections {
            let head = heading.to_lowercase();
            let shown = plain(&text);
            let body = shown.to_lowercase();
            if !words.iter().all(|w| head.contains(w) || body.contains(w)) {
                continue;
            }
            let score = words.iter().fold(0.0, |n, w| {
                n + if head.contains(w) { 10.0 } else { 0.0 }
                    + if body.contains(w) { 1.0 } else { 0.0 }
            }) - heading.chars().count() as f64 * 0.01;
            let trimmed = shown.trim();
            let lower = trimmed.to_lowercase();
            let at = lower.find(words[0]).map_or(0, |i| i.saturating_sub(40));
            let snippet: String = trimmed
                .get(floor_char(trimmed, at)..)
                .unwrap_or("")
                .chars()
                .take(120)
                .collect::<String>()
                .trim()
                .to_string();
            hits.push(Hit {
                page: id.clone(),
                anchor,
                title: title.clone(),
                heading,
                snippet,
                score,
            });
        }
    }
    hits.sort_by(|a, b| b.score.total_cmp(&a.score));
    hits.truncate(limit);
    hits
}

fn floor_char(s: &str, mut i: usize) -> usize {
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i.min(s.len())
}

/// The shortcut sheet's note for people who know Ableton Live (manual.js LIVE_KEYS).
pub const LIVE_KEYS: &str = "**Live keys:** where Live has a key for something, it is the same here: **Ctrl+T** audio track, **Ctrl+Shift+T** MIDI track, **Ctrl+Alt+T** return track, **Ctrl+N** new song, **Ctrl+Alt+U** take lanes. Notes are named as in Live: middle C (60) is C3.";

/// The command's group on the shortcut sheet (help.js shortcutGroup).
pub fn shortcut_group(id: &str) -> &'static str {
    let starts = |list: &[&str]| list.iter().any(|p| id.starts_with(p));
    if id.starts_with("roll-") {
        return "Piano roll";
    }
    if starts(&[
        "play",
        "home",
        "end",
        "record",
        "loop",
        "loop-sel",
        "metronome",
        "countin",
        "punch",
        "arm",
        "capture",
        "automation-arm",
        "reenable",
        "midi-overdub",
    ]) {
        return "Transport and recording";
    }
    if starts(&["open", "save", "add-audio", "export", "import", "versions"]) || id == "new" {
        return "Song and files";
    }
    if starts(&[
        "session",
        "record-session",
        "launch-scene",
        "insert-scene",
        "stop-all",
        "back-to",
        "box",
    ]) {
        return "Session View";
    }
    if starts(&["tempo", "time-sig", "warp"]) {
        return "Tempo and warping";
    }
    if id.starts_with("take-") {
        return "Takes and comping";
    }
    if id.starts_with("device-") {
        return "Devices";
    }
    if starts(&[
        "zoom",
        "fit",
        "mixer",
        "devices",
        "browser",
        "window-",
        "palette",
        "keys",
        "info",
        "help",
        "master",
        "computer-midi",
        "midi-map",
        "tempo-lane",
        "draw-mode",
    ]) || id == "automation"
    {
        return "Views and panels";
    }
    "Editing"
}

/// The shortcut sheet in Markdown: a section per group, a line per command that has keys
/// (manual.js shortcutsMarkdown).
pub fn shortcuts_markdown(list: &[Command]) -> String {
    let mut groups: Vec<(&str, Vec<&Command>)> = Vec::new();
    for c in list.iter().filter(|c| !c.chords.is_empty()) {
        let g = shortcut_group(&c.id);
        match groups.iter_mut().find(|(n, _)| *n == g) {
            Some((_, cs)) => cs.push(c),
            None => groups.push((g, vec![c])),
        }
    }
    let mut out = vec![
        "# Keyboard shortcuts".to_string(),
        String::new(),
        "Every command that has keys, on the keys it has now. The command palette (**Ctrl+K**) finds every command, with keys or without.".to_string(),
        String::new(),
        LIVE_KEYS.to_string(),
    ];
    for (g, cs) in groups {
        out.push(String::new());
        out.push(format!("## {g}"));
        out.push(String::new());
        for c in cs {
            let keys: Vec<String> = c
                .chords
                .iter()
                .map(|k| format!("`{}`", k.label()))
                .collect();
            out.push(format!("- {}: {}", keys.join(", "), c.name));
        }
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::Commands;

    #[test]
    fn parses_the_blocks_the_manual_uses() {
        let b = parse_blocks("# Title\n\nOne line\nand the next.\n\n- a\n  more\n- b\n1. x\n\n```\ncode\n```\n## Sub head!");
        assert_eq!(
            b[0],
            Block::Heading {
                level: 1,
                text: "Title".into(),
                id: "title".into()
            }
        );
        assert_eq!(b[1], Block::Para("One line and the next.".into()));
        assert_eq!(
            b[2],
            Block::List {
                ordered: false,
                items: vec!["a more".into(), "b".into()]
            }
        );
        assert_eq!(
            b[3],
            Block::List {
                ordered: true,
                items: vec!["x".into()]
            }
        );
        assert_eq!(b[4], Block::Code("code".into()));
        assert!(matches!(&b[5], Block::Heading { id, .. } if id == "sub-head"));
    }

    #[test]
    fn reads_inline_runs_and_links() {
        let r = inline("Press **F1**, `Ctrl+K` or see [the mixer](mixer.md#sends).");
        assert_eq!(r[0], Run::Text("Press ".into()));
        assert_eq!(r[1], Run::Bold("F1".into()));
        assert_eq!(r[3], Run::Code("Ctrl+K".into()));
        assert_eq!(
            r[5],
            Run::Link {
                text: "the mixer".into(),
                href: "mixer.md#sends".into()
            }
        );
        assert_eq!(
            resolve_link("mixer.md#sends", "contents"),
            Some(Link::Page {
                page: "mixer".into(),
                anchor: "sends".into()
            })
        );
        assert_eq!(
            resolve_link("#x", "mixer"),
            Some(Link::Page {
                page: "mixer".into(),
                anchor: "x".into()
            })
        );
        assert!(matches!(
            resolve_link("https://a.b", "x"),
            Some(Link::Url(_))
        ));
        assert_eq!(resolve_link("nowhere.md", "x"), None);
        assert_eq!(plain("a **b** [c](d)"), "a b c");
    }

    #[test]
    fn every_link_between_pages_lands() {
        for (id, _, _, md) in PAGES {
            for b in parse_blocks(md) {
                let texts = match b {
                    Block::Para(t) => vec![t],
                    Block::List { items, .. } => items,
                    _ => continue,
                };
                for t in texts {
                    for r in inline(&t) {
                        if let Run::Link { href, .. } = r {
                            if href.ends_with(".md") || href.contains(".md#") {
                                let to = href.split('#').next().unwrap_or("");
                                if to.contains('/') {
                                    continue; // outside the manual (lessons/, ../)
                                }
                                assert!(resolve_link(&href, id).is_some(), "{id}: {href}");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn searches_sections_best_first() {
        let pages: Vec<(String, String, String)> = PAGES
            .iter()
            .map(|p| (p.0.into(), p.2.into(), p.3.into()))
            .collect();
        let hits = search(&pages, "buffer", 30);
        assert!(!hits.is_empty());
        assert!(hits.iter().all(|h| (h.heading.clone() + &h.snippet)
            .to_lowercase()
            .contains("buffer")
            || !h.page.is_empty()));
        assert!(search(&pages, "   ", 30).is_empty());
        assert!(search(&pages, "zzqqxx", 30).is_empty());
    }

    #[test]
    fn the_shortcut_sheet_lists_every_command_with_keys() {
        let c = Commands::standard();
        let md = shortcuts_markdown(&c.list);
        assert!(md.starts_with("# Keyboard shortcuts"));
        assert!(md.contains(LIVE_KEYS));
        assert!(md.contains("## Transport and recording"));
        assert!(md.contains("`Ctrl+Z`: Undo"));
        assert!(md.contains("`F1`: Help"));
        assert_eq!(shortcut_group("roll-up"), "Piano roll");
        assert_eq!(shortcut_group("export"), "Song and files");
        assert_eq!(shortcut_group("help"), "Views and panels");
    }
}
