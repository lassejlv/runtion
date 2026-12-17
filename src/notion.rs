//! The Notion side: the workspace's pages and databases, page content as blocks, and the few
//! writes the app makes. Everything here blocks, so it only runs on worker threads.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const API: &str = "https://api.notion.com/v1";
const VERSION: &str = "2026-12-01";
/// Blocks nested deeper than this load when their toggle opens, not with the page.
const MAX_DEPTH: u8 = 4;
/// Database rows fetched for one view.
const MAX_ROWS: usize = 500;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Icon {
    None,
    Emoji(String),
}

impl Icon {
    fn parse(v: &Value) -> Icon {
        match v.get("type").and_then(Value::as_str) {
            Some("emoji") => v["emoji"]
                .as_str()
                .map_or(Icon::None, |e| Icon::Emoji(e.to_owned())),
            _ => Icon::None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Page,
    Database,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Parent {
    Workspace,
    Page(String),
    Database(String),
    Block(String),
}

impl Parent {
    fn parse(v: &Value) -> Parent {
        let id = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
        match v.get("type").and_then(Value::as_str) {
            Some("page_id") => Parent::Page(id("page_id")),
            Some("database_id") => Parent::Database(id("database_id")),
            // A database row: its data source sits inside the database, which is what the app
            // opens and lists.
            Some("data_source_id") if v["database_id"].is_string() => {
                Parent::Database(id("database_id"))
            }
            Some("block_id") => Parent::Block(id("block_id")),
            _ => Parent::Workspace,
        }
    }
}

/// A page or database the integration can see: one entry of the sidebar and the search palette.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub kind: Kind,
    pub title: String,
    pub icon: Icon,
    pub parent: Parent,
    pub url: String,
}

impl Item {
    pub fn title_or_untitled(&self) -> &str {
        if self.title.trim().is_empty() {
            "Untitled"
        } else {
            &self.title
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tint {
    Gray,
    Brown,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    Pink,
    Red,
}

impl Tint {
    pub fn parse(name: &str) -> Option<(Tint, bool)> {
        let (hue, background) = match name.strip_suffix("_background") {
            Some(h) => (h, true),
            None => (name, false),
        };
        let tint = match hue {
            "gray" => Tint::Gray,
            "brown" => Tint::Brown,
            "orange" => Tint::Orange,
            "yellow" => Tint::Yellow,
            "green" => Tint::Green,
            "blue" => Tint::Blue,
            "purple" => Tint::Purple,
            "pink" => Tint::Pink,
            "red" => Tint::Red,
            _ => return None,
        };
        Some((tint, background))
    }

    pub const ALL: [Tint; 9] = [
        Tint::Gray,
        Tint::Brown,
        Tint::Orange,
        Tint::Yellow,
        Tint::Green,
        Tint::Blue,
        Tint::Purple,
        Tint::Pink,
        Tint::Red,
    ];

    /// The API's name for it.
    pub fn name(self) -> &'static str {
        match self {
            Tint::Gray => "gray",
            Tint::Brown => "brown",
            Tint::Orange => "orange",
            Tint::Yellow => "yellow",
            Tint::Green => "green",
            Tint::Blue => "blue",
            Tint::Purple => "purple",
            Tint::Pink => "pink",
            Tint::Red => "red",
        }
    }
}

/// One styled run of Notion rich text.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
    pub underline: bool,
    pub color: Option<Tint>,
    pub background: Option<Tint>,
    pub href: Option<String>,
    /// A mention or inline equation in place of plain text; `text` is what it shows.
    #[serde(default)]
    pub atom: Option<Atom>,
}

/// A rich text item that is one whole thing rather than text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Atom {
    /// A page, database, user or date mention, as the API takes it back.
    Mention(Value),
    Equation(String),
    /// A mention the API can read but not write, such as a link preview.
    Fixed,
}

impl Atom {
    fn parse(r: &Value) -> Option<Atom> {
        match r["type"].as_str()? {
            "equation" => Some(Atom::Equation(
                r["equation"]["expression"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            )),
            "mention" => {
                let m = &r["mention"];
                let kind = m["type"].as_str().unwrap_or_default();
                Some(match kind {
                    "page" | "database" | "user" => match m[kind]["id"].as_str() {
                        Some(id) => Atom::Mention(json!({ "type": kind, kind: { "id": id } })),
                        None => Atom::Fixed,
                    },
                    "date" if m["date"]["start"].is_string() => {
                        let mut date = m["date"].clone();
                        if let Some(o) = date.as_object_mut() {
                            o.retain(|_, v| !v.is_null());
                        }
                        Atom::Mention(json!({ "type": "date", "date": date }))
                    }
                    _ => Atom::Fixed,
                })
            }
            _ => None,
        }
    }
}

impl Run {
    /// Whether it has the same look and link as `other`, so the two can be one run.
    fn same_style(&self, other: &Run) -> bool {
        self.atom.is_none()
            && other.atom.is_none()
            && self.bold == other.bold
            && self.italic == other.italic
            && self.code == other.code
            && self.strike == other.strike
            && self.underline == other.underline
            && self.color == other.color
            && self.background == other.background
            && self.href == other.href
    }

    fn annotations(&self) -> Value {
        let color = match (self.color, self.background) {
            (Some(t), _) => t.name().to_owned(),
            (None, Some(t)) => format!("{}_background", t.name()),
            (None, None) => "default".to_owned(),
        };
        json!({
            "bold": self.bold,
            "italic": self.italic,
            "strikethrough": self.strike,
            "underline": self.underline,
            "code": self.code,
            "color": color,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Text(pub Vec<Run>);

impl Text {
    pub fn plain(s: impl Into<String>) -> Text {
        Text(vec![Run {
            text: s.into(),
            ..Run::default()
        }])
    }

    pub fn to_plain(&self) -> String {
        self.0.iter().map(|r| r.text.as_str()).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|r| r.text.is_empty())
    }

    pub fn has_fixed_content(&self) -> bool {
        self.0.iter().any(|r| r.atom == Some(Atom::Fixed))
    }

    /// Whether the editor can hold all of it: everything but highlights and mentions the API
    /// can't write back.
    pub fn is_editable(&self) -> bool {
        self.0
            .iter()
            .all(|r| r.background.is_none() && r.atom != Some(Atom::Fixed))
    }

    /// Adds a run, joining it to the last one when they look the same.
    pub fn push(&mut self, run: Run) {
        if run.text.is_empty() && run.atom.is_none() {
            return;
        }
        match self.0.last_mut() {
            Some(last) if last.same_style(&run) => last.text.push_str(&run.text),
            _ => self.0.push(run),
        }
    }

    /// The API's rich text array, with styles, links, mentions and equations.
    pub fn to_api(&self) -> Value {
        let mut items = Vec::new();
        for r in &self.0 {
            let annotations = r.annotations();
            match &r.atom {
                Some(Atom::Mention(m)) => items
                    .push(json!({ "type": "mention", "mention": m, "annotations": annotations })),
                Some(Atom::Equation(x)) => items.push(json!({
                    "type": "equation",
                    "equation": { "expression": x },
                    "annotations": annotations,
                })),
                Some(Atom::Fixed) | None => {
                    let link = r.href.as_ref().map(|u| json!({ "url": u }));
                    let chars: Vec<char> = r.text.chars().collect();
                    for c in chars.chunks(2000) {
                        items.push(json!({
                            "type": "text",
                            "text": { "content": c.iter().collect::<String>(), "link": link },
                            "annotations": annotations,
                        }));
                    }
                }
            }
        }
        Value::Array(items)
    }

    fn parse(v: &Value) -> Text {
        let runs = v
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|r| {
                        let ann = &r["annotations"];
                        let flag = |k: &str| ann[k].as_bool().unwrap_or(false);
                        let (color, background) = match ann["color"].as_str().and_then(Tint::parse)
                        {
                            Some((t, true)) => (None, Some(t)),
                            Some((t, false)) => (Some(t), None),
                            None => (None, None),
                        };
                        Run {
                            text: r["plain_text"].as_str().unwrap_or_default().to_owned(),
                            bold: flag("bold"),
                            italic: flag("italic"),
                            code: flag("code"),
                            strike: flag("strikethrough"),
                            underline: flag("underline"),
                            color,
                            background,
                            href: r["href"].as_str().map(str::to_owned),
                            atom: Atom::parse(r),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        Text(runs)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum BlockKind {
    Paragraph(Text),
    Heading {
        level: u8,
        text: Text,
        toggle: bool,
    },
    Bulleted(Text),
    Numbered(Text),
    Todo {
        text: Text,
        checked: bool,
    },
    Toggle(Text),
    Quote(Text),
    Callout {
        icon: Icon,
        text: Text,
    },
    Code {
        code: String,
        language: String,
    },
    Divider,
    ChildPage(String),
    ChildDatabase(String),
    Table {
        header_row: bool,
    },
    TableRow(Vec<Text>),
    Columns,
    Column,
    /// A bookmark, embed, file, PDF, video, audio or link preview: shown as a link to open.
    Link {
        label: String,
        url: String,
        /// Its Notion type: "file", "pdf", "video", "audio", "bookmark", …
        #[serde(default)]
        kind: String,
    },
    Image {
        url: String,
        caption: String,
    },
    Equation(String),
    /// A synced block: its children are the synced content, wherever the original lives.
    Synced,
    /// A link to another page or database, which opens it here.
    LinkToPage {
        id: String,
        kind: Kind,
    },
    /// The page's headings, as a list that scrolls to each.
    TableOfContents,
    /// The trail of pages above this one.
    Breadcrumb,
    Unsupported(String),
}

impl BlockKind {
    /// The Notion type name, as the API spells it, for writes.
    pub fn api_name(&self) -> Option<&'static str> {
        Some(match self {
            BlockKind::Paragraph(_) => "paragraph",
            BlockKind::Heading { level: 1, .. } => "heading_1",
            BlockKind::Heading { level: 2, .. } => "heading_2",
            BlockKind::Heading { .. } => "heading_3",
            BlockKind::Bulleted(_) => "bulleted_list_item",
            BlockKind::Numbered(_) => "numbered_list_item",
            BlockKind::Todo { .. } => "to_do",
            BlockKind::Toggle(_) => "toggle",
            BlockKind::Quote(_) => "quote",
            BlockKind::Callout { .. } => "callout",
            _ => return None,
        })
    }

    pub fn text(&self) -> Option<&Text> {
        match self {
            BlockKind::Paragraph(t)
            | BlockKind::Heading { text: t, .. }
            | BlockKind::Bulleted(t)
            | BlockKind::Numbered(t)
            | BlockKind::Todo { text: t, .. }
            | BlockKind::Toggle(t)
            | BlockKind::Quote(t)
            | BlockKind::Callout { text: t, .. } => Some(t),
            _ => None,
        }
    }

    pub fn text_mut(&mut self) -> Option<&mut Text> {
        match self {
            BlockKind::Paragraph(t)
            | BlockKind::Heading { text: t, .. }
            | BlockKind::Bulleted(t)
            | BlockKind::Numbered(t)
            | BlockKind::Todo { text: t, .. }
            | BlockKind::Toggle(t)
            | BlockKind::Quote(t)
            | BlockKind::Callout { text: t, .. } => Some(t),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub id: String,
    pub kind: BlockKind,
    pub children: Vec<Block>,
    /// Children exist on the server but have not yet been read.
    #[serde(default)]
    pub unloaded: bool,
}

impl Block {
    pub fn new(id: impl Into<String>, kind: BlockKind) -> Block {
        Block {
            id: id.into(),
            kind,
            children: Vec::new(),
            unloaded: false,
        }
    }

    pub fn with(mut self, children: Vec<Block>) -> Block {
        self.children = children;
        self
    }

    /// Unknown descendants must be protected just like loaded children.
    pub fn has_children(&self) -> bool {
        self.unloaded || !self.children.is_empty()
    }

    /// Whether Notion lets blocks nest inside it.
    pub fn takes_children(&self) -> bool {
        match &self.kind {
            BlockKind::Heading { toggle, .. } => *toggle,
            k => k.text().is_some(),
        }
    }

    fn parse(v: &Value) -> Block {
        let ty = v["type"].as_str().unwrap_or_default();
        let body = &v[ty];
        let text = || Text::parse(&body["rich_text"]);
        let url = |b: &Value| -> String {
            b["url"]
                .as_str()
                .or_else(|| b["external"]["url"].as_str())
                .or_else(|| b["file"]["url"].as_str())
                .unwrap_or_default()
                .to_owned()
        };
        let kind = match ty {
            "paragraph" => BlockKind::Paragraph(text()),
            "heading_1" | "heading_2" | "heading_3" => BlockKind::Heading {
                level: ty.as_bytes()[8] - b'0',
                text: text(),
                toggle: body["is_toggleable"].as_bool().unwrap_or(false),
            },
            "bulleted_list_item" => BlockKind::Bulleted(text()),
            "numbered_list_item" => BlockKind::Numbered(text()),
            "to_do" => BlockKind::Todo {
                text: text(),
                checked: body["checked"].as_bool().unwrap_or(false),
            },
            "toggle" => BlockKind::Toggle(text()),
            "quote" => BlockKind::Quote(text()),
            "callout" => BlockKind::Callout {
                icon: Icon::parse(&body["icon"]),
                text: text(),
            },
            "code" => BlockKind::Code {
                code: text().to_plain(),
                language: body["language"].as_str().unwrap_or("plain text").to_owned(),
            },
            "divider" => BlockKind::Divider,
            "child_page" => {
                BlockKind::ChildPage(body["title"].as_str().unwrap_or_default().to_owned())
            }
            "child_database" => {
                BlockKind::ChildDatabase(body["title"].as_str().unwrap_or_default().to_owned())
            }
            "table" => BlockKind::Table {
                header_row: body["has_column_header"].as_bool().unwrap_or(false),
            },
            "table_row" => BlockKind::TableRow(
                body["cells"]
                    .as_array()
                    .map(|c| c.iter().map(Text::parse).collect())
                    .unwrap_or_default(),
            ),
            "column_list" => BlockKind::Columns,
            "column" => BlockKind::Column,
            "synced_block" => BlockKind::Synced,
            "link_to_page" => match body["type"].as_str() {
                Some("database_id") => BlockKind::LinkToPage {
                    id: body["database_id"].as_str().unwrap_or_default().to_owned(),
                    kind: Kind::Database,
                },
                _ => BlockKind::LinkToPage {
                    id: body["page_id"].as_str().unwrap_or_default().to_owned(),
                    kind: Kind::Page,
                },
            },
            "table_of_contents" => BlockKind::TableOfContents,
            "breadcrumb" => BlockKind::Breadcrumb,
            "equation" => {
                BlockKind::Equation(body["expression"].as_str().unwrap_or_default().to_owned())
            }
            "image" => BlockKind::Image {
                url: url(body),
                caption: Text::parse(&body["caption"]).to_plain(),
            },
            "bookmark" | "embed" | "link_preview" | "file" | "pdf" | "video" | "audio" => {
                let caption = Text::parse(&body["caption"]).to_plain();
                let name = body["name"].as_str().unwrap_or_default();
                let url = url(body);
                // Uploaded files without a name are called what their address ends with.
                let from_url = (body["type"] == "file")
                    .then(|| url.split('?').next()?.rsplit('/').next().map(decode))
                    .flatten()
                    .unwrap_or_else(|| url.clone());
                let label = [caption.as_str(), name, from_url.as_str()]
                    .into_iter()
                    .find(|s| !s.is_empty())
                    .map_or_else(|| title_case(ty), str::to_owned);
                BlockKind::Link {
                    label,
                    url,
                    kind: ty.to_owned(),
                }
            }
            other => BlockKind::Unsupported(other.replace('_', " ")),
        };
        Block::new(v["id"].as_str().unwrap_or_default(), kind)
    }
}

fn title_case(s: &str) -> String {
    let s = s.replace('_', " ");
    let mut c = s.chars();
    c.next()
        .map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Column {
    /// The property's ID, which `filter_properties` takes.
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub kind: String,
    /// A select, status or multi-select column's choices, in Notion's order.
    #[serde(default)]
    pub options: Vec<(String, Option<Tint>)>,
}

impl Column {
    fn parse(name: &str, v: &Value) -> Column {
        let kind = v["type"].as_str().unwrap_or_default().to_owned();
        let options = v[kind.as_str()]["options"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|o| {
                        Some((
                            o["name"].as_str()?.to_owned(),
                            o["color"].as_str().and_then(Tint::parse).map(|(t, _)| t),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Column {
            id: decode(v["id"].as_str().unwrap_or_default()),
            name: name.to_owned(),
            kind,
            options,
        }
    }

    /// Whether the app can change this property's value.
    pub fn editable(&self) -> bool {
        matches!(
            self.kind.as_str(),
            "checkbox"
                | "select"
                | "status"
                | "multi_select"
                | "rich_text"
                | "number"
                | "url"
                | "email"
                | "phone_number"
                | "date"
        )
    }
}

/// One property value as the app shows it: text, the colour of a select or status, or a tick.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    pub text: String,
    pub tint: Option<Tint>,
    pub check: Option<bool>,
    /// The property type, as the API names it.
    #[serde(default)]
    pub kind: String,
    /// A multi-select's chosen names, or a select's or status's one.
    #[serde(default)]
    pub chosen: Vec<String>,
    /// The value as it's typed to edit it: an ISO date, a plain number.
    #[serde(default)]
    pub raw: String,
    /// Preserve range boundaries and zone when editing the start day.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<DateSpan>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DateSpan {
    pub start: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
}

impl DateSpan {
    fn validate(&self) -> Result<(), String> {
        use time::{OffsetDateTime, format_description::well_known::Rfc3339};
        // Explicit offsets can differ within one range. When Notion supplies
        // a separate zone, compare the two local clock readings in that zone.
        let instant = |value: &str| -> Result<OffsetDateTime, String> {
            if let Some(day) = calendar_day(value) {
                return Ok(day.midnight().assume_utc());
            }
            OffsetDateTime::parse(value, &Rfc3339)
                .or_else(|e| {
                    if self.time_zone.is_some() {
                        OffsetDateTime::parse(&format!("{value}Z"), &Rfc3339)
                    } else {
                        Err(e)
                    }
                })
                .map_err(|_| "Reload the page to get the complete date and time.".to_owned())
        };
        let start = instant(&self.start)?;
        if let Some(end) = &self.end
            && start > instant(end)?
        {
            return Err("The start cannot be after the end of the range.".into());
        }
        Ok(())
    }
}

impl Cell {
    pub fn input(&self) -> &str {
        if self.kind == "date" {
            self.raw.get(..10).unwrap_or(&self.raw)
        } else {
            &self.raw
        }
    }

    /// The editor changes the day only. Do not truncate a timestamp or a range.
    pub fn edited_value(&self, input: &str) -> Result<PropValue, String> {
        let day = input.trim();
        if self.kind == "date" && !self.raw.is_empty() && !day.is_empty() {
            let Some(mut span) = self.date.clone() else {
                return Err(
                    "Reload this page before editing a date from an older saved copy.".into(),
                );
            };
            if parse_day(day).is_none() {
                return Err("Enter a valid calendar date in YYYY-MM-DD format.".to_owned());
            }
            let suffix = span.start.get(10..).unwrap_or("");
            span.start = format!("{day}{suffix}");
            span.validate()?;
            Ok(PropValue::Date(span))
        } else {
            Ok(PropValue::Text(input.to_owned()))
        }
    }

    pub fn text(s: impl Into<String>) -> Cell {
        Cell {
            text: s.into(),
            ..Cell::default()
        }
    }
}

impl From<&str> for Cell {
    fn from(s: &str) -> Cell {
        Cell::text(s)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub id: String,
    pub title: String,
    pub icon: Icon,
    /// One value per column, in the database's column order.
    pub cells: Vec<Cell>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Body {
    Page {
        props: Vec<(String, Cell)>,
        blocks: Vec<Block>,
    },
    Database {
        columns: Vec<Column>,
        /// The rows of the view showing.
        rows: Vec<Row>,
        /// The database's own views, as tabs, in Notion's order.
        #[serde(default)]
        views: Vec<View>,
        /// The data source the rows come from.
        #[serde(default)]
        source: String,
        /// The next batch of the active view, if the displayed rows are partial.
        #[serde(default)]
        next_cursor: Option<String>,
        #[serde(default)]
        result_view: Option<String>,
        /// It sits inside a page, drawn there as a view, rather than being a page of its own.
        #[serde(default)]
        inline: bool,
    },
}

/// One of a database's saved views: how it lays its rows out and which it shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub id: String,
    #[serde(default)]
    pub source: Option<String>,
    pub name: String,
    /// table, board, list, gallery, calendar, timeline, chart, form, map or dashboard.
    pub layout: String,
    #[serde(default)]
    pub filter: Option<Value>,
    #[serde(default)]
    pub sorts: Option<Value>,
    /// A board's grouping property, by id.
    #[serde(default)]
    pub group: Option<String>,
    /// The properties it shows, by id, in its order; empty shows them all.
    #[serde(default)]
    pub shown: Vec<String>,
    /// The properties it lists as hidden. One in neither list is newer than the view's list,
    /// and shows.
    #[serde(default)]
    pub hidden: Vec<String>,
    /// A calendar's or timeline's date property, by id.
    #[serde(default)]
    pub date: Option<String>,
}

impl View {
    fn parse(v: &Value) -> View {
        let config = &v["configuration"];
        let listed = |visible: bool| -> Vec<String> {
            config["properties"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|p| p["visible"].as_bool().unwrap_or(true) == visible)
                .filter_map(|p| p["property_id"].as_str().map(decode))
                .collect()
        };
        // Sorts as a query takes them: by property or timestamp, and a direction.
        let sorts = v["sorts"].as_array().map(|a| {
            Value::Array(
                a.iter()
                    .map(|s| {
                        let mut o = json!({ "direction": s["direction"].clone() });
                        if let Some(p) = s["property"].as_str() {
                            o["property"] = json!(p);
                        } else if let Some(t) = s["timestamp"].as_str() {
                            o["timestamp"] = json!(t);
                        }
                        o
                    })
                    .collect(),
            )
        });
        View {
            source: v["data_source_id"].as_str().map(str::to_owned),
            id: v["id"].as_str().unwrap_or_default().to_owned(),
            name: v["name"].as_str().unwrap_or("Untitled view").to_owned(),
            layout: v["type"].as_str().unwrap_or("table").to_owned(),
            filter: Some(v["filter"].clone()).filter(|f| !f.is_null()),
            sorts: sorts.filter(|s| s.as_array().is_some_and(|a| !a.is_empty())),
            group: config["group_by"]["property_id"].as_str().map(decode),
            shown: listed(true),
            hidden: listed(false),
            date: config["date_property_id"]
                .as_str()
                .or_else(|| config["date_property"]["property_id"].as_str())
                .map(decode),
        }
    }
}

/// One opened page or database.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Doc {
    pub id: String,
    pub title: String,
    pub icon: Icon,
    pub url: String,
    #[serde(default)]
    pub cover: Option<String>,
    /// The name of the title property: "title" for plain pages, the database's for rows.
    #[serde(default = "title_prop")]
    pub title_prop: String,
    /// For a database row: its database's columns, for editing the row's properties.
    #[serde(default)]
    pub schema: Vec<Column>,
    /// For row pages, the source whose schema these properties use.
    #[serde(default)]
    pub row_source: Option<String>,
    pub body: Body,
    /// When Notion last saw it change, to tell whether it's worth opening again.
    #[serde(default)]
    pub edited: String,
}

fn title_prop() -> String {
    "title".to_owned()
}

impl Doc {
    pub fn blocks_mut(&mut self) -> Option<&mut Vec<Block>> {
        match &mut self.body {
            Body::Page { blocks, .. } => Some(blocks),
            Body::Database { .. } => None,
        }
    }
}

pub fn find_block<'a>(blocks: &'a [Block], id: &str) -> Option<&'a Block> {
    blocks.iter().find_map(|b| {
        (b.id == id)
            .then_some(b)
            .or_else(|| find_block(&b.children, id))
    })
}

/// The child indexes from the page down to block `id`.
pub fn block_path(blocks: &[Block], id: &str) -> Option<Vec<usize>> {
    for (i, b) in blocks.iter().enumerate() {
        if b.id == id {
            return Some(vec![i]);
        }
        if let Some(mut path) = block_path(&b.children, id) {
            path.insert(0, i);
            return Some(path);
        }
    }
    None
}

/// The list holding the block at `path`, and the id of the block that list belongs to
/// (`None` for the page's own list).
pub fn list_at<'a>(
    blocks: &'a mut Vec<Block>,
    path: &[usize],
) -> (&'a mut Vec<Block>, Option<String>) {
    let mut list = blocks;
    let mut owner = None;
    for &i in path.split_last().map_or(&[][..], |(_, up)| up) {
        owner = Some(list[i].id.clone());
        list = &mut list[i].children;
    }
    (list, owner)
}

/// The words in a page's text blocks and their children, table cells included, as Notion's page
/// menu counts them. Code blocks and equations, block or inline, are not words.
pub fn word_count(blocks: &[Block]) -> usize {
    fn words(t: &Text) -> usize {
        let mut s = String::new();
        for r in &t.0 {
            match r.atom {
                Some(Atom::Equation(_)) => s.push(' '),
                _ => s.push_str(&r.text),
            }
        }
        s.split_whitespace()
            .filter(|w| w.chars().any(char::is_alphanumeric))
            .count()
    }
    blocks
        .iter()
        .map(|b| {
            let own = match &b.kind {
                BlockKind::TableRow(cells) => cells.iter().map(words).sum(),
                k => k.text().map_or(0, words),
            };
            own + word_count(&b.children)
        })
        .sum()
}

/// `n` with commas between thousands: 1234 as "1,234".
pub fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn find_block_mut<'a>(blocks: &'a mut [Block], id: &str) -> Option<&'a mut Block> {
    for b in blocks {
        if b.id == id {
            return Some(b);
        }
        if let Some(found) = find_block_mut(&mut b.children, id) {
            return Some(found);
        }
    }
    None
}

fn cover_url(v: &Value) -> Option<String> {
    v["external"]["url"]
        .as_str()
        .or_else(|| v["file"]["url"].as_str())
        .filter(|u| !u.is_empty())
        .map(str::to_owned)
}

fn title_of(props: &Value) -> String {
    props
        .as_object()
        .and_then(|m| m.values().find(|p| p["type"] == "title"))
        .map(|p| Text::parse(&p["title"]).to_plain())
        .unwrap_or_default()
}

/// A sort key that orders numbers inside text by value ("Dag 2" before "Dag 10") and dates by
/// day, since "Dec 10, 2026" sorts by its digits.
pub fn natural_key(s: &str) -> String {
    let lower = s.to_lowercase();
    let mut parts = lower.split([' ', ',']).filter(|p| !p.is_empty());
    if let (Some(m), Some(d), Some(y)) = (parts.next(), parts.next(), parts.next())
        && let Some(mi) = MONTHS.iter().position(|x| x.to_lowercase() == m)
        && let (Ok(d), Ok(y)) = (d.parse::<u32>(), y.parse::<u32>())
    {
        return format!("{y:04}-{:02}-{d:02}", mi + 1);
    }
    let mut out = String::new();
    let mut digits = String::new();
    for c in lower.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
        } else {
            if !digits.is_empty() {
                out.push_str(&format!("{:0>12}", digits));
                digits.clear();
            }
            out.push(c);
        }
    }
    if !digits.is_empty() {
        out.push_str(&format!("{:0>12}", digits));
    }
    out
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// "2026-12-10" or "2026-12-10T08:00:00.000Z" as "Dec 10, 2026".
pub fn pretty_date(iso: &str) -> String {
    match iso.get(..10).and_then(parse_day) {
        Some((y, m, d)) => format!("{} {d}, {y:04}", MONTHS[m as usize - 1]),
        None => iso.to_owned(),
    }
}

/// A property value as the app shows it.
pub(crate) fn prop_cell(p: &Value) -> Cell {
    let ty = p["type"].as_str().unwrap_or_default();
    let v = &p[ty];
    let tint = |o: &Value| o["color"].as_str().and_then(Tint::parse).map(|(t, _)| t);
    let names = |a: &Value| {
        a.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x["name"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    };
    let base = Cell {
        text: prop_text(p),
        kind: ty.to_owned(),
        ..Cell::default()
    };
    match ty {
        "select" | "status" => Cell {
            tint: tint(v),
            chosen: v["name"]
                .as_str()
                .map(|n| vec![n.to_owned()])
                .unwrap_or_default(),
            ..base
        },
        "multi_select" => Cell {
            tint: v.as_array().and_then(|a| a.first()).and_then(tint),
            chosen: names(v),
            ..base
        },
        "checkbox" => Cell {
            text: String::new(),
            check: v.as_bool(),
            ..base
        },
        "date" => Cell {
            raw: v["start"].as_str().unwrap_or_default().to_owned(),
            date: serde_json::from_value(v.clone()).ok(),
            ..base
        },
        "created_time" | "last_edited_time" => Cell {
            raw: v.as_str().unwrap_or_default().to_owned(),
            ..base
        },
        "number" => Cell {
            raw: v.as_f64().map(fmt_number).unwrap_or_default(),
            ..base
        },
        "rich_text" | "url" | "email" | "phone_number" => Cell {
            raw: base.text.clone(),
            ..base
        },
        _ => base,
    }
}

/// A new value for a property, as the app's controls make it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PropValue {
    Check(bool),
    Choose(Option<String>),
    Many(Vec<String>),
    Date(DateSpan),
    Text(String),
}

/// Days in a month of the Gregorian calendar.
pub(crate) fn days_in(year: i32, month: u32) -> u32 {
    u8::try_from(month)
        .ok()
        .and_then(|m| time::Month::try_from(m).ok())
        .map_or(0, |m| u32::from(m.length(year)))
}

/// Strict calendar dates for writes, mentions and rows read from the cache.
pub(crate) fn parse_day(iso: &str) -> Option<(i32, u32, u32)> {
    let (year, month, day) = calendar_day(iso)?.to_calendar_date();
    Some((year, month as u32, u32::from(day)))
}

fn calendar_day(iso: &str) -> Option<time::Date> {
    if iso.len() != 10
        || !iso.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            _ => b.is_ascii_digit(),
        })
    {
        return None;
    }
    let year = iso[..4].parse().ok().filter(|y| *y > 0)?;
    let month = time::Month::try_from(iso[5..7].parse::<u8>().ok()?).ok()?;
    time::Date::from_calendar_date(year, month, iso[8..].parse().ok()?).ok()
}

impl PropValue {
    /// The JSON Notion takes for a property of type `kind`.
    pub fn to_json(&self, kind: &str) -> Result<Value, String> {
        let empty = |s: &str| s.trim().is_empty();
        Ok(match (kind, self) {
            ("checkbox", PropValue::Check(b)) => json!({ "checkbox": b }),
            ("select" | "status", PropValue::Choose(None)) => json!({ kind: null }),
            ("select" | "status", PropValue::Choose(Some(n))) => json!({ kind: { "name": n } }),
            ("multi_select", PropValue::Many(v)) => {
                json!({ "multi_select": v.iter().map(|n| json!({ "name": n })).collect::<Vec<_>>() })
            }
            ("rich_text", PropValue::Text(t)) => json!({ "rich_text": rich(t) }),
            ("number", PropValue::Text(t)) if empty(t) => json!({ "number": null }),
            ("number", PropValue::Text(t)) => {
                json!({ "number": parse_number(t).ok_or_else(|| format!("“{t}” isn't a finite number."))? })
            }
            ("url" | "email" | "phone_number", PropValue::Text(t)) if empty(t) => {
                json!({ kind: null })
            }
            ("url" | "email" | "phone_number", PropValue::Text(t)) => json!({ kind: t.trim() }),
            ("date", PropValue::Date(span)) => {
                span.validate()?;
                json!({"date":span})
            }
            ("date", PropValue::Text(t)) if empty(t) => json!({ "date": null }),
            ("date", PropValue::Text(t)) => {
                let d = t.trim();
                if parse_day(d).is_none() {
                    return Err("Enter a valid calendar date in YYYY-MM-DD format.".to_owned());
                }
                json!({ "date": { "start": d } })
            }
            _ => return Err(format!("Runtion can't change a {kind} property.")),
        })
    }

    /// The cell the app shows until Notion answers.
    pub fn apply(&self, cell: &mut Cell, options: &[(String, Option<Tint>)]) {
        let tint_of = |n: &str| options.iter().find(|(o, _)| o == n).and_then(|(_, t)| *t);
        match self {
            PropValue::Check(b) => cell.check = Some(*b),
            PropValue::Choose(n) => {
                cell.chosen = n.iter().cloned().collect();
                cell.text = n.clone().unwrap_or_default();
                cell.tint = n.as_deref().and_then(tint_of);
            }
            PropValue::Many(v) => {
                cell.chosen.clone_from(v);
                cell.text = v.join(", ");
                cell.tint = v.first().and_then(|n| tint_of(n));
            }
            PropValue::Date(span) => {
                cell.date = Some(span.clone());
                cell.raw.clone_from(&span.start);
                cell.text = pretty_date(&span.start);
                if let Some(end) = &span.end {
                    cell.text.push_str(&format!(" → {}", pretty_date(end)));
                }
            }
            PropValue::Text(t) if cell.kind == "number" => {
                cell.raw = parse_number(t).map(fmt_number).unwrap_or_default();
                cell.text.clone_from(&cell.raw);
            }
            PropValue::Text(t) => {
                cell.date = None;
                cell.raw = t.trim().to_owned();
                cell.text = if cell.kind == "date" && !t.trim().is_empty() {
                    cell.date = Some(DateSpan {
                        start: cell.raw.clone(),
                        end: None,
                        time_zone: None,
                    });
                    pretty_date(t.trim())
                } else {
                    t.trim().to_owned()
                };
            }
        }
    }
}

/// A property value as one line of text.
fn prop_text(p: &Value) -> String {
    let ty = p["type"].as_str().unwrap_or_default();
    let v = &p[ty];
    let names = |a: &Value, key: &str| -> String {
        a.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x[key].as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default()
    };
    match ty {
        "title" | "rich_text" => Text::parse(v).to_plain(),
        "number" => v.as_f64().map(fmt_number).unwrap_or_default(),
        "select" | "status" => v["name"].as_str().unwrap_or_default().to_owned(),
        "multi_select" => names(v, "name"),
        "date" => match (v["start"].as_str(), v["end"].as_str()) {
            (Some(s), Some(e)) => format!("{} → {}", pretty_date(s), pretty_date(e)),
            (Some(s), None) => pretty_date(s),
            _ => String::new(),
        },
        "checkbox" => if v.as_bool().unwrap_or(false) {
            "Yes"
        } else {
            "No"
        }
        .to_owned(),
        "url" | "email" | "phone_number" => v.as_str().unwrap_or_default().to_owned(),
        "people" => names(v, "name"),
        "created_by" | "last_edited_by" => v["name"].as_str().unwrap_or_default().to_owned(),
        "created_time" | "last_edited_time" => v.as_str().map(pretty_date).unwrap_or_default(),
        "relation" => match v.as_array().map_or(0, Vec::len) {
            0 => String::new(),
            1 => "1 page".to_owned(),
            n => format!("{n} pages"),
        },
        "files" => match v.as_array().map_or(0, Vec::len) {
            0 => String::new(),
            1 => "1 file".to_owned(),
            n => format!("{n} files"),
        },
        "unique_id" => match (v["prefix"].as_str(), v["number"].as_i64()) {
            (Some(p), Some(n)) => format!("{p}-{n}"),
            (None, Some(n)) => n.to_string(),
            _ => String::new(),
        },
        "formula" => {
            let t = v["type"].as_str().unwrap_or_default();
            match t {
                "string" => v["string"].as_str().unwrap_or_default().to_owned(),
                "number" => v["number"].as_f64().map(fmt_number).unwrap_or_default(),
                "boolean" => if v["boolean"].as_bool().unwrap_or(false) {
                    "Yes"
                } else {
                    "No"
                }
                .to_owned(),
                "date" => v["date"]["start"]
                    .as_str()
                    .map(pretty_date)
                    .unwrap_or_default(),
                _ => String::new(),
            }
        }
        "rollup" => match v["type"].as_str() {
            Some("number") => v["number"].as_f64().map(fmt_number).unwrap_or_default(),
            Some("array") => v["array"].as_array().map_or(String::new(), |a| {
                a.iter()
                    .map(prop_text)
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(", ")
            }),
            Some("date") => v["date"]["start"]
                .as_str()
                .map(pretty_date)
                .unwrap_or_default(),
            _ => String::new(),
        },
        _ => String::new(),
    }
}

fn fmt_number(n: f64) -> String {
    n.to_string()
}

/// Accept the same decimal separator in edits and filters. Serde would otherwise
/// turn a non-finite float into JSON null, which clears the remote property.
pub(crate) fn parse_number(value: &str) -> Option<f64> {
    let v = value.trim();
    let n = if v.contains(',') {
        v.replace(',', ".").parse::<f64>()
    } else {
        v.parse::<f64>()
    };
    n.ok().filter(|n| n.is_finite())
}

/// An HTTP agent that reports error statuses as answers, using the platform's TLS where Rust
/// has a native binding to it.
pub fn agent(timeout_secs: u64) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(timeout_secs)))
        .http_status_as_error(false);
    #[cfg(any(windows, target_os = "macos"))]
    let config = config.tls_config(
        ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::NativeTls)
            .build(),
    );
    config.build().into()
}

/// A malformed pagination response must never look like the end of a
/// workspace or a complete subtree. Otherwise a truncated copy could be saved.
fn next_cursor(response: &Value, seen: &mut HashSet<String>) -> Result<Option<String>, String> {
    if response["has_more"] != true {
        return Ok(None);
    }
    let next = response["next_cursor"]
        .as_str()
        .filter(|v| !v.is_empty())
        .ok_or("Notion omitted the next cursor.")?;
    if !seen.insert(next.to_owned()) {
        return Err("Notion repeated a cursor.".into());
    }
    Ok(Some(next.to_owned()))
}

pub struct RowBatch {
    pub rows: Vec<Row>,
    pub next: Option<String>,
}

pub struct Client {
    agent: ureq::Agent,
    token: String,
    /// The ids comments written through this integration carry: its own, and its owner's
    /// (Notion credits an integration's comments to the person who connected it). Read once.
    bot: std::sync::OnceLock<Vec<String>>,
    /// Where Notion's API is.
    api: String,
    cancelled: AtomicBool,
}

impl Client {
    pub fn new(token: String) -> Client {
        Client {
            agent: agent(30),
            token,
            bot: std::sync::OnceLock::new(),
            api: API.to_owned(),
            cancelled: AtomicBool::new(false),
        }
    }

    /// A client for a stand-in of Notion's API at `api`, to try what happens when it's away.
    #[cfg(test)]
    pub fn at(api: &str) -> Client {
        Client {
            api: api.to_owned(),
            ..Client::new("test".into())
        }
    }

    pub(crate) fn with_token(&self, token: String) -> Self {
        Self {
            api: self.api.clone(),
            ..Self::new(token)
        }
    }

    pub(crate) fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    fn ensure_active(&self) -> Result<(), String> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Err("Workspace disconnected.".into());
        }
        Ok(())
    }

    fn own_ids(&self) -> &[String] {
        self.bot.get_or_init(|| {
            let Ok(v) = self.send("GET", "users/me", None) else {
                return Vec::new();
            };
            [&v["id"], &v["bot"]["owner"]["user"]["id"]]
                .into_iter()
                .filter_map(|id| id.as_str().map(str::to_owned))
                .collect()
        })
    }

    fn send(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
        let url = format!("{}/{path}", self.api);
        let auth = format!("Bearer {}", self.token);
        let mut tries = 0;
        loop {
            self.ensure_active()?;
            tries += 1;
            let res = match (method, &body) {
                ("GET", _) => self
                    .agent
                    .get(&url)
                    .header("Authorization", &auth)
                    .header("Notion-Version", VERSION)
                    .call(),
                ("PATCH", Some(b)) => self
                    .agent
                    .patch(&url)
                    .header("Authorization", &auth)
                    .header("Notion-Version", VERSION)
                    .send_json(b),
                ("DELETE", _) => self
                    .agent
                    .delete(&url)
                    .header("Authorization", &auth)
                    .header("Notion-Version", VERSION)
                    .call(),
                (_, b) => self
                    .agent
                    .post(&url)
                    .header("Authorization", &auth)
                    .header("Notion-Version", VERSION)
                    .send_json(b.clone().unwrap_or_else(|| json!({}))),
            };
            let res = res.map_err(transport_error)?;
            let status = res.status().as_u16();
            if status == 429 {
                if tries >= 6 {
                    return Err(BUSY.to_owned());
                }
                // Notion says how long to wait; without that, wait a little longer each time.
                let wait = res
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.trim().parse::<f64>().ok())
                    .filter(|v| v.is_finite())
                    .map_or(Duration::from_millis(500 * tries), |secs| {
                        Duration::from_secs_f64(secs.clamp(0.2, 30.0))
                    });
                std::thread::sleep(wait);
                continue;
            }
            return decode_response(res);
        }
    }

