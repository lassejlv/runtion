//! Everything drawn: the shell, the page tree, a page's blocks, a database, the search palette.

use std::borrow::Cow;

use rune::text::{Link, Span};
use rune::tok::TextStyle;
use rune::{Color, Cursor, Cx, El, Icon, SystemMaterial, Tx, WindowBackdrop, col, el, icon, oklch, rich, row, spacer, text, text_input};
use rune_kit::shell::{Sidebar, SidebarRow, SidebarToggle, SplitView, Toolbar};
use rune_kit::{
    ButtonMetrics, BySize, Cell, Checkbox, ControlSize, Dialog, IconButton, IconButtonMetrics, IconButtonVariant, Kit, Menu, MenuItem,
    PaletteFocus, PaletteSeed, Placement, Skeleton, Spinner, Table, TableColumn, TextInput, glyphs,
};

use crate::notion::{Block, BlockKind, Body, Doc, Icon as PageIcon, Item, Kind, Text, Tint};
use crate::{App, Load, Sync};

/// How much of the page colour frosts the blurred desktop: about 30% where the system material
/// carries its own tint (macOS, Windows), more over Wayland's untinted compositor blur.
const FROST: f32 = 0.3;
const FROST_UNTINTED: f32 = 0.5;
const READING_W: f32 = 720.0;
const GUTTER: f32 = 56.0;

static PAGE: Icon = Icon {
    name: "runtion-page",
    view: 16.0,
    body: r#"<path d="M4.5 2.5H9L11.5 5V13.5H4.5Z" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round" fill="none"/><path d="M6.5 8H9.5M6.5 10.5H9.5" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/>"#,
};
static DATABASE: Icon = Icon {
    name: "runtion-database",
    view: 16.0,
    body: r#"<rect x="2.5" y="3" width="11" height="10" rx="2" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M2.5 6.5H13.5M6.5 6.5V13" stroke="currentColor" stroke-width="1.2"/>"#,
};
static OPEN_OUT: Icon = Icon {
    name: "runtion-open-out",
    view: 16.0,
    body: r#"<path d="M6.5 3.5H4A1.5 1.5 0 0 0 2.5 5V12A1.5 1.5 0 0 0 4 13.5H11A1.5 1.5 0 0 0 12.5 12V9.5" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" fill="none"/><path d="M9 2.5H13.5V7M13.5 2.5L7.5 8.5" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
};
static LINK: Icon = Icon {
    name: "runtion-link",
    view: 16.0,
    body: r#"<path d="M7 9A2.5 2.5 0 0 0 10.5 9L12.5 7A2.5 2.5 0 0 0 9 3.5L8.25 4.25M9 7A2.5 2.5 0 0 0 5.5 7L3.5 9A2.5 2.5 0 0 0 7 12.5L7.75 11.75" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" fill="none"/>"#,
};

/// Type and colour for one theme, shared by everything below.
pub struct Look {
    pub k: Kit,
    pub ink: Color,
    pub dark: bool,
}

impl Look {
    fn fg(&self, a: f32) -> Color {
        self.ink.alpha(a)
    }
    fn text(&self) -> Color {
        self.fg(if self.dark { 0.86 } else { 0.84 })
    }
    fn muted(&self) -> Color {
        self.fg(if self.dark { 0.54 } else { 0.56 })
    }
    fn faint(&self) -> Color {
        self.fg(if self.dark { 0.34 } else { 0.30 })
    }
    fn line(&self) -> Color {
        self.fg(if self.dark { 0.08 } else { 0.06 })
    }
    fn wash(&self) -> Color {
        self.fg(if self.dark { 0.05 } else { 0.04 })
    }
    fn style(&self, size: f32, line: f32, weight: f32) -> TextStyle {
        TextStyle { size, line_height: line, weight, ..self.k.ty.body }
    }
    fn body(&self) -> TextStyle {
        self.style(15.0, 24.0, 400.0)
    }
    fn mono(&self) -> TextStyle {
        TextStyle { size: 13.0, line_height: 21.0, ..self.k.ty.mono }
    }
    fn tint(&self, t: Tint) -> Color {
        let hue = match t {
            Tint::Gray => return self.muted(),
            Tint::Brown => 55.0,
            Tint::Orange => 50.0,
            Tint::Yellow => 85.0,
            Tint::Green => 150.0,
            Tint::Blue => 245.0,
            Tint::Purple => 300.0,
            Tint::Pink => 350.0,
            Tint::Red => 25.0,
        };
        let chroma = if matches!(t, Tint::Brown) { 0.06 } else { 0.13 };
        if self.dark { oklch(0.74, chroma, hue) } else { oklch(0.55, chroma, hue) }
    }
}

