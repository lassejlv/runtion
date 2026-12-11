//! Behaviour through the real view: presses and keys go in, state and the drawn tree come out.

use super::*;
use rune::{Env, Key, Mods, Runtime};

const SIZE: (f32, f32) = (1180.0, 760.0);

fn runtime() -> Runtime<App> {
    let mut rt = app(AppSpec {
        init: App::demo,
        setup: None,
        ..spec()
    })
    .headless_runtime(SIZE, Env::new(true, 2.0));
    rt.frame(0.0);
    settle(&mut rt);
    rt
}

fn settle(rt: &mut Runtime<App>) {
    for _ in 0..40 {
        rt.frame(1.0 / 60.0);
    }
}

fn tap(rt: &mut Runtime<App>, key: &str) {
    let (x, y) = rt
        .find(key)
        .unwrap_or_else(|| panic!("no element keyed {key:?}"));
    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(x, y);
    settle(rt);
}

fn press(rt: &mut Runtime<App>, key: Key, cmd: bool) {
    rt.key(KeyEvent {
        key,
        mods: Mods {
            cmd,
            ctrl: cmd && !cfg!(target_os = "macos"),
            ..Mods::default()
        },
    });
    settle(rt);
}

fn editing(rt: &Runtime<App>) -> Option<&str> {
    rt.state.editing.as_ref().map(|e| e.block.as_str())
}

fn home_blocks(rt: &Runtime<App>) -> &[notion::Block] {
    let doc = rt.state.docs.get("home").expect("home is open");
    let notion::Body::Page { blocks, .. } = &doc.body else {
        panic!("home is a page")
    };
    blocks
}

fn home_block<'a>(rt: &'a Runtime<App>, id: &str) -> &'a notion::Block {
    notion::find_block(home_blocks(rt), id).unwrap_or_else(|| panic!("{id} is on the page"))
}

/// Every block id on the home page, top to bottom, nested ones included.
fn home_order(rt: &Runtime<App>) -> Vec<String> {
    fn walk(bs: &[notion::Block], out: &mut Vec<String>) {
        for b in bs {
            out.push(b.id.clone());
            walk(&b.children, out);
        }
    }
    let mut out = Vec::new();
    walk(home_blocks(rt), &mut out);
    out
}

fn home_top(rt: &Runtime<App>) -> Vec<String> {
    home_blocks(rt).iter().map(|b| b.id.clone()).collect()
}

fn home_text(rt: &Runtime<App>, block: &str) -> notion::Text {
    home_block(rt, block)
        .kind
        .text()
        .cloned()
        .unwrap_or_else(|| panic!("{block} has text"))
}

fn todo_checked(rt: &Runtime<App>, block: &str) -> bool {
    let doc = rt.state.docs.get("home").expect("home is open");
    let notion::Body::Page { blocks, .. } = &doc.body else {
        panic!("home is a page")
    };
    blocks
        .iter()
        .find(|b| b.id == block)
        .is_some_and(|b| matches!(b.kind, BlockKind::Todo { checked: true, .. }))
}

#[test]
fn the_sidebar_opens_pages_and_back_returns() {
    let mut rt = runtime();
    tap(&mut rt, "nav-reading");
    assert_eq!(rt.state.current.as_deref(), Some("reading"));
    assert!(
        rt.find("doc-reading").is_some(),
        "the reading list is drawn"
    );
    tap(&mut rt, "back");
    assert_eq!(rt.state.current.as_deref(), Some("home"));
    press(&mut rt, Key::Command(']'), true);
    assert_eq!(rt.state.current.as_deref(), Some("reading"));
}

#[test]
fn the_disclosure_shows_and_hides_subpages() {
    let mut rt = runtime();
    assert!(rt.find("nav-trip-packing").is_none());
    tap(&mut rt, "nav-trip/disclosure");
    assert!(
        rt.find("nav-trip-packing").is_some(),
        "the subpage row appears"
    );
    assert_eq!(
        rt.state.current.as_deref(),
        Some("home"),
        "expanding doesn't open the page"
    );
}

#[test]
fn a_checkbox_ticks_its_own_todo() {
    let mut rt = runtime();
    assert!(!todo_checked(&rt, "h-t2"));
    tap(&mut rt, "b-h-t2/check");
    assert!(todo_checked(&rt, "h-t2"));
    assert!(!todo_checked(&rt, "h-t3"));
}

#[test]
fn plain_text_edits_in_place_and_return_opens_the_next_item() {
    let mut rt = runtime();
    tap(&mut rt, "b-h-t3/text");
    assert_eq!(editing(&rt), Some("h-t3"));
    press(&mut rt, Key::End, false);
    rt.paste(" today");
    settle(&mut rt);
    press(&mut rt, Key::Enter, false);
    assert_eq!(
        home_text(&rt, "h-t3").to_plain(),
        "Reply to the thread about the Linux build today"
    );
    let order = home_order(&rt);
    let i = order.iter().position(|id| id == "h-t3").expect("h-t3");
    let next = order[i + 1].clone();
    assert_eq!(
        editing(&rt),
        Some(next.as_str()),
        "the new line takes the caret"
    );
    assert!(
        matches!(
            home_block(&rt, &next).kind,
            BlockKind::Todo { checked: false, .. }
        ),
        "a to-do list continues as to-dos"
    );
}

#[test]
fn return_splits_a_block_at_the_caret() {
    let mut rt = runtime();
    tap(&mut rt, "b-h-b1/text");
    press(&mut rt, Key::End, false);
    for _ in 0.." and code".len() {
        press(&mut rt, Key::Left, false);
    }
    press(&mut rt, Key::Enter, false);
    assert_eq!(
        home_text(&rt, "h-b1").to_plain(),
        "Read pages, databases, toggles, callouts, tables"
    );
    let next = editing(&rt)
        .expect("the second half is being edited")
        .to_owned();
    let b = home_block(&rt, &next);
    assert!(matches!(b.kind, BlockKind::Bulleted(_)));
    assert_eq!(
        b.kind.text().map(notion::Text::to_plain).as_deref(),
        Some(" and code")
    );
    let e = rt.state.editing.as_ref().expect("editing");
    assert_eq!(e.edit.focus, 0, "the caret starts the new block");
}

#[test]
fn return_on_an_empty_list_item_turns_it_into_text() {
    let mut rt = runtime();
    tap(&mut rt, "b-h-t3/text");
    press(&mut rt, Key::End, false);
    press(&mut rt, Key::Enter, false);
    let new = editing(&rt).expect("a new to-do").to_owned();
    press(&mut rt, Key::Enter, false);
    let now = editing(&rt).expect("still editing").to_owned();
    assert_ne!(now, new, "the empty to-do was written again as text");
    assert!(matches!(
        home_block(&rt, &now).kind,
        BlockKind::Paragraph(_)
    ));
}

#[test]
fn backspace_at_the_start_turns_into_text_then_joins_the_block_above() {
    let mut rt = runtime();
    tap(&mut rt, "b-h-t3/text");
    press(&mut rt, Key::Home, false);
    press(&mut rt, Key::Backspace, false);
    let text_block = editing(&rt).expect("editing").to_owned();
    assert!(matches!(
        home_block(&rt, &text_block).kind,
        BlockKind::Paragraph(_)
    ));
    press(&mut rt, Key::Backspace, false);
    assert_eq!(editing(&rt), Some("h-t2"));
    assert_eq!(
        home_text(&rt, "h-t2").to_plain(),
        "Write the release notesReply to the thread about the Linux build"
    );
    assert!(!home_order(&rt).contains(&text_block));
    let e = rt.state.editing.as_ref().expect("editing");
    assert_eq!(e.edit.focus, "Write the release notes".len());
}

#[test]
fn arrows_cross_from_block_to_block() {
    let mut rt = runtime();
    tap(&mut rt, "b-h-t2/text");
    press(&mut rt, Key::Down, false);
    assert_eq!(editing(&rt), Some("h-t3"));
    press(&mut rt, Key::Up, false);
    assert_eq!(editing(&rt), Some("h-t2"));
    press(&mut rt, Key::Home, false);
    press(&mut rt, Key::Left, false);
    assert_eq!(editing(&rt), Some("h-t1"));
    let e = rt.state.editing.as_ref().expect("editing");
    assert_eq!(e.edit.focus, e.edit.text.len(), "Left lands at the end");
}

#[test]
fn up_stays_inside_a_wrapped_paragraph_until_its_first_line() {
    let mut rt = runtime();
    tap(&mut rt, "b-h-p1/text");
    press(&mut rt, Key::End, false);
    press(&mut rt, Key::Up, false);
    assert_eq!(
        editing(&rt),
        Some("h-p1"),
        "the paragraph wraps onto two lines"
    );
    press(&mut rt, Key::Up, false);
    assert_eq!(editing(&rt), Some("h-h1"));
}

#[test]
fn tab_nests_a_block_and_shift_tab_takes_it_out() {
    let mut rt = runtime();
    tap(&mut rt, "b-h-t3/text");
    press(&mut rt, Key::Tab, false);
    let moved = editing(&rt).expect("still editing").to_owned();
    assert!(
        home_block(&rt, "h-t2")
            .children
            .iter()
            .any(|b| b.id == moved),
        "the to-do moved inside the one above"
    );
    assert_eq!(
        home_text(&rt, &moved).to_plain(),
        "Reply to the thread about the Linux build"
    );
    rt.key(KeyEvent {
        key: Key::Tab,
        mods: Mods {
            shift: true,
            ..Mods::default()
        },
    });
    settle(&mut rt);
    let back = editing(&rt).expect("still editing").to_owned();
    let order: Vec<String> = home_top(&rt);
    let i = order.iter().position(|id| id == "h-t2").expect("h-t2");
    assert_eq!(order[i + 1], back, "it's back right below its old parent");
    assert!(home_block(&rt, "h-t2").children.is_empty());
}

#[test]
fn up_from_the_new_line_goes_into_the_last_block() {
    let mut rt = runtime();
    tap(&mut rt, "nav-recipes");
    tap(&mut rt, "draft");
    rt.paste("Carbonara");
    settle(&mut rt);
    press(&mut rt, Key::Enter, false);
    tap(&mut rt, "draft");
    press(&mut rt, Key::Up, false);
    let doc = rt.state.docs.get("recipes").expect("recipes is open");
    let notion::Body::Page { blocks, .. } = &doc.body else {
        panic!("recipes is a page")
    };
    let last = blocks
        .iter()
        .rev()
        .find(|b| crate::editing::editable(b))
        .map(|b| b.id.clone());
    assert!(last.is_some());
    assert_eq!(editing(&rt).map(str::to_owned), last);
    press(&mut rt, Key::Down, false);
    assert!(rt.state.editing.is_none());
    assert!(
        rt.state.draft.focused,
        "and Down comes back to the new line"
    );
}

fn type_text(rt: &mut Runtime<App>, s: &str) {
    for c in s.chars() {
        rt.key(KeyEvent {
            key: Key::Text(c.to_string()),
            mods: Mods::default(),
        });
        rt.frame(1.0 / 60.0);
    }
    settle(rt);
}

/// A new empty text line below h-b1, being edited.
fn empty_line(rt: &mut Runtime<App>) -> String {
    tap(rt, "b-h-b1/text");
    press(rt, Key::End, false);
    press(rt, Key::Enter, false);
    press(rt, Key::Backspace, false);
    editing(rt).expect("a new line").to_owned()
}

#[test]
fn slash_turns_an_empty_line_into_the_block_picked() {
    let mut rt = runtime();
    let line = empty_line(&mut rt);
    assert!(matches!(
        home_block(&rt, &line).kind,
        BlockKind::Paragraph(_)
    ));
    type_text(&mut rt, "/h2");
    assert!(
        rt.find("slash-menu-content").is_some(),
        "the menu opens under the caret"
    );
    let (items, active) = rt.state.slash_menu().expect("open");
    assert_eq!(items[active].kind, "heading_2");
    press(&mut rt, Key::Enter, false);
    let now = editing(&rt).expect("still editing").to_owned();
    let b = home_block(&rt, &now);
    assert!(
        matches!(b.kind, BlockKind::Heading { level: 2, .. }),
        "{:?}",
        b.kind
    );
    assert!(
        b.kind.text().is_some_and(notion::Text::is_empty),
        "the /h2 is gone"
    );
    assert!(rt.state.slash_menu().is_none());
}

#[test]
fn slash_arrows_pick_and_escape_closes() {
    let mut rt = runtime();
    empty_line(&mut rt);
    type_text(&mut rt, "/");
    press(&mut rt, Key::Down, false);
    let (items, active) = rt.state.slash_menu().expect("open");
    assert_eq!(items[active].kind, "heading_1");
    press(&mut rt, Key::Escape, false);
    assert!(rt.state.slash_menu().is_none());
    assert!(rt.state.editing.is_some(), "Escape only closes the menu");
    assert_eq!(
        rt.state.editing.as_ref().map(|e| e.edit.text.as_str()),
        Some("/")
    );
}

#[test]
fn a_click_in_the_slash_menu_picks_the_row() {
    let mut rt = runtime();
    empty_line(&mut rt);
    type_text(&mut rt, "/quo");
    tap(&mut rt, "slash-quote");
    let now = editing(&rt).expect("still editing").to_owned();
    assert!(matches!(home_block(&rt, &now).kind, BlockKind::Quote(_)));
}

#[test]
fn slash_divider_goes_below_a_line_with_text() {
    let mut rt = runtime();
    tap(&mut rt, "b-h-b1/text");
    press(&mut rt, Key::End, false);
    type_text(&mut rt, " /divider");
    press(&mut rt, Key::Enter, false);
    assert_eq!(
        home_text(&rt, "h-b1").to_plain(),
        "Read pages, databases, toggles, callouts, tables and code"
    );
    let order = home_order(&rt);
    let i = order.iter().position(|id| id == "h-b1").expect("h-b1");
    assert!(matches!(
        home_block(&rt, &order[i + 1]).kind,
        BlockKind::Divider
    ));
    assert_eq!(
        editing(&rt),
        Some(order[i + 2].as_str()),
        "a new line below the divider"
    );
}

