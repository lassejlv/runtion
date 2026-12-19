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
    ButtonMetrics, BySize, IconButtonMetrics, Kit, PaletteFocus, PaletteSeed, Placement,
};

use crate::icons;
use crate::notion::{Body, Icon as PageIcon, Kind, Parent, Tint};
use crate::{App, Comments, Load, MenuAt, Sync, Update};

/// A light window can be drawn on a dark system material. Keep just a
/// hint of the desktop in the sidebar and use opaque paper in light mode.
const LIGHT_FROST: f32 = 0.92;
const FROST: f32 = 0.3;
const FROST_UNTINTED: f32 = 0.5;
pub const READING_W: f32 = 720.0;
pub const GUTTER: f32 = 56.0;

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
    pub panel_width: f32,
    pub window_width: f32,
    pub window_height: f32,
}

impl Look {
    pub fn fg(&self, a: f32) -> Color {
        self.ink.alpha(a)
    }
    pub fn text(&self) -> Color {
        self.fg(if self.dark { 0.86 } else { 0.84 })
    }
    pub fn muted(&self) -> Color {
        self.fg(if self.dark { 0.65 } else { 0.66 })
    }
    /// Secondary layers in two-tone artwork already carry 40% opacity.
    pub fn icon(&self) -> Color {
        self.fg(if self.dark { 0.88 } else { 0.79 })
    }

