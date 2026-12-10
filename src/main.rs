//! Runtion: a native Notion client drawn by Rune. The sidebar is the workspace's page tree, the
//! main panel a page or a database, and Ctrl/⌘ K jumps anywhere. To-dos tick and plain text
//! edits in place; every write goes straight to Notion.
//!
//! ```sh
//! NOTION_TOKEN=ntn_… cargo run --release   # your workspace
//! cargo run                                # the built-in demo workspace
//! cargo run -- --snap out/page.png --scene page --theme dark --scale 2
//! ```

mod demo;
mod notion;
mod view;
mod worker;

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use std::time::Duration;

use rune::prefs::Prefs;
use rune::{AppSpec, Chord, Chrome, KeyEvent, TextEdit, Tx, WindowBackdrop, WindowOptions};
use rune_kit::TableState;
use rune_kit::shell::{self, PaneState};

use notion::{Block, BlockKind, Doc, Item, Kind, Parent};
use worker::{Done, Job, Worker};

static SEARCH: LazyLock<Chord> = LazyLock::new(|| Chord::parse("mod+k").expect("chord"));
static BACK: LazyLock<Chord> = LazyLock::new(|| Chord::parse("mod+[").expect("chord"));
static FORWARD: LazyLock<Chord> = LazyLock::new(|| Chord::parse("mod+]").expect("chord"));
static RELOAD: LazyLock<Chord> = LazyLock::new(|| Chord::parse("mod+r").expect("chord"));

