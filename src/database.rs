//! A database as a table: filter, sort by any column, open a row, add a row.

use notra_ui as nu;
use rune::{Color, Cursor, El, Tx, col, el, icon, row, spacer, text, text_input};
use rune_kit::{
    Button, ButtonVariant, Menu, MenuEntry, MenuItem, Placement, Popover, SegmentedControl,
};

use crate::App;
use crate::blocks::{cell, database_header};
use crate::icons;
use crate::notion::{Body, Column, Doc, Icon as PageIcon, Row, Tint};
use crate::view::page_icon;
use crate::view::{GUTTER, Look, READING_W};
use crate::{MenuAt, filters, schema};

/// The rows holding every word of the search, in the chosen order.
pub fn visible_rows<'a>(
    rows: &'a [Row],
    filter: &str,
    sort: Option<(usize, bool)>,
) -> Vec<&'a Row> {
    let words: Vec<String> = filter.split_whitespace().map(str::to_lowercase).collect();
    let found = rows
        .iter()
        .filter(|r| {
            let hay = std::iter::once(r.title.to_lowercase())
                .chain(r.cells.iter().map(|c| c.text.to_lowercase()))
                .collect::<Vec<_>>()
                .join(" ");
            words.iter().all(|w| hay.contains(w))
        })
        .collect();
    filters::apply(found, &[], sort.as_slice())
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
    let vis = shown_columns(columns, view);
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
    let shown = filters::apply(
        visible_rows(rows, &s.db.filter, None),
        &s.live_rules(),
        &s.db.sorts,
    );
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
        .child(icon(&icons::SEARCH, 14.0).color(look.muted()))
        .child(
            text_input(&s.db_filter, look.style(14.0, 20.0, 400.0))
                .key("db-filter-input")
                .grow(1.0)
                .min_w(0.0)
                .single_line()
                .color(look.text())
                .caret(look.fg(1.0), look.fg(0.18))
                .placeholder("Search", look.faint())
                .label("Search rows")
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
        .child(property_picker(s, columns, Picker::Filter, look, layer))
        .child(property_picker(s, columns, Picker::Sort, look, layer))
        .children(group_column(columns).filter(|_| views.is_empty()).map(|_| {
            nu::SegmentedControl::new("db-layout")
                .label("Layout")
                .option("table", "Table")
                .option("board", "Board")
                .selected(if s.db.board { "board" } else { "table" })
                .on_select(|s: &mut App, id: &str| s.db.board = id == "board")
                .build(&look.t)
        }))
        .child(
            nu::Button::new("New")
                .icon(&icons::PLUS)
                .on_press_tx(|s: &mut App, tx: &mut Tx| s.new_page(tx))
                .build(&look.t)
                .key("db-new"),
        );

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
                .children(
                    (!s.db.rules.is_empty() || !s.db.sorts.is_empty())
                        .then(|| rules_row(s, columns, look, layer)),
                )
                .child(match (grouped, view.map(|v| v.layout.as_str())) {
                    (Some(g), _) => board(s, &shown, columns, g, look),
                    (None, Some("list")) => list(&shown, columns, &vis, look),
                    (None, Some("gallery")) => gallery(&shown, columns, &vis, look),
                    (None, Some("calendar")) => calendar(s, &shown, columns, view, look),
                    _ => col()
                        .key("db-table-scroll")
                        .w_full()
                        .child(table(s, &shown, columns, &vis, true, look, layer).children(
                            shown.is_empty().then(|| {
                                no_rows(
                                    if rows.is_empty() {
                                        "No pages yet"
                                    } else {
                                        "No rows match the filter"
                                    },
                                    look,
                                )
                            }),
                        ))
                        .scroll_x(),
                }),
        )
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
}

/// The columns a view shows, by index: the title first, then the view's own list in its order,
/// then any property newer than that list.
pub fn shown_columns(columns: &[Column], view: Option<&crate::notion::View>) -> Vec<usize> {
    match view.filter(|v| !v.shown.is_empty()) {
        Some(v) => std::iter::once(0)
            .chain(
                v.shown
                    .iter()
                    .filter_map(|id| columns.iter().position(|c| &c.id == id).filter(|&i| i != 0)),
            )
            .chain((1..columns.len()).filter(|&i| {
                let id = &columns[i].id;
                id.is_empty() || !(v.shown.contains(id) || v.hidden.contains(id))
            }))
            .collect(),
        None => (0..columns.len()).collect(),
    }
}

