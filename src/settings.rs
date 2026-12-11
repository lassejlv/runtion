//! Settings, in one window over the app: the theme and translucency, how new pages look, what
//! opens at launch, updates, and the workspaces connected here. Each one is kept as it changes.

use notra_ui as nu;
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
    let theme = nu::SegmentedControl::new("set-theme")
        .label("Theme")
        .option("system", "System")
        .option("light", "Light")
        .option("dark", "Dark")
        .selected(match s.theme {
            Theme::System => "system",
            Theme::Light => "light",
            Theme::Dark => "dark",
        })
        .on_select(|s: &mut App, id: &str| {
            s.set_theme(match id {
                "light" => Theme::Light,
                "dark" => Theme::Dark,
                _ => Theme::System,
            })
        })
        .build(&look.t);
    let switch = |key: &'static str, on: bool, f: fn(&mut App)| {
        nu::Switch::new(on).on_toggle(f).build(&look.t).key(key)
    };
    let translucent = switch("set-translucent", s.translucent, App::toggle_translucent);
    let font = nu::SegmentedControl::new("set-font")
        .label("Font")
        .option("default", "Default")
        .option("serif", "Serif")
        .option("mono", "Mono")
        .selected(match s.default_look.font {
            Font::Default => "default",
            Font::Serif => "serif",
            Font::Mono => "mono",
        })
        .on_select(|s: &mut App, id: &str| {
            s.set_default_look(|l| {
                l.font = match id {
                    "serif" => Font::Serif,
                    "mono" => Font::Mono,
                    _ => Font::Default,
                }
            })
        })
        .build(&look.t);
    let small = switch("set-small", s.default_look.small, |s| {
        s.set_default_look(|l| l.small = !l.small)
    });
    let wide = switch("set-wide", s.default_look.wide, |s| {
        s.set_default_look(|l| l.wide = !l.wide)
    });
    let startup = nu::SegmentedControl::new("set-startup")
        .label("Open on launch")
        .option("last", "Where I left off")
        .option("home", "Home")
        .selected(if s.startup == Startup::Home { "home" } else { "last" })
        .on_select(|s: &mut App, id: &str| {
            s.set_startup(if id == "home" {
                Startup::Home
            } else {
                Startup::LastPage
            })
        })
        .build(&look.t);
    let auto = switch("set-auto-update", s.auto_update, App::toggle_auto_update);
    let check = nu::Button::new("Check now")
        .variant(nu::ButtonVariant::Outline)
        .on_press_tx(|s: &mut App, tx: &mut Tx| s.check_for_updates(tx.clock()))
        .build(&look.t)
        .key("set-check");
    let workspace = s.workspace_name();
    let connect = nu::Button::new(if s.sync == Sync::Demo {
        "Connect Notion…"
    } else {
        "Connect another…"
    })
        .variant(nu::ButtonVariant::Outline)
        .on_press_tx(|s: &mut App, tx: &mut Tx| {
        s.settings_open = false;
        s.open_connect(tx);
    })
        .build(&look.t)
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
    nu::Dialog::new("settings")
        .title("Settings")
        .open(true)
        .width(560.0)
        .scroll_body(true)
        .on_close(|s: &mut App| s.settings_open = false)
        .body(body)
        .action(
            nu::Button::new("Done")
                .on_press(|s: &mut App| s.settings_open = false)
                .build(&look.t)
                .key("settings-done"),
        )
        .build(&look.t, layer);
}
