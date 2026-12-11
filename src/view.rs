//! The shell: sidebar page tree, toolbar, menus, the search palette, the trash dialog and the
//! comments pane. Pages are drawn in `blocks`, databases in `database`.

use notra_ui as nu;
use rune::tok::TextStyle;
use rune::{
    Color, Cursor, Cx, El, SystemMaterial, Tx, WindowBackdrop, col, el, icon, oklch, row, spacer,
    text, text_input,
};
use rune_kit::shell::{Sidebar, SidebarRow, SidebarSection, SidebarToggle, SplitView, Toolbar};
use rune_kit::{
    Button, ButtonMetrics, ButtonVariant, BySize, ControlSize, Dialog, IconButton,
    IconButtonMetrics, IconButtonVariant, Kit, Menu, MenuEntry, MenuItem, PaletteFocus,
    PaletteSeed, Placement, Skeleton, Spinner, context_menu,
};

use crate::icons;
use crate::notion::{Body, Icon as PageIcon, Kind, Parent, Tint};
use crate::{App, Comments, Load, MenuAt, Sync, Update};

/// How much of the page colour frosts the blurred desktop: about 30% where the system material
/// carries its own tint (macOS, Windows), more over Wayland's untinted compositor blur.
const FROST: f32 = 0.3;
const FROST_UNTINTED: f32 = 0.5;
pub const READING_W: f32 = 720.0;
pub const GUTTER: f32 = 56.0;

/// A menu entry that shows only sometimes.
trait ItemIf {
    fn item_if(self, item: Option<MenuItem>) -> Self;
}

impl ItemIf for Menu {
    fn item_if(self, item: Option<MenuItem>) -> Self {
        match item {
            Some(i) => self.item(i),
            None => self,
        }
    }
}

/// The block types "Turn into" offers, with the API's names.
pub const TURN_INTO: [(&str, &str); 10] = [
    ("Text", "paragraph"),
    ("Heading 1", "heading_1"),
    ("Heading 2", "heading_2"),
    ("Heading 3", "heading_3"),
    ("Bulleted list", "bulleted_list_item"),
    ("Numbered list", "numbered_list_item"),
    ("To-do", "to_do"),
    ("Toggle", "toggle"),
    ("Quote", "quote"),
    ("Callout", "callout"),
];

/// Type and colour for one theme, shared by everything drawn.
#[derive(Clone)]
pub struct Look {
    pub k: Kit,
    /// Notra UI's components in the app's colours.
    pub t: notra_ui::Theme,
    pub ink: Color,
    pub dark: bool,
    /// The page's font and how much its text is scaled (small text reads at 14/16).
    pub family: rune::tok::Family,
    pub scale: f32,
}

impl Look {
    pub fn fg(&self, a: f32) -> Color {
        self.ink.alpha(a)
    }
    pub fn text(&self) -> Color {
        self.fg(if self.dark { 0.86 } else { 0.84 })
    }
    pub fn muted(&self) -> Color {
        self.fg(if self.dark { 0.54 } else { 0.56 })
    }
    pub fn faint(&self) -> Color {
        self.fg(if self.dark { 0.34 } else { 0.30 })
    }
    pub fn line(&self) -> Color {
        self.fg(if self.dark { 0.08 } else { 0.06 })
    }
    pub fn wash(&self) -> Color {
        self.fg(if self.dark { 0.05 } else { 0.04 })
    }
    pub fn selected(&self) -> Color {
        self.fg(if self.dark { 0.08 } else { 0.06 })
    }
    pub fn style(&self, size: f32, line: f32, weight: f32) -> TextStyle {
        TextStyle {
            size: size * self.scale,
            line_height: line * self.scale,
            weight,
            family: self.family,
            ..self.k.ty.body
        }
    }

    /// This look with a page's own font and text size.
    pub fn for_page(&self, page: crate::style::PageLook) -> Look {
        let mut look = self.clone();
        look.family = match page.font {
            crate::style::Font::Default => self.k.ty.body.family,
            crate::style::Font::Serif => rune::tok::Family::Named(
                "Charter, Iowan Old Style, Georgia, Cambria, Noto Serif, DejaVu Serif, serif",
            ),
            crate::style::Font::Mono => rune::tok::Family::SystemMono,
        };
        if page.small {
            look.scale = 14.0 / 16.0;
        }
        look
    }
    pub fn body(&self) -> TextStyle {
        self.style(15.0, 24.0, 400.0)
    }
    pub fn mono(&self) -> TextStyle {
        TextStyle {
            size: 13.0,
            line_height: 21.0,
            ..self.k.ty.mono
        }
    }
    pub fn tint(&self, t: Tint) -> Color {
        match t {
            Tint::Gray => self.muted(),
            _ => tint_color(t, self.dark),
        }
    }
}

