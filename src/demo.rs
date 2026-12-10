//! A small built-in workspace: what the app shows without a token, and what scenes and tests
//! render, so every render is the same on every machine.

use crate::notion::{
    Block, BlockKind as K, Body, Cell, Column, Comment, Doc, Icon, Item, Kind, Parent, Row, Run,
    Text, Tint,
};

fn item(id: &str, kind: Kind, title: &str, icon: Option<&str>, parent: Parent) -> Item {
    Item {
        id: id.into(),
        kind,
        title: title.into(),
        icon: icon.map_or(Icon::None, |e| Icon::Emoji(e.into())),
        parent,
        url: format!("https://www.notion.so/{}", id.replace('-', "")),
    }
}

pub fn items() -> Vec<Item> {
    use Kind::{Database as D, Page as P};
    let top = || Parent::Workspace;
    let under = |p: &str| Parent::Page(p.into());
    let mut v = vec![
        item("home", P, "Home", Some("🏡"), top()),
        item("roadmap", D, "Roadmap", Some("🚘"), top()),
        item("reading", P, "Reading list", Some("📚"), top()),
        item("journal", P, "Journal", Some("📓"), top()),
        item("journal-dec-10", P, "December 10", None, under("journal")),
        item("journal-dec-09", P, "December 9", None, under("journal")),
        item("trip", P, "Trip to Lisbon", Some("✈️"), top()),
        item("trip-packing", P, "Packing", Some("🎒"), under("trip")),
        item("recipes", P, "Recipes", Some("🍝"), top()),
    ];
    for (id, title) in [
        ("r1", "Native Notion client"),
        ("r2", "Offline cache"),
        ("r3", "Inline editing"),
        ("r4", "Database filters"),
        ("r5", "Image blocks"),
    ] {
        v.push(item(id, P, title, None, Parent::Database("roadmap".into())));
    }
    v
}

fn t(s: &str) -> Text {
    Text::plain(s)
}

fn runs(parts: &[(&str, &str)]) -> Text {
    Text(
        parts
            .iter()
            .map(|(style, s)| {
                let mut r = Run {
                    text: (*s).into(),
                    ..Run::default()
                };
                for flag in style.split(',') {
                    match flag {
                        "b" => r.bold = true,
                        "i" => r.italic = true,
                        "c" => r.code = true,
                        "s" => r.strike = true,
                        "u" => r.underline = true,
                        "red" => r.color = Some(Tint::Red),
                        "blue" => r.color = Some(Tint::Blue),
                        "yellow-bg" => r.background = Some(Tint::Yellow),
                        f if f.starts_with("http") => r.href = Some(f.into()),
                        _ => {}
                    }
                }
                r
            })
            .collect(),
    )
}

fn b(id: &str, kind: K) -> Block {
    Block::new(id, kind)
}

fn page(id: &str, title: &str, icon: Option<&str>, blocks: Vec<Block>) -> Doc {
    Doc {
        id: id.into(),
        title: title.into(),
        icon: icon.map_or(Icon::None, |e| Icon::Emoji(e.into())),
        url: format!("https://www.notion.so/{id}"),
        cover: None,
        title_prop: "title".into(),
        body: Body::Page {
            props: Vec::new(),
            blocks,
        },
    }
}

