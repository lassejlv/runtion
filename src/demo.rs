//! A small built-in workspace: what the app shows without a token, and what scenes and tests
//! render, so every render is the same on every machine.

use crate::notion::{
    Atom, Block, BlockKind as K, Body, Cell, Column, Comment, Doc, Icon, Item, Kind, Parent, Row,
    Run, Text, Tint, View,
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
        item("books", D, "Books", None, under("reading")),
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
    for (id, title) in [
        ("bk1", "The Design of Everyday Things"),
        ("bk2", "A Philosophy of Software Design"),
        ("bk3", "Kristin Lavransdatter"),
    ] {
        v.push(item(id, P, title, None, Parent::Database("books".into())));
    }
    v
}

/// The demo workspace's people, to mention.
pub fn people() -> Vec<(String, String)> {
    vec![
        ("u-lasse".into(), "Lasse".into()),
        ("u-maja".into(), "Maja Holm".into()),
    ]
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
                        f if f.starts_with('@') => {
                            r.atom = Some(Atom::Mention(serde_json::json!({
                                "type": "page", "page": { "id": &f[1..] }
                            })))
                        }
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
        schema: Vec::new(),
        body: Body::Page {
            props: Vec::new(),
            blocks,
        },
        edited: String::new(),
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
                b("h-b2", K::Bulleted(runs(&[("", "Tick to-dos and edit text in place; changes go straight to Notion")]))).with(vec![
                    b("h-b2a", K::Bulleted(runs(&[("", "Keeps "), ("b", "bold"), ("", ", "), ("red", "colours"), ("", " and mentions like "), ("@reading", "Reading list"), ("", " as you type")]))),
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
                b("rl-toc", K::TableOfContents),
                b("books", K::ChildDatabase("Books".into())),
                b("rl-table", K::Table { header_row: true }).with(vec![
                    b("rl-r0", K::TableRow(vec![t("Long read"), t("By"), t("Minutes")])),
                    b("rl-r1", K::TableRow(vec![t("Out of the Tar Pit"), t("Moseley and Marks"), t("60")])),
                    b("rl-r2", K::TableRow(vec![t("The Rise of Worse Is Better"), t("Richard Gabriel"), t("20")])),
                    b("rl-r3", K::TableRow(vec![t("Notes on Distributed Systems for Young Bloods"), t("Jeff Hodges"), t("15")])),
                ]),
                b("rl-h", K::Heading { level: 2, text: t("This month"), toggle: false }),
                b("rl-n1", K::Numbered(t("Finish the chapter on affordances"))),
                b("rl-n2", K::Numbered(t("Write down three ideas worth stealing"))),
                b("rl-n3", K::Numbered(t("Lend it to someone"))),
            ],
        ),
        "journal" => page("journal", "Journal", Some("📓"), vec![b("j-p", K::Paragraph(t("One page a day, written before lunch.")))]),
        "journal-dec-10" => page("journal-dec-10", "December 10", None, vec![
            b("j10-p", K::Paragraph(t("Snow on the bikes this morning. Rewrote the sidebar twice and kept the second one."))),
            b("j10-code", K::Code { code: "fn sync(client: &Client) -> Result<usize, String> {\n    let pages = client.workspace()?;\n    // Keep a copy for offline reading.\n    cache::save(&pages);\n    Ok(pages.len())\n}".into(), language: "rust".into() }),
            b("j10-flow", K::Code { code: "graph LR\n  App -->|jobs| Worker\n  Worker -->|REST| Notion\n  Notion -->|pages| Worker\n  Worker -->|done| App".into(), language: "mermaid".into() }),
            b("j10-eq", K::Equation("t_{sync} = \\frac{n_{pages}}{100} \\cdot 350\\,ms".into())),
        ]),
        "journal-dec-09" => page("journal-dec-09", "December 9", None, vec![b("j9-p", K::Paragraph(t("Long walk, short list.")))]),
        "trip" => page("trip", "Trip to Lisbon", Some("✈️"), vec![
            b("tr-h", K::Heading { level: 2, text: t("Plan"), toggle: false }),
            b("tr-1", K::Bulleted(t("Fly out Friday morning"))),
            b("tr-2", K::Bulleted(t("Pastéis de nata in Belém, then the tram up to Alfama"))),
            b("tr-3", K::Bulleted(t("Æblekage for the hosts — bring it from home"))),
            b("tr-link", K::LinkToPage { id: "trip-packing".into(), kind: Kind::Page }),
            b("tr-pass", K::Link { label: "Boarding pass.pdf".into(), url: "https://www.notion.so/boarding-pass.pdf".into(), kind: "pdf".into() }),
            b("tr-tram", K::Link { label: "Tram 28 at dawn.mov".into(), url: "https://www.notion.so/tram-28.mov".into(), kind: "video".into() }),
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
            title_prop: "Name".into(),
            schema: Vec::new(),
            body: Body::Database {
                columns: roadmap_columns(),
                rows: roadmap_rows(),
                views: roadmap_views(),
                source: "roadmap-source".into(),
                inline: false,
            },
            edited: String::new(),
        },
        "books" => Doc {
            id: "books".into(),
            title: "Books".into(),
            icon: Icon::None,
            url: "https://www.notion.so/books".into(),
            cover: None,
            title_prop: "Title".into(),
            schema: Vec::new(),
            body: Body::Database {
                columns: book_columns(),
                rows: book_rows(),
                views: Vec::new(),
                source: "books-source".into(),
                inline: true,
            },
            edited: String::new(),
        },
        "bk1" | "bk2" | "bk3" => {
            let row = book_rows().into_iter().find(|r| r.id == id)?;
            let columns = book_columns();
            let mut d = page(id, &row.title, None, Vec::new());
            d.title_prop = "Title".into();
            d.body = Body::Page {
                props: columns.iter().zip(row.cells).skip(1).map(|(c, v)| (c.name.clone(), v)).collect(),
                blocks: Vec::new(),
            };
            d.schema = columns;
            d
        }
        "r1" | "r2" | "r3" | "r4" | "r5" => {
            let row = roadmap_rows().into_iter().find(|r| r.id == id)?;
            let columns = roadmap_columns();
            let mut d = page(id, &row.title, None, Vec::new());
            d.title_prop = "Name".into();
            d.body = Body::Page {
                props: columns.iter().zip(row.cells).skip(1).map(|(c, v)| (c.name.clone(), v)).collect(),
                blocks: vec![b(&format!("{id}-p"), K::Paragraph(t("Write the plan here.")))],
            };
            d.schema = columns;
            d
        }
        _ => return None,
    })
}