/// A Notion colour for text on the theme's page, opaque.
pub fn tint_color(t: Tint, dark: bool) -> Color {
    let hue = match t {
        Tint::Gray => return oklch(if dark { 0.64 } else { 0.54 }, 0.0, 0.0),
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
    if dark {
        oklch(0.74, chroma, hue)
    } else {
        oklch(0.55, chroma, hue)
    }
}

fn kit(dark: bool) -> Kit {
    let hex = |h: &str| rune::color::hex(h).expect("a valid colour");
    let seed = if dark {
        PaletteSeed {
            bg: hex("#0A0A0A"),
            fg: hex("#FFFFFF"),
            accent: hex("#EDEDED"),
        }
    } else {
        PaletteSeed {
            bg: hex("#FFFFFF"),
            fg: hex("#000000"),
            accent: hex("#171717"),
        }
    };
    let mut k = Kit::from_palette_focus(seed, PaletteFocus::Ink);
    k.metrics.button = Some(BySize {
        regular: ButtonMetrics {
            height: 32.0,
            padding_x: 14.0,
            radius: 10.0,
            icon: 16.0,
        },
        ..ButtonMetrics::kit(&k)
    });
    k.metrics.icon_button = Some(BySize {
        regular: IconButtonMetrics {
            size: 32.0,
            radius: 10.0,
            icon: 16.0,
        },
        ..IconButtonMetrics::kit(&k)
    });
    k.radius.lg = 16.0;
    k
}

/// Notra UI's anatomy in Runtion's colours: its neutral theme, flat fills, and our panel, ink,
/// contrast and borders in place of Notra's.
fn notra_theme(dark: bool, k: &Kit) -> notra_ui::Theme {
    let hex = |h: &str| rune::color::hex(h).expect("a valid colour");
    let mut t = notra_ui::Theme::neutral(dark).flat();
    let (panel, ink) = if dark {
        (hex("#111111"), hex("#EDEDED"))
    } else {
        (Color::WHITE, hex("#171717"))
    };
    let tone = |a: f32| notra_ui::mix(panel, ink, a);
    let c = &mut t.c;
    c.background = panel;
    c.foreground = ink;
    c.card = panel;
    c.popover = if dark { hex("#1A1A1A") } else { Color::WHITE };
    c.popover_foreground = ink;
    c.primary = k.c.bg_contrast;
    c.primary_foreground = k.c.text_contrast;
    c.secondary = tone(0.08);
    c.secondary_foreground = ink;
    c.muted = tone(0.05);
    c.muted_foreground = tone(0.56);
    c.subtle_foreground = tone(0.7);
    c.border = tone(if dark { 0.12 } else { 0.10 });
    c.input = c.border;
    c.ring = tone(0.4);
    c.panel = c.popover;
    c.panel_border = c.border;
    c.shell = tone(if dark { 0.09 } else { 0.06 });
    c.shell_border = c.border;
    c.row_border = c.border;
    t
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
    if cfg!(target_os = "macos") {
        format!("⌘{key}")
    } else {
        format!("Ctrl {key}")
    }
}

pub fn view(s: &App, cx: &mut Cx<App>) -> El {
    let dark = s.is_dark(cx.system_dark());
    s.dark.set(dark);
    if !cx.is_full_screen() {
        let (w, h) = cx.window_size();
        let maximized = cx.is_maximized();
        // A maximized window keeps the size it had before, to open at that size restored.
        let (w, h) = match s.window.get() {
            Some(prev) if maximized => (prev.w, prev.h),
            _ => (w, h),
        };
        s.window.set(Some(crate::Frame { w, h, maximized }));
    }
    s.view_runs.set(s.view_runs.get() + 1);
    let caret = s
        .editing
        .as_ref()
        .and_then(|e| cx.caret(&format!("b-{}", e.block)));
    if caret.is_some() || s.link_draft.is_none() {
        s.caret.set(caret);
    }
    let alpha = page_alpha(s, cx);
    let mut k = kit(dark);
    let hex = |h: &str| rune::color::hex(h).expect("a valid colour");
    let (ground, panel, panel_alpha) = if dark {
        (hex("#0A0A0A"), hex("#111111"), 0.74)
    } else {
        (hex("#F5F5F5"), Color::WHITE, 0.80)
    };
    k.c.bg_deep = ground.alpha(alpha);
    k.c.bg_base = panel.alpha(if alpha < 1.0 { panel_alpha } else { 1.0 });
    k.c.border_muted = if dark {
        Color::WHITE.alpha(0.08)
    } else {
        Color::BLACK.alpha(0.07)
    };
    let look = Look {
        ink: if dark { Color::WHITE } else { Color::BLACK },
        dark,
        family: k.ty.body.family,
        scale: 1.0,
        t: notra_theme(dark, &k),
        k,
    };
    let k = &look.k;

    let mut layer = Vec::new();
    let side = sidebar(s, &look, &mut layer);
    let main = main_panel(s, &look, &mut layer);
    let tabs_width = cx.layout_size("panel").map(|z| (z[0] - 200.0).max(120.0));
    let toolbar = toolbar(s, &look, &mut layer, tabs_width);
    let mut split = SplitView::new(main)
        .sidebar(&s.sidebar, |s: &mut App| &mut s.sidebar, side)
        .toolbar(toolbar)
        .titlebar_inset(cx.titlebar_inset())
        .frame_inset(8.0)
        .toolbar_in_panel()
        .sidebar_padding(10.0, 10.0)
        .sidebar_toggle(SidebarToggle::new().in_header())
        .reduced_motion(cx.is_reduced_motion());
    let can_comment = s
        .current
        .as_deref()
        .is_some_and(|c| s.kind_of(c) == Kind::Page);
    if s.peek.is_some() {
        split = split.inspector(
            &s.peek_pane,
            |s: &mut App| &mut s.peek_pane,
            peek_pane(s, &look, &mut layer),
        );
    } else if can_comment {
        split = split.inspector(
            &s.comments_pane,
            |s: &mut App| &mut s.comments_pane,
            comments_pane(s, &look, &mut layer),
        );
    }
    let shell = split.build(k);
    if s.palette.is_some() {
        palette(s, &look, &mut layer);
    }
    if s.confirm_trash.is_some() {
        trash_dialog(s, &look, &mut layer);
    }
    if s.confirm_prop.is_some() {
        delete_property_dialog(s, &look, &mut layer);
    }
    crate::settings::settings_dialog(s, &look, &mut layer);
    if s.connect.is_some() {
        connect_dialog(s, &look, &mut layer);
    }
    let mut root = el().key("window").w_full().h_full().child(shell);
    if alpha < 1.0 && cfg!(target_os = "macos") {
        root = root.system_material(SystemMaterial::Sidebar);
    }
    rune_kit::root(root, layer)
}

pub fn page_icon(ic: &PageIcon, kind: Kind, size: f32, look: &Look) -> El {
    match ic {
        PageIcon::Emoji(e) => text(e.clone())
            .font(look.style(size * 0.9, size, 400.0))
            .a11y_hidden(),
        PageIcon::None => icon(
            if kind == Kind::Database {
                &icons::TABLE
            } else {
                &icons::FILE_TEXT
            },
            size,
        )
        .color(look.muted())
        .a11y_hidden(),
    }
}

fn sidebar(s: &App, look: &Look, layer: &mut Vec<El>) -> El {
    let k = &look.k;
    let mut sb = Sidebar::new()
        .label("Pages")
        .header(workspace_switcher(s, look, layer))
        .header(
            SidebarRow::new("Search")
                .icon(&icons::SEARCH)
                .detail(shortcut("K"))
                .on_select(|s: &mut App, tx: &mut Tx| s.open_palette(tx))
                .build(k)
                .key("nav-search"),
        );
    match &s.sync {
        Sync::Loading if s.items.is_empty() => {
            sb = sb.child(
                col()
                    .key("nav-loading")
                    .w_full()
                    .px(10.0)
                    .pt(6.0)
                    .child(Skeleton::new().lines(6).build(k)),
            );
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
                    .child(
                        row()
                            .gap(8.0)
                            .child(
                                nu::Button::new("Try again")
                                    .variant(nu::ButtonVariant::Outline)
                                    .on_press(|s: &mut App| s.reload())
                                    .build(&look.t)
                                    .key("nav-retry"),
                            )
                            .children((s.token_source == Some(crate::TokenSource::Vault)).then(
                                || {
                                    nu::Button::new("Use another token")
                                        .variant(nu::ButtonVariant::Ghost)
                                        .on_press_tx(|s: &mut App, tx: &mut Tx| s.open_connect(tx))
                                        .build(&look.t)
                                        .key("nav-reconnect")
                                },
                            )),
                    ),
            );
        }
        _ => {
            let favorites = favorite_rows(s, look);
            if !favorites.is_empty() {
                sb = sb.section(
                    SidebarSection::new("Favorites")
                        .key("favorites")
                        .rows(favorites),
                );
                let mut rows = Vec::new();
                tree_rows(s, None, 0, look, &mut rows);
                sb = sb.section(SidebarSection::new("Pages").key("pages").rows(rows));
            } else {
                let mut rows = Vec::new();
                tree_rows(s, None, 0, look, &mut rows);
                for r in rows {
                    sb = sb.child(r);
                }
            }
        }
    }
    let mut footer = col().key("nav-footer").w_full().gap(6.0);
    match &s.update {
        Update::Ready(v) => {
            footer = footer.child(
                SidebarRow::new("Restart to update")
                    .icon(&icons::REFRESH)
                    .detail(v.clone())
                    .on_select(|_: &mut App, tx: &mut Tx| tx.relaunch())
                    .build(k)
                    .key("update-restart"),
            );
        }
        Update::Available(r) => {
            footer = footer.child(
                SidebarRow::new("Update available")
                    .icon(&icons::DOWNLOAD)
                    .detail(r.version.clone())
                    .on_select(|s: &mut App, _: &mut Tx| s.install_update())
                    .build(k)
                    .key("update-install"),
            );
        }
        Update::Installing(v) => {
            footer = footer.child(
                row()
                    .key("update-installing")
                    .w_full()
                    .h(32.0)
                    .px(10.0)
                    .gap(8.0)
                    .center_y()
                    .child(Spinner::new().size(14.0).build(k))
                    .child(
                        text(format!("Updating to {v}"))
                            .font(k.ty.ui)
                            .color(look.muted()),
                    ),
            );
        }
        _ => {}
    }
    if s.sync == Sync::Demo {
        footer = footer
            .child(
                text("This is a demo workspace.")
                    .key("demo-note")
                    .font(k.ty.small)
                    .color(look.faint())
                    .wrap()
                    .px(10.0),
            )
            .child(
                SidebarRow::new("Connect Notion")
                    .icon(&icons::LINK)
                    .on_select(|s: &mut App, tx: &mut Tx| s.open_connect(tx))
                    .build(k)
                    .key("connect-row"),
            );
    } else if let Some(n) = s.waiting_writes() {
        footer = footer.child(
            text(if n == 1 {
                "Offline. 1 change saves when Notion is back.".to_owned()
            } else {
                format!("Offline. {n} changes save when Notion is back.")
            })
            .key("offline-note")
            .font(k.ty.small)
            .color(look.faint())
            .wrap()
            .px(10.0),
        );
    } else if s.offline {
        footer = footer.child(
            text("Offline. Showing the saved copy.")
                .key("offline-note")
                .font(k.ty.small)
                .color(look.faint())
                .wrap()
                .px(10.0),
        );
    }
    let name = s.first_name.clone().unwrap_or_else(|| "Account".into());
    let initial = name
        .chars()
        .next()
        .unwrap_or('A')
        .to_uppercase()
        .to_string();
    let avatar = row()
        .size(20.0, 20.0)
        .radius(10.0)
        .center()
        .fill(look.fg(if look.dark { 0.14 } else { 0.10 }))
        .child(
            text(initial)
                .font(k.ty.text_xsmall_medium)
                .color(look.text()),
        );
    let open = s.menu == Some(MenuAt::Account);
    let trigger = SidebarRow::new(name)
        .avatar(avatar)
        .height(36.0)
        .on_select(move |s: &mut App, _: &mut Tx| {
            s.menu = if open { None } else { Some(MenuAt::Account) }
        })
        .build(k)
        .key("user");
    let menu = Menu::new("user-menu")
        .label("Account")
        .trigger(trigger)
        .open(open)
        .placement(Placement::TopStart)
        .min_width(220.0)
        .on_close(|s: &mut App| s.menu = None)
        .item(
            MenuItem::new("Settings")
                .key("menu-settings")
                .icon(&icons::SETTINGS)
                .shortcut(shortcut(","))
                .on_select(|s: &mut App| s.open_settings()),
        )
        .item(
            MenuItem::new("Translucent window")
                .key("menu-translucent")
                .checked(s.translucent)
                .on_select(|s: &mut App| s.toggle_translucent()),
        )
        .item(
            MenuItem::new("Reload")
                .key("menu-reload")
                .icon(&icons::ARROW_RETURN)
                .shortcut(shortcut("R"))
                .on_select(|s: &mut App| s.reload()),
        )
        .separator()
        .item(
            MenuItem::new("Check for updates")
                .key("menu-update")
                .icon(&icons::DOWNLOAD)
                .description(match &s.update {
                    Update::Checking => "Checking…".to_owned(),
                    Update::Installing(v) => format!("Updating to {v}"),
                    Update::Ready(v) => format!("{v} is ready. Restart to use it"),
                    Update::Failed(e) => e.clone(),
                    _ => format!("Runtion {}", crate::updater::VERSION),
                })
                .on_select_tx(|s: &mut App, tx: &mut Tx| s.check_for_updates(tx.clock())),
        )
        .item(
            MenuItem::new("Install updates automatically")
                .key("menu-auto-update")
                .checked(s.auto_update)
                .on_select(|s: &mut App| s.toggle_auto_update()),
        )
        .separator()
        .item(
            MenuItem::new("Open Notion")
                .key("menu-notion")
                .icon(&icons::EXTERNAL_LINK)
                .on_select_tx(|s: &mut App, tx: &mut Tx| {
                    s.follow_link("https://www.notion.so", tx)
                }),
        );
    let menu = if s.sync == Sync::Demo {
        menu.item(
            MenuItem::new("Connect Notion…")
                .key("menu-connect")
                .icon(&icons::LINK)
                .on_select_tx(|s: &mut App, tx: &mut Tx| s.open_connect(tx)),
        )
    } else {
        menu
    };
    let menu = menu.build(k, layer);
    footer = footer.child(menu);
    let body = sb.footer(footer).build(k);
    let at = match &s.menu {
        Some(MenuAt::Nav(_, p)) => Some(*p),
        _ => None,
    };
    let target = match &s.menu {
        Some(MenuAt::Nav(id, _)) => Some(id.clone()),
        _ => None,
    };
    let mut menu = context_menu("nav-menu", body, at)
        .on_close(|s: &mut App| s.menu = None)
        .min_width(220.0);
    if let Some(id) = target {
        let kind = s.kind_of(&id);
        let (a, b, c, d) = (id.clone(), id.clone(), id.clone(), id.clone());
        menu = menu
            .item(
                MenuItem::new(if kind == Kind::Database {
                    "New row"
                } else {
                    "New page inside"
                })
                .key("nav-new")
                .icon(&icons::PLUS)
                .on_select_tx(move |s: &mut App, tx: &mut Tx| {
                    let parent = if kind == Kind::Database {
                        Parent::Database(a.clone())
                    } else {
                        Parent::Page(a.clone())
                    };
                    s.navigate(&a, true);
                    s.new_page_in(parent, tx);
                }),
            )
            .item(MenuItem::new("Rename").key("nav-rename").on_select_tx(
                move |s: &mut App, tx: &mut Tx| {
                    s.navigate(&b, true);
                    s.menu = None;
                    if s.docs.contains_key(&b) {
                        s.start_title_edit(tx);
                    }
                },
            ))
            .item({
                let f = id.clone();
                MenuItem::new(if s.is_favorite(&id) {
                    "Remove from Favorites"
                } else {
                    "Add to Favorites"
                })
                .key("nav-favorite")
                .icon(&icons::STAR)
                .on_select(move |s: &mut App| s.toggle_favorite(&f))
            })
            .item_if((kind == Kind::Page).then(|| {
                let m = id.clone();
                MenuItem::new("Move to…")
                    .key("nav-move")
                    .icon(&icons::ARROW_MOVE)
                    .on_select_tx(move |s: &mut App, tx: &mut Tx| s.open_move(&m, tx))
            }))
            .item(
                MenuItem::new("Copy link")
                    .key("nav-copy")
                    .icon(&icons::LINK)
                    .on_select_tx(move |s: &mut App, tx: &mut Tx| s.copy_link(&c, tx)),
            )
            .separator()
            .item(
                MenuItem::new("Move to trash")
                    .key("nav-trash")
                    .icon(&icons::TRASH)
                    .danger(true)
                    .on_select(move |s: &mut App| s.ask_trash(&d)),
            );
    }
    menu.build(k, layer)
}