fn select_all_of(rt: &mut Runtime<App>, block: &str) {
    tap(rt, &format!("b-{block}/text"));
    press(rt, Key::Command('a'), true);
}

#[test]
fn the_selection_toolbar_formats_and_keeps_the_selection() {
    let mut rt = runtime();
    select_all_of(&mut rt, "h-t3");
    assert!(
        rt.find("format-bar").is_some(),
        "the toolbar shows over a selection"
    );
    tap(&mut rt, "fmt-italic");
    assert_eq!(
        editing(&rt),
        Some("h-t3"),
        "pressing the toolbar keeps the block open"
    );
    assert!(rt.state.selecting(), "and the selection");
    tap(&mut rt, "fmt-color");
    tap(&mut rt, "color-red");
    press(&mut rt, Key::Escape, false);
    let t = home_text(&rt, "h-t3");
    assert!(
        t.0.iter()
            .all(|r| r.italic && r.color == Some(notion::Tint::Red)),
        "{t:?}"
    );
}

#[test]
fn notion_formatting_keys_strike_code_and_link() {
    let mut rt = runtime();
    select_all_of(&mut rt, "h-t3");
    rt.key(KeyEvent {
        key: Key::Command('s'),
        mods: Mods {
            cmd: true,
            ctrl: !cfg!(target_os = "macos"),
            shift: true,
            ..Mods::default()
        },
    });
    settle(&mut rt);
    press(&mut rt, Key::Command('e'), true);
    press(&mut rt, Key::Command('k'), true);
    assert!(rt.state.link_draft.is_some(), "the link box opens");
    assert!(rt.state.palette.is_none(), "not search");
    rt.paste("example.com");
    settle(&mut rt);
    press(&mut rt, Key::Enter, false);
    assert!(rt.state.link_draft.is_none());
    assert_eq!(editing(&rt), Some("h-t3"), "back in the text");
    press(&mut rt, Key::Escape, false);
    let t = home_text(&rt, "h-t3");
    assert!(
        t.0.iter()
            .all(|r| r.strike && r.code && r.href.as_deref() == Some("https://example.com")),
        "{t:?}"
    );
}

#[test]
fn ctrl_k_without_a_selection_still_searches() {
    let mut rt = runtime();
    tap(&mut rt, "b-h-t3/text");
    press(&mut rt, Key::Command('k'), true);
    assert!(rt.state.palette.is_some());
}

fn hover(rt: &mut Runtime<App>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no {key}"));
    rt.pointer_move(x, y);
    settle(rt);
}

#[test]
fn plus_in_the_gutter_adds_a_line_with_the_slash_menu() {
    let mut rt = runtime();
    hover(&mut rt, "b-h-t2");
    tap(&mut rt, "add");
    let made = editing(&rt).expect("a new line").to_owned();
    let order = home_top(&rt);
    let i = order.iter().position(|id| id == "h-t2").expect("h-t2");
    assert_eq!(order[i + 1], made);
    assert!(rt.state.slash_menu().is_some(), "the / menu is open");
}

#[test]
fn a_click_on_the_handle_opens_the_menu_and_duplicate_copies() {
    let mut rt = runtime();
    hover(&mut rt, "b-h-t2");
    tap(&mut rt, "handle");
    assert_eq!(rt.state.menu, Some(MenuAt::Handle("h-t2".into())));
    tap(&mut rt, "handle-menu-h-t2-item-block-duplicate");
    let order = home_top(&rt);
    let i = order.iter().position(|id| id == "h-t2").expect("h-t2");
    assert_eq!(
        home_text(&rt, &order[i + 1]).to_plain(),
        "Write the release notes"
    );
}

#[test]
fn dragging_the_handle_moves_the_block() {
    let mut rt = runtime();
    hover(&mut rt, "b-h-t3");
    let (hx, hy) = rt.find("handle").expect("the handle shows");
    let r = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("text") && e.path.contains("b-h-t1"))
        .map(|e| e.rect)
        .expect("h-t1");
    let (tx, ty) = (r[0] + 40.0, r[1] + 3.0);
    rt.pointer_down(hx, hy);
    rt.frame(1.0 / 60.0);
    for k in 1..=10 {
        let f = k as f32 / 10.0;
        rt.pointer_move(hx + (tx - hx) * f, hy + (ty - hy) * f);
        rt.frame(1.0 / 60.0);
    }
    settle(&mut rt);
    assert!(
        rt.state
            .drag
            .as_ref()
            .is_some_and(|d| d.over == Some(("h-t1".into(), true))),
        "{:?}",
        rt.state.drag
    );
    assert!(rt.find("drop-line").is_some());
    rt.pointer_up(tx, ty);
    settle(&mut rt);
    let order = home_top(&rt);
    let i = order.iter().position(|id| id == "h-t1").expect("h-t1");
    assert_eq!(
        home_text(&rt, &order[i - 1]).to_plain(),
        "Reply to the thread about the Linux build",
        "the to-do now sits above h-t1"
    );
    assert!(!order.contains(&"h-t3".to_owned()));
}

fn undo_key(rt: &mut Runtime<App>, redo: bool) {
    rt.key(KeyEvent {
        key: Key::Command('z'),
        mods: Mods {
            cmd: true,
            ctrl: !cfg!(target_os = "macos"),
            shift: redo,
            ..Mods::default()
        },
    });
    settle(rt);
}

#[test]
fn undo_puts_text_back_and_redo_writes_it_again() {
    let mut rt = runtime();
    tap(&mut rt, "b-h-t3/text");
    press(&mut rt, Key::End, false);
    rt.paste(" today");
    settle(&mut rt);
    press(&mut rt, Key::Escape, false);
    let edited = "Reply to the thread about the Linux build today";
    assert_eq!(home_text(&rt, "h-t3").to_plain(), edited);
    undo_key(&mut rt, false);
    assert_eq!(
        home_text(&rt, "h-t3").to_plain(),
        "Reply to the thread about the Linux build"
    );
    undo_key(&mut rt, true);
    assert_eq!(home_text(&rt, "h-t3").to_plain(), edited);
}

#[test]
fn undo_joins_a_split_block_back() {
    let mut rt = runtime();
    let before = home_top(&rt);
    tap(&mut rt, "b-h-b1/text");
    press(&mut rt, Key::End, false);
    for _ in 0.." and code".len() {
        press(&mut rt, Key::Left, false);
    }
    press(&mut rt, Key::Enter, false);
    assert_ne!(home_top(&rt), before);
    undo_key(&mut rt, false);
    assert_eq!(home_top(&rt), before, "the new block is gone");
    assert_eq!(
        home_text(&rt, "h-b1").to_plain(),
        "Read pages, databases, toggles, callouts, tables and code"
    );
}

/// What each top-level block on the home page shows, top to bottom.
fn home_texts(rt: &Runtime<App>) -> Vec<String> {
    home_blocks(rt)
        .iter()
        .map(|b| match b.kind.text() {
            Some(t) => t.to_plain(),
            None => format!("{:?}", b.kind).chars().take(12).collect(),
        })
        .collect()
}

#[test]
fn undo_brings_back_a_deleted_or_moved_block_in_its_place() {
    let mut rt = runtime();
    let before = home_texts(&rt);
    rt.update(|s, _| s.delete_block("h-t2"));
    settle(&mut rt);
    assert!(!home_top(&rt).contains(&"h-t2".to_owned()));
    undo_key(&mut rt, false);
    assert_eq!(home_texts(&rt), before, "written again where it was");
    let back = home_top(&rt)[4].clone();
    assert!(matches!(
        home_block(&rt, &back).kind,
        BlockKind::Todo { checked: false, .. }
    ));

    tap(&mut rt, "b-h-t3/text");
    press(&mut rt, Key::Tab, false);
    assert_ne!(home_texts(&rt), before);
    undo_key(&mut rt, false);
    assert_eq!(home_texts(&rt), before);
    assert!(home_block(&rt, &back).children.is_empty());
}

#[test]
fn undo_unticks_a_todo() {
    let mut rt = runtime();
    tap(&mut rt, "b-h-t2/check");
    assert!(todo_checked(&rt, "h-t2"));
    undo_key(&mut rt, false);
    assert!(!todo_checked(&rt, "h-t2"));
}

#[test]
fn pasting_markdown_into_an_empty_line_makes_blocks() {
    let mut rt = runtime();
    let line = empty_line(&mut rt);
    rt.paste("# Plan\n- **Ship** it\n\n[] Book the venue");
    settle(&mut rt);
    assert!(!home_order(&rt).contains(&line), "the empty line gives way");
    let order = home_top(&rt);
    let i = order.iter().position(|id| id == "h-b1").expect("h-b1");
    let made: Vec<&notion::Block> = order[i + 1..i + 4]
        .iter()
        .map(|id| home_block(&rt, id))
        .collect();
    assert!(matches!(made[0].kind, BlockKind::Heading { level: 1, .. }));
    assert!(
        matches!(&made[1].kind, BlockKind::Bulleted(t) if t.0[0].bold && t.to_plain() == "Ship it")
    );
    assert!(
        matches!(&made[2].kind, BlockKind::Todo { text, .. } if text.to_plain() == "Book the venue")
    );
    assert_eq!(
        editing(&rt),
        Some(made[2].id.as_str()),
        "the caret ends after the paste"
    );
}

#[test]
fn pasting_lines_mid_text_splits_around_them() {
    let mut rt = runtime();
    tap(&mut rt, "b-h-t3/text");
    press(&mut rt, Key::Home, false);
    for _ in 0.."Reply to ".len() {
        press(&mut rt, Key::Right, false);
    }
    rt.paste("you and\nthen ");
    settle(&mut rt);
    assert_eq!(home_text(&rt, "h-t3").to_plain(), "Reply to you and");
    let order = home_top(&rt);
    let i = order.iter().position(|id| id == "h-t3").expect("h-t3");
    assert_eq!(
        home_text(&rt, &order[i + 1]).to_plain(),
        "thenthe thread about the Linux build"
    );
}

#[test]
fn pasting_lines_on_the_new_line_adds_each() {
    let mut rt = runtime();
    tap(&mut rt, "nav-recipes");
    tap(&mut rt, "draft");
    rt.paste("Salt the water\nCook the pasta");
    settle(&mut rt);
    let doc = rt.state.docs.get("recipes").expect("recipes is open");
    let notion::Body::Page { blocks, .. } = &doc.body else {
        panic!("recipes is a page")
    };
    let texts: Vec<String> = blocks
        .iter()
        .filter_map(|b| b.kind.text().map(notion::Text::to_plain))
        .collect();
    assert!(texts.ends_with(&["Salt the water".to_owned(), "Cook the pasta".to_owned()]));
    assert!(rt.state.draft.text.is_empty());
}

#[test]
fn tabs_keep_their_own_page_and_history() {
    let mut rt = runtime();
    tap(&mut rt, "nav-recipes");
    rt.update(|s, _| s.open_in_new_tab("reading"));
    settle(&mut rt);
    assert_eq!(rt.state.tabs.list.len(), 2);
    assert_eq!(rt.state.current.as_deref(), Some("reading"));
    assert!(rt.state.back.is_empty(), "a new tab starts its own history");
    let first = rt.state.tabs.list[0].id.clone();
    tap(&mut rt, &format!("tab-{first}"));
    assert_eq!(rt.state.current.as_deref(), Some("recipes"));
    assert_eq!(rt.state.back, ["home"], "the first tab kept its history");
    press(&mut rt, Key::Command('w'), true);
    assert_eq!(rt.state.tabs.list.len(), 1);
    assert_eq!(rt.state.current.as_deref(), Some("reading"));
}

#[test]
fn the_tab_bar_plus_starts_a_new_page_in_a_new_tab() {
    let mut rt = runtime();
    tap(&mut rt, "new-tab");
    assert_eq!(rt.state.tabs.list.len(), 2);
    let made = rt.state.current.clone().expect("a page is open");
    assert_ne!(made, "home");
    assert_eq!(
        rt.state.item(&made).map(|i| i.parent.clone()),
        Some(notion::Parent::Page("home".into())),
        "the new page sits in the page that was open"
    );
}

#[test]
fn a_sidebar_row_has_a_menu_on_hover_that_adds_a_favorite() {
    let mut rt = runtime();
    assert!(rt.find("nav-more").is_none());
    hover(&mut rt, "nav-recipes");
    tap(&mut rt, "nav-more");
    assert!(matches!(&rt.state.menu, Some(MenuAt::Nav(id, _)) if id == "recipes"));
    tap(&mut rt, "nav-menu-item-nav-favorite");
    assert_eq!(rt.state.favorites, ["recipes"]);
    assert!(
        rt.find("fav-recipes").is_some(),
        "Favorites shows at the top"
    );
    tap(&mut rt, "fav-recipes");
    assert_eq!(rt.state.current.as_deref(), Some("recipes"));
}

#[test]
fn move_to_puts_a_page_inside_another() {
    let mut rt = runtime();
    hover(&mut rt, "nav-recipes");
    tap(&mut rt, "nav-more");
    tap(&mut rt, "nav-menu-item-nav-move");
    assert!(
        rt.state
            .palette
            .as_ref()
            .is_some_and(|p| p.moving.is_some())
    );
    rt.paste("trip");
    settle(&mut rt);
    let options: Vec<String> = rt
        .state
        .palette_results()
        .iter()
        .map(|i| i.id.clone())
        .collect();
    assert!(!options.contains(&"recipes".to_owned()), "not into itself");
    press(&mut rt, Key::Enter, false);
    assert_eq!(
        rt.state.item("recipes").map(|i| i.parent.clone()),
        Some(notion::Parent::Page("trip".into()))
    );
}

#[test]
fn the_workspace_row_opens_a_switcher_that_adds_one() {
    let mut rt = runtime();
    assert!(
        rt.find("workspace").is_some(),
        "the workspace tile heads the sidebar"
    );
    tap(&mut rt, "workspace");
    assert_eq!(rt.state.menu, Some(MenuAt::Workspace));
    tap(&mut rt, "workspace-menu-item-ws-add");
    assert!(rt.state.connect.is_some(), "adding one opens Connect");
}