fn kit(dark: bool) -> Kit {
    let hex = |h: &str| rune::color::hex(h).expect("a valid colour");
    let seed = if dark {
        PaletteSeed { bg: hex("#0A0A0A"), fg: hex("#FFFFFF"), accent: hex("#EDEDED") }
    } else {
        PaletteSeed { bg: hex("#FFFFFF"), fg: hex("#000000"), accent: hex("#171717") }
    };
    let mut k = Kit::from_palette_focus(seed, PaletteFocus::Ink);
    k.metrics.button = Some(BySize { regular: ButtonMetrics { height: 32.0, padding_x: 14.0, radius: 10.0, icon: 16.0 }, ..ButtonMetrics::kit(&k) });
    k.metrics.icon_button = Some(BySize { regular: IconButtonMetrics { size: 32.0, radius: 10.0, icon: 16.0 }, ..IconButtonMetrics::kit(&k) });
    k.radius.lg = 16.0;
    k
}

/// The page's alpha over the desktop: frosted where something blurs what's behind the window,
/// solid where nothing would (X11, reduced transparency, or the setting off).
fn page_alpha(s: &App, cx: &Cx<App>) -> f32 {
    if !s.translucent || cx.system_reduced_transparency() {
        return 1.0;
    }
    match cx.window_backdrop() {
        WindowBackdrop::Blur => FROST_UNTINTED,
        b if b.is_active() => FROST,
        _ if cfg!(target_os = "macos") => FROST,
        _ if s.assume_blur => FROST_UNTINTED,
        _ => 1.0,
    }
}

pub fn shortcut(key: &str) -> String {
    if cfg!(target_os = "macos") { format!("⌘{key}") } else { format!("Ctrl {key}") }
}

pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    let dark = cx.system_dark();
    let alpha = page_alpha(s, cx);
    let mut k = kit(dark);
    let hex = |h: &str| rune::color::hex(h).expect("a valid colour");
    let (ground, panel, panel_alpha) = if dark { (hex("#0A0A0A"), hex("#111111"), 0.74) } else { (hex("#F5F5F5"), Color::WHITE, 0.80) };
    k.c.bg_deep = ground.alpha(alpha);
    k.c.bg_base = panel.alpha(if alpha < 1.0 { panel_alpha } else { 1.0 });
    k.c.border_muted = if dark { Color::WHITE.alpha(0.08) } else { Color::BLACK.alpha(0.07) };
    let look = Look { ink: if dark { Color::WHITE } else { Color::BLACK }, dark, k };
    let k = &look.k;

    let mut layer = Vec::new();
    let side = sidebar(s, &look, &mut layer);
    let shell = SplitView::new(main_panel(s, &look))
        .sidebar(&s.sidebar, |s: &mut App| &mut s.sidebar, side)
        .toolbar(toolbar(s, &look))
        .titlebar_inset(cx.titlebar_inset())
        .frame_inset(8.0)
        .toolbar_in_panel()
        .sidebar_padding(10.0, 10.0)
        .sidebar_toggle(SidebarToggle::new().in_header())
        .reduced_motion(cx.is_reduced_motion())
        .build(k);
    if s.palette.is_some() {
        palette(s, &look, &mut layer);
    }
    let mut root = el().key("window").w_full().h_full().child(shell);
    if alpha < 1.0 && cfg!(target_os = "macos") {
        root = root.system_material(SystemMaterial::Sidebar);
    }
    rune_kit::root(root, layer)
}

fn page_icon(ic: &PageIcon, kind: Kind, size: f32, look: &Look) -> El {
    match ic {
        PageIcon::Emoji(e) => text(e.clone()).font(look.style(size * 0.9, size, 400.0)).a11y_hidden(),
        PageIcon::None => icon(if kind == Kind::Database { &DATABASE } else { &PAGE }, size).color(look.muted()).a11y_hidden(),
    }
}