/// A workspace's tile: its initial on a rounded square, as Notion draws it.
fn workspace_tile(name: &str, look: &Look) -> El {
    let initial = name
        .chars()
        .find(|c| c.is_alphanumeric())
        .unwrap_or('N')
        .to_uppercase()
        .to_string();
    row()
        .size(20.0, 20.0)
        .radius(5.0)
        .center()
        .fill(look.fg(if look.dark { 0.14 } else { 0.10 }))
        .child(
            text(initial)
                .font(look.k.ty.text_xsmall_medium)
                .color(look.text()),
        )
        .a11y_hidden()
}

/// The top of the sidebar: the workspace showing, as its tile and name, opening a menu to
/// switch to another connected workspace, add one, or disconnect this one.
fn workspace_switcher(s: &App, look: &Look, layer: &mut Vec<El>) -> El {
    let k = &look.k;
    let name = s.workspace_name();
    let open = s.menu == Some(MenuAt::Workspace);
    let trigger = SidebarRow::new(name.clone())
        .avatar(workspace_tile(&name, look))
        .title_style(k.ty.ui_medium)
        .trailing(icon(&icons::CHEVRON_DOWN, 14.0).color(look.faint()))
        .on_select(move |s: &mut App, _: &mut Tx| {
            s.menu = if open { None } else { Some(MenuAt::Workspace) }
        })
        .build(k)
        .key("workspace");
    let mut menu = Menu::new("workspace-menu")
        .label("Workspaces")
        .trigger(trigger)
        .open(open)
        .placement(Placement::BottomStart)
        .min_width(240.0)
        .on_close(|s: &mut App| s.menu = None);
    if open {
        let live = s.sync != Sync::Demo;
        for (id, ws) in &s.workspaces {
            let target = id.clone();
            menu = menu.item(
                MenuItem::new(ws.clone())
                    .key(format!("ws-{id}"))
                    .checked(live && s.workspace.as_deref() == Some(id.as_str()))
                    .on_select_tx(move |s: &mut App, tx: &mut Tx| {
                        s.switch_workspace(&target, tx.clock())
                    }),
            );
        }
        if !s.workspaces.is_empty() {
            menu = menu.separator();
        }
        menu = menu.item(
            MenuItem::new(if live || !s.workspaces.is_empty() {
                "Add a workspace…"
            } else {
                "Connect Notion…"
            })
            .key("ws-add")
            .icon(&icons::PLUS)
            .on_select_tx(|s: &mut App, tx: &mut Tx| s.open_connect(tx)),
        );
        if live && s.token_source == Some(crate::TokenSource::Vault) {
            menu = menu.item(
                MenuItem::new(format!("Disconnect {name}"))
                    .key("menu-disconnect")
                    .description(format!(
                        "Removes its token from {}",
                        crate::secret::vault_name()
                    ))
                    .danger(true)
                    .on_select_tx(|s: &mut App, tx: &mut Tx| s.disconnect(tx.clock())),
            );
        }
    }
    menu.build(k, layer)
}

/// The ⋯ on a sidebar row under the pointer (or whose menu is open): the row's menu, as a
/// right-click opens it.
fn nav_more(s: &App, id: &str, look: &Look) -> Option<El> {
    let open = matches!(&s.menu, Some(MenuAt::Nav(m, _)) if m == id);
    if !(open || s.hover_nav.as_deref() == Some(id)) {
        return None;
    }
    let mid = id.to_owned();
    Some(
        row()
            .key("nav-more")
            .size(22.0, 22.0)
            .center()
            .radius(5.0)
            .hover(look.line())
            .role("button")
            .label("Page actions")
            .child(icon(&icons::MORE_HORIZONTAL, 14.0).color(look.muted()))
            .on_press(move |s: &mut App, tx: &mut Tx| {
                if let Some(p) = tx.press_point() {
                    s.menu = Some(MenuAt::Nav(mid.clone(), p.window()));
                }
            }),
    )
}

