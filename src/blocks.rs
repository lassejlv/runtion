//! A page: its cover, icon, title and properties, then its blocks, then the line that adds more.

use notra_ui as nu;
use rune::text::{Link, Span};
use rune::tok::TextStyle;
use rune::{
    Align, Color, Cursor, El, KeyEvent, Mark, PillStyle, RichStyle, Side, SurfaceFit, Tx, col, el,
    icon, rich, row, text, text_input,
};
use rune_kit::{
    Checkbox, ControlSize, IconButton, IconButtonVariant, Menu, MenuItem, Placement, Popover,
    PopupItem, PopupList, Spinner, context_menu,
};

use crate::editing::{BlockRef, SLASH, editable};
use crate::notion::{
    Atom, Block, BlockKind, Body, Column, Doc, Icon as PageIcon, Kind, PropValue, Text, Tint,
};
use crate::view::{Look, block_menu_items, page_icon, reading_column_wide};
use crate::{App, MenuAt};
use crate::{editor, icons};

const HANDLE_W: f32 = 48.0;

/// Pages with more top-level blocks than this lay out only those near the viewport.
const LONG_PAGE: usize = 150;

pub fn page(s: &App, d: &Doc, look: &Look, layer: &mut Vec<El>) -> El {
    let k = &look.k;
    let Body::Page { props, blocks } = &d.body else {
        return el();
    };
    let mut c = col()
        .key(format!("doc-{}", d.id))
        .w_full()
        .gap(2.0)
        .on_drop_files(|s: &mut App, paths: &[std::path::PathBuf], tx: &mut Tx| {
            let after = s.hover_block.clone();
            s.upload_files(paths, after.as_deref(), tx.clock());
        })
        .child(header(s, d, Kind::Page, look, layer));
    if !props.is_empty() {
        let mut list = col()
            .key("props")
            .w_full()
            .gap(2.0)
            .pb(14.0)
            .mb(10.0)
            .border_sides([0.0, 0.0, 1.0, 0.0], look.line());
        for (name, value) in props {
            let column = d.schema.iter().find(|c| &c.name == name);
            list = list.child(
                row()
                    .key(format!("prop-{name}"))
                    .w_full()
                    .h(34.0)
                    .gap(12.0)
                    .center_y()
                    .child(
                        text(name.clone())
                            .font(look.style(14.0, 20.0, 400.0))
                            .color(look.muted())
                            .truncate()
                            .w(160.0)
                            .shrink_by(0.0),
                    )
                    .child(
                        row()
                            .key("value")
                            .grow(1.0)
                            .min_w(0.0)
                            .h_full()
                            .center_y()
                            .child(prop_value(s, None, name, value, column, look, layer)),
                    ),
            );
        }
        c = c.child(list);
    }
    let mut list = col().key("blocks").w_full().gap(2.0);
    for (i, b) in blocks.iter().enumerate() {
        let number = numbering(blocks, i);
        list = list.child(top_level(s, b, number, i == 0, look, layer));
        if s.draft_after.as_deref() == Some(b.id.as_str()) && !s.locked() {
            list = list.child(draft(s, look, false));
        }
    }
    // Long pages lay out only the blocks near the viewport; the rest keep a measured height.
    if blocks.len() > LONG_PAGE {
        list = list.growth(rune::GrowthSpec::default()).virtualize(32.0);
    }
    c = c.child(list);
    if s.draft_after.is_none() && !s.locked() {
        c = c.child(draft(s, look, blocks.is_empty()));
    }
    slash_menu(s, look, layer);
    mention_menu(s, look, layer);
    format_bar(s, look, layer);
    let at = match &s.menu {
        Some(MenuAt::Block(_, p)) => Some(*p),
        _ => None,
    };
    let mut menu = context_menu("block-menu", c, at).on_close(|s: &mut App| {
        s.menu = None;
        s.submenu = false;
    });
    if let Some(MenuAt::Block(id, _)) = &s.menu {
        for item in block_menu_items(s, id) {
            menu = menu.item(item);
        }
    }
    let c = menu.min_width(200.0).build(k, layer);
    let band = d.cover.as_ref().map(|url| cover(s, url, look, layer));
    reading_column_wide(band, c, s.current_look().wide)
}

/// Notion's selection toolbar, above the caret while text in a block is selected: bold,
/// italic, underline, strikethrough, code, link and text colour. Pressing it leaves the
/// selection where it is.
fn format_bar(s: &App, look: &Look, layer: &mut Vec<El>) {
    let linking = s.link_draft.is_some();
    if !(s.selecting() || linking) {
        return;
    }
    let Some([x, y, _, h]) = s.caret.get() else {
        return;
    };
    let k = &look.k;
    let tool = |key: &str, glyph: &'static rune::Icon, label: &str, on: bool| {
        row()
            .key(key.to_owned())
            .size(28.0, 28.0)
            .center()
            .radius(6.0)
            .fill(if on {
                look.selected()
            } else {
                Color::TRANSPARENT
            })
            .hover(look.wash())
            .cursor(Cursor::Pointer)
            .role("button")
            .label(label.to_owned())
            .child(icon(glyph, 16.0).color(if on { look.fg(1.0) } else { look.muted() }))
    };
    let marks: [(&str, &'static rune::Icon, &str, Mark); 5] = [
        ("fmt-bold", &icons::BOLD, "Bold", Mark::Bold),
        ("fmt-italic", &icons::ITALIC, "Italic", Mark::Italic),
        (
            "fmt-underline",
            &icons::UNDERLINE,
            "Underline",
            Mark::Underline,
        ),
        (
            "fmt-strike",
            &icons::STRIKETHROUGH,
            "Strikethrough",
            Mark::Strike,
        ),
        ("fmt-code", &icons::CODE, "Code", Mark::Code),
    ];
    let mut bar = row().key("format-bar").gap(2.0).padding(4.0).center_y();
    for (key, glyph, label, mark) in marks {
        let on = s.has_format(&mark);
        bar = bar.child(
            tool(key, glyph, label, on).on_press(move |s: &mut App| s.toggle_format(mark.clone())),
        );
    }
    let linked = s
        .editing
        .as_ref()
        .is_some_and(|e| e.edit.active_link().is_some());
    bar = bar
        .child(el().w(1.0).h(18.0).mx(2.0).fill(look.line()))
        .child(
            tool("fmt-link", &icons::LINK, "Link", linked || linking).on_press(|s: &mut App| {
                if s.link_draft.is_some() {
                    s.close_link();
                } else {
                    s.open_link();
                }
            }),
        )
        .child({
            let tint = s.selection_tint();
            tool(
                "fmt-color",
                &icons::TEXT_COLOR,
                "Text colour",
                s.colors_open,
            )
            .child(
                el().pin(None, None, Some(6.0), Some(4.0))
                    .size(16.0, 2.0)
                    .radius(1.0)
                    .fill(tint.map_or(Color::TRANSPARENT, |t| look.tint(t))),
            )
            .on_press(|s: &mut App| s.colors_open = !s.colors_open)
        });
    let mut panel = col().gap(4.0).child(bar);
    if s.colors_open {
        let current = s.selection_tint();
        let mut swatches = row().key("colors").gap(2.0).padding(4.0).pt(0.0);
        let choices = std::iter::once(None).chain(crate::notion::Tint::ALL.into_iter().map(Some));
        for t in choices {
            let name = t.map_or("default", |t| t.name());
            swatches = swatches.child(
                row()
                    .key(format!("color-{name}"))
                    .size(24.0, 24.0)
                    .center()
                    .radius(5.0)
                    .border(
                        1.0,
                        if current == t {
                            look.fg(0.4)
                        } else {
                            look.line()
                        },
                    )
                    .hover(look.wash())
                    .cursor(Cursor::Pointer)
                    .role("button")
                    .label(format!("{name} text"))
                    .child(
                        text("A")
                            .font(look.style(13.0, 16.0, 500.0))
                            .color(t.map_or(look.text(), |t| look.tint(t))),
                    )
                    .on_press(move |s: &mut App| s.set_tint(t)),
            );
        }
        panel = panel.child(swatches);
    }
    if let Some(draft) = &s.link_draft {
        panel = panel.child(
            text_input(draft, look.style(13.0, 18.0, 400.0))
                .key("link-draft")
                .single_line()
                .w(260.0)
                .h(30.0)
                .px(8.0)
                .mx(4.0)
                .mb(4.0)
                .radius(6.0)
                .fill(look.wash())
                .color(look.text())
                .caret(look.fg(1.0), look.fg(0.18))
                .placeholder("Paste or type a link", look.faint())
                .label("Link")
                .on_edit_opt(|s: &mut App| s.link_draft.as_mut())
                .on_submit(|s: &mut App, _: &mut Tx| s.apply_link())
                .on_escape(|s: &mut App, _: &mut Tx| s.close_link())
                .on_focus_change(|s: &mut App, focused: bool, _: &mut Tx| {
                    if !focused {
                        s.link_blur();
                    }
                }),
        );
    }
    layer.push(
        el().key("format-anchor")
            .pin(Some(x), Some(y), None, None)
            .size(1.0, h)
            .a11y_hidden(),
    );
    let surface = rune_kit::popover::raised(k, panel.preserve_focus_on_press(true), 8.0);
    layer.push(surface.key("format-panel").anchored(
        "format-anchor",
        Side::Top,
        Align::Center,
        8.0,
    ));
}