    /// Every page and database shared with the integration.
    pub fn workspace(&self) -> Result<Vec<Item>, String> {
        let mut items = Vec::new();
        let mut cursor: Option<String> = None;
        let mut cursors = HashSet::new();
        loop {
            let mut body = json!({ "page_size": 100 });
            if let Some(c) = &cursor {
                body["start_cursor"] = json!(c);
            }
            let v = self.send("POST", "search", Some(body))?;
            for r in v["results"].as_array().into_iter().flatten() {
                if r["archived"].as_bool().unwrap_or(false)
                    || r["in_trash"].as_bool().unwrap_or(false)
                {
                    continue;
                }
                // Search lists a database through its data sources; the app shows the database
                // once, under the database's own parent.
                let item = if r["object"] == "data_source" {
                    let Some(db) = r["parent"]["database_id"].as_str() else {
                        continue;
                    };
                    if items.iter().any(|i: &Item| i.id == db) {
                        continue;
                    }
                    Item {
                        id: db.to_owned(),
                        kind: Kind::Database,
                        title: Text::parse(&r["title"]).to_plain(),
                        icon: Icon::parse(&r["icon"]),
                        parent: Parent::parse(&r["database_parent"]),
                        url: format!("https://www.notion.so/{}", db.replace('-', "")),
                    }
                } else {
                    Item {
                        id: r["id"].as_str().unwrap_or_default().to_owned(),
                        kind: Kind::Page,
                        title: title_of(&r["properties"]),
                        icon: Icon::parse(&r["icon"]),
                        parent: Parent::parse(&r["parent"]),
                        url: r["url"].as_str().unwrap_or_default().to_owned(),
                    }
                };
                items.push(item);
            }
            cursor = next_cursor(&v, &mut cursors)?;
            if cursor.is_none() {
                break;
            }
        }
        Ok(items)
    }