/// What every sidebar page row does beyond selecting: its menu on right-click, and ⋯ on hover.
fn nav_row_handlers(row: El, id: &str) -> El {
    let (menu_id, hid) = (id.to_owned(), id.to_owned());
    row.on_secondary_press(move |s: &mut App, at: rune::PointerPress, _: &mut Tx| {
        s.menu = Some(MenuAt::Nav(menu_id.clone(), at))
    })
    .on_hover_change(move |s: &mut App, over: bool, tx: &mut Tx| {
        if over {
            s.hover_nav = Some(hid.clone());
        } else if s.hover_nav.as_deref() == Some(hid.as_str()) {
            s.hover_nav = None;
        } else {
            tx.live_only();
        }
    })
}

/// Favorites: the pages pinned to the top of the sidebar, flat, in the order they were added.
fn favorite_rows(s: &App, look: &Look) -> Vec<El> {
    let k = &look.k;
    s.favorites
        .iter()
        .filter_map(|id| s.item(id))
        .map(|item| {
            let id = item.id.clone();
            let go = id.clone();
            let mut r = SidebarRow::new(item.title_or_untitled())
                .avatar(page_icon(&item.icon, item.kind, 16.0, look))
                .selected(s.current.as_deref() == Some(id.as_str()))
                .on_select(move |s: &mut App, tx: &mut Tx| s.go(&go, tx.mods().cmd));
            if let Some(more) = nav_more(s, &id, look) {
                r = r.trailing(more);
            }
            nav_row_handlers(r.build(k).key(format!("fav-{id}")), &id)
        })
        .collect()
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
                move |s: &mut App, tx: &mut Tx| s.go(&id, tx.mods().cmd)
            });
        let mut trailing = row().gap(2.0).center_y();
        if let Some(more) = nav_more(s, &id, look) {
            trailing = trailing.child(more);
        }
        if kids {
            let id = id.clone();
            trailing = trailing.child(
                nu::Button::icon_only(if open {
                    &icons::CHEVRON_DOWN
                } else {
                    &icons::CHEVRON_RIGHT
                }, if open { "Collapse" } else { "Expand" })
                    .variant(nu::ButtonVariant::GhostMuted)
                    .size(nu::ButtonSize::Xs)
                    .on_press(move |s: &mut App| s.toggle_expanded(&id))
                    .build(&look.t)
                .key("disclosure"),
            );
        }
        r = r.trailing(trailing);
        out.push(nav_row_handlers(
            r.build(k).key(format!("nav-{}", item.id)),
            &id,
        ));
        if kids && open && depth < 6 {
            tree_rows(s, Some(&item.id), depth + 1, look, out);
        }
    }
}

fn toolbar(s: &App, look: &Look, layer: &mut Vec<El>, tabs_width: Option<f32>) -> Toolbar {
    let k = &look.k;
    let nav = row()
        .key("history")
        .gap(2.0)
        .child(tip(
            "Back",
            &shortcut("["),
            nu::Button::icon_only(&icons::CHEVRON_LEFT, "Back")
                .variant(nu::ButtonVariant::GhostMuted)
                .disabled(s.back.is_empty())
                .on_press(|s: &mut App| s.go_back())
                .build(&look.t)
                .key("back"),
            look,
            layer,
        ))
        .child(tip(
            "Forward",
            &shortcut("]"),
            nu::Button::icon_only(&icons::CHEVRON_RIGHT, "Forward")
                .variant(nu::ButtonVariant::GhostMuted)
                .disabled(s.forward.is_empty())
                .on_press(|s: &mut App| s.go_forward())
                .build(&look.t)
                .key("forward"),
            look,
            layer,
        ));
    let tabs = tab_strip(s, look, tabs_width, layer);
    let mut trailing = row().key("toolbar-actions").gap(4.0).center_y();
    if s.load == Load::Loading || (s.sync == Sync::Loading && !s.items.is_empty()) {
        trailing = trailing.child(
            row()
                .key("busy")
                .px(8.0)
                .child(Spinner::new().size(14.0).build(k)),
        );
    }
    let Some(cur) = s.current.clone() else {
        return Toolbar::new()
            .leading(row().gap(8.0).center_y().min_w(0.0).child(nav).child(tabs))
            .trailing(trailing);
    };
    let kind = s.kind_of(&cur);
    if kind == Kind::Page {
        let label = if s.comments_pane.is_open() {
            "Hide comments"
        } else {
            "Comments"
        };
        trailing = trailing.child(tip(
            label,
            &shortcut("Shift M"),
            nu::Button::icon_only(&icons::COMMENT, label)
                .variant(nu::ButtonVariant::GhostMuted)
                .on_press(|s: &mut App| s.toggle_comments())
                .build(&look.t)
                .key("comments-toggle"),
            look,
            layer,
        ));
    }
    let open = s.menu == Some(MenuAt::Page);
    let more = nu::Button::icon_only(&icons::MORE_HORIZONTAL, "More")
        .variant(nu::ButtonVariant::GhostMuted)
        .on_press(move |s: &mut App| s.menu = if open { None } else { Some(MenuAt::Page) })
        .build(&look.t)
        .key("more");
    let (a, b, c, d, e) = (
        cur.clone(),
        cur.clone(),
        cur.clone(),
        cur.clone(),
        cur.clone(),
    );
    let menu = Menu::new("page-menu")
        .label("Page")
        .trigger(more)
        .open(open)
        .placement(Placement::BottomEnd)
        .min_width(230.0)
        .on_close(|s: &mut App| s.menu = None)
        .item(
            MenuItem::new(if kind == Kind::Database {
                "New row"
            } else {
                "New page inside"
            })
            .key("page-new")
            .icon(&icons::PLUS)
            .shortcut(shortcut("N"))
            .on_select_tx(|s: &mut App, tx: &mut Tx| s.new_page(tx)),
        )
        .item(
            MenuItem::new("Rename")
                .key("page-rename")
                .on_select_tx(|s: &mut App, tx: &mut Tx| s.start_title_edit(tx)),
        )
        .item_if((kind == Kind::Page).then(|| {
            let id = cur.clone();
            MenuItem::new("Move to…")
                .key("page-move")
                .icon(&icons::ARROW_MOVE)
                .on_select_tx(move |s: &mut App, tx: &mut Tx| s.open_move(&id, tx))
        }))
        .separator()
        .item_if((kind == Kind::Page).then(|| {
            MenuItem::new("Default font")
                .key("page-font-default")
                .checked(s.current_look().font == crate::style::Font::Default)
                .on_select(|s: &mut App| s.restyle(|l| l.font = crate::style::Font::Default))
        }))
        .item_if((kind == Kind::Page).then(|| {
            MenuItem::new("Serif")
                .key("page-font-serif")
                .checked(s.current_look().font == crate::style::Font::Serif)
                .on_select(|s: &mut App| s.restyle(|l| l.font = crate::style::Font::Serif))
        }))
        .item_if((kind == Kind::Page).then(|| {
            MenuItem::new("Mono")
                .key("page-font-mono")
                .checked(s.current_look().font == crate::style::Font::Mono)
                .on_select(|s: &mut App| s.restyle(|l| l.font = crate::style::Font::Mono))
        }))
        .item_if((kind == Kind::Page).then(|| {
            MenuItem::new("Small text")
                .key("page-small")
                .checked(s.current_look().small)
                .on_select(|s: &mut App| s.restyle(|l| l.small = !l.small))
        }))
        .item_if((kind == Kind::Page).then(|| {
            MenuItem::new("Full width")
                .key("page-wide")
                .checked(s.current_look().wide)
                .on_select(|s: &mut App| s.restyle(|l| l.wide = !l.wide))
        }))
        .item_if((kind == Kind::Page).then(|| {
            MenuItem::new("Lock page")
                .key("page-lock")
                .description("Stops edits here, on this computer")
                .checked(s.current_look().locked)
                .on_select(|s: &mut App| s.restyle(|l| l.locked = !l.locked))
        }))
        .separator()
        .item({
            let id = cur.clone();
            MenuItem::new(if s.is_favorite(&cur) {
                "Remove from Favorites"
            } else {
                "Add to Favorites"
            })
            .key("page-favorite")
            .icon(&icons::STAR)
            .on_select(move |s: &mut App| s.toggle_favorite(&id))
        })
        .item(
            MenuItem::new("Copy link")
                .key("page-copy")
                .icon(&icons::LINK)
                .on_select_tx(move |s: &mut App, tx: &mut Tx| s.copy_link(&a, tx)),
        )
        .item(
            MenuItem::new("Copy as Markdown")
                .key("page-markdown")
                .icon(&icons::COPY)
                .on_select_tx(|s: &mut App, tx: &mut Tx| s.copy_markdown(tx)),
        )
        .item(
            MenuItem::new("Open in Notion")
                .key("page-open")
                .icon(&icons::EXTERNAL_LINK)
                .on_select_tx(move |s: &mut App, tx: &mut Tx| {
                    let url = s
                        .docs
                        .get(&b)
                        .map(|d| d.url.clone())
                        .or_else(|| s.item(&b).map(|i| i.url.clone()))
                        .unwrap_or_default();
                    if !url.is_empty() {
                        s.menu = None;
                        let _ = tx.open_url(&url);
                    }
                }),
        )
        .item(
            MenuItem::new("Reload")
                .key("page-reload")
                .shortcut(shortcut("R"))
                .on_select(move |s: &mut App| {
                    let _ = &c;
                    s.reload();
                }),
        );
    let has_cover = s.docs.get(&cur).is_some_and(|d| d.cover.is_some());
    let menu = if has_cover {
        menu.item(
            MenuItem::new("Remove cover")
                .key("page-cover")
                .on_select(|s: &mut App| s.remove_cover()),
        )
    } else {
        menu
    };
    let menu = menu
        .separator()
        .item(
            MenuItem::new("Move to trash")
                .key("page-trash")
                .icon(&icons::TRASH)
                .danger(true)
                .on_select(move |s: &mut App| {
                    let _ = &d;
                    s.ask_trash(&e);
                }),
        )
        .build(k, layer);
    trailing = trailing.child(menu);
    Toolbar::new()
        .leading(row().gap(8.0).center_y().min_w(0.0).child(nav).child(tabs))
        .trailing(trailing)
}