/// Notion's "/" menu: under the caret while a "/" is being typed in a block, filtered by
/// the words after it.
fn slash_menu(s: &App, look: &Look, layer: &mut Vec<El>) {
    let (Some((items, active)), Some([x, y, _, h])) = (s.slash_menu(), s.caret.get()) else {
        return;
    };
    let k = &look.k;
    layer.push(
        el().key("slash-anchor")
            .pin(Some(x), Some(y), None, None)
            .size(1.0, h)
            .a11y_hidden(),
    );
    let rows = items.iter().map(|item| {
        PopupItem::new(item.kind, item.label).leading(
            row()
                .size(22.0, 22.0)
                .center()
                .radius(5.0)
                .fill(look.wash())
                .border(1.0, look.line())
                .child(icon(item.icon, 14.0).color(look.muted())),
        )
    });
    PopupList::new("slash-menu", "slash-anchor")
        .label("Turn into or add a block")
        .open(true)
        .side(Side::Bottom)
        .align(Align::Start)
        .offset(4.0)
        .width(240.0)
        .max_height(320.0)
        .non_blocking_dismiss(true)
        .items(rows)
        .active(Some(active))
        .on_active(|s: &mut App, i| s.slash_hover(i))
        .on_choose(|s: &mut App, id: &str, tx: &mut Tx| {
            if let Some(item) = SLASH.iter().find(|i| i.kind == id) {
                s.apply_slash(item.kind, tx);
            }
        })
        .on_close(|s: &mut App| s.close_slash())
        .build(k, layer);
}

/// Notion's "@" menu: under the caret while an "@" is being typed in a block, offering
/// people, dates and pages to mention.
fn mention_menu(s: &App, look: &Look, layer: &mut Vec<El>) {
    let (Some((items, active)), Some([x, y, _, h])) = (s.mention_menu(), s.caret.get()) else {
        return;
    };
    let k = &look.k;
    layer.push(
        el().key("mention-anchor")
            .pin(Some(x), Some(y), None, None)
            .size(1.0, h)
            .a11y_hidden(),
    );
    let rows = items.iter().map(|m| {
        let lead = match &m.what {
            crate::mentions::What::Page(ic, kind) => page_icon(ic, *kind, 16.0, look),
            crate::mentions::What::Person => icon(&icons::USER, 14.0).color(look.muted()),
            crate::mentions::What::Date => icon(&icons::CALENDAR, 14.0).color(look.muted()),
        };
        PopupItem::new(m.key.clone(), m.label.clone()).leading(
            row()
                .size(22.0, 22.0)
                .center()
                .radius(5.0)
                .fill(look.wash())
                .child(lead),
        )
    });
    PopupList::new("mention-menu", "mention-anchor")
        .label("Mention a person, page or date")
        .open(true)
        .side(Side::Bottom)
        .align(Align::Start)
        .offset(4.0)
        .width(280.0)
        .max_height(320.0)
        .non_blocking_dismiss(true)
        .items(rows)
        .active(Some(active))
        .on_active(|s: &mut App, i| s.mention_hover(i))
        .on_choose(|s: &mut App, id: &str, _: &mut Tx| s.apply_mention(id))
        .on_close(|s: &mut App| s.close_mentions())
        .build(k, layer);
}

fn numbering(blocks: &[Block], i: usize) -> usize {
    if !matches!(blocks[i].kind, BlockKind::Numbered(_)) {
        return 0;
    }
    blocks[..=i]
        .iter()
        .rev()
        .take_while(|b| matches!(b.kind, BlockKind::Numbered(_)))
        .count()
}

fn cover(s: &App, url: &str, look: &Look, layer: &mut Vec<El>) -> El {
    let band = el().key("cover").w_full().h(200.0).mb(-12.0);
    let band = match s.images.get(url) {
        Some(Ok(img)) if img.is_ready() && img.error().is_none() => {
            band.pixels_fit(img.pixels(), SurfaceFit::Fill)
        }
        _ => band.fill(look.wash()),
    };
    if s.locked() {
        return band;
    }
    let open = s.menu == Some(MenuAt::Cover);
    let trigger = row()
        .key("change-cover")
        .h(26.0)
        .px(10.0)
        .radius(6.0)
        .center_y()
        .fill(look.k.c.bg_base.alpha(0.86))
        .hover(look.k.c.bg_base)
        .cursor(Cursor::Pointer)
        .role("button")
        .label("Change cover")
        .child(
            text("Change cover")
                .font(look.style(12.0, 16.0, 500.0))
                .color(look.text()),
        )
        .on_press(move |s: &mut App| {
            s.menu = if open { None } else { Some(MenuAt::Cover) };
            if !open {
                s.want_gallery();
            }
        });
    let picker = Popover::new("cover-picker")
        .label("Cover")
        .trigger(trigger)
        .open(open)
        .placement(Placement::BottomEnd)
        .padding(8.0)
        .child(cover_gallery(s, look))
        .on_close(|s: &mut App| s.menu = None)
        .build(&look.k, layer);
    band.child(
        row()
            .pin(None, None, Some(GALLERY_INSET), Some(GALLERY_INSET + 12.0))
            .group_opacity(if open { 1.0 } else { 0.0 }, 1.0)
            .child(picker),
    )
    .hover_group()
}

const GALLERY_INSET: f32 = 16.0;

