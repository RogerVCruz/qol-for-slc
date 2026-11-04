//! In-game guide, parsed from the README so the two can never drift apart.
//!
//! The README part between `<!-- GUIDE:BEGIN -->` and `<!-- GUIDE:END -->`
//! is the guide. `## ` headings are Guide tab sections. The `### ` headings
//! inside the "Getting started" section are the first-run walkthrough pages.

use std::sync::OnceLock;

const README: &str = include_str!("../../../README.md");
const BEGIN: &str = "<!-- GUIDE:BEGIN -->";
const END: &str = "<!-- GUIDE:END -->";
pub const WALKTHROUGH_SECTION: &str = "Getting started";

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Heading(String),
    Para(String),
    Bullet(String),
    Numbered(String, String),
    /// `> ` lines, shown as a highlighted warning.
    Note(String),
}

#[derive(Debug, Clone)]
pub struct Page {
    pub title: String,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone)]
pub struct Section {
    pub title: String,
    pub blocks: Vec<Block>,
    /// `### ` sub-pages; used as walkthrough steps for "Getting started".
    pub pages: Vec<Page>,
    /// Lowercase title and text, for search.
    search_text: String,
}

#[derive(Debug, Clone)]
pub struct Guide {
    pub sections: Vec<Section>,
}

/// The guide bundled into the DLL. Parsed once on first use.
pub fn bundled() -> &'static Guide {
    static GUIDE: OnceLock<Guide> = OnceLock::new();
    GUIDE.get_or_init(|| {
        Guide::from_readme(README).unwrap_or_else(|e| {
            tracing::error!("guide could not be parsed from README: {e}");
            Guide::fallback(&e)
        })
    })
}

impl Guide {
    pub fn from_readme(readme: &str) -> Result<Guide, String> {
        let start = readme.find(BEGIN).ok_or("GUIDE:BEGIN marker not found")? + BEGIN.len();
        let len = readme[start..].find(END).ok_or("GUIDE:END marker not found")?;
        let region = &readme[start..start + len];

        let mut sections = Vec::new();
        let mut current: Option<(String, Vec<&str>)> = None;
        for line in region.lines().map(|l| l.trim_end_matches('\r')) {
            if let Some(title) = line.strip_prefix("## ") {
                if let Some((t, lines)) = current.take() {
                    sections.push(Section::new(t, &lines));
                }
                current = Some((title.trim().to_owned(), Vec::new()));
            } else if let Some((_, lines)) = current.as_mut() {
                lines.push(line);
            }
        }
        if let Some((t, lines)) = current {
            sections.push(Section::new(t, &lines));
        }
        if sections.is_empty() {
            return Err("guide region has no '## ' sections".into());
        }
        Ok(Guide { sections })
    }

    fn fallback(error: &str) -> Guide {
        let text = format!("The guide could not be loaded ({error}). The README next to the DLL has the same content.");
        Guide { sections: vec![Section::new("Guide unavailable".into(), &[text.as_str()])] }
    }

    pub fn section(&self, title: &str) -> Option<&Section> {
        self.sections.iter().find(|s| s.title.eq_ignore_ascii_case(title))
    }

    /// Walkthrough pages, in order. Empty if the section is missing.
    pub fn walkthrough(&self) -> &[Page] {
        self.section(WALKTHROUGH_SECTION).map(|s| s.pages.as_slice()).unwrap_or(&[])
    }

    /// Indices of sections that contain every whitespace-separated word of
    /// `query` (case-insensitive). An empty query matches everything.
    pub fn search(&self, query: &str) -> Vec<usize> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        self.sections
            .iter()
            .enumerate()
            .filter(|(_, s)| words.iter().all(|w| s.search_text.contains(w.as_str())))
            .map(|(i, _)| i)
            .collect()
    }
}

impl Section {
    fn new(title: String, lines: &[&str]) -> Section {
        let blocks = parse_blocks(lines);

        let mut pages = Vec::new();
        let mut page: Option<(String, Vec<&str>)> = None;
        for &line in lines {
            if let Some(t) = line.strip_prefix("### ") {
                if let Some((pt, pl)) = page.take() {
                    pages.push(Page { title: pt, blocks: parse_blocks(&pl) });
                }
                page = Some((plain(t.trim()), Vec::new()));
            } else if let Some((_, pl)) = page.as_mut() {
                pl.push(line);
            }
        }
        if let Some((pt, pl)) = page {
            pages.push(Page { title: pt, blocks: parse_blocks(&pl) });
        }

        let mut search_text = title.to_lowercase();
        for b in &blocks {
            search_text.push('\n');
            search_text.push_str(&block_text(b).to_lowercase());
        }
        Section { title, blocks, pages, search_text }
    }
}

fn block_text(b: &Block) -> &str {
    match b {
        Block::Heading(t) | Block::Para(t) | Block::Bullet(t) | Block::Note(t) => t,
        Block::Numbered(_, t) => t,
    }
}