    /// The workspace's people (not its bots), by id and name. Tokens that can't list users
    /// (personal access tokens, integrations without "read user information") get the person
    /// the token belongs to.
    pub fn people(&self) -> Result<Vec<(String, String)>, String> {
        self.list_people().or_else(|e| {
            let v = self.send("GET", "users/me", None)?;
            let owner = &v["bot"]["owner"]["user"];
            match (owner["id"].as_str(), owner["name"].as_str()) {
                (Some(id), Some(name)) => Ok(vec![(id.to_owned(), name.to_owned())]),
                _ => Err(e),
            }
        })
    }

    fn list_people(&self) -> Result<Vec<(String, String)>, String> {
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        let mut cursors = HashSet::new();
        loop {
            let mut path = "users?page_size=100".to_owned();
            if let Some(c) = &cursor {
                path.push_str(&format!("&start_cursor={}", encode(c)));
            }
            let v = self.send("GET", &path, None)?;
            for u in v["results"].as_array().into_iter().flatten() {
                if u["type"] == "person"
                    && let (Some(id), Some(name)) = (u["id"].as_str(), u["name"].as_str())
                {
                    out.push((id.to_owned(), name.to_owned()));
                }
            }
            cursor = next_cursor(&v, &mut cursors)?;
            if cursor.is_none() || out.len() >= 500 {
                break;
            }
        }
        Ok(out)
    }

