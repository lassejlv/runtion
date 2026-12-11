//! Settings, in one window over the app: the theme and translucency, how new pages look, what
//! opens at launch, updates, and the workspaces connected here. Each one is kept as it changes.

use rune::{El, Tx, col, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Dialog, SegmentedControl, Switch};
use serde::{Deserialize, Serialize};

use crate::style::{Font, PageLook};
use crate::view::Look;
use crate::{App, Sync};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

/// What opens when Runtion starts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Startup {
    /// The tabs and page left open last time.
    #[default]
    LastPage,
    /// The workspace's first page, in one tab.
    Home,
}

impl App {
    pub fn open_settings(&mut self) {
        self.menu = None;
        self.settings_open = true;
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
        let _ = self.prefs.set("theme", &theme);
    }

    /// Changes how pages without a look of their own appear.
    pub fn set_default_look(&mut self, f: impl FnOnce(&mut PageLook)) {
        f(&mut self.default_look);
        self.default_look.locked = false;
        let _ = self.prefs.set("default_look", &self.default_look);
    }

    pub fn set_startup(&mut self, startup: Startup) {
        self.startup = startup;
        let _ = self.prefs.set("startup", &startup);
    }

    /// Whether the window draws dark: the system's choice unless a theme is picked.
    pub fn is_dark(&self, system: bool) -> bool {
        match self.theme {
            Theme::System => system,
            Theme::Light => false,
            Theme::Dark => true,
        }
    }
}

/// One setting: its name and what it does on the left, its control on the right.
fn setting(name: &str, about: &str, control: El, look: &Look) -> El {
    row()
        .w_full()
        .py(7.0)
        .gap(16.0)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(name.to_owned())
                        .font(look.style(14.0, 20.0, 500.0))
                        .color(look.text()),
                )
                .children((!about.is_empty()).then(|| {
                    text(about.to_owned())
                        .font(look.style(13.0, 18.0, 400.0))
                        .color(look.muted())
                        .wrap()
                })),
        )
        .child(row().shrink_by(0.0).child(control))
}

fn section(title: &str, rows: Vec<El>, look: &Look) -> El {
    col()
        .w_full()
        .pt(8.0)
        .child(
            text(title.to_owned())
                .font(look.style(12.0, 16.0, 600.0))
                .color(look.faint())
                .pb(4.0),
        )
        .children(rows)
}

pub fn settings_dialog(s: &App, look: &Look, layer: &mut Vec<El>) {
    if !s.settings_open {
        return;
    }
    let k = &look.k;
    let theme = SegmentedControl::new(
        &["System", "Light", "Dark"],
        Some(match s.theme {
            Theme::System => 0,
            Theme::Light => 1,
            Theme::Dark => 2,
        }),
    )
    .label("Theme")
    .on_pick(|s: &mut App, i: usize, _: &mut Tx| {
        s.set_theme([Theme::System, Theme::Light, Theme::Dark][i.min(2)])
    })
    .build(k)
    .key("set-theme");
    let translucent = Switch::new(s.translucent)
        .label("Translucent window")
        .hide_label()
        .flat()
        .on_toggle(|s: &mut App| s.toggle_translucent())
        .build(k)
        .key("set-translucent");
    let font = SegmentedControl::new(
        &["Default", "Serif", "Mono"],
        Some(match s.default_look.font {
            Font::Default => 0,
            Font::Serif => 1,
            Font::Mono => 2,
        }),
    )
    .label("Font")
    .on_pick(|s: &mut App, i: usize, _: &mut Tx| {
        s.set_default_look(|l| l.font = [Font::Default, Font::Serif, Font::Mono][i.min(2)])
    })
    .build(k)
    .key("set-font");
    let small = Switch::new(s.default_look.small)
        .label("Small text")
        .hide_label()
        .flat()
        .on_toggle(|s: &mut App| s.set_default_look(|l| l.small = !l.small))
        .build(k)
        .key("set-small");
    let wide = Switch::new(s.default_look.wide)
        .label("Full width")
        .hide_label()
        .flat()
        .on_toggle(|s: &mut App| s.set_default_look(|l| l.wide = !l.wide))
        .build(k)
        .key("set-wide");
    let startup = SegmentedControl::new(
        &["Where I left off", "Home"],
        Some(usize::from(s.startup == Startup::Home)),
    )
    .label("Open on launch")
    .on_pick(|s: &mut App, i: usize, _: &mut Tx| {
        s.set_startup(if i == 1 {
            Startup::Home
        } else {
            Startup::LastPage
        })
    })
    .build(k)
    .key("set-startup");
    let auto = Switch::new(s.auto_update)
        .label("Install updates automatically")
        .hide_label()
        .flat()
        .on_toggle(|s: &mut App| s.toggle_auto_update())
        .build(k)
        .key("set-auto-update");
    let check = Button::new("Check now")
        .variant(ButtonVariant::Outline)
        .on_press(|s: &mut App, tx: &mut Tx| s.check_for_updates(tx.clock()))
        .build(k)
        .key("set-check");
    let workspace = s.workspace_name();
    let connect = Button::new(if s.sync == Sync::Demo {
        "Connect Notion…"
    } else {
        "Connect another…"
    })
    .variant(ButtonVariant::Outline)
    .on_press(|s: &mut App, tx: &mut Tx| {
        s.settings_open = false;
        s.open_connect(tx);
    })
    .build(k)
    .key("set-connect");
    let body = col()
        .key("settings")
        .w_full()
        .px(20.0)
        .pb(12.0)
        .gap(4.0)
        .child(section(
            "Appearance",
            vec![
                setting(
                    "Theme",
                    "Follow the system, or always light or dark.",
                    theme,
                    look,
                ),
                setting(
                    "Translucent window",
                    "The desktop shows blurred through the window, where the system draws it.",
                    translucent,
                    look,
                ),
            ],
            look,
        ))
        .child(section(
            "Pages",
            vec![
                setting("Font", "For pages that don't have their own.", font, look),
                setting("Small text", "", small, look),
                setting("Full width", "", wide, look),
            ],
            look,
        ))
        .child(section(
            "Startup",
            vec![setting(
                "Open on launch",
                "The tabs you left open, or the workspace's first page.",
                startup,
                look,
            )],
            look,
        ))
        .child(section(
            "Updates",
            vec![setting(
                "Install updates automatically",
                &format!("Runtion {}", crate::updater::VERSION),
                row().gap(12.0).center_y().child(check).child(auto),
                look,
            )],
            look,
        ))
        .child(section(
            "Workspace",
            vec![setting(
                &workspace,
                "Switch workspaces from the top of the sidebar.",
                connect,
                look,
            )],
            look,
        ));
    let footer = row().w_full().child(spacer()).child(
        Button::new("Done")
            .variant(ButtonVariant::Contrast)
            .on_press(|s: &mut App| s.settings_open = false)
            .build(k)
            .key("settings-done"),
    );
    Dialog::new("settings-dialog", "Settings")
        .open(true)
        .width(560.0)
        .fit()
        .body_padded(false)
        .on_close(|s: &mut App| s.settings_open = false)
        .child(
            col()
                .key("settings-scroll")
                .w_full()
                .max_h(460.0)
                .child(body)
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                }),
        )
        .footer(footer)
        .build(k, layer);
}