const PREFS_ID: &str = "dev.runtion";
const NOTICE_SECS: f64 = 5.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Sync {
    /// No token: the built-in demo workspace.
    Demo,
    Loading,
    Ready,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Load {
    Idle,
    Loading,
    Failed(String),
}

pub struct Palette {
    pub query: TextEdit,
    pub cursor: usize,
}

pub struct Editing {
    pub block: String,
    pub edit: TextEdit,
}

pub struct App {
    pub items: Vec<Item>,
    pub sync: Sync,
    pub first_name: Option<String>,
    pub expanded: HashSet<String>,
    pub sidebar: PaneState,
    /// The page or database in the main panel.
    pub current: Option<String>,
    pub docs: HashMap<String, Doc>,
    pub load: Load,
    pub back: Vec<String>,
    pub forward: Vec<String>,
    pub open_toggles: HashSet<String>,
    pub table: TableState,
    pub palette: Option<Palette>,
    pub user_menu: bool,
    pub draft: TextEdit,
    pub editing: Option<Editing>,
    pub notice: Option<(String, f64)>,
    /// The code block whose Copy just ran, showing "Copied" until `copied_until`.
    pub copied: Option<String>,
    pub copied_until: f64,
    pub translucent: bool,
    /// Scenes set this to render the translucent look headless, where nothing blurs the desktop.
    pub assume_blur: bool,
    prefs: Prefs,
    worker: Option<Worker>,
    seq: u64,
    temp: u64,
}

impl App {
    fn new() -> App {
        App {
            items: Vec::new(),
            sync: Sync::Loading,
            first_name: None,
            expanded: HashSet::new(),
            sidebar: PaneState::new(264.0).range(200.0, 420.0),
            current: None,
            docs: HashMap::new(),
            load: Load::Idle,
            back: Vec::new(),
            forward: Vec::new(),
            open_toggles: HashSet::new(),
            table: TableState::new(),
            palette: None,
            user_menu: false,
            draft: TextEdit::new(""),
            editing: None,
            notice: None,
            copied: None,
            copied_until: 0.0,
            translucent: true,
            assume_blur: false,
            prefs: Prefs::memory(),
            worker: None,
            seq: 0,
            temp: 0,
        }
    }

    /// The demo workspace with Home open: the state scenes and tests start from.
    fn demo() -> App {
        let mut s = App::new();
        s.sync = Sync::Demo;
        s.items = demo::items();
        s.first_name = Some("Lasse".into());
        s.expanded.insert("journal".into());
        s.navigate("home", false);
        s
    }

    /// The window's first state: settings from the last session, and the demo workspace until
    /// `setup` finds a token and starts syncing.
    fn launch() -> App {
        let prefs = Prefs::open(PREFS_ID);
        let mut s = App::demo();
        s.translucent = prefs.get("translucent").unwrap_or(true);
        s.prefs = prefs;
        s
    }

    fn token() -> Option<String> {
        std::env::var("NOTION_TOKEN").ok().map(|t| t.trim().to_owned()).filter(|t| !t.is_empty())
    }

    pub fn item(&self, id: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    /// Pages and databases directly under `parent` (`None`: the sidebar's top level), by title.
    pub fn children_of(&self, parent: Option<&str>) -> Vec<&Item> {
        let known: HashSet<&str> = self.items.iter().map(|i| i.id.as_str()).collect();
        let mut v: Vec<&Item> = self
            .items
            .iter()
            .filter(|i| match (&i.parent, parent) {
                (Parent::Database(_), _) => false,
                (Parent::Page(p), Some(want)) => p == want,
                (Parent::Page(p), None) => !known.contains(p.as_str()),
                (Parent::Workspace | Parent::Block(_), None) => true,
                (_, Some(_)) => false,
            })
            .collect();
        v.sort_by(|a, b| rune_kit::natural_cmp(&a.title_or_untitled().to_lowercase(), &b.title_or_untitled().to_lowercase()));
        v
    }

    pub fn has_children(&self, id: &str) -> bool {
        self.items.iter().any(|i| matches!(&i.parent, Parent::Page(p) if p == id))
    }

    /// The trail from the top level down to `id`'s parent.
    pub fn ancestors(&self, id: &str) -> Vec<&Item> {
        let mut out = Vec::new();
        let mut at = self.item(id);
        while let Some(item) = at {
            let parent = match &item.parent {
                Parent::Page(p) | Parent::Database(p) => self.item(p),
                _ => None,
            };
            if let Some(p) = parent {
                if out.iter().any(|x: &&Item| x.id == p.id) {
                    break;
                }
                out.push(p);
            }
            at = parent;
        }
        out.reverse();
        out
    }

    pub fn kind_of(&self, id: &str) -> Kind {
        self.item(id).map_or(Kind::Page, |i| i.kind)
    }

    /// Opens a page or database; `record` puts the one we leave on the back stack.
    pub fn navigate(&mut self, id: &str, record: bool) {
        if self.current.as_deref() == Some(id) {
            return;
        }
        self.commit_edit();
        if record {
            if let Some(cur) = self.current.take() {
                self.back.push(cur);
            }
            self.forward.clear();
        }
        self.current = Some(id.to_owned());
        self.palette = None;
        self.draft = TextEdit::new("");
        self.table = TableState::new();
        for a in self.ancestors(id).into_iter().map(|a| a.id.clone()).collect::<Vec<_>>() {
            self.expanded.insert(a);
        }
        self.fetch(id);
    }

    fn fetch(&mut self, id: &str) {
        let kind = self.kind_of(id);
        match &self.worker {
            Some(w) => {
                self.seq += 1;
                self.load = Load::Loading;
                w.send(Job::Open { seq: self.seq, id: id.to_owned(), kind });
            }
            None => {
                self.load = Load::Idle;
                if !self.docs.contains_key(id) {
                    match demo::doc(id) {
                        Some(d) => {
                            self.docs.insert(id.to_owned(), d);
                        }
                        None => self.load = Load::Failed("This page isn't in the demo workspace.".into()),
                    }
                }
            }
        }
    }

    pub fn open_child_block(&mut self, title: &str, block_id: &str, kind: Kind) {
        let id = self.item(block_id).map(|i| i.id.clone()).or_else(|| {
            let cur = self.current.clone()?;
            self.items.iter().find(|i| i.kind == kind && i.parent == Parent::Page(cur.clone()) && i.title == title).map(|i| i.id.clone())
        });
        let id = id.unwrap_or_else(|| block_id.to_owned());
        if self.item(&id).is_none() {
            self.items.push(Item { id: id.clone(), kind, title: title.to_owned(), icon: notion::Icon::None, parent: self.current.clone().map_or(Parent::Workspace, Parent::Page), url: String::new() });
        }
        self.navigate(&id, true);
    }

    pub fn go_back(&mut self) {
        if let Some(prev) = self.back.pop() {
            if let Some(cur) = self.current.take() {
                self.forward.push(cur);
            }
            self.navigate(&prev, false);
        }
    }

    pub fn go_forward(&mut self) {
        if let Some(next) = self.forward.pop() {
            if let Some(cur) = self.current.take() {
                self.back.push(cur);
            }
            self.navigate(&next, false);
        }
    }

    pub fn reload(&mut self) {
        self.user_menu = false;
        if let Some(w) = &self.worker {
            self.sync = Sync::Loading;
            w.send(Job::Sync);
        }
        if let Some(id) = self.current.clone() {
            self.fetch(&id);
        }
    }

    pub fn toggle_expanded(&mut self, id: &str) {
        if !self.expanded.remove(id) {
            self.expanded.insert(id.to_owned());
        }
    }

    pub fn toggle_block(&mut self, id: &str) {
        if !self.open_toggles.remove(id) {
            self.open_toggles.insert(id.to_owned());
        }
    }

    pub fn toggle_translucent(&mut self) {
        self.translucent = !self.translucent;
        self.user_menu = false;
        if let Err(e) = self.prefs.set("translucent", &self.translucent) {
            self.notice = Some((format!("Couldn't save the setting: {e}"), f64::MAX));
        }
    }

    fn current_doc_mut(&mut self) -> Option<&mut Doc> {
        let id = self.current.clone()?;
        self.docs.get_mut(&id)
    }

    pub fn set_checked(&mut self, block: &str, checked: bool) {
        let Some(doc) = self.current_doc_mut() else { return };
        let Some(b) = doc.blocks_mut().and_then(|bs| notion::find_block_mut(bs, block)) else { return };
        if let BlockKind::Todo { checked: c, .. } = &mut b.kind {
            *c = checked;
        }
        if let Some(w) = &self.worker {
            w.send(Job::Check { block: block.to_owned(), checked });
        }
    }

    /// Starts editing a block's text in place, saving any other block being edited first.
    pub fn start_edit(&mut self, block: &str, tx: &mut Tx) {
        if self.editing.as_ref().is_some_and(|e| e.block == block) {
            return;
        }
        self.commit_edit();
        let text = self
            .current_doc_mut()
            .and_then(|d| d.blocks_mut())
            .and_then(|bs| notion::find_block_mut(bs, block))
            .and_then(|b| b.kind.text().map(notion::Text::to_plain));
        let Some(text) = text else { return };
        let mut edit = TextEdit::new(text.as_str());
        edit.anchor = text.len();
        edit.focus = text.len();
        edit.focused = true;
        self.editing = Some(Editing { block: block.to_owned(), edit });
        tx.focus(&format!("b-{block}/editor"), false);
    }

    /// Writes the block being edited back into the page and to Notion, if it changed.
    pub fn commit_edit(&mut self) {
        let Some(Editing { block, edit }) = self.editing.take() else { return };
        let text = edit.text.trim_end().to_owned();
        let Some(doc) = self.current_doc_mut() else { return };
        let Some(b) = doc.blocks_mut().and_then(|bs| notion::find_block_mut(bs, &block)) else { return };
        if b.kind.text().map(notion::Text::to_plain).as_deref() == Some(text.as_str()) {
            return;
        }
        let kind = b.kind.api_name();
        if let Some(t) = b.kind.text_mut() {
            *t = notion::Text::plain(text.clone());
        }
        if let (Some(w), Some(kind)) = (&self.worker, kind) {
            w.send(Job::Edit { block, kind, text });
        }
    }

    pub fn cancel_edit(&mut self) {
        self.editing = None;
    }

    /// Adds the draft as a paragraph at the end of the page and empties the field.
    pub fn append_draft(&mut self) {
        let text = self.draft.text.trim().to_owned();
        let Some(page) = self.current.clone() else { return };
        if text.is_empty() {
            return;
        }
        self.temp += 1;
        let temp = format!("new-{}", self.temp);
        let Some(blocks) = self.current_doc_mut().and_then(Doc::blocks_mut) else { return };
        blocks.push(Block::new(temp.clone(), BlockKind::Paragraph(notion::Text::plain(text.clone()))));
        self.draft.clear();
        if let Some(w) = &self.worker {
            w.send(Job::Append { page, text, temp });
        }
    }

    pub fn open_palette(&mut self, tx: &mut Tx) {
        self.user_menu = false;
        self.commit_edit();
        let mut query = TextEdit::new("");
        query.focused = true;
        self.palette = Some(Palette { query, cursor: 0 });
        tx.focus("palette-query", false);
    }

    /// What the palette lists for its query: every page and database whose title holds each word.
    pub fn palette_results(&self) -> Vec<&Item> {
        let Some(p) = &self.palette else { return Vec::new() };
        let q = p.query.text.trim().to_lowercase();
        if q.is_empty() {
            let mut seen = HashSet::new();
            let mut v: Vec<&Item> = self
                .back
                .iter()
                .rev()
                .chain(self.current.iter())
                .filter_map(|id| self.item(id))
                .filter(|i| seen.insert(i.id.clone()))
                .collect();
            for i in self.children_of(None) {
                if seen.insert(i.id.clone()) {
                    v.push(i);
                }
            }
            v.truncate(8);
            return v;
        }
        let words: Vec<&str> = q.split_whitespace().collect();
        let mut hits: Vec<(usize, &Item)> = self
            .items
            .iter()
            .filter_map(|i| {
                let t = i.title_or_untitled().to_lowercase();
                words.iter().all(|w| t.contains(w)).then(|| (if t.starts_with(words[0]) { 0 } else { 1 }, i))
            })
            .collect();
        hits.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| rune_kit::natural_cmp(&a.1.title, &b.1.title)));
        hits.into_iter().take(8).map(|(_, i)| i).collect()
    }

    pub fn palette_open_cursor(&mut self) {
        let Some(cursor) = self.palette.as_ref().map(|p| p.cursor) else { return };
        let id = self.palette_results().get(cursor).map(|i| i.id.clone());
        self.palette = None;
        if let Some(id) = id {
            self.navigate(&id, true);
        }
    }

    pub fn palette_move(&mut self, delta: isize) {
        let n = self.palette_results().len();
        if let Some(p) = &mut self.palette {
            if n > 0 {
                p.cursor = (p.cursor as isize + delta).rem_euclid(n as isize) as usize;
            }
        }
    }

    /// A Notion link to a page we know opens here; anything else goes to the browser.
    pub fn follow_link(&mut self, url: &str, tx: &mut Tx) {
        let hex: String = url.split(['?', '#']).next().unwrap_or(url).chars().rev().filter(char::is_ascii_hexdigit).take(32).collect::<Vec<_>>().into_iter().rev().collect();
        let local = (url.contains("notion.so") || url.starts_with('/'))
            .then(|| self.items.iter().find(|i| i.id.replace('-', "") == hex).map(|i| i.id.clone()))
            .flatten();
        match local {
            Some(id) => self.navigate(&id, true),
            None => {
                let full = if url.starts_with('/') { format!("https://www.notion.so{url}") } else { url.to_owned() };
                if let Err(e) = tx.open_url(&full) {
                    self.notice = Some((format!("Couldn't open the link: {e}"), tx.clock() + NOTICE_SECS));
                }
            }
        }
    }

    fn apply(&mut self, done: Done, now: f64) {
        match done {
            Done::Synced { items, name } => {
                self.sync = Sync::Ready;
                self.items = items;
                if name.is_some() {
                    self.first_name = name;
                }
                let stale = self.current.as_ref().is_none_or(|c| self.item(c).is_none());
                if stale {
                    let first = self.prefs.get::<String>("last").filter(|id| self.item(id).is_some()).or_else(|| self.children_of(None).first().map(|i| i.id.clone()));
                    self.current = None;
                    self.back.clear();
                    self.forward.clear();
                    self.docs.clear();
                    if let Some(id) = first {
                        self.navigate(&id, false);
                    }
                }
            }
            Done::SyncFailed(e) => self.sync = Sync::Failed(e),
            Done::Opened { seq, doc } => {
                if seq == self.seq {
                    self.load = Load::Idle;
                }
                if self.current.as_deref() == Some(doc.id.as_str()) {
                    let _ = self.prefs.set("last", &doc.id);
                }
                if let Some(item) = self.items.iter_mut().find(|i| i.id == doc.id) {
                    item.title.clone_from(&doc.title);
                    item.icon = doc.icon.clone();
                }
                let keep_edit = self.editing.as_ref().map(|e| e.block.clone());
                if keep_edit.is_some() && self.current.as_deref() == Some(doc.id.as_str()) {
                    return;
                }
                self.docs.insert(doc.id.clone(), doc);
            }
            Done::OpenFailed { seq, error } => {
                if seq == self.seq {
                    self.load = Load::Failed(error);
                }
            }
            Done::Appended { page, temp, block } => {
                if let Some(blocks) = self.docs.get_mut(&page).and_then(Doc::blocks_mut) {
                    if let Some(b) = blocks.iter_mut().find(|b| b.id == temp) {
                        *b = block;
                    }
                }
            }
            Done::WriteFailed(e) => self.notice = Some((format!("Couldn't save to Notion: {e}"), now + NOTICE_SECS)),
        }
    }
}