/// Notion's cover gallery, as tiles to pick from, and a way to take the cover off.
fn cover_gallery(s: &App, look: &Look) -> El {
    let mut grid = col().key("cover-gallery").gap(6.0);
    for chunk in crate::style::COVERS.chunks(4) {
        let mut line = row().gap(6.0);
        for name in chunk {
            let url = crate::style::cover_url(name);
            let tile = el().size(84.0, 52.0).radius(6.0);
            let tile = match s.images.get(&url) {
                Some(Ok(img)) if img.is_ready() && img.error().is_none() => {
                    tile.pixels_fit(img.pixels(), SurfaceFit::Fill)
                }
                _ => tile.fill(look.wash()),
            };
            line = line.child(
                tile.key(format!("cover-{name}"))
                    .cursor(Cursor::Pointer)
                    .role("button")
                    .label(format!("Cover {name}"))
                    .on_press(move |s: &mut App| s.set_cover(Some(url.clone()))),
            );
        }
        grid = grid.child(line);
    }
    col().gap(8.0).child(grid).child(
        row()
            .key("remove-cover")
            .w_full()
            .h(30.0)
            .px(8.0)
            .radius(8.0)
            .center_y()
            .hover_fill(look.wash())
            .cursor(Cursor::Pointer)
            .role("button")
            .label("Remove cover")
            .child(
                text("Remove cover")
                    .font(look.style(13.0, 18.0, 400.0))
                    .color(look.muted()),
            )
            .on_press(|s: &mut App| s.set_cover(None)),
    )
}

/// A value from a property or a database cell: a coloured pill, a tick, or plain text.
pub fn cell(value: &crate::notion::Cell, look: &Look) -> El {
    let style = look.style(14.0, 20.0, 400.0);
    if let Some(on) = value.check {
        let b = row().size(16.0, 16.0).radius(4.0).center();
        return if on {
            b.fill(look.fg(if look.dark { 0.9 } else { 0.85 })).child(
                icon(&icons::CHECK, 12.0).color(if look.dark {
                    Color::BLACK
                } else {
                    Color::WHITE
                }),
            )
        } else {
            b.border(1.0, look.fg(0.3))
        };
    }
    if value.text.trim().is_empty() {
        return text("Empty").font(style).color(look.faint());
    }
    match value.tint {
        Some(t) => row()
            .h(22.0)
            .px(8.0)
            .radius(11.0)
            .center_y()
            .fill(look.tint(t).alpha(if look.dark { 0.18 } else { 0.14 }))
            .min_w(0.0)
            .child(
                text(value.text.clone())
                    .font(look.style(13.0, 18.0, 500.0))
                    .color(look.tint(t))
                    .truncate(),
            ),
        None => text(value.text.clone())
            .font(style)
            .color(look.text())
            .truncate(),
    }
}

/// Emoji the icon picker offers.
const EMOJI: [&str; 48] = [
    "📄", "📝", "📓", "📚", "📌", "📎", "🗂️", "🗓️", "✅", "☑️", "⭐", "🔥", "💡", "🎯", "🚀", "🧠",
    "🛠️", "⚙️", "🔒", "🔑", "💬", "📣", "📈", "💰", "🏠", "🏡", "🏢", "🎓", "🧪", "🎨", "🎵", "🎮",
    "📷", "✈️", "🚘", "🌍", "🌱", "🍝", "☕", "🍰", "❤️", "😀", "😎", "🤖", "👋", "🐛", "🧩", "🦀",
];

fn header(s: &App, d: &Doc, kind: Kind, look: &Look, layer: &mut Vec<El>) -> El {
    let k = &look.k;
    let mut h = col().key("doc-header").w_full().gap(10.0).pb(10.0);
    let open = s.menu == Some(MenuAt::Icon);
    let trigger = match &d.icon {
        PageIcon::Emoji(_) => row()
            .key("doc-icon")
            .radius(10.0)
            .padding(2.0)
            .hover_fill(look.wash())
            .cursor(Cursor::Pointer)
            .role("button")
            .label("Change icon")
            .child(page_icon(&d.icon, kind, 44.0, look))
            .on_press(move |s: &mut App| s.menu = if open { None } else { Some(MenuAt::Icon) }),
        PageIcon::None => row()
            .key("add-icon")
            .h(26.0)
            .px(6.0)
            .ml(-6.0)
            .gap(6.0)
            .radius(8.0)
            .center_y()
            .hover_fill(look.wash())
            .cursor(Cursor::Pointer)
            .role("button")
            .label("Add icon")
            .child(
                text("Add icon")
                    .font(look.style(13.0, 18.0, 400.0))
                    .color(look.faint()),
            )
            .on_press(move |s: &mut App| s.menu = if open { None } else { Some(MenuAt::Icon) }),
    };
    let mut grid = col().key("emoji-grid").gap(2.0);
    for chunk in EMOJI.chunks(8) {
        let mut line = row().gap(2.0);
        for e in chunk {
            let e = *e;
            line = line.child(
                row()
                    .key(format!("emoji-{e}"))
                    .size(34.0, 34.0)
                    .radius(8.0)
                    .center()
                    .hover_fill(look.wash())
                    .cursor(Cursor::Pointer)
                    .role("button")
                    .label(e)
                    .child(text(e).font(look.style(20.0, 24.0, 400.0)))
                    .on_press(move |s: &mut App| s.set_icon(Some(e))),
            );
        }
        grid = grid.child(line);
    }
    let mut picker = col().w_full().gap(8.0).child(grid);
    if d.icon != PageIcon::None {
        picker = picker.child(
            row()
                .key("remove-icon")
                .w_full()
                .h(30.0)
                .px(8.0)
                .radius(8.0)
                .center_y()
                .hover_fill(look.wash())
                .cursor(Cursor::Pointer)
                .role("button")
                .label("Remove icon")
                .child(
                    text("Remove icon")
                        .font(look.style(13.0, 18.0, 400.0))
                        .color(look.muted()),
                )
                .on_press(|s: &mut App| s.set_icon(None)),
        );
    }
    let icon_el = Popover::new("icon-picker")
        .label("Page icon")
        .trigger(trigger)
        .open(open)
        .placement(Placement::BottomStart)
        .padding(8.0)
        .child(picker)
        .on_close(|s: &mut App| s.menu = None)
        .build(k, layer);
    let locked = s.locked();
    let add_cover = (d.cover.is_none() && !locked && kind == Kind::Page).then(|| {
        row()
            .key("add-cover")
            .h(26.0)
            .px(6.0)
            .gap(6.0)
            .radius(8.0)
            .center_y()
            .hover_fill(look.wash())
            .cursor(Cursor::Pointer)
            .role("button")
            .label("Add cover")
            .child(
                text("Add cover")
                    .font(look.style(13.0, 18.0, 400.0))
                    .color(look.faint()),
            )
            .on_press(|s: &mut App| s.add_cover())
    });
    let icon_el = if locked {
        page_icon(&d.icon, kind, 44.0, look)
    } else {
        icon_el
    };
    let shows_icon = !(locked && d.icon == PageIcon::None);
    h = h.child(
        row()
            .gap(4.0)
            .center_y()
            .children(shows_icon.then_some(icon_el))
            .children(add_cover),
    );
    let style = look.style(32.0, 40.0, 500.0);
    if let Some(edit) = &s.title_edit {
        return h.child(
            text_input(edit, style)
                .key("title-editor")
                .w_full()
                .single_line()
                .color(look.fg(1.0))
                .caret(look.fg(1.0), look.fg(0.18))
                .placeholder("Untitled", look.fg(0.3))
                .label("Page title")
                .on_edit_opt(|s: &mut App| s.title_edit.as_mut())
                .on_submit(|s: &mut App, _: &mut Tx| s.commit_title())
                .on_escape(|s: &mut App, _: &mut Tx| s.cancel_title()),
        );
    }
    let untitled = d.title.trim().is_empty();
    let title = if untitled {
        "Untitled"
    } else {
        d.title.as_str()
    };
    let title = text(title.to_owned())
        .key("doc-title")
        .font(style)
        .color(look.fg(if untitled { 0.3 } else { 1.0 }))
        .wrap()
        .role("heading");
    h.child(if locked {
        title.selectable(true)
    } else {
        title
            .cursor(Cursor::Text)
            .on_press(|s: &mut App, tx: &mut Tx| s.start_title_edit(tx))
    })
}