/// Where the open page sits: its parents, each a link, then its own title.
fn crumbs(s: &App, look: &Look) -> El {
    let k = &look.k;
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
        let title = s
            .docs
            .get(cur)
            .map(|d| d.title.clone())
            .or_else(|| s.item(cur).map(|i| i.title.clone()))
            .unwrap_or_default();
        let title = if title.trim().is_empty() {
            "Untitled".to_owned()
        } else {
            title
        };
        crumbs = crumbs.child(
            text(title)
                .key("crumb-current")
                .font(k.ty.ui_medium)
                .color(look.text())
                .truncate(),
        );
    }
    crumbs
}

/// The tab bar: a tab per open page, the open one filled, each closing from its × under the
/// pointer (while there's more than one), and + to start a new page in a new tab.
fn tab_strip(s: &App, look: &Look, width: Option<f32>, layer: &mut Vec<El>) -> El {
    let k = &look.k;
    let n = s.tabs.list.len();
    let room = width.unwrap_or(600.0) - 40.0;
    let tab_w = (room / n as f32 - 2.0).clamp(72.0, 200.0);
    let mut strip = row().key("tabs").gap(2.0).center_y().min_w(0.0).shrink();
    for (i, t) in s.tabs.list.iter().enumerate() {
        let active = i == s.tabs.active;
        let hovered = s.hover_tab.as_deref() == Some(t.id.as_str());
        let page = s.tab_page(i);
        let glyph = page.map_or(PageIcon::None, |p| {
            s.docs
                .get(p)
                .map(|d| d.icon.clone())
                .or_else(|| s.item(p).map(|it| it.icon.clone()))
                .unwrap_or(PageIcon::None)
        });
        let kind = page.map_or(Kind::Page, |p| s.kind_of(p));
        let (sid, cid, hid) = (t.id.clone(), t.id.clone(), t.id.clone());
        let mut tab = row()
            .key(format!("tab-{}", t.id))
            .w(tab_w)
            .h(30.0)
            .pl(8.0)
            .pr(4.0)
            .gap(6.0)
            .center_y()
            .radius(7.0)
            .fill(if active {
                look.selected()
            } else {
                Color::TRANSPARENT
            })
            .hover(if active { look.selected() } else { look.wash() })
            .role("tab")
            .label(s.tab_title(i))
            .focus_selected(active)
            .child(page_icon(&glyph, kind, 16.0, look))
            .child(
                text(s.tab_title(i))
                    .font(k.ty.ui)
                    .color(if active { look.text() } else { look.muted() })
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0),
            )
            .on_press(move |s: &mut App| s.select_tab(&sid))
            .on_hover_change(move |s: &mut App, over: bool, tx: &mut Tx| {
                if over {
                    s.hover_tab = Some(hid.clone());
                } else if s.hover_tab.as_deref() == Some(hid.as_str()) {
                    s.hover_tab = None;
                } else {
                    tx.live_only();
                }
            });
        if n > 1 && (hovered || active) {
            tab = tab.child(
                row()
                    .key("close")
                    .size(20.0, 20.0)
                    .center()
                    .radius(5.0)
                    .hover(look.line())
                    .role("button")
                    .label("Close tab")
                    .child(icon(&icons::X, 12.0).color(look.muted()))
                    .on_press(move |s: &mut App, tx: &mut Tx| s.close_tab(&cid, tx.clock())),
            );
        }
        strip = strip.child(tab);
    }
    strip.child(tip(
        "New tab",
        &shortcut("T"),
        nu::Button::icon_only(&icons::PLUS, "New page in a new tab")
            .variant(nu::ButtonVariant::GhostMuted)
            .on_press_tx(|s: &mut App, tx: &mut Tx| s.new_tab_page(tx))
            .build(&look.t)
            .key("new-tab"),
        look,
        layer,
    ))
}

/// A Notra tooltip over `trigger` while it's hovered: its name and its keys.
fn tip(label: &str, keys: &str, trigger: El, look: &Look, layer: &mut Vec<El>) -> El {
    nu::Tooltip::new(format!("tip-{}", label.to_lowercase().replace(' ', "-")), label)
        .kbd(keys)
        .trigger(trigger)
        .build(&look.t, layer)
}

fn main_panel(s: &App, look: &Look, layer: &mut Vec<El>) -> El {
    let k = &look.k;
    let doc = s.current.as_deref().and_then(|c| s.docs.get(c));
    let body = match (doc, &s.load, &s.sync) {
        (Some(d), _, _) => match &d.body {
            Body::Page { .. } => {
                crate::blocks::page(s, d, &look.for_page(s.page_look(&d.id)), layer)
            }
            Body::Database { .. } => crate::database::database(s, d, look, layer),
        },
        (None, Load::Failed(e), _) => problem(e, look),
        (None, _, Sync::Failed(e)) => problem(e, look),
        (None, _, _) => reading_column(
            col()
                .key("doc-loading")
                .gap(22.0)
                .pt(4.0)
                .child(Skeleton::new().width(320.0).height(30.0).build(k))
                .child(Skeleton::new().lines(7).build(k)),
        ),
    };
    let nested = s
        .current
        .as_deref()
        .is_some_and(|c| !s.ancestors(c).is_empty());
    let mut panel = col().key("panel").w_full().h_full().min_h(0.0);
    if nested {
        panel = panel.child(
            row()
                .key("page-bar")
                .w_full()
                .h(34.0)
                .px(16.0)
                .center_y()
                .shrink_by(0.0)
                .child(crumbs(s, look)),
        );
    }
    let mut panel = panel.child(col().w_full().grow(1.0).min_h(0.0).child(body));
    if let Some(t) = &s.trashed {
        panel = panel.child(
            row()
                .key("undo-trash")
                .w_full()
                .px(24.0)
                .py(6.0)
                .gap(8.0)
                .center_y()
                .border_sides([1.0, 0.0, 0.0, 0.0], look.line())
                .child(icon(&icons::TRASH, 14.0).color(look.muted()))
                .child(
                    text(format!("Moved “{}” to the trash", t.title))
                        .font(k.ty.ui)
                        .color(look.muted())
                        .truncate()
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(
                    nu::Button::new("Undo")
                        .variant(nu::ButtonVariant::Ghost)
                        .on_press(|s: &mut App| s.undo_trash())
                        .build(&look.t)
                        .key("undo"),
                ),
        );
    }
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
                .child(icon(&icons::ALERT_TRIANGLE, 14.0).color(look.tint(Tint::Red)))
                .child(
                    text(msg.clone())
                        .font(k.ty.ui)
                        .color(look.muted())
                        .truncate()
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(
                    nu::Button::icon_only(&icons::X, "Dismiss")
                        .variant(nu::ButtonVariant::GhostMuted)
                        .size(nu::ButtonSize::Xs)
                        .on_press(|s: &mut App| s.notice = None)
                        .build(&look.t)
                        .key("notice-close"),
                ),
        );
    }
    panel
}

/// The centred, scrolling reading column every page sits in, under an optional full-width band.
pub fn reading_column(inner: El) -> El {
    reading_column_with(None, inner)
}

pub fn reading_column_with(band: Option<El>, inner: El) -> El {
    reading_column_wide(band, inner, false)
}