    /// The person who connected the integration and their workspace.
    pub fn me(&self) -> Result<Me, String> {
        let v = self.send("GET", "users/me", None)?;
        Ok(Me {
            first_name: v["bot"]["owner"]["user"]["name"]
                .as_str()
                .or_else(|| v["name"].as_str())
                .and_then(|n| n.split_whitespace().next())
                .map(str::to_owned),
            workspace_id: v["bot"]["workspace_id"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            workspace_name: v["bot"]["workspace_name"]
                .as_str()
                .unwrap_or("Notion")
                .to_owned(),
        })
    }

    /// The blocks inside block `id`: a toggle's, read when it opens.
    pub fn block_children(&self, id: &str) -> Result<Vec<Block>, String> {
        self.children(id, 1)
    }

    fn children(&self, id: &str, depth: u8) -> Result<Vec<Block>, String> {
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        let mut cursors = HashSet::new();
        loop {
            let mut path = format!("blocks/{id}/children?page_size=100");
            if let Some(c) = &cursor {
                path.push_str(&format!("&start_cursor={}", encode(c)));
            }
            let v = self.send("GET", &path, None)?;
            for raw in v["results"].as_array().into_iter().flatten() {
                let mut b = Block::parse(raw);
                let nested = raw["has_children"].as_bool().unwrap_or(false)
                    && !matches!(
                        b.kind,
                        BlockKind::ChildPage(_) | BlockKind::ChildDatabase(_)
                    );
                let folds = matches!(
                    b.kind,
                    BlockKind::Toggle(_) | BlockKind::Heading { toggle: true, .. }
                );
                if nested && (folds || depth >= MAX_DEPTH) {
                    b.unloaded = true;
                } else if nested {
                    b.children = self.children(&b.id, depth + 1)?;
                }
                out.push(b);
            }
            cursor = next_cursor(&v, &mut cursors)?;
            if cursor.is_none() {
                break;
            }
        }
        Ok(out)
    }

    /// When a page or database last changed in Notion: one small read, to check before
    /// opening it again.
    pub fn edited_at(&self, id: &str, kind: Kind) -> Result<String, String> {
        let path = match kind {
            Kind::Page => format!("pages/{id}"),
            Kind::Database => format!("databases/{id}"),
        };
        let v = self.send("GET", &path, None)?;
        Ok(v["last_edited_time"]
            .as_str()
            .unwrap_or_default()
            .to_owned())
    }

    #[cfg(test)]
    pub fn open(&self, id: &str, kind: Kind) -> Result<Doc, String> {
        self.open_view(id, kind, None)
    }

    pub fn open_view(&self, id: &str, kind: Kind, view: Option<&str>) -> Result<Doc, String> {
        match kind {
            Kind::Page => self.page(id),
            Kind::Database => {
                let (d, ds) = self.data_source(id)?;
                self.database_doc(id, &d, ds, view)
            }
        }
    }

    fn page(&self, id: &str) -> Result<Doc, String> {
        let p = self.send("GET", &format!("pages/{id}"), None)?;
        let mut props = Vec::new();
        if let Some(m) = p["properties"].as_object() {
            for (name, v) in m {
                if v["type"] != "title" {
                    props.push((name.clone(), prop_cell(v)));
                }
            }
        }
        props.sort_by_key(|a| a.0.to_lowercase());
        let title_prop = p["properties"]
            .as_object()
            .and_then(|m| m.iter().find(|(_, v)| v["type"] == "title"))
            .map_or_else(title_prop, |(k, _)| k.clone());
        let schema = match p["parent"]["data_source_id"].as_str() {
            Some(ds) => self.columns(ds).unwrap_or_default(),
            None => Vec::new(),
        };
        Ok(Doc {
            id: id.to_owned(),
            title: title_of(&p["properties"]),
            icon: Icon::parse(&p["icon"]),
            url: p["url"].as_str().unwrap_or_default().to_owned(),
            cover: cover_url(&p["cover"]),
            title_prop,
            schema,
            row_source: p["parent"]["data_source_id"].as_str().map(str::to_owned),
            body: Body::Page {
                props,
                blocks: self.children(id, 0)?,
            },
            edited: p["last_edited_time"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
        })
    }

    /// A database's first data source: where its rows and columns live.
    fn data_source(&self, database: &str) -> Result<(Value, String), String> {
        let d = self.send("GET", &format!("databases/{database}"), None)?;
        let ds = d["data_sources"][0]["id"]
            .as_str()
            .ok_or("This database has no data source the integration can read.")?
            .to_owned();
        Ok((d, ds))
    }

    /// A data source's columns, the title first and the rest by name.
    pub(crate) fn columns(&self, data_source: &str) -> Result<Vec<Column>, String> {
        let s = self.send("GET", &format!("data_sources/{data_source}"), None)?;
        let mut columns: Vec<Column> = s["properties"]
            .as_object()
            .map(|m| m.iter().map(|(name, v)| Column::parse(name, v)).collect())
            .unwrap_or_default();
        columns.sort_by_key(|c| (c.kind != "title", c.name.to_lowercase()));
        Ok(columns)
    }

    /// The list endpoint gives view IDs. Keep the requested view's own source
    /// so its filters and writes can never accidentally target another table.
    pub(crate) fn views(&self, database: &str) -> Result<Vec<View>, String> {
        let base = format!("views?database_id={database}");
        let mut path = base.clone();
        let mut seen = HashSet::new();
        let mut views = Vec::new();
        let mut cursors = HashSet::new();
        loop {
            let list = self.send("GET", &path, None)?;
            for id in list["results"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v["id"].as_str())
            {
                if !seen.insert(id.to_owned()) {
                    continue;
                }
                let view = View::parse(&self.send("GET", &format!("views/{id}"), None)?);
                if !view.id.is_empty() && view.layout != "dashboard" {
                    views.push(view);
                }
            }
            let Some(next) = next_cursor(&list, &mut cursors)? else {
                break;
            };
            path = format!("{base}&start_cursor={}", encode(&next));
        }
        Ok(views)
    }

    /// The rows of data source `source`, with a view's filter and sorts when given.
    pub fn query_rows(
        &self,
        source: &str,
        columns: &[Column],
        filter: Option<&Value>,
        sorts: Option<&Value>,
        mut cursor: Option<String>,
    ) -> Result<RowBatch, String> {
        // Lists return only the title unless asked for more; ask for every column shown.
        let props: String = columns
            .iter()
            .map(|c| format!("filter_properties[]={}", encode(&c.name)))
            .collect::<Vec<_>>()
            .join("&");
        let mut rows = Vec::new();
        let mut cursors = HashSet::new();
        if let Some(c) = &cursor {
            cursors.insert(c.clone());
        }
        while rows.len() < MAX_ROWS {
            let mut body =
                json!({ "page_size": 100.min(MAX_ROWS - rows.len()), "result_type": "page" });
            if let Some(f) = filter {
                body["filter"] = f.clone();
            }
            if let Some(s) = sorts {
                body["sorts"] = s.clone();
            }
            if let Some(c) = &cursor {
                body["start_cursor"] = json!(c);
            }
            // The query is read-only. One retry may recover a gateway fault,
            // but neither attempt may omit the saved filter, sort or cursor.
            let path = format!("data_sources/{source}/query?{props}");
            let v = match self.send("POST", &path, Some(body.clone())) {
                Err(e) if is_transient(&e) && e != BUSY => {
                    std::thread::sleep(Duration::from_millis(250));
                    self.send("POST", &path, Some(body))?
                }
                result => result?,
            };
            for r in v["results"].as_array().into_iter().flatten() {
                let props = &r["properties"];
                rows.push(Row {
                    id: r["id"].as_str().unwrap_or_default().to_owned(),
                    title: title_of(props),
                    icon: Icon::parse(&r["icon"]),
                    cells: columns.iter().map(|c| prop_cell(&props[&c.name])).collect(),
                });
            }
            cursor = next_cursor(&v, &mut cursors)?;
            if cursor.is_none() {
                break;
            }
        }
        Ok(RowBatch { rows, next: cursor })
    }

    /// Never change the scope of a saved view in response to an error.
    pub fn view_rows(
        &self,
        source: &str,
        columns: &[Column],
        filter: Option<&Value>,
        sorts: Option<&Value>,
    ) -> Result<RowBatch, String> {
        self.query_rows(source, columns, filter, sorts, None)
    }

    /// Database `id` when it's inline (drawn inside its page), else `None`: a page's child
    /// databases that are pages of their own show as links, so their rows aren't read.
    pub fn inline_database(&self, id: &str) -> Result<Option<Doc>, String> {
        let (d, ds) = self.data_source(id)?;
        if d["is_inline"].as_bool() != Some(true) {
            return Ok(None);
        }
        self.database_doc(id, &d, ds, None).map(Some)
    }

    fn database_doc(
        &self,
        id: &str,
        d: &Value,
        ds: String,
        preferred: Option<&str>,
    ) -> Result<Doc, String> {
        let mut views = self.views(id)?;
        if let Some(sources) = d["data_sources"]
            .as_array()
            .filter(|sources| sources.len() > 1)
        {
            for source in sources {
                let Some(source_id) = source["id"].as_str() else {
                    continue;
                };
                if !views.iter().any(|v| v.source.as_deref() == Some(source_id)) {
                    views.push(View::parse(&json!({
                        "id":format!("source-{source_id}"),
                        "name":source["name"].as_str().unwrap_or("All rows"),
                        "type":"table","data_source_id":source_id
                    })));
                }
            }
        }
        let selected = preferred.and_then(|id| views.iter().find(|v| v.id == id));
        let active = selected.or_else(|| views.first());
        let ds = active.and_then(|v| v.source.clone()).unwrap_or(ds);
        let columns = self.columns(&ds)?;
        let rows = self.view_rows(
            &ds,
            &columns,
            active.and_then(|v| v.filter.as_ref()),
            active.and_then(|v| v.sorts.as_ref()),
        )?;
        Ok(Doc {
            id: id.to_owned(),
            title: Text::parse(&d["title"]).to_plain(),
            icon: Icon::parse(&d["icon"]),
            url: d["url"].as_str().unwrap_or_default().to_owned(),
            cover: cover_url(&d["cover"]),
            title_prop: title_prop(),
            schema: Vec::new(),
            row_source: None,
            body: Body::Database {
                columns,
                rows: rows.rows,
                next_cursor: rows.next,
                result_view: selected.map(|v| v.id.clone()),
                views,
                source: ds,
                inline: d["is_inline"].as_bool() == Some(true),
            },
            edited: d["last_edited_time"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
        })
    }

    pub fn set_checked(&self, block: &str, checked: bool) -> Result<(), String> {
        self.send(
            "PATCH",
            &format!("blocks/{block}"),
            Some(json!({ "to_do": { "checked": checked } })),
        )
        .map(drop)
    }

    pub fn set_text(&self, block: &str, kind: &str, text: &Text) -> Result<(), String> {
        self.send(
            "PATCH",
            &format!("blocks/{block}"),
            Some(json!({ kind: { "rich_text": text.to_api() } })),
        )
        .map(drop)
    }

    /// Adds raw blocks to `parent` and returns the first one's ID.
    #[cfg(test)]
    pub fn append_json(&self, parent: &str, children: Value) -> Result<String, String> {
        let v = self.send(
            "PATCH",
            &format!("blocks/{parent}/children"),
            Some(json!({ "children": children })),
        )?;
        v["results"][0]["id"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| "Notion added nothing".to_owned())
    }

    /// Makes an inline database in page `page` with `props` as its properties, and returns its ID.
    #[cfg(test)]
    pub fn create_database(&self, page: &str, title: &str, props: Value) -> Result<String, String> {
        let d = self.send(
            "POST",
            "databases",
            Some(json!({
                "parent": { "type": "page_id", "page_id": page },
                "title": rich(title),
                "is_inline": true,
                "initial_data_source": { "properties": props },
            })),
        )?;
        d["id"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| "Notion made no database".to_owned())
    }

    /// Adds a block to a page, at the end or right after `after`, and returns the block Notion made.
    #[cfg(test)]
    pub fn append(&self, page: &str, new: &NewBlock, after: Option<&str>) -> Result<Block, String> {
        let at = after.map_or(Place::End, |a| Place::After(a.to_owned()));
        self.append_at(page, new, &at)
    }

    /// Adds a block inside `parent` (a page or a block) at `at`, and returns the block Notion made.
    pub fn append_at(&self, parent: &str, new: &NewBlock, at: &Place) -> Result<Block, String> {
        let mut body = json!({ "children": [new.to_json()] });
        match at {
            Place::Start => body["position"] = json!({ "type": "start" }),
            Place::After(a) => {
                body["position"] = json!({ "type": "after_block", "after_block": { "id": a } })
            }
            Place::End => {}
        }
        let v = self.send("PATCH", &format!("blocks/{parent}/children"), Some(body))?;
        let results = v["results"].as_array().cloned().unwrap_or_default();
        let made = match at {
            Place::After(a) => results
                .iter()
                .skip_while(|b| b["id"] != a.as_str())
                .nth(1)
                .or_else(|| results.iter().find(|b| b["type"] == new.kind)),
            Place::Start => results.first(),
            Place::End => results.last(),
        };
        let made = made.ok_or(MISSING_ID)?;
        assigned_id(made)?;
        Ok(Block::parse(made))
    }

    /// Sends a file to Notion and returns its upload id, for a block to show it.
    pub fn upload(&self, name: &str, mime: &str, bytes: &[u8]) -> Result<String, String> {
        let made = self.send(
            "POST",
            "file_uploads",
            Some(json!({ "mode": "single_part", "filename": name, "content_type": mime })),
        )?;
        let id = made["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("Notion didn't start the upload.")?
            .to_owned();
        let boundary = format!(
            "runtion-{:016x}",
            bytes.len() as u64 ^ 0x5eed_cafe_f00d_d00d
        );
        let mut body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: {mime}\r\n\r\n"
        )
        .into_bytes();
        body.extend_from_slice(bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        self.ensure_active()?;
        let res = self
            .agent
            .post(&format!("{}/file_uploads/{id}/send", self.api))
            .header("Authorization", &format!("Bearer {}", self.token))
            .header("Notion-Version", VERSION)
            .header(
                "Content-Type",
                &format!("multipart/form-data; boundary={boundary}"),
            )
            .send(&body[..])
            .map_err(transport_error)?;
        let v = decode_response(res)?;
        match v["status"].as_str() {
            Some("uploaded") => Ok(id),
            _ => Err(v["message"]
                .as_str()
                .unwrap_or("Notion didn't take the file.")
                .to_owned()),
        }
    }

    /// Where page `id` sits now.
    #[cfg(test)]
    pub fn parent_of(&self, id: &str) -> Result<Parent, String> {
        let v = self.send("GET", &format!("pages/{id}"), None)?;
        Ok(Parent::parse(&v["parent"]))
    }

    /// Moves page `id` into page `to`.
    pub fn move_page(&self, id: &str, to: &str) -> Result<(), String> {
        self.send(
            "POST",
            &format!("pages/{id}/move"),
            Some(json!({ "parent": { "type": "page_id", "page_id": to } })),
        )
        .map(drop)
    }

    /// Brings a deleted block back, where it was and with its children.
    pub fn restore_block(&self, block: &str) -> Result<(), String> {
        self.send(
            "PATCH",
            &format!("blocks/{block}"),
            Some(json!({ "in_trash": false })),
        )
        .map(drop)
    }

    pub fn delete_block(&self, block: &str) -> Result<(), String> {
        self.send("DELETE", &format!("blocks/{block}"), None)
            .map(drop)
    }

    /// Makes a page under a page or in a database, titled `title`.
    #[cfg(test)]
    pub fn create_page(
        &self,
        parent: &Parent,
        title_prop: &str,
        title: &str,
    ) -> Result<Item, String> {
        let source = match parent {
            Parent::Database(id) => Some(self.data_source(id)?.1),
            _ => None,
        };
        self.create_in(parent, source.as_deref(), title_prop, title)
    }

    pub fn create_in(
        &self,
        parent: &Parent,
        source: Option<&str>,
        title_prop: &str,
        title: &str,
    ) -> Result<Item, String> {
        let parent_json = match parent {
            Parent::Database(_) => {
                json!({ "data_source_id": source.filter(|s|!s.is_empty()).ok_or("Wait for the database to finish loading.")? })
            }
            Parent::Page(id) | Parent::Block(id) => json!({ "page_id": id }),
            Parent::Workspace => return Err("Pick a page to put the new page in.".to_owned()),
        };
        let body = json!({ "parent": parent_json, "properties": { title_prop: { "title": rich(title) } } });
        let v = self.send("POST", "pages", Some(body))?;
        Ok(Item {
            id: assigned_id(&v)?.to_owned(),
            kind: Kind::Page,
            title: title.to_owned(),
            icon: Icon::None,
            parent: parent.clone(),
            url: v["url"].as_str().unwrap_or_default().to_owned(),
        })
    }

    pub fn set_title(
        &self,
        page: &str,
        kind: Kind,
        title_prop: &str,
        title: &str,
    ) -> Result<(), String> {
        match kind {
            Kind::Page => self.send(
                "PATCH",
                &format!("pages/{page}"),
                Some(json!({ "properties": { title_prop: { "title": rich(title) } } })),
            ),
            Kind::Database => self.send(
                "PATCH",
                &format!("databases/{page}"),
                Some(json!({ "title": rich(title) })),
            ),
        }
        .map(drop)
    }

    pub fn trash(&self, page: &str, kind: Kind) -> Result<(), String> {
        let path = match kind {
            Kind::Page => format!("pages/{page}"),
            Kind::Database => format!("databases/{page}"),
        };
        self.send("PATCH", &path, Some(json!({ "in_trash": true })))
            .map(drop)
    }

    /// Changes a block with an update's `body`, such as `{"equation": {"expression": …}}`.
    pub fn patch_block(&self, block: &str, body: &Value) -> Result<(), String> {
        self.send("PATCH", &format!("blocks/{block}"), Some(body.clone()))
            .map(drop)
    }

    /// Changes a data source's properties: `props` maps a property's ID or name to its new
    /// definition, `{"name": …}` to rename it, or null to delete it.
    pub fn update_schema(&self, data_source: &str, props: &Value) -> Result<(), String> {
        self.send(
            "PATCH",
            &format!("data_sources/{data_source}"),
            Some(json!({ "properties": props })),
        )
        .map(drop)
    }

    pub fn set_prop(
        &self,
        page: &str,
        name: &str,
        kind: &str,
        value: &PropValue,
    ) -> Result<(), String> {
        let v = value.to_json(kind)?;
        self.send(
            "PATCH",
            &format!("pages/{page}"),
            Some(json!({ "properties": { name: v } })),
        )
        .map(drop)
    }

    /// Sets or clears a page's or database's emoji icon.
    pub fn set_icon(&self, id: &str, kind: Kind, emoji: Option<&str>) -> Result<(), String> {
        let icon = emoji.map_or(Value::Null, |e| json!({ "type": "emoji", "emoji": e }));
        self.send(
            "PATCH",
            &format!(
                "{}/{id}",
                if kind == Kind::Database {
                    "databases"
                } else {
                    "pages"
                }
            ),
            Some(json!({ "icon": icon })),
        )
        .map(drop)
    }

    pub fn remove_cover(&self, id: &str, kind: Kind) -> Result<(), String> {
        self.set_cover(id, kind, None)
    }

    /// Puts an image from `url` across the top of a page or database, or takes it off.
    pub fn set_cover(&self, id: &str, kind: Kind, url: Option<&str>) -> Result<(), String> {
        let cover = url.map_or(
            Value::Null,
            |u| json!({ "type": "external", "external": { "url": u } }),
        );
        self.send(
            "PATCH",
            &format!(
                "{}/{id}",
                if kind == Kind::Database {
                    "databases"
                } else {
                    "pages"
                }
            ),
            Some(json!({ "cover": cover })),
        )
        .map(drop)
    }

    /// Takes a page back out of the trash.
    pub fn restore(&self, id: &str, kind: Kind) -> Result<(), String> {
        self.send(
            "PATCH",
            &format!(
                "{}/{id}",
                if kind == Kind::Database {
                    "databases"
                } else {
                    "pages"
                }
            ),
            Some(json!({ "in_trash": false })),
        )
        .map(drop)
    }

    pub fn comments(&self, page: &str) -> Result<Vec<Comment>, String> {
        let mut results = Vec::new();
        let mut seen = HashSet::new();
        let mut cursors = HashSet::new();
        let base = format!("comments?block_id={page}&page_size=100");
        let mut path = base.clone();
        loop {
            let v = self.send("GET", &path, None)?;
            for c in v["results"].as_array().into_iter().flatten() {
                let Some(id) = c["id"].as_str() else { continue };
                if !seen.insert(id.to_owned()) {
                    continue;
                }
                results.push(Comment {
                    id: id.to_owned(),
                    text: Text::parse(&c["rich_text"]),
                    when: c["created_time"]
                        .as_str()
                        .map(pretty_date)
                        .unwrap_or_default(),
                    mine: c["created_by"]["id"]
                        .as_str()
                        .is_some_and(|by| self.own_ids().iter().any(|id| id == by)),
                    author: comment_author(c),
                });
            }
            let Some(next) = next_cursor(&v, &mut cursors)? else {
                break;
            };
            path = format!("{base}&start_cursor={}", encode(&next));
        }
        Ok(results)
    }

    pub fn update_comment(&self, id: &str, text: &Text) -> Result<(), String> {
        self.send(
            "PATCH",
            &format!("comments/{id}"),
            Some(json!({ "rich_text": text.to_api() })),
        )
        .map(drop)
    }

    pub fn delete_comment(&self, id: &str) -> Result<(), String> {
        self.send("DELETE", &format!("comments/{id}"), None)
            .map(drop)
    }

    /// Adds a comment to page `on`, or to block `on` when `block`.
    pub fn add_comment(&self, on: &str, text: &str, block: bool) -> Result<Comment, String> {
        let parent = if block {
            json!({ "block_id": on })
        } else {
            json!({ "page_id": on })
        };
        let c = self.send(
            "POST",
            "comments",
            Some(json!({ "parent": parent, "rich_text": rich(text) })),
        )?;
        Ok(Comment {
            id: assigned_id(&c)?.to_owned(),
            text: Text::parse(&c["rich_text"]),
            when: c["created_time"]
                .as_str()
                .map(pretty_date)
                .unwrap_or_default(),
            mine: true,
            author: comment_author(&c),
        })
    }

    /// The bytes behind a file URL (Notion's signed S3 links or an external image).
    pub fn download(&self, url: &str) -> Result<Vec<u8>, String> {
        self.ensure_active()?;
        let mut res = self.agent.get(url).call().map_err(|e| e.to_string())?;
        if res.status().as_u16() >= 400 {
            return Err(format!("The image answered {}.", res.status().as_u16()));
        }
        res.body_mut()
            .with_config()
            .limit(32 * 1024 * 1024)
            .read_to_vec()
            .map_err(|e| e.to_string())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Comment {
    pub id: String,
    pub text: Text,
    pub when: String,
    /// Written through this integration, which Notion credits to the person who connected it:
    /// the comments the API may let it change or delete.
    #[serde(default)]
    pub mine: bool,
    /// Who wrote it, as Notion shows the name.
    #[serde(default)]
    pub author: String,
}

fn comment_author(c: &Value) -> String {
    c["display_name"]["resolved_name"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// The token's owner and workspace, from `users/me`.
#[derive(Clone, Debug, PartialEq)]
pub struct Me {
    pub first_name: Option<String>,
    pub workspace_id: String,
    pub workspace_name: String,
}

/// Where a new block goes among its parent's children.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Place {
    Start,
    End,
    After(String),
}

/// Keep the API's closed set of write types when reading a queued job.
/// Unknown types cannot be replayed safely by this version.
pub(crate) type BlockType = &'static str;

pub(crate) fn block_type<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BlockType, D::Error> {
    let name = String::deserialize(d)?;
    [
        "paragraph",
        "heading_1",
        "heading_2",
        "heading_3",
        "bulleted_list_item",
        "numbered_list_item",
        "to_do",
        "toggle",
        "quote",
        "callout",
        "divider",
        "table_of_contents",
        "table_row",
        "code",
        "equation",
        "file",
        "pdf",
        "image",
        "video",
        "audio",
    ]
    .into_iter()
    .find(|&kind| kind == name)
    .ok_or_else(|| serde::de::Error::custom("unknown block type"))
}

/// A block to write: what the last line, Return, "Turn into" and indenting make.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewBlock {
    #[serde(deserialize_with = "block_type")]
    pub kind: BlockType,
    pub text: Text,
    pub checked: bool,
    pub toggle: bool,
    /// A callout's emoji.
    pub icon: Option<String>,
    /// A code block's language.
    pub language: Option<String>,
    /// An image's, file's, PDF's, video's or audio's upload, as Notion named it, and the
    /// file's name.
    pub upload: Option<String>,
    pub name: Option<String>,
    /// A table row's number of cells.
    pub width: usize,
}

impl NewBlock {
    pub fn paragraph(text: impl Into<String>) -> NewBlock {
        NewBlock::of_kind("paragraph", Text::plain(text))
    }

    pub fn of_kind(kind: &'static str, text: Text) -> NewBlock {
        NewBlock {
            kind,
            text,
            checked: false,
            toggle: false,
            icon: None,
            language: None,
            upload: None,
            name: None,
            width: 0,
        }
    }

    /// `b` written again with `text`, for blocks the API can't move or retype in place.
    pub fn like(b: &Block, text: Text) -> Option<NewBlock> {
        if text.has_fixed_content() {
            return None;
        }
        let kind = match &b.kind {
            BlockKind::Divider => "divider",
            BlockKind::TableOfContents => "table_of_contents",
            BlockKind::Code { code, language } => {
                return Some(NewBlock {
                    language: Some(language.clone()),
                    ..NewBlock::of_kind("code", Text::plain(code.clone()))
                });
            }
            k => k.api_name()?,
        };
        let mut new = NewBlock::of_kind(kind, text);
        match &b.kind {
            BlockKind::Todo { checked, .. } => new.checked = *checked,
            BlockKind::Heading { toggle, .. } => new.toggle = *toggle,
            BlockKind::Callout {
                icon: Icon::Emoji(e),
                ..
            } => new.icon = Some(e.clone()),
            _ => {}
        }
        Some(new)
    }

    /// Reads Notion's Markdown shortcuts at the start of a line: "# ", "## ", "### ", "- ",
    /// `* `, `1. `, `[] `, `[x] `, `> `, `---` and fenced code.
    pub fn from_markdown(line: &str) -> NewBlock {
        let shortcuts: [(&str, &str, bool); 13] = [
            ("### ", "heading_3", false),
            ("## ", "heading_2", false),
            ("# ", "heading_1", false),
            ("- [ ] ", "to_do", false),
            ("- [x] ", "to_do", true),
            ("[] ", "to_do", false),
            ("[ ] ", "to_do", false),
            ("[x] ", "to_do", true),
            ("- ", "bulleted_list_item", false),
            ("* ", "bulleted_list_item", false),
            ("1. ", "numbered_list_item", false),
            ("> ", "quote", false),
            ("``` ", "code", false),
        ];
        if line.trim() == "---" {
            return NewBlock::of_kind("divider", Text::default());
        }
        for (prefix, kind, checked) in shortcuts {
            if let Some(rest) = line.strip_prefix(prefix) {
                return NewBlock {
                    checked,
                    ..NewBlock::of_kind(kind, Text::plain(rest))
                };
            }
        }
        NewBlock::paragraph(line)
    }

    /// The block as the app holds it until Notion answers with the real one.
    pub fn local(&self, id: impl Into<String>) -> Block {
        let t = self.text.clone();
        let kind = match self.kind {
            "heading_1" => BlockKind::Heading {
                level: 1,
                text: t,
                toggle: self.toggle,
            },
            "heading_2" => BlockKind::Heading {
                level: 2,
                text: t,
                toggle: self.toggle,
            },
            "heading_3" => BlockKind::Heading {
                level: 3,
                text: t,
                toggle: self.toggle,
            },
            "bulleted_list_item" => BlockKind::Bulleted(t),
            "numbered_list_item" => BlockKind::Numbered(t),
            "to_do" => BlockKind::Todo {
                text: t,
                checked: self.checked,
            },
            "toggle" => BlockKind::Toggle(t),
            "quote" => BlockKind::Quote(t),
            "callout" => BlockKind::Callout {
                icon: Icon::Emoji(self.icon.clone().unwrap_or_else(|| "💡".into())),
                text: t,
            },
            "code" => BlockKind::Code {
                code: self.text.to_plain(),
                language: self.language.clone().unwrap_or_else(|| "plain text".into()),
            },
            "divider" => BlockKind::Divider,
            "table_of_contents" => BlockKind::TableOfContents,
            "equation" => BlockKind::Equation(self.text.to_plain()),
            "table_row" => BlockKind::TableRow(vec![Text::default(); self.width]),
            "file" | "pdf" | "video" | "audio" => BlockKind::Link {
                label: self.name.clone().unwrap_or_default(),
                url: String::new(),
                kind: self.kind.to_owned(),
            },
            "image" => BlockKind::Image {
                url: String::new(),
                caption: String::new(),
            },
            _ => BlockKind::Paragraph(t),
        };
        Block::new(id, kind)
    }

    fn to_json(&self) -> Value {
        let mut body = match self.kind {
            "divider" | "table_of_contents" => json!({}),
            "image" | "pdf" | "video" | "audio" => json!({
                "type": "file_upload",
                "file_upload": { "id": self.upload },
            }),
            "file" => json!({
                "type": "file_upload",
                "file_upload": { "id": self.upload },
                "name": self.name.as_deref().unwrap_or("File"),
            }),
            "code" => json!({
                "rich_text": self.text.to_api(),
                "language": self.language.as_deref().unwrap_or("plain text"),
            }),
            "equation" => json!({ "expression": self.text.to_plain() }),
            "table_row" => json!({ "cells": vec![Value::Array(Vec::new()); self.width] }),
            _ => json!({ "rich_text": self.text.to_api() }),
        };
        if self.toggle && self.kind.starts_with("heading_") {
            body["is_toggleable"] = json!(true);
        }
        if self.kind == "to_do" {
            body["checked"] = json!(self.checked);
        }
        if self.kind == "callout" {
            let emoji = self.icon.as_deref().unwrap_or("💡");
            body["icon"] = json!({ "type": "emoji", "emoji": emoji });
        }
        json!({ "object": "block", "type": self.kind, self.kind: body })
    }
}

const MISSING_ID: &str = "Notion did not return the new object's ID.";

fn assigned_id(object: &Value) -> Result<&str, String> {
    object["id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or_else(|| MISSING_ID.into())
}

fn transport_error(e: ureq::Error) -> String {
    use std::io::ErrorKind;
    match e {
        ureq::Error::Timeout(ureq::Timeout::Connect | ureq::Timeout::Resolve) => {
            UNREACHABLE.to_owned()
        }
        ureq::Error::Timeout(_) => SLOW.to_owned(),
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => UNREACHABLE.to_owned(),
        ureq::Error::Io(ref err)
            if matches!(
                err.kind(),
                ErrorKind::ConnectionRefused
                    | ErrorKind::NetworkUnreachable
                    | ErrorKind::NetworkDown
                    | ErrorKind::AddrNotAvailable
                    | ErrorKind::HostUnreachable
                    | ErrorKind::NotConnected
            ) =>
        {
            UNREACHABLE.to_owned()
        }
        ureq::Error::Io(_) => CONNECTION_LOST.to_owned(),
        e => e.to_string(),
    }
}

/// Check the HTTP status first. A gateway error may be HTML or have no body.
fn decode_response(mut res: ureq::http::Response<ureq::Body>) -> Result<Value, String> {
    let code = res.status().as_u16();
    match code {
        204 => Ok(Value::Null),
        401 => Err(AUTH_ERROR.to_owned()),
        404 => Err("This page isn't shared with the integration.".to_owned()),
        429 => Err(BUSY.to_owned()),
        500.. => Err(format!("{TROUBLE} ({code}).")),
        400.. => {
            let body = res.body_mut().read_json::<Value>().unwrap_or_default();
            Err(body["message"]
                .as_str()
                .map_or_else(|| format!("Notion answered {code}."), str::to_owned))
        }
        _ => res.body_mut().read_json().map_err(transport_error),
    }
}

pub const AUTH_ERROR: &str =
    "Notion didn't accept that token. Copy the secret again from the integration's page.";
const CONNECTION_LOST: &str = "The connection to Notion was interrupted.";
const UNREACHABLE: &str = "Couldn't reach Notion. Check your connection.";
const SLOW: &str = "Notion took too long to answer.";
const TROUBLE: &str = "Notion is having trouble";
const BUSY: &str = "Notion asked to slow down. It will be tried again.";

/// Whether error `e` passes on its own: no connection, a timeout, Notion's servers failing or
/// asking to slow down, rather than Notion refusing the change.
pub fn is_transient(e: &str) -> bool {
    e == UNREACHABLE || e == BUSY || uncertain(e)
}

/// A server error or interrupted reply does not tell us whether the write landed.
pub fn uncertain(e: &str) -> bool {
    e == SLOW || e == CONNECTION_LOST || e == MISSING_ID || e.starts_with(TROUBLE)
}

/// A property ID as views name it: data sources give the same IDs percent-encoded.
pub fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = b
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (b[i], hex) {
            (b'%', Some(v)) => {
                out.push(v);
                i += 3;
            }
            (c, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_owned())
}

/// A query-string value with everything but unreserved characters percent-encoded.
fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Plain text as Notion rich text, split into the 2,000-character pieces the API accepts.
fn rich(text: &str) -> Value {
    let chars: Vec<char> = text.chars().collect();
    let pieces: Vec<Value> = chars
        .chunks(2000)
        .map(|c| json!({ "type": "text", "text": { "content": c.iter().collect::<String>() } }))
        .collect();
    Value::Array(pieces)
}

/// A fresh page response intentionally omits folded subtrees. Carry the last
/// loaded copy until a children request confirms its replacement. A server leaf
/// is authoritative, so removing all children still clears the previous copy.
pub(crate) fn merge_children(incoming: &mut [Block], old: &mut [Block]) {
    if !old.iter().any(Block::has_children) {
        return;
    }
    let mut previous: std::collections::HashMap<_, _> = old
        .iter_mut()
        .filter(|b| !b.children.is_empty())
        .map(|b| (b.id.as_str(), &mut b.children))
        .collect();
    for b in incoming {
        if let Some(children) = previous.remove(b.id.as_str()) {
            if b.unloaded && b.children.is_empty() {
                b.children = std::mem::take(children);
            } else if !b.children.is_empty() {
                merge_children(&mut b.children, children);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rich_text_keeps_styles_and_links() {
        let v = json!([
            { "plain_text": "Bold ", "href": null, "annotations": { "bold": true, "color": "default" } },
            { "plain_text": "link", "href": "https://example.com", "annotations": { "color": "red_background" } }
        ]);
        let t = Text::parse(&v);
        assert_eq!(t.to_plain(), "Bold link");
        assert!(t.0[0].bold);
        assert_eq!(t.0[1].href.as_deref(), Some("https://example.com"));
        assert_eq!(t.0[1].background, Some(Tint::Red));
        assert!(!t.is_editable(), "the editor has no highlight");
    }

    #[test]
    fn mentions_and_equations_become_atoms() {
        let v = json!([
            { "type": "mention", "plain_text": "Roadmap", "href": "https://www.notion.so/abc",
              "mention": { "type": "page", "page": { "id": "abc" } }, "annotations": { "bold": true } },
            { "type": "mention", "plain_text": "@Today",
              "mention": { "type": "date", "date": { "start": "2026-12-11", "end": null } } },
            { "type": "equation", "plain_text": "e=mc^2", "equation": { "expression": "e=mc^2" } }
        ]);
        let t = Text::parse(&v);
        assert_eq!(
            t.0[0].atom,
            Some(Atom::Mention(
                json!({ "type": "page", "page": { "id": "abc" } })
            ))
        );
        assert!(matches!(t.0[1].atom, Some(Atom::Mention(_))));
        assert_eq!(t.0[2].atom, Some(Atom::Equation("e=mc^2".into())));
        assert!(t.is_editable());
        let api = t.to_api();
        assert_eq!(api[0]["annotations"]["bold"], true);
        assert_eq!(api[2]["equation"]["expression"], "e=mc^2");

        let preview = json!([{ "type": "mention", "plain_text": "github.com",
            "mention": { "type": "link_preview", "link_preview": { "url": "https://github.com" } } }]);
        assert!(
            !Text::parse(&preview).is_editable(),
            "the API can't write a link preview back"
        );
    }

    #[test]
    fn blocks_parse_from_the_api_shape() {
        let todo = Block::parse(
            &json!({ "id": "b1", "type": "to_do", "to_do": { "rich_text": [{ "plain_text": "Ship" }], "checked": true } }),
        );
        assert_eq!(
            todo.kind,
            BlockKind::Todo {
                text: Text::plain("Ship"),
                checked: true
            }
        );
        let h = Block::parse(
            &json!({ "id": "b2", "type": "heading_2", "heading_2": { "rich_text": [], "is_toggleable": true } }),
        );
        assert!(matches!(
            h.kind,
            BlockKind::Heading {
                level: 2,
                toggle: true,
                ..
            }
        ));
        let odd = Block::parse(&json!({ "id": "b3", "type": "template", "template": {} }));
        assert_eq!(odd.kind, BlockKind::Unsupported("template".into()));
        let link = Block::parse(
            &json!({ "id": "b4", "type": "link_to_page", "link_to_page": { "type": "page_id", "page_id": "p1" } }),
        );
        assert_eq!(
            link.kind,
            BlockKind::LinkToPage {
                id: "p1".into(),
                kind: Kind::Page
            }
        );
    }

    #[test]
    fn properties_read_as_one_line() {
        assert_eq!(
            prop_text(&json!({ "type": "status", "status": { "name": "In progress" } })),
            "In progress"
        );
        assert_eq!(
            prop_text(
                &json!({ "type": "multi_select", "multi_select": [{ "name": "a" }, { "name": "b" }] })
            ),
            "a, b"
        );
        assert_eq!(
            prop_text(&json!({ "type": "date", "date": { "start": "2026-12-10", "end": null } })),
            "Dec 10, 2026"
        );
        assert_eq!(prop_text(&json!({ "type": "number", "number": 3.0 })), "3");
        let status =
            prop_cell(&json!({ "type": "status", "status": { "name": "Done", "color": "green" } }));
        assert_eq!(status.tint, Some(Tint::Green));
        assert_eq!(
            prop_cell(&json!({ "type": "checkbox", "checkbox": true })).check,
            Some(true)
        );
    }

    #[test]
    fn markdown_shortcuts_pick_the_block_type() {
        assert_eq!(NewBlock::from_markdown("# Title").kind, "heading_1");
        assert_eq!(NewBlock::from_markdown("## Sub").text.to_plain(), "Sub");
        let todo = NewBlock::from_markdown("[x] Done");
        assert_eq!(
            (todo.kind, todo.checked, todo.text.to_plain().as_str()),
            ("to_do", true, "Done")
        );
        assert_eq!(NewBlock::from_markdown("- item").kind, "bulleted_list_item");
        assert_eq!(
            NewBlock::from_markdown("1. first").kind,
            "numbered_list_item"
        );
        assert_eq!(NewBlock::from_markdown("> said").kind, "quote");
        assert_eq!(NewBlock::from_markdown("---").kind, "divider");
        assert_eq!(NewBlock::from_markdown("#hashtag").kind, "paragraph");
    }

    #[test]
    fn new_blocks_serialise_as_the_api_expects() {
        let v = NewBlock::from_markdown("[] Ship").to_json();
        assert_eq!(v["type"], "to_do");
        assert_eq!(v["to_do"]["checked"], false);
        assert_eq!(v["to_do"]["rich_text"][0]["text"]["content"], "Ship");
    }

    #[test]
    fn property_values_serialise_by_type() {
        assert_eq!(
            PropValue::Check(true).to_json("checkbox"),
            Ok(json!({ "checkbox": true }))
        );
        assert_eq!(
            PropValue::Choose(Some("Done".into())).to_json("status"),
            Ok(json!({ "status": { "name": "Done" } }))
        );
        assert_eq!(
            PropValue::Choose(None).to_json("select"),
            Ok(json!({ "select": null }))
        );
        assert_eq!(
            PropValue::Text("3,5".into()).to_json("number"),
            Ok(json!({ "number": 3.5 }))
        );
        assert_eq!(
            PropValue::Text("2026-12-24".into()).to_json("date"),
            Ok(json!({ "date": { "start": "2026-12-24" } }))
        );
        assert!(PropValue::Text("24/12".into()).to_json("date").is_err());
        assert!(PropValue::Text("x".into()).to_json("formula").is_err());
    }

    #[test]
    fn long_text_splits_into_api_sized_pieces() {
        let v = rich(&"x".repeat(4500));
        assert_eq!(v.as_array().map(Vec::len), Some(3));
    }
}