/// Markdown-lite: headings, bullets, numbered items, `> ` notes and
/// paragraphs (consecutive lines joined). Inline `**` and backticks are dropped.
pub fn parse_blocks(lines: &[&str]) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut para: Vec<String> = Vec::new();
    let mut note: Vec<String> = Vec::new();

    fn flush(buf: &mut Vec<String>, blocks: &mut Vec<Block>, make: fn(String) -> Block) {
        if !buf.is_empty() {
            blocks.push(make(buf.join(" ")));
            buf.clear();
        }
    }

    for raw in lines {
        let line = raw.trim();
        if let Some(q) = line.strip_prefix('>') {
            flush(&mut para, &mut blocks, Block::Para);
            let q = q.trim();
            if !q.is_empty() {
                note.push(plain(q));
            }
            continue;
        }
        flush(&mut note, &mut blocks, Block::Note);

        if line.is_empty() {
            flush(&mut para, &mut blocks, Block::Para);
        } else if let Some(h) = line.strip_prefix("### ").or_else(|| line.strip_prefix("#### ")) {
            flush(&mut para, &mut blocks, Block::Para);
            blocks.push(Block::Heading(plain(h.trim())));
        } else if let Some(b) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            flush(&mut para, &mut blocks, Block::Para);
            blocks.push(Block::Bullet(plain(b.trim())));
        } else if let Some((n, rest)) = numbered(line) {
            flush(&mut para, &mut blocks, Block::Para);
            blocks.push(Block::Numbered(n.to_owned(), plain(rest)));
        } else {
            para.push(plain(line));
        }
    }
    flush(&mut para, &mut blocks, Block::Para);
    flush(&mut note, &mut blocks, Block::Note);
    blocks
}

/// `"12. text"` -> `("12", "text")`.
fn numbered(line: &str) -> Option<(&str, &str)> {
    let (n, rest) = line.split_once(". ")?;
    (!n.is_empty() && n.chars().all(|c| c.is_ascii_digit())).then(|| (n, rest.trim()))
}

/// Drop inline Markdown emphasis and code markers.
pub fn plain(s: &str) -> String {
    s.replace("**", "").replace('`', "")
}

#[cfg(test)]
mod tests {
    use super::*;

    const REQUIRED_SECTIONS: &[&str] = &[
        "About and safety",
        "Getting started",
        "Hotkeys",
        "Menu tabs",
        "Settings file",
        "Troubleshooting",
        "Known limits",
    ];

    fn guide() -> Guide {
        Guide::from_readme(README).expect("bundled README must contain a guide")
    }

    #[test]
    fn readme_has_all_required_sections() {
        let g = guide();
        for title in REQUIRED_SECTIONS {
            let s = g.section(title).unwrap_or_else(|| panic!("README guide is missing '## {title}'"));
            assert!(!s.blocks.is_empty(), "section '{title}' is empty");
        }
    }

    #[test]
    fn walkthrough_has_steps_starting_with_welcome() {
        let g = guide();
        let pages = g.walkthrough();
        assert!(pages.len() >= 3, "walkthrough needs at least 3 steps, has {}", pages.len());
        assert_eq!(pages[0].title, "Welcome");
        assert!(pages.iter().all(|p| !p.blocks.is_empty()), "every walkthrough step needs text");
        assert!(pages.iter().any(|p| p.title.to_lowercase().contains("replay")), "a step must explain how to replay");
    }

    #[test]
    fn safety_warning_is_present_and_plain() {
        let g = guide();
        let about = g.section("About and safety").unwrap();
        let note = about.blocks.iter().find_map(|b| match b {
            Block::Note(t) => Some(t.as_str()),
            _ => None,
        });
        let note = note.expect("About and safety must open with a '> ' warning");
        assert!(note.contains("Seamless Co-op only"));
        assert!(note.contains("Never use it with official online play"));
        assert!(!note.contains("**"), "inline markers are stripped");
    }

    #[test]
    fn search_matches_all_words_case_insensitively() {
        let g = guide();
        let titles = |q: &str| g.search(q).into_iter().map(|i| g.sections[i].title.clone()).collect::<Vec<_>>();
        assert_eq!(titles("").len(), g.sections.len());
        assert!(titles("CRASHES").contains(&"Troubleshooting".to_owned()));
        assert!(titles("log file").contains(&"Settings file".to_owned()));
        assert!(titles("zzzz-not-in-guide").is_empty());
        assert!(titles("crashes zzzz-not-in-guide").is_empty(), "every word must match");
    }

    #[test]
    fn missing_markers_are_an_error() {
        assert!(Guide::from_readme("# Title\n## Section\ntext\n").is_err());
        assert!(Guide::from_readme("<!-- GUIDE:BEGIN -->\n## A\ntext\n").is_err());
        assert!(Guide::from_readme("<!-- GUIDE:BEGIN -->\nno sections\n<!-- GUIDE:END -->").is_err());
    }

    #[test]
    fn blocks_parse_markdown_lite() {
        let lines = ["> **Warning** one", "> two", "", "First line", "second `code` line", "", "- a bullet", "3. third", "### Sub", "tail"];
        let b = parse_blocks(&lines);
        assert_eq!(
            b,
            vec![
                Block::Note("Warning one two".into()),
                Block::Para("First line second code line".into()),
                Block::Bullet("a bullet".into()),
                Block::Numbered("3".into(), "third".into()),
                Block::Heading("Sub".into()),
                Block::Para("tail".into()),
            ]
        );
    }

    #[test]
    fn crlf_readme_parses_the_same() {
        let crlf = README.replace('\n', "\r\n");
        let g = Guide::from_readme(&crlf).unwrap();
        assert_eq!(g.sections.len(), guide().sections.len());
        assert_eq!(g.walkthrough()[0].title, "Welcome");
    }
}
