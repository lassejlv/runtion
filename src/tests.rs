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

fn home_text(rt: &Runtime<App>, block: &str) -> notion::Text {
    let doc = rt.state.docs.get("home").expect("home is open");
    let notion::Body::Page { blocks, .. } = &doc.body else {
        panic!("home is a page")
    };
    let mut blocks = blocks.clone();
    notion::find_block_mut(&mut blocks, block)
        .and_then(|b| b.kind.text())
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
fn plain_text_edits_in_place_and_return_saves_it() {
    let mut rt = runtime();
    tap(&mut rt, "b-h-t3/text");
    assert_eq!(
        rt.state.editing.as_ref().map(|e| e.block.as_str()),
        Some("h-t3")
    );
    rt.paste(" today");
    settle(&mut rt);
    press(&mut rt, Key::Enter, false);
    assert!(rt.state.editing.is_none());
    let doc = rt.state.docs.get("home").expect("home is open");
    let notion::Body::Page { blocks, .. } = &doc.body else {
        panic!("home is a page")
    };
    let t = blocks
        .iter()
        .find(|b| b.id == "h-t3")
        .and_then(|b| b.kind.text())
        .map(notion::Text::to_plain);
    assert_eq!(
        t.as_deref(),
        Some("Reply to the thread about the Linux build today")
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
    rt.paste(" Then rest.");
    settle(&mut rt);
    press(&mut rt, Key::Enter, false);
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
    press(&mut rt, Key::Enter, false);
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
    tap(&mut rt, "menu-translucent");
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
fn return_in_a_block_opens_a_line_below_it() {
    let mut rt = runtime();
    tap(&mut rt, "b-h-t2/text");
    press(&mut rt, Key::Enter, false);
    assert_eq!(rt.state.draft_after.as_deref(), Some("h-t2"));
    rt.paste("[] Book the venue");
    settle(&mut rt);
    press(&mut rt, Key::Enter, false);
    let doc = rt.state.docs.get("home").expect("home is open");
    let notion::Body::Page { blocks, .. } = &doc.body else {
        panic!("home is a page")
    };
    let i = blocks
        .iter()
        .position(|b| b.id == "h-t2")
        .expect("the block is still there");
    assert!(
        matches!(&blocks[i + 1].kind, BlockKind::Todo { text, checked: false } if text.to_plain() == "Book the venue"),
        "a to-do lands right below"
    );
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
    rt.state.turn_into("h-t3", "heading_2");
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
    tap(&mut rt, "page-trash");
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
/// `NOTION_TOKEN=… cargo test live_writes -- --ignored --nocapture`
#[test]
#[ignore = "talks to Notion"]
fn live_writes_round_trip() {
    use notion::{Client, NewBlock};
    let token = App::token().expect("NOTION_TOKEN");
    let c = Client::new(token);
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
            &NewBlock {
                kind: "quote",
                text: "Between, edited".into(),
                checked: false,
            },
            Some(&mid.id),
        )?;
        c.delete_block(&mid.id)?;
        c.set_title(&page.id, Kind::Page, "title", "Runtion write test, renamed")?;
        let doc = c.open(&page.id, Kind::Page)?;
        let notion::Body::Page { blocks, .. } = &doc.body else {
            return Err("not a page".into());
        };
        let kinds: Vec<&str> = blocks.iter().filter_map(|b| b.kind.api_name()).collect();
        eprintln!("blocks: {kinds:?}, title: {}", doc.title);
        assert_eq!(doc.title, "Runtion write test, renamed");
        assert_eq!(kinds, ["heading_1", "quote", "to_do"]);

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
        assert!(matches!(
            blocks[2].kind,
            BlockKind::Todo { checked: true, .. }
        ));
        match c.add_comment(&page.id, "From the test") {
            Ok(_) => eprintln!("comments: {} on the page", c.comments(&page.id)?.len()),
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
    tap(&mut rt, "emoji-🦀");
    assert_eq!(
        rt.state.item("home").map(|i| i.icon.clone()),
        Some(notion::Icon::Emoji("🦀".into()))
    );
    tap(&mut rt, "doc-icon");
    tap(&mut rt, "remove-icon");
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
    tap(&mut rt, "page-trash");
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
    tap(&mut rt, "menu-connect");
    assert!(rt.state.connect.is_some());
}
