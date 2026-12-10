//! The Notion side: the workspace's pages and databases, page content as blocks, and the few
//! writes the app makes. Everything here blocks, so it only runs on worker threads.

use std::time::Duration;

use serde_json::{Value, json};

const API: &str = "https://api.notion.com/v1";
const VERSION: &str = "2022-06-28";
/// Blocks nested deeper than this load when their toggle opens, not with the page.
const MAX_DEPTH: u8 = 4;
/// Database rows fetched for one view.
const MAX_ROWS: usize = 500;

#[derive(Clone, Debug, PartialEq)]
pub enum Icon {
    None,
    Emoji(String),
}

impl Icon {
    fn parse(v: &Value) -> Icon {
        match v.get("type").and_then(Value::as_str) {
            Some("emoji") => v["emoji"].as_str().map_or(Icon::None, |e| Icon::Emoji(e.to_owned())),
            _ => Icon::None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Page,
    Database,
}

#[derive(Clone, Debug, PartialEq, Eq)]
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
            Some("block_id") => Parent::Block(id("block_id")),
            _ => Parent::Workspace,
        }
    }
}

/// A page or database the integration can see: one entry of the sidebar and the search palette.
#[derive(Clone, Debug, PartialEq)]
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
        if self.title.trim().is_empty() { "Untitled" } else { &self.title }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
    fn parse(name: &str) -> Option<(Tint, bool)> {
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
}

/// One styled run of Notion rich text.
#[derive(Clone, Debug, Default, PartialEq)]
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
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Text(pub Vec<Run>);

impl Text {
    pub fn plain(s: impl Into<String>) -> Text {
        Text(vec![Run { text: s.into(), ..Run::default() }])
    }