/// A property value, changeable in place when Notion allows it: a tick, a menu of choices, or
/// a field to type in. `page` is the row it belongs to, `None` for the open page.
pub fn prop_value(
    s: &App,
    page: Option<&str>,
    name: &str,
    value: &crate::notion::Cell,
    column: Option<&Column>,
    look: &Look,
    layer: &mut Vec<El>,
) -> El {
    let Some(col) = column.filter(|c| c.editable()) else {
        return cell(value, look);
    };
    let shown = cell(value, look);
    let n = name.to_owned();
    let target = page.map(str::to_owned);
    let menu_at = match page {
        None => MenuAt::Prop(name.to_owned()),
        Some(p) => MenuAt::Cell(p.to_owned(), name.to_owned()),
    };
    match col.kind.as_str() {
        "checkbox" => {
            let on = value.check.unwrap_or(false);
            row()
                .key(format!("toggle-{name}"))
                .h(28.0)
                .px(6.0)
                .ml(-6.0)
                .radius(8.0)
                .center_y()
                .hover_fill(look.wash())
                .cursor(Cursor::Pointer)
                .role("checkbox")
                .checked(on)
                .label(name.to_owned())
                .child(shown)
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    s.set_prop_on(target.as_deref(), &n, PropValue::Check(!on), tx.clock())
                })
        }
        "select" | "status" | "multi_select" => {
            let open = s.menu.as_ref() == Some(&menu_at);
            let m = menu_at.clone();
            let trigger = row()
                .key(format!("choose-{name}"))
                .h(28.0)
                .px(6.0)
                .ml(-6.0)
                .radius(8.0)
                .center_y()
                .min_w(0.0)
                .hover_fill(look.wash())
                .cursor(Cursor::Pointer)
                .role("button")
                .label(format!(
                    "{name}: {}",
                    if value.text.is_empty() {
                        "Empty"
                    } else {
                        value.text.as_str()
                    }
                ))
                .child(shown)
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    s.menu = if open { None } else { Some(m.clone()) };
                    s.option_query = rune::TextEdit::new("");
                    if !open {
                        tx.focus("opt-query", false);
                    }
                });
            let multi = col.kind == "multi_select";
            let query = s.option_query.text.trim().to_owned();
            let creates = !query.is_empty()
                && col.kind != "status"
                && !col
                    .options
                    .iter()
                    .any(|(o, _)| o.eq_ignore_ascii_case(&query));
            let find = row().w_full().px(4.0).pt(2.0).pb(4.0).child(
                text_input(&s.option_query, look.style(14.0, 20.0, 400.0))
                    .key("opt-query")
                    .w_full()
                    .px(8.0)
                    .py(5.0)
                    .radius(8.0)
                    .fill(look.wash())
                    .single_line()
                    .color(look.text())
                    .caret(look.fg(1.0), look.fg(0.18))
                    .placeholder(
                        if col.kind == "status" {
                            "Search for an option"
                        } else {
                            "Search or add an option"
                        },
                        look.faint(),
                    )
                    .label("Search options")
                    .on_edit(|s: &mut App| &mut s.option_query)
                    .on_submit({
                        let (n, t, current) = (n.clone(), target.clone(), value.chosen.clone());
                        move |s: &mut App, tx: &mut Tx| {
                            s.submit_option(t.as_deref(), &n, multi, &current, tx.clock())
                        }
                    }),
            );
            let mut menu = Menu::new(match page {
                None => format!("prop-menu-{name}"),
                Some(p) => format!("prop-menu-{p}-{name}"),
            })
            .label(name.to_owned())
            .trigger(trigger)
            .open(open)
            .placement(Placement::BottomStart)
            .min_width(200.0)
            .on_close(|s: &mut App| s.menu = None)
            .custom(find);
            let low = query.to_lowercase();
            for (opt, tint) in &col.options {
                if !opt.to_lowercase().contains(&low) {
                    continue;
                }
                let chosen = value.chosen.contains(opt);
                let (n, o, current, t) =
                    (n.clone(), opt.clone(), value.chosen.clone(), target.clone());
                let dot = row()
                    .size(10.0, 10.0)
                    .radius(5.0)
                    .fill(tint.map_or(look.faint(), |t| look.tint(t)));
                menu = menu.item(
                    MenuItem::new(opt.clone())
                        .key(format!("opt-{opt}"))
                        .lead(dot)
                        .checked(chosen)
                        .on_select_tx(move |s: &mut App, tx: &mut Tx| {
                            let v = if multi {
                                let mut next = current.clone();
                                if chosen {
                                    next.retain(|x| *x != o);
                                } else {
                                    next.push(o.clone());
                                }
                                PropValue::Many(next)
                            } else {
                                PropValue::Choose(Some(o.clone()))
                            };
                            s.set_prop_on(t.as_deref(), &n, v, tx.clock());
                        }),
                );
            }
            if creates {
                let (n, t, current) = (n.clone(), target.clone(), value.chosen.clone());
                menu = menu.item(
                    MenuItem::new(format!("Create “{query}”"))
                        .key("opt-create")
                        .icon(&icons::PLUS)
                        .on_select_tx(move |s: &mut App, tx: &mut Tx| {
                            s.submit_option(t.as_deref(), &n, multi, &current, tx.clock())
                        }),
                );
            }
            if !value.chosen.is_empty() && col.kind != "status" && query.is_empty() {
                let (n, t) = (n.clone(), target.clone());
                menu = menu
                    .separator()
                    .item(MenuItem::new("Clear").key("opt-clear").on_select_tx(
                        move |s: &mut App, tx: &mut Tx| {
                            let v = if multi {
                                PropValue::Many(Vec::new())
                            } else {
                                PropValue::Choose(None)
                            };
                            s.set_prop_on(t.as_deref(), &n, v, tx.clock());
                        },
                    ));
            }
            menu.build(&look.k, layer)
        }
        _ => {
            if let Some(edit) = s
                .prop_edit
                .as_ref()
                .filter(|e| e.name == name && e.page.as_deref() == page)
                .map(|e| &e.edit)
            {
                let hint = match col.kind.as_str() {
                    "date" => "YYYY-MM-DD",
                    "number" => "A number",
                    _ => "Empty",
                };
                return text_input(edit, look.style(14.0, 20.0, 400.0))
                    .key("prop-editor")
                    .w_full()
                    .single_line()
                    .color(look.text())
                    .caret(look.fg(1.0), look.fg(0.18))
                    .placeholder(hint, look.faint())
                    .label(name.to_owned())
                    .on_edit_opt(|s: &mut App| s.prop_edit.as_mut().map(|e| &mut e.edit))
                    .on_submit(|s: &mut App, tx: &mut Tx| s.commit_prop_edit(tx.clock()))
                    .on_escape(|s: &mut App, _: &mut Tx| s.prop_edit = None);
            }
            row()
                .key(format!("edit-{name}"))
                .w_full()
                .h(28.0)
                .px(6.0)
                .ml(-6.0)
                .radius(8.0)
                .center_y()
                .min_w(0.0)
                .hover_fill(look.wash())
                .cursor(Cursor::Text)
                .role("button")
                .label(format!("Edit {name}"))
                .child(shown)
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    s.start_prop_edit(target.as_deref(), &n, tx)
                })
        }
    }
}

pub fn database_header(s: &App, d: &Doc, look: &Look, layer: &mut Vec<El>) -> El {
    header(s, d, Kind::Database, look, layer)
}