fn setup(s: &mut App, waker: rune::Waker) {
    if s.sync != Sync::Demo || std::env::var_os("RUNTION_DEMO").is_some() {
        return;
    }
    let Some(token) = App::token() else { return };
    let w = Worker::start(token, waker);
    w.send(Job::Sync);
    s.worker = Some(w);
    s.sync = Sync::Loading;
    s.items.clear();
    s.docs.clear();
    s.current = None;
    s.back.clear();
    s.expanded.clear();
    s.first_name = None;
}

fn poll(s: &mut App, now: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    if s.notice.as_ref().is_some_and(|(_, until)| now >= *until) {
        s.notice = None;
        changed = true;
    }
    if s.copied.is_some() && now >= s.copied_until {
        s.copied = None;
        changed = true;
    }
    let done = s.worker.as_ref().map(Worker::take).unwrap_or_default();
    for d in done {
        s.apply(d, now);
        changed = true;
    }
    if let Some((_, until)) = &s.notice {
        if until.is_finite() {
            tx.wake_after(Duration::from_secs_f64((until - now).max(0.05)));
        }
    }
    changed
}

fn on_key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if SEARCH.matches_tx(ev, tx) {
        if s.palette.is_some() {
            s.palette = None;
        } else {
            s.open_palette(tx);
        }
        return true;
    }
    if shell::is_sidebar_toggle(ev) {
        s.sidebar.toggle();
        return true;
    }
    if s.palette.is_some() {
        return false;
    }
    if BACK.matches_tx(ev, tx) {
        s.go_back();
        return true;
    }
    if FORWARD.matches_tx(ev, tx) {
        s.go_forward();
        return true;
    }
    if RELOAD.matches_tx(ev, tx) {
        s.reload();
        return true;
    }
    false
}