#[test]
fn a_locked_page_takes_no_edits() {
    let mut rt = runtime();
    tap(&mut rt, "more");
    tap(&mut rt, "page-menu-item-page-lock");
    assert!(rt.state.locked());
    tap(&mut rt, "b-h-t3/text");
    assert!(rt.state.editing.is_none(), "text stays put");
    assert!(rt.find("draft").is_none(), "no new line");
    tap(&mut rt, "b-h-t2/check");
    assert!(!todo_checked(&rt, "h-t2"), "boxes stay as they are");
}

#[test]
fn full_width_widens_the_page_and_small_text_shrinks_it() {
    let mut rt = runtime();
    let width = |rt: &Runtime<App>| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("doc-home"))
            .map(|e| e.rect[2])
            .expect("the page")
    };
    let before = width(&rt);
    tap(&mut rt, "more");
    tap(&mut rt, "page-menu-item-page-wide");
    assert!(width(&rt) > before + 50.0, "{} vs {before}", width(&rt));
    tap(&mut rt, "more");
    tap(&mut rt, "page-menu-item-page-small");
    assert!(rt.state.current_look().small && rt.state.current_look().wide);
}

#[test]
fn add_cover_picks_one_from_the_gallery() {
    let mut rt = runtime();
    tap(&mut rt, "nav-recipes");
    tap(&mut rt, "add-cover");
    let cover = rt
        .state
        .docs
        .get("recipes")
        .and_then(|d| d.cover.clone())
        .expect("a cover");
    assert!(cover.starts_with("https://www.notion.so/images/page-cover/"));
}

#[test]
fn search_finds_words_on_a_page_and_ctrl_p_opens_it() {
    let mut rt = runtime();
    press(&mut rt, Key::Command('p'), true);
    assert!(
        rt.state.palette.is_some(),
        "Ctrl P opens search, as in Notion"
    );
    rt.paste("renderer alone");
    settle(&mut rt);
    let found: Vec<String> = rt
        .state
        .palette_results()
        .iter()
        .map(|i| i.id.clone())
        .collect();
    assert!(found.contains(&"home".to_owned()), "{found:?}");
    let snippet = rt.state.palette_snippet("home").expect("a snippet");
    assert!(snippet.contains("renderer alone"), "{snippet}");
}

#[test]
fn search_lists_recent_pages_first() {
    let mut rt = runtime();
    tap(&mut rt, "nav-recipes");
    tap(&mut rt, "nav-reading");
    press(&mut rt, Key::Command('k'), true);
    let ids: Vec<String> = rt
        .state
        .palette_results()
        .iter()
        .map(|i| i.id.clone())
        .collect();
    assert_eq!(&ids[..3], ["reading", "recipes", "home"]);
}

#[test]
fn a_databases_saved_views_show_as_tabs() {
    let mut rt = runtime();
    tap(&mut rt, "nav-roadmap");
    assert!(rt.find("view-v-all").is_some(), "the views are tabs");
    assert!(rt.find("db-board").is_none());
    tap(&mut rt, "view-v-board");
    assert_eq!(rt.state.db.view.as_deref(), Some("v-board"));
    assert!(
        rt.find("db-board").is_some(),
        "a board view groups by its property"
    );
    tap(&mut rt, "view-v-list");
    assert!(rt.find("db-col-2").is_some(), "the view's own columns");
    assert!(rt.find("db-col-1").is_none(), "and only those");
}

#[test]
fn calendar_gallery_and_list_views_lay_rows_out() {
    let mut rt = runtime();
    tap(&mut rt, "nav-roadmap");
    tap(&mut rt, "view-v-calendar");
    assert!(rt.find("db-calendar").is_some());
    assert!(
        rt.find("day-18/event-r2").is_some(),
        "a row sits on its date's day"
    );
    tap(&mut rt, "cal-next");
    assert_eq!(rt.state.db.month, Some((2027, 1)));
    assert!(
        rt.find("day-8/event-r4").is_some(),
        "and the next month shows its own"
    );
    tap(&mut rt, "view-v-gallery");
    tap(&mut rt, "tile-r3");
    assert_eq!(rt.state.current.as_deref(), Some("r3"));
    tap(&mut rt, "back");
    tap(&mut rt, "view-v-items");
    assert!(rt.find("db-list/item-r1").is_some());
}

fn roadmap_cell(rt: &Runtime<App>, row: &str, col: usize) -> notion::Cell {
    match rt.state.docs.get("roadmap").map(|d| &d.body) {
        Some(notion::Body::Database { rows, .. }) => rows
            .iter()
            .find(|r| r.id == row)
            .and_then(|r| r.cells.get(col))
            .cloned()
            .expect("the cell"),
        _ => panic!("the roadmap is open"),
    }
}

#[test]
fn table_cells_edit_in_place() {
    let mut rt = runtime();
    tap(&mut rt, "nav-roadmap");
    tap(&mut rt, "row-r4/c2/edit-Owner");
    assert!(
        rt.state
            .prop_edit
            .as_ref()
            .is_some_and(|e| e.page.as_deref() == Some("r4"))
    );
    rt.paste("Maja");
    settle(&mut rt);
    press(&mut rt, Key::Enter, false);
    assert_eq!(roadmap_cell(&rt, "r4", 2).text, "Maja");
    assert_eq!(
        rt.state.current.as_deref(),
        Some("roadmap"),
        "the row didn't open"
    );
    tap(
        &mut rt,
        "row-r4/c1/prop-menu-r4-Status-trigger/choose-Status",
    );
    assert_eq!(
        rt.state.menu,
        Some(MenuAt::Cell("r4".into(), "Status".into()))
    );
    tap(&mut rt, "opt-Done");
    assert_eq!(roadmap_cell(&rt, "r4", 1).text, "Done");
}

#[test]
fn a_row_opens_in_the_side_peek() {
    let mut rt = runtime();
    tap(&mut rt, "nav-roadmap");
    hover(&mut rt, "row-r2");
    tap(&mut rt, "row-r2/c0/peek");
    assert_eq!(rt.state.peek.as_deref(), Some("r2"));
    assert_eq!(
        rt.state.current.as_deref(),
        Some("roadmap"),
        "the database stays open"
    );
    assert!(rt.find("peek-title").is_some());
    assert!(
        rt.find("peek-prop-Status").is_some(),
        "its properties, editable"
    );
    tap(&mut rt, "peek-open");
    assert_eq!(rt.state.current.as_deref(), Some("r2"));
    assert!(rt.state.peek.is_none());
}

#[test]
fn dragging_a_card_to_another_lane_changes_its_status() {
    let mut rt = runtime();
    tap(&mut rt, "nav-roadmap");
    tap(&mut rt, "view-v-board");
    let (x, y) = rt.find("card-r4").expect("r4's card");
    let (tx_, ty) = rt.find("lane-Done").expect("the Done lane");
    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    for k in 1..=10 {
        let f = k as f32 / 10.0;
        rt.pointer_move(x + (tx_ - x) * f, y + (ty - y) * f);
        rt.frame(1.0 / 60.0);
    }
    settle(&mut rt);
    assert!(
        rt.state
            .card_drag
            .as_ref()
            .is_some_and(|d| d.over.as_deref() == Some("Done"))
    );
    rt.pointer_up(tx_, ty);
    settle(&mut rt);
    assert_eq!(roadmap_cell(&rt, "r4", 1).text, "Done");
    assert_eq!(rt.state.current.as_deref(), Some("roadmap"));
}

#[test]
fn a_lanes_new_makes_a_row_in_that_lane() {
    let mut rt = runtime();
    tap(&mut rt, "nav-roadmap");
    tap(&mut rt, "view-v-board");
    tap(&mut rt, "lane-Done/lane-new");
    let made = rt
        .state
        .peek
        .clone()
        .expect("the new row opens in the peek");
    assert_eq!(roadmap_cell(&rt, &made, 1).text, "Done");
    assert!(rt.state.peek_title.is_some(), "its title is ready to type");
    rt.paste("Ship notarized builds");
    settle(&mut rt);
    press(&mut rt, Key::Enter, false);
    assert_eq!(
        rt.state.docs.get(&made).map(|d| d.title.as_str()),
        Some("Ship notarized builds")
    );
}

fn shows(rt: &Runtime<App>, row: &str) -> bool {
    rt.find(&format!("row-{row}")).is_some()
}

#[test]
fn filters_narrow_the_rows_and_sit_under_the_bar() {
    let mut rt = runtime();
    tap(&mut rt, "nav-roadmap");
    tap(&mut rt, "filter-button");
    tap(&mut rt, "filter-item-by-Status");
    assert_eq!(
        rt.state.db.rule_open,
        Some(0),
        "the new filter opens to set"
    );
    tap(&mut rt, "rule-opt-In progress");
    assert!(shows(&rt, "r2") && shows(&rt, "r3"));
    assert!(!shows(&rt, "r1") && !shows(&rt, "r4"));
    tap(&mut rt, "rule-0");
    assert_eq!(rt.state.db.rule_open, None);
    assert!(
        shows(&rt, "r2"),
        "the filter stays after its popover closes"
    );

    tap(&mut rt, "filter-button");
    tap(&mut rt, "filter-item-by-Name");
    rt.paste("cache");
    settle(&mut rt);
    assert!(
        shows(&rt, "r2") && !shows(&rt, "r3"),
        "it filters as you type"
    );
    press(&mut rt, Key::Enter, false);
    assert_eq!(rt.state.db.rules[1].value, "cache");

    tap(&mut rt, "rule-1");
    tap(&mut rt, "rule-op");
    tap(&mut rt, "op-does not contain");
    assert_eq!(rt.state.db.rules[1].op, filters::Op::NotContains);
    assert!(shows(&rt, "r3") && !shows(&rt, "r2"));
    tap(&mut rt, "rule-remove");
    assert_eq!(rt.state.db.rules.len(), 1);
    assert!(shows(&rt, "r2") && shows(&rt, "r3"));

    tap(&mut rt, "db-rules-reset");
    assert!(rt.state.db.rules.is_empty());
    assert!(shows(&rt, "r1") && rt.find("db-rules").is_none());
}

#[test]
fn sorts_stack_flip_and_come_off() {
    let mut rt = runtime();
    tap(&mut rt, "nav-roadmap");
    tap(&mut rt, "sort-button");
    tap(&mut rt, "sort-item-by-Due");
    assert_eq!(rt.state.db.sorts, [(3, true)]);
    let y = |rt: &Runtime<App>, r: &str| rt.find(&format!("row-{r}")).expect("the row").1;
    assert!(y(&rt, "r1") < y(&rt, "r4"), "Dec 10 before Jan 8");
    tap(&mut rt, "sort-0");
    assert_eq!(rt.state.db.sorts, [(3, false)]);
    assert!(y(&rt, "r4") < y(&rt, "r1"));
    tap(&mut rt, "sort-button");
    tap(&mut rt, "sort-item-by-Status");
    assert_eq!(rt.state.db.sorts, [(3, false), (1, true)]);
    tap(&mut rt, "sort-0/sort-x-0");
    assert_eq!(rt.state.db.sorts, [(1, true)]);
    tap(&mut rt, "db-col-1");
    tap(&mut rt, "col-sort-desc");
    assert_eq!(
        rt.state.db.sorts,
        [(1, false)],
        "a header's menu sorts by that column alone"
    );
}

#[test]
fn filter_conditions_match_like_notions() {
    use filters::{Op, Rule};
    let rows = match demo::doc("roadmap").map(|d| d.body) {
        Some(notion::Body::Database { rows, .. }) => rows,
        _ => panic!("roadmap is a database"),
    };
    let ids = |rules: &[(Rule, &str)]| {
        let rules: Vec<(Rule, String)> = rules
            .iter()
            .map(|(r, v)| (r.clone(), (*v).to_owned()))
            .collect();
        filters::apply(rows.iter().collect(), &rules, &[])
            .iter()
            .map(|r| r.id.clone())
            .collect::<Vec<_>>()
    };
    let rule = |column, op| Rule {
        column,
        op,
        value: String::new(),
    };
    assert_eq!(ids(&[(rule(4, Op::Checked), "")]), ["r1"]);
    assert_eq!(ids(&[(rule(3, Op::Empty), "")]), ["r5"]);
    assert_eq!(ids(&[(rule(3, Op::Before), "2026-12-19")]), ["r1", "r2"]);
    assert_eq!(ids(&[(rule(3, Op::After), "2026-12-31")]), ["r4"]);
    assert_eq!(
        ids(&[
            (rule(1, Op::IsNot), "In progress"),
            (rule(2, Op::Empty), "")
        ]),
        ["r4", "r5"]
    );
    assert_eq!(
        ids(&[(rule(2, Op::Contains), "")]).len(),
        5,
        "a filter without a value lets all through"
    );
}

fn roadmap_columns(rt: &Runtime<App>) -> Vec<(String, String)> {
    match rt.state.docs.get("roadmap").map(|d| &d.body) {
        Some(notion::Body::Database { columns, .. }) => columns
            .iter()
            .map(|c| (c.name.clone(), c.kind.clone()))
            .collect(),
        _ => panic!("the roadmap is open"),
    }
}

#[test]
fn a_column_header_renames_sorts_and_filters_its_property() {
    let mut rt = runtime();
    tap(&mut rt, "nav-roadmap");
    tap(&mut rt, "db-col-2");
    assert_eq!(rt.state.menu, Some(MenuAt::Column(2)));
    for _ in 0.."Owner".len() {
        press(&mut rt, Key::Backspace, false);
    }
    type_text(&mut rt, "Lead");
    press(&mut rt, Key::Enter, false);
    assert_eq!(rt.state.menu, None);
    assert_eq!(roadmap_columns(&rt)[2].0, "Lead");
    assert_eq!(roadmap_cell(&rt, "r1", 2).text, "Lasse", "the values stay");

    tap(&mut rt, "db-col-3");
    tap(&mut rt, "col-sort-desc");
    assert_eq!(rt.state.db.sorts, [(3, false)]);
    assert_eq!(rt.state.menu, None);

    tap(&mut rt, "db-col-1");
    tap(&mut rt, "col-filter");
    assert_eq!(rt.state.db.rules.len(), 1);
    assert_eq!(rt.state.db.rules[0].column, 1);
    assert_eq!(rt.state.db.rule_open, Some(0));
}