fn draft(s: &App, look: &Look, empty_page: bool) -> El {
    let placeholder = if empty_page {
        "Start writing. # heading, - list, [] to-do, > quote"
    } else {
        "Write something…"
    };
    text_input(&s.draft, look.body())
        .key("draft")
        .w_full()
        .mt(2.0)
        .py(3.0)
        .single_line()
        .placeholder(placeholder, look.faint())
        .caret(look.fg(1.0), look.fg(0.18))
        .color(look.text())
        .label("New line")
        .on_edit(|s: &mut App| &mut s.draft)
        .on_input_key(|s: &mut App, ev: &KeyEvent, _: &mut Tx| s.draft_key(ev))
        .on_input_paste(|s: &mut App, c: &rune::ClipboardContent, _: &mut Tx| s.paste_into_draft(c))
        .on_submit(|s: &mut App, tx: &mut Tx| s.append_draft(tx))
        .on_escape(|s: &mut App, _: &mut Tx| s.cancel_draft())
}

/// A page's own block, with Notion's "+" and drag handle in the gutter while hovered: "+" adds
/// a line below with the "/" menu, the handle opens the block menu or drags the block.
fn top_level(
    s: &App,
    b: &Block,
    number: usize,
    first: bool,
    look: &Look,
    layer: &mut Vec<El>,
) -> El {
    let id = b.id.clone();
    let hovered = s.hover_block.as_deref() == Some(b.id.as_str());
    let open = s.menu == Some(MenuAt::Handle(b.id.clone()));
    let dragging = s
        .drag
        .as_ref()
        .filter(|d| d.moved && d.id == b.id)
        .is_some();
    let gutter_btn = |key: &str, glyph: &'static rune::Icon, label: &str| {
        row()
            .key(key.to_owned())
            .size(20.0, 24.0)
            .center()
            .radius(4.0)
            .hover(look.wash())
            .role("button")
            .label(label.to_owned())
            .child(icon(glyph, 16.0).color(look.faint()))
    };
    let handle = if (hovered || open || dragging) && !s.locked() {
        let (aid, gid) = (id.clone(), id.clone());
        let add = gutter_btn("add", &icons::PLUS, "Add a block below")
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut App| s.add_below(&aid));
        let grip = gutter_btn(
            "handle",
            &icons::GRIP_VERTICAL,
            "Drag to move, click for the block menu",
        )
        .fill(if open {
            look.wash()
        } else {
            Color::TRANSPARENT
        })
        .cursor(Cursor::Grab)
        .on_drag(move |s: &mut App, d: &mut rune::Drag, tx: &mut Tx| s.drag_block(&gid, d, tx));
        let mut menu = Menu::new(format!("handle-menu-{}", b.id))
            .label("Block")
            .trigger(grip)
            .open(open)
            .placement(Placement::BottomStart)
            .min_width(200.0)
            .on_close(|s: &mut App| {
                s.menu = None;
                s.submenu = false;
            });
        if open {
            for item in block_menu_items(s, &b.id) {
                menu = menu.item(item);
            }
        }
        row().gap(2.0).child(add).child(menu.build(&look.k, layer))
    } else {
        el()
    };
    let hid = id.clone();
    let mid = id.clone();
    let mut wrapper = row()
        .key(format!("b-{}", b.id))
        .w_full()
        .ml(-HANDLE_W)
        .data(BlockRef(b.id.clone()))
        .child(
            row()
                .key("gutter")
                .w(HANDLE_W)
                .h(30.0)
                .shrink_by(0.0)
                .center_y()
                .justify_end()
                .pr(2.0)
                .child(handle),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .opacity(if dragging { 0.4 } else { 1.0 })
                .child(render_block(s, b, 0, number, first, look, layer)),
        )
        .on_hover_change(move |s: &mut App, over: bool, tx: &mut Tx| {
            if over {
                s.hover_block = Some(hid.clone());
            } else if s.hover_block.as_deref() == Some(hid.as_str()) {
                s.hover_block = None;
            } else {
                tx.live_only();
            }
        })
        .on_secondary_press(move |s: &mut App, at: rune::PointerPress, _: &mut Tx| {
            s.submenu = false;
            s.menu = Some(MenuAt::Block(mid.clone(), at));
        });
    if let Some(line) = drop_line(s, &b.id, look) {
        wrapper = wrapper.child(line.ml(HANDLE_W));
    }
    if let Some(m) = comment_marker(s, &b.id, look) {
        wrapper = wrapper.child(m);
    }
    wrapper
}

/// Where a dragged block will land, as a line along the top or bottom of block `id`.
fn drop_line(s: &App, id: &str, look: &Look) -> Option<El> {
    let (_, before) = s.drag.as_ref()?.over.as_ref().filter(|(t, _)| t == id)?;
    let (top, bottom) = if *before {
        (Some(-2.0), None)
    } else {
        (None, Some(-2.0))
    };
    Some(
        el().key("drop-line")
            .pin(Some(0.0), top, Some(0.0), bottom)
            .h(3.0)
            .radius(1.5)
            .fill(look.tint(Tint::Blue).alpha(0.7))
            .a11y_hidden(),
    )
}

pub fn rich_text(t: &Text, style: TextStyle, color: Color, look: &Look) -> El {
    let mut content = String::new();
    let mut spans = Vec::new();
    let mut links = Vec::new();
    let mut strikes = Vec::new();
    for r in &t.0 {
        let start = content.len();
        content.push_str(&r.text);
        let end = content.len();
        if start == end {
            continue;
        }
        let mut sp = Span::new(start, end);
        let mut styled = false;
        if r.bold {
            sp = sp.bold();
            styled = true;
        }
        if r.italic {
            sp = sp.italic();
            styled = true;
        }
        if r.code {
            sp = sp
                .mono()
                .bg(look.fg(if look.dark { 0.09 } else { 0.06 }), 3.0);
            styled = true;
        }
        if let Some(t) = r.color {
            sp = sp.color(look.tint(t));
            styled = true;
        }
        if r.strike {
            strikes.push((start, end, None));
        }
        if let Some(t) = r.background {
            sp = sp.bg(look.tint(t).alpha(0.18), 2.0);
            styled = true;
        }
        if let Some(atom) = &r.atom {
            let page =
                matches!(atom, Atom::Mention(m) if m["type"] == "page" || m["type"] == "database");
            if r.color.is_none() && !page {
                sp = sp.color(look.muted());
            }
            sp = sp.bg(look.wash(), 0.0);
            styled = true;
        } else if r.underline || r.href.is_some() {
            sp = sp.underline(look.fg(0.3));
            styled = true;
        }
        if styled {
            spans.push(sp);
        }
        if let Some(h) = &r.href {
            links.push(Link::new(start..end, h.clone()).href(h.clone()));
        }
    }
    let mut e = rich(content, spans)
        .font(style)
        .color(color)
        .strikes(strikes);
    let has_links = !links.is_empty();
    for l in links {
        e = e.link(l);
    }
    if has_links {
        e = e.on_link(|s: &mut App, id: &str, tx: &mut Tx| s.follow_link(id, tx));
    }
    e
}

/// A simple table's cell: a field like a block's text, read-only where the editor would lose
/// something or the page is locked.
fn table_cell(s: &App, row: &str, col: usize, t: &Text, style: TextStyle, look: &Look) -> El {
    let editing = s
        .cell_edit
        .as_ref()
        .filter(|c| c.row == row && c.col == col);
    if editing.is_none() && (!t.is_editable() || s.locked()) {
        return rich_text(t, style, look.text(), look).selectable(true);
    }
    let fresh;
    let edit = match editing {
        Some(c) => &c.edit,
        None => {
            fresh = editor::to_edit(t, look.dark);
            &fresh
        }
    };
    let (r1, r2) = (row.to_owned(), row.to_owned());
    text_input(edit, style)
        .key(crate::tables::cell_key(row, col))
        .w_full()
        .min_w(0.0)
        .color(look.text())
        .caret(look.fg(1.0), look.fg(0.18))
        .rich_style(RichStyle {
            code_fg: None,
            code_bg: look.fg(if look.dark { 0.09 } else { 0.06 }),
            code_block_bg: look.wash(),
            link: look.text(),
            quote_bar: look.fg(0.3),
            marker: None,
        })
        .label("Table cell")
        .on_edit_opt(move |s: &mut App| s.cell_field(&r1, col))
        .on_focus_change(move |s: &mut App, focused: bool, _: &mut Tx| {
            s.cell_focus(&r2, col, focused)
        })
        .on_input_key(|s: &mut App, ev: &KeyEvent, tx: &mut Tx| s.cell_key(ev, tx))
        .on_link(|s: &mut App, url: &str, tx: &mut Tx| s.follow_link(url, tx))
}