fn sidebar(s: &App, look: &Look, layer: &mut Vec<El>) -> El {
    let k = &look.k;
    let mut sb = Sidebar::new().label("Pages").header(
        SidebarRow::new("Search")
            .icon(&glyphs::SEARCH)
            .detail(shortcut("K"))
            .on_select(|s: &mut App, tx: &mut Tx| s.open_palette(tx))
            .build(k)
            .key("nav-search"),
    );
    match &s.sync {
        Sync::Loading if s.items.is_empty() => {
            sb = sb.child(col().key("nav-loading").w_full().px(10.0).pt(6.0).child(Skeleton::new().lines(6).build(k)));
        }
        Sync::Failed(e) if s.items.is_empty() => {
            sb = sb.child(
                col()
                    .key("nav-error")
                    .w_full()
                    .px(10.0)
                    .pt(6.0)
                    .gap(10.0)
                    .child(text(e.clone()).font(k.ty.ui).color(look.muted()).wrap())
                    .child(row().child(rune_kit::Button::new("Try again").on_press(|s: &mut App| s.reload()).build(k).key("nav-retry"))),
            );
        }
        _ => {
            let mut rows = Vec::new();
            tree_rows(s, None, 0, look, &mut rows);
            for r in rows {
                sb = sb.child(r);
            }
        }
    }
    let mut footer = col().key("nav-footer").w_full().gap(6.0);
    if s.sync == Sync::Demo {
        footer = footer.child(text("Demo workspace. Set NOTION_TOKEN to open yours.").key("demo-note").font(k.ty.small).color(look.faint()).wrap().px(10.0));
    }
    let name = s.first_name.clone().unwrap_or_else(|| "Account".into());
    let initial = name.chars().next().unwrap_or('A').to_uppercase().to_string();
    let avatar = row()
        .size(20.0, 20.0)
        .radius(10.0)
        .center()
        .fill(look.fg(if look.dark { 0.14 } else { 0.10 }))
        .child(text(initial).font(k.ty.text_xsmall_medium).color(look.text()));
    let trigger = SidebarRow::new(name).avatar(avatar).height(36.0).on_select(|s: &mut App, _: &mut Tx| s.user_menu = !s.user_menu).build(k).key("user");
    let menu = Menu::new("user-menu")
        .label("Account")
        .trigger(trigger)
        .open(s.user_menu)
        .placement(Placement::TopStart)
        .on_close(|s: &mut App| s.user_menu = false)
        .item(MenuItem::new("Translucent window").key("menu-translucent").checked(s.translucent).on_select(|s: &mut App| s.toggle_translucent()))
        .item(MenuItem::new("Reload").key("menu-reload").shortcut(shortcut("R")).on_select(|s: &mut App| s.reload()))
        .item(MenuItem::new("Open Notion").key("menu-notion").on_select_tx(|s: &mut App, tx: &mut Tx| {
            s.user_menu = false;
            s.follow_link("https://www.notion.so", tx);
        }))
        .build(k, layer);
    footer = footer.child(menu);
    sb.footer(footer).build(k)
}

fn tree_rows(s: &App, parent: Option<&str>, depth: u8, look: &Look, out: &mut Vec<El>) {
    let k = &look.k;
    for item in s.children_of(parent) {
        let id = item.id.clone();
        let open = s.expanded.contains(&id);
        let kids = s.has_children(&id);
        let mut r = SidebarRow::new(item.title_or_untitled())
            .avatar(page_icon(&item.icon, item.kind, 16.0, look))
            .depth(depth)
            .selected(s.current.as_deref() == Some(id.as_str()))
            .on_select({
                let id = id.clone();
                move |s: &mut App, _: &mut Tx| s.navigate(&id, true)
            });
        if kids {
            let id = id.clone();
            r = r.trailing(
                IconButton::new(if open { &glyphs::CHEVRON_DOWN } else { &glyphs::CHEVRON_RIGHT })
                    .variant(IconButtonVariant::GhostMuted)
                    .control_size(ControlSize::Small)
                    .label(if open { "Collapse" } else { "Expand" })
                    .on_press(move |s: &mut App| s.toggle_expanded(&id))
                    .build(k)
                    .key("disclosure"),
            );
        }
        out.push(r.build(k).key(format!("nav-{}", item.id)));
        if kids && open && depth < 6 {
            tree_rows(s, Some(&item.id), depth + 1, look, out);
        }
    }
}

fn toolbar(s: &App, look: &Look) -> Toolbar {
    let k = &look.k;
    let nav = row()
        .key("history")
        .gap(2.0)
        .child(
            IconButton::new(&glyphs::CHEVRON_LEFT)
                .variant(IconButtonVariant::GhostMuted)
                .label("Back")
                .help(format!("Back  {}", shortcut("[")))
                .disabled(s.back.is_empty())
                .on_press(|s: &mut App| s.go_back())
                .build(k)
                .key("back"),
        )
        .child(
            IconButton::new(&glyphs::CHEVRON_RIGHT)
                .variant(IconButtonVariant::GhostMuted)
                .label("Forward")
                .help(format!("Forward  {}", shortcut("]")))
                .disabled(s.forward.is_empty())
                .on_press(|s: &mut App| s.go_forward())
                .build(k)
                .key("forward"),
        );
    let mut crumbs = row().key("crumbs").gap(6.0).center_y().min_w(0.0);
    if let Some(cur) = s.current.as_deref() {
        for a in s.ancestors(cur) {
            let id = a.id.clone();
            crumbs = crumbs
                .child(
                    text(a.title_or_untitled().to_owned())
                        .key(format!("crumb-{}", a.id))
                        .font(k.ty.ui)
                        .color(look.muted())
                        .truncate()
                        .max_w(180.0)
                        .cursor(Cursor::Pointer)
                        .role("link")
                        .on_press(move |s: &mut App| s.navigate(&id, true)),
                )
                .child(text("/").font(k.ty.ui).color(look.faint()));
        }
        let title = s.docs.get(cur).map(|d| d.title.clone()).or_else(|| s.item(cur).map(|i| i.title.clone())).unwrap_or_default();
        let title = if title.trim().is_empty() { "Untitled".to_owned() } else { title };
        crumbs = crumbs.child(text(title).key("crumb-current").font(k.ty.ui_medium).color(look.text()).truncate());
    }
    let mut trailing = row().key("toolbar-actions").gap(4.0).center_y();
    if s.load == Load::Loading || (s.sync == Sync::Loading && !s.items.is_empty()) {
        trailing = trailing.child(row().key("busy").px(8.0).child(Spinner::new().size(14.0).build(k)));
    }
    let url = s.current.as_deref().and_then(|c| s.docs.get(c).map(|d| d.url.clone()).or_else(|| s.item(c).map(|i| i.url.clone()))).filter(|u| !u.is_empty());
    trailing = trailing.child(
        IconButton::new(&OPEN_OUT)
            .variant(IconButtonVariant::GhostMuted)
            .label("Open in Notion")
            .help("Open in Notion")
            .disabled(url.is_none())
            .on_press(move |s: &mut App, tx: &mut Tx| {
                if let Some(u) = &url {
                    s.follow_link(u, tx);
                }
            })
            .build(k)
            .key("open-notion"),
    );
    Toolbar::new().leading(row().gap(8.0).center_y().min_w(0.0).child(nav).child(crumbs)).trailing(trailing)
}