    pub fn to_plain(&self) -> String {
        self.0.iter().map(|r| r.text.as_str()).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|r| r.text.is_empty())
    }

    /// Whether editing it as plain text loses nothing: no styles, links or mentions.
    pub fn is_simple(&self) -> bool {
        self.0.iter().all(|r| {
            !r.bold && !r.italic && !r.code && !r.strike && !r.underline && r.color.is_none() && r.background.is_none() && r.href.is_none()
        })
    }

    fn parse(v: &Value) -> Text {
        let runs = v
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|r| {
                        let ann = &r["annotations"];
                        let flag = |k: &str| ann[k].as_bool().unwrap_or(false);
                        let (color, background) = match ann["color"].as_str().and_then(Tint::parse) {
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
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        Text(runs)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum BlockKind {
    Paragraph(Text),
    Heading { level: u8, text: Text, toggle: bool },
    Bulleted(Text),
    Numbered(Text),
    Todo { text: Text, checked: bool },
    Toggle(Text),
    Quote(Text),
    Callout { icon: Icon, text: Text },
    Code { code: String, language: String },
    Divider,
    ChildPage(String),
    ChildDatabase(String),
    Table { header_row: bool },
    TableRow(Vec<Text>),
    Columns,
    Column,
    /// A bookmark, embed, file, image, PDF, video or link preview: shown as a link to open.
    Link { label: String, url: String },
    Equation(String),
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

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub id: String,
    pub kind: BlockKind,
    pub children: Vec<Block>,
}

impl Block {
    pub fn new(id: impl Into<String>, kind: BlockKind) -> Block {
        Block { id: id.into(), kind, children: Vec::new() }
    }

    pub fn with(mut self, children: Vec<Block>) -> Block {
        self.children = children;
        self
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
            "to_do" => BlockKind::Todo { text: text(), checked: body["checked"].as_bool().unwrap_or(false) },
            "toggle" => BlockKind::Toggle(text()),
            "quote" => BlockKind::Quote(text()),
            "callout" => BlockKind::Callout { icon: Icon::parse(&body["icon"]), text: text() },
            "code" => BlockKind::Code {
                code: text().to_plain(),
                language: body["language"].as_str().unwrap_or("plain text").to_owned(),
            },
            "divider" => BlockKind::Divider,
            "child_page" => BlockKind::ChildPage(body["title"].as_str().unwrap_or_default().to_owned()),
            "child_database" => BlockKind::ChildDatabase(body["title"].as_str().unwrap_or_default().to_owned()),
            "table" => BlockKind::Table { header_row: body["has_column_header"].as_bool().unwrap_or(false) },
            "table_row" => BlockKind::TableRow(body["cells"].as_array().map(|c| c.iter().map(Text::parse).collect()).unwrap_or_default()),
            "column_list" => BlockKind::Columns,
            "column" => BlockKind::Column,
            "equation" => BlockKind::Equation(body["expression"].as_str().unwrap_or_default().to_owned()),
            "bookmark" | "embed" | "link_preview" | "file" | "pdf" | "image" | "video" | "audio" => {
                let caption = Text::parse(&body["caption"]).to_plain();
                let name = body["name"].as_str().unwrap_or_default();
                let url = url(body);
                let label = [caption.as_str(), name, url.as_str()]
                    .into_iter()
                    .find(|s| !s.is_empty())
                    .map_or_else(|| title_case(ty), str::to_owned);
                BlockKind::Link { label, url }
            }
            other => BlockKind::Unsupported(other.replace('_', " ")),
        };
        Block::new(v["id"].as_str().unwrap_or_default(), kind)
    }
}

fn title_case(s: &str) -> String {
    let s = s.replace('_', " ");
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub name: String,
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: String,
    pub title: String,
    pub icon: Icon,
    /// One display string per column, in the database's column order.
    pub cells: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    Page { props: Vec<(String, String)>, blocks: Vec<Block> },
    Database { columns: Vec<Column>, rows: Vec<Row> },
}

/// One opened page or database.
#[derive(Clone, Debug, PartialEq)]
pub struct Doc {
    pub id: String,
    pub title: String,
    pub icon: Icon,
    pub url: String,
    pub body: Body,
}

impl Doc {
    pub fn blocks_mut(&mut self) -> Option<&mut Vec<Block>> {
        match &mut self.body {
            Body::Page { blocks, .. } => Some(blocks),
            Body::Database { .. } => None,
        }
    }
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

fn title_of(props: &Value) -> String {
    props
        .as_object()
        .and_then(|m| m.values().find(|p| p["type"] == "title"))
        .map(|p| Text::parse(&p["title"]).to_plain())
        .unwrap_or_default()
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// "2026-12-10" or "2026-12-10T08:00:00.000Z" as "Dec 10, 2026".
pub fn pretty_date(iso: &str) -> String {
    let date = iso.get(..10).unwrap_or(iso);
    let mut parts = date.split('-');
    match (parts.next(), parts.next().and_then(|m| m.parse::<usize>().ok()), parts.next().and_then(|d| d.parse::<u32>().ok())) {
        (Some(y), Some(m @ 1..=12), Some(d)) => format!("{} {d}, {y}", MONTHS[m - 1]),
        _ => iso.to_owned(),
    }
}

/// A property value as one line of text.
fn prop_text(p: &Value) -> String {
    let ty = p["type"].as_str().unwrap_or_default();
    let v = &p[ty];
    let names = |a: &Value, key: &str| -> String {
        a.as_array().map(|a| a.iter().filter_map(|x| x[key].as_str()).collect::<Vec<_>>().join(", ")).unwrap_or_default()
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
        "checkbox" => if v.as_bool().unwrap_or(false) { "Yes" } else { "No" }.to_owned(),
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
                "boolean" => if v["boolean"].as_bool().unwrap_or(false) { "Yes" } else { "No" }.to_owned(),
                "date" => v["date"]["start"].as_str().map(pretty_date).unwrap_or_default(),
                _ => String::new(),
            }
        }
        "rollup" => match v["type"].as_str() {
            Some("number") => v["number"].as_f64().map(fmt_number).unwrap_or_default(),
            Some("array") => v["array"].as_array().map_or(String::new(), |a| a.iter().map(prop_text).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")),
            Some("date") => v["date"]["start"].as_str().map(pretty_date).unwrap_or_default(),
            _ => String::new(),
        },
        _ => String::new(),
    }
}

fn fmt_number(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 { format!("{}", n as i64) } else { format!("{n:.2}") }
}

pub struct Client {
    agent: ureq::Agent,
    token: String,
}

impl Client {
    pub fn new(token: String) -> Client {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(30)))
            .http_status_as_error(false)
            .build()
            .into();
        Client { agent, token }
    }

    fn send(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
        let url = format!("{API}/{path}");
        let auth = format!("Bearer {}", self.token);
        let mut tries = 0;
        loop {
            tries += 1;
            let res = match (method, &body) {
                ("GET", _) => self.agent.get(&url).header("Authorization", &auth).header("Notion-Version", VERSION).call(),
                ("PATCH", Some(b)) => self.agent.patch(&url).header("Authorization", &auth).header("Notion-Version", VERSION).send_json(b),
                (_, b) => self
                    .agent
                    .post(&url)
                    .header("Authorization", &auth)
                    .header("Notion-Version", VERSION)
                    .send_json(b.clone().unwrap_or_else(|| json!({}))),
            };
            let mut res = res.map_err(|e| match e {
                ureq::Error::Timeout(_) => "Notion took too long to answer.".to_owned(),
                ureq::Error::Io(_) | ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => "Couldn't reach Notion. Check your connection.".to_owned(),
                e => e.to_string(),
            })?;
            let status = res.status().as_u16();
            if status == 429 && tries < 4 {
                std::thread::sleep(Duration::from_millis(400 * tries));
                continue;
            }
            let v: Value = res.body_mut().read_json().map_err(|e| e.to_string())?;
            if status >= 400 {
                return Err(match status {
                    401 => "Notion didn't accept the token. Check NOTION_TOKEN.".to_owned(),
                    404 => "This page isn't shared with the integration.".to_owned(),
                    _ => v["message"].as_str().map_or_else(|| format!("Notion answered {status}."), str::to_owned),
                });
            }
            return Ok(v);
        }
    }

    /// Every page and database shared with the integration.
    pub fn workspace(&self) -> Result<Vec<Item>, String> {
        let mut items = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut body = json!({ "page_size": 100 });
            if let Some(c) = &cursor {
                body["start_cursor"] = json!(c);
            }
            let v = self.send("POST", "search", Some(body))?;
            for r in v["results"].as_array().into_iter().flatten() {
                let kind = if r["object"] == "database" { Kind::Database } else { Kind::Page };
                if r["archived"].as_bool().unwrap_or(false) || r["in_trash"].as_bool().unwrap_or(false) {
                    continue;
                }
                let title = match kind {
                    Kind::Database => Text::parse(&r["title"]).to_plain(),
                    Kind::Page => title_of(&r["properties"]),
                };
                items.push(Item {
                    id: r["id"].as_str().unwrap_or_default().to_owned(),
                    kind,
                    title,
                    icon: Icon::parse(&r["icon"]),
                    parent: Parent::parse(&r["parent"]),
                    url: r["url"].as_str().unwrap_or_default().to_owned(),
                });
            }
            match (v["has_more"].as_bool(), v["next_cursor"].as_str()) {
                (Some(true), Some(c)) => cursor = Some(c.to_owned()),
                _ => break,
            }
        }
        Ok(items)
    }

    /// The first name of the person who added the integration, when Notion says.
    pub fn owner_first_name(&self) -> Option<String> {
        let v = self.send("GET", "users/me", None).ok()?;
        let name = v["bot"]["owner"]["user"]["name"].as_str().or_else(|| v["name"].as_str())?;
        name.split_whitespace().next().map(str::to_owned)
    }

    fn children(&self, id: &str, depth: u8) -> Result<Vec<Block>, String> {
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut path = format!("blocks/{id}/children?page_size=100");
            if let Some(c) = &cursor {
                path.push_str(&format!("&start_cursor={c}"));
            }
            let v = self.send("GET", &path, None)?;
            for raw in v["results"].as_array().into_iter().flatten() {
                let mut b = Block::parse(raw);
                let nested = raw["has_children"].as_bool().unwrap_or(false)
                    && !matches!(b.kind, BlockKind::ChildPage(_) | BlockKind::ChildDatabase(_));
                if nested && depth < MAX_DEPTH {
                    b.children = self.children(&b.id, depth + 1)?;
                }
                out.push(b);
            }
            match (v["has_more"].as_bool(), v["next_cursor"].as_str()) {
                (Some(true), Some(c)) => cursor = Some(c.to_owned()),
                _ => break,
            }
        }
        Ok(out)
    }

    pub fn open(&self, id: &str, kind: Kind) -> Result<Doc, String> {
        match kind {
            Kind::Page => self.page(id),
            Kind::Database => self.database(id),
        }
    }

    fn page(&self, id: &str) -> Result<Doc, String> {
        let p = self.send("GET", &format!("pages/{id}"), None)?;
        let mut props = Vec::new();
        if let Some(m) = p["properties"].as_object() {
            for (name, v) in m {
                if v["type"] != "title" {
                    props.push((name.clone(), prop_text(v)));
                }
            }
        }
        props.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
        Ok(Doc {
            id: id.to_owned(),
            title: title_of(&p["properties"]),
            icon: Icon::parse(&p["icon"]),
            url: p["url"].as_str().unwrap_or_default().to_owned(),
            body: Body::Page { props, blocks: self.children(id, 0)? },
        })
    }

    fn database(&self, id: &str) -> Result<Doc, String> {
        let d = self.send("GET", &format!("databases/{id}"), None)?;
        let mut columns: Vec<Column> = d["properties"]
            .as_object()
            .map(|m| m.iter().map(|(name, v)| Column { name: name.clone(), kind: v["type"].as_str().unwrap_or_default().to_owned() }).collect())
            .unwrap_or_default();
        columns.sort_by_key(|c| (c.kind != "title", c.name.to_lowercase()));
        let mut rows = Vec::new();
        let mut cursor: Option<String> = None;
        while rows.len() < MAX_ROWS {
            let mut body = json!({ "page_size": 100 });
            if let Some(c) = &cursor {
                body["start_cursor"] = json!(c);
            }
            let v = self.send("POST", &format!("databases/{id}/query"), Some(body))?;
            for r in v["results"].as_array().into_iter().flatten() {
                let props = &r["properties"];
                rows.push(Row {
                    id: r["id"].as_str().unwrap_or_default().to_owned(),
                    title: title_of(props),
                    icon: Icon::parse(&r["icon"]),
                    cells: columns.iter().map(|c| prop_text(&props[&c.name])).collect(),
                });
            }
            match (v["has_more"].as_bool(), v["next_cursor"].as_str()) {
                (Some(true), Some(c)) => cursor = Some(c.to_owned()),
                _ => break,
            }
        }
        Ok(Doc {
            id: id.to_owned(),
            title: Text::parse(&d["title"]).to_plain(),
            icon: Icon::parse(&d["icon"]),
            url: d["url"].as_str().unwrap_or_default().to_owned(),
            body: Body::Database { columns, rows },
        })
    }

    pub fn set_checked(&self, block: &str, checked: bool) -> Result<(), String> {
        self.send("PATCH", &format!("blocks/{block}"), Some(json!({ "to_do": { "checked": checked } }))).map(drop)
    }

    pub fn set_text(&self, block: &str, kind: &str, text: &str) -> Result<(), String> {
        self.send("PATCH", &format!("blocks/{block}"), Some(json!({ kind: { "rich_text": rich(text) } }))).map(drop)
    }

    /// Adds a paragraph at the end of a page and returns the block Notion made.
    pub fn append(&self, page: &str, text: &str) -> Result<Block, String> {
        let body = json!({ "children": [{ "object": "block", "type": "paragraph", "paragraph": { "rich_text": rich(text) } }] });
        let v = self.send("PATCH", &format!("blocks/{page}/children"), Some(body))?;
        v["results"].as_array().and_then(|r| r.last()).map(Block::parse).ok_or_else(|| "Notion didn't return the new block.".to_owned())
    }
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
        assert!(!t.is_simple());
    }

    #[test]
    fn blocks_parse_from_the_api_shape() {
        let todo = Block::parse(&json!({ "id": "b1", "type": "to_do", "to_do": { "rich_text": [{ "plain_text": "Ship" }], "checked": true } }));
        assert_eq!(todo.kind, BlockKind::Todo { text: Text::plain("Ship"), checked: true });
        let h = Block::parse(&json!({ "id": "b2", "type": "heading_2", "heading_2": { "rich_text": [], "is_toggleable": true } }));
        assert!(matches!(h.kind, BlockKind::Heading { level: 2, toggle: true, .. }));
        let odd = Block::parse(&json!({ "id": "b3", "type": "breadcrumb", "breadcrumb": {} }));
        assert_eq!(odd.kind, BlockKind::Unsupported("breadcrumb".into()));
    }

    #[test]
    fn properties_read_as_one_line() {
        assert_eq!(prop_text(&json!({ "type": "status", "status": { "name": "In progress" } })), "In progress");
        assert_eq!(prop_text(&json!({ "type": "multi_select", "multi_select": [{ "name": "a" }, { "name": "b" }] })), "a, b");
        assert_eq!(prop_text(&json!({ "type": "date", "date": { "start": "2026-12-10", "end": null } })), "Dec 10, 2026");
        assert_eq!(prop_text(&json!({ "type": "number", "number": 3.0 })), "3");
    }

    #[test]
    fn long_text_splits_into_api_sized_pieces() {
        let v = rich(&"x".repeat(4500));
        assert_eq!(v.as_array().map(Vec::len), Some(3));
    }
}