const SHELF: [(&str, Tint); 3] = [
    ("Reading", Tint::Blue),
    ("Next", Tint::Yellow),
    ("Done", Tint::Green),
];

/// An inline database on the reading list.
fn book_columns() -> Vec<Column> {
    vec![
        Column {
            id: "title".into(),
            name: "Title".into(),
            kind: "title".into(),
            options: Vec::new(),
        },
        Column {
            id: "author".into(),
            name: "Author".into(),
            kind: "rich_text".into(),
            options: Vec::new(),
        },
        Column {
            id: "shelf".into(),
            name: "Shelf".into(),
            kind: "select".into(),
            options: SHELF
                .iter()
                .map(|(n, t)| ((*n).to_owned(), Some(*t)))
                .collect(),
        },
    ]
}

fn book_rows() -> Vec<Row> {
    [
        (
            "bk1",
            "The Design of Everyday Things",
            "Don Norman",
            "Reading",
        ),
        (
            "bk2",
            "A Philosophy of Software Design",
            "John Ousterhout",
            "Done",
        ),
        ("bk3", "Kristin Lavransdatter", "Sigrid Undset", "Next"),
    ]
    .into_iter()
    .map(|(id, title, author, shelf)| Row {
        id: id.into(),
        title: title.into(),
        icon: Icon::None,
        cells: vec![
            Cell {
                text: title.into(),
                kind: "title".into(),
                ..Cell::default()
            },
            Cell {
                text: author.into(),
                raw: author.into(),
                kind: "rich_text".into(),
                ..Cell::default()
            },
            Cell {
                text: shelf.into(),
                tint: SHELF.iter().find(|(n, _)| *n == shelf).map(|(_, t)| *t),
                kind: "select".into(),
                chosen: vec![shelf.into()],
                ..Cell::default()
            },
        ],
    })
    .collect()
}

const STATUSES: [(&str, Tint); 3] = [
    ("Not started", Tint::Gray),
    ("In progress", Tint::Blue),
    ("Done", Tint::Green),
];