/// A block's text: a field that takes the caret where it's clicked, with its styles and
/// mentions, or read-only where the editor would lose something (highlights, mentions the API
/// can't write back).
fn block_text(s: &App, b: &Block, t: &Text, style: TextStyle, color: Color, look: &Look) -> El {
    let editing = s.editing.as_ref().filter(|e| e.block == b.id);
    if editing.is_none() && (!editable(b) || s.locked()) {
        return rich_text(t, style, color, look)
            .key("text")
            .w_full()
            .grow(1.0)
            .min_w(0.0)
            .selectable(true);
    }
    let fresh;
    let edit = match editing {
        Some(e) => &e.edit,
        None => {
            fresh = editor::to_edit(t, look.dark);
            &fresh
        }
    };
    let (wash, text, muted) = (look.wash(), look.text(), look.muted());
    let (id, fid) = (b.id.clone(), b.id.clone());
    let field = text_input(edit, style)
        .key("text")
        .w_full()
        .grow(1.0)
        .min_w(0.0)
        .color(color)
        .caret(look.fg(1.0), look.fg(0.18))
        .rich_style(RichStyle {
            code_fg: None,
            code_bg: look.fg(if look.dark { 0.09 } else { 0.06 }),
            code_block_bg: look.wash(),
            link: look.text(),
            quote_bar: look.fg(0.3),
            marker: None,
        })
        .pill_style(move |id| {
            let page = matches!(
                editor::pill_atom(id),
                Some(Atom::Mention(m)) if m["type"] == "page" || m["type"] == "database"
            );
            PillStyle::new()
                .bg(wash)
                .fg(if page { text } else { muted })
                .radius(3.0)
                .pad_x(0.0)
                .margin_x(0.0)
        })
        .placeholder(
            if editing.is_some() {
                "Type '/' for commands"
            } else {
                ""
            },
            look.faint(),
        )
        .label("Block text")
        .on_edit_opt(move |s: &mut App| s.field(&id))
        .on_focus_change(move |s: &mut App, focused: bool, _: &mut Tx| {
            s.field_focus(&fid, focused);
        })
        .on_input_key(|s: &mut App, ev: &KeyEvent, tx: &mut Tx| s.field_key(ev, tx))
        .on_input_paste(|s: &mut App, c: &rune::ClipboardContent, _: &mut Tx| s.paste_into_block(c))
        .on_submit(|s: &mut App, tx: &mut Tx| s.split_block(tx))
        .on_link(|s: &mut App, url: &str, tx: &mut Tx| s.follow_link(url, tx));
    if editing.is_some() {
        field.drawn_rect_into(&s.field_rect)
    } else {
        field
    }
}

fn render_blocks(
    s: &App,
    blocks: &[Block],
    depth: u8,
    look: &Look,
    layer: &mut Vec<El>,
) -> Vec<El> {
    blocks
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let mut e = render_block(s, b, depth, numbering(blocks, i), i == 0, look, layer)
                .key(format!("b-{}", b.id))
                .data(BlockRef(b.id.clone()));
            if let Some(line) = drop_line(s, &b.id, look) {
                e = e.child(line);
            }
            if let Some(m) = comment_marker(s, &b.id, look) {
                e = e.child(m);
            }
            e
        })
        .collect()
}

/// The mark in a block's right margin when it has comments: their count, opening them.
fn comment_marker(s: &App, id: &str, look: &Look) -> Option<El> {
    let n = match s.comments.get(id) {
        Some(crate::Comments::Ready(list)) if !list.is_empty() => list.len(),
        _ => return None,
    };
    let open = s.comment_on.as_deref() == Some(id) && s.comments_pane.is_open();
    let bid = id.to_owned();
    Some(
        row()
            .key("comment-marker")
            .pin(None, Some(2.0), Some(-52.0), None)
            .h(24.0)
            .px(6.0)
            .gap(4.0)
            .radius(6.0)
            .center_y()
            .fill(if open {
                look.wash()
            } else {
                Color::TRANSPARENT
            })
            .hover_fill(look.wash())
            .cursor(Cursor::Pointer)
            .role("button")
            .label(format!(
                "{n} comment{} on this block",
                if n == 1 { "" } else { "s" }
            ))
            .child(icon(&icons::COMMENT, 14.0).color(look.muted()))
            .child(
                text(n.to_string())
                    .font(look.style(12.0, 16.0, 500.0))
                    .color(look.muted()),
            )
            .on_press(move |s: &mut App, tx: &mut Tx| s.comment_on_block(&bid, tx)),
    )
}

fn children(s: &App, b: &Block, depth: u8, look: &Look, layer: &mut Vec<El>) -> Option<El> {
    if b.unloaded {
        return Some(
            text("Loading…")
                .key("children-loading")
                .font(look.style(14.0, 22.0, 400.0))
                .color(look.faint())
                .py(2.0),
        );
    }
    (!b.children.is_empty()).then(|| {
        col()
            .key("children")
            .w_full()
            .gap(2.0)
            .children(render_blocks(s, &b.children, depth + 1, look, layer))
    })
}

fn marker(content: El) -> El {
    row().w(24.0).h(24.0).shrink_by(0.0).center().child(content)
}