fn main_panel(s: &App, look: &Look) -> El {
    let k = &look.k;
    let doc = s.current.as_deref().and_then(|c| s.docs.get(c));
    let body = match (doc, &s.load, &s.sync) {
        (Some(d), _, _) => match &d.body {
            Body::Page { .. } => page(s, d, look),
            Body::Database { .. } => database(s, d, look),
        },
        (None, Load::Failed(e), _) => problem(e, look),
        (None, _, Sync::Failed(e)) => problem(e, look),
        (None, _, _) => reading_column(
            col().key("doc-loading").gap(22.0).pt(4.0).child(Skeleton::new().width(320.0).height(30.0).build(k)).child(Skeleton::new().lines(7).build(k)),
        ),
    };
    let mut panel = col().key("panel").w_full().h_full().min_h(0.0).child(body);
    if let Some((msg, _)) = &s.notice {
        panel = panel.child(
            row()
                .key("notice")
                .w_full()
                .px(24.0)
                .py(8.0)
                .gap(8.0)
                .center_y()
                .border_sides([1.0, 0.0, 0.0, 0.0], look.line())
                .child(icon(&glyphs::WARNING, 14.0).color(look.tint(Tint::Red)))
                .child(text(msg.clone()).font(k.ty.ui).color(look.muted()).truncate().grow(1.0).min_w(0.0))
                .child(
                    IconButton::new(&glyphs::CLOSE)
                        .variant(IconButtonVariant::GhostMuted)
                        .control_size(ControlSize::Small)
                        .label("Dismiss")
                        .on_press(|s: &mut App| s.notice = None)
                        .build(k)
                        .key("notice-close"),
                ),
        );
    }
    panel
}