    pub fn faint(&self) -> Color {
        self.fg(if self.dark { 0.56 } else { 0.57 })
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
            look.scale *= 14.0 / 16.0;
        }
        look
    }
    pub fn reading_width(&self, wide: bool) -> f32 {
        let available = self.panel_width - 2.0 * GUTTER;
        if wide {
            available
        } else {
            available.min(READING_W)
        }
    }

    pub fn body(&self) -> TextStyle {
        self.style(15.0, 24.0, 400.0)
    }
    pub fn mono(&self) -> TextStyle {
        TextStyle {
            size: 13.0 * self.scale,
            line_height: 21.0 * self.scale,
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
    if !dark {
        k.c.text_muted = hex("#39393D");
        k.c.text_faint = hex("#595960");
        k.c.icon_muted = hex("#44444A");
        k.c.icon_faint = hex("#5B5B61");
    }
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
    let control_scale = k.text_scale().min(1.25);
    for style in [
        &mut t.ty.xs3,
        &mut t.ty.xs2,
        &mut t.ty.xs,
        &mut t.ty.compact,
        &mut t.ty.sm,
        &mut t.ty.base,
        &mut t.ty.lg,
        &mut t.ty.xl2,
        &mut t.ty.code,
    ] {
        style.size *= control_scale;
        style.line_height *= control_scale;
    }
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
    c.muted_foreground = tone(if dark { 0.78 } else { 0.70 });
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
    let alpha = page_alpha(s, cx).max(if dark { 0.0 } else { LIGHT_FROST });
    let (width, height) = cx.window_size();
    let can_comment = s
        .current
        .as_deref()
        .is_some_and(|c| s.kind_of(c) == Kind::Page);
    let mut inspector = if s.peek.is_some() {
        s.peek_pane
    } else {
        s.comments_pane
    };
    if !can_comment && s.peek.is_none() {
        inspector.set_open(false);
    }
    // Preserve the saved widths. Only the current layout has to give up space.
    let budget = (width - 392.0).max(0.0);
    inspector.set_width(inspector.width().min(budget));
    let mut sidebar_state = s.sidebar;
    let room = budget - inspector.shown_width();
    if room < sidebar_state.min_width() {
        sidebar_state.set_open(false);
    } else {
        sidebar_state.set_width(sidebar_state.width().min(room));
    }
    s.sidebar_hidden
        .set(!sidebar_state.is_open() && s.sidebar.is_open());
    // The split view insets only the edges touching the window.
    let left = if sidebar_state.is_open() {
        sidebar_state.shown_width()
    } else {
        8.0
    };
    let right = if inspector.is_open() {
        inspector.shown_width()
    } else {
        8.0
    };
    let panel_width = width - left - right;
    let mut k = kit(dark).with_text_scale(cx.system_text_scale());
    let hex = |h: &str| rune::color::hex(h).expect("a valid colour");
    let (ground, panel, panel_alpha) = if dark {
        (hex("#0A0A0A"), hex("#111111"), 0.74)
    } else {
        (hex("#F5F5F7"), Color::WHITE, 1.0)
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
        scale: k.text_scale(),
        panel_width,
        window_width: width,
        window_height: height,
        t: notra_theme(dark, &k),
        k,
    };
    let k = &look.k;

    let mut layer = Vec::new();
    if s.sync == Sync::SignedOut {
        crate::settings::settings_dialog(s, &look, &mut layer);
        crate::notifications::draw(s, &look, &mut layer);
        return crate::ui::window(s.icon_style, crate::login::screen(s, &look), layer);
    }
    let side = sidebar(s, &look, &mut layer);
    let main = main_panel(s, &look, &mut layer);
    // When the sidebar is hidden, the native titlebar controls also share this row.
    let inset = if sidebar_state.is_open() {
        198.0
    } else {
        288.0
    };
    let tabs_width = (panel_width - inset).max(96.0);
    let toolbar = toolbar(s, &look, &mut layer, tabs_width);
    let mut split = SplitView::new(main)
        .sidebar(&sidebar_state, |s: &mut App| s.sidebar_control(), side)
        .toolbar(toolbar)
        .titlebar_inset(cx.titlebar_inset())
        .frame_inset(8.0)
        .toolbar_in_panel()
        .sidebar_padding(10.0, 10.0)
        .sidebar_toggle(SidebarToggle::new().in_header())
        .reduced_motion(cx.is_reduced_motion());
    if s.peek.is_some() {
        split = split.inspector(
            &inspector,
            |s: &mut App| &mut s.peek_pane,
            peek_pane(s, &look, &mut layer),
        );
    } else if can_comment {
        split = split.inspector(
            &inspector,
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
        crate::login::dialog(s, &look, &mut layer);
    }
    if let Some(clear) = s.disconnect_prompt {
        let remove = nu::Switch::new(clear)
            .label("Remove downloaded pages and images")
            .trailing()
            .on_toggle(move |s: &mut App| s.disconnect_prompt = Some(!clear))
            .build(&look.t)
            .key("clear-downloads");
        let cancel = nu::Button::new("Cancel")
            .variant(nu::ButtonVariant::Outline)
            .on_press(|s: &mut App| s.disconnect_prompt = None)
            .build(&look.t)
            .key("disconnect-cancel");
        let confirm = nu::Button::new("Disconnect")
            .icon(&icons::UNLINK)
            .variant(nu::ButtonVariant::Destructive)
            .on_press_tx(|s: &mut App, tx: &mut Tx| s.disconnect(tx.clock()))
            .build(&look.t)
            .key("disconnect-confirm");
        nu::Dialog::new("disconnect")
            .open(true)
            .width(460.0)
            .title(format!("Disconnect {}?", s.workspace_name()))
            .description("This removes the saved token from this computer. Unsubmitted drafts are kept locally.")
            .body(remove)
            .on_close(|s: &mut App| s.disconnect_prompt = None)
            .action(cancel)
            .action(confirm)
            .build(&look.t, &mut layer);
    }
    crate::notifications::draw(s, &look, &mut layer);
    crate::saves::dialog(s, &look, &mut layer);
    let mut root = el().key("window").w_full().h_full().child(shell);
    if alpha < 1.0 && cfg!(target_os = "macos") {
        root = root.system_material(SystemMaterial::Sidebar);
    }
    crate::ui::window(s.icon_style, root, layer)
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
                .detail(crate::SEARCH.label())
                .on_select(|s: &mut App, tx: &mut Tx| s.open_palette(tx))
                .build(k)
                .key("nav-search"),
        );
    if s.is_local() && !s.items.is_empty() {
        sb = sb
            .header(
                SidebarRow::new("New page")
                    .icon(&icons::FILE_PLUS)
                    .on_select(App::new_local_page)
                    .build(k)
                    .key("local-new-page"),
            )
            .header(
                SidebarRow::new("New database")
                    .icon(&icons::DATABASE)
                    .on_select(App::new_local_database)
                    .build(k)
                    .key("local-new-database"),
            );
    }
    match &s.sync {
        Sync::Loading if s.items.is_empty() => {
            sb = sb.child(
                col()
                    .key("nav-loading")
                    .w_full()
                    .px(10.0)
                    .pt(6.0)
                    .child(nu::Shimmer::new("Loading…").build(&look.t)),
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
                        col()
                            .w_full()
                            .gap(8.0)
                            .child(
                                nu::Button::new("Try again")
                                    .icon(&icons::REFRESH)
                                    .variant(nu::ButtonVariant::Outline)
                                    .on_press(|s: &mut App| s.reload())
                                    .build(&look.t)
                                    .key("nav-retry"),
                            )
                            .children(s.token_source.is_some().then(|| {
                                nu::Button::new("Use another token")
                                    .icon(&icons::LINK)
                                    .variant(nu::ButtonVariant::Ghost)
                                    .on_press_tx(|s: &mut App, tx: &mut Tx| s.open_connect(tx))
                                    .build(&look.t)
                                    .key("nav-reconnect")
                            })),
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
                tree_rows(s, look, &mut rows);
                sb = sb.section(SidebarSection::new("Pages").key("pages").rows(rows));
            } else {
                let mut rows = Vec::new();
                tree_rows(s, look, &mut rows);
                for r in rows {
                    sb = sb.child(r);
                }
            }
        }
    }
    let mut footer = col().key("nav-footer").w_full().gap(6.0);
    if s.needs_reconnect() && !s.items.is_empty() {
        footer = footer
            .child(
                text("Connection expired. Saved pages are read-only.")
                    .font(k.ty.ui)
                    .color(look.text())
                    .wrap()
                    .px(10.0),
            )
            .child(
                nu::Button::new("Reconnect")
                    .icon(&icons::LINK)
                    .variant(nu::ButtonVariant::Outline)
                    .on_press_tx(App::open_connect)
                    .build(&look.t)
                    .key("nav-reconnect"),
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
        .trailing(
            row().size(24.0, 24.0).center().child(
                icon(&icons::CHEVRON_UP_DOWN, 14.0)
                    .color(look.muted())
                    .a11y_hidden(),
            ),
        )
        .height(36.0)
        .on_select(move |s: &mut App, _: &mut Tx| {
            s.menu = if open { None } else { Some(MenuAt::Account) }
        })
        .build(k)
        .key("user");
    let menu = nu::DropdownMenu::new("user-menu")
        .label("Account")
        .trigger(trigger)
        .open(open)
        .placement(Placement::TopStart)
        .width(292.0 + 100.0 * (look.scale - 1.0).clamp(0.0, 0.5))
        .on_close(|s: &mut App| s.menu = None)
        .item(
            nu::DropdownMenuItem::new("menu-settings", "Settings")
                .icon(&icons::SETTINGS)
                .shortcut(crate::SETTINGS.label())
                .on_select(|s: &mut App| s.open_settings()),
        )
        .item(
            nu::DropdownMenuItem::new("menu-translucent", "Translucent window")
                .icon(&icons::LAYERS)
                .checkbox(s.translucent)
                .on_select(|s: &mut App| s.toggle_translucent()),
        )
        .item(
            nu::DropdownMenuItem::new("menu-reload", "Reload")
                .icon(&icons::REFRESH)
                .shortcut(crate::RELOAD.label())
                .on_select(|s: &mut App| s.reload()),
        )
        .separator()
        .item(
            nu::DropdownMenuItem::new(
                "menu-update",
                match &s.update {
                    Update::Checking => "Checking for updates…".to_owned(),
                    Update::Installing(v) => format!("Updating to {v}…"),
                    Update::Available(r) => format!("Install update {}", r.version),
                    Update::Ready(v) => format!("Restart to use {v}"),
                    Update::Failed(_) => "Check for updates again".to_owned(),
                    _ => format!("Check for updates ({})", crate::updater::VERSION),
                },
            )
            .icon(if matches!(s.update, Update::Ready(_)) {
                &icons::REFRESH
            } else {
                &icons::DOWNLOAD
            })
            .disabled(matches!(s.update, Update::Checking | Update::Installing(_)))
            .on_select_tx(|s: &mut App, tx: &mut Tx| match s.update {
                Update::Available(_) => s.install_update(),
                Update::Ready(_) => s.restart(tx),
                _ => s.check_for_updates(tx.clock()),
            }),
        )
        .item(
            nu::DropdownMenuItem::new("menu-auto-update", "Install updates automatically")
                .icon(&icons::SETTINGS_SYNC)
                .checkbox(s.auto_update)
                .on_select(|s: &mut App| s.toggle_auto_update()),
        )
        .items((!s.is_local()).then(|| {
            nu::DropdownMenuItem::new("menu-notion", "Open Notion")
                .icon(&icons::EXTERNAL_LINK)
                .on_select_tx(|s: &mut App, tx: &mut Tx| s.follow_link("https://www.notion.so", tx))
        }));
    let menu = crate::ui::dropdown(menu, look, layer).w_full();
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
    let mut menu = nu::DropdownMenu::new("nav-menu")
        .label("Page")
        .on_close(|s: &mut App| s.menu = None)
        .width(242.0 + 72.0 * (look.scale - 1.0).clamp(0.0, 0.5));
    if let Some(id) = target.clone() {
        let kind = s.kind_of(&id);
        let (a, b, c, d) = (id.clone(), id.clone(), id.clone(), id.clone());
        menu = menu
            .item(
                nu::DropdownMenuItem::new(
                    "nav-new",
                    if kind == Kind::Database {
                        "New row"
                    } else {
                        "New page inside"
                    },
                )
                .icon(if kind == Kind::Database {
                    &icons::ROW_ADD
                } else {
                    &icons::FILE_PLUS
                })
                .disabled(s.read_only(&id))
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
            .item(
                nu::DropdownMenuItem::new("nav-rename", "Rename")
                    .icon(&icons::EDIT)
                    .on_select_tx(move |s: &mut App, tx: &mut Tx| {
                        s.navigate(&b, true);
                        s.menu = None;
                        s.start_title_edit(tx);
                    }),
            )
            .item({
                let f = id.clone();
                nu::DropdownMenuItem::new(
                    "nav-favorite",
                    if s.is_favorite(&id) {
                        "Remove from Favorites"
                    } else {
                        "Add to Favorites"
                    },
                )
                .icon(if s.is_favorite(&id) {
                    &icons::STAR_OFF
                } else {
                    &icons::STAR
                })
                .on_select(move |s: &mut App| s.toggle_favorite(&f))
            })
            .items((kind == Kind::Page).then(|| {
                let m = id.clone();
                nu::DropdownMenuItem::new("nav-move", "Move to…")
                    .icon(&icons::ARROW_MOVE)
                    .on_select_tx(move |s: &mut App, tx: &mut Tx| s.open_move(&m, tx))
            }))
            .item(
                nu::DropdownMenuItem::new("nav-copy", "Copy link")
                    .icon(&icons::LINK)
                    .on_select_tx(move |s: &mut App, tx: &mut Tx| s.copy_link(&c, tx)),
            )
            .separator()
            .item(
                nu::DropdownMenuItem::new("nav-trash", "Move to trash")
                    .icon(&icons::TRASH)
                    .destructive()
                    .on_select(move |s: &mut App| s.ask_trash(&d)),
            );
    }
    if let (Some(_), Some(at)) = (target, at) {
        crate::ui::context(&look.t, menu, at, layer);
    }
    body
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
        .trailing(
            row().size(24.0, 24.0).center().child(
                icon(
                    if open {
                        &icons::CHEVRON_UP
                    } else {
                        &icons::CHEVRON_DOWN
                    },
                    14.0,
                )
                .color(look.muted())
                .a11y_hidden(),
            ),
        )
        .on_select(move |s: &mut App, _: &mut Tx| {
            s.menu = if open { None } else { Some(MenuAt::Workspace) }
        })
        .build(k)
        .key("workspace");
    let mut menu = nu::DropdownMenu::new("workspace-menu")
        .label("Workspaces")
        .trigger(trigger)
        .open(open)
        .placement(Placement::BottomStart)
        .width(240.0)
        .on_close(|s: &mut App| s.menu = None);
    if open {
        for (id, ws) in &s.workspaces {
            let target = id.clone();
            menu = menu.item(
                nu::DropdownMenuItem::new(format!("ws-{id}"), ws.clone())
                    .icon(&icons::APPS)
                    .checkbox(s.workspace.as_deref() == Some(id.as_str()))
                    .on_select_tx(move |s: &mut App, tx: &mut Tx| {
                        s.switch_workspace(&target, tx.clock())
                    }),
            );
        }
        menu = menu
            .item(
                nu::DropdownMenuItem::new("ws-local", "Local workspace")
                    .icon(&icons::DATABASE)
                    .checkbox(s.is_local())
                    .on_select(|s: &mut App| s.open_local()),
            )
            .separator();
        if s.is_local() {
            menu = menu.item(
                nu::DropdownMenuItem::new("ws-close-local", "Close local workspace")
                    .icon(&icons::X)
                    .on_select_tx(|s: &mut App, tx: &mut Tx| s.close_local(tx.clock())),
            );
        }
        menu = menu.item(
            nu::DropdownMenuItem::new(
                "ws-add",
                if s.is_local() {
                    "Connect Notion…"
                } else {
                    "Add a workspace…"
                },
            )
            .icon(&icons::PLUS)
            .on_select_tx(|s: &mut App, tx: &mut Tx| s.open_connect(tx)),
        );
        if s.token_source == Some(crate::TokenSource::Vault) {
            menu = menu.item(
                nu::DropdownMenuItem::new("menu-disconnect", format!("Disconnect {name}"))
                    .icon(&icons::UNLINK)
                    .destructive()
                    .on_select(|s: &mut App| {
                        s.menu = None;
                        s.disconnect_prompt = Some(false);
                    }),
            );
        }
    }
    crate::ui::dropdown(menu, look, layer).w_full()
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

fn tree_rows(s: &App, look: &Look, out: &mut Vec<El>) {
    // Index once. Walking the visible tree iteratively lets deeply nested pages
    // stay reachable without growing the call stack or pushing their labels away.
    use std::collections::{HashMap, HashSet};
    let k = &look.k;
    let known: HashSet<_> = s.items.iter().map(|i| i.id.as_str()).collect();
    let mut children: HashMap<Option<&str>, Vec<&crate::Item>> = HashMap::new();
    for item in &s.items {
        let parent = match &item.parent {
            Parent::Database(db) if known.contains(db.as_str()) => continue,
            Parent::Page(id) if known.contains(id.as_str()) => Some(id.as_str()),
            _ => None,
        };
        children.entry(parent).or_default().push(item);
    }
    let mut stack = Vec::new();
    let mut visited = HashSet::new();
    fn push<'a>(
        children: &mut HashMap<Option<&'a str>, Vec<&'a crate::Item>>,
        parent: Option<&'a str>,
        depth: u8,
        stack: &mut Vec<(&'a crate::Item, u8)>,
    ) {
        if let Some(mut rows) = children.remove(&parent) {
            rows.sort_by(|a, b| {
                rune_kit::natural_cmp(
                    &b.title_or_untitled().to_lowercase(),
                    &a.title_or_untitled().to_lowercase(),
                )
            });
            stack.extend(rows.into_iter().map(|r| (r, depth)));
        }
    }
    push(&mut children, None, 0, &mut stack);
    while let Some((item, depth)) = stack.pop() {
        if !visited.insert(&item.id) {
            continue;
        }
        let id = item.id.clone();
        let open = s.expanded.contains(&id);
        let kids = children.contains_key(&Some(item.id.as_str()));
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
                nu::Button::icon_only(
                    if open {
                        &icons::CHEVRON_DOWN
                    } else {
                        &icons::CHEVRON_RIGHT
                    },
                    if open { "Collapse" } else { "Expand" },
                )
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
        if kids && open {
            push(
                &mut children,
                Some(item.id.as_str()),
                (depth + 1).min(6),
                &mut stack,
            );
        }
    }
}

fn toolbar(s: &App, look: &Look, layer: &mut Vec<El>, tabs_width: f32) -> Toolbar {
    let nav = row()
        .key("history")
        .gap(2.0)
        .child(tip(
            "Back",
            &crate::BACK.label(),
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
            &crate::FORWARD.label(),
            nu::Button::icon_only(&icons::CHEVRON_RIGHT, "Forward")
                .variant(nu::ButtonVariant::GhostMuted)
                .disabled(s.forward.is_empty())
                .on_press(|s: &mut App| s.go_forward())
                .build(&look.t)
                .key("forward"),
            look,
            layer,
        ));
    let busy = s.load == Load::Loading || (s.sync == Sync::Loading && !s.items.is_empty());
    let show_spinner = busy && tabs_width >= 132.0;
    let tabs = tab_strip(
        s,
        look,
        tabs_width - if show_spinner { 34.0 } else { 0.0 },
        layer,
    );
    let mut trailing = row().key("toolbar-actions").gap(4.0).center_y();
    if show_spinner {
        trailing = trailing.child(
            row()
                .key("busy")
                .px(8.0)
                .child(nu::AgentSpinner::new().size(14.0).build(&look.t)),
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
            &crate::COMMENTS.label(),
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
    let menu = nu::DropdownMenu::new("page-menu")
        .label("Page")
        .trigger(more)
        .open(open)
        .placement(Placement::BottomEnd)
        .width(246.0 + 80.0 * (look.scale - 1.0).clamp(0.0, 0.5))
        .on_close(|s: &mut App| s.menu = None)
        .item(
            nu::DropdownMenuItem::new(
                "page-new",
                if kind == Kind::Database {
                    "New row"
                } else {
                    "New page inside"
                },
            )
            .icon(if kind == Kind::Database {
                &icons::ROW_ADD
            } else {
                &icons::FILE_PLUS
            })
            .disabled(s.locked())
            .shortcut(crate::NEW_PAGE.label())
            .on_select_tx(|s: &mut App, tx: &mut Tx| s.new_page(tx)),
        )
        .item(
            nu::DropdownMenuItem::new("page-rename", "Rename")
                .icon(&icons::EDIT)
                .disabled(s.locked())
                .on_select_tx(|s: &mut App, tx: &mut Tx| s.start_title_edit(tx)),
        )
        .items((kind == Kind::Page).then(|| {
            let id = cur.clone();
            nu::DropdownMenuItem::new("page-move", "Move to…")
                .disabled(s.locked())
                .icon(&icons::ARROW_MOVE)
                .on_select_tx(move |s: &mut App, tx: &mut Tx| s.open_move(&id, tx))
        }))
        .separator()
        .items((kind == Kind::Page).then(|| {
            nu::DropdownMenuItem::new("page-font-default", "Default font")
                .icon(&icons::FONT)
                .checkbox(s.current_look().font == crate::style::Font::Default)
                .on_select(|s: &mut App| s.restyle(|l| l.font = crate::style::Font::Default))
        }))
        .items((kind == Kind::Page).then(|| {
            nu::DropdownMenuItem::new("page-font-serif", "Serif")
                .icon(&icons::FONT_2)
                .checkbox(s.current_look().font == crate::style::Font::Serif)
                .on_select(|s: &mut App| s.restyle(|l| l.font = crate::style::Font::Serif))
        }))
        .items((kind == Kind::Page).then(|| {
            nu::DropdownMenuItem::new("page-font-mono", "Mono")
                .icon(&icons::TERMINAL)
                .checkbox(s.current_look().font == crate::style::Font::Mono)
                .on_select(|s: &mut App| s.restyle(|l| l.font = crate::style::Font::Mono))
        }))
        .items((kind == Kind::Page).then(|| {
            nu::DropdownMenuItem::new("page-small", "Small text")
                .icon(&icons::FONT_SIZE_DOWN)
                .checkbox(s.current_look().small)
                .on_select(|s: &mut App| s.restyle(|l| l.small = !l.small))
        }))
        .items((kind == Kind::Page).then(|| {
            nu::DropdownMenuItem::new("page-wide", "Full width")
                .icon(&icons::ARROWS_EXPAND_HORIZONTAL)
                .checkbox(s.current_look().wide)
                .on_select(|s: &mut App| s.restyle(|l| l.wide = !l.wide))
        }))
        .items((kind == Kind::Page).then(|| {
            nu::DropdownMenuItem::new("page-lock", "Lock page")
                .icon(if s.current_look().locked {
                    &icons::LOCK_OPEN
                } else {
                    &icons::LOCK
                })
                .checkbox(s.current_look().locked)
                .on_select(|s: &mut App| s.restyle(|l| l.locked = !l.locked))
        }))
        .separator()
        .item({
            let id = cur.clone();
            nu::DropdownMenuItem::new(
                "page-favorite",
                if s.is_favorite(&cur) {
                    "Remove from Favorites"
                } else {
                    "Add to Favorites"
                },
            )
            .icon(if s.is_favorite(&id) {
                &icons::STAR_OFF
            } else {
                &icons::STAR
            })
            .on_select(move |s: &mut App| s.toggle_favorite(&id))
        })
        .items(
            s.current_doc()
                .filter(|d| d.icon != crate::notion::Icon::None && !s.locked())
                .map(|_| {
                    nu::DropdownMenuItem::new("page-remove-icon", "Remove icon")
                        .icon(&icons::EMOJI_SMILE)
                        .on_select(|s: &mut App| s.set_icon(None))
                }),
        )
        .item(
            nu::DropdownMenuItem::new("page-copy", "Copy link")
                .icon(&icons::LINK)
                .on_select_tx(move |s: &mut App, tx: &mut Tx| s.copy_link(&a, tx)),
        )
        .item(
            nu::DropdownMenuItem::new("page-markdown", "Copy as Markdown")
                .icon(&icons::CLIPBOARD_TEXT)
                .on_select_tx(|s: &mut App, tx: &mut Tx| s.copy_markdown(tx)),
        )
        .items((!s.is_local()).then(|| {
            nu::DropdownMenuItem::new("page-open", "Open in Notion")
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
                })
        }))
        .item(
            nu::DropdownMenuItem::new("page-reload", "Reload")
                .icon(&icons::REFRESH)
                .shortcut(crate::RELOAD.label())
                .on_select(move |s: &mut App| {
                    let _ = &c;
                    s.reload();
                }),
        );
    let has_cover = s.docs.get(&cur).is_some_and(|d| d.cover.is_some());
    let menu = if has_cover && !s.locked() {
        menu.item(
            nu::DropdownMenuItem::new("page-cover", "Remove cover")
                .icon(&icons::IMAGE_OFF)
                .on_select(|s: &mut App| s.remove_cover()),
        )
    } else {
        menu
    };
    let menu = menu.separator().item(
        nu::DropdownMenuItem::new("page-trash", "Move to trash")
            .disabled(s.locked())
            .icon(&icons::TRASH)
            .destructive()
            .on_select(move |s: &mut App| {
                let _ = &d;
                s.ask_trash(&e);
            }),
    );
    let words = s
        .current_doc()
        .filter(|_| open && kind == Kind::Page)
        .and_then(|d| match &crate::export::snapshot(s, d).body {
            Body::Page { blocks, .. } => Some(crate::notion::word_count(blocks)),
            Body::Database { .. } => None,
        });
    let menu = match words {
        Some(n) => menu.separator().item(
            nu::DropdownMenuItem::new(
                "page-words",
                format!("Word count: {}", crate::notion::thousands(n)),
            )
            .icon(&icons::ALIGN_LEFT)
            .disabled(true),
        ),
        None => menu,
    };
    trailing = trailing.child(crate::ui::dropdown(menu, look, layer));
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
                .child(
                    icon(&icons::CHEVRON_RIGHT, 14.0)
                        .color(look.faint())
                        .a11y_hidden(),
                );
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
fn tab_strip(s: &App, look: &Look, width: f32, layer: &mut Vec<El>) -> El {
    let k = &look.k;
    let n = s.tabs.list.len();
    let room = width - 36.0;
    let tab_w = (room / n as f32 - 2.0).clamp(72.0, 200.0).min(room - 2.0);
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
            .children(
                (tab_w >= 90.0 && glyph != PageIcon::None)
                    .then(|| page_icon(&glyph, kind, 16.0, look)),
            )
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
    let strip = if n as f32 * (tab_w + 2.0) > room {
        row()
            .gap(2.0)
            .center_y()
            .child(col().w(room).child(strip).scroll_x())
    } else {
        strip
    };
    strip.child(tip(
        "New tab",
        &crate::NEW_TAB.label(),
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
    nu::Tooltip::new(
        format!("tip-{}", label.to_lowercase().replace(' ', "-")),
        label,
    )
    .side(nu::TooltipSide::Bottom)
    .kbd(keys)
    .describe_trigger(false)
    .trigger(trigger.description(keys.to_owned()))
    .build(&look.t, layer)
}

fn main_panel(s: &App, look: &Look, layer: &mut Vec<El>) -> El {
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
        (None, _, Sync::Ready) if s.is_local() => {
            let page = nu::Button::new("New page")
                .icon(&icons::FILE_PLUS)
                .on_press_tx(App::new_local_page)
                .build(&look.t)
                .key("local-new-page");
            let db = nu::Button::new("New database")
                .icon(&icons::DATABASE)
                .variant(nu::ButtonVariant::Outline)
                .on_press_tx(App::new_local_database)
                .build(&look.t)
                .key("local-new-database");
            let actions = if look.panel_width < 480. && look.scale > 1.2 {
                col()
            } else {
                row()
            };
            let caption = if s.local.as_ref().is_some_and(|l| l.cloud.enabled()) {
                "Sync is on for this workspace."
            } else {
                "Saved here unless you turn on sync."
            };
            col().key("local-empty").w_full().h_full().center().child(
                col()
                    .w((look.panel_width - 60.).clamp(210., 404.))
                    .gap(12.)
                    .items_center()
                    .child(
                        text("Your local workspace")
                            .font(look.style(23., 30., 600.))
                            .color(look.text())
                            .wrap(),
                    )
                    .child(
                        text(caption)
                            .font(look.style(14., 21., 400.))
                            .color(look.muted())
                            .wrap(),
                    )
                    .child(actions.pt(6.).gap(8.).child(page).child(db)),
            )
        }
        (None, _, Sync::Ready) if s.current.is_none() => {
            let reload = nu::Button::new("Reload")
                .icon(&icons::REFRESH)
                .on_press(App::reload)
                .build(&look.t)
                .key("empty-reload");
            let title = text("No shared pages yet")
                .font(look.style(23.0, 30.0, 550.0))
                .color(look.text())
                .wrap();
            let help = text("In Notion, open a page and choose ••• → Connections. Add your integration, then reload here.")
                .font(look.body())
                .wrap()
                .color(look.muted());
            reading_column(
                col()
                    .key("no-shared-pages")
                    .gap(12.0)
                    .child(title)
                    .child(help)
                    .child(row().child(reload)),
            )
        }
        (None, _, _) => reading_column(
            col()
                .key("doc-loading")
                .gap(22.0)
                .pt(4.0)
                .child(
                    nu::Shimmer::new("Opening…")
                        .font(look.t.ty.lg)
                        .build(&look.t),
                )
                .child(el()),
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
                .h((20.0 * look.scale + 12.0).max(34.0))
                .px(
                    if doc.is_some_and(|d| matches!(d.body, Body::Database { .. })) {
                        (look.panel_width - crate::database::content_width(look)) / 2.0
                    } else {
                        (look.panel_width - look.reading_width(s.current_look().wide)) / 2.0
                    },
                )
                .center_y()
                .shrink_by(0.0)
                .child(crumbs(s, look)),
        );
    }
    panel.child(col().w_full().grow(1.0).min_h(0.0).child(body))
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
                        .icon(&icons::REFRESH)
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
        None | Some(Comments::Loading) => {
            list = list.child(nu::Shimmer::new("Loading comments…").build(&look.t))
        }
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
    let field = nu::Textarea::new(&s.comment_draft)
        .rows(1, 6)
        .min_height(40.0)
        .return_submits(true)
        .placeholder("Add a comment…")
        .label("Add a comment")
        .on_edit(|s: &mut App| &mut s.comment_draft)
        .on_submit(|s: &mut App, tx: &mut Tx| s.send_comment(tx.clock()))
        .build(&look.t)
        .key("comment-draft");
    let send = nu::Button::icon_only(&icons::SEND, "Send comment")
        .disabled(s.comment_draft.text.trim().is_empty() || s.workspace_read_only())
        .on_press_tx(|s: &mut App, tx: &mut Tx| s.send_comment(tx.clock()))
        .build(&look.t)
        .key("comment-send");
    let composer = row()
        .key("comment-composer")
        .w_full()
        .gap(8.0)
        .center_y()
        .px(16.0)
        .py(12.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], look.line())
        .child(col().grow(1.0).min_w(0.0).child(field))
        .child(send);
    col()
        .key("comments")
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(
            row()
                .w_full()
                .key("comments-header")
                .h((20.0 * look.scale + 24.0).max(48.0))
                .px(16.0)
                .gap(8.0)
                .center_y()
                .child(
                    text("Comments")
                        .font(k.ty.ui_medium)
                        .color(look.text())
                        .min_w(0.0)
                        .shrink()
                        .truncate(),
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
                        .gap(4.0)
                        .child(
                            icon(&icons::ARROW_LEFT, 14.0)
                                .color(look.icon())
                                .a11y_hidden(),
                        )
                        .child(text("Page").font(k.ty.small).color(look.muted()))
                        .on_press(|s: &mut App| s.page_comments())
                }))
                .child(
                    nu::Button::icon_only(&icons::X, "Close comments")
                        .variant(nu::ButtonVariant::GhostMuted)
                        .size(nu::ButtonSize::Sm)
                        .on_press(App::toggle_comments)
                        .build(&look.t)
                        .key("comments-close"),
                ),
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
                            .key("comment-quote-text")
                            .grow(1.0)
                            .min_w(0.0)
                            .wrap()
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
    let actions = if c.mine && !s.workspace_read_only() && (hovered || open) {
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
        let mut menu = nu::DropdownMenu::new(format!("comment-menu-{}", c.id))
            .label("Comment")
            .trigger(button)
            .open(open)
            .placement(Placement::BottomEnd)
            .width(160.0)
            .on_close(|s: &mut App| s.menu = None);
        if open {
            menu = menu
                .item(
                    nu::DropdownMenuItem::new("comment-edit", "Edit")
                        .icon(&icons::EDIT)
                        .on_select(move |s: &mut App| s.edit_comment(&eid)),
                )
                .item(
                    nu::DropdownMenuItem::new("comment-delete", "Delete")
                        .icon(&icons::TRASH)
                        .destructive()
                        .on_select(move |s: &mut App| s.delete_comment(&did)),
                );
        }
        menu.build(&look.t, layer)
    } else {
        el().h(24.0)
    };
    let editing = s.comment_edit.as_ref().filter(|(id, _)| *id == c.id);
    let content = match editing {
        Some((_, edit)) => nu::Textarea::new(edit)
            .rows(1, 8)
            .min_height(40.0)
            .return_submits(true)
            .label("Edit comment")
            .on_edit(App::comment_edit_field)
            .on_submit(|s: &mut App, _: &mut Tx| s.save_comment_edit())
            .on_key(|s: &mut App, ev: &rune::KeyEvent, _: &mut Tx| {
                if ev.key != rune::Key::Escape {
                    return false;
                }
                s.comment_edit = None;
                true
            })
            .build(&look.t)
            .key("comment-editor"),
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
        let state = if let Some(error) = &s.peek_error {
            col()
                .w_full()
                .gap(10.0)
                .child(
                    text(error.clone())
                        .font(look.body())
                        .color(look.text())
                        .wrap(),
                )
                .child(
                    row().child(
                        nu::Button::new("Retry")
                            .icon(&icons::REFRESH)
                            .variant(nu::ButtonVariant::Outline)
                            .on_press(move |s: &mut App| s.open_peek(&id))
                            .build(&look.t)
                            .key("peek-retry"),
                    ),
                )
        } else {
            nu::Shimmer::new("Loading…").build(&look.t)
        };
        return col()
            .key("peek")
            .w_full()
            .h_full()
            .child(bar)
            .child(body.child(state));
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
                    .min_h((24.0 * look.scale).max(34.0))
                    .gap(12.0)
                    .center_y()
                    .child(crate::blocks::property_label(name, 112.0, true, look))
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

fn trash_dialog(s: &App, look: &Look, layer: &mut Vec<El>) {
    let Some(id) = &s.confirm_trash else { return };
    let title = s
        .item(id)
        .map_or("this page", |i| i.title_or_untitled())
        .to_owned();
    let kids = s.has_children(id);
    let body = if s.is_local() {
        let which = if kids { "and its subpages " } else { "" };
        format!(
            "Remove “{title}” {which}from this workspace? You can undo this briefly after removal."
        )
    } else if kids {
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
        .action(
            nu::Button::new("Cancel")
                .variant(nu::ButtonVariant::Ghost)
                .on_press(|s: &mut App| s.confirm_trash = None)
                .build(&look.t)
                .key("trash-cancel"),
        )
        .action(
            nu::Button::new("Move to trash")
                .icon(&icons::TRASH)
                .variant(nu::ButtonVariant::Destructive)
                .on_press_tx(|s: &mut App, tx: &mut Tx| s.trash(tx.clock()))
                .build(&look.t)
                .key("trash-confirm"),
        )
        .build(&look.t, layer);
}

fn delete_property_dialog(s: &App, look: &Look, layer: &mut Vec<El>) {
    let Some(target) = &s.confirm_prop else {
        return;
    };
    let name = &target.column.name;
    nu::Dialog::new("delete-property")
        .title("Delete property?")
        .description(format!(
            "“{name}” and its value in every row are deleted from the database."
        ))
        .open(true)
        .width(420.0)
        .on_close(|s: &mut App| s.confirm_prop = None)
        .action(
            nu::Button::new("Cancel")
                .variant(nu::ButtonVariant::Ghost)
                .on_press(|s: &mut App| s.confirm_prop = None)
                .build(&look.t)
                .key("prop-delete-cancel"),
        )
        .action(
            nu::Button::new("Delete property")
                .icon(&icons::TRASH)
                .variant(nu::ButtonVariant::Destructive)
                .on_press(|s: &mut App| s.delete_column())
                .build(&look.t)
                .key("prop-delete-confirm"),
        )
        .build(&look.t, layer);
}

fn palette(s: &App, look: &Look, layer: &mut Vec<El>) {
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
        .on_input_change(|_: &mut App, tx: &mut Tx| tx.scroll_to_y("palette-scroll", 0.0))
        .on_submit(|s: &mut App, _: &mut Tx| s.palette_open_cursor())
        .on_escape(|s: &mut App, _: &mut Tx| s.palette = None);
    let bar = row()
        .key("palette-bar")
        .w_full()
        .h(54.0 + 14.0 * (look.scale - 1.0).max(0.0))
        .px(18.0)
        .gap(10.0)
        .center_y()
        .border_sides([0.0, 0.0, 1.0, 0.0], look.line())
        .child(
            icon(
                if p.moving.is_some() {
                    &icons::ARROW_MOVE
                } else {
                    &icons::SEARCH
                },
                20.0,
            )
            .color(look.text())
            .a11y_hidden(),
        )
        .child(field);
    let heading = if p.moving.is_some() {
        "Destinations"
    } else if p.query.text.trim().is_empty() {
        "Recent"
    } else {
        "Pages"
    };
    let mut list = col().key("palette-results").w_full().padding(8.0);
    if results.is_empty() {
        list = list.child(
            row().h(48.0).px(10.0).center_y().child(
                text("No pages match")
                    .font(look.style(13.0, 18.0, 400.0))
                    .color(look.muted()),
            ),
        );
    } else {
        list = list.child(
            text(heading)
                .key("palette-heading")
                .font(look.style(12.0, 16.0, 550.0))
                .color(look.muted())
                .px(10.0)
                .pt(3.0)
                .pb(5.0),
        );
    }
    let show_icons = results.iter().any(|i| i.icon != PageIcon::None);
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
        let r = look
            .t
            .corner(row(), 10.0)
            .key(format!("palette-{}", item.id))
            .w_full()
            .h(36.0_f32.max(26.0 * look.scale))
            .px(10.0)
            .gap(10.0)
            .center_y()
            .hover_fill(look.t.c.shell)
            .cursor(Cursor::Pointer)
            .role("option")
            .label(item.title_or_untitled().to_owned())
            .focus_selected(i == p.cursor())
            .fill(if i == p.cursor() {
                look.selected()
            } else {
                Color::TRANSPARENT
            })
            .children(show_icons.then(|| {
                row().key("lead").size(20.0, 20.0).center().children(
                    (item.icon != PageIcon::None)
                        .then(|| page_icon(&item.icon, item.kind, 18.0, look)),
                )
            }))
            .child(
                text(item.title_or_untitled().to_owned())
                    .font(look.style(14.0, 20.0, 450.0))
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
                    .max_w(260.0),
            )
            .on_press(
                move |s: &mut App| match s.palette.take().and_then(|p| p.moving) {
                    Some(page) => s.move_page(&page, &id),
                    None => s.navigate(&id, true),
                },
            );
        list = list.child(r);
    }
    let foot = row()
        .key("palette-foot")
        .w_full()
        .h(40.0_f32.max(30.0 * look.scale))
        .px(18.0)
        .gap(16.0)
        .center_y()
        .border_sides([1.0, 0.0, 0.0, 0.0], look.line())
        .children(
            [
                ("↑↓", "to move"),
                (
                    if cfg!(target_os = "macos") {
                        "Return"
                    } else {
                        "Enter"
                    },
                    if p.moving.is_some() {
                        "to move here"
                    } else {
                        "to open"
                    },
                ),
                ("Esc", "to close"),
            ]
            .map(|(keys, what)| {
                row()
                    .gap(6.0)
                    .center_y()
                    .child(nu::Kbd::new(keys).build(&look.t))
                    .child(
                        text(what)
                            .font(look.style(12.0, 16.0, 400.0))
                            .color(look.faint()),
                    )
            }),
        );
    let body = col()
        .w(576.0)
        .max_h(look.window_height - 64.0)
        .child(bar)
        .child(
            col()
                .key("palette-scroll")
                .w_full()
                .min_h(0.0)
                .shrink()
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
                .child(list),
        )
        .child(foot);
    crate::ui::panel(
        "palette",
        if p.moving.is_some() {
            "Move to"
        } else {
            "Search pages"
        },
        body,
        look,
        |s| s.palette = None,
        layer,
    );
}

/// The block context menu's entries, with "Turn into" as a submenu.
pub fn block_menu_items(s: &App, block: &str) -> Vec<nu::DropdownMenuItem> {
    let turnable = s
        .current_doc()
        .and_then(|d| match &d.body {
            Body::Page { blocks, .. } => crate::notion::find_block(blocks, block).map(|b| {
                !b.has_children()
                    && (b.kind.api_name().is_some()
                        || matches!(b.kind, crate::notion::BlockKind::Code { .. }))
            }),
            Body::Database { .. } => None,
        })
        .unwrap_or(false);
    let mut items = Vec::new();
    if turnable && !s.locked() {
        let entries: Vec<nu::DropdownMenuItem> = TURN_INTO
            .iter()
            .map(|(label, kind)| {
                let (id, kind) = (block.to_owned(), *kind);
                let glyph = crate::editing::SLASH
                    .iter()
                    .find(|item| item.kind == kind)
                    .map_or(&icons::TYPE, |item| item.icon);
                nu::DropdownMenuItem::new(format!("into-{kind}"), *label)
                    .icon(glyph)
                    .on_select_tx(move |s: &mut App, tx: &mut Tx| {
                        s.turn_into(&id, kind, tx.clock());
                    })
            })
            .collect();
        items.push(
            nu::DropdownMenuItem::new("block-turn", "Turn into")
                .icon(&icons::ARROW_LEFT_RIGHT)
                .submenu(entries),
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
    if copyable && !s.locked() {
        let id = block.to_owned();
        items.push(
            nu::DropdownMenuItem::new("block-duplicate", "Duplicate")
                .icon(&icons::COPY)
                .on_select(move |s: &mut App| s.duplicate_block(&id)),
        );
    }
    let id = block.to_owned();
    items.push(
        nu::DropdownMenuItem::new("block-comment", "Comment")
            .icon(&icons::COMMENT)
            .on_select_tx(move |s: &mut App, tx: &mut Tx| s.comment_on_block(&id, tx)),
    );
    let id = block.to_owned();
    items.push(
        nu::DropdownMenuItem::new("block-link", "Copy link to block")
            .icon(&icons::LINK)
            .on_select_tx(move |s: &mut App, tx: &mut Tx| s.copy_block_link(&id, tx)),
    );
    if s.locked() {
        return items;
    }
    let id = block.to_owned();
    items.push(
        nu::DropdownMenuItem::new("block-delete", "Delete")
            .icon(&icons::TRASH)
            .destructive()
            .on_select(move |s: &mut App| s.delete_block(&id)),
    );
    items
}