fn render_block(
    s: &App,
    b: &Block,
    depth: u8,
    number: usize,
    first: bool,
    look: &Look,
    layer: &mut Vec<El>,
) -> El {
    let k = &look.k;
    let body = look.body();
    let mut item_row = |lead: El, t: &Text, color: Color| {
        let mut content = col()
            .grow(1.0)
            .min_w(0.0)
            .gap(2.0)
            .child(block_text(s, b, t, body, color, look));
        if let Some(c) = children(s, b, depth, look, layer) {
            content = content.child(c);
        }
        row().w_full().gap(2.0).child(lead).child(content)
    };
    match &b.kind {
        BlockKind::Paragraph(t) => {
            let mut c = col()
                .w_full()
                .py(3.0)
                .child(block_text(s, b, t, body, look.text(), look));
            if let Some(ch) = children(s, b, depth, look, layer) {
                c = c.child(ch.pl(24.0));
            }
            c
        }
        BlockKind::Heading {
            level,
            text: t,
            toggle,
        } => {
            let (style, top) = match level {
                1 => (look.style(26.0, 34.0, 500.0), 26.0),
                2 => (look.style(21.0, 28.0, 500.0), 18.0),
                _ => (look.style(17.0, 24.0, 500.0), 12.0),
            };
            let top = if first && depth == 0 { 0.0 } else { top };
            let heading = block_text(s, b, t, style, look.fg(1.0), look).role("heading");
            if *toggle {
                let open = s.open_toggles.contains(&b.id);
                let mut c = col().w_full().pt(top).pb(2.0).child(
                    row()
                        .w_full()
                        .gap(2.0)
                        .center_y()
                        .child(marker(disclosure(b, open, look)))
                        .child(heading),
                );
                if open && let Some(ch) = children(s, b, depth, look, layer) {
                    c = c.child(ch.pl(26.0));
                }
                c
            } else {
                col().w_full().pt(top).pb(2.0).child(heading)
            }
        }
        BlockKind::Bulleted(t) => {
            let glyph = ["•", "◦", "▪"][usize::from(depth % 3)];
            item_row(
                marker(
                    text(glyph)
                        .font(look.style(17.0, 24.0, 400.0))
                        .color(look.text()),
                ),
                t,
                look.text(),
            )
            .py(1.0)
        }
        BlockKind::Numbered(t) => item_row(
            marker(text(format!("{number}.")).font(body).color(look.text())),
            t,
            look.text(),
        )
        .py(1.0),
        BlockKind::Todo { text: t, checked } => {
            let id = b.id.clone();
            let checked = *checked;
            let check = nu::Checkbox::new(checked)
                .on_toggle(move |s: &mut App| s.set_checked(&id, !checked))
                .build(&look.t)
                .label(t.to_plain())
                .key("check");
            item_row(
                marker(check),
                t,
                if checked { look.faint() } else { look.text() },
            )
            .py(1.0)
        }
        BlockKind::Toggle(t) => {
            let open = s.open_toggles.contains(&b.id);
            let mut content = col().grow(1.0).min_w(0.0).gap(2.0).child(block_text(
                s,
                b,
                t,
                body,
                look.text(),
                look,
            ));
            if open {
                content = match children(s, b, depth, look, layer) {
                    Some(c) => content.child(c),
                    None => content.child(text("Empty toggle").font(body).color(look.faint())),
                };
            }
            row()
                .w_full()
                .gap(2.0)
                .py(1.0)
                .child(marker(disclosure(b, open, look)))
                .child(content)
        }
        BlockKind::Quote(t) => {
            let mut content = col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .pl(14.0)
                .child(block_text(
                    s,
                    b,
                    t,
                    look.style(16.0, 26.0, 400.0),
                    look.text(),
                    look,
                ));
            if let Some(c) = children(s, b, depth, look, layer) {
                content = content.child(c);
            }
            row()
                .w_full()
                .my(4.0)
                .child(
                    el().key("bar")
                        .w(3.0)
                        .radius(1.5)
                        .fill(look.fg(0.8))
                        .shrink_by(0.0),
                )
                .child(content)
        }
        BlockKind::Callout { icon: ic, text: t } => {
            let mut content = col().grow(1.0).min_w(0.0).gap(2.0).child(block_text(
                s,
                b,
                t,
                body,
                look.text(),
                look,
            ));
            if let Some(c) = children(s, b, depth, look, layer) {
                content = content.child(c);
            }
            let lead = match ic {
                PageIcon::Emoji(e) => text(e.clone()).font(look.style(18.0, 24.0, 400.0)),
                PageIcon::None => icon(&icons::INFO, 18.0).color(look.muted()),
            };
            row()
                .w_full()
                .my(4.0)
                .padding(16.0)
                .gap(12.0)
                .radius(14.0)
                .continuous_corners()
                .fill(look.wash())
                .child(row().key("lead").h(24.0).center_y().child(lead))
                .child(content)
        }
        BlockKind::Code { code, language } => {
            crate::code::code_block(s, b, code, language, look, layer)
        }
        BlockKind::Divider => col()
            .w_full()
            .py(10.0)
            .child(el().w_full().h(1.0).fill(look.line())),
        BlockKind::ChildDatabase(_)
            if s.docs.get(&b.id).is_some_and(|d| {
                matches!(d.body, crate::notion::Body::Database { inline: true, .. })
            }) =>
        {
            s.docs
                .get(&b.id)
                .map_or_else(el, |d| crate::database::inline(s, d, look, layer))
        }
        BlockKind::ChildPage(title) | BlockKind::ChildDatabase(title) => {
            let kind = if matches!(b.kind, BlockKind::ChildDatabase(_)) {
                Kind::Database
            } else {
                Kind::Page
            };
            let ic = s.item(&b.id).map_or(PageIcon::None, |i| i.icon.clone());
            let shown = if title.trim().is_empty() {
                "Untitled".to_owned()
            } else {
                title.clone()
            };
            let (id, t) = (b.id.clone(), title.clone());
            row()
                .w_full()
                .h(32.0)
                .px(2.0)
                .gap(8.0)
                .center_y()
                .radius(8.0)
                .hover_fill(look.wash())
                .cursor(Cursor::Pointer)
                .role("link")
                .label(shown.clone())
                .child(
                    row()
                        .key("lead")
                        .w(20.0)
                        .center()
                        .child(page_icon(&ic, kind, 18.0, look)),
                )
                .child(
                    rich(
                        shown.clone(),
                        vec![Span::new(0, shown.len()).underline(look.fg(0.24))],
                    )
                    .font(look.style(15.0, 24.0, 500.0))
                    .color(look.text())
                    .truncate(),
                )
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    s.open_child_block(&t, &id, kind, tx.mods().cmd)
                })
        }
        BlockKind::Table { header_row } => {
            let mut grid = col()
                .w_full()
                .my(6.0)
                .radius(10.0)
                .continuous_corners()
                .border(1.0, look.line())
                .clip_rounded(10.0);
            for (ri, r) in b.children.iter().enumerate() {
                let BlockKind::TableRow(cells) = &r.kind else {
                    continue;
                };
                let head = *header_row && ri == 0;
                let mut line = row().key(format!("tr-{}", r.id)).w_full();
                if ri > 0 {
                    line = line.border_sides([1.0, 0.0, 0.0, 0.0], look.line());
                }
                if head {
                    line = line.fill(look.wash());
                }
                for (ci, c) in cells.iter().enumerate() {
                    let mut cell = col()
                        .key(format!("c{ci}"))
                        .grow(1.0)
                        .min_w(0.0)
                        .px(12.0)
                        .py(8.0);
                    if ci > 0 {
                        cell = cell.border_sides([0.0, 0.0, 0.0, 1.0], look.line());
                    }
                    let style = look.style(14.0, 21.0, if head { 500.0 } else { 400.0 });
                    line = line.child(cell.child(table_cell(s, &r.id, ci, c, style, look)));
                }
                grid = grid.child(line);
            }
            let table = b.id.clone();
            col()
                .w_full()
                .hover_group()
                .child(grid)
                .children((!s.locked()).then(|| {
                    row()
                        .key("add-row")
                        .w_full()
                        .h(24.0)
                        .mt(-4.0)
                        .center()
                        .radius(6.0)
                        .group_opacity(0.0, 1.0)
                        .hover_fill(look.wash())
                        .cursor(Cursor::Pointer)
                        .role("button")
                        .label("Add a row")
                        .child(icon(&icons::PLUS, 14.0).color(look.muted()))
                        .on_press(move |s: &mut App, tx: &mut Tx| {
                            s.commit_cell();
                            if let Some(made) = s.add_table_row(&table) {
                                s.cell_focus(&made, 0, true);
                                tx.focus(crate::tables::cell_key(&made, 0), false);
                            }
                        })
                }))
        }
        BlockKind::TableRow(_) => el(),
        BlockKind::Columns => row()
            .w_full()
            .gap(32.0)
            .py(4.0)
            .children(b.children.iter().map(|c| {
                col()
                    .key(format!("col-{}", c.id))
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .children(render_blocks(s, &c.children, depth, look, layer))
            })),
        BlockKind::Column => {
            col()
                .w_full()
                .children(render_blocks(s, &b.children, depth, look, layer))
        }
        BlockKind::Image { url, caption } => image(s, url, caption, look),
        BlockKind::Synced => {
            col()
                .w_full()
                .gap(2.0)
                .children(render_blocks(s, &b.children, depth, look, layer))
        }
        BlockKind::LinkToPage { id, kind } => {
            let item = s.item(id);
            let title = item
                .map_or("Untitled", |i| i.title_or_untitled())
                .to_owned();
            let ic = item.map_or(PageIcon::None, |i| i.icon.clone());
            let (id, kind) = (id.clone(), *kind);
            row()
                .w_full()
                .h(32.0)
                .px(2.0)
                .gap(8.0)
                .center_y()
                .radius(8.0)
                .hover_fill(look.wash())
                .cursor(Cursor::Pointer)
                .role("link")
                .label(title.clone())
                .child(
                    row()
                        .key("lead")
                        .w(20.0)
                        .center()
                        .child(page_icon(&ic, kind, 18.0, look)),
                )
                .child(
                    rich(
                        title.clone(),
                        vec![Span::new(0, title.len()).underline(look.fg(0.24))],
                    )
                    .font(look.style(15.0, 24.0, 500.0))
                    .color(look.text())
                    .truncate(),
                )
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    s.open_child_block(&title, &id, kind, tx.mods().cmd)
                })
        }
        BlockKind::TableOfContents => {
            let mut list = col().w_full().py(4.0).gap(2.0);
            let headings = s
                .current_doc()
                .map(|d| match &d.body {
                    Body::Page { blocks, .. } => blocks
                        .iter()
                        .filter_map(|h| match &h.kind {
                            BlockKind::Heading { level, text: t, .. } => {
                                Some((h.id.clone(), *level, t.to_plain()))
                            }
                            _ => None,
                        })
                        .collect::<Vec<_>>(),
                    Body::Database { .. } => Vec::new(),
                })
                .unwrap_or_default();
            let top = headings.iter().map(|h| h.1).min().unwrap_or(1);
            for (hid, level, title) in headings {
                let target = format!("b-{hid}");
                list = list.child(
                    text(title)
                        .key(format!("toc-{hid}"))
                        .font(look.style(14.0, 24.0, 400.0))
                        .color(look.muted())
                        .pl(f32::from(level - top) * 16.0)
                        .cursor(Cursor::Pointer)
                        .role("link")
                        .on_press(move |_: &mut App, tx: &mut Tx| {
                            tx.scroll_into_view(target.clone())
                        }),
                );
            }
            list
        }
        BlockKind::Breadcrumb => {
            let trail = s.current.as_deref().map(|c| {
                let mut names: Vec<String> = s
                    .ancestors(c)
                    .iter()
                    .map(|a| a.title_or_untitled().to_owned())
                    .collect();
                names.push(s.current_doc().map(|d| d.title.clone()).unwrap_or_default());
                names.join(" / ")
            });
            text(trail.unwrap_or_default())
                .font(look.style(14.0, 22.0, 400.0))
                .color(look.muted())
                .py(3.0)
        }
        BlockKind::Link { label, url, kind }
            if matches!(kind.as_str(), "file" | "pdf" | "video" | "audio") =>
        {
            file_row(label, url, kind, look)
        }
        BlockKind::Link { label, url, .. } => link_row(label, url, &icons::LINK, look),
        BlockKind::Equation(expr) => crate::code::equation_block(s, b, expr, look),
        BlockKind::Unsupported(name) => text(format!("{} isn't shown here yet", capitalise(name)))
            .font(look.style(14.0, 22.0, 400.0))
            .color(look.faint())
            .py(3.0),
    }
}