/// The centred, scrolling reading column every page sits in.
fn reading_column(inner: El) -> El {
    col()
        .key("doc-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .items_center()
        .child(inner.w_full().max_w(READING_W + 2.0 * GUTTER).px(GUTTER).pt(40.0).pb(120.0))
        .scroll(rune::ScrollSpec { stick_bottom: false })
}

fn problem(msg: &str, look: &Look) -> El {
    let k = &look.k;
    reading_column(
        col()
            .key("problem")
            .gap(12.0)
            .child(text("Couldn't open this page").font(look.style(20.0, 28.0, 500.0)).color(look.fg(1.0)))
            .child(text(msg.to_owned()).font(look.body()).color(look.muted()).wrap())
            .child(row().pt(4.0).child(rune_kit::Button::new("Try again").on_press(|s: &mut App| s.reload()).build(k).key("retry"))),
    )
}

fn header(d: &Doc, kind: Kind, look: &Look) -> El {
    let mut h = col().key("doc-header").w_full().gap(10.0).pb(10.0);
    if let PageIcon::Emoji(_) = d.icon {
        h = h.child(row().key("doc-icon").child(page_icon(&d.icon, kind, 44.0, look)));
    }
    let untitled = d.title.trim().is_empty();
    let title = if untitled { "Untitled" } else { d.title.as_str() };
    h.child(
        text(title.to_owned())
            .key("doc-title")
            .font(look.style(32.0, 40.0, 500.0))
            .color(look.fg(if untitled { 0.3 } else { 1.0 }))
            .wrap()
            .selectable(true)
            .role("heading"),
    )
}

fn page(s: &App, d: &Doc, look: &Look) -> El {
    let Body::Page { props, blocks } = &d.body else { return el() };
    let mut c = col().key(format!("doc-{}", d.id)).w_full().gap(2.0).child(header(d, Kind::Page, look));
    if !props.is_empty() {
        let mut list = col().key("props").w_full().gap(2.0).pb(14.0).mb(10.0).border_sides([0.0, 0.0, 1.0, 0.0], look.line());
        for (name, value) in props {
            let empty = value.trim().is_empty();
            list = list.child(
                row()
                    .key(format!("prop-{name}"))
                    .w_full()
                    .h(32.0)
                    .gap(12.0)
                    .center_y()
                    .child(text(name.clone()).font(look.style(14.0, 20.0, 400.0)).color(look.muted()).truncate().w(160.0).shrink_by(0.0))
                    .child(
                        text(if empty { "Empty".to_owned() } else { value.clone() })
                            .font(look.style(14.0, 20.0, 400.0))
                            .color(if empty { look.faint() } else { look.text() })
                            .truncate()
                            .grow(1.0)
                            .min_w(0.0),
                    ),
            );
        }
        c = c.child(list);
    }
    c = c.child(col().key("blocks").w_full().gap(2.0).children(render_blocks(s, blocks, 0, look)));
    let placeholder = if blocks.is_empty() { "Start writing…" } else { "Write something…" };
    c = c.child(
        text_input(&s.draft, look.body())
            .key("draft")
            .w_full()
            .mt(4.0)
            .py(3.0)
            .single_line()
            .placeholder(placeholder, look.faint())
            .caret(look.fg(1.0), look.fg(0.18))
            .color(look.text())
            .label("New line")
            .on_edit(|s: &mut App| &mut s.draft)
            .on_submit(|s: &mut App, _: &mut Tx| s.append_draft()),
    );
    reading_column(c)
}

fn rich_text(t: &Text, style: TextStyle, color: Color, look: &Look) -> El {
    let mut content = String::new();
    let mut spans = Vec::new();
    let mut links = Vec::new();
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
            sp = sp.mono().size(style.size * 0.88).bg(look.fg(if look.dark { 0.09 } else { 0.06 }), 3.0);
            styled = true;
        }
        if let Some(t) = r.color {
            sp = sp.color(look.tint(t));
            styled = true;
        } else if r.strike {
            sp = sp.color(look.faint());
            styled = true;
        }
        if let Some(t) = r.background {
            sp = sp.bg(look.tint(t).alpha(0.18), 2.0);
            styled = true;
        }
        if r.underline || r.href.is_some() {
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
    let mut e = rich(content, spans).font(style).color(color);
    let has_links = !links.is_empty();
    for l in links {
        e = e.link(l);
    }
    if has_links {
        e = e.on_link(|s: &mut App, id: &str, tx: &mut Tx| s.follow_link(id, tx));
    }
    e
}

/// A block's text: editable in place when it is plain, selectable and read-only when styled.
fn block_text(s: &App, b: &Block, t: &Text, style: TextStyle, color: Color, look: &Look) -> El {
    if let Some(ed) = s.editing.as_ref().filter(|e| e.block == b.id) {
        return text_input(&ed.edit, style)
            .key("editor")
            .w_full()
            .grow(1.0)
            .min_w(0.0)
            .color(color)
            .caret(look.fg(1.0), look.fg(0.18))
            .placeholder("Empty", look.faint())
            .label("Edit block")
            .on_edit_opt(|s: &mut App| s.editing.as_mut().map(|e| &mut e.edit))
            .on_submit(|s: &mut App, _: &mut Tx| s.commit_edit())
            .on_escape(|s: &mut App, _: &mut Tx| s.cancel_edit());
    }
    if t.is_simple() && b.kind.api_name().is_some() {
        let id = b.id.clone();
        let shown = if t.is_empty() { Text::plain(" ") } else { t.clone() };
        return rich_text(&shown, style, color, look)
            .key("text")
            .w_full()
            .grow(1.0)
            .min_w(0.0)
            .cursor(Cursor::Text)
            .on_press(move |s: &mut App, tx: &mut Tx| s.start_edit(&id, tx));
    }
    rich_text(t, style, color, look).key("text").w_full().grow(1.0).min_w(0.0).selectable(true)
}

fn render_blocks(s: &App, blocks: &[Block], depth: u8, look: &Look) -> Vec<El> {
    let mut out = Vec::new();
    let mut number = 0;
    for (i, b) in blocks.iter().enumerate() {
        number = if matches!(b.kind, BlockKind::Numbered(_)) { number + 1 } else { 0 };
        out.push(render_block(s, b, depth, number, i == 0, look).key(format!("b-{}", b.id)));
    }
    out
}

fn children(s: &App, b: &Block, depth: u8, look: &Look) -> Option<El> {
    (!b.children.is_empty()).then(|| col().key("children").w_full().gap(2.0).children(render_blocks(s, &b.children, depth + 1, look)))
}

fn marker(content: El) -> El {
    row().key("marker").w(24.0).h(24.0).shrink_by(0.0).center().child(content)
}

fn render_block(s: &App, b: &Block, depth: u8, number: usize, first: bool, look: &Look) -> El {
    let k = &look.k;
    let body = look.body();
    let item_row = |lead: El, t: &Text, color: Color| {
        let mut content = col().key("content").grow(1.0).min_w(0.0).gap(2.0).child(block_text(s, b, t, body, color, look));
        if let Some(c) = children(s, b, depth, look) {
            content = content.child(c);
        }
        row().w_full().gap(2.0).child(lead).child(content)
    };
    match &b.kind {
        BlockKind::Paragraph(t) => {
            let mut c = col().w_full().py(3.0).child(block_text(s, b, t, body, look.text(), look));
            if let Some(ch) = children(s, b, depth, look) {
                c = c.child(ch.pl(24.0));
            }
            c
        }
        BlockKind::Heading { level, text: t, toggle } => {
            let (style, top) = match level {
                1 => (look.style(26.0, 34.0, 500.0), 26.0),
                2 => (look.style(21.0, 28.0, 500.0), 18.0),
                _ => (look.style(17.0, 24.0, 500.0), 12.0),
            };
            let top = if first { 0.0 } else { top };
            let heading = block_text(s, b, t, style, look.fg(1.0), look).role("heading");
            if *toggle {
                let open = s.open_toggles.contains(&b.id);
                let mut c = col().w_full().pt(top).pb(2.0).child(row().w_full().gap(2.0).center_y().child(marker(disclosure(b, open, look))).child(heading));
                if open && let Some(ch) = children(s, b, depth, look) {
                    c = c.child(ch.pl(26.0));
                }
                c
            } else {
                col().w_full().pt(top).pb(2.0).child(heading)
            }
        }
        BlockKind::Bulleted(t) => {
            let glyph = ["•", "◦", "▪"][usize::from(depth % 3)];
            item_row(marker(text(glyph).font(look.style(17.0, 24.0, 400.0)).color(look.text())), t, look.text()).py(1.0)
        }
        BlockKind::Numbered(t) => item_row(marker(text(format!("{number}.")).font(body).color(look.text())), t, look.text()).py(1.0),
        BlockKind::Todo { text: t, checked } => {
            let id = b.id.clone();
            let checked = *checked;
            let check = Checkbox::new(checked).label(t.to_plain()).hide_label().on_toggle(move |s: &mut App| s.set_checked(&id, !checked)).build(k).key("check");
            item_row(marker(check), t, if checked { look.faint() } else { look.text() }).py(1.0)
        }
        BlockKind::Toggle(t) => {
            let open = s.open_toggles.contains(&b.id);
            let mut content = col().key("content").grow(1.0).min_w(0.0).gap(2.0).child(block_text(s, b, t, body, look.text(), look));
            if open {
                content = match children(s, b, depth, look) {
                    Some(c) => content.child(c),
                    None => content.child(text("Empty toggle").font(body).color(look.faint())),
                };
            }
            row().w_full().gap(2.0).py(1.0).child(marker(disclosure(b, open, look))).child(content)
        }
        BlockKind::Quote(t) => {
            let mut content = col().key("content").grow(1.0).min_w(0.0).gap(2.0).pl(14.0).child(block_text(s, b, t, look.style(16.0, 26.0, 400.0), look.text(), look));
            if let Some(c) = children(s, b, depth, look) {
                content = content.child(c);
            }
            row().w_full().my(4.0).child(el().key("bar").w(3.0).radius(1.5).fill(look.fg(0.8)).shrink_by(0.0)).child(content)
        }
        BlockKind::Callout { icon: ic, text: t } => {
            let mut content = col().key("content").grow(1.0).min_w(0.0).gap(2.0).child(block_text(s, b, t, body, look.text(), look));
            if let Some(c) = children(s, b, depth, look) {
                content = content.child(c);
            }
            let lead = match ic {
                PageIcon::Emoji(e) => text(e.clone()).font(look.style(18.0, 24.0, 400.0)),
                PageIcon::None => icon(&glyphs::INFO, 18.0).color(look.muted()),
            };
            row().w_full().my(4.0).padding(16.0).gap(12.0).radius(14.0).continuous_corners().fill(look.wash()).child(row().key("lead").h(24.0).center_y().child(lead)).child(content)
        }
        BlockKind::Code { code, language } => {
            let copied = s.copied.as_deref() == Some(b.id.as_str());
            let id = b.id.clone();
            let code_text = code.clone();
            let copy = text(if copied { "Copied" } else { "Copy" })
                .key("copy")
                .font(k.ty.small)
                .color(look.muted())
                .cursor(Cursor::Pointer)
                .role("button")
                .label("Copy code")
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    tx.copy(&code_text);
                    s.copied = Some(id.clone());
                    s.copied_until = tx.clock() + 1.5;
                    tx.wake_after(std::time::Duration::from_millis(1500));
                });
            col()
                .w_full()
                .my(4.0)
                .radius(14.0)
                .continuous_corners()
                .fill(look.wash())
                .child(row().key("code-bar").w_full().px(16.0).pt(10.0).center_y().child(text(language.clone()).font(k.ty.small).color(look.faint())).child(spacer()).child(copy))
                .child(text(code.clone()).key("code").font(look.mono()).color(look.text()).wrap().selectable(true).px(16.0).pt(6.0).pb(14.0))
        }
        BlockKind::Divider => col().w_full().py(10.0).child(el().w_full().h(1.0).fill(look.line())),
        BlockKind::ChildPage(title) | BlockKind::ChildDatabase(title) => {
            let kind = if matches!(b.kind, BlockKind::ChildDatabase(_)) { Kind::Database } else { Kind::Page };
            let ic = s.item(&b.id).map_or(PageIcon::None, |i| i.icon.clone());
            let shown = if title.trim().is_empty() { "Untitled".to_owned() } else { title.clone() };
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
                .child(row().key("lead").w(20.0).center().child(page_icon(&ic, kind, 18.0, look)))
                .child(rich(shown.clone(), vec![Span::new(0, shown.len()).underline(look.fg(0.24))]).font(look.style(15.0, 24.0, 500.0)).color(look.text()).truncate())
                .on_press(move |s: &mut App| s.open_child_block(&t, &id, kind))
        }
        BlockKind::Table { header_row } => {
            let mut grid = col().w_full().my(6.0).radius(10.0).continuous_corners().border(1.0, look.line()).clip_rounded(10.0);
            for (ri, r) in b.children.iter().enumerate() {
                let BlockKind::TableRow(cells) = &r.kind else { continue };
                let head = *header_row && ri == 0;
                let mut line = row().key(format!("tr-{}", r.id)).w_full();
                if ri > 0 {
                    line = line.border_sides([1.0, 0.0, 0.0, 0.0], look.line());
                }
                if head {
                    line = line.fill(look.wash());
                }
                for (ci, c) in cells.iter().enumerate() {
                    let mut cell = col().key(format!("c{ci}")).grow(1.0).min_w(0.0).px(12.0).py(8.0);
                    if ci > 0 {
                        cell = cell.border_sides([0.0, 0.0, 0.0, 1.0], look.line());
                    }
                    let style = look.style(14.0, 21.0, if head { 500.0 } else { 400.0 });
                    line = line.child(cell.child(rich_text(c, style, look.text(), look).selectable(true)));
                }
                grid = grid.child(line);
            }
            grid
        }
        BlockKind::TableRow(_) => el(),
        BlockKind::Columns => row()
            .w_full()
            .gap(32.0)
            .py(4.0)
            .children(b.children.iter().map(|c| col().key(format!("col-{}", c.id)).grow(1.0).min_w(0.0).gap(2.0).children(render_blocks(s, &c.children, depth, look)))),
        BlockKind::Column => col().w_full().children(render_blocks(s, &b.children, depth, look)),
        BlockKind::Link { label, url } => {
            let u = url.clone();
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
                .label(label.clone())
                .child(row().key("lead").w(20.0).center().child(icon(&LINK, 16.0).color(look.muted())))
                .child(text(label.clone()).font(look.style(14.0, 22.0, 400.0)).color(look.muted()).truncate())
                .on_press(move |s: &mut App, tx: &mut Tx| {
                    if !u.is_empty() {
                        s.follow_link(&u, tx);
                    }
                })
        }
        BlockKind::Equation(expr) => text(expr.clone()).font(look.mono()).color(look.text()).selectable(true).py(6.0),
        BlockKind::Unsupported(name) => text(format!("{} isn't shown here yet", capitalise(name))).font(look.style(14.0, 22.0, 400.0)).color(look.faint()).py(3.0),
    }
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

