//! A database as a table: filter, sort by any column, open a row, add a row.

use rune::{Cursor, El, Tx, col, el, icon, row, spacer, text, text_input};
use rune_kit::{Button, ButtonVariant, SegmentedControl};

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

pub fn database(s: &App, d: &Doc, look: &Look, layer: &mut Vec<El>) -> El {
    let k = &look.k;
    let Body::Database {
        columns,
        rows,
        views,
        ..
    } = &d.body
    else {
        return el();
    };
    let view =
        s.db.view
            .as_ref()
            .and_then(|v| views.iter().find(|x| &x.id == v))
            .or(views.first());
    // The columns the view shows, the title first, in the view's order.
    let vis: Vec<usize> = match view.filter(|v| !v.shown.is_empty()) {
        Some(v) => std::iter::once(0)
            .chain(
                v.shown
                    .iter()
                    .filter_map(|id| columns.iter().position(|c| &c.id == id).filter(|&i| i != 0)),
            )
            .collect(),
        None => (0..columns.len()).collect(),
    };
    let view_group = || {
        view.and_then(|v| v.group.as_ref())
            .and_then(|g| columns.iter().position(|c| &c.id == g))
            .or_else(|| group_column(columns))
    };
    let grouped = if s.db.board || view.is_some_and(|v| v.layout == "board") {
        view_group()
    } else {
        None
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
        .children(group_column(columns).filter(|_| views.is_empty()).map(|_| {
            SegmentedControl::new(&["Table", "Board"], Some(usize::from(s.db.board)))
                .label("Layout")
                .on_pick(|s: &mut App, i: usize, _: &mut Tx| s.db.board = i == 1)
                .build(k)
                .key("db-layout")
        }))
        .child(
            Button::new("New")
                .variant(ButtonVariant::Contrast)
                .icon(&icons::PLUS)
                .on_press(|s: &mut App, tx: &mut Tx| s.new_page(tx))
                .build(k)
                .key("db-new"),
        );

    // Fixed column widths, as Notion's table: the title wide, checkboxes narrow, and the table
    // scrolls sideways when it's wider than the page.
    let width = |i: usize| match (i, columns[i].kind.as_str()) {
        (0, _) => 300.0,
        (_, "checkbox") => 110.0,
        _ => 190.0,
    };
    let total: f32 = vis.iter().map(|&i| width(i)).sum();
    let mut head = row()
        .key("db-head")
        .w(total)
        .h(36.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], look.line());
    for &i in &vis {
        let c = &columns[i];
        let w = width(i);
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
                .w(w)
                .shrink_by(0.0)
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
    let mut table = col().key("db-rows").w(total).child(head);
    for r in &shown {
        let id = r.id.clone();
        let mut line = row()
            .key(format!("row-{}", r.id))
            .w(total)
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
        for &i in &vis {
            let content = if i == 0 {
                let title = if r.title.trim().is_empty() {
                    "Untitled".to_owned()
                } else {
                    r.title.clone()
                };
                let mut name = row().w_full().gap(8.0).center_y().min_w(0.0);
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
                        .truncate()
                        .shrink(),
                )
            } else if columns[i].kind == "checkbox" {
                let (rid, on) = (
                    r.id.clone(),
                    r.cells.get(i).and_then(|c| c.check).unwrap_or(false),
                );
                row()
                    .key("tick")
                    .size(28.0, 28.0)
                    .radius(8.0)
                    .center()
                    .hover_fill(look.wash())
                    .role("checkbox")
                    .checked(on)
                    .label(columns[i].name.clone())
                    .child(cell(
                        &crate::notion::Cell {
                            check: Some(on),
                            ..crate::notion::Cell::default()
                        },
                        look,
                    ))
                    .on_press(move |s: &mut App, tx: &mut Tx| s.toggle_cell(&rid, i, tx.clock()))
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
                    .w(width(i))
                    .shrink_by(0.0)
                    .clip_rounded(0.0)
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
                .child(database_header(s, d, look, layer))
                .children((!views.is_empty()).then(|| view_tabs(s, views, view, look)))
                .child(bar)
                .child(match grouped {
                    Some(g) => board(&shown, columns, g, look),
                    None => col()
                        .key("db-table-scroll")
                        .w_full()
                        .child(table)
                        .scroll_x(),
                }),
        )
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
}

/// The database's saved views as tabs, each with its layout's icon; the open one underlined.
fn view_tabs(
    s: &App,
    views: &[crate::notion::View],
    open: Option<&crate::notion::View>,
    look: &Look,
) -> El {
    let k = &look.k;
    let mut tabs = row()
        .key("db-views")
        .w_full()
        .gap(2.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], look.line());
    for v in views {
        let active = open.is_some_and(|o| o.id == v.id);
        let glyph = match v.layout.as_str() {
            "board" => &icons::KANBAN,
            "list" => &icons::LIST,
            "gallery" => &icons::LAYOUT_GRID,
            "calendar" => &icons::CALENDAR,
            _ => &icons::TABLE,
        };
        let id = v.id.clone();
        tabs = tabs.child(
            row()
                .key(format!("view-{}", v.id))
                .h(34.0)
                .px(8.0)
                .gap(6.0)
                .center_y()
                .border_sides(
                    [0.0, 0.0, 2.0, 0.0],
                    if active {
                        look.text()
                    } else {
                        rune::Color::TRANSPARENT
                    },
                )
                .hover_fill(look.wash())
                .cursor(Cursor::Pointer)
                .role("tab")
                .label(v.name.clone())
                .focus_selected(active)
                .child(icon(glyph, 14.0).color(if active { look.text() } else { look.muted() }))
                .child(
                    text(v.name.clone())
                        .font(if active { k.ty.ui_medium } else { k.ty.ui })
                        .color(if active { look.text() } else { look.muted() })
                        .truncate()
                        .max_w(180.0),
                )
                .on_press(move |s: &mut App| s.select_view(&id)),
        );
    }
    if s.view_loading {
        tabs = tabs.child(rune_kit::Spinner::new().size(12.0).build(k).ml(6.0));
    }
    tabs
}

/// The column a board groups by: the first status column, else the first select.
pub fn group_column(columns: &[crate::notion::Column]) -> Option<usize> {
    columns
        .iter()
        .position(|c| c.kind == "status")
        .or_else(|| columns.iter().position(|c| c.kind == "select"))
}

/// The rows as cards in one lane per choice of the grouping column, in Notion's order, with a
/// lane for rows that have none.
fn board(rows: &[&Row], columns: &[crate::notion::Column], g: usize, look: &Look) -> El {
    let col_def = &columns[g];
    let mut lanes: Vec<(String, Option<crate::notion::Tint>)> = col_def.options.clone();
    for r in rows {
        let v = r.cells.get(g).map(|c| c.text.clone()).unwrap_or_default();
        if !v.is_empty() && !lanes.iter().any(|(n, _)| *n == v) {
            lanes.push((v, r.cells.get(g).and_then(|c| c.tint)));
        }
    }
    lanes.push((String::new(), None));
    let mut out = row().key("db-board").w_full().gap(12.0).items_start();
    for (name, tint) in lanes {
        let cards: Vec<&&Row> = rows
            .iter()
            .filter(|r| r.cells.get(g).map_or("", |c| c.text.as_str()) == name)
            .collect();
        if name.is_empty() && cards.is_empty() {
            continue;
        }
        let label = if name.is_empty() {
            format!("No {}", col_def.name.to_lowercase())
        } else {
            name.clone()
        };
        let pill = crate::notion::Cell {
            text: label,
            tint: tint.or(Some(crate::notion::Tint::Gray)),
            ..crate::notion::Cell::default()
        };
        let mut lane = col()
            .key(format!("lane-{name}"))
            .w(260.0)
            .shrink_by(0.0)
            .gap(8.0)
            .padding(8.0)
            .radius(14.0)
            .continuous_corners()
            .fill(look.wash())
            .child(
                row()
                    .h(28.0)
                    .px(4.0)
                    .gap(8.0)
                    .center_y()
                    .child(cell(&pill, look))
                    .child(
                        text(cards.len().to_string())
                            .font(look.style(13.0, 18.0, 400.0))
                            .color(look.faint()),
                    ),
            );
        for r in cards {
            let id = r.id.clone();
            let title = if r.title.trim().is_empty() {
                "Untitled".to_owned()
            } else {
                r.title.clone()
            };
            let mut card = col()
                .key(format!("card-{}", r.id))
                .w_full()
                .padding(12.0)
                .gap(8.0)
                .radius(10.0)
                .continuous_corners()
                .fill(look.fg(if look.dark { 0.06 } else { 0.0 }))
                .border(1.0, look.line())
                .hover_fill(look.selected())
                .cursor(Cursor::Pointer)
                .role("link")
                .label(title.clone())
                .on_press(move |s: &mut App| s.open_row(&id))
                .child(
                    text(title)
                        .font(look.style(14.0, 20.0, 500.0))
                        .color(look.text())
                        .wrap(),
                );
            for (i, c) in r.cells.iter().enumerate() {
                if i == 0
                    || i == g
                    || c.check == Some(false)
                    || (c.check.is_none() && c.text.trim().is_empty())
                {
                    continue;
                }
                card = card.child(row().min_w(0.0).child(cell(c, look)));
            }
            lane = lane.child(card);
        }
        out = out.child(lane);
    }
    col().w_full().child(out).scroll_x()
}