fn image(s: &App, url: &str, caption: &str, look: &Look) -> El {
    let mut c = col().w_full().my(6.0).gap(6.0);
    let frame = match s.images.get(url) {
        Some(Ok(img)) if img.is_ready() && img.error().is_none() => el()
            .key("image")
            .w_full()
            .pixels(img.pixels())
            .radius(10.0)
            .continuous_corners()
            .label(if caption.is_empty() { "Image" } else { caption })
            .role("img"),
        Some(Ok(img)) if img.error().is_some() => {
            return link_row(
                if caption.is_empty() { "Image" } else { caption },
                url,
                &icons::IMAGE,
                look,
            );
        }
        Some(Err(e)) if !e.is_empty() => {
            return link_row(
                if caption.is_empty() { "Image" } else { caption },
                url,
                &icons::IMAGE,
                look,
            );
        }
        _ if s.images.contains_key(url) => row()
            .key("image-loading")
            .w_full()
            .h(220.0)
            .radius(10.0)
            .continuous_corners()
            .fill(look.wash())
            .center()
            .child(Spinner::new().size(16.0).build(&look.k)),
        _ => {
            return link_row(
                if caption.is_empty() { "Image" } else { caption },
                url,
                &icons::IMAGE,
                look,
            );
        }
    };
    c = c.child(frame);
    if !caption.is_empty() {
        c = c.child(
            text(caption.to_owned())
                .font(look.style(13.0, 19.0, 400.0))
                .color(look.muted())
                .wrap(),
        );
    }
    c
}

/// A file, PDF, video or audio block: a card with its kind's mark and its name, which opens
/// the file. While it's still uploading it has no address yet, and says so.
fn file_row(label: &str, url: &str, kind: &str, look: &Look) -> El {
    let (glyph, what) = match kind {
        "pdf" => (&icons::FILE_TEXT, "PDF"),
        "video" => (&icons::VIDEO, "Video"),
        "audio" => (&icons::MUSIC, "Audio"),
        _ => (&icons::PAPERCLIP, "File"),
    };
    let name = if label.trim().is_empty() {
        what.to_owned()
    } else {
        label.to_owned()
    };
    let uploading = url.is_empty();
    let u = url.to_owned();
    row()
        .w_full()
        .my(2.0)
        .h(44.0)
        .px(12.0)
        .gap(10.0)
        .center_y()
        .radius(10.0)
        .continuous_corners()
        .fill(look.wash())
        .hover_fill(look.selected())
        .cursor(if uploading {
            Cursor::Default
        } else {
            Cursor::Pointer
        })
        .role("link")
        .label(format!("{what}: {name}"))
        .child(icon(glyph, 18.0).color(look.muted()))
        .child(
            text(name)
                .font(look.style(14.0, 20.0, 500.0))
                .color(look.text())
                .truncate()
                .shrink(),
        )
        .child(el().grow(1.0))
        .child(
            text(if uploading { "Uploading…" } else { what })
                .font(look.style(12.0, 16.0, 400.0))
                .color(look.faint()),
        )
        .on_press(move |s: &mut App, tx: &mut Tx| {
            if !u.is_empty() {
                s.follow_link(&u, tx);
            }
        })
}

fn link_row(label: &str, url: &str, glyph: &'static rune::Icon, look: &Look) -> El {
    let u = url.to_owned();
    row()
        .w_full()
        .h(32.0)
        .px(2.0)
        .gap(8.0)
        .center_y()
        .radius(8.0)
        .hover_fill(look.wash())
        .cursor(Cursor::Pointer)
        .role("link")
        .label(label.to_owned())
        .child(
            row()
                .key("lead")
                .w(20.0)
                .center()
                .child(icon(glyph, 16.0).color(look.muted())),
        )
        .child(
            text(label.to_owned())
                .font(look.style(14.0, 22.0, 400.0))
                .color(look.muted())
                .truncate(),
        )
        .on_press(move |s: &mut App, tx: &mut Tx| {
            if !u.is_empty() {
                s.follow_link(&u, tx);
            }
        })
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

fn disclosure(b: &Block, open: bool, look: &Look) -> El {
    let id = b.id.clone();
    nu::Button::icon_only(if open {
        &icons::CARET_DOWN
    } else {
        &icons::CARET_RIGHT
    }, if open { "Collapse" } else { "Expand" })
        .variant(nu::ButtonVariant::GhostMuted)
        .size(nu::ButtonSize::Xs)
        .on_press(move |s: &mut App| s.toggle_block(&id))
        .build(&look.t)
    .key("toggle")
}