/// The page column: Notion's reading width, or the whole panel for a full-width page.
pub fn reading_column_wide(band: Option<El>, inner: El, wide: bool) -> El {
    col()
        .key("doc-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .items_center()
        .children(band)
        .child(
            inner
                .w_full()
                .max_w(if wide {
                    f32::INFINITY
                } else {
                    READING_W + 2.0 * GUTTER
                })
                .px(GUTTER)
                .pt(40.0)
                .pb(160.0),
        )
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
}

fn problem(msg: &str, look: &Look) -> El {
    let k = &look.k;
    reading_column(
        col()
            .key("problem")
            .gap(12.0)
            .child(
                text("Couldn't open this page")
                    .font(look.style(20.0, 28.0, 500.0))
                    .color(look.fg(1.0)),
            )
            .child(
                text(msg.to_owned())
                    .font(look.body())
                    .color(look.muted())
                    .wrap(),
            )
            .child(
                row().pt(4.0).child(
                    nu::Button::new("Try again")
                        .variant(nu::ButtonVariant::Outline)
                        .on_press(|s: &mut App| s.reload())
                        .build(&look.t)
                        .key("retry"),
                ),
            ),
    )
}

fn comments_pane(s: &App, look: &Look, layer: &mut Vec<El>) -> El {
    let k = &look.k;
    let page = s.thread().unwrap_or_default();
    let mut list = col()
        .key("comment-list")
        .w_full()
        .gap(16.0)
        .px(16.0)
        .pt(16.0)
        .pb(8.0);
    match s.comments.get(&page) {
        None | Some(Comments::Loading) => list = list.child(Skeleton::new().lines(3).build(k)),
        Some(Comments::Failed(e)) => {
            let hint = if e.contains("capabilit") || e.contains("permission") || e.contains("403") {
                "Give the integration the Read comments and Insert comments capabilities in Notion's integration settings."
            } else {
                e.as_str()
            };
            list = list.child(
                text(hint.to_owned())
                    .font(k.ty.ui)
                    .color(look.muted())
                    .wrap(),
            );
        }
        Some(Comments::Ready(c)) if c.is_empty() => {
            list = list.child(text("No comments yet").font(k.ty.ui).color(look.muted()))
        }
        Some(Comments::Ready(c)) => {
            for comment in c {
                list = list.child(comment_row(s, comment, look, layer));
            }
        }
    }
    let composer = col()
        .key("comment-composer")
        .w_full()
        .padding(12.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], look.line())
        .child(
            text_input(&s.comment_draft, look.style(14.0, 21.0, 400.0))
                .key("comment-draft")
                .w_full()
                .min_h(40.0)
                .padding(10.0)
                .radius(10.0)
                .continuous_corners()
                .fill(look.wash())
                .color(look.text())
                .caret(look.fg(1.0), look.fg(0.18))
                .placeholder("Add a comment…", look.faint())
                .label("Add a comment")
                .on_edit(|s: &mut App| &mut s.comment_draft)
                .on_submit(|s: &mut App, tx: &mut Tx| s.send_comment(tx.clock())),
        );
    col()
        .key("comments")
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(
            row()
                .w_full()
                .h(48.0)
                .px(16.0)
                .gap(8.0)
                .center_y()
                .child(
                    text(if s.comment_on.is_some() {
                        "Comments on a block"
                    } else {
                        "Comments"
                    })
                    .font(k.ty.ui_medium)
                    .color(look.text()),
                )
                .child(spacer())
                .children(s.comment_on.is_some().then(|| {
                    row()
                        .key("comments-page")
                        .h(26.0)
                        .px(8.0)
                        .radius(8.0)
                        .center_y()
                        .hover_fill(look.wash())
                        .cursor(Cursor::Pointer)
                        .role("button")
                        .label("The page's comments")
                        .child(text("Page").font(k.ty.small).color(look.muted()))
                        .on_press(|s: &mut App| s.page_comments())
                })),
        )
        .children(s.comment_on.as_ref().and_then(|b| s.block(b)).map(|b| {
            let quote = b.kind.text().map(|t| t.to_plain()).unwrap_or_default();
            row().w_full().px(16.0).pb(4.0).child(
                row()
                    .key("comment-quote")
                    .w_full()
                    .pl(10.0)
                    .border_sides([0.0, 0.0, 0.0, 2.0], look.fg(0.25))
                    .child(
                        text(quote)
                            .font(look.style(13.0, 19.0, 400.0))
                            .color(look.muted())
                            .max_lines(3),
                    ),
            )
        }))
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(list)
                .scroll(rune::ScrollSpec { stick_bottom: true }),
        )
        .child(composer)
}

/// One comment: when, then its text. Comments this integration wrote get a hover menu to edit
/// or delete them, the only ones the API lets it change.
fn comment_row(s: &App, c: &crate::notion::Comment, look: &Look, layer: &mut Vec<El>) -> El {
    let k = &look.k;
    let body = look.style(14.0, 21.0, 400.0);
    let open = s.menu == Some(MenuAt::Comment(c.id.clone()));
    let hovered = s.hover_comment.as_deref() == Some(c.id.as_str());
    let actions = if c.mine && (hovered || open) {
        let (mid, eid, did) = (c.id.clone(), c.id.clone(), c.id.clone());
        let button = nu::Button::icon_only(&icons::MORE_HORIZONTAL, "Comment actions")
            .variant(nu::ButtonVariant::GhostMuted)
            .size(nu::ButtonSize::Xs)
            .on_press(move |s: &mut App| {
                s.menu = if open {
                    None
                } else {
                    Some(MenuAt::Comment(mid.clone()))
                };
            })
            .build(&look.t)
            .key("comment-actions");
        let mut menu = Menu::new(format!("comment-menu-{}", c.id))
            .label("Comment")
            .trigger(button)
            .open(open)
            .placement(Placement::BottomEnd)
            .min_width(160.0)
            .on_close(|s: &mut App| s.menu = None);
        if open {
            menu = menu
                .item(
                    MenuItem::new("Edit")
                        .key("comment-edit")
                        .icon(&icons::EDIT)
                        .on_select(move |s: &mut App| s.edit_comment(&eid)),
                )
                .item(
                    MenuItem::new("Delete")
                        .key("comment-delete")
                        .icon(&icons::TRASH)
                        .danger(true)
                        .on_select(move |s: &mut App| s.delete_comment(&did)),
                );
        }
        menu.build(k, layer)
    } else {
        el().h(24.0)
    };
    let editing = s.comment_edit.as_ref().filter(|(id, _)| *id == c.id);
    let content = match editing {
        Some((_, edit)) => text_input(edit, body)
            .key("comment-editor")
            .w_full()
            .min_h(40.0)
            .padding(10.0)
            .radius(10.0)
            .continuous_corners()
            .fill(look.wash())
            .color(look.text())
            .caret(look.fg(1.0), look.fg(0.18))
            .label("Edit comment")
            .on_edit_opt(|s: &mut App| s.comment_edit.as_mut().map(|(_, e)| e))
            .on_submit(|s: &mut App, _: &mut Tx| s.save_comment_edit())
            .on_escape(|s: &mut App, _: &mut Tx| s.comment_edit = None),
        None => crate::blocks::rich_text(&c.text, body, look.text(), look).selectable(true),
    };
    let hid = c.id.clone();
    col()
        .key(format!("comment-{}", c.id))
        .w_full()
        .gap(4.0)
        .child(
            row()
                .w_full()
                .h(24.0)
                .center_y()
                .gap(8.0)
                .child(
                    text(c.author.clone())
                        .font(look.style(13.0, 18.0, 500.0))
                        .color(look.text()),
                )
                .child(text(c.when.clone()).font(k.ty.small).color(look.faint()))
                .child(spacer())
                .child(actions),
        )
        .child(content)
        .on_hover_change(move |s: &mut App, over: bool, tx: &mut Tx| {
            if over {
                s.hover_comment = Some(hid.clone());
            } else if s.hover_comment.as_deref() == Some(hid.as_str()) {
                s.hover_comment = None;
            } else {
                tx.live_only();
            }
        })
}