pub fn doc(id: &str) -> Option<Doc> {
    Some(match id {
        "home" => page(
            "home",
            "Home",
            Some("🏡"),
            vec![
                b("h-callout", K::Callout { icon: Icon::Emoji("👋".into()), text: runs(&[("", "This is Runtion, a native client for your Notion workspace. Press "), ("c", "Ctrl K"), ("", " to jump to any page.")]) }),
                b("h-h1", K::Heading { level: 1, text: t("This week"), toggle: false }),
                b("h-p1", K::Paragraph(runs(&[("", "Three things matter this week: ship the "), ("b", "first build"), ("", ", write the "), ("i", "release notes"), ("", ", and "), ("s", "rewrite the renderer"), ("", " leave the renderer alone.")]))),
                b("h-t1", K::Todo { text: t("Ship the first build"), checked: true }),
                b("h-t2", K::Todo { text: t("Write the release notes"), checked: false }),
                b("h-t3", K::Todo { text: t("Reply to the thread about the Linux build"), checked: false }),
                b("h-h2", K::Heading { level: 2, text: t("Notes"), toggle: false }),
                b("h-b1", K::Bulleted(runs(&[("", "Read pages, databases, toggles, callouts, tables and code")]))),
                b("h-b2", K::Bulleted(runs(&[("", "Tick to-dos and edit plain text in place; changes go straight to Notion")]))).with(vec![
                    b("h-b2a", K::Bulleted(t("Styled text stays read-only so nothing gets flattened"))),
                ]),
                b("h-b3", K::Bulleted(runs(&[("", "Open anything in the browser from the toolbar, or follow a "), ("https://www.notion.so", "link")]))),
                b("h-q", K::Quote(t("Make it work, make it right, make it fast."))),
                b("h-tg", K::Toggle(t("How sync works"))).with(vec![
                    b("h-tg1", K::Paragraph(t("Runtion reads what the integration can see. Share a page with the integration in Notion to see it here."))),
                ]),
                b("h-code", K::Code { code: "export NOTION_TOKEN=ntn_…\ncargo run --release".into(), language: "shell".into() }),
                b("h-div", K::Divider),
                b("reading", K::ChildPage("Reading list".into())),
                b("roadmap", K::ChildDatabase("Roadmap".into())),
            ],
        ),
        "reading" => page(
            "reading",
            "Reading list",
            Some("📚"),
            vec![
                b("rl-p", K::Paragraph(t("Books and long reads for the winter."))),
                b("rl-table", K::Table { header_row: true }).with(vec![
                    b("rl-r0", K::TableRow(vec![t("Title"), t("Author"), t("Status")])),
                    b("rl-r1", K::TableRow(vec![t("The Design of Everyday Things"), t("Don Norman"), t("Reading")])),
                    b("rl-r2", K::TableRow(vec![t("A Philosophy of Software Design"), t("John Ousterhout"), t("Done")])),
                    b("rl-r3", K::TableRow(vec![t("Kristin Lavransdatter"), t("Sigrid Undset"), t("Next")])),
                ]),
                b("rl-n1", K::Numbered(t("Finish the chapter on affordances"))),
                b("rl-n2", K::Numbered(t("Write down three ideas worth stealing"))),
                b("rl-n3", K::Numbered(t("Lend it to someone"))),
            ],
        ),
        "journal" => page("journal", "Journal", Some("📓"), vec![b("j-p", K::Paragraph(t("One page a day, written before lunch.")))]),
        "journal-dec-10" => page("journal-dec-10", "December 10", None, vec![b("j10-p", K::Paragraph(t("Snow on the bikes this morning. Rewrote the sidebar twice and kept the second one.")))]),
        "journal-dec-09" => page("journal-dec-09", "December 9", None, vec![b("j9-p", K::Paragraph(t("Long walk, short list.")))]),
        "trip" => page("trip", "Trip to Lisbon", Some("✈️"), vec![
            b("tr-h", K::Heading { level: 2, text: t("Plan"), toggle: false }),
            b("tr-1", K::Bulleted(t("Fly out Friday morning"))),
            b("tr-2", K::Bulleted(t("Pastéis de nata in Belém, then the tram up to Alfama"))),
            b("tr-3", K::Bulleted(t("Æblekage for the hosts — bring it from home"))),
        ]),
        "trip-packing" => page("trip-packing", "Packing", Some("🎒"), vec![
            b("pk-1", K::Todo { text: t("Passport"), checked: true }),
            b("pk-2", K::Todo { text: t("Charger"), checked: false }),
            b("pk-3", K::Todo { text: t("Rain jacket"), checked: false }),
        ]),
        "recipes" => page("recipes", "Recipes", Some("🍝"), Vec::new()),
        "roadmap" => Doc {
            id: "roadmap".into(),
            title: "Roadmap".into(),
            icon: Icon::Emoji("🚘".into()),
            url: "https://www.notion.so/roadmap".into(),
            cover: None,
            title_prop: "title".into(),
            body: Body::Database {
                columns: vec![
                    Column { name: "Name".into(), kind: "title".into() },
                    Column { name: "Status".into(), kind: "status".into() },
                    Column { name: "Owner".into(), kind: "people".into() },
                    Column { name: "Due".into(), kind: "date".into() },
                ],
                rows: [
                    ("r1", "Native Notion client", "Done", "Lasse", "Dec 10, 2026"),
                    ("r2", "Offline cache", "In progress", "Lasse", "Dec 18, 2026"),
                    ("r3", "Inline editing", "In progress", "Lasse", "Dec 20, 2026"),
                    ("r4", "Database filters", "Not started", "", "Jan 8, 2027"),
                    ("r5", "Image blocks", "Not started", "", ""),
                ]
                .into_iter()
                .map(|(id, name, status, owner, due)| Row {
                    id: id.into(),
                    title: name.into(),
                    icon: Icon::None,
                    cells: vec![name.into(), status_cell(status), owner.into(), due.into()],
                })
                .collect(),
            },
        },
        "r1" | "r2" | "r3" | "r4" | "r5" => {
            let row = items().into_iter().find(|i| i.id == id)?;
            let mut d = page(id, &row.title, None, vec![b(&format!("{id}-p"), K::Paragraph(t("Write the plan here.")))]);
            d.body = Body::Page {
                props: vec![("Due".into(), "Dec 18, 2026".into()), ("Owner".into(), "Lasse".into()), ("Status".into(), status_cell("In progress"))],
                blocks: vec![b(&format!("{id}-p"), K::Paragraph(t("Write the plan here.")))],
            };
            d
        }
        _ => return None,
    })
}

fn status_cell(status: &str) -> Cell {
    let tint = match status {
        "Done" => Tint::Green,
        "In progress" => Tint::Blue,
        _ => Tint::Gray,
    };
    Cell {
        text: status.into(),
        tint: Some(tint),
        check: None,
    }
}

pub fn comments() -> Vec<Comment> {
    vec![
        Comment {
            id: "c1".into(),
            text: Text::plain(
                "Can we ship the Linux build first? Most of the replies asked for it.",
            ),
            when: "Dec 9, 2026".into(),
        },
        Comment {
            id: "c2".into(),
            text: Text::plain("Yes. Windows and macOS follow on Friday."),
            when: "Dec 10, 2026".into(),
        },
    ]
}