fn spec() -> AppSpec<App> {
    AppSpec::<App> {
        min_size: Some((720.0, 480.0)),
        scenes: &[
            ("page", |_| {}),
            ("reading", |s| s.navigate("reading", true)),
            ("database", |s| s.navigate("roadmap", true)),
            ("row", |s| {
                s.navigate("roadmap", true);
                s.navigate("r2", true);
            }),
            ("toggle-open", |s| {
                s.open_toggles.insert("h-tg".into());
            }),
            ("palette", |s| {
                s.palette = Some(Palette { query: TextEdit::new(""), cursor: 0 });
            }),
            ("palette-query", |s| {
                s.palette = Some(Palette { query: TextEdit::new("jou"), cursor: 1 });
            }),
            ("editing", |s| {
                let mut edit = TextEdit::new("Write the release notes for Friday");
                edit.focused = true;
                s.editing = Some(Editing { block: "h-t2".into(), edit });
            }),
            ("menu", |s| s.user_menu = true),
            ("loading", |s| {
                s.docs.clear();
                s.load = Load::Loading;
            }),
            ("sync-loading", |s| {
                s.items.clear();
                s.docs.clear();
                s.current = None;
                s.first_name = None;
                s.sync = Sync::Loading;
            }),
            ("error", |s| {
                s.docs.clear();
                s.load = Load::Failed("This page isn't shared with the integration.".into());
            }),
            ("empty-page", |s| s.navigate("recipes", true)),
            ("notice", |s| s.notice = Some(("Couldn't save to Notion: Notion took too long to answer.".into(), f64::MAX))),
            ("collapsed", |s| s.sidebar = PaneState::new(264.0).range(200.0, 420.0).collapsed()),
            ("glass", |s| s.assume_blur = true),
            ("glass-menu", |s| {
                s.assume_blur = true;
                s.user_menu = true;
            }),
            ("solid", |s| s.translucent = false),
        ],
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        ..AppSpec::new("Runtion", (1180.0, 760.0), App::launch, view::view)
    }
}

fn main() {
    rune::prewarm_gpu();
    let backdrop = if cfg!(target_os = "windows") { WindowBackdrop::Acrylic } else { WindowBackdrop::Blur };
    let chrome = Chrome { full_size_content: true, traffic_lights: Some((18.0, 21.0)), drag_regions: true };
    let mut options = WindowOptions::default();
    options.transparent = true;
    rune::App::new(spec())
        .chrome(chrome)
        .window_options(options)
        .window_backdrop(backdrop)
        .run();
}

#[cfg(test)]
mod tests;