#[test]
fn properties_change_type_go_and_come() {
    let mut rt = app(AppSpec {
        init: App::demo,
        setup: None,
        ..spec()
    })
    .headless_runtime((1500.0, 760.0), Env::new(true, 2.0));
    rt.frame(0.0);
    settle(&mut rt);
    tap(&mut rt, "nav-roadmap");
    tap(&mut rt, "db-col-2");
    tap(&mut rt, "col-type");
    assert!(rt.state.db.type_open, "the Type submenu opens");
    tap(&mut rt, "type-select");
    assert_eq!(roadmap_columns(&rt)[2].1, "select");

    tap(&mut rt, "row-r4/c2/prop-menu-r4-Owner-trigger/choose-Owner");
    assert_eq!(
        rt.state.menu,
        Some(MenuAt::Cell("r4".into(), "Owner".into()))
    );
    type_text(&mut rt, "Maja");
    press(&mut rt, Key::Enter, false);
    assert_eq!(
        roadmap_cell(&rt, "r4", 2).text,
        "Maja",
        "a new option, picked"
    );
    match rt.state.docs.get("roadmap").map(|d| &d.body) {
        Some(notion::Body::Database { columns, .. }) => {
            assert!(columns[2].options.iter().any(|(o, _)| o == "Maja"));
        }
        _ => panic!("the roadmap is open"),
    }

    rt.state.db.sorts = vec![(3, true), (4, false)];
    tap(&mut rt, "db-col-3");
    tap(&mut rt, "col-delete");
    assert_eq!(rt.state.confirm_prop, Some(3));
    tap(&mut rt, "prop-delete-confirm");
    assert_eq!(roadmap_columns(&rt).len(), 4);
    assert!(roadmap_columns(&rt).iter().all(|(n, _)| n != "Due"));
    assert_eq!(
        rt.state.db.sorts,
        [(3, false)],
        "a sort on it goes, the next moves up"
    );
    assert_eq!(
        roadmap_cell(&rt, "r1", 3).check,
        Some(true),
        "Shipped moved up too"
    );

    tap(&mut rt, "db-col-add");
    tap(&mut rt, "col-add-item-new-date");
    let cols = roadmap_columns(&rt);
    assert_eq!(cols.last(), Some(&("Date".to_owned(), "date".to_owned())));
    assert_eq!(
        rt.state.menu,
        Some(MenuAt::Column(4)),
        "its menu opens to name it"
    );
    assert!(rt.find("db-col-4").is_some());
}

#[test]
fn property_ids_match_across_views_and_data_sources() {
    assert_eq!(notion::decode("D%5Bzw"), "D[zw");
    assert_eq!(notion::decode("x%7B%60F"), "x{`F");
    assert_eq!(notion::decode("title"), "title");
    assert_eq!(notion::decode("100%"), "100%");
}

#[test]
fn inline_databases_draw_in_their_page() {
    let mut rt = runtime();
    tap(&mut rt, "nav-reading");
    assert!(
        rt.find("inline-books").is_some(),
        "the books database draws in the page"
    );
    assert!(rt.find("row-bk1").is_some());
    assert!(
        rt.find("db-col-add").is_none(),
        "its schema changes in its own page"
    );
    tap(
        &mut rt,
        "row-bk3/c2/prop-menu-bk3-Shelf-trigger/choose-Shelf",
    );
    assert_eq!(
        rt.state.menu,
        Some(MenuAt::Cell("bk3".into(), "Shelf".into()))
    );
    tap(&mut rt, "opt-Reading");
    let shelf = |rt: &Runtime<App>| match rt.state.docs.get("books").map(|d| &d.body) {
        Some(notion::Body::Database { rows, .. }) => rows[2].cells[2].text.clone(),
        _ => panic!("the books database is here"),
    };
    assert_eq!(shelf(&rt), "Reading", "a value changes in place");
    assert_eq!(rt.state.current.as_deref(), Some("reading"));
    tap(&mut rt, "inline-open");
    assert_eq!(rt.state.current.as_deref(), Some("books"));
}

fn journal_block(rt: &Runtime<App>, id: &str) -> notion::Block {
    match rt.state.docs.get("journal-dec-10").map(|d| &d.body) {
        Some(notion::Body::Page { blocks, .. }) => {
            notion::find_block(blocks, id).cloned().expect("the block")
        }
        _ => panic!("the journal page is open"),
    }
}

fn open_journal() -> Runtime<App> {
    let mut rt = app(AppSpec {
        init: App::demo,
        setup: None,
        ..spec()
    })
    .headless_runtime((1180.0, 1400.0), Env::new(true, 2.0));
    rt.frame(0.0);
    settle(&mut rt);
    rt.state.navigate("journal-dec-10", true);
    rt.invalidate();
    settle(&mut rt);
    rt
}

#[test]
fn code_blocks_take_typing_tabs_and_a_language() {
    let mut rt = open_journal();
    let lines = |rt: &Runtime<App>| match journal_block(rt, "j10-code").kind {
        BlockKind::Code { code, .. } => code,
        k => panic!("{k:?}"),
    };
    let before = lines(&rt);
    tap(&mut rt, "code-j10-code");
    assert_eq!(
        rt.state.code_edit.as_ref().map(|c| c.block.as_str()),
        Some("j10-code")
    );
    press(&mut rt, Key::Enter, false);
    press(&mut rt, Key::Tab, false);
    type_text(&mut rt, "x");
    press(&mut rt, Key::Escape, false);
    assert!(rt.state.code_edit.is_none(), "Escape leaves the code");
    let after = lines(&rt);
    assert_eq!(
        after.lines().count(),
        before.lines().count() + 1,
        "Return is a new line"
    );
    assert!(
        after.contains("\n      x"),
        "Return keeps the line's indent and Tab adds two spaces: {after:?}"
    );

    tap(&mut rt, "lang-menu-j10-code-trigger/lang");
    assert_eq!(rt.state.menu, Some(MenuAt::CodeLang("j10-code".into())));
    type_text(&mut rt, "pyth");
    press(&mut rt, Key::Enter, false);
    assert!(matches!(
        journal_block(&rt, "j10-code").kind,
        BlockKind::Code { language, .. } if language == "python"
    ));
    assert_eq!(rt.state.menu, None);
}

#[test]
fn equations_change_under_their_math() {
    let mut rt = open_journal();
    tap(&mut rt, "math");
    assert_eq!(
        rt.state.code_edit.as_ref().map(|c| c.block.as_str()),
        Some("j10-eq")
    );
    type_text(&mut rt, " + 1");
    press(&mut rt, Key::Escape, false);
    assert!(matches!(
        journal_block(&rt, "j10-eq").kind,
        BlockKind::Equation(e) if e.ends_with("ms + 1")
    ));
}

#[test]
fn slash_makes_code_blocks_ready_to_type() {
    let mut rt = runtime();
    let line = empty_line(&mut rt);
    type_text(&mut rt, "/code");
    press(&mut rt, Key::Enter, false);
    let made = rt
        .state
        .code_edit
        .as_ref()
        .map(|c| c.block.clone())
        .expect("the new code block is open");
    assert!(
        home_blocks(&rt).iter().all(|b| b.id != line),
        "the empty line became it"
    );
    type_text(&mut rt, "let x = 1;");
    press(&mut rt, Key::Escape, false);
    assert!(matches!(
        &home_block(&rt, &made).kind,
        BlockKind::Code { code, .. } if code == "let x = 1;"
    ));
}

