//! A page as Markdown, to paste anywhere: headings, lists and to-dos, quotes, code fences,
//! tables, images and equations as GitHub reads them, with bold, italic, code, strikethrough
//! and links inside a line.

use crate::notion::{Atom, Block, BlockKind, Body, Doc, Icon, Text};

/// Page `d` as Markdown: its title as a heading, then its properties and blocks.
pub fn page(d: &Doc) -> String {
    let mut out = String::new();
    let icon = match &d.icon {
        Icon::Emoji(e) => format!("{e} "),
        Icon::None => String::new(),
    };
    out.push_str(&format!("# {icon}{}\n\n", d.title.trim()));
    match &d.body {
        Body::Page { props, blocks } => {
            for (name, cell) in props.iter().filter(|(_, c)| !c.text.trim().is_empty()) {
                out.push_str(&format!("- **{name}:** {}\n", cell.text.trim()));
            }
            if props.iter().any(|(_, c)| !c.text.trim().is_empty()) {
                out.push('\n');
            }
            blocks_md(blocks, 0, &mut out);
        }
        Body::Database { columns, rows, .. } => {
            let head: Vec<&str> = columns.iter().map(|c| c.name.as_str()).collect();
            let body: Vec<Vec<String>> = rows
                .iter()
                .map(|r| {
                    (0..columns.len())
                        .map(|i| match r.cells.get(i) {
                            _ if i == 0 => r.title.clone(),
                            Some(c) if c.check == Some(true) => "✓".to_owned(),
                            Some(c) => c.text.clone(),
                            None => String::new(),
                        })
                        .collect()
                })
                .collect();
            table_md(
                &head.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>(),
                &body,
                &mut out,
            );
        }
    }
    while out.ends_with("\n\n") {
        out.pop();
    }
    out
}

fn blocks_md(blocks: &[Block], depth: usize, out: &mut String) {
    let pad = "  ".repeat(depth);
    let mut number = 0;
    for (i, b) in blocks.iter().enumerate() {
        number = if matches!(b.kind, BlockKind::Numbered(_)) {
            number + 1
        } else {
            0
        };
        let list = matches!(
            b.kind,
            BlockKind::Bulleted(_)
                | BlockKind::Numbered(_)
                | BlockKind::Todo { .. }
                | BlockKind::Toggle(_)
        );
        let next_list = blocks.get(i + 1).is_some_and(|n| {
            matches!(
                n.kind,
                BlockKind::Bulleted(_)
                    | BlockKind::Numbered(_)
                    | BlockKind::Todo { .. }
                    | BlockKind::Toggle(_)
            )
        });
        let gap = if list && next_list { "\n" } else { "\n\n" };
        match &b.kind {
            BlockKind::Paragraph(t) => {
                if !t.is_empty() {
                    out.push_str(&format!("{pad}{}{gap}", inline(t)));
                }
            }
            BlockKind::Heading { level, text, .. } => {
                out.push_str(&format!(
                    "{pad}{} {}\n\n",
                    "#".repeat(usize::from(*level) + 1),
                    inline(text)
                ));
            }
            BlockKind::Bulleted(t) | BlockKind::Toggle(t) => {
                out.push_str(&format!("{pad}- {}{gap}", inline(t)));
            }
            BlockKind::Numbered(t) => out.push_str(&format!("{pad}{number}. {}{gap}", inline(t))),
            BlockKind::Todo { text, checked } => out.push_str(&format!(
                "{pad}- [{}] {}{gap}",
                if *checked { "x" } else { " " },
                inline(text)
            )),
            BlockKind::Quote(t) => {
                for line in inline(t).lines() {
                    out.push_str(&format!("{pad}> {line}\n"));
                }
                out.push('\n');
            }
            BlockKind::Callout { icon, text } => {
                let lead = match icon {
                    Icon::Emoji(e) => format!("{e} "),
                    Icon::None => String::new(),
                };
                out.push_str(&format!("{pad}> {lead}{}\n\n", inline(text)));
            }
            BlockKind::Code { code, language } => {
                let lang = if language == "plain text" {
                    ""
                } else {
                    language.as_str()
                };
                out.push_str(&format!("{pad}```{lang}\n"));
                for line in code.lines() {
                    out.push_str(&format!("{pad}{line}\n"));
                }
                out.push_str(&format!("{pad}```\n\n"));
            }
            BlockKind::Equation(e) => out.push_str(&format!("{pad}$$\n{pad}{e}\n{pad}$$\n\n")),
            BlockKind::Divider => out.push_str(&format!("{pad}---\n\n")),
            BlockKind::Image { url, caption } => {
                out.push_str(&format!("{pad}![{caption}]({url})\n\n"));
            }
            BlockKind::Link { label, url, .. } => {
                out.push_str(&format!("{pad}[{label}]({url})\n\n"));
            }
            BlockKind::ChildPage(title) | BlockKind::ChildDatabase(title) => {
                out.push_str(&format!("{pad}**{}**\n\n", title.trim()));
            }
            BlockKind::Table { header_row } => {
                let rows: Vec<Vec<String>> = b
                    .children
                    .iter()
                    .filter_map(|r| match &r.kind {
                        BlockKind::TableRow(cells) => Some(cells.iter().map(inline).collect()),
                        _ => None,
                    })
                    .collect();
                if let Some((first, rest)) = rows.split_first() {
                    if *header_row {
                        table_md(first, rest, out);
                    } else {
                        let blank = vec![String::new(); first.len()];
                        table_md(&blank, &rows, out);
                    }
                }
                continue;
            }
            BlockKind::Columns | BlockKind::Column | BlockKind::Synced => {
                blocks_md(&b.children, depth, out);
                continue;
            }
            BlockKind::TableRow(_)
            | BlockKind::LinkToPage { .. }
            | BlockKind::TableOfContents
            | BlockKind::Breadcrumb
            | BlockKind::Unsupported(_) => {}
        }
        if !b.children.is_empty() {
            blocks_md(&b.children, depth + 1, out);
        }
    }
}

fn table_md(head: &[String], rows: &[Vec<String>], out: &mut String) {
    let cell = |s: &str| s.replace('|', "\\|").replace('\n', " ");
    out.push_str(&format!(
        "| {} |\n",
        head.iter().map(|h| cell(h)).collect::<Vec<_>>().join(" | ")
    ));
    out.push_str(&format!("|{}\n", " --- |".repeat(head.len())));
    for r in rows {
        out.push_str(&format!(
            "| {} |\n",
            r.iter().map(|c| cell(c)).collect::<Vec<_>>().join(" | ")
        ));
    }
    out.push('\n');
}

/// A line's runs in Markdown: marks around the words (not their spaces), links and equations.
pub fn inline(t: &Text) -> String {
    let mut out = String::new();
    for r in &t.0 {
        if let Some(Atom::Equation(e)) = &r.atom {
            out.push_str(&format!("${e}$"));
            continue;
        }
        let body = r.text.trim();
        if body.is_empty() {
            out.push_str(&r.text);
            continue;
        }
        let lead = &r.text[..r.text.len() - r.text.trim_start().len()];
        let trail = &r.text[r.text.trim_end().len()..];
        let mut s = if r.code {
            format!("`{body}`")
        } else {
            body.to_owned()
        };
        if r.bold {
            s = format!("**{s}**");
        }
        if r.italic {
            s = format!("_{s}_");
        }
        if r.strike {
            s = format!("~~{s}~~");
        }
        if let Some(h) = &r.href {
            s = format!("[{s}]({h})");
        }
        out.push_str(lead);
        out.push_str(&s);
        out.push_str(trail);
    }
    out
}