/// A database row open beside its database, as Notion's side peek: a compact title, its
/// properties on one value column (each editable in place), its text, and a way to open it
/// as a full page.
fn peek_pane(s: &App, look: &Look, layer: &mut Vec<El>) -> El {
    let k = &look.k;
    let Some(id) = s.peek.clone() else {
        return el();
    };
    let doc = s.docs.get(&id);
    let open_id = id.clone();
    let bar = row()
        .key("peek-bar")
        .w_full()
        .h(48.0)
        .px(12.0)
        .gap(4.0)
        .center_y()
        .child(
            nu::Button::icon_only(&icons::X, "Close peek")
                .variant(nu::ButtonVariant::GhostMuted)
                .on_press(|s: &mut App| s.close_peek())
                .build(&look.t)
                .key("peek-close"),
        )
        .child(spacer())
        .child(
            nu::Button::new("Open as page")
                .variant(nu::ButtonVariant::Ghost)
                .icon(&icons::EXTERNAL_LINK)
                .on_press(move |s: &mut App| {
                    s.peek = None;
                    s.open_row(&open_id);
                })
                .build(&look.t)
                .key("peek-open"),
        );
    let mut body = col().key("peek-body").w_full().px(20.0).pb(24.0).gap(14.0);
    let Some(d) = doc else {
        return col()
            .key("peek")
            .w_full()
            .h_full()
            .child(bar)
            .child(body.child(Skeleton::new().lines(5).build(k)));
    };
    let title = if d.title.trim().is_empty() {
        "Untitled".to_owned()
    } else {
        d.title.clone()
    };
    let title_style = look.style(20.0, 28.0, 500.0);
    body = body.child(match &s.peek_title {
        Some(edit) => text_input(edit, title_style)
            .key("peek-title-editor")
            .w_full()
            .single_line()
            .color(look.fg(1.0))
            .caret(look.fg(1.0), look.fg(0.18))
            .placeholder("Untitled", look.fg(0.3))
            .label("Title")
            .on_edit_opt(|s: &mut App| s.peek_title.as_mut())
            .on_submit(|s: &mut App, _: &mut Tx| s.commit_peek_title())
            .on_escape(|s: &mut App, _: &mut Tx| s.peek_title = None)
            .on_focus_change(|s: &mut App, focused: bool, _: &mut Tx| {
                if !focused {
                    s.commit_peek_title();
                }
            }),
        None => text(title)
            .key("peek-title")
            .font(title_style)
            .color(look.fg(if d.title.trim().is_empty() { 0.3 } else { 1.0 }))
            .wrap()
            .cursor(Cursor::Text)
            .on_press(|s: &mut App, tx: &mut Tx| s.start_peek_title(tx)),
    });
    if let Body::Page { props, blocks } = &d.body {
        let mut list = col().key("peek-props").w_full().gap(2.0);
        for (name, value) in props {
            let column = d.schema.iter().find(|c| &c.name == name).or_else(|| {
                match s.current_doc().map(|c| &c.body) {
                    Some(Body::Database { columns, .. }) => {
                        columns.iter().find(|c| &c.name == name)
                    }
                    _ => None,
                }
            });
            list = list.child(
                row()
                    .key(format!("peek-prop-{name}"))
                    .w_full()
                    .h(32.0)
                    .gap(12.0)
                    .center_y()
                    .child(
                        text(name.clone())
                            .font(look.style(13.0, 18.0, 400.0))
                            .color(look.muted())
                            .truncate()
                            .w(120.0)
                            .shrink_by(0.0),
                    )
                    .child(
                        row()
                            .grow(1.0)
                            .min_w(0.0)
                            .h_full()
                            .center_y()
                            .clip_rounded(0.0)
                            .child(crate::blocks::prop_value(
                                s,
                                Some(&id),
                                name,
                                value,
                                column,
                                look,
                                layer,
                            )),
                    ),
            );
        }
        body = body.child(list);
        let lines: Vec<El> = blocks
            .iter()
            .filter_map(|b| b.kind.text())
            .filter(|t| !t.is_empty())
            .take(40)
            .map(|t| {
                crate::blocks::rich_text(t, look.style(14.0, 22.0, 400.0), look.text(), look)
                    .selectable(true)
            })
            .collect();
        if !lines.is_empty() {
            body = body.child(
                col()
                    .key("peek-text")
                    .w_full()
                    .gap(6.0)
                    .pt(12.0)
                    .border_sides([1.0, 0.0, 0.0, 0.0], look.line())
                    .children(lines),
            );
        }
    }
    col()
        .key("peek")
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(bar)
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(body)
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                }),
        )
}

fn connect_dialog(s: &App, look: &Look, layer: &mut Vec<El>) {
    let k = &look.k;
    let Some(c) = &s.connect else { return };
    let step = |n: &str, body: El| {
        row()
            .w_full()
            .gap(10.0)
            .child(
                row()
                    .size(22.0, 22.0)
                    .radius(11.0)
                    .center()
                    .shrink_by(0.0)
                    .fill(look.wash())
                    .child(
                        text(n.to_owned())
                            .font(k.ty.small_medium)
                            .color(look.muted()),
                    ),
            )
            .child(col().grow(1.0).min_w(0.0).pt(2.0).child(body))
    };
    let line = |t: &str| {
        text(t.to_owned())
            .font(look.style(14.0, 20.0, 400.0))
            .color(look.text())
            .wrap()
    };
    let open_integrations = nu::Button::new("Open Notion integrations")
        .variant(nu::ButtonVariant::Outline)
        .icon(&icons::EXTERNAL_LINK)
        .on_press_tx(|s: &mut App, tx: &mut Tx| {
            s.follow_link("https://www.notion.so/profile/integrations", tx)
        })
        .build(&look.t)
        .key("connect-open");
    let field = rune_kit::TextInput::new(&c.edit)
        .placeholder("ntn_…")
        .label("Integration secret")
        .secure()
        .width(None)
        .disabled(c.checking)
        .on_edit_opt(|s: &mut App| s.connect.as_mut().map(|c| &mut c.edit))
        .on_submit(|s: &mut App, _: &mut Tx| s.submit_connect())
        .build(k)
        .key("connect-token");
    let mut body = col()
        .key("connect-body")
        .w_full()
        .px(16.0)
        .pt(4.0)
        .pb(16.0)
        .gap(14.0)
        .child(step("1", col().gap(8.0).child(line("Make an internal integration and give it Read, Update and Insert content, plus Read and Insert comments.")).child(row().child(open_integrations))))
        .child(step("2", line("In Notion, open each top-level page you want here, then ⋯ → Connections → your integration.")))
        .child(step("3", col().w_full().gap(8.0).child(line("Paste the integration's secret.")).child(field)));
    if let Some(e) = &c.error {
        body = body.child(
            text(e.clone())
                .key("connect-error")
                .font(look.style(13.0, 18.0, 400.0))
                .color(look.tint(Tint::Red))
                .wrap(),
        );
    }
    body = body.child(
        text(format!(
            "Runtion keeps it in {} and sends it only to Notion.",
            crate::secret::vault_name()
        ))
        .font(look.style(13.0, 18.0, 400.0))
        .color(look.faint())
        .wrap(),
    );
    let connect = if c.checking {
        nu::Button::new("Checking…")
            .loading(true)
            .build(&look.t)
            .key("connect-submit")
    } else {
        nu::Button::new("Connect")
            .on_press(|s: &mut App| s.submit_connect())
            .build(&look.t)
            .key("connect-submit")
    };
    nu::Dialog::new("connect")
        .title("Connect your Notion workspace")
        .open(true)
        .width(480.0)
        .on_close(|s: &mut App| s.connect = None)
        .body(body)
                .action(nu::Button::new("Cancel")
                .variant(nu::ButtonVariant::Ghost)
                .on_press(|s: &mut App| s.connect = None)
                .build(&look.t)
                .key("connect-cancel"),)
        .action(connect)
        .build(&look.t, layer);
}

/// The kit with its contrast button turned solid red: destructive confirms are filled, not ghost.
fn danger_kit(look: &Look) -> Kit {
    let mut k = look.k.clone();
    let red = look.tint(Tint::Red);
    let red = if look.dark {
        oklch(0.62, 0.19, 25.0)
    } else {
        red
    };
    k.c.bg_contrast = red;
    k.c.contrast_hover = Color::WHITE.alpha(0.10);
    k.c.contrast_pressed = Color::BLACK.alpha(0.10);
    k.c.text_contrast = Color::WHITE;
    k
}

fn trash_dialog(s: &App, look: &Look, layer: &mut Vec<El>) {
    let k = &look.k;
    let Some(id) = &s.confirm_trash else { return };
    let title = s
        .item(id)
        .map_or("this page", |i| i.title_or_untitled())
        .to_owned();
    let kids = s.has_children(id);
    let body = if kids {
        format!(
            "“{title}” and the pages inside it go to Notion's trash. You can restore them from there for 30 days."
        )
    } else {
        format!("“{title}” goes to Notion's trash. You can restore it from there for 30 days.")
    };
    nu::Dialog::new("trash")
        .title("Move to trash?")
        .description(body)
        .open(true)
        .width(420.0)
        .on_close(|s: &mut App| s.confirm_trash = None)
                .action(nu::Button::new("Cancel")
                .variant(nu::ButtonVariant::Ghost)
                .on_press(|s: &mut App| s.confirm_trash = None)
                .build(&look.t)
                .key("trash-cancel"),)
        .action(nu::Button::new("Move to trash")
                .variant(nu::ButtonVariant::Destructive)
                .on_press_tx(|s: &mut App, tx: &mut Tx| s.trash(tx.clock()))
                .build(&look.t)
                .key("trash-confirm"),)
        .build(&look.t, layer);
}