fn disclosure(b: &Block, open: bool, look: &Look) -> El {
    let id = b.id.clone();
    IconButton::new(if open { &glyphs::TRIANGLE_DOWN } else { &glyphs::TRIANGLE_RIGHT })
        .variant(IconButtonVariant::GhostMuted)
        .control_size(ControlSize::Small)
        .label(if open { "Collapse" } else { "Expand" })
        .on_press(move |s: &mut App| s.toggle_block(&id))
        .build(&look.k)
        .key("toggle")
}

fn database(s: &App, d: &Doc, look: &Look) -> El {
    let k = &look.k;
    let Body::Database { columns, rows } = &d.body else { return el() };
    let mut table = Table::new(
        |s: &App| &s.table,
        |s: &mut App| &mut s.table,
        |s: &App| s.current_rows().len(),
        |s: &App, i| Cow::Owned(s.current_rows().get(i).map(|r| r.id.clone()).unwrap_or_default()),
    )
    .name(d.title.clone());
    for (i, c) in columns.iter().enumerate() {
        let column = TableColumn::new(format!("c{i}"), c.name.clone());
        table = table.column(if i == 0 { column.flex(2.0).min(200.0) } else { column.flex(1.0).min(120.0) });
    }
    let muted = look.muted();
    let table = table
        .cell(move |s: &App, i, key| {
            let Some(r) = s.current_rows().get(i) else { return Cell::text("") };
            let ci: usize = key.trim_start_matches('c').parse().unwrap_or(0);
            if ci == 0 {
                let title = if r.title.trim().is_empty() { "Untitled".to_owned() } else { r.title.clone() };
                return match &r.icon {
                    PageIcon::Emoji(e) => Cell::text(format!("{e}  {title}")),
                    PageIcon::None => Cell::text(title),
                };
            }
            Cell::text(r.cells.get(ci).cloned().unwrap_or_default()).color(muted)
        })
        .on_open(|s: &mut App, id: &str, _: &mut Tx| s.open_row(id))
        .build(s, k)
        .key("db-table")
        .grow(1.0)
        .min_h(0.0);
    let count = match rows.len() {
        1 => "1 page".to_owned(),
        n => format!("{n} pages"),
    };
    col()
        .key(format!("doc-{}", d.id))
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(
            col().key("db-head").w_full().items_center().child(
                col()
                    .w_full()
                    .max_w(READING_W + 2.0 * GUTTER)
                    .px(GUTTER)
                    .pt(40.0)
                    .pb(16.0)
                    .gap(4.0)
                    .child(header(d, Kind::Database, look))
                    .child(text(format!("{count}. Double-click a row or press Return to open it.")).key("db-count").font(k.ty.ui).color(look.muted())),
            ),
        )
        .child(col().key("db-frame").w_full().grow(1.0).min_h(0.0).px(24.0).pb(16.0).child(table))
}

