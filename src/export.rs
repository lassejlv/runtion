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
            let mut shown = false;
            for (name, cell) in props {
                let value = match cell.check {
                    Some(true) => "Yes",
                    Some(false) => "No",
                    None => cell.text.trim(),
                };
                if !value.is_empty() {
                    out.push_str(&format!("- **{name}:** {value}\n"));
                    shown = true;
                }
            }
            if shown {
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
                if url.starts_with("local:") || url.is_empty() {
                    out.push_str(&format!("{pad}[Image pending upload]\n\n"));
                } else {
                    out.push_str(&format!("{pad}![{caption}]({url})\n\n"));
                }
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
            BlockKind::LinkToPage { id, kind } => {
                let label = if *kind == crate::notion::Kind::Database {
                    "Linked database"
                } else {
                    "Linked page"
                };
                let compact = id.replace('-', "");
                let target =
                    if compact.len() == 32 && compact.bytes().all(|c| c.is_ascii_hexdigit()) {
                        &compact
                    } else {
                        id
                    };
                out.push_str(&format!(
                    "{pad}[{label}](https://www.notion.so/{target})\n\n"
                ));
            }
            BlockKind::TableRow(_)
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

/// Take the same values the user can see without committing the editors,
/// moving focus, touching Undo history or sending any writes.
pub fn snapshot<'a>(s: &crate::App, doc: &'a Doc) -> std::borrow::Cow<'a, Doc> {
    use crate::{editor, notion};
    use std::borrow::Cow;
    if s.current.as_ref() != Some(&doc.id)
        || (!s.editing_document() && s.draft.text.trim().is_empty())
    {
        return Cow::Borrowed(doc);
    }
    let mut copy = doc.clone();
    if let Some(title) = &s.title_edit {
        copy.title.clone_from(&title.text);
    }
    let property = s.prop_edit.as_ref();
    match &mut copy.body {
        Body::Page { blocks, props } => {
            if let Some(e) = &s.editing
                && let Some(t) =
                    notion::find_block_mut(blocks, &e.block).and_then(|b| b.kind.text_mut())
            {
                *t = editor::from_edit(&e.edit);
            }
            if let Some(e) = &s.code_edit
                && let Some(b) = notion::find_block_mut(blocks, &e.block)
                && let BlockKind::Code { code, .. } | BlockKind::Equation(code) = &mut b.kind
            {
                code.clone_from(&e.edit.text);
            }
            if let Some(e) = &s.cell_edit
                && let Some(b) = notion::find_block_mut(blocks, &e.row)
                && let BlockKind::TableRow(cells) = &mut b.kind
                && let Some(cell) = cells.get_mut(e.col)
            {
                *cell = editor::from_edit(&e.edit);
            }
            if let Some(e) = property.filter(|e| e.page.as_ref().is_none_or(|id| id == &doc.id))
                && let Some((_, cell)) = props.iter_mut().find(|(name, _)| name == &e.name)
            {
                preview_value(cell, &e.edit.text);
            }
            if !s.draft.text.trim().is_empty() {
                let draft = Block::new("", BlockKind::Paragraph(Text::plain(&s.draft.text)));
                if let Some(path) = s
                    .draft_after
                    .as_ref()
                    .and_then(|id| notion::block_path(blocks, id))
                {
                    let (list, _) = notion::list_at(blocks, &path);
                    list.insert(path[path.len() - 1] + 1, draft);
                } else {
                    blocks.push(draft);
                }
            }
        }
        Body::Database { rows, columns, .. } => {
            if let (Some(id), Some(edit)) = (&s.peek, &s.peek_title)
                && let Some(row) = rows.iter_mut().find(|r| &r.id == id)
            {
                row.title.clone_from(&edit.text);
                if let Some(cell) = row.cells.first_mut() {
                    cell.text.clone_from(&edit.text);
                }
            }
            if let Some(e) = property
                && let Some(index) = columns.iter().position(|c| c.name == e.name)
                && let Some(cell) = rows
                    .iter_mut()
                    .find(|r| e.page.as_ref() == Some(&r.id))
                    .and_then(|r| r.cells.get_mut(index))
            {
                preview_value(cell, &e.edit.text);
            }
        }
    }
    Cow::Owned(copy)
}

fn preview_value(cell: &mut crate::notion::Cell, text: &str) {
    if cell.input() == text {
        return;
    }
    if let Ok(value) = cell.edited_value(text)
        && value.to_json(&cell.kind).is_ok()
    {
        value.apply(cell, &[]);
    } else {
        cell.text = text.to_owned();
    }
}

/// Copy the version the person is looking at, keeping the visible column order,
/// local filters and stacked sorts. Warn about unavailable nested content.
pub fn current(s: &crate::App, doc: &Doc) -> (String, &'static str) {
    let snapshot = snapshot(s, doc);
    let doc = snapshot.as_ref();
    match &doc.body {
        Body::Database {
            columns,
            views,
            rows,
            ..
        } => {
            let active =
                s.db.view
                    .as_ref()
                    .and_then(|id| views.iter().find(|v| v.id == *id))
                    .or_else(|| views.first());
            let visible = crate::database::shown_columns(columns, active);
            let filtered = crate::filters::apply(
                crate::database::visible_rows(rows, &s.db.filter, None),
                &s.live_rules(),
                &s.db.sorts,
            );
            let mut selected = doc.clone();
            if let Body::Database {
                columns: out,
                rows: values,
                ..
            } = &mut selected.body
            {
                *out = visible
                    .iter()
                    .filter_map(|&i| columns.get(i).cloned())
                    .collect();
                *values = filtered
                    .into_iter()
                    .map(|r| crate::notion::Row {
                        cells: visible
                            .iter()
                            .map(|&i| r.cells.get(i).cloned().unwrap_or_default())
                            .collect(),
                        ..r.clone()
                    })
                    .collect();
            }
            (
                page(&selected),
                "Copied the current view’s loaded rows as Markdown",
            )
        }
        Body::Page { blocks, .. } => {
            fn partial(blocks: &[Block]) -> bool {
                blocks.iter().any(|b| {
                    b.unloaded
                        || matches!(&b.kind, BlockKind::Unsupported(_))
                        || matches!(&b.kind, BlockKind::Image {url, ..} if url.is_empty() || url.starts_with("local:"))
                        || partial(&b.children)
                })
            }
            let text = page(doc);
            let message = if partial(blocks) {
                "Copied loaded content only. Some blocks or uploads are unavailable."
            } else {
                "Copied as Markdown"
            };
            (text, message)
        }
    }
}