fn delete_property_dialog(s: &App, look: &Look, layer: &mut Vec<El>) {
    let k = &look.k;
    let name = match (s.confirm_prop, s.current_doc().map(|d| &d.body)) {
        (Some(i), Some(Body::Database { columns, .. })) => columns.get(i).map(|c| c.name.clone()),
        _ => None,
    };
    let Some(name) = name else { return };
    nu::Dialog::new("delete-property")
        .title("Delete property?")
        .description(format!(
            "“{name}” and its value in every row are deleted from the database."
        ))
        .open(true)
        .width(420.0)
        .on_close(|s: &mut App| s.confirm_prop = None)
                .action(nu::Button::new("Cancel")
                .variant(nu::ButtonVariant::Ghost)
                .on_press(|s: &mut App| s.confirm_prop = None)
                .build(&look.t)
                .key("prop-delete-cancel"),)
        .action(nu::Button::new("Delete property")
                .variant(nu::ButtonVariant::Destructive)
                .on_press(|s: &mut App| s.delete_column())
                .build(&look.t)
                .key("prop-delete-confirm"),)
        .build(&look.t, layer);
}

fn palette(s: &App, look: &Look, layer: &mut Vec<El>) {
    let k = &look.k;
    let Some(p) = &s.palette else { return };
    let results = s.palette_results();
    let field = text_input(&p.query, look.style(17.0, 24.0, 400.0))
        .key("palette-query")
        .grow(1.0)
        .min_w(0.0)
        .single_line()
        .color(look.fg(1.0))
        .caret(look.fg(1.0), look.fg(0.18))
        .placeholder(
            if p.moving.is_some() {
                "Move to…"
            } else {
                "Search pages"
            },
            look.faint(),
        )
        .label(if p.moving.is_some() {
            "Move to"
        } else {
            "Search pages"
        })
        .on_edit_opt(|s: &mut App| s.palette.as_mut().map(|p| &mut p.query))
        .on_submit(|s: &mut App, _: &mut Tx| s.palette_open_cursor())
        .on_escape(|s: &mut App, _: &mut Tx| s.palette = None);
    let bar = row()
        .key("palette-bar")
        .w_full()
        .h(50.0)
        .px(16.0)
        .gap(12.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], look.line())
        .child(icon(&icons::SEARCH, 18.0).color(look.muted()))
        .child(field);
    let heading = if p.query.text.trim().is_empty() {
        "Recent"
    } else {
        "Pages"
    };
    let mut list = col().key("palette-results").w_full().padding(8.0);
    if results.is_empty() {
        list = list.child(
            row().h(40.0).px(10.0).center_y().child(
                text("No pages match")
                    .font(look.style(13.0, 18.0, 400.0))
                    .color(look.muted()),
            ),
        );
    } else {
        list = list.child(
            text(heading)
                .font(look.style(12.0, 16.0, 500.0))
                .color(look.faint())
                .px(10.0)
                .pt(4.0)
                .pb(6.0),
        );
    }
    for (i, item) in results.iter().enumerate() {
        let id = item.id.clone();
        let trail = s
            .ancestors(&item.id)
            .iter()
            .map(|a| a.title_or_untitled().to_owned())
            .collect::<Vec<_>>()
            .join(" / ");
        let trail = if trail.is_empty() && item.kind == Kind::Database {
            "Database".to_owned()
        } else {
            trail
        };
        let trail = s.palette_snippet(&item.id).unwrap_or(trail);
        let mut r = row()
            .key(format!("palette-{}", item.id))
            .w_full()
            .h(40.0)
            .px(10.0)
            .gap(10.0)
            .center_y()
            .radius(10.0)
            .continuous_corners()
            .hover_fill(look.wash())
            .cursor(Cursor::Pointer)
            .role("option")
            .label(item.title_or_untitled().to_owned())
            .child(
                row()
                    .key("lead")
                    .size(24.0, 24.0)
                    .center()
                    .child(page_icon(&item.icon, item.kind, 18.0, look)),
            )
            .child(
                text(item.title_or_untitled().to_owned())
                    .font(look.style(13.0, 18.0, 500.0))
                    .color(look.text())
                    .truncate()
                    .shrink(),
            )
            .child(spacer())
            .child(
                text(trail)
                    .font(look.style(12.0, 16.0, 400.0))
                    .color(look.faint())
                    .truncate()
                    .shrink()
                    .max_w(300.0),
            )
            .on_press(
                move |s: &mut App| match s.palette.take().and_then(|p| p.moving) {
                    Some(page) => s.move_page(&page, &id),
                    None => s.navigate(&id, true),
                },
            );
        if i == p.cursor() {
            r = r.fill(look.selected());
        }
        list = list.child(r);
    }
    let foot = row()
        .key("palette-foot")
        .w_full()
        .h(34.0)
        .px(16.0)
        .gap(14.0)
        .center_y()
        .border_sides([1.0, 0.0, 0.0, 0.0], look.line())
        .child(
            text("↑↓ to move")
                .font(look.style(12.0, 16.0, 400.0))
                .color(look.faint()),
        )
        .child(
            text("Return to open")
                .font(look.style(12.0, 16.0, 400.0))
                .color(look.faint()),
        )
        .child(
            text("Esc to close")
                .font(look.style(12.0, 16.0, 400.0))
                .color(look.faint()),
        );
    Dialog::new("palette", "Search")
        .header(false)
        .open(true)
        .width(620.0)
        .fit()
        .body_padded(false)
        .click_outside(true)
        .on_close(|s: &mut App| s.palette = None)
        .child(col().w_full().child(bar).child(list).child(foot))
        .build(k, layer);
}

/// The block context menu's entries, with "Turn into" as a submenu.
pub fn block_menu_items(s: &App, block: &str) -> Vec<MenuItem> {
    let turnable = s
        .current_doc()
        .and_then(|d| match &d.body {
            Body::Page { blocks, .. } => crate::notion::find_block(blocks, block).map(|b| {
                b.children.is_empty()
                    && (b.kind.api_name().is_some()
                        || matches!(b.kind, crate::notion::BlockKind::Code { .. }))
            }),
            Body::Database { .. } => None,
        })
        .unwrap_or(false);
    let mut items = Vec::new();
    if turnable {
        let entries = TURN_INTO
            .iter()
            .map(|(label, kind)| {
                let (id, kind) = (block.to_owned(), *kind);
                MenuEntry::item(
                    MenuItem::new(*label)
                        .key(format!("into-{kind}"))
                        .on_select_tx(move |s: &mut App, tx: &mut Tx| {
                            s.turn_into(&id, kind, tx.clock());
                        }),
                )
            })
            .collect();
        items.push(
            MenuItem::new("Turn into")
                .key("block-turn")
                .submenu(entries, s.submenu)
                .on_submenu(|s: &mut App, open| s.submenu = open),
        );
    }
    let copyable = s
        .current_doc()
        .and_then(|d| match &d.body {
            Body::Page { blocks, .. } => crate::notion::find_block(blocks, block).map(|b| {
                crate::notion::NewBlock::like(b, crate::notion::Text::default()).is_some()
            }),
            Body::Database { .. } => None,
        })
        .unwrap_or(false);
    if copyable {
        let id = block.to_owned();
        items.push(
            MenuItem::new("Duplicate")
                .key("block-duplicate")
                .icon(&icons::COPY)
                .on_select(move |s: &mut App| s.duplicate_block(&id)),
        );
    }
    let id = block.to_owned();
    items.push(
        MenuItem::new("Comment")
            .key("block-comment")
            .icon(&icons::COMMENT)
            .on_select_tx(move |s: &mut App, tx: &mut Tx| s.comment_on_block(&id, tx)),
    );
    let id = block.to_owned();
    items.push(
        MenuItem::new("Copy link to block")
            .key("block-link")
            .icon(&icons::LINK)
            .on_select_tx(move |s: &mut App, tx: &mut Tx| s.copy_block_link(&id, tx)),
    );
    let id = block.to_owned();
    items.push(
        MenuItem::new("Delete")
            .key("block-delete")
            .icon(&icons::TRASH)
            .danger(true)
            .on_select(move |s: &mut App| s.delete_block(&id)),
    );
    items
}