#[test]
fn dropped_files_become_file_blocks() {
    let mut rt = runtime();
    let dir = std::env::temp_dir().join(format!("runtion-drop-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a scratch folder");
    let pdf = dir.join("Plan.pdf");
    let clip = dir.join("Demo.mp4");
    std::fs::write(&pdf, b"%PDF-1.4").expect("a file");
    std::fs::write(&clip, b"....").expect("a file");
    let before = home_blocks(&rt).len();
    let at = rt.find("doc-home").expect("the page");
    rt.drop_files(vec![pdf, clip], Some(at));
    settle(&mut rt);
    let blocks = home_blocks(&rt);
    assert_eq!(blocks.len(), before + 2, "one block a file");
    let kinds: Vec<(String, String)> = blocks[before..]
        .iter()
        .filter_map(|b| match &b.kind {
            BlockKind::Link { label, kind, .. } => Some((label.clone(), kind.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(
        kinds,
        [
            ("Plan.pdf".to_owned(), "pdf".to_owned()),
            ("Demo.mp4".to_owned(), "video".to_owned())
        ]
    );
    let temp = blocks[before].id.clone();
    rt.state.apply(
        worker::Done::UploadFailed {
            temp,
            name: "Plan.pdf".into(),
            error: "too slow".into(),
        },
        0.0,
    );
    assert_eq!(
        home_blocks(&rt).len(),
        before + 1,
        "a failed upload's block goes"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn files_become_the_block_notion_would_make() {
    assert_eq!(paste::file_kind("Photo.JPG"), ("image", "image/jpeg"));
    assert_eq!(paste::file_kind("Spec.pdf"), ("pdf", "application/pdf"));
    assert_eq!(paste::file_kind("talk.mov"), ("video", "video/quicktime"));
    assert_eq!(paste::file_kind("song.mp3"), ("audio", "audio/mpeg"));
    assert_eq!(
        paste::file_kind("notes"),
        ("file", "application/octet-stream")
    );
}

fn reading_table(rt: &Runtime<App>) -> notion::Block {
    match rt.state.docs.get("reading").map(|d| &d.body) {
        Some(notion::Body::Page { blocks, .. }) => notion::find_block(blocks, "rl-table")
            .cloned()
            .expect("the table"),
        _ => panic!("the reading list is open"),
    }
}

fn cell_of(rt: &Runtime<App>, row: usize, col: usize) -> String {
    match &reading_table(rt).children[row].kind {
        BlockKind::TableRow(cells) => cells[col].to_plain(),
        k => panic!("{k:?}"),
    }
}

#[test]
fn table_cells_take_typing_and_tab_between() {
    let mut rt = app(AppSpec {
        init: App::demo,
        setup: None,
        ..spec()
    })
    .headless_runtime((1180.0, 1400.0), Env::new(true, 2.0));
    rt.frame(0.0);
    settle(&mut rt);
    tap(&mut rt, "nav-reading");
    tap(&mut rt, "cell-rl-r1-1");
    let at = |rt: &Runtime<App>| rt.state.cell_edit.as_ref().map(|c| (c.row.clone(), c.col));
    assert_eq!(at(&rt), Some(("rl-r1".into(), 1)));
    press(&mut rt, Key::End, false);
    type_text(&mut rt, " et al.");
    press(&mut rt, Key::Tab, false);
    assert_eq!(
        cell_of(&rt, 1, 1),
        "Moseley and Marks et al.",
        "Tab keeps the cell"
    );
    assert_eq!(at(&rt), Some(("rl-r1".into(), 2)));
    press(&mut rt, Key::Tab, false);
    assert_eq!(
        at(&rt),
        Some(("rl-r2".into(), 0)),
        "past the last column, the next row"
    );
    rt.key(KeyEvent {
        key: Key::Tab,
        mods: Mods {
            shift: true,
            ..Mods::default()
        },
    });
    settle(&mut rt);
    assert_eq!(at(&rt), Some(("rl-r1".into(), 2)), "Shift+Tab goes back");

    let rows = reading_table(&rt).children.len();
    tap(&mut rt, "cell-rl-r3-0");
    press(&mut rt, Key::Enter, false);
    assert_eq!(
        reading_table(&rt).children.len(),
        rows + 1,
        "Return under the last row adds one"
    );
    let made = reading_table(&rt).children[rows].id.clone();
    assert_eq!(at(&rt), Some((made, 0)));
    type_text(&mut rt, "Worse Is Better, again");
    press(&mut rt, Key::Escape, false);
    assert!(rt.state.cell_edit.is_none());
    assert_eq!(cell_of(&rt, rows, 0), "Worse Is Better, again");
    assert!(matches!(
        &reading_table(&rt).children[rows].kind,
        BlockKind::TableRow(cells) if cells.len() == 3
    ));
}

#[test]
fn at_mentions_people_pages_and_dates() {
    let mut rt = runtime();
    let line = empty_line(&mut rt);
    type_text(&mut rt, "Ask @maj");
    let (items, _) = rt.state.mention_menu().expect("the @ menu opens");
    assert_eq!(items[0].label, "@Maja Holm");
    assert!(rt.find("mention-menu-content").is_some(), "under the caret");
    press(&mut rt, Key::Enter, false);
    assert!(rt.state.mention_menu().is_none(), "picking closes it");
    type_text(&mut rt, "about @readi");
    let (items, _) = rt.state.mention_menu().expect("pages too");
    assert_eq!(items[0].label, "Reading list");
    press(&mut rt, Key::Enter, false);
    type_text(&mut rt, "by @tomor");
    press(&mut rt, Key::Enter, false);
    type_text(&mut rt, "@");
    press(&mut rt, Key::Escape, false);
    assert!(rt.state.mention_menu().is_none(), "Escape closes the menu");
    assert!(rt.state.editing.is_some(), "and only the menu");
    press(&mut rt, Key::Escape, false);
    let text = home_block(&rt, &line).kind.text().cloned().expect("text");
    let atoms: Vec<String> = text
        .0
        .iter()
        .filter_map(|r| match &r.atom {
            Some(notion::Atom::Mention(m)) => m["type"].as_str().map(str::to_owned),
            _ => None,
        })
        .collect();
    assert_eq!(atoms, ["user", "page", "date"]);
    assert!(
        text.to_plain()
            .starts_with("Ask @Maja Holm about Reading list by Tomorrow, ")
    );
}

#[test]
fn block_comments_open_from_the_margin_and_the_menu() {
    let mut rt = runtime();
    tap(&mut rt, "b-h-t3/comment-marker");
    assert_eq!(rt.state.comment_on.as_deref(), Some("h-t3"));
    assert!(rt.state.comments_pane.is_open());
    assert!(rt.find("comment-quote").is_some(), "the block is quoted");
    rt.paste("Signed builds are up.");
    settle(&mut rt);
    press(&mut rt, Key::Enter, false);
    let count = |rt: &Runtime<App>, id: &str| match rt.state.comments.get(id) {
        Some(Comments::Ready(list)) => list.len(),
        _ => 0,
    };
    assert_eq!(count(&rt, "h-t3"), 2, "the comment goes on the block");
    assert_eq!(count(&rt, "home"), 0, "not the page");
    tap(&mut rt, "comments-page");
    assert_eq!(rt.state.comment_on, None);
    assert!(count(&rt, "home") > 0, "the page's own comments");

    hover(&mut rt, "b-h-t2");
    tap(&mut rt, "handle");
    tap(&mut rt, "handle-menu-h-t2-item-block-comment");
    assert_eq!(rt.state.comment_on.as_deref(), Some("h-t2"));
    assert!(
        rt.find("b-h-t2/comment-marker").is_none(),
        "no marker until it has one"
    );
}

#[test]
fn a_page_copies_as_markdown() {
    let home = demo::doc("home").expect("home");
    let md = export::page(&home);
    assert!(md.starts_with("# 🏡 Home\n\n"), "{md}");
    for want in [
        "## This week",
        "ship the **first build**, write the _release notes_, and ~~rewrite the renderer~~ leave",
        "- [x] Ship the first build\n- [ ] Write the release notes\n",
        "- Tick to-dos and edit text in place; changes go straight to Notion\n  - Keeps **bold**",
        "```shell\nexport NOTION_TOKEN=ntn_…\ncargo run --release\n```",
        "[link](https://www.notion.so)",
        "> 👋 This is Runtion",
    ] {
        assert!(md.contains(want), "missing {want:?} in:\n{md}");
    }
    let reading = export::page(&demo::doc("reading").expect("reading"));
    assert!(
        reading
            .contains("| Long read | By | Minutes |\n| --- | --- | --- |\n| Out of the Tar Pit |"),
        "{reading}"
    );
    let roadmap = export::page(&demo::doc("roadmap").expect("roadmap"));
    assert!(
        roadmap.contains("| Native Notion client | Done | Lasse | Dec 10, 2026 | ✓ |"),
        "{roadmap}"
    );
}

#[test]
fn the_page_menu_copies_markdown() {
    let mut rt = runtime();
    tap(&mut rt, "more");
    tap(&mut rt, "page-menu-item-page-markdown");
    assert_eq!(rt.state.menu, None);
    assert!(
        rt.state
            .notice
            .as_ref()
            .is_some_and(|(m, _)| m == "Copied as Markdown")
    );
}

#[test]
fn the_window_size_is_kept_once_it_settles() {
    let mut rt = runtime();
    assert_eq!(
        rt.state.window.get(),
        Some(Frame {
            w: 1180.0,
            h: 760.0,
            maximized: false
        })
    );
    for _ in 0..90 {
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(
        rt.state.prefs.get::<Frame>("window").map(|f| (f.w, f.h)),
        Some((1180.0, 760.0)),
        "kept for the next launch"
    );
}

#[test]
fn the_menu_bar_has_file_view_and_go() {
    assert_eq!(native_menus().len(), 12, "every shortcut reads");
}

#[test]
fn settings_change_the_theme_and_new_pages() {
    let mut rt = runtime();
    tap(&mut rt, "user");
    tap(&mut rt, "user-menu-item-menu-settings");
    assert!(rt.state.settings_open);
    assert!(rt.find("settings").is_some());
    tap(&mut rt, "set-small");
    assert!(rt.state.default_look.small);
    assert!(
        rt.state.page_look("reading").small,
        "pages without their own look follow it"
    );
    rt.state.set_theme(settings::Theme::Light);
    rt.invalidate();
    settle(&mut rt);
    assert!(!rt.state.dark.get(), "Light wins over a dark system");
    tap(&mut rt, "settings-done");
    assert!(!rt.state.settings_open);
}

#[test]
fn writes_wait_offline_and_land_in_order_when_notion_is_back() {
    use std::io::{Read, Write};
    use std::sync::Arc;
    // A port nobody listens on yet: Notion is "away".
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .expect("a free port");
    let w = worker::Worker::at(&format!("http://127.0.0.1:{port}/v1"), Arc::new(|| {}));
    for (block, checked) in [("a", true), ("b", false)] {
        w.send(Job::Check {
            block: block.into(),
            checked,
        });
    }
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert_eq!(
        w.waiting(),
        Some(2),
        "both wait, the first holding the line"
    );
    // Notion comes back.
    let server = std::net::TcpListener::bind(("127.0.0.1", port)).expect("the port again");
    let seen = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let log = Arc::clone(&seen);
    std::thread::spawn(move || {
        for stream in server.incoming().flatten() {
            let mut stream = stream;
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            if let Some(line) = req.lines().next() {
                log.lock().expect("log").push(line.to_owned());
            }
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
            );
        }
    });
    let start = std::time::Instant::now();
    while !w.idle() && start.elapsed() < std::time::Duration::from_secs(15) {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(w.idle(), "both landed");
    assert_eq!(w.waiting(), None);
    let seen = seen.lock().expect("log").clone();
    assert_eq!(
        seen,
        ["PATCH /v1/blocks/a HTTP/1.1", "PATCH /v1/blocks/b HTTP/1.1"]
    );
}

/// How long a long page takes to draw: `cargo test --release long_page_frames -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn long_page_frames() {
    let mut rt = runtime();
    let blocks: Vec<notion::Block> = (0..1500)
        .map(|i| {
            let kind = match i % 10 {
                0 => BlockKind::Heading {
                    level: 2,
                    text: notion::Text::plain(format!("Section {i}")),
                    toggle: false,
                },
                1..=3 => BlockKind::Bulleted(notion::Text::plain(format!("Point {i} about the thing"))),
                _ => BlockKind::Paragraph(notion::Text::plain(format!(
                    "Paragraph {i}: a line of ordinary prose long enough to wrap once or twice in the reading column, as notes do."
                ))),
            };
            notion::Block::new(format!("p{i}"), kind)
        })
        .collect();
    if let Some(d) = rt.state.docs.get_mut("home") {
        d.body = notion::Body::Page {
            props: Vec::new(),
            blocks,
        };
    }
    for label in ["first", "again", "scrolled"] {
        if label == "scrolled" {
            rt.wheel(600.0, 400.0, 3000.0);
        }
        rt.invalidate();
        let t = std::time::Instant::now();
        rt.frame(1.0 / 60.0);
        eprintln!("{label}: {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
    }
    let t = std::time::Instant::now();
    for _ in 0..10 {
        rt.frame(1.0 / 60.0);
    }
    eprintln!("idle frame: {:.2} ms", t.elapsed().as_secs_f64() * 100.0);
}

#[test]
fn long_pages_lay_out_only_what_is_near() {
    let mut rt = runtime();
    let blocks: Vec<notion::Block> = (0..400)
        .map(|i| {
            notion::Block::new(
                format!("p{i}"),
                BlockKind::Paragraph(notion::Text::plain(format!("Line {i}"))),
            )
        })
        .collect();
    if let Some(d) = rt.state.docs.get_mut("home") {
        d.body = notion::Body::Page {
            props: Vec::new(),
            blocks,
        };
    }
    rt.invalidate();
    settle(&mut rt);
    assert!(rt.find("b-p0").is_some());
    assert!(
        rt.find("b-p399").is_none(),
        "the end isn't laid out up here"
    );
    for _ in 0..60 {
        rt.wheel(600.0, 400.0, -2000.0);
        rt.frame(1.0 / 60.0);
    }
    settle(&mut rt);
    assert!(rt.find("b-p399").is_some(), "scrolled to, it is");
    tap(&mut rt, "b-p399/text");
    assert_eq!(editing(&rt), Some("p399"), "and takes the caret");
}

#[test]
fn toggles_read_their_blocks_when_they_open() {
    let mut rt = runtime();
    if let Some(b) = rt
        .state
        .docs
        .get_mut("home")
        .and_then(notion::Doc::blocks_mut)
        .and_then(|bs| notion::find_block_mut(bs, "h-tg"))
    {
        b.children.clear();
        b.unloaded = true;
    }
    rt.invalidate();
    settle(&mut rt);
    tap(&mut rt, "b-h-tg/toggle");
    assert!(rt.state.open_toggles.contains("h-tg"));
    assert!(
        rt.find("children-loading").is_some(),
        "it says it's reading them"
    );
    rt.state.apply(
        worker::Done::Children {
            page: "home".into(),
            block: "h-tg".into(),
            children: Ok(vec![notion::Block::new(
                "inside",
                BlockKind::Paragraph(notion::Text::plain("Inside the toggle")),
            )]),
        },
        0.0,
    );
    rt.invalidate();
    settle(&mut rt);
    assert!(rt.find("children-loading").is_none());
    assert!(rt.find("b-inside").is_some(), "then shows them");
}

/// Toggles read lazily against Notion: `cargo test live_writes -- --ignored`.
#[test]
#[ignore = "talks to Notion"]
fn live_writes_toggles() {
    use notion::{Client, NewBlock, Place, Text};
    let c = Client::new(App::token().expect("NOTION_TOKEN"));
    let host = c
        .workspace()
        .expect("the workspace loads")
        .into_iter()
        .find(|i| i.kind == Kind::Page && i.parent == Parent::Workspace)
        .expect("a top-level page to write under");
    let page = c
        .create_page(
            &Parent::Page(host.id.clone()),
            "title",
            "Runtion toggle test",
        )
        .expect("a page is made");
    let _scratch = Scratch(&c, page.id.clone());
    let result = (|| -> Result<(), String> {
        let toggle = c.append(
            &page.id,
            &NewBlock::of_kind("toggle", Text::plain("Fold")),
            None,
        )?;
        c.append_at(&toggle.id, &NewBlock::paragraph("Inside"), &Place::End)?;
        let notion::Body::Page { blocks, .. } = c.open(&page.id, Kind::Page)?.body else {
            return Err("not a page".into());
        };
        assert!(
            blocks[0].unloaded && blocks[0].children.is_empty(),
            "not read with the page"
        );
        let inside = c.block_children(&toggle.id)?;
        assert_eq!(inside.len(), 1);
        assert_eq!(
            inside[0].kind.text().map(Text::to_plain).as_deref(),
            Some("Inside")
        );
        Ok(())
    })();
    c.trash(&page.id, Kind::Page)
        .expect("the test page goes to the trash");
    result.expect("toggles read when opened");
}

#[test]
fn ctrl_return_ticks_the_todo_being_edited() {
    let mut rt = runtime();
    tap(&mut rt, "b-h-t2/text");
    press(&mut rt, Key::Enter, true);
    assert!(todo_checked(&rt, "h-t2"));
    assert_eq!(editing(&rt), Some("h-t2"));
}

#[test]
fn a_click_puts_the_caret_where_it_lands() {
    let mut rt = runtime();
    let r = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("text") && e.path.contains("b-h-t3"))
        .map(|e| e.rect)
        .expect("h-t3's field");
    let (x, y) = (r[0] + 3.0, r[1] + r[3] / 2.0);
    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(x, y);
    settle(&mut rt);
    assert_eq!(editing(&rt), Some("h-t3"));
    let e = rt.state.editing.as_ref().expect("editing");
    assert_eq!(
        e.edit.focus, 0,
        "a click at the left edge puts the caret first"
    );
}

#[test]
fn styled_text_edits_in_place_and_keeps_its_styles() {
    let mut rt = runtime();
    tap(&mut rt, "b-h-p1/text");
    assert_eq!(
        rt.state.editing.as_ref().map(|e| e.block.as_str()),
        Some("h-p1")
    );
    press(&mut rt, Key::End, false);
    rt.paste(" Then rest.");
    settle(&mut rt);
    press(&mut rt, Key::Escape, false);
    assert!(rt.state.editing.is_none());
    let t = home_text(&rt, "h-p1");
    assert!(
        t.to_plain()
            .ends_with("leave the renderer alone. Then rest.")
    );
    let bold: Vec<&str> =
        t.0.iter()
            .filter(|r| r.bold)
            .map(|r| r.text.as_str())
            .collect();
    let italic: Vec<&str> =
        t.0.iter()
            .filter(|r| r.italic)
            .map(|r| r.text.as_str())
            .collect();
    assert_eq!(bold, ["first build"]);
    assert_eq!(italic, ["release notes"]);
}

#[test]
fn the_bold_shortcut_bolds_the_selection() {
    let mut rt = runtime();
    tap(&mut rt, "b-h-t3/text");
    press(&mut rt, Key::Command('a'), true);
    press(&mut rt, Key::Command('b'), true);
    press(&mut rt, Key::Escape, false);
    let t = home_text(&rt, "h-t3");
    assert!(t.0.iter().all(|r| r.bold), "{t:?}");
    assert_eq!(t.to_plain(), "Reply to the thread about the Linux build");
}

#[test]
fn highlighted_text_stays_read_only() {
    let mut rt = runtime();
    let doc = rt.state.docs.get_mut("home").expect("home is open");
    let notion::Body::Page { blocks, .. } = &mut doc.body else {
        panic!("home is a page")
    };
    let b = notion::find_block_mut(blocks, "h-t3").expect("h-t3");
    if let Some(t) = b.kind.text_mut() {
        t.0[0].background = Some(notion::Tint::Yellow);
    }
    settle(&mut rt);
    tap(&mut rt, "b-h-t3/text");
    assert!(
        rt.state.editing.is_none(),
        "the editor has no highlight, so editing would drop it"
    );
}

#[test]
fn the_last_line_appends_a_paragraph() {
    let mut rt = runtime();
    tap(&mut rt, "nav-recipes");
    tap(&mut rt, "draft");
    rt.paste("Carbonara, no cream");
    settle(&mut rt);
    press(&mut rt, Key::Enter, false);
    let doc = rt.state.docs.get("recipes").expect("recipes is open");
    let notion::Body::Page { blocks, .. } = &doc.body else {
        panic!("recipes is a page")
    };
    assert_eq!(
        blocks
            .last()
            .and_then(|b| b.kind.text())
            .map(notion::Text::to_plain)
            .as_deref(),
        Some("Carbonara, no cream")
    );
    assert!(rt.state.draft.text.is_empty());
}

#[test]
fn search_finds_a_page_and_return_opens_it() {
    let mut rt = runtime();
    press(&mut rt, Key::Command('k'), true);
    assert!(rt.state.palette.is_some());
    rt.paste("pack");
    settle(&mut rt);
    assert!(
        rt.find("palette-trip-packing").is_some(),
        "the subpage is found by title"
    );
    press(&mut rt, Key::Enter, false);
    assert!(rt.state.palette.is_none());
    assert_eq!(rt.state.current.as_deref(), Some("trip-packing"));
    assert!(
        rt.state.expanded.contains("trip"),
        "the sidebar opens down to it"
    );
}

#[test]
fn arrow_keys_move_through_search_results() {
    let mut rt = runtime();
    press(&mut rt, Key::Command('k'), true);
    rt.paste("de");
    settle(&mut rt);
    let first = rt.state.palette_results()[0].id.clone();
    press(&mut rt, Key::Down, false);
    press(&mut rt, Key::Enter, false);
    assert_ne!(rt.state.current.as_deref(), Some(first.as_str()));
    assert!(
        rt.state
            .current
            .as_deref()
            .is_some_and(|c| c.starts_with("journal-dec"))
    );
}

#[test]
fn a_toggle_reveals_its_children() {
    let mut rt = runtime();
    assert!(rt.find("b-h-tg1").is_none());
    tap(&mut rt, "b-h-tg/toggle");
    assert!(rt.find("b-h-tg1").is_some());
}

#[test]
fn child_page_links_open_the_page() {
    let mut rt = app(AppSpec {
        init: App::demo,
        setup: None,
        ..spec()
    })
    .headless_runtime((1180.0, 1800.0), Env::new(true, 2.0));
    rt.frame(0.0);
    settle(&mut rt);
    tap(&mut rt, "b-reading");
    assert_eq!(rt.state.current.as_deref(), Some("reading"));
}

#[test]
fn a_database_lists_its_rows() {
    let mut rt = runtime();
    tap(&mut rt, "nav-roadmap");
    assert!(rt.find("db-rows").is_some());
    let tree = rt.accessibility_json().to_string();
    assert!(
        tree.contains("Offline cache"),
        "rows reach assistive technology"
    );
    tap(&mut rt, "row-r3");
    assert_eq!(rt.state.current.as_deref(), Some("r3"));
    assert!(
        rt.find("props").is_some(),
        "a row opens with its properties"
    );
    let tree = rt.accessibility_json().to_string();
    assert!(
        tree.contains("Write the plan here"),
        "the row's page is drawn"
    );
}

#[test]
fn the_account_menu_turns_translucency_off() {
    let mut rt = runtime();
    tap(&mut rt, "user");
    assert_eq!(rt.state.menu, Some(MenuAt::Account));
    tap(&mut rt, "user-menu-item-menu-translucent");
    assert!(!rt.state.translucent);
    assert!(rt.state.menu.is_none());
}

#[test]
fn icon_only_controls_are_named() {
    let rt = runtime();
    let tree = rt.accessibility_json().to_string();
    for name in ["Back", "Forward", "More", "Comments", "Search", "New line"] {
        assert!(tree.contains(name), "{name:?} is in the accessibility tree");
    }
}

#[test]
fn notion_links_resolve_to_page_ids() {
    let id = "3bca9ee1f50680c5adcad3cb3b8a9ee1";
    assert_eq!(notion_page_id(&format!("/Dag-5-{id}")).as_deref(), Some(id));
    assert_eq!(
        notion_page_id(&format!("https://www.notion.so/{id}?pvs=4")).as_deref(),
        Some(id)
    );
    assert_eq!(notion_page_id("https://www.youtube.com/watch?v=abc"), None);
    assert_eq!(notion_page_id("https://www.notion.so"), None);
}

#[test]
fn markdown_shortcuts_make_headings_and_lists() {
    let mut rt = runtime();
    tap(&mut rt, "nav-recipes");
    for line in ["# Pasta", "- Salt the water"] {
        tap(&mut rt, "draft");
        rt.paste(line);
        settle(&mut rt);
        press(&mut rt, Key::Enter, false);
    }
    let doc = rt.state.docs.get("recipes").expect("recipes is open");
    let notion::Body::Page { blocks, .. } = &doc.body else {
        panic!("recipes is a page")
    };
    assert!(matches!(
        &blocks[0].kind,
        BlockKind::Heading { level: 1, .. }
    ));
    assert!(matches!(&blocks[1].kind, BlockKind::Bulleted(t) if t.to_plain() == "Salt the water"));
}

#[test]
fn turn_into_and_delete_change_the_page() {
    let mut rt = runtime();
    rt.state.turn_into("h-t3", "heading_2", 0.0);
    rt.state.delete_block("h-q");
    rt.frame(1.0 / 60.0);
    let doc = rt.state.docs.get("home").expect("home is open");
    let notion::Body::Page { blocks, .. } = &doc.body else {
        panic!("home is a page")
    };
    assert!(blocks.iter().any(|b| matches!(&b.kind, BlockKind::Heading { level: 2, text, .. } if text.to_plain().starts_with("Reply to the thread"))));
    assert!(!blocks.iter().any(|b| b.id == "h-q"));
}

#[test]
fn new_page_opens_with_its_title_ready_and_lands_in_the_tree() {
    let mut rt = runtime();
    tap(&mut rt, "nav-journal");
    press(&mut rt, Key::Command('n'), true);
    assert!(rt.state.title_edit.is_some(), "the title is ready to type");
    rt.paste("December 11");
    settle(&mut rt);
    press(&mut rt, Key::Enter, false);
    let id = rt.state.current.clone().expect("the new page is open");
    assert_eq!(
        rt.state.item(&id).map(|i| i.title.as_str()),
        Some("December 11")
    );
    assert!(
        rt.find(&format!("nav-{id}")).is_some(),
        "the sidebar shows it under Journal"
    );
}

#[test]
fn trash_asks_first_then_removes_the_page_and_its_subpages() {
    let mut rt = runtime();
    tap(&mut rt, "nav-trip");
    tap(&mut rt, "more");
    tap(&mut rt, "page-menu-item-page-trash");
    assert_eq!(rt.state.confirm_trash.as_deref(), Some("trip"));
    tap(&mut rt, "trash-confirm");
    assert!(rt.state.item("trip").is_none());
    assert!(rt.state.item("trip-packing").is_none());
    assert_ne!(rt.state.current.as_deref(), Some("trip"));
}

#[test]
fn the_database_filters_and_sorts() {
    let rows = match demo::doc("roadmap").map(|d| d.body) {
        Some(notion::Body::Database { rows, .. }) => rows,
        _ => panic!("roadmap is a database"),
    };
    let names = |v: Vec<&notion::Row>| v.iter().map(|r| r.title.clone()).collect::<Vec<_>>();
    assert_eq!(
        names(database::visible_rows(&rows, "progress", None)),
        ["Offline cache", "Inline editing"]
    );
    let by_due = names(database::visible_rows(&rows, "", Some((3, true))));
    assert_eq!(
        by_due.first().map(String::as_str),
        Some("Image blocks"),
        "an empty date sorts first"
    );
    assert_eq!(
        by_due.last().map(String::as_str),
        Some("Database filters"),
        "Jan 8, 2027 is after Dec 20, 2026"
    );
}

fn home_comments(rt: &Runtime<App>) -> Vec<notion::Comment> {
    match rt.state.comments.get("home") {
        Some(Comments::Ready(list)) => list.clone(),
        _ => panic!("comments are loaded"),
    }
}

#[test]
fn your_own_comments_edit_and_delete_from_their_menu() {
    let mut rt = runtime();
    tap(&mut rt, "comments-toggle");
    let (x, y) = rt.find("comment-c1").expect("c1");
    rt.pointer_move(x, y);
    settle(&mut rt);
    assert!(
        rt.find("comment-actions").is_none(),
        "someone else's comment has no menu"
    );
    let (x, y) = rt.find("comment-c2").expect("c2");
    rt.pointer_move(x, y);
    settle(&mut rt);
    tap(&mut rt, "comment-actions");
    tap(&mut rt, "comment-menu-c2-item-comment-edit");
    assert!(rt.state.comment_edit.is_some());
    press(&mut rt, Key::Command('a'), true);
    rt.paste("Friday for all three.");
    settle(&mut rt);
    press(&mut rt, Key::Enter, false);
    assert!(rt.state.comment_edit.is_none());
    let c2 = home_comments(&rt)
        .into_iter()
        .find(|c| c.id == "c2")
        .expect("c2");
    assert_eq!(c2.text.to_plain(), "Friday for all three.");
    let (x, y) = rt.find("comment-c2").expect("c2");
    rt.pointer_move(x, y);
    settle(&mut rt);
    tap(&mut rt, "comment-actions");
    tap(&mut rt, "comment-menu-c2-item-comment-delete");
    assert!(home_comments(&rt).iter().all(|c| c.id != "c2"));
}

#[test]
fn comments_show_and_a_new_one_is_added() {
    let mut rt = runtime();
    tap(&mut rt, "comments-toggle");
    assert!(rt.state.comments_pane.is_open());
    assert!(rt.find("comment-c1").is_some());
    tap(&mut rt, "comment-draft");
    rt.paste("Looks good");
    settle(&mut rt);
    press(&mut rt, Key::Enter, false);
    match rt.state.comments.get("home") {
        Some(Comments::Ready(list)) => assert_eq!(
            list.last().map(|c| c.text.to_plain()).as_deref(),
            Some("Looks good")
        ),
        _ => panic!("comments are loaded"),
    }
}

/// Every write against the real API, on a page made for the test and moved to the trash after.
/// Comments on a block against Notion: `cargo test live_writes -- --ignored`.
#[test]
#[ignore = "talks to Notion"]
fn live_writes_block_comments() {
    use notion::{Client, NewBlock};
    let c = Client::new(App::token().expect("NOTION_TOKEN"));
    let host = c
        .workspace()
        .expect("the workspace loads")
        .into_iter()
        .find(|i| i.kind == Kind::Page && i.parent == Parent::Workspace)
        .expect("a top-level page to write under");
    let page = c
        .create_page(
            &Parent::Page(host.id.clone()),
            "title",
            "Runtion block comment test",
        )
        .expect("a page is made");
    let _scratch = Scratch(&c, page.id.clone());
    let result = (|| -> Result<(), String> {
        let line = c.append(&page.id, &NewBlock::paragraph("A line to talk about"), None)?;
        let made = c.add_comment(&line.id, "On the line", true)?;
        let on_block = c.comments(&line.id)?;
        assert_eq!(on_block.len(), 1);
        assert_eq!(on_block[0].text.to_plain(), "On the line");
        assert!(
            c.comments(&page.id)?.is_empty(),
            "the page's own list leaves it out"
        );
        c.delete_comment(&made.id)?;
        assert!(c.comments(&line.id)?.is_empty(), "and it can go");
        Ok(())
    })();
    c.trash(&page.id, Kind::Page)
        .expect("the test page goes to the trash");
    result.expect("block comments land");
}

/// Mentions from the "@" menu against Notion: `cargo test live_writes -- --ignored`.
#[test]
#[ignore = "talks to Notion"]
fn live_writes_mentions() {
    use notion::{Atom, Client, NewBlock, Run, Text};
    let c = Client::new(App::token().expect("NOTION_TOKEN"));
    let host = c
        .workspace()
        .expect("the workspace loads")
        .into_iter()
        .find(|i| i.kind == Kind::Page && i.parent == Parent::Workspace)
        .expect("a top-level page to write under");
    let page = c
        .create_page(
            &Parent::Page(host.id.clone()),
            "title",
            "Runtion mention test",
        )
        .expect("a page is made");
    let _scratch = Scratch(&c, page.id.clone());
    let people = c.people();
    eprintln!("people: {:?}", people.as_ref().map(Vec::len));
    let result = (|| -> Result<(), String> {
        let mention = |json: serde_json::Value, label: &str| Run {
            text: label.to_owned(),
            atom: Some(Atom::Mention(json)),
            ..Run::default()
        };
        let mut runs = vec![
            Run {
                text: "See ".into(),
                ..Run::default()
            },
            mention(
                serde_json::json!({ "type": "page", "page": { "id": host.id } }),
                &host.title,
            ),
            mention(
                serde_json::json!({ "type": "date", "date": { "start": "2026-12-24" } }),
                "Dec 24, 2026",
            ),
        ];
        let mut want = vec!["page", "date"];
        if let Some((id, name)) = people.as_ref().ok().and_then(|p| p.first()) {
            runs.push(mention(
                serde_json::json!({ "type": "user", "user": { "id": id } }),
                &format!("@{name}"),
            ));
            want.push("user");
        }
        c.append(&page.id, &NewBlock::of_kind("paragraph", Text(runs)), None)?;
        let notion::Body::Page { blocks, .. } = c.open(&page.id, Kind::Page)?.body else {
            return Err("not a page".into());
        };
        let got: Vec<String> = blocks[0]
            .kind
            .text()
            .map(|t| {
                t.0.iter()
                    .filter_map(|r| match &r.atom {
                        Some(Atom::Mention(m)) => m["type"].as_str().map(str::to_owned),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        assert_eq!(got, want);
        Ok(())
    })();
    c.trash(&page.id, Kind::Page)
        .expect("the test page goes to the trash");
    result.expect("mentions land");
}

/// Simple tables against Notion: `cargo test live_writes -- --ignored`.
#[test]
#[ignore = "talks to Notion"]
fn live_writes_table() {
    use notion::{Client, NewBlock, Place, Text};
    let c = Client::new(App::token().expect("NOTION_TOKEN"));
    let host = c
        .workspace()
        .expect("the workspace loads")
        .into_iter()
        .find(|i| i.kind == Kind::Page && i.parent == Parent::Workspace)
        .expect("a top-level page to write under");
    let page = c
        .create_page(
            &Parent::Page(host.id.clone()),
            "title",
            "Runtion table test",
        )
        .expect("a page is made");
    let _scratch = Scratch(&c, page.id.clone());
    let result = (|| -> Result<(), String> {
        let cell = |t: &str| Text::plain(t).to_api();
        let table = c.append_json(
            &page.id,
            serde_json::json!([{ "type": "table", "table": {
                "table_width": 2,
                "has_column_header": true,
                "children": [
                    { "type": "table_row", "table_row": { "cells": [cell("A"), cell("B")] } },
                    { "type": "table_row", "table_row": { "cells": [cell("1"), cell("2")] } },
                ],
            } }]),
        )?;
        let rows = |c: &Client| -> Result<Vec<notion::Block>, String> {
            let notion::Body::Page { blocks, .. } = c.open(&page.id, Kind::Page)?.body else {
                return Err("not a page".into());
            };
            Ok(blocks[0].children.clone())
        };
        let second = rows(&c)?[1].id.clone();
        c.patch_block(
            &second,
            &serde_json::json!({ "table_row": { "cells": [cell("1"), cell("two")] } }),
        )?;
        c.append_at(
            &table,
            &NewBlock {
                width: 2,
                ..NewBlock::of_kind("table_row", Text::default())
            },
            &Place::End,
        )?;
        let got: Vec<Vec<String>> = rows(&c)?
            .iter()
            .map(|r| match &r.kind {
                BlockKind::TableRow(cells) => cells.iter().map(Text::to_plain).collect(),
                k => vec![format!("{k:?}")],
            })
            .collect();
        assert_eq!(got, [vec!["A", "B"], vec!["1", "two"], vec!["", ""]]);
        Ok(())
    })();
    c.trash(&page.id, Kind::Page)
        .expect("the test page goes to the trash");
    result.expect("table writes land");
}

/// Takes a live test's page to Notion's trash when the test fails partway, so a failed
/// assertion doesn't leave it in the workspace.
struct Scratch<'a>(&'a notion::Client, String);

impl Drop for Scratch<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let _ = self.0.trash(&self.1, Kind::Page);
        }
    }
}

/// Uploads against Notion: `cargo test live_writes -- --ignored`.
#[test]
#[ignore = "talks to Notion"]
fn live_writes_files() {
    use notion::{Client, NewBlock, Text};
    const PNG: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
        0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8,
        0xcf, 0xc0, 0xf0, 0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0x00, 0x00,
        0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];
    let c = Client::new(App::token().expect("NOTION_TOKEN"));
    let host = c
        .workspace()
        .expect("the workspace loads")
        .into_iter()
        .find(|i| i.kind == Kind::Page && i.parent == Parent::Workspace)
        .expect("a top-level page to write under");
    let page = c
        .create_page(
            &Parent::Page(host.id.clone()),
            "title",
            "Runtion upload test",
        )
        .expect("a page is made");
    let _scratch = Scratch(&c, page.id.clone());
    let result = (|| -> Result<(), String> {
        for (name, bytes) in [
            ("dot.png", PNG),
            ("notes.txt", b"Runtion upload test".as_slice()),
            ("plan.pdf", b"%PDF-1.4\n%%EOF\n".as_slice()),
        ] {
            let (kind, mime) = paste::file_kind(name);
            let up = c.upload(name, mime, bytes)?;
            c.append(
                &page.id,
                &NewBlock {
                    upload: Some(up),
                    name: Some(name.to_owned()),
                    ..NewBlock::of_kind(kind, Text::default())
                },
                None,
            )?;
        }
        let notion::Body::Page { blocks, .. } = c.open(&page.id, Kind::Page)?.body else {
            return Err("not a page".into());
        };
        let got: Vec<String> = blocks
            .iter()
            .map(|b| match &b.kind {
                BlockKind::Image { url, .. } if !url.is_empty() => "image".to_owned(),
                BlockKind::Link { label, kind, url } if !url.is_empty() => {
                    format!("{kind} {label}")
                }
                k => format!("{k:?}"),
            })
            .collect();
        assert_eq!(got, ["image", "file notes.txt", "pdf plan.pdf"]);
        Ok(())
    })();
    c.trash(&page.id, Kind::Page)
        .expect("the test page goes to the trash");
    result.expect("uploads land");
}

/// Code and equation blocks against Notion: `cargo test live_writes -- --ignored`.
#[test]
#[ignore = "talks to Notion"]
fn live_writes_code() {
    use notion::{Client, NewBlock, Text};
    let c = Client::new(App::token().expect("NOTION_TOKEN"));
    let host = c
        .workspace()
        .expect("the workspace loads")
        .into_iter()
        .find(|i| i.kind == Kind::Page && i.parent == Parent::Workspace)
        .expect("a top-level page to write under");
    let page = c
        .create_page(&Parent::Page(host.id.clone()), "title", "Runtion code test")
        .expect("a page is made");
    let _scratch = Scratch(&c, page.id.clone());
    let result = (|| -> Result<(), String> {
        let code = c.append(
            &page.id,
            &NewBlock {
                language: Some("plain text".into()),
                ..NewBlock::of_kind("code", Text::default())
            },
            None,
        )?;
        let eq = c.append(
            &page.id,
            &NewBlock::of_kind("equation", Text::default()),
            None,
        )?;
        c.patch_block(
            &code.id,
            &serde_json::json!({ "code": {
                "rich_text": Text::plain("print(1)\n  print(2)").to_api(),
                "language": "python",
            } }),
        )?;
        c.patch_block(
            &eq.id,
            &serde_json::json!({ "equation": { "expression": "x^2" } }),
        )?;
        let notion::Body::Page { blocks, .. } = c.open(&page.id, Kind::Page)?.body else {
            return Err("not a page".into());
        };
        assert!(
            matches!(
                &blocks[0].kind,
                BlockKind::Code { code, language } if code == "print(1)\n  print(2)" && language == "python"
            ),
            "{:?}",
            blocks[0].kind
        );
        assert!(
            matches!(&blocks[1].kind, BlockKind::Equation(e) if e == "x^2"),
            "{:?}",
            blocks[1].kind
        );
        Ok(())
    })();
    c.trash(&page.id, Kind::Page)
        .expect("the test page goes to the trash");
    result.expect("code and equations land");
}

/// Property changes against a real database: `cargo test live_writes -- --ignored`.
#[test]
#[ignore = "talks to Notion"]
fn live_writes_schema() {
    use notion::{Client, PropValue};
    use schema::Change;
    let c = Client::new(App::token().expect("NOTION_TOKEN"));
    let host = c
        .workspace()
        .expect("the workspace loads")
        .into_iter()
        .find(|i| i.kind == Kind::Page && i.parent == Parent::Workspace)
        .expect("a top-level page to write under");
    let page = c
        .create_page(
            &Parent::Page(host.id.clone()),
            "title",
            "Runtion schema test",
        )
        .expect("a page is made");
    let _scratch = Scratch(&c, page.id.clone());
    let result = (|| -> Result<(), String> {
        let db = c.create_database(
            &page.id,
            "Schema test",
            serde_json::json!({
                "Name": { "title": {} },
                "Notes": { "rich_text": {} },
                "Tag": { "select": { "options": [{ "name": "A" }] } },
            }),
        )?;
        let columns = |c: &Client| -> Result<Vec<notion::Column>, String> {
            match c.open(&db, Kind::Database)?.body {
                notion::Body::Database { columns, views, .. } => {
                    for v in &views {
                        for id in v.shown.iter().chain(&v.hidden) {
                            assert!(
                                columns.iter().any(|c| &c.id == id),
                                "view property {id:?} names a column"
                            );
                        }
                    }
                    Ok(columns)
                }
                _ => Err("not a database".into()),
            }
        };
        let source = match c.open(&db, Kind::Database)?.body {
            notion::Body::Database { source, .. } => source,
            _ => return Err("not a database".into()),
        };
        let change = |c: &Client, change: Change| -> Result<Vec<notion::Column>, String> {
            let props = change.to_json(&columns(c)?).ok_or("no such column")?;
            c.update_schema(&source, &props)?;
            columns(c)
        };
        let at = |cols: &[notion::Column], name: &str| cols.iter().position(|c| c.name == name);
        let cols = columns(&c)?;
        assert!(
            cols.iter().all(|c| !c.id.contains('%')),
            "IDs read as views name them"
        );
        let notes = at(&cols, "Notes").ok_or("Notes")?;
        let cols = change(
            &c,
            Change::Rename {
                column: notes,
                name: "Details".into(),
            },
        )?;
        assert!(at(&cols, "Details").is_some() && at(&cols, "Notes").is_none());
        let cols = change(
            &c,
            Change::Add {
                name: "Points".into(),
                kind: "number".into(),
            },
        )?;
        let points = at(&cols, "Points").ok_or("Points was added")?;
        assert_eq!(cols[points].kind, "number");
        let details = at(&cols, "Details").ok_or("Details")?;
        let cols = change(
            &c,
            Change::Retype {
                column: details,
                kind: "multi_select".into(),
            },
        )?;
        assert_eq!(
            cols[at(&cols, "Details").ok_or("Details")?].kind,
            "multi_select"
        );
        let points = at(&cols, "Points").ok_or("Points")?;
        let cols = change(&c, Change::Delete { column: points })?;
        assert!(at(&cols, "Points").is_none(), "Points is gone");

        let row = c.create_page(&Parent::Database(db.clone()), "Name", "A row")?;
        c.set_prop(
            &row.id,
            "Tag",
            "select",
            &PropValue::Choose(Some("Fresh".into())),
        )?;
        let cols = columns(&c)?;
        let tag = &cols[at(&cols, "Tag").ok_or("Tag")?];
        assert!(
            tag.options.iter().any(|(o, _)| o == "Fresh"),
            "a row taking a new option adds it to the property"
        );

        let doc = c.inline_database(&db)?.ok_or("it reads as inline")?;
        assert!(
            matches!(&doc.body, notion::Body::Database { rows, inline: true, .. } if rows.len() == 1)
        );
        let notion::Body::Page { blocks, .. } = c.open(&page.id, Kind::Page)?.body else {
            return Err("not a page".into());
        };
        assert!(
            blocks
                .iter()
                .any(|b| b.id == db && matches!(b.kind, notion::BlockKind::ChildDatabase(_))),
            "the page's block for it has the database's ID"
        );
        Ok(())
    })();
    c.trash(&page.id, Kind::Page)
        .expect("the test page goes to the trash");
    result.expect("every schema change lands");
}

/// `NOTION_TOKEN=… cargo test live_writes -- --ignored --nocapture`
#[test]
#[ignore = "talks to Notion"]
fn live_writes_round_trip() {
    use notion::{Client, NewBlock};
    let token = App::token().expect("NOTION_TOKEN");
    let c = Client::new(token);
    let me = c.me().expect("the token says whose it is");
    assert!(!me.workspace_id.is_empty() && !me.workspace_name.is_empty());
    let items = c.workspace().expect("the workspace loads");
    let host = items
        .iter()
        .find(|i| i.kind == Kind::Page && i.parent == Parent::Workspace)
        .expect("a top-level page to write under");
    let page = c
        .create_page(
            &Parent::Page(host.id.clone()),
            "title",
            "Runtion write test",
        )
        .expect("a page is made");
    let _scratch = Scratch(&c, page.id.clone());
    let result = (|| -> Result<(), String> {
        let h = c.append(&page.id, &NewBlock::from_markdown("# Heading"), None)?;
        let todo = c.append(&page.id, &NewBlock::from_markdown("[] A to-do"), None)?;
        let mid = c.append(&page.id, &NewBlock::paragraph("Between"), Some(&h.id))?;
        c.set_checked(&todo.id, true)?;
        c.set_text(
            &mid.id,
            "paragraph",
            &notion::Text::plain("Between, edited"),
        )?;
        let quote = c.append(
            &page.id,
            &NewBlock::of_kind("quote", notion::Text::plain("Between, edited")),
            Some(&mid.id),
        )?;
        c.delete_block(&mid.id)?;
        c.set_title(&page.id, Kind::Page, "title", "Runtion write test, renamed")?;
        let gallery = crate::style::cover_url("gradients_2.png");
        c.set_cover(&page.id, Kind::Page, Some(&gallery))?;
        let doc = c.open(&page.id, Kind::Page)?;
        let notion::Body::Page { blocks, .. } = &doc.body else {
            return Err("not a page".into());
        };
        let kinds: Vec<&str> = blocks.iter().filter_map(|b| b.kind.api_name()).collect();
        eprintln!("blocks: {kinds:?}, title: {}", doc.title);
        assert_eq!(doc.title, "Runtion write test, renamed");
        assert_eq!(
            doc.cover.as_deref(),
            Some(gallery.as_str()),
            "the cover sticks"
        );
        assert_eq!(
            c.edited_at(&page.id, Kind::Page)?,
            doc.edited,
            "a page reads as unchanged until it changes"
        );
        assert_eq!(kinds, ["heading_1", "quote", "to_do"]);
        c.restore_block(&mid.id)?;
        let doc = c.open(&page.id, Kind::Page)?;
        let notion::Body::Page { blocks, .. } = &doc.body else {
            return Err("not a page".into());
        };
        let ids: Vec<&str> = blocks.iter().map(|b| b.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                h.id.as_str(),
                quote.id.as_str(),
                todo.id.as_str(),
                mid.id.as_str()
            ],
            "Notion brings a block out of the trash at the end, which is why undo writes it again"
        );
        c.delete_block(&mid.id)?;

        for kind in ["divider", "table_of_contents"] {
            c.append(
                &page.id,
                &NewBlock::of_kind(kind, notion::Text::default()),
                None,
            )?;
        }
        let first = c.append_at(
            &page.id,
            &NewBlock::paragraph("First"),
            &notion::Place::Start,
        )?;
        const PIXEL: &[u8] = &[
            0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0, 0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x89, 0x99,
            0x3d, 0x1d, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
        ];
        let up = c.upload("pixel.png", "image/png", PIXEL)?;
        let pic = c.append_at(
            &page.id,
            &NewBlock {
                upload: Some(up),
                ..NewBlock::of_kind("image", notion::Text::default())
            },
            &notion::Place::End,
        )?;
        assert!(
            matches!(&pic.kind, BlockKind::Image { url, .. } if !url.is_empty()),
            "an uploaded image shows from Notion's copy: {:?}",
            pic.kind
        );
        let styled = c.append(&page.id, &NewBlock::paragraph("Styled"), None)?;
        let run = |text: &str| notion::Run {
            text: text.into(),
            ..notion::Run::default()
        };
        let sent = notion::Text(vec![
            notion::Run {
                bold: true,
                ..run("Bold")
            },
            run(" and "),
            notion::Run {
                href: Some("https://example.com/".into()),
                ..run("a link")
            },
            run(", "),
            notion::Run {
                color: Some(notion::Tint::Red),
                code: true,
                ..run("red code")
            },
            run(" by "),
            notion::Run {
                atom: Some(notion::Atom::Mention(serde_json::json!({
                    "type": "page", "page": { "id": host.id }
                }))),
                ..run(&host.title)
            },
            run(" on "),
            notion::Run {
                atom: Some(notion::Atom::Mention(serde_json::json!({
                    "type": "date", "date": { "start": "2026-12-11" }
                }))),
                ..run("2026-12-11")
            },
        ]);
        c.set_text(&styled.id, "paragraph", &sent)?;
        let doc = c.open(&page.id, Kind::Page)?;
        let notion::Body::Page { blocks, .. } = &doc.body else {
            return Err("not a page".into());
        };
        let got = blocks
            .iter()
            .find(|b| b.id == styled.id)
            .and_then(|b| b.kind.text())
            .ok_or("the styled block is there")?;
        eprintln!("styled: {got:?}");
        assert_eq!(
            blocks[0].id, first.id,
            "a block put at the start leads the page"
        );
        let find = |text: &str| got.0.iter().find(|r| r.text == text);
        assert!(find("Bold").is_some_and(|r| r.bold));
        assert!(find("a link").is_some_and(|r| r.href.as_deref() == Some("https://example.com/")));
        assert!(find("red code").is_some_and(|r| r.code && r.color == Some(notion::Tint::Red)));
        let atoms: Vec<&notion::Atom> = got.0.iter().filter_map(|r| r.atom.as_ref()).collect();
        assert_eq!(
            atoms,
            sent.0
                .iter()
                .filter_map(|r| r.atom.as_ref())
                .collect::<Vec<_>>()
        );
        assert!(got.is_editable());
        assert!(blocks.iter().any(|b| b.id == quote.id));
        assert!(blocks.iter().any(
            |b| b.id == todo.id && matches!(b.kind, BlockKind::Todo { checked: true, .. })
        ));
        let nested = c.append(&todo.id, &NewBlock::paragraph("Nested"), None)?;
        let doc = c.open(&page.id, Kind::Page)?;
        let notion::Body::Page { blocks, .. } = &doc.body else {
            return Err("not a page".into());
        };
        assert!(
            blocks
                .iter()
                .find(|b| b.id == todo.id)
                .is_some_and(|t| t.children.iter().any(|b| b.id == nested.id)),
            "a block appended to a to-do sits inside it"
        );
        let inner = c.create_page(&Parent::Page(host.id.clone()), "title", "Runtion move test")?;
        c.move_page(&inner.id, &page.id)?;
        assert_eq!(
            c.parent_of(&inner.id)?,
            Parent::Page(page.id.clone()),
            "the page moved inside"
        );
        match c.add_comment(&page.id, "From the test", false) {
            Ok(made) => {
                let listed = c.comments(&page.id)?;
                eprintln!("comments: {} on the page", listed.len());
                assert!(
                    listed.iter().any(|x| x.id == made.id && x.mine),
                    "the integration's own comment reads as its own"
                );
                c.update_comment(&made.id, &notion::Text::plain("From the test, edited"))?;
                let listed = c.comments(&page.id)?;
                assert!(
                    listed
                        .iter()
                        .any(|x| x.id == made.id && x.text.to_plain() == "From the test, edited")
                );
                c.delete_comment(&made.id)?;
                assert!(c.comments(&page.id)?.iter().all(|x| x.id != made.id));
            }
            Err(e) => eprintln!("comments unavailable: {e}"),
        }
        Ok(())
    })();
    c.trash(&page.id, Kind::Page)
        .expect("the test page goes to the trash");
    result.expect("every write lands");

    // Icons, restore, and properties on a row made in the first database with editable columns.
    c.restore(&page.id, Kind::Page)
        .expect("the page comes back from the trash");
    c.set_icon(&page.id, Kind::Page, Some("🦀"))
        .expect("the icon is set");
    c.trash(&page.id, Kind::Page).expect("and goes again");
    // Every saved view of every database reads its own rows through Notion's query.
    for i in items.iter().filter(|i| i.kind == Kind::Database).take(3) {
        let Ok(doc) = c.open(&i.id, Kind::Database) else {
            continue;
        };
        if let notion::Body::Database {
            columns,
            views,
            source,
            ..
        } = &doc.body
        {
            eprintln!("{}: {} views", doc.title, views.len());
            for v in views {
                let rows = c.view_rows(source, columns, v.filter.as_ref(), v.sorts.as_ref());
                assert!(
                    rows.is_ok(),
                    "view {} ({}): {:?}",
                    v.name,
                    v.layout,
                    rows.err()
                );
            }
        }
    }
    let db = items
        .iter()
        .filter(|i| i.kind == Kind::Database)
        .find_map(|i| match c.open(&i.id, Kind::Database).ok()?.body {
            notion::Body::Database { columns, .. } if columns.iter().any(|col| col.editable()) => {
                Some((i.id.clone(), columns))
            }
            _ => None,
        });
    let Some((db, columns)) = db else {
        eprintln!("no database with editable columns to try properties on");
        return;
    };
    let title = columns
        .iter()
        .find(|col| col.kind == "title")
        .map(|col| col.name.clone())
        .unwrap_or_default();
    let row = c
        .create_page(&Parent::Database(db), &title, "Runtion property test")
        .expect("a row is made");
    let props = (|| -> Result<Vec<String>, String> {
        let mut done = Vec::new();
        for col in columns.iter().filter(|col| col.editable()) {
            let value = match col.kind.as_str() {
                "checkbox" => notion::PropValue::Check(true),
                "select" | "status" => {
                    notion::PropValue::Choose(col.options.first().map(|o| o.0.clone()))
                }
                "multi_select" => notion::PropValue::Many(
                    col.options.iter().take(1).map(|o| o.0.clone()).collect(),
                ),
                "date" => notion::PropValue::Text("2026-12-24".into()),
                "number" => notion::PropValue::Text("42".into()),
                "url" => notion::PropValue::Text("https://example.com".into()),
                "email" => notion::PropValue::Text("test@example.com".into()),
                "phone_number" => notion::PropValue::Text("+45 12 34 56 78".into()),
                _ => notion::PropValue::Text("Written by the test".into()),
            };
            if matches!(&value, notion::PropValue::Choose(None)) {
                continue;
            }
            c.set_prop(&row.id, &col.name, &col.kind, &value)?;
            done.push(format!("{} ({})", col.name, col.kind));
        }
        Ok(done)
    })();
    c.trash(&row.id, Kind::Page)
        .expect("the test row goes to the trash");
    eprintln!(
        "properties written: {:?}",
        props.expect("every property write lands")
    );
}

#[test]
fn row_properties_change_in_place_and_in_the_table() {
    let mut rt = runtime();
    tap(&mut rt, "nav-roadmap");
    tap(&mut rt, "row-r4");
    tap(&mut rt, "choose-Status");
    assert_eq!(rt.state.menu, Some(MenuAt::Prop("Status".into())));
    tap(&mut rt, "opt-Done");
    let row_cell =
        |rt: &Runtime<App>, ci: usize| match rt.state.docs.get("roadmap").map(|d| &d.body) {
            Some(notion::Body::Database { rows, .. }) => rows
                .iter()
                .find(|r| r.id == "r4")
                .and_then(|r| r.cells.get(ci))
                .cloned()
                .expect("the row"),
            _ => panic!("roadmap is loaded"),
        };
    assert_eq!(
        row_cell(&rt, 1).text,
        "Done",
        "the table shows the new status"
    );
    assert_eq!(row_cell(&rt, 1).tint, Some(notion::Tint::Green));

    tap(&mut rt, "toggle-Shipped");
    assert_eq!(row_cell(&rt, 4).check, Some(true));

    tap(&mut rt, "edit-Due");
    assert!(rt.state.prop_edit.is_some());
    rt.paste("2027-02-01");
    settle(&mut rt);
    press(&mut rt, Key::Enter, false);
    assert_eq!(row_cell(&rt, 3).text, "Feb 1, 2027");
}

#[test]
fn a_bad_date_is_refused_with_a_reason() {
    let mut rt = runtime();
    tap(&mut rt, "nav-roadmap");
    tap(&mut rt, "row-r5");
    tap(&mut rt, "edit-Due");
    rt.paste("next friday");
    settle(&mut rt);
    press(&mut rt, Key::Enter, false);
    assert!(
        rt.state
            .notice
            .as_ref()
            .is_some_and(|(m, _)| m.contains("YYYY-MM-DD"))
    );
}

#[test]
fn table_checkboxes_tick_without_opening_the_row() {
    let mut rt = app(AppSpec {
        init: App::demo,
        setup: None,
        ..spec()
    })
    .headless_runtime((1700.0, 900.0), Env::new(true, 2.0));
    rt.frame(0.0);
    settle(&mut rt);
    tap(&mut rt, "nav-roadmap");
    tap(&mut rt, "row-r2/c4/tick");
    assert_eq!(rt.state.current.as_deref(), Some("roadmap"));
    let on = match rt.state.docs.get("roadmap").map(|d| &d.body) {
        Some(notion::Body::Database { rows, .. }) => rows
            .iter()
            .find(|r| r.id == "r2")
            .and_then(|r| r.cells[4].check),
        _ => None,
    };
    assert_eq!(on, Some(true));
}

#[test]
fn the_board_groups_rows_by_status() {
    let mut rt = runtime();
    tap(&mut rt, "nav-roadmap");
    rt.state.db.board = true;
    tap(&mut rt, "db-filter-input");
    settle(&mut rt);
    assert!(rt.find("lane-In progress").is_some());
    assert!(rt.find("lane-Done/card-r1").is_some());
    tap(&mut rt, "card-r3");
    assert_eq!(rt.state.current.as_deref(), Some("r3"));
}

#[test]
fn the_icon_picker_sets_and_removes_the_icon() {
    let mut rt = runtime();
    tap(&mut rt, "doc-icon");
    assert_eq!(rt.state.menu, Some(MenuAt::Icon));
    type_text(&mut rt, "crab");
    let crab = rt
        .elements()
        .into_iter()
        .find(|e| e.role == "option" && e.label.as_deref() == Some("crab"))
        .expect("the search finds the crab");
    let (x, y) = (
        crab.rect[0] + crab.rect[2] / 2.0,
        crab.rect[1] + crab.rect[3] / 2.0,
    );
    rt.pointer_move(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_down(x, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(x, y);
    settle(&mut rt);
    assert_eq!(
        rt.state.item("home").map(|i| i.icon.clone()),
        Some(notion::Icon::Emoji("🦀".into()))
    );
    tap(&mut rt, "more");
    tap(&mut rt, "page-menu-item-page-remove-icon");
    assert_eq!(
        rt.state.docs.get("home").map(|d| d.icon.clone()),
        Some(notion::Icon::None)
    );
    assert!(rt.find("add-icon").is_some());
}

#[test]
fn undo_brings_a_trashed_page_back() {
    let mut rt = runtime();
    tap(&mut rt, "nav-trip");
    tap(&mut rt, "more");
    tap(&mut rt, "page-menu-item-page-trash");
    tap(&mut rt, "trash-confirm");
    assert!(rt.state.item("trip").is_none());
    tap(&mut rt, "undo");
    assert!(rt.state.item("trip").is_some());
    assert!(
        rt.state.item("trip-packing").is_some(),
        "its sub-pages come back too"
    );
    assert_eq!(rt.state.current.as_deref(), Some("trip"));
}

#[test]
fn links_to_pages_and_the_table_of_contents_work() {
    let mut rt = runtime();
    tap(&mut rt, "nav-reading");
    assert!(
        rt.find("toc-rl-h").is_some(),
        "the table of contents lists the heading"
    );
    tap(&mut rt, "nav-trip");
    tap(&mut rt, "b-tr-link");
    assert_eq!(rt.state.current.as_deref(), Some("trip-packing"));
}

#[test]
fn connect_opens_from_the_sidebar_and_checks_the_token_shape() {
    let mut rt = runtime();
    tap(&mut rt, "connect-row");
    assert!(rt.state.connect.is_some());
    assert!(
        rt.state
            .connect
            .as_ref()
            .is_some_and(|c| c.edit.is_secure()),
        "the secret is hidden while typed"
    );
    tap(&mut rt, "connect-submit");
    assert!(
        rt.state
            .connect
            .as_ref()
            .and_then(|c| c.error.as_deref())
            .is_some_and(|e| e.contains("Paste"))
    );
    tap(&mut rt, "connect-token");
    rt.paste("hunter2");
    settle(&mut rt);
    tap(&mut rt, "connect-submit");
    assert!(
        rt.state
            .connect
            .as_ref()
            .and_then(|c| c.error.as_deref())
            .is_some_and(|e| e.contains("ntn_"))
    );
    tap(&mut rt, "connect-cancel");
    assert!(rt.state.connect.is_none());
}

#[test]
fn the_demo_account_menu_offers_connect() {
    let mut rt = runtime();
    tap(&mut rt, "user");
    tap(&mut rt, "user-menu-item-menu-connect");
    assert!(rt.state.connect.is_some());
}
