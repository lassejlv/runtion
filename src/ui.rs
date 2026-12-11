//! Notra UI's popup anatomy for the pickers Notra has no component for: a select's choices with
//! a search, a filter's editor, a column's menu with its name to change. They open from a
//! trigger like Notra's dropdown menu, on its card, with its rows.

use notra_ui::{Placement, Theme, black, shadow};
use rune::{El, Icon, col, el, icon, row, spacer, text};

const ROW_HEIGHT: f32 = 30.0;
const ROW_RADIUS: f32 = 10.0;
const CARD_RADIUS: f32 = 14.0;

/// Notra's popup card around `content`.
pub fn card(t: &Theme, content: El) -> El {
    let c = &t.c;
    let e = t
        .corner(
            content.fill(c.panel).border(1.0, c.panel_border),
            CARD_RADIUS,
        )
        .box_shadow(shadow(0.0, 0.0, 2.0, c.shell))
        .box_shadow(shadow(0.0, 0.0, 3.0, c.shell_border));
    if t.dark {
        e.box_shadow(shadow(2.0, 4.0, 0.0, black(0.3)))
            .box_shadow(shadow(16.0, 32.0, -8.0, black(0.6)))
    } else {
        e.box_shadow(shadow(1.0, 2.0, 0.0, black(0.05)))
            .box_shadow(shadow(12.0, 32.0, -8.0, black(0.16)))
    }
}

/// The column a card's rows sit in.
pub fn list() -> El {
    col().w_full().items_stretch().padding(6.0).gap(2.0)
}

/// A row that can be chosen: its icon or mark, its label, and a check when it's the one.
pub fn item(
    t: &Theme,
    key: impl Into<String>,
    label: impl Into<String>,
    lead: Option<El>,
    on: Option<bool>,
) -> El {
    let label = label.into();
    let mut e = t
        .corner(
            row()
                .key(key.into())
                .w_full()
                .h(ROW_HEIGHT)
                .pl(10.0)
                .pr(10.0)
                .gap(8.0)
                .center_y(),
            ROW_RADIUS,
        )
        .hover_group()
        .cursor(rune::Cursor::Pointer)
        .role("menuitem")
        .label(label.clone())
        .focus_highlight(t.c.shell)
        .no_focus_ring();
    if let Some(l) = lead {
        e = e.child(row().w(16.0).center().child(l));
    }
    e = e
        .child(
            text(label)
                .font(t.ty.sm)
                .color(t.c.popover_foreground)
                .truncate(),
        )
        .child(spacer());
    if let Some(on) = on {
        e = e.checked(on).child(
            icon(&crate::icons::CHECK, 16.0)
                .color(t.c.foreground)
                .opacity(if on { 1.0 } else { 0.0 }),
        );
    }
    e
}

/// A row that destroys something: its icon and label in the destructive colour.
pub fn danger_item(t: &Theme, key: impl Into<String>, label: &str, g: &'static Icon) -> El {
    t.corner(
        row()
            .key(key.into())
            .w_full()
            .h(ROW_HEIGHT)
            .pl(10.0)
            .pr(10.0)
            .gap(8.0)
            .center_y(),
        ROW_RADIUS,
    )
    .cursor(rune::Cursor::Pointer)
    .role("menuitem")
    .label(label.to_owned())
    .focus_highlight(t.c.destructive.alpha(0.1))
    .no_focus_ring()
    .child(icon(g, 16.0).color(t.c.destructive))
    .child(text(label.to_owned()).font(t.ty.sm).color(t.c.destructive))
}

/// A row's 16-point icon, muted.
pub fn glyph(t: &Theme, g: &'static Icon) -> El {
    icon(g, 16.0)
        .color(t.c.muted_foreground)
        .group_color(t.c.foreground)
}

/// A hairline between groups of rows.
pub fn separator(t: &Theme) -> El {
    el().h(1.0).mx(6.0).my(3.0).fill(t.c.row_border)
}

/// Notra's dropdown menu opened at a window point, as a right-click opens a context menu.
pub fn context(
    t: &Theme,
    menu: notra_ui::DropdownMenu,
    at: rune::PointerPress,
    layer: &mut Vec<El>,
) {
    let anchor = menu
        .trigger(el().size(1.0, 1.0))
        .open(true)
        .build(t, layer)
        .pin(Some(at.x), Some(at.y), None, None);
    layer.push(anchor);
}

/// A card that opens from a trigger while `open`: under it unless placed otherwise. A press
/// outside or Escape calls the close handler.
pub struct Pop {
    key: String,
    open: bool,
    placement: Placement,
}

impl Pop {
    pub fn new(key: impl Into<String>, open: bool) -> Pop {
        Pop {
            key: key.into(),
            open,
            placement: Placement::BottomStart,
        }
    }

    pub fn placement(mut self, placement: Placement) -> Pop {
        self.placement = placement;
        self
    }

    /// The trigger, with the card holding `content` in the layer while it's open.
    pub fn build<S: 'static>(
        self,
        t: &Theme,
        trigger: El,
        content: El,
        close: impl Fn(&mut S) + 'static,
        layer: &mut Vec<El>,
    ) -> El {
        rune_headless::Popover::new(self.key)
            .open(self.open)
            .placement(self.placement)
            .gap(6.0)
            .trigger(trigger)
            .content(card(t, content))
            .on_close(close)
            .build(layer)
    }
}
