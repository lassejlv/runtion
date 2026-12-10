//! A database as a table: filter, sort by any column, open a row, add a row.

use rune::{Cursor, El, Tx, col, el, icon, row, spacer, text, text_input};
use rune_kit::{Button, ButtonVariant};

use crate::App;
use crate::blocks::{cell, database_header};
use crate::icons;
use crate::notion::{Body, Doc, Icon as PageIcon, Row, natural_key};
use crate::view::{GUTTER, Look, READING_W};

/// The rows the table shows: those holding every word of the filter, in the chosen order.
pub fn visible_rows<'a>(
    rows: &'a [Row],
    filter: &str,
    sort: Option<(usize, bool)>,
) -> Vec<&'a Row> {
    let words: Vec<String> = filter.split_whitespace().map(str::to_lowercase).collect();
    let mut v: Vec<&Row> = rows
        .iter()
        .filter(|r| {
            let hay = std::iter::once(r.title.to_lowercase())
                .chain(r.cells.iter().map(|c| c.text.to_lowercase()))
                .collect::<Vec<_>>()
                .join(" ");
            words.iter().all(|w| hay.contains(w))
        })
        .collect();
    if let Some((col, asc)) = sort {
        v.sort_by(|a, b| {
            let key = |r: &Row| {
                r.cells.get(col).map(|c| match c.check {
                    Some(on) => {
                        if on {
                            "1".to_owned()
                        } else {
                            "0".to_owned()
                        }
                    }
                    None => natural_key(&c.text),
                })
            };
            let o = key(a).cmp(&key(b));
            if asc { o } else { o.reverse() }
        });
    }
    v
}

pub fn database(s: &App, d: &Doc, look: &Look) -> El {
    let k = &look.k;
    let Body::Database { columns, rows } = &d.body else {
        return el();
    };
    let shown = visible_rows(rows, &s.db.filter, s.db.sort);
    let count = match (shown.len(), rows.len()) {
        (n, total) if n != total => format!("{n} of {total}"),
        (1, _) => "1 page".to_owned(),
        (n, _) => format!("{n} pages"),
    };
    let filter = row()
        .key("db-filter")
        .w(260.0)
        .h(32.0)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .radius(10.0)
        .continuous_corners()
        .fill(look.wash())
        .child(icon(&icons::FILTER, 14.0).color(look.muted()))
        .child(
            text_input(&s.db_filter, look.style(14.0, 20.0, 400.0))
                .key("db-filter-input")
                .grow(1.0)
                .min_w(0.0)
                .single_line()
                .color(look.text())
                .caret(look.fg(1.0), look.fg(0.18))
                .placeholder("Filter", look.faint())
                .label("Filter rows")
                .on_edit(|s: &mut App| &mut s.db_filter)
                .on_submit(|s: &mut App, _: &mut Tx| s.db.filter.clone_from(&s.db_filter.text))
                .on_escape(|s: &mut App, _: &mut Tx| {
                    s.db_filter.clear();
                    s.db.filter.clear();
                }),
        );
    let bar = row()
        .key("db-bar")
        .w_full()
        .gap(10.0)
        .center_y()
        .child(filter)
        .child(
            text(count)
                .key("db-count")
                .font(k.ty.ui)
                .color(look.muted()),
        )
        .child(spacer())
        .child(
            Button::new("New")
                .variant(ButtonVariant::Contrast)
                .icon(&icons::PLUS)
                .on_press(|s: &mut App, tx: &mut Tx| s.new_page(tx))
                .build(k)
                .key("db-new"),
        );

    let width = |i: usize| if i == 0 { (2.4, 220.0) } else { (1.0, 120.0) };
    let mut head = row()
        .key("db-head")
        .w_full()
        .h(36.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], look.line());
    for (i, c) in columns.iter().enumerate() {
        let (flex, min) = width(i);
        let sorted = s.db.sort.filter(|(col, _)| *col == i).map(|(_, asc)| asc);
        let mut label = row().gap(6.0).center_y().min_w(0.0).child(
            text(c.name.clone())
                .font(look.style(13.0, 18.0, 500.0))
                .color(look.muted())
                .truncate(),
        );
        if let Some(asc) = sorted {
            label = label.child(
                icon(
                    if asc {
                        &icons::SORT_ASCENDING
                    } else {
                        &icons::SORT_DESCENDING
                    },
                    14.0,
                )
                .color(look.muted()),
            );
        }
        head = head.child(
            row()
                .key(format!("db-col-{i}"))
                .grow(flex)
                .min_w(min)
                .h_full()
                .px(12.0)
                .center_y()
                .cursor(Cursor::Pointer)
                .role("button")
                .label(format!("Sort by {}", c.name))
                .hover_fill(look.wash())
                .child(label)
                .on_press(move |s: &mut App| s.sort_by(i)),
        );
    }
    let mut table = col().key("db-rows").w_full().child(head);
    for r in &shown {
        let id = r.id.clone();
        let mut line = row()
            .key(format!("row-{}", r.id))
            .w_full()
            .h(40.0)
            .center_y()
            .border_sides([0.0, 0.0, 1.0, 0.0], look.line())
            .hover_fill(look.wash())
            .cursor(Cursor::Pointer)
            .role("link")
            .label(if r.title.trim().is_empty() {
                "Untitled".to_owned()
            } else {
                r.title.clone()
            })
            .on_press(move |s: &mut App| s.open_row(&id));
        for (i, _) in columns.iter().enumerate() {
            let (flex, min) = width(i);
            let content = if i == 0 {
                let title = if r.title.trim().is_empty() {
                    "Untitled".to_owned()
                } else {
                    r.title.clone()
                };
                let mut name = row().gap(8.0).center_y().min_w(0.0);
                if let PageIcon::Emoji(e) = &r.icon {
                    name = name.child(text(e.clone()).font(look.style(14.0, 20.0, 400.0)));
                }
                name.child(
                    text(title)
                        .font(look.style(14.0, 20.0, 500.0))
                        .color(if r.title.trim().is_empty() {
                            look.faint()
                        } else {
                            look.text()
                        })
                        .truncate(),
                )
            } else {
                row().min_w(0.0).children(
                    r.cells
                        .get(i)
                        .filter(|c| c.check.is_some() || !c.text.trim().is_empty())
                        .map(|c| cell(c, look)),
                )
            };
            line = line.child(
                row()
                    .key(format!("c{i}"))
                    .grow(flex)
                    .min_w(min)
                    .px(12.0)
                    .center_y()
                    .child(content),
            );
        }
        table = table.child(line);
    }
    if shown.is_empty() {
        let msg = if rows.is_empty() {
            "No pages yet"
        } else {
            "No rows match the filter"
        };
        table = table.child(
            row()
                .key("db-empty")
                .w_full()
                .h(44.0)
                .px(12.0)
                .center_y()
                .child(text(msg).font(k.ty.ui).color(look.muted())),
        );
    }
    col()
        .key("doc-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .items_center()
        .child(
            col()
                .key(format!("doc-{}", d.id))
                .w_full()
                .max_w(READING_W + 2.0 * GUTTER + 320.0)
                .px(GUTTER)
                .pt(40.0)
                .pb(120.0)
                .gap(14.0)
                .child(database_header(s, d, look))
                .child(bar)
                .child(table),
        )
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
}