/// The roadmap's saved views, as Notion would list them.
fn roadmap_views() -> Vec<View> {
    let view = |id: &str, name: &str, layout: &str| View {
        id: id.into(),
        name: name.into(),
        layout: layout.into(),
        filter: None,
        sorts: None,
        group: None,
        shown: Vec::new(),
        hidden: Vec::new(),
        date: None,
    };
    vec![
        view("v-all", "All projects", "table"),
        View {
            group: Some("status".into()),
            ..view("v-board", "By status", "board")
        },
        View {
            date: Some("due".into()),
            ..view("v-calendar", "Calendar", "calendar")
        },
        view("v-gallery", "Gallery", "gallery"),
        View {
            shown: vec!["name".into(), "owner".into()],
            hidden: vec!["status".into(), "due".into(), "shipped".into()],
            ..view("v-list", "Owners", "table")
        },
        View {
            shown: vec!["name".into(), "status".into()],
            hidden: vec!["owner".into(), "due".into(), "shipped".into()],
            ..view("v-items", "List", "list")
        },
    ]
}

fn roadmap_columns() -> Vec<Column> {
    let col = |name: &str, kind: &str| Column {
        id: name.to_lowercase(),
        name: name.into(),
        kind: kind.into(),
        options: Vec::new(),
    };
    vec![
        col("Name", "title"),
        Column {
            options: STATUSES
                .iter()
                .map(|(n, t)| ((*n).to_owned(), Some(*t)))
                .collect(),
            ..col("Status", "status")
        },
        col("Owner", "rich_text"),
        col("Due", "date"),
        col("Shipped", "checkbox"),
    ]
}

fn roadmap_rows() -> Vec<Row> {
    let status = |s: &str| Cell {
        text: s.into(),
        tint: STATUSES.iter().find(|(n, _)| *n == s).map(|(_, t)| *t),
        kind: "status".into(),
        chosen: vec![s.into()],
        ..Cell::default()
    };
    let text = |s: &str| Cell {
        text: s.into(),
        raw: s.into(),
        kind: "rich_text".into(),
        ..Cell::default()
    };
    let date = |iso: &str| Cell {
        text: if iso.is_empty() {
            String::new()
        } else {
            crate::notion::pretty_date(iso)
        },
        raw: iso.into(),
        kind: "date".into(),
        ..Cell::default()
    };
    let check = |on: bool| Cell {
        check: Some(on),
        kind: "checkbox".into(),
        ..Cell::default()
    };
    [
        (
            "r1",
            "Native Notion client",
            "Done",
            "Lasse",
            "2026-12-10",
            true,
        ),
        (
            "r2",
            "Offline cache",
            "In progress",
            "Lasse",
            "2026-12-18",
            false,
        ),
        (
            "r3",
            "Inline editing",
            "In progress",
            "Lasse",
            "2026-12-20",
            false,
        ),
        (
            "r4",
            "Database filters",
            "Not started",
            "",
            "2027-01-08",
            false,
        ),
        ("r5", "Image blocks", "Not started", "", "", false),
    ]
    .into_iter()
    .map(|(id, name, s, owner, due, shipped)| Row {
        id: id.into(),
        title: name.into(),
        icon: Icon::None,
        cells: vec![
            Cell {
                text: name.into(),
                kind: "title".into(),
                ..Cell::default()
            },
            status(s),
            text(owner),
            date(due),
            check(shipped),
        ],
    })
    .collect()
}

/// The comments on the home page's last to-do.
pub fn block_comments() -> Vec<Comment> {
    vec![Comment {
        id: "c-t3".into(),
        text: Text::plain("Linking the AppImage here once it's signed."),
        when: "Dec 10, 2026".into(),
        mine: false,
        author: "Maja".into(),
    }]
}

pub fn comments() -> Vec<Comment> {
    vec![
        Comment {
            id: "c1".into(),
            text: Text::plain(
                "Can we ship the Linux build first? Most of the replies asked for it.",
            ),
            when: "Dec 9, 2026".into(),
            mine: false,
            author: "Maja".into(),
        },
        Comment {
            id: "c2".into(),
            text: Text::plain("Yes. Windows and macOS follow on Friday."),
            when: "Dec 10, 2026".into(),
            mine: true,
            author: "Lasse".into(),
        },
    ]
}