fn palette(s: &App, look: &Look, layer: &mut Vec<El>) {
    let k = &look.k;
    let Some(p) = &s.palette else { return };
    let results = s.palette_results();
    let field = TextInput::new(&p.query)
        .placeholder("Search pages")
        .label("Search pages")
        .leading_icon(&glyphs::SEARCH)
        .width(None)
        .height(44.0)
        .on_edit_opt(|s: &mut App| s.palette.as_mut().map(|p| &mut p.query))
        .on_change(|s: &mut App, _: &mut Tx| {
            if let Some(p) = &mut s.palette {
                p.cursor = 0;
            }
        })
        .on_submit(|s: &mut App, _: &mut Tx| s.palette_open_cursor())
        .on_key(|s: &mut App, ev: &rune::KeyEvent, _: &mut Tx| match ev.key {
            rune::Key::Down => {
                s.palette_move(1);
                true
            }
            rune::Key::Up => {
                s.palette_move(-1);
                true
            }
            _ => false,
        })
        .build(k)
        .key("palette-query");
    let heading = if p.query.text.trim().is_empty() { "Recent" } else { "Pages" };
    let mut list = col().key("palette-results").w_full().gap(2.0).pt(10.0);
    if results.is_empty() {
        list = list.child(row().h(40.0).px(12.0).center_y().child(text("No pages match").font(k.ty.ui).color(look.muted())));
    } else {
        list = list.child(text(heading).font(k.ty.small).color(look.faint()).px(12.0).pb(4.0));
    }
    for (i, item) in results.iter().enumerate() {
        let id = item.id.clone();
        let trail = s.ancestors(&item.id).iter().map(|a| a.title_or_untitled().to_owned()).collect::<Vec<_>>().join(" / ");
        let mut r = row()
            .key(format!("palette-{}", item.id))
            .w_full()
            .h(40.0)
            .px(12.0)
            .gap(10.0)
            .center_y()
            .radius(10.0)
            .continuous_corners()
            .hover_fill(look.wash())
            .cursor(Cursor::Pointer)
            .role("option")
            .label(item.title_or_untitled().to_owned())
            .child(row().key("lead").w(20.0).center().child(page_icon(&item.icon, item.kind, 18.0, look)))
            .child(text(item.title_or_untitled().to_owned()).font(look.style(14.0, 20.0, 500.0)).color(look.text()).truncate().shrink())
            .child(spacer())
            .child(text(trail).font(k.ty.small).color(look.faint()).truncate().shrink().max_w(220.0))
            .on_press(move |s: &mut App| {
                s.palette = None;
                s.navigate(&id, true);
            });
        if i == p.cursor {
            r = r.fill(look.fg(if look.dark { 0.08 } else { 0.06 }));
        }
        list = list.child(r);
    }
    Dialog::new("palette", "Search")
        .header(false)
        .open(true)
        .width(600.0)
        .fit()
        .click_outside(true)
        .on_close(|s: &mut App| s.palette = None)
        .child(col().w_full().child(field).child(list))
        .build(k, layer);
}

impl App {
    pub fn current_rows(&self) -> &[crate::notion::Row] {
        match self.current.as_deref().and_then(|c| self.docs.get(c)).map(|d| &d.body) {
            Some(Body::Database { rows, .. }) => rows,
            _ => &[],
        }
    }

    pub fn open_row(&mut self, id: &str) {
        if self.item(id).is_none() {
            let Some(r) = self.current_rows().iter().find(|r| r.id == id).cloned() else { return };
            let db = self.current.clone().unwrap_or_default();
            self.items.push(Item { id: r.id.clone(), kind: Kind::Page, title: r.title, icon: r.icon, parent: crate::notion::Parent::Database(db), url: String::new() });
        }
        self.navigate(id, true);
    }
}