/// Rows as Notion's table draws them: fixed-width columns, the header's menus (when
/// `schema_menus`, for the open database), and values that change in place.
fn table(
    s: &App,
    shown: &[&Row],
    columns: &[Column],
    vis: &[usize],
    schema_menus: bool,
    look: &Look,
    layer: &mut Vec<El>,
) -> El {
    // Fixed column widths, as Notion's table: the title wide, checkboxes narrow, and the table
    // scrolls sideways when it's wider than the page.
    let width = |i: usize| match (i, columns[i].kind.as_str()) {
        (0, _) => 300.0,
        (_, "checkbox") => 110.0,
        _ => 190.0,
    };
    let total: f32 = vis.iter().map(|&i| width(i)).sum();
    let mut head = row().key("db-head").w(total + ADD_W).h(36.0);
    for &i in vis {
        let c = &columns[i];
        let w = width(i);
        let sorted =
            s.db.sorts
                .iter()
                .find(|(col, _)| *col == i)
                .map(|&(_, asc)| asc);
        let mut label = row()
            .gap(6.0)
            .center_y()
            .min_w(0.0)
            .child(icon(kind_icon(&c.kind), 14.0).color(look.faint()))
            .child(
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
        let open = s.menu == Some(MenuAt::Column(i));
        let cell = row()
            .key(format!("db-col-{i}"))
            .w(w)
            .shrink_by(0.0)
            .h_full()
            .px(12.0)
            .center_y()
            .border_sides([0.0, 0.0, 1.0, 0.0], look.line())
            .child(label);
        if !schema_menus {
            head = head.child(cell);
            continue;
        }
        let trigger = cell
            .cursor(Cursor::Pointer)
            .role("button")
            .label(format!("{} property", c.name))
            .hover_fill(look.wash())
            .fill(if open {
                look.wash()
            } else {
                Color::TRANSPARENT
            })
            .on_press(move |s: &mut App, tx: &mut Tx| {
                if open {
                    s.close_column();
                } else {
                    s.open_column(i, tx);
                }
            });
        head = head.child(column_menu(s, i, c, trigger, look, layer));
    }
    if schema_menus {
        head = head.child(add_property_menu(s, look, layer));
    }
    let mut table = col().key("db-rows").w(total + ADD_W).child(head);
    for r in shown {
        let id = r.id.clone();
        let mut line = row()
            .key(format!("row-{}", r.id))
            .w(total)
            .h(40.0)
            .center_y()
            .hover_group()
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
        for &i in vis {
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
                let pid = r.id.clone();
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
                .child(spacer())
                .child(
                    row()
                        .key("peek")
                        .h(22.0)
                        .px(6.0)
                        .gap(4.0)
                        .center_y()
                        .radius(5.0)
                        .border(1.0, look.line())
                        .fill(look.k.c.bg_base)
                        .hover_fill(look.wash())
                        .group_opacity(0.0, 1.0)
                        .cursor(Cursor::Pointer)
                        .role("button")
                        .label("Open in side peek")
                        .child(icon(&icons::SIDEBAR_RIGHT, 12.0).color(look.muted()))
                        .child(
                            text("Open")
                                .font(look.style(11.0, 14.0, 500.0))
                                .color(look.muted()),
                        )
                        .on_press(move |s: &mut App| s.open_peek(&pid)),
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
            } else if columns[i].editable() {
                let empty = crate::notion::Cell::default();
                let value = r.cells.get(i).unwrap_or(&empty);
                row().w_full().min_w(0.0).child(crate::blocks::prop_value(
                    s,
                    Some(&r.id),
                    &columns[i].name,
                    value,
                    Some(&columns[i]),
                    look,
                    layer,
                ))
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
    table
}

/// How many rows an inline database shows before "more" opens it.
const INLINE_ROWS: usize = 25;

/// A database inside a page, as Notion draws an inline one: its title, which opens it, and its
/// first view's rows as a table, list or gallery, each row opening or changing in place.
pub fn inline(s: &App, d: &Doc, look: &Look, layer: &mut Vec<El>) -> El {
    let Body::Database {
        columns,
        rows,
        views,
        ..
    } = &d.body
    else {
        return el();
    };
    let view = views.first();
    let vis = shown_columns(columns, view);
    let shown: Vec<&Row> = rows.iter().take(INLINE_ROWS).collect();
    let title = if d.title.trim().is_empty() {
        "Untitled".to_owned()
    } else {
        d.title.clone()
    };
    let open = |key: &str, label: String| {
        let (id, t) = (d.id.clone(), d.title.clone());
        row()
            .key(key.to_owned())
            .h(30.0)
            .px(6.0)
            .ml(-6.0)
            .gap(8.0)
            .center_y()
            .radius(8.0)
            .hover_fill(look.wash())
            .cursor(Cursor::Pointer)
            .role("link")
            .label(label)
            .on_press(move |s: &mut App, tx: &mut Tx| {
                s.open_child_block(&t, &id, crate::notion::Kind::Database, tx.mods().cmd)
            })
    };
    let head = row()
        .w_full()
        .gap(10.0)
        .center_y()
        .child(
            open("inline-open", format!("Open {title}"))
                .child(page_icon(
                    &d.icon,
                    crate::notion::Kind::Database,
                    18.0,
                    look,
                ))
                .child(
                    text(title.clone())
                        .font(look.style(16.0, 24.0, 600.0))
                        .color(look.text())
                        .truncate(),
                ),
        )
        .children(view.filter(|_| views.len() > 1).map(|v| {
            text(v.name.clone())
                .font(look.style(13.0, 18.0, 500.0))
                .color(look.muted())
        }));
    let body = match view.map(|v| v.layout.as_str()) {
        Some("list") => list(&shown, columns, &vis, look),
        Some("gallery") => gallery(&shown, columns, &vis, look),
        _ => col()
            .key("inline-scroll")
            .w_full()
            .child(
                table(s, &shown, columns, &vis, false, look, layer)
                    .children(rows.is_empty().then(|| no_rows("No pages yet", look))),
            )
            .scroll_x(),
    };
    let more = rows.len().saturating_sub(INLINE_ROWS);
    col()
        .key(format!("inline-{}", d.id))
        .w_full()
        .my(8.0)
        .gap(6.0)
        .child(head)
        .child(body)
        .children((more > 0).then(|| {
            open("inline-more", format!("{more} more rows")).child(
                text(format!("{more} more"))
                    .font(look.style(14.0, 20.0, 400.0))
                    .color(look.muted()),
            )
        }))
}

/// The line a table shows when no row is there to show.
fn no_rows(msg: &str, look: &Look) -> El {
    row()
        .key("db-empty")
        .w_full()
        .h(44.0)
        .px(12.0)
        .center_y()
        .child(text(msg).font(look.k.ty.ui).color(look.muted()))
}

/// The width of the table's last column, the header's + for a new property.
const ADD_W: f32 = 44.0;

/// A column header's menu: its name to change, sorting and filtering by it, its type, and
/// deleting it. The title can't change type or go.
fn column_menu(s: &App, i: usize, c: &Column, trigger: El, look: &Look, layer: &mut Vec<El>) -> El {
    let name = row().w_full().px(4.0).pt(2.0).pb(4.0).child(
        text_input(&s.col_name, look.style(14.0, 20.0, 400.0))
            .key("col-name")
            .w_full()
            .px(8.0)
            .py(5.0)
            .radius(8.0)
            .fill(look.wash())
            .single_line()
            .color(look.text())
            .caret(look.fg(1.0), look.fg(0.18))
            .placeholder("Property name", look.faint())
            .label("Property name")
            .on_edit(|s: &mut App| &mut s.col_name)
            .on_submit(|s: &mut App, _: &mut Tx| s.close_column())
            .on_escape(|s: &mut App, _: &mut Tx| {
                s.menu = None;
                s.db.type_open = false;
            }),
    );
    let mut menu = Menu::new(format!("col-menu-{i}"))
        .label(c.name.clone())
        .trigger(trigger)
        .open(s.menu == Some(MenuAt::Column(i)))
        .placement(Placement::BottomStart)
        .min_width(240.0)
        .on_close(|s: &mut App| s.close_column())
        .custom(name)
        .item(
            MenuItem::new("Sort ascending")
                .key("col-sort-asc")
                .icon(&icons::SORT_ASCENDING)
                .on_select(move |s: &mut App| s.sort_column(i, true)),
        )
        .item(
            MenuItem::new("Sort descending")
                .key("col-sort-desc")
                .icon(&icons::SORT_DESCENDING)
                .on_select(move |s: &mut App| s.sort_column(i, false)),
        )
        .item(
            MenuItem::new("Filter")
                .key("col-filter")
                .icon(&icons::FILTER)
                .on_select_tx(move |s: &mut App, tx: &mut Tx| {
                    s.filter_column(i);
                    tx.focus("rule-value", false);
                }),
        );
    if c.kind != "title" {
        let types = schema::TYPES
            .iter()
            .map(|&(kind, label)| {
                MenuEntry::item(
                    MenuItem::new(label)
                        .key(format!("type-{kind}"))
                        .lead(icon(kind_icon(kind), 16.0).color(look.muted()))
                        .checked(c.kind == kind)
                        .on_select(move |s: &mut App| s.retype_column(i, kind)),
                )
            })
            .collect();
        menu = menu
            .separator()
            .item(
                MenuItem::new(format!("Type: {}", schema::type_name(&c.kind)))
                    .key("col-type")
                    .icon(kind_icon(&c.kind))
                    .submenu(types, s.db.type_open)
                    .on_submenu(|s: &mut App, open: bool| s.db.type_open = open),
            )
            .item(
                MenuItem::new("Delete property")
                    .key("col-delete")
                    .icon(&icons::TRASH)
                    .danger(true)
                    .on_select(move |s: &mut App| s.ask_delete_column(i)),
            );
    }
    menu.build(&look.k, layer)
}

/// The header's +: the types a new property can have.
fn add_property_menu(s: &App, look: &Look, layer: &mut Vec<El>) -> El {
    let open = s.menu == Some(MenuAt::AddProperty);
    let plus = row()
        .key("db-col-add")
        .w(ADD_W)
        .shrink_by(0.0)
        .h_full()
        .center()
        .cursor(Cursor::Pointer)
        .role("button")
        .label("New property")
        .hover_fill(look.wash())
        .child(icon(&icons::PLUS, 16.0).color(look.muted()))
        .on_press(move |s: &mut App| {
            s.menu = if open {
                None
            } else {
                Some(MenuAt::AddProperty)
            }
        });
    let mut menu = Menu::new("col-add")
        .label("New property")
        .trigger(plus)
        .open(open)
        .placement(Placement::BottomEnd)
        .min_width(220.0)
        .on_close(|s: &mut App| {
            if s.menu == Some(MenuAt::AddProperty) {
                s.menu = None;
            }
        });
    for &(kind, label) in schema::TYPES {
        menu = menu.item(
            MenuItem::new(label)
                .key(format!("new-{kind}"))
                .lead(icon(kind_icon(kind), 16.0).color(look.muted()))
                .on_select_tx(move |s: &mut App, tx: &mut Tx| s.add_property(kind, tx)),
        );
    }
    menu.build(&look.k, layer)
}

/// A property type's mark, as Notion shows it beside property names.
pub fn kind_icon(kind: &str) -> &'static rune::Icon {
    match kind {
        "title" => &icons::TYPE,
        "number" => &icons::HASHTAG,
        "select" => &icons::CHEVRON_DOWN_CIRCLE,
        "multi_select" => &icons::LIST,
        "status" => &icons::LOADER,
        "date" => &icons::CALENDAR,
        "checkbox" => &icons::CHECK_SQUARE,
        "people" | "created_by" | "last_edited_by" => &icons::USER,
        "created_time" | "last_edited_time" => &icons::CLOCK,
        "url" => &icons::LINK,
        "email" => &icons::MAIL,
        "phone_number" => &icons::PHONE,
        "files" => &icons::PAPERCLIP,
        _ => &icons::ALIGN_LEFT,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Picker {
    Filter,
    Sort,
}

/// The bar's Filter and Sort buttons, each listing the properties to filter or sort by.
fn property_picker(
    s: &App,
    columns: &[Column],
    which: Picker,
    look: &Look,
    layer: &mut Vec<El>,
) -> El {
    let (name, glyph, at, active) = match which {
        Picker::Filter => (
            "Filter",
            &icons::FILTER,
            MenuAt::AddFilter,
            !s.db.rules.is_empty(),
        ),
        Picker::Sort => (
            "Sort",
            &icons::ARROW_UP_DOWN,
            MenuAt::AddSort,
            !s.db.sorts.is_empty(),
        ),
    };
    let open = s.menu.as_ref() == Some(&at);
    let a = at.clone();
    let trigger = row()
        .key(format!("{}-button", name.to_lowercase()))
        .h(32.0)
        .px(10.0)
        .gap(6.0)
        .center_y()
        .radius(10.0)
        .continuous_corners()
        .hover_fill(look.wash())
        .cursor(Cursor::Pointer)
        .role("button")
        .label(name)
        .child(icon(glyph, 14.0).color(if active {
            look.tint(Tint::Blue)
        } else {
            look.muted()
        }))
        .child(
            text(name)
                .font(look.style(14.0, 20.0, 500.0))
                .color(if active {
                    look.tint(Tint::Blue)
                } else {
                    look.muted()
                }),
        )
        .on_press(move |s: &mut App| s.menu = if open { None } else { Some(a.clone()) });
    let mut menu = Menu::new(format!("{}-menu", name.to_lowercase()))
        .label(match which {
            Picker::Filter => "Filter by",
            Picker::Sort => "Sort by",
        })
        .trigger(trigger)
        .open(open)
        .placement(Placement::BottomEnd)
        .min_width(220.0)
        .on_close(|s: &mut App| s.menu = None);
    for (i, c) in columns.iter().enumerate() {
        if which == Picker::Sort && s.db.sorts.iter().any(|(col, _)| *col == i) {
            continue;
        }
        let kind = c.kind.clone();
        menu = menu.item(
            MenuItem::new(c.name.clone())
                .key(format!("{}-by-{}", name.to_lowercase(), c.name))
                .lead(icon(kind_icon(&c.kind), 16.0).color(look.muted()))
                .on_select_tx(move |s: &mut App, tx: &mut Tx| match which {
                    Picker::Filter => {
                        s.add_filter(i, &kind);
                        tx.focus("rule-value", false);
                    }
                    Picker::Sort => s.add_sort(i),
                }),
        );
    }
    menu.build(&look.k, layer)
}

/// A filter as its pill reads: "Status: Done", "Due is before 2027-01-01", "Shipped".
fn rule_summary(rule: &filters::Rule, value: &str, column: &Column) -> String {
    use filters::Op;
    let v = value.trim();
    match rule.op {
        Op::Checked => column.name.clone(),
        Op::Unchecked => format!("Not {}", column.name),
        _ if !rule.op.takes_value() => format!("{} {}", column.name, rule.op.label()),
        _ if v.is_empty() => column.name.clone(),
        Op::Is | Op::Contains => format!("{}: {v}", column.name),
        op => format!("{} {} {v}", column.name, op.label()),
    }
}

/// A fully rounded pill for a filter or sort, tinted while it narrows or orders the rows.
fn rule_pill(key: String, label: String, active: bool, look: &Look) -> El {
    let blue = look.tint(Tint::Blue);
    row()
        .key(key)
        .h(26.0)
        .px(10.0)
        .gap(6.0)
        .center_y()
        .radius(13.0)
        .fill(if active {
            blue.alpha(0.12)
        } else {
            look.wash()
        })
        .hover_fill(if active {
            blue.alpha(0.18)
        } else {
            look.selected()
        })
        .cursor(Cursor::Pointer)
        .role("button")
        .label(label.clone())
        .child(
            text(label)
                .font(look.style(13.0, 18.0, 500.0))
                .color(if active { blue } else { look.muted() })
                .truncate(),
        )
}

/// The filters and sorts in force, under the bar: a pill for each, and Reset.
fn rules_row(s: &App, columns: &[Column], look: &Look, layer: &mut Vec<El>) -> El {
    let mut line = row().key("db-rules").w_full().gap(6.0).center_y();
    for (i, &(c, asc)) in s.db.sorts.iter().enumerate() {
        let Some(column) = columns.get(c) else {
            continue;
        };
        let pill = rule_pill(format!("sort-{i}"), column.name.clone(), true, look)
            .label(format!(
                "Sorted by {}, {}",
                column.name,
                if asc { "ascending" } else { "descending" }
            ))
            .on_press(move |s: &mut App| s.flip_sort(i));
        let arrow = icon(
            if asc {
                &icons::SORT_ASCENDING
            } else {
                &icons::SORT_DESCENDING
            },
            14.0,
        )
        .color(look.tint(Tint::Blue));
        line = line.child(
            pill.child(arrow).child(
                row()
                    .key(format!("sort-x-{i}"))
                    .size(16.0, 16.0)
                    .mr(-4.0)
                    .radius(8.0)
                    .center()
                    .hover_fill(look.tint(Tint::Blue).alpha(0.2))
                    .role("button")
                    .label(format!("Remove sort by {}", column.name))
                    .child(icon(&icons::X, 12.0).color(look.tint(Tint::Blue)))
                    .on_press(move |s: &mut App| s.remove_sort(i)),
            ),
        );
    }
    if !s.db.sorts.is_empty() && !s.db.rules.is_empty() {
        line = line.child(el().w(1.0).h(16.0).mx(4.0).fill(look.line()));
    }
    let live = s.live_rules();
    for (i, (rule, value)) in live.iter().enumerate() {
        let Some(column) = columns.get(rule.column) else {
            continue;
        };
        let open = s.db.rule_open == Some(i);
        let active = !rule.op.takes_value() || !value.trim().is_empty();
        let pill = rule_pill(
            format!("rule-{i}"),
            rule_summary(rule, value, column),
            active,
            look,
        )
        .child(icon(&icons::CHEVRON_DOWN, 12.0).color(if active {
            look.tint(Tint::Blue)
        } else {
            look.faint()
        }))
        .on_press(move |s: &mut App, tx: &mut Tx| {
            if open {
                s.close_filter();
            } else {
                s.open_filter(i);
                tx.focus("rule-value", false);
            }
        });
        line = line.child(
            Popover::new(format!("rule-pop-{i}"))
                .label(format!("Filter by {}", column.name))
                .trigger(pill)
                .open(open)
                .placement(Placement::BottomStart)
                .padding(6.0)
                .width(280.0)
                .child(rule_editor(s, i, rule, column, look))
                .on_close(|s: &mut App| s.close_filter())
                .build(&look.k, layer),
        );
    }
    line.child(
        row()
            .key("db-rules-reset")
            .h(26.0)
            .px(8.0)
            .radius(13.0)
            .center_y()
            .hover_fill(look.wash())
            .cursor(Cursor::Pointer)
            .role("button")
            .label("Reset filters and sorts")
            .child(
                text("Reset")
                    .font(look.style(13.0, 18.0, 500.0))
                    .color(look.faint()),
            )
            .on_press(|s: &mut App| s.reset_rules()),
    )
}

/// A menu-like row in the filter's popover: a condition or a choice, ticked when it's the one.
fn pick_row(key: String, label: String, on: bool, lead: Option<El>, look: &Look) -> El {
    row()
        .key(key)
        .w_full()
        .h(30.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(8.0)
        .hover_fill(look.wash())
        .cursor(Cursor::Pointer)
        .role("menuitemradio")
        .checked(on)
        .label(label.clone())
        .children(lead)
        .child(
            text(label)
                .font(look.style(14.0, 20.0, 400.0))
                .color(look.text())
                .truncate()
                .shrink(),
        )
        .child(spacer())
        .children(on.then(|| icon(&icons::CHECK, 14.0).color(look.muted())))
}

/// The open filter: its property, its condition (a list to pick from when opened), and the
/// value: a choice for selects and statuses, typed for anything else.
fn rule_editor(s: &App, i: usize, rule: &filters::Rule, column: &Column, look: &Look) -> El {
    let head = row()
        .key("rule-head")
        .w_full()
        .h(30.0)
        .pl(8.0)
        .gap(4.0)
        .center_y()
        .child(
            text(column.name.clone())
                .font(look.style(13.0, 18.0, 500.0))
                .color(look.muted())
                .truncate()
                .shrink(),
        )
        .child(
            row()
                .key("rule-op")
                .h(24.0)
                .px(6.0)
                .gap(2.0)
                .radius(6.0)
                .center_y()
                .hover_fill(look.wash())
                .cursor(Cursor::Pointer)
                .role("button")
                .label(format!("Condition: {}", rule.op.label()))
                .child(
                    text(rule.op.label())
                        .font(look.style(13.0, 18.0, 500.0))
                        .color(look.text()),
                )
                .child(icon(&icons::CHEVRON_DOWN, 12.0).color(look.muted()))
                .on_press(|s: &mut App| s.db.op_open = !s.db.op_open),
        )
        .child(spacer())
        .child(
            row()
                .key("rule-remove")
                .size(26.0, 26.0)
                .radius(6.0)
                .center()
                .hover_fill(look.wash())
                .cursor(Cursor::Pointer)
                .role("button")
                .label("Delete filter")
                .child(icon(&icons::TRASH, 14.0).color(look.muted()))
                .on_press(move |s: &mut App| s.remove_filter(i)),
        );
    let mut body = col().key("rule-editor").w_full().gap(2.0).child(head);
    if s.db.op_open {
        for &op in filters::ops_for(&column.kind) {
            body = body.child(
                pick_row(
                    format!("op-{}", op.label()),
                    op.label().to_owned(),
                    op == rule.op,
                    None,
                    look,
                )
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    s.set_filter_op(i, op);
                    tx.focus("rule-value", false);
                }),
            );
        }
        return body;
    }
    if !rule.op.takes_value() {
        return body;
    }
    if !column.options.is_empty() {
        let value = s
            .live_rules()
            .get(i)
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        for (opt, tint) in &column.options {
            let o = opt.clone();
            let dot = row()
                .size(10.0, 10.0)
                .radius(5.0)
                .fill(tint.map_or(look.faint(), |t| look.tint(t)));
            body = body.child(
                pick_row(
                    format!("rule-opt-{opt}"),
                    opt.clone(),
                    value == *opt,
                    Some(dot),
                    look,
                )
                .on_press(move |s: &mut App| s.set_filter_value(i, &o)),
            );
        }
        return body;
    }
    let hint = match column.kind.as_str() {
        "date" | "created_time" | "last_edited_time" => "YYYY-MM-DD",
        "number" => "A number",
        _ => "Type a value…",
    };
    body.child(
        row().w_full().px(2.0).pb(2.0).child(
            text_input(&s.rule_edit, look.style(14.0, 20.0, 400.0))
                .key("rule-value")
                .w_full()
                .px(8.0)
                .py(6.0)
                .radius(8.0)
                .fill(look.wash())
                .single_line()
                .color(look.text())
                .caret(look.fg(1.0), look.fg(0.18))
                .placeholder(hint, look.faint())
                .label(format!("{} {}", column.name, rule.op.label()))
                .on_edit(|s: &mut App| &mut s.rule_edit)
                .on_submit(|s: &mut App, _: &mut Tx| s.close_filter())
                .on_escape(|s: &mut App, _: &mut Tx| s.close_filter()),
        ),
    )
}

fn row_title(r: &Row) -> String {
    if r.title.trim().is_empty() {
        "Untitled".to_owned()
    } else {
        r.title.clone()
    }
}

/// A row's other values worth showing: the view's columns, skipping the title and blanks.
fn row_values<'a>(r: &'a Row, vis: &'a [usize]) -> impl Iterator<Item = &'a crate::notion::Cell> {
    vis.iter()
        .filter(|&&i| i != 0)
        .filter_map(move |&i| r.cells.get(i))
        .filter(|c| c.check == Some(true) || (c.check.is_none() && !c.text.trim().is_empty()))
}

/// The list layout: one line per row, its icon and title, its values at the end.
fn list(rows: &[&Row], _columns: &[crate::notion::Column], vis: &[usize], look: &Look) -> El {
    let mut out = col().key("db-list").w_full();
    for r in rows {
        let id = r.id.clone();
        let mut line = row()
            .key(format!("item-{}", r.id))
            .w_full()
            .h(40.0)
            .px(8.0)
            .gap(10.0)
            .center_y()
            .radius(6.0)
            .hover_fill(look.wash())
            .cursor(Cursor::Pointer)
            .role("link")
            .label(row_title(r))
            .on_press(move |s: &mut App| s.open_row(&id))
            .child(page_icon(&r.icon, crate::notion::Kind::Page, 18.0, look))
            .child(
                text(row_title(r))
                    .font(look.style(14.0, 20.0, 500.0))
                    .color(look.text())
                    .truncate()
                    .shrink(),
            )
            .child(spacer());
        for c in row_values(r, vis) {
            line = line.child(cell(c, look));
        }
        out = out.child(line);
    }
    out
}

/// The gallery layout: a card per row, its icon over a preview, its title and values.
fn gallery(rows: &[&Row], _columns: &[crate::notion::Column], vis: &[usize], look: &Look) -> El {
    let mut grid = col().key("db-gallery").w_full().gap(14.0);
    for chunk in rows.chunks(3) {
        let mut line = row().w_full().gap(14.0);
        for r in chunk {
            let id = r.id.clone();
            let mut card = col()
                .key(format!("tile-{}", r.id))
                .grow(1.0)
                .min_w(0.0)
                .radius(10.0)
                .continuous_corners()
                .clip_rounded(10.0)
                .border(1.0, look.line())
                .hover_fill(look.wash())
                .cursor(Cursor::Pointer)
                .role("link")
                .label(row_title(r))
                .on_press(move |s: &mut App| s.open_row(&id))
                .child(
                    row()
                        .w_full()
                        .h(120.0)
                        .center()
                        .fill(look.wash())
                        .child(page_icon(&r.icon, crate::notion::Kind::Page, 36.0, look)),
                );
            let mut body = col().w_full().padding(12.0).gap(6.0).child(
                text(row_title(r))
                    .font(look.style(14.0, 20.0, 500.0))
                    .color(look.text())
                    .truncate(),
            );
            for c in row_values(r, vis) {
                body = body.child(row().min_w(0.0).child(cell(c, look)));
            }
            card = card.child(body);
            line = line.child(card);
        }
        for _ in chunk.len()..3 {
            line = line.child(el().grow(1.0));
        }
        grid = grid.child(line);
    }
    grid
}

/// Days in a month of the Gregorian calendar.
fn days_in(year: i32, month: u32) -> u32 {
    match month {
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The weekday of a date, Monday 0 to Sunday 6.
fn weekday(year: i32, month: u32, day: u32) -> u32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if month < 3 { year - 1 } else { year };
    let sunday0 =
        (y + y / 4 - y / 100 + y / 400 + T[month as usize - 1] + day as i32).rem_euclid(7);
    ((sunday0 + 6) % 7) as u32
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// The calendar layout: the month as a grid of days, Monday first, each row on the day of the
/// view's date property, with the month's arrows above.
fn calendar(
    s: &App,
    rows: &[&Row],
    columns: &[crate::notion::Column],
    view: Option<&crate::notion::View>,
    look: &Look,
) -> El {
    let k = &look.k;
    let dc = view
        .and_then(|v| v.date.as_ref())
        .and_then(|d| columns.iter().position(|c| &c.id == d))
        .or_else(|| columns.iter().position(|c| c.kind == "date"));
    let Some(dc) = dc else {
        return text("This view has no date property to lay its pages out by.")
            .font(k.ty.ui)
            .color(look.muted());
    };
    let date_of = |r: &Row| -> Option<(i32, u32, u32)> {
        let raw = &r.cells.get(dc)?.raw;
        let mut parts = raw.get(..10)?.split('-');
        Some((
            parts.next()?.parse().ok()?,
            parts.next()?.parse().ok()?,
            parts.next()?.parse().ok()?,
        ))
    };
    let (year, month) = s.db.month.unwrap_or_else(|| {
        rows.iter()
            .filter_map(|r| date_of(r))
            .min()
            .map_or_else(crate::style::this_month, |(y, m, _)| (y, m))
    });
    let step = |dy: i32| {
        move |s: &mut App| {
            let (y, m) = (year, month as i32 - 1 + dy);
            s.db.month = Some((y + m.div_euclid(12), (m.rem_euclid(12) + 1) as u32));
        }
    };
    let arrow = |key: &str, glyph: &'static rune::Icon, label: &str| {
        row()
            .key(key.to_owned())
            .size(28.0, 28.0)
            .center()
            .radius(6.0)
            .hover_fill(look.wash())
            .cursor(Cursor::Pointer)
            .role("button")
            .label(label.to_owned())
            .child(icon(glyph, 16.0).color(look.muted()))
    };
    let head = row()
        .key("cal-head")
        .w_full()
        .gap(4.0)
        .center_y()
        .child(
            text(format!("{} {year}", MONTHS[month as usize - 1]))
                .font(look.style(15.0, 22.0, 600.0))
                .color(look.text()),
        )
        .child(spacer())
        .child(arrow("cal-prev", &icons::CHEVRON_LEFT, "Previous month").on_press(step(-1)))
        .child(arrow("cal-next", &icons::CHEVRON_RIGHT, "Next month").on_press(step(1)));
    let mut days = row().w_full();
    for name in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"] {
        days = days.child(
            text(name)
                .font(look.style(12.0, 16.0, 500.0))
                .color(look.faint())
                .grow(1.0)
                .px(6.0)
                .pb(6.0),
        );
    }
    let lead = weekday(year, month, 1);
    let n = days_in(year, month);
    let weeks = (lead + n).div_ceil(7);
    let mut grid = col()
        .key("db-calendar")
        .w_full()
        .border_sides([1.0, 0.0, 0.0, 1.0], look.line());
    for w in 0..weeks {
        let mut week = row().w_full();
        for d in 0..7 {
            let slot = w * 7 + d;
            let day = (slot >= lead && slot < lead + n).then(|| slot - lead + 1);
            let mut cell_el = col()
                .grow(1.0)
                .min_w(0.0)
                .min_h(96.0)
                .padding(4.0)
                .gap(3.0)
                .border_sides([0.0, 1.0, 1.0, 0.0], look.line());
            if let Some(day) = day {
                cell_el = cell_el.key(format!("day-{day}")).child(
                    text(day.to_string())
                        .font(look.style(12.0, 16.0, 500.0))
                        .color(look.muted())
                        .px(4.0),
                );
                for r in rows
                    .iter()
                    .filter(|r| date_of(r) == Some((year, month, day)))
                {
                    let id = r.id.clone();
                    cell_el = cell_el.child(
                        row()
                            .key(format!("event-{}", r.id))
                            .w_full()
                            .h(24.0)
                            .px(6.0)
                            .gap(4.0)
                            .center_y()
                            .radius(5.0)
                            .fill(look.wash())
                            .border(1.0, look.line())
                            .hover_fill(look.selected())
                            .cursor(Cursor::Pointer)
                            .role("link")
                            .label(row_title(r))
                            .on_press(move |s: &mut App| s.open_row(&id))
                            .child(
                                text(row_title(r))
                                    .font(look.style(12.0, 16.0, 500.0))
                                    .color(look.text())
                                    .truncate(),
                            ),
                    );
                }
            } else {
                cell_el = cell_el.fill(look.wash());
            }
            week = week.child(cell_el);
        }
        grid = grid.child(week);
    }
    col().w_full().gap(10.0).child(head).child(days).child(grid)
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
        .min_w(0.0)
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
    col().key("db-views-scroll").w_full().child(tabs).scroll_x()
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
fn board(s: &App, rows: &[&Row], columns: &[crate::notion::Column], g: usize, look: &Look) -> El {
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
        let target = s
            .card_drag
            .as_ref()
            .is_some_and(|d| d.moved && d.over.as_deref() == Some(name.as_str()));
        let mut lane = col()
            .key(format!("lane-{name}"))
            .w(260.0)
            .shrink_by(0.0)
            .gap(8.0)
            .padding(8.0)
            .radius(14.0)
            .continuous_corners()
            .fill(look.wash())
            .border(
                1.5,
                if target {
                    look.tint(crate::notion::Tint::Blue).alpha(0.6)
                } else {
                    rune::Color::TRANSPARENT
                },
            )
            .data(crate::LaneRef(name.clone()))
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
            let lifted = s
                .card_drag
                .as_ref()
                .is_some_and(|d| d.moved && d.row == r.id);
            let column = col_def.name.clone();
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
                .opacity(if lifted { 0.45 } else { 1.0 })
                .cursor(Cursor::Pointer)
                .role("link")
                .label(title.clone())
                .on_drag(move |s: &mut App, d: &mut rune::Drag, tx: &mut Tx| {
                    s.drag_card(&id, &column, d, tx)
                })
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
        let (column, value) = (
            col_def.name.clone(),
            (!name.is_empty()).then(|| name.clone()),
        );
        lane = lane.child(
            row()
                .key("lane-new")
                .w_full()
                .h(30.0)
                .px(8.0)
                .gap(6.0)
                .center_y()
                .radius(8.0)
                .hover_fill(look.selected())
                .cursor(Cursor::Pointer)
                .role("button")
                .label("New")
                .child(icon(&icons::PLUS, 14.0).color(look.faint()))
                .child(
                    text("New")
                        .font(look.style(13.0, 18.0, 400.0))
                        .color(look.faint()),
                )
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    s.add_row_in_lane(&column, value.clone(), tx)
                }),
        );
        out = out.child(lane);
    }
    col().w_full().child(out).scroll_x()
}
