//! Runtion: a native Notion client drawn by Rune. The sidebar is the workspace's page tree, the
//! main panel a page or a database, and Ctrl/⌘ K jumps anywhere. Pages are written to in place:
//! to-dos tick, plain text edits, new lines take Notion's Markdown shortcuts, blocks turn into
//! other blocks or go away, and pages are made, renamed and moved to the trash. Every write goes
//! straight to Notion, and the last copy of the workspace stays on disk for offline reading.
//!
//! ```sh
//! NOTION_TOKEN=ntn_… cargo run --release   # your workspace
//! cargo run                                # the built-in demo workspace
//! cargo run -- --snap out/page.png --scene page --theme dark --scale 2
//! ```

mod blocks;
mod cache;
mod code;
mod database;
mod demo;
mod editing;
mod editor;
mod export;
mod filters;
mod icons;
mod mentions;
mod notion;
mod paste;
mod schema;
mod secret;
mod settings;
mod style;
mod tables;
mod tabs;
mod ui;
mod undo;
mod updater;
mod view;
mod worker;

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use std::time::Duration;

use rune::prefs::Prefs;
use rune::{
    AppSpec, Chord, Chrome, Image, ImageCache, KeyEvent, PointerPress, TextEdit, Tx,
    WindowBackdrop, WindowOptions,
};
use rune_kit::shell::{self, PaneState};

use notion::{Block, BlockKind, Body, Comment, Doc, Item, Kind, NewBlock, Parent, PropValue};
use worker::{Done, Job, Worker};

static SEARCH: LazyLock<Chord> = LazyLock::new(|| Chord::parse("mod+k").expect("chord"));
static SEARCH_P: LazyLock<Chord> = LazyLock::new(|| Chord::parse("mod+p").expect("chord"));
static NEW_PAGE: LazyLock<Chord> = LazyLock::new(|| Chord::parse("mod+n").expect("chord"));
static BACK: LazyLock<Chord> = LazyLock::new(|| Chord::parse("mod+[").expect("chord"));
static FORWARD: LazyLock<Chord> = LazyLock::new(|| Chord::parse("mod+]").expect("chord"));
static RELOAD: LazyLock<Chord> = LazyLock::new(|| Chord::parse("mod+r").expect("chord"));
static COMMENTS: LazyLock<Chord> = LazyLock::new(|| Chord::parse("mod+shift+m").expect("chord"));
static NEW_TAB: LazyLock<Chord> = LazyLock::new(|| Chord::parse("mod+t").expect("chord"));
static CLOSE_TAB: LazyLock<Chord> = LazyLock::new(|| Chord::parse("mod+w").expect("chord"));
static NEXT_TAB: LazyLock<Chord> = LazyLock::new(|| Chord::parse("ctrl+tab").expect("chord"));
static SETTINGS: LazyLock<Chord> = LazyLock::new(|| Chord::parse("mod+,").expect("chord"));
static PREV_TAB: LazyLock<Chord> = LazyLock::new(|| Chord::parse("ctrl+shift+tab").expect("chord"));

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
    /// "Move to": the page being moved, and the palette lists where it can go.
    pub moving: Option<String>,
    cursor: usize,
    /// The query the cursor was moved for; typing puts the cursor back on the first result.
    cursor_for: String,
}

impl Palette {
    pub fn new(query: &str) -> Palette {
        let mut query = TextEdit::new(query);
        query.focused = true;
        Palette {
            query,
            moving: None,
            cursor: 0,
            cursor_for: String::new(),
        }
    }

    pub fn cursor(&self) -> usize {
        if self.query.text == self.cursor_for {
            self.cursor
        } else {
            0
        }
    }
}

/// A board card on the move: which row, the lane under the pointer, and whether it has moved
/// yet (a press that doesn't is a click).
#[derive(Clone, Debug, PartialEq)]
pub struct CardDrag {
    pub row: String,
    pub over: Option<String>,
    pub moved: bool,
}

/// Marks a board lane by its value, so a point under the pointer finds the lane.
#[derive(Clone, Debug, PartialEq)]
pub struct LaneRef(pub String);

/// A property being typed into: on which page (`None`: the open one), which property, and
/// the draft.
pub struct PropEdit {
    pub page: Option<String>,
    pub name: String,
    pub edit: TextEdit,
}

pub struct Editing {
    pub block: String,
    pub edit: TextEdit,
    /// The text as the editor first read it back, to tell whether anything changed.
    pub before: notion::Text,
}

/// Which menu is open, and where.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuAt {
    /// The account menu on the sidebar's user row.
    Account,
    /// The current page's "More" menu in the toolbar.
    Page,
    /// A sidebar row's context menu.
    Nav(String, PointerPress),
    /// A block's context menu.
    Block(String, PointerPress),
    /// A block's menu from its hover handle.
    Handle(String),
    /// The choices of a select, status or multi-select property.
    Prop(String),
    /// The same for another row than the open page: a table cell or the side peek.
    Cell(String, String),
    /// The database's Filter and Sort buttons' property lists.
    AddFilter,
    AddSort,
    /// A column header's menu, by column, and the header's + for a new property.
    Column(usize),
    /// A code block's language menu.
    CodeLang(String),
    AddProperty,
    /// The emoji picker for the page's icon.
    Icon,
    /// The cover gallery.
    Cover,
    /// A comment's Edit and Delete menu.
    Comment(String),
    /// The workspace switcher at the top of the sidebar.
    Workspace,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Comments {
    Loading,
    Ready(Vec<Comment>),
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DbView {
    /// The saved view showing, by id; `None` is the first.
    pub view: Option<String>,
    /// Filters and sorts built with the Filter and Sort buttons.
    pub rules: Vec<filters::Rule>,
    pub sorts: Vec<(usize, bool)>,
    /// The filter being edited, by index, and whether its conditions are listed.
    pub rule_open: Option<usize>,
    pub op_open: bool,
    /// The column menu's Type submenu is open.
    pub type_open: bool,
    /// The month a calendar view shows, when moved off the one it opened on.
    pub month: Option<(i32, u32)>,
    pub board: bool,
    pub filter: String,
}

/// Where the updater is.
#[derive(Clone, Debug, PartialEq)]
pub enum Update {
    Idle,
    Checking,
    UpToDate,
    /// A newer release, waiting for the person when automatic installs are off.
    Available(updater::Release),
    Installing(String),
    /// Installed; it runs from the next start.
    Ready(String),
    Failed(String),
}

/// The updater's thread: one check or install at a time, answers posted for `poll`.
pub struct Updates {
    done: std::sync::Arc<std::sync::Mutex<Vec<Update>>>,
    waker: rune::Waker,
}

impl Updates {
    fn run(&self, release: Option<updater::Release>, install: bool) {
        let done = std::sync::Arc::clone(&self.done);
        let waker = std::sync::Arc::clone(&self.waker);
        let _ = std::thread::Builder::new()
            .name("runtion-update".into())
            .spawn(move || {
                let post = |u: Update| {
                    done.lock().expect("update results").push(u);
                    waker();
                };
                let release = match release {
                    Some(r) => r,
                    None => match updater::check() {
                        Ok(Some(r)) => r,
                        Ok(None) => return post(Update::UpToDate),
                        Err(e) => return post(Update::Failed(e)),
                    },
                };
                if !install {
                    return post(Update::Available(release));
                }
                post(Update::Installing(release.version.clone()));
                post(match updater::install(&release) {
                    Ok(()) => Update::Ready(release.version),
                    Err(e) => Update::Failed(e),
                });
            });
    }

    fn take(&self) -> Vec<Update> {
        std::mem::take(&mut *self.done.lock().expect("update results"))
    }
}

/// The "Connect Notion" dialog.
pub struct Connect {
    pub edit: TextEdit,
    pub error: Option<String>,
    pub checking: bool,
}

/// Where the token came from: the environment wins over the vault, and only a vault token can
/// be disconnected from inside the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenSource {
    Env,
    Vault,
}

/// What checking a pasted token found: the token and the owner's first name, a note when the
/// vault refused it (the app still connects for this session), or why Notion said no.
type Checked = Result<(String, notion::Me, Option<String>), String>;

pub struct Trashed {
    pub id: String,
    pub kind: Kind,
    pub title: String,
    pub items: Vec<Item>,
    pub until: f64,
}

pub struct App {
    pub items: Vec<Item>,
    pub sync: Sync,
    pub first_name: Option<String>,
    pub expanded: HashSet<String>,
    pub sidebar: PaneState,
    pub comments_pane: PaneState,
    /// The page or database in the main panel.
    pub current: Option<String>,
    pub docs: HashMap<String, Doc>,
    pub load: Load,
    pub offline: bool,
    pub back: Vec<String>,
    pub forward: Vec<String>,
    pub open_toggles: HashSet<String>,
    /// Toggles whose blocks are being read.
    pub loading_toggles: HashSet<String>,
    pub palette: Option<Palette>,
    pub menu: Option<MenuAt>,
    /// The "Turn into" submenu of the block menu.
    pub submenu: bool,
    pub draft: TextEdit,
    /// Where the next line goes: right after this block, or at the end of the page.
    pub draft_after: Option<String>,
    pub editing: Option<Editing>,
    /// Whether the window last drew dark, so the editor colours text for the theme on show.
    pub dark: std::cell::Cell<bool>,
    /// The window's size and whether it's maximized, as last drawn, and as last kept for the
    /// next launch (with when it last changed, so a drag-resize is kept once it settles).
    pub window: std::cell::Cell<Option<Frame>>,
    saved_window: Option<Frame>,
    window_moved_at: f64,
    /// The tabs, each with a page and its own history.
    pub tabs: tabs::Tabs,
    pub hover_tab: Option<String>,
    /// The sidebar row under the pointer, which shows its ⋯.
    pub hover_nav: Option<String>,
    /// Pages pinned to the top of the sidebar.
    pub favorites: Vec<String>,
    /// Pages opened lately, newest first: what search shows before anything is typed.
    pub recent: Vec<String>,
    /// A view's rows are on their way.
    pub view_loading: bool,
    /// The value being typed into the open filter.
    pub rule_edit: TextEdit,
    /// When to look whether the open page changed in Notion, and when to sync the sidebar.
    next_refresh: f64,
    next_sync: f64,
    /// A sync the app started itself, which shows no spinner and no error.
    quiet_sync: bool,
    /// Pages with a font, small text, full width or lock of their own.
    pub page_looks: HashMap<String, style::PageLook>,
    /// How pages without a look of their own appear, the theme, what opens at launch, and
    /// whether the settings window is open.
    pub default_look: style::PageLook,
    pub theme: settings::Theme,
    pub startup: settings::Startup,
    pub settings_open: bool,
    /// The workspaces connected on this computer, each with its token in the vault: id and name.
    pub workspaces: Vec<(String, String)>,
    /// The one showing.
    pub workspace: Option<String>,
    /// A token saved before workspaces had their own vault entries, moved to its own on sync.
    legacy_token: Option<String>,
    /// Undo and redo across the page's blocks.
    pub history: undo::History,
    /// How many times the view has run: the steps one input records undo together.
    pub view_runs: std::cell::Cell<u64>,
    /// A block being dragged by its handle.
    pub drag: Option<editing::BlockDrag>,
    /// The link being typed for the selection in the block being edited.
    pub link_draft: Option<TextEdit>,
    /// The selection toolbar's text colours are showing.
    pub colors_open: bool,
    /// The "/" menu's highlighted row, for the query it was picked under.
    pub slash_active: (String, usize),
    /// A "/" menu closed with Escape: its block and where its "/" is.
    pub slash_closed: Option<(String, usize)>,
    /// The "@" menu's highlighted row (for the query it was picked in) and the "@" it was
    /// closed on, as for "/".
    pub mention_active: (String, usize),
    pub mention_closed: Option<(String, usize)>,
    /// The workspace's people, by id and name, to mention.
    pub people: Vec<(String, String)>,
    /// A block's field that isn't being edited, holding a press's caret until its focus opens it.
    pub standin: Option<(String, TextEdit)>,
    /// The caret of the block being edited and where its field is, as last drawn, in window
    /// points: whether Up and Down leave the block.
    pub caret: std::cell::Cell<Option<[f32; 4]>>,
    pub field_rect: rune::Live<[f32; 4]>,
    /// The top-level block under the pointer, which shows its handle.
    pub hover_block: Option<String>,
    pub title_edit: Option<TextEdit>,
    pub confirm_trash: Option<String>,
    /// The column whose deletion waits for a yes.
    pub confirm_prop: Option<usize>,
    /// The name typed into an open column menu.
    pub col_name: TextEdit,
    /// What's typed into an open select menu: narrows the choices, or names a new one.
    pub option_query: TextEdit,
    /// The page just moved to the trash, for Undo, until the time stored with it.
    pub trashed: Option<Trashed>,
    /// A property being typed into: its name and the draft.
    pub prop_edit: Option<PropEdit>,
    /// The row open in the side peek, and its title while it's being typed.
    pub peek: Option<String>,
    pub peek_title: Option<TextEdit>,
    /// A board card being dragged to another lane.
    pub card_drag: Option<CardDrag>,
    pub peek_pane: PaneState,
    pub comments: HashMap<String, Comments>,
    /// The block whose comments the pane shows; `None` shows the page's.
    pub comment_on: Option<String>,
    /// Pages whose blocks were asked for their comments this session.
    pub scanned: HashSet<String>,
    pub comment_draft: TextEdit,
    /// A comment being edited, and its text.
    pub comment_edit: Option<(String, TextEdit)>,
    pub hover_comment: Option<String>,
    pub db: DbView,
    pub db_filter: TextEdit,
    pub images: HashMap<String, Result<Image, String>>,
    /// Child databases already asked whether they're inline, so each is asked once.
    pub asked_inline: HashSet<String>,
    /// The code or equation block being written in, and the stand-in a code field takes its
    /// first press with.
    pub code_edit: Option<code::CodeEdit>,
    pub code_standin: Option<(String, TextEdit)>,
    /// What a field typed into after its dialog or editor closed edits: nothing that's kept.
    pub spare_edit: TextEdit,
    /// The page icon picker's search, tab and skin tone.
    pub emoji: notra_ui::EmojiPickerState,
    /// The table cell being written in, and the stand-in a cell takes its first press with.
    pub cell_edit: Option<tables::CellEdit>,
    pub cell_standin: Option<((String, usize), TextEdit)>,
    /// Display math, drawn off the UI thread; it wakes the window when a render finishes.
    pub math: rune_kit::math::Client,
    pub notice: Option<(String, f64)>,
    /// The code block whose Copy just ran, showing "Copied" until `copied_until`.
    pub copied: Option<String>,
    pub copied_until: f64,
    pub translucent: bool,
    /// Scenes set this to render the translucent look headless, where nothing blurs the desktop.
    pub assume_blur: bool,
    pub update: Update,
    /// Install updates as soon as they're found.
    pub auto_update: bool,
    updates: Option<Updates>,
    next_update_check: f64,
    pub connect: Option<Connect>,
    pub token_source: Option<TokenSource>,
    checked: std::sync::Arc<std::sync::Mutex<Vec<Checked>>>,
    waker: Option<rune::Waker>,
    image_cache: Option<ImageCache>,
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
            comments_pane: PaneState::new(320.0).range(260.0, 480.0).collapsed(),
            current: None,
            docs: HashMap::new(),
            load: Load::Idle,
            offline: false,
            back: Vec::new(),
            forward: Vec::new(),
            open_toggles: HashSet::new(),
            loading_toggles: HashSet::new(),
            palette: None,
            menu: None,
            submenu: false,
            draft: TextEdit::new(""),
            draft_after: None,
            editing: None,
            dark: std::cell::Cell::new(true),
            standin: None,
            tabs: tabs::Tabs::default(),
            hover_tab: None,
            hover_nav: None,
            favorites: Vec::new(),
            recent: Vec::new(),
            view_loading: false,
            rule_edit: TextEdit::new(""),
            confirm_prop: None,
            col_name: TextEdit::new(""),
            option_query: TextEdit::new(""),
            next_refresh: 0.0,
            next_sync: 0.0,
            quiet_sync: false,
            page_looks: HashMap::new(),
            default_look: style::PageLook::default(),
            theme: settings::Theme::System,
            startup: settings::Startup::LastPage,
            settings_open: false,
            workspaces: Vec::new(),
            workspace: None,
            legacy_token: None,
            history: undo::History::default(),
            view_runs: std::cell::Cell::new(0),
            drag: None,
            link_draft: None,
            colors_open: false,
            slash_active: (String::new(), 0),
            slash_closed: None,
            mention_active: (String::new(), 0),
            mention_closed: None,
            people: Vec::new(),
            caret: std::cell::Cell::new(None),
            field_rect: rune::Live::new([0.0; 4]),
            hover_block: None,
            title_edit: None,
            confirm_trash: None,
            trashed: None,
            prop_edit: None,
            peek: None,
            peek_title: None,
            card_drag: None,
            peek_pane: PaneState::new(420.0).range(340.0, 640.0),
            comments: HashMap::new(),
            comment_on: None,
            scanned: HashSet::new(),
            comment_draft: TextEdit::new(""),
            comment_edit: None,
            hover_comment: None,
            db: DbView::default(),
            db_filter: TextEdit::new(""),
            images: HashMap::new(),
            asked_inline: HashSet::new(),
            code_edit: None,
            code_standin: None,
            emoji: notra_ui::EmojiPickerState::default(),
            spare_edit: TextEdit::new(""),
            cell_edit: None,
            cell_standin: None,
            math: rune_kit::math::Client::default(),
            notice: None,
            copied: None,
            copied_until: 0.0,
            translucent: true,
            assume_blur: false,
            update: Update::Idle,
            auto_update: true,
            updates: None,
            next_update_check: 0.0,
            connect: None,
            token_source: None,
            checked: std::sync::Arc::default(),
            waker: None,
            image_cache: None,
            prefs: Prefs::memory(),
            window: std::cell::Cell::new(None),
            saved_window: None,
            window_moved_at: 0.0,
            worker: None,
            seq: 0,
            temp: 0,
        }
    }

    /// The demo workspace with Home open: the state scenes and tests start from.
    fn demo() -> App {
        let mut s = App::new();
        s.comments
            .insert("h-t3".into(), Comments::Ready(demo::block_comments()));
        s.sync = Sync::Demo;
        s.items = demo::items();
        s.people = demo::people();
        s.first_name = Some("Lasse".into());
        s.expanded.insert("journal".into());
        s.navigate("home", false);
        s
    }

    /// The window's first state: settings from the last session, and the demo workspace until
    /// `setup` finds a token and starts syncing.
    fn launch() -> App {
        // Scenes, snapshots and scripts start from nothing, so every render is the same and none
        // of them touch the settings a real session keeps.
        let rendering =
            std::env::args().any(|a| matches!(a.as_str(), "--snap" | "--scene" | "--script"));
        let prefs = if rendering {
            Prefs::memory()
        } else {
            Prefs::open(PREFS_ID)
        };
        let mut s = App::demo();
        s.translucent = prefs.get("translucent").unwrap_or(true);
        s.auto_update = prefs.get("auto_update").unwrap_or(true);
        if let Some(w) = prefs.get::<f32>("sidebar") {
            s.sidebar = PaneState::new(w).range(200.0, 420.0);
        }
        s.favorites = prefs.get("favorites").unwrap_or_default();
        s.recent = prefs.get("recent").unwrap_or_default();
        s.page_looks = prefs.get("page_looks").unwrap_or_default();
        s.default_look = prefs.get("default_look").unwrap_or_default();
        s.theme = prefs.get("theme").unwrap_or_default();
        s.startup = prefs.get("startup").unwrap_or_default();
        s.workspaces = prefs.get("workspaces").unwrap_or_default();
        s.workspace = prefs.get("workspace");
        let frame = prefs.get::<Frame>("window");
        s.window.set(frame);
        s.saved_window = frame;
        s.prefs = prefs;
        s
    }

    fn token() -> Option<String> {
        std::env::var("NOTION_TOKEN")
            .ok()
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())
    }

    /// Changes waiting for Notion to be reachable again, while the oldest can't get through.
    pub fn waiting_writes(&self) -> Option<usize> {
        self.worker.as_ref().and_then(Worker::waiting)
    }

    fn send(&self, job: Job) {
        if let Some(w) = &self.worker {
            w.send(job);
        }
    }

    fn next_temp(&mut self) -> String {
        self.temp += 1;
        format!("local-{}", self.temp)
    }

    fn say(&mut self, msg: impl Into<String>, now: f64) {
        self.notice = Some((msg.into(), now + NOTICE_SECS));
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
        v.sort_by(|a, b| {
            rune_kit::natural_cmp(
                &a.title_or_untitled().to_lowercase(),
                &b.title_or_untitled().to_lowercase(),
            )
        });
        v
    }

    pub fn has_children(&self, id: &str) -> bool {
        self.items
            .iter()
            .any(|i| matches!(&i.parent, Parent::Page(p) if p == id))
    }

    /// The trail from the top level down to `id`'s parent.
    pub fn ancestors(&self, id: &str) -> Vec<&Item> {
        let mut out: Vec<&Item> = Vec::new();
        let mut at = self.item(id);
        while let Some(item) = at {
            let parent = match &item.parent {
                Parent::Page(p) | Parent::Database(p) => self.item(p),
                _ => None,
            };
            if let Some(p) = parent {
                if out.iter().any(|x| x.id == p.id) {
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

    pub fn current_doc(&self) -> Option<&Doc> {
        self.docs.get(self.current.as_deref()?)
    }

    fn current_doc_mut(&mut self) -> Option<&mut Doc> {
        let id = self.current.clone()?;
        self.docs.get_mut(&id)
    }

    fn current_blocks_mut(&mut self) -> Option<&mut Vec<Block>> {
        self.current_doc_mut().and_then(Doc::blocks_mut)
    }

    /// Opens a page or database; `record` puts the one we leave on the back stack.
    pub fn navigate(&mut self, id: &str, record: bool) {
        if self.current.as_deref() == Some(id) {
            return;
        }
        self.commit_edit();
        self.commit_code();
        self.commit_cell();
        self.commit_title();
        self.prop_edit = None;
        self.peek = None;
        self.comment_on = None;
        self.history.clear();
        if record {
            if let Some(cur) = self.current.take() {
                self.back.push(cur);
            }
            self.forward.clear();
        }
        self.current = Some(id.to_owned());
        self.palette = None;
        self.menu = None;
        self.draft = TextEdit::new("");
        self.draft_after = None;
        self.db = DbView::default();
        self.db_filter = TextEdit::new("");
        for a in self
            .ancestors(id)
            .into_iter()
            .map(|a| a.id.clone())
            .collect::<Vec<_>>()
        {
            self.expanded.insert(a);
        }
        self.fetch(id);
        if self.comments_pane.is_open() {
            self.load_comments();
        }
        self.recent.retain(|r| r != id);
        self.recent.insert(0, id.to_owned());
        self.recent.truncate(20);
        let _ = self.prefs.set("recent", &self.recent);
        self.save_tabs();
    }

    fn fetch(&mut self, id: &str) {
        let kind = self.kind_of(id);
        if self.worker.is_some() {
            self.seq += 1;
            self.load = Load::Loading;
            self.send(Job::Open {
                seq: self.seq,
                id: id.to_owned(),
                kind,
            });
            return;
        }
        self.load = Load::Idle;
        if !self.docs.contains_key(id) {
            let fallback = self.item(id).map(|i| Doc {
                id: i.id.clone(),
                title: i.title.clone(),
                icon: i.icon.clone(),
                url: i.url.clone(),
                cover: None,
                title_prop: "title".into(),
                schema: Vec::new(),
                body: Body::Page {
                    props: Vec::new(),
                    blocks: Vec::new(),
                },
                edited: String::new(),
            });
            match demo::doc(id).or(fallback) {
                Some(d) => {
                    self.docs.insert(id.to_owned(), d);
                }
                None => self.load = Load::Failed("This page isn't in the demo workspace.".into()),
            }
        }
        self.want_databases(id);
    }

    /// Opens a database row in the side peek, beside the database, loading it if it isn't.
    pub fn open_peek(&mut self, id: &str) {
        self.menu = None;
        self.commit_prop_edit(0.0);
        self.peek = Some(id.to_owned());
        if self.docs.contains_key(id) {
            return;
        }
        if self.worker.is_some() {
            self.send(Job::Open {
                seq: 0,
                id: id.to_owned(),
                kind: Kind::Page,
            });
        } else if let Some(d) = demo::doc(id) {
            self.docs.insert(id.to_owned(), d);
        }
    }

    pub fn close_peek(&mut self) {
        self.commit_prop_edit(0.0);
        self.commit_peek_title();
        self.peek = None;
    }

    /// A card's gesture on a board: a click opens its row, a drag to another lane gives the
    /// row that lane's value of property `column`.
    pub fn drag_card(&mut self, row: &str, column: &str, d: &mut rune::Drag, tx: &mut Tx) {
        match d.phase {
            rune::Phase::Down => {
                self.card_drag = Some(CardDrag {
                    row: row.to_owned(),
                    over: None,
                    moved: false,
                });
            }
            rune::Phase::Move => {
                let Some(drag) = self.card_drag.as_mut() else {
                    return;
                };
                if !drag.moved && d.dx.abs().max(d.dy.abs()) < 4.0 {
                    tx.live_only();
                    return;
                }
                drag.moved = true;
                let [x, y] = d.window_point();
                tx.element_at(x, y, |s: &mut App, picked, _| {
                    let lane = picked.and_then(|p| p.data::<LaneRef>().map(|l| l.0.clone()));
                    if let Some(drag) = s.card_drag.as_mut() {
                        drag.over = lane;
                    }
                });
            }
            rune::Phase::Up => {
                let Some(drag) = self.card_drag.take() else {
                    return;
                };
                if d.cancelled() {
                    return;
                }
                if !drag.moved {
                    self.open_row(row);
                    return;
                }
                let now = self.prop_cell(row, column).map(|c| c.text);
                if let Some(lane) = drag.over.filter(|l| now.as_ref() != Some(l)) {
                    let value = (!lane.is_empty()).then_some(lane);
                    self.set_prop_on(Some(row), column, PropValue::Choose(value), tx.clock());
                }
            }
        }
    }

    /// Opens a page here, or in a new tab when `new_tab` (Ctrl/Cmd held on the click).
    pub fn go(&mut self, id: &str, new_tab: bool) {
        if new_tab {
            self.open_in_new_tab(id);
        } else {
            self.navigate(id, true);
        }
    }

    pub fn open_child_block(&mut self, title: &str, block_id: &str, kind: Kind, new_tab: bool) {
        let id = self.item(block_id).map(|i| i.id.clone()).or_else(|| {
            let cur = self.current.clone()?;
            self.items
                .iter()
                .find(|i| {
                    i.kind == kind && i.parent == Parent::Page(cur.clone()) && i.title == title
                })
                .map(|i| i.id.clone())
        });
        let id = id.unwrap_or_else(|| block_id.to_owned());
        if self.item(&id).is_none() {
            let parent = self.current.clone().map_or(Parent::Workspace, Parent::Page);
            self.items.push(Item {
                id: id.clone(),
                kind,
                title: title.to_owned(),
                icon: notion::Icon::None,
                parent,
                url: String::new(),
            });
        }
        self.go(&id, new_tab);
    }

    pub fn open_row(&mut self, id: &str) {
        if self.item(id).is_none() {
            let row = match self.current_doc().map(|d| &d.body) {
                Some(Body::Database { rows, .. }) => rows.iter().find(|r| r.id == id).cloned(),
                _ => None,
            };
            let Some(r) = row else { return };
            let db = self.current.clone().unwrap_or_default();
            self.items.push(Item {
                id: r.id.clone(),
                kind: Kind::Page,
                title: r.title,
                icon: r.icon,
                parent: Parent::Database(db),
                url: String::new(),
            });
        }
        self.navigate(id, true);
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
        self.menu = None;
        if self.worker.is_some() {
            self.sync = Sync::Loading;
            self.send(Job::Sync);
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
            if let Some(page) = self.current.clone() {
                self.load_toggles(&page);
            }
        }
    }

    /// Reads the blocks inside page `page`'s open toggles that haven't been read yet.
    fn load_toggles(&mut self, page: &str) {
        let Some(Body::Page { blocks, .. }) = self.docs.get(page).map(|d| &d.body) else {
            return;
        };
        fn walk(bs: &[Block], open: &HashSet<String>, out: &mut Vec<String>) {
            for b in bs {
                if b.unloaded && open.contains(&b.id) {
                    out.push(b.id.clone());
                }
                walk(&b.children, open, out);
            }
        }
        let mut want = Vec::new();
        walk(blocks, &self.open_toggles, &mut want);
        for block in want {
            if self.worker.is_some() && self.loading_toggles.insert(block.clone()) {
                self.send(Job::Children {
                    page: page.to_owned(),
                    block,
                });
            }
        }
    }

    pub fn toggle_translucent(&mut self) {
        self.translucent = !self.translucent;
        self.menu = None;
        if let Err(e) = self.prefs.set("translucent", &self.translucent) {
            self.notice = Some((format!("Couldn't save the setting: {e}"), f64::MAX));
        }
    }

    pub fn open_connect(&mut self, tx: &mut Tx) {
        self.menu = None;
        let mut edit = TextEdit::new("");
        edit.set_secure(true);
        edit.focused = true;
        self.connect = Some(Connect {
            edit,
            error: None,
            checking: false,
        });
        tx.focus("connect-token", false);
    }

    /// Checks the pasted token with Notion off the UI thread, then saves it to the vault.
    pub fn submit_connect(&mut self) {
        let Some(c) = &mut self.connect else { return };
        if c.checking {
            return;
        }
        let token = c.edit.text.trim().to_owned();
        if token.is_empty() {
            c.error = Some("Paste the integration's secret first.".into());
            return;
        }
        if !(token.starts_with("ntn_") || token.starts_with("secret_")) {
            c.error =
                Some("That doesn't look like an integration secret. They start with ntn_.".into());
            return;
        }
        c.checking = true;
        c.error = None;
        let (out, waker) = (std::sync::Arc::clone(&self.checked), self.waker.clone());
        let _ = std::thread::Builder::new().name("runtion-connect".into()).spawn(move || {
            let result = notion::Client::new(token.clone()).me().map(|me| {
                let note = secret::save_for(&me.workspace_id, &token).err().map(|e| format!("Connected, but {} didn't keep the token ({e}), so you'll paste it again next time.", secret::vault_name()));
                (token, me, note)
            });
            out.lock().expect("connect results").push(result);
            if let Some(w) = waker {
                w();
            }
        });
    }

    /// Switches from the demo (or another workspace) to the one behind `token`.
    fn go_live(&mut self, token: String, source: TokenSource) {
        let Some(waker) = self.waker.clone() else {
            return;
        };
        let w = Worker::start(token, waker);
        w.send(Job::Sync);
        w.send(Job::People);
        self.worker = Some(w);
        self.token_source = Some(source);
        self.sync = Sync::Loading;
        self.items.clear();
        self.docs.clear();
        self.images.clear();
        self.comments.clear();
        self.current = None;
        self.back.clear();
        self.forward.clear();
        self.expanded.clear();
        self.first_name = None;
        self.editing = None;
        self.title_edit = None;
        self.tabs = tabs::Tabs::default();
        self.history.clear();
    }

    /// Keeps a workspace in the list on this computer, with its name as Notion has it now.
    fn remember_workspace(&mut self, me: &notion::Me) {
        if me.workspace_id.is_empty() {
            return;
        }
        match self.workspaces.iter_mut().find(|w| w.0 == me.workspace_id) {
            Some(w) => w.1.clone_from(&me.workspace_name),
            None => self
                .workspaces
                .push((me.workspace_id.clone(), me.workspace_name.clone())),
        }
        let _ = self.prefs.set("workspaces", &self.workspaces);
    }

    fn set_workspace(&mut self, ws: Option<String>) {
        self.workspace = ws;
        let _ = self.prefs.set("workspace", &self.workspace);
    }

    /// The name the sidebar's workspace row shows.
    pub fn workspace_name(&self) -> String {
        if self.sync == Sync::Demo {
            return "Demo workspace".into();
        }
        self.workspace
            .as_ref()
            .and_then(|ws| self.workspaces.iter().find(|w| &w.0 == ws))
            .map_or_else(|| "Notion".into(), |w| w.1.clone())
    }

    /// Shows another connected workspace, with its own token from the vault.
    pub fn switch_workspace(&mut self, ws: &str, now: f64) {
        self.menu = None;
        if self.workspace.as_deref() == Some(ws) && self.sync != Sync::Demo {
            return;
        }
        let Some(token) = secret::load_for(ws) else {
            self.say(
                format!(
                    "{} no longer has this workspace's token. Add it again.",
                    secret::vault_name()
                ),
                now,
            );
            return;
        };
        self.commit_edit();
        self.commit_title();
        self.set_workspace(Some(ws.to_owned()));
        self.go_live(token, TokenSource::Vault);
    }

    /// Forgets the saved token and goes back to the demo workspace.
    pub fn disconnect(&mut self, now: f64) {
        self.menu = None;
        let gone = self.workspace.take();
        let forgot = match &gone {
            Some(ws) => secret::forget_for(ws).and_then(|()| secret::forget()),
            None => secret::forget(),
        };
        if let Some(ws) = &gone {
            self.workspaces.retain(|w| &w.0 != ws);
            let _ = self.prefs.set("workspaces", &self.workspaces);
        }
        self.set_workspace(None);
        if forgot.is_ok()
            && let Some(next) = self.workspaces.first().map(|w| w.0.clone())
        {
            self.switch_workspace(&next, now);
            self.say("Disconnected. Its token is gone from this computer.", now);
            return;
        }
        if let Err(e) = forgot {
            self.say(
                format!(
                    "Couldn't remove the token from {}: {e}",
                    secret::vault_name()
                ),
                now,
            );
            return;
        }
        let _ = self.prefs.set("last", &"");
        self.worker = None;
        self.token_source = None;
        self.sync = Sync::Demo;
        self.items = demo::items();
        self.people = demo::people();
        self.docs.clear();
        self.comments.clear();
        self.current = None;
        self.back.clear();
        self.forward.clear();
        self.first_name = Some("Lasse".into());
        self.navigate("home", false);
        self.say("Disconnected. The token is gone from this computer.", now);
    }

    /// "Check for updates": looks now, and installs what it finds.
    pub fn check_for_updates(&mut self, now: f64) {
        self.menu = None;
        if !updater::enabled() {
            self.say("Updates are off in development builds.", now);
            return;
        }
        if matches!(
            self.update,
            Update::Checking | Update::Installing(_) | Update::Ready(_)
        ) {
            return;
        }
        if let Some(u) = &self.updates {
            self.update = Update::Checking;
            u.run(None, true);
        }
    }

    pub fn install_update(&mut self) {
        if let (Update::Available(r), Some(u)) = (&self.update, &self.updates) {
            let r = r.clone();
            self.update = Update::Installing(r.version.clone());
            u.run(Some(r), true);
        }
    }

    pub fn toggle_auto_update(&mut self) {
        self.auto_update = !self.auto_update;
        self.menu = None;
        let _ = self.prefs.set("auto_update", &self.auto_update);
    }

    pub fn toggle_comments(&mut self) {
        self.menu = None;
        self.comments_pane.toggle();
        if self.comments_pane.is_open() {
            self.load_comments();
        }
    }

    /// What the comments pane is about: the block it's on, else the open page.
    pub fn thread(&self) -> Option<String> {
        self.comment_on.clone().or_else(|| self.current.clone())
    }

    /// A block's comments in the pane, from its margin marker or its menu's Comment.
    pub fn comment_on_block(&mut self, id: &str, tx: &mut Tx) {
        self.menu = None;
        self.comment_on = Some(id.to_owned());
        self.comments_pane.set_open(true);
        self.peek = None;
        self.load_comments();
        tx.focus("comment-draft", false);
    }

    /// Back to the page's own comments.
    pub fn page_comments(&mut self) {
        self.comment_on = None;
        self.load_comments();
    }

    fn load_comments(&mut self) {
        let Some(page) = self.thread() else {
            return;
        };
        if self.comment_on.is_none() && self.kind_of(&page) == Kind::Database {
            return;
        }
        if self.worker.is_some() {
            self.comments
                .entry(page.clone())
                .or_insert(Comments::Loading);
            self.send(Job::Comments { page });
        } else {
            let demo = if self.comment_on.is_some() {
                Vec::new()
            } else {
                demo::comments()
            };
            self.comments
                .entry(page)
                .or_insert_with(|| Comments::Ready(demo));
        }
    }

    /// Asks Notion, in the background, which of page `id`'s blocks have comments, so their
    /// margins can show it. The API lists comments one block at a time, so this reads at most
    /// the first 40 blocks with text, once a session.
    fn scan_comments(&mut self, id: &str) {
        if self.worker.is_none() || !self.scanned.insert(id.to_owned()) {
            return;
        }
        let Some(Body::Page { blocks, .. }) = self.docs.get(id).map(|d| &d.body) else {
            return;
        };
        let mut ids = Vec::new();
        fn walk(bs: &[Block], out: &mut Vec<String>) {
            for b in bs {
                if out.len() >= 40 {
                    return;
                }
                if b.kind.text().is_some() {
                    out.push(b.id.clone());
                }
                walk(&b.children, out);
            }
        }
        walk(blocks, &mut ids);
        if !ids.is_empty() {
            self.send(Job::ScanComments { blocks: ids });
        }
    }

    pub fn send_comment(&mut self, now: f64) {
        let text = self.comment_draft.text.trim().to_owned();
        let Some(page) = self.thread() else {
            return;
        };
        if text.is_empty() {
            return;
        }
        let temp = self.next_temp();
        let local = Comment {
            id: temp.clone(),
            text: notion::Text::plain(text.clone()),
            when: "Now".into(),
            mine: true,
            author: self.first_name.clone().unwrap_or_default(),
        };
        match self
            .comments
            .entry(page.clone())
            .or_insert(Comments::Ready(Vec::new()))
        {
            Comments::Ready(list) => list.push(local),
            other => *other = Comments::Ready(vec![local]),
        }
        self.comment_draft.clear();
        if self.worker.is_some() {
            self.send(Job::AddComment {
                page,
                text,
                temp,
                block: self.comment_on.is_some(),
            });
        }
        let _ = now;
    }

    fn comment_mut(&mut self, id: &str) -> Option<&mut Comment> {
        let page = self.thread()?;
        match self.comments.get_mut(&page)? {
            Comments::Ready(list) => list.iter_mut().find(|c| c.id == id),
            _ => None,
        }
    }

    pub fn edit_comment(&mut self, id: &str) {
        self.menu = None;
        let dark = self.dark.get();
        let Some(c) = self.comment_mut(id) else {
            return;
        };
        let mut edit = editor::to_edit(&c.text, dark);
        edit.focused = true;
        self.comment_edit = Some((id.to_owned(), edit));
    }

    pub fn save_comment_edit(&mut self) {
        let Some((id, edit)) = self.comment_edit.take() else {
            return;
        };
        let text = editor::from_edit(&edit);
        if text.is_empty() {
            return;
        }
        let Some(c) = self.comment_mut(&id) else {
            return;
        };
        if c.text == text {
            return;
        }
        c.text = text.clone();
        self.send(Job::EditComment { id, text });
    }

    pub fn delete_comment(&mut self, id: &str) {
        self.menu = None;
        if self.comment_edit.as_ref().is_some_and(|(e, _)| e == id) {
            self.comment_edit = None;
        }
        if let Some(page) = self.thread()
            && let Some(Comments::Ready(list)) = self.comments.get_mut(&page)
        {
            list.retain(|c| c.id != id);
        }
        self.send(Job::DeleteComment { id: id.to_owned() });
    }

    pub fn set_checked(&mut self, block: &str, checked: bool) {
        if self.locked() {
            return;
        }
        let Some(b) = self
            .current_blocks_mut()
            .and_then(|bs| notion::find_block_mut(bs, block))
        else {
            return;
        };
        let BlockKind::Todo { checked: c, .. } = &mut b.kind else {
            return;
        };
        if *c == checked {
            return;
        }
        *c = checked;
        self.send(Job::Check {
            block: block.to_owned(),
            checked,
        });
        self.record(undo::Step::Check {
            id: block.to_owned(),
            checked: !checked,
        });
    }

    /// Adds the draft as a block, after `draft_after` or at the end of the page, reading
    /// Markdown shortcuts ("# ", "- ", "[] ", "> ", "---") for its type.
    pub fn append_draft(&mut self, tx: &mut Tx) {
        let line = self.draft.text.trim_end().to_owned();
        let Some(page) = self.current.clone() else {
            return;
        };
        if line.trim().is_empty() {
            self.draft_after = None;
            return;
        }
        let new = NewBlock::from_markdown(&line);
        let temp = self.next_temp();
        let after = self.draft_after.clone();
        let Some(blocks) = self.current_blocks_mut() else {
            return;
        };
        let at = after
            .as_ref()
            .and_then(|a| blocks.iter().position(|b| &b.id == a))
            .map_or(blocks.len(), |i| i + 1);
        blocks.insert(at, new.local(temp.clone()));
        self.draft.clear();
        if after.is_some() {
            self.draft_after = Some(temp.clone());
            tx.focus("draft", false);
        }
        self.send(Job::Append {
            parent: page.clone(),
            page,
            new,
            at: after.map_or(notion::Place::End, notion::Place::After),
            temp: temp.clone(),
        });
        self.record(undo::Step::Trash { id: temp });
    }

    pub fn cancel_draft(&mut self) {
        self.draft_after = None;
        self.draft.clear();
    }

    pub fn delete_block(&mut self, block: &str) {
        self.menu = None;
        let back = self.restore_step(block);
        if let Some(blocks) = self.current_blocks_mut() {
            remove_block(blocks, block);
        }
        self.send(Job::Delete {
            block: block.to_owned(),
        });
        if let Some(back) = back {
            self.record(back);
        }
    }

    /// Makes an "Untitled" page inside the current page (or a row in the current database) and
    /// opens it with its title ready to type.
    pub fn new_page(&mut self, tx: &mut Tx) {
        self.menu = None;
        let parent = match self.current.clone() {
            Some(cur) if self.kind_of(&cur) == Kind::Database => Parent::Database(cur),
            Some(cur) => Parent::Page(cur),
            None => {
                self.say("Open a page first: new pages go inside it.", tx.clock());
                return;
            }
        };
        self.new_page_in(parent, tx);
    }

    pub fn new_page_in(&mut self, parent: Parent, tx: &mut Tx) {
        self.menu = None;
        let temp = self.create_page(parent);
        self.commit_edit();
        if let Some(cur) = self.current.take() {
            self.back.push(cur);
        }
        self.forward.clear();
        self.current = Some(temp);
        self.load = Load::Idle;
        self.draft = TextEdit::new("");
        self.draft_after = None;
        self.start_title_edit(tx);
    }

    /// Makes an untitled page under `parent` (a row when it's a database), here and in Notion,
    /// and returns the id it has until Notion answers.
    fn create_page(&mut self, parent: Parent) -> String {
        let schema: Vec<notion::Column> = match &parent {
            Parent::Database(db) => match self.docs.get(db).map(|d| &d.body) {
                Some(Body::Database { columns, .. }) => columns.clone(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        let title_prop = match &parent {
            Parent::Database(_) => schema
                .iter()
                .find(|c| c.kind == "title")
                .map_or("Name".to_owned(), |c| c.name.clone()),
            _ => "title".to_owned(),
        };
        let props: Vec<(String, notion::Cell)> = schema
            .iter()
            .filter(|c| c.kind != "title")
            .map(|c| {
                (
                    c.name.clone(),
                    notion::Cell {
                        kind: c.kind.clone(),
                        check: (c.kind == "checkbox").then_some(false),
                        ..notion::Cell::default()
                    },
                )
            })
            .collect();
        let temp = self.next_temp();
        let item = Item {
            id: temp.clone(),
            kind: Kind::Page,
            title: String::new(),
            icon: notion::Icon::None,
            parent: parent.clone(),
            url: String::new(),
        };
        self.items.push(item);
        if let Parent::Database(db) = &parent
            && let Some(Body::Database { rows, columns, .. }) =
                self.docs.get_mut(db).map(|d| &mut d.body)
        {
            rows.push(notion::Row {
                id: temp.clone(),
                title: String::new(),
                icon: notion::Icon::None,
                cells: columns
                    .iter()
                    .map(|c| notion::Cell {
                        kind: c.kind.clone(),
                        check: (c.kind == "checkbox").then_some(false),
                        ..notion::Cell::default()
                    })
                    .collect(),
            });
        }
        if let Parent::Page(p) = &parent {
            self.expanded.insert(p.clone());
        }
        self.docs.insert(
            temp.clone(),
            Doc {
                id: temp.clone(),
                title: String::new(),
                icon: notion::Icon::None,
                url: String::new(),
                cover: None,
                title_prop: title_prop.clone(),
                schema,
                body: Body::Page {
                    props,
                    blocks: Vec::new(),
                },
                edited: String::new(),
            },
        );
        if self.worker.is_some() {
            self.send(Job::CreatePage {
                parent,
                title_prop,
                title: String::new(),
                temp: temp.clone(),
            });
        }
        temp
    }

    /// A board lane's "New": a row in the open database with the lane's value, opened in the
    /// side peek with its title ready to type.
    pub fn add_row_in_lane(&mut self, column: &str, value: Option<String>, tx: &mut Tx) {
        self.menu = None;
        let Some(db) = self.current.clone() else {
            return;
        };
        let temp = self.create_page(Parent::Database(db));
        if let Some(v) = value {
            self.set_prop_on(Some(&temp), column, PropValue::Choose(Some(v)), tx.clock());
        }
        self.open_peek(&temp);
        self.start_peek_title(tx);
    }

    /// Clicking the side peek's title: type a new one.
    pub fn start_peek_title(&mut self, tx: &mut Tx) {
        let Some(title) = self
            .peek
            .as_ref()
            .and_then(|p| self.docs.get(p))
            .map(|d| d.title.clone())
        else {
            return;
        };
        let mut edit = TextEdit::new(title.as_str());
        edit.set_caret(title.len());
        edit.focused = true;
        self.peek_title = Some(edit);
        tx.focus("peek-title-editor", false);
    }

    pub fn commit_peek_title(&mut self) {
        let (Some(edit), Some(id)) = (self.peek_title.take(), self.peek.clone()) else {
            return;
        };
        self.rename_page(&id, edit.text.trim().to_owned());
    }

    pub fn start_title_edit(&mut self, tx: &mut Tx) {
        if self.locked() {
            return;
        }
        let Some(doc) = self.current_doc() else {
            return;
        };
        let mut edit = TextEdit::new(doc.title.as_str());
        edit.anchor = doc.title.len();
        edit.focus = doc.title.len();
        edit.focused = true;
        self.commit_edit();
        self.title_edit = Some(edit);
        self.menu = None;
        tx.focus("title-editor", false);
    }

    pub fn commit_title(&mut self) {
        let Some(edit) = self.title_edit.take() else {
            return;
        };
        let Some(id) = self.current.clone() else {
            return;
        };
        self.rename_page(&id, edit.text.trim().to_owned());
    }

    /// Gives page `id` a new title, here (its tab, the sidebar, its row) and in Notion.
    fn rename_page(&mut self, id: &str, title: String) {
        let id = id.to_owned();
        let kind = self.kind_of(&id);
        let Some(doc) = self.docs.get_mut(&id) else {
            return;
        };
        if doc.title == title {
            return;
        }
        doc.title.clone_from(&title);
        let title_prop = doc.title_prop.clone();
        if let Some(item) = self.items.iter_mut().find(|i| i.id == id) {
            item.title.clone_from(&title);
            if let Parent::Database(db) = &item.parent
                && let Some(Body::Database { rows, .. }) =
                    self.docs.get_mut(db).map(|d| &mut d.body)
                && let Some(r) = rows.iter_mut().find(|r| r.id == id)
            {
                r.title.clone_from(&title);
                if let Some(c) = r.cells.first_mut() {
                    c.text.clone_from(&title);
                }
            }
        }
        self.send(Job::Rename {
            id,
            kind,
            title_prop,
            title,
        });
    }

    pub fn cancel_title(&mut self) {
        self.title_edit = None;
    }

    pub fn ask_trash(&mut self, id: &str) {
        self.menu = None;
        self.confirm_trash = Some(id.to_owned());
    }

    /// Moves a page (and the sub-pages under it) to Notion's trash and leaves it.
    pub fn trash(&mut self, now: f64) {
        let Some(id) = self.confirm_trash.take() else {
            return;
        };
        let kind = self.kind_of(&id);
        let parent = self.item(&id).map(|i| i.parent.clone());
        let mut gone = HashSet::from([id.clone()]);
        loop {
            let more: Vec<String> = self
                .items
                .iter()
                .filter(|i| {
                    matches!(&i.parent, Parent::Page(p) | Parent::Database(p) if gone.contains(p))
                        && !gone.contains(&i.id)
                })
                .map(|i| i.id.clone())
                .collect();
            if more.is_empty() {
                break;
            }
            gone.extend(more);
        }
        let title = self
            .item(&id)
            .map(|i| i.title_or_untitled().to_owned())
            .unwrap_or_default();
        let removed: Vec<Item> = self
            .items
            .iter()
            .filter(|i| gone.contains(&i.id))
            .cloned()
            .collect();
        self.trashed = Some(Trashed {
            id: id.clone(),
            kind,
            title,
            items: removed,
            until: now + 8.0,
        });
        self.items.retain(|i| !gone.contains(&i.id));
        for doc in self.docs.values_mut() {
            match &mut doc.body {
                Body::Database { rows, .. } => rows.retain(|r| r.id != id),
                Body::Page { blocks, .. } => remove_block(blocks, &id),
            }
        }
        self.back.retain(|b| !gone.contains(b));
        self.forward.retain(|b| !gone.contains(b));
        if self.current.as_ref().is_some_and(|c| gone.contains(c)) {
            self.current = None;
            let next = match parent {
                Some(Parent::Page(p) | Parent::Database(p)) if self.item(&p).is_some() => Some(p),
                _ => self
                    .back
                    .pop()
                    .or_else(|| self.children_of(None).first().map(|i| i.id.clone())),
            };
            if let Some(n) = next {
                self.navigate(&n, false);
            }
        }
        self.send(Job::Trash { id, kind });
    }

    /// Takes the page just trashed back out and opens it.
    pub fn undo_trash(&mut self) {
        let Some(t) = self.trashed.take() else { return };
        for item in t.items {
            if self.item(&item.id).is_none() {
                self.items.push(item);
            }
        }
        self.send(Job::Restore {
            id: t.id.clone(),
            kind: t.kind,
        });
        if let Some(parent) = self.item(&t.id).and_then(|i| match &i.parent {
            Parent::Database(db) => Some(db.clone()),
            _ => None,
        }) && self.worker.is_some()
        {
            self.docs.remove(&parent);
        }
        self.navigate(&t.id, true);
    }

    /// The column a property of the open page has in its database, if it has one.
    fn column(&self, name: &str) -> Option<notion::Column> {
        self.current_doc()?
            .schema
            .iter()
            .find(|c| c.name == name)
            .cloned()
    }

    /// Property `name`'s column for page `page`: from the page's own schema, else from the
    /// database open around it.
    fn column_of(&self, page: &str, name: &str) -> Option<notion::Column> {
        let own = self
            .docs
            .get(page)
            .and_then(|d| d.schema.iter().find(|c| c.name == name).cloned());
        own.or_else(|| match self.database_of(page).map(|d| &d.body) {
            Some(Body::Database { columns, .. }) => {
                columns.iter().find(|c| c.name == name).cloned()
            }
            _ => None,
        })
    }

    /// The database here that row `page` belongs to: the open one, else an inline one.
    fn database_of(&self, page: &str) -> Option<&Doc> {
        let holds = |d: &Doc| matches!(&d.body, Body::Database { rows, .. } if rows.iter().any(|r| r.id == page));
        self.current_doc()
            .filter(|d| holds(d))
            .or_else(|| self.docs.values().find(|d| holds(d)))
            .or_else(|| {
                self.current_doc()
                    .filter(|d| matches!(d.body, Body::Database { .. }))
            })
    }

    /// The value of property `name` on page `page`, as its row or page holds it.
    fn prop_cell(&self, page: &str, name: &str) -> Option<notion::Cell> {
        if let Some(Body::Page { props, .. }) = self.docs.get(page).map(|d| &d.body)
            && let Some((_, c)) = props.iter().find(|(n, _)| n == name)
        {
            return Some(c.clone());
        }
        let Some(Body::Database { columns, rows, .. }) = self.database_of(page).map(|d| &d.body)
        else {
            return None;
        };
        let ci = columns.iter().position(|c| c.name == name)?;
        rows.iter().find(|r| r.id == page)?.cells.get(ci).cloned()
    }

    /// Changes a property of the open page, here and in its database's table, and in Notion.
    pub fn set_prop(&mut self, name: &str, value: PropValue, now: f64) {
        self.set_prop_on(None, name, value, now);
    }

    /// Changes property `name` of `page` (the open page when `None`).
    pub fn set_prop_on(&mut self, page: Option<&str>, name: &str, value: PropValue, now: f64) {
        let Some(page) = page.map(str::to_owned).or_else(|| self.current.clone()) else {
            return;
        };
        let col = match self
            .column(name)
            .filter(|_| self.current.as_deref() == Some(&page))
        {
            Some(c) => c,
            None => match self.column_of(&page, name) {
                Some(c) => c,
                None => return,
            },
        };
        self.set_row_prop(&page, &col, value, now);
    }

    /// Ticks a checkbox cell in the open database's table.
    pub fn toggle_cell(&mut self, row: &str, col_index: usize, now: f64) {
        let Some(Body::Database { columns, rows, .. }) = self.current_doc().map(|d| &d.body) else {
            return;
        };
        let Some(col) = columns.get(col_index).cloned() else {
            return;
        };
        let on = rows
            .iter()
            .find(|r| r.id == row)
            .and_then(|r| r.cells.get(col_index))
            .and_then(|c| c.check)
            .unwrap_or(false);
        self.set_row_prop(row, &col, PropValue::Check(!on), now);
    }

    fn set_row_prop(&mut self, page: &str, col: &notion::Column, value: PropValue, now: f64) {
        self.menu = None;
        if let Err(e) = value.to_json(&col.kind) {
            self.say(e, now);
            return;
        }
        if let Some(Body::Page { props, .. }) = self.docs.get_mut(page).map(|d| &mut d.body)
            && let Some((_, cell)) = props.iter_mut().find(|(n, _)| *n == col.name)
        {
            value.apply(cell, &col.options);
        }
        for doc in self.docs.values_mut() {
            if let Body::Database { columns, rows, .. } = &mut doc.body {
                let Some(ci) = columns
                    .iter()
                    .position(|c| c.name == col.name && c.kind == col.kind)
                else {
                    continue;
                };
                if let Some(cell) = rows
                    .iter_mut()
                    .find(|r| r.id == page)
                    .and_then(|r| r.cells.get_mut(ci))
                {
                    if cell.kind.is_empty() {
                        cell.kind.clone_from(&col.kind);
                    }
                    value.apply(cell, &col.options);
                }
            }
        }
        self.send(Job::SetProp {
            page: page.to_owned(),
            name: col.name.clone(),
            kind: col.kind.clone(),
            value,
        });
    }

    pub fn start_prop_edit(&mut self, page: Option<&str>, name: &str, tx: &mut Tx) {
        self.commit_prop_edit(tx.clock());
        self.menu = None;
        let Some(target) = page.map(str::to_owned).or_else(|| self.current.clone()) else {
            return;
        };
        let raw = self
            .prop_cell(&target, name)
            .map(|c| c.raw)
            .unwrap_or_default();
        let mut edit = TextEdit::new(raw.as_str());
        edit.anchor = 0;
        edit.focus = raw.len();
        edit.focused = true;
        self.prop_edit = Some(PropEdit {
            page: page.map(str::to_owned),
            name: name.to_owned(),
            edit,
        });
        tx.focus("prop-editor", false);
    }

    pub fn commit_prop_edit(&mut self, now: f64) {
        let Some(PropEdit { page, name, edit }) = self.prop_edit.take() else {
            return;
        };
        let Some(target) = page.clone().or_else(|| self.current.clone()) else {
            return;
        };
        let unchanged = self
            .prop_cell(&target, &name)
            .is_none_or(|c| c.raw == edit.text.trim());
        if !unchanged {
            self.set_prop_on(
                page.as_deref(),
                &name,
                PropValue::Text(edit.text.clone()),
                now,
            );
        }
    }

    /// Sets or clears the open page's emoji icon.
    /// The Connect dialog's secret field, or a spare once the dialog is gone.
    pub fn connect_edit(&mut self) -> &mut TextEdit {
        if self.connect.is_some() {
            self.connect.as_mut().map(|c| &mut c.edit).expect("open")
        } else {
            &mut self.spare_edit
        }
    }

    /// The comment being edited, or a spare once it's saved.
    pub fn comment_edit_field(&mut self) -> &mut TextEdit {
        if self.comment_edit.is_some() {
            self.comment_edit.as_mut().map(|(_, e)| e).expect("open")
        } else {
            &mut self.spare_edit
        }
    }

    /// The page icon's picker: opens afresh on the search, or closes.
    pub fn open_icon_picker(&mut self, open: bool) {
        if open {
            self.menu = None;
        } else {
            self.emoji.reset();
            self.menu = Some(MenuAt::Icon);
        }
    }

    pub fn set_icon(&mut self, emoji: Option<&str>) {
        self.menu = None;
        let Some(id) = self.current.clone() else {
            return;
        };
        let kind = self.kind_of(&id);
        let icon = emoji.map_or(notion::Icon::None, |e| notion::Icon::Emoji(e.to_owned()));
        if let Some(d) = self.docs.get_mut(&id) {
            d.icon = icon.clone();
        }
        if let Some(i) = self.items.iter_mut().find(|i| i.id == id) {
            i.icon = icon;
        }
        self.send(Job::SetIcon {
            id,
            kind,
            emoji: emoji.map(str::to_owned),
        });
    }

    pub fn remove_cover(&mut self) {
        self.menu = None;
        let Some(id) = self.current.clone() else {
            return;
        };
        let kind = self.kind_of(&id);
        if let Some(d) = self.docs.get_mut(&id) {
            d.cover = None;
        }
        self.send(Job::RemoveCover { id, kind });
    }

    pub fn open_palette(&mut self, tx: &mut Tx) {
        self.menu = None;
        self.commit_edit();
        self.palette = Some(Palette::new(""));
        tx.focus("palette-query", false);
    }

    /// "Move to": the palette lists the pages `id` can move into.
    pub fn open_move(&mut self, id: &str, tx: &mut Tx) {
        self.menu = None;
        self.commit_edit();
        let mut p = Palette::new("");
        p.moving = Some(id.to_owned());
        self.palette = Some(p);
        tx.focus("palette-query", false);
    }

    /// Whether `target` can take page `id`: a page, not `id` itself or one inside it.
    fn can_move_into(&self, id: &str, target: &Item) -> bool {
        target.kind == Kind::Page
            && target.id != id
            && !self.ancestors(&target.id).iter().any(|a| a.id == id)
            && self
                .item(id)
                .is_some_and(|i| i.parent != Parent::Page(target.id.clone()))
    }

    /// Moves page `id` into page `to`, here and in Notion.
    pub fn move_page(&mut self, id: &str, to: &str) {
        let Some(item) = self.items.iter_mut().find(|i| i.id == id) else {
            return;
        };
        item.parent = Parent::Page(to.to_owned());
        self.expanded.insert(to.to_owned());
        self.send(Job::MovePage {
            id: id.to_owned(),
            to: to.to_owned(),
        });
    }

    /// What the palette lists for its query: every page and database whose title holds each word.
    pub fn palette_results(&self) -> Vec<&Item> {
        let Some(p) = &self.palette else {
            return Vec::new();
        };
        if let Some(moving) = p.moving.clone() {
            let q = p.query.text.trim().to_lowercase();
            let words: Vec<&str> = q.split_whitespace().collect();
            return self
                .items
                .iter()
                .filter(|i| self.can_move_into(&moving, i))
                .filter(|i| {
                    let t = i.title_or_untitled().to_lowercase();
                    words.iter().all(|w| t.contains(w))
                })
                .take(8)
                .collect();
        }
        let q = p.query.text.trim().to_lowercase();
        if q.is_empty() {
            let mut seen = HashSet::new();
            let mut v: Vec<&Item> = self
                .recent
                .iter()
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
                words
                    .iter()
                    .all(|w| t.contains(w))
                    .then(|| (usize::from(!t.starts_with(words[0])), i))
            })
            .collect();
        hits.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| rune_kit::natural_cmp(&a.1.title, &b.1.title))
        });
        let mut out: Vec<&Item> = hits.into_iter().take(8).map(|(_, i)| i).collect();
        for i in &self.items {
            if out.len() >= 8 {
                break;
            }
            if !out.iter().any(|o| o.id == i.id) && self.palette_snippet(&i.id).is_some() {
                out.push(i);
            }
        }
        out
    }

    /// For a page found by what's on it rather than its title: the line that matched, around
    /// the first word searched for. Pages opened this session are searched.
    pub fn palette_snippet(&self, id: &str) -> Option<String> {
        let q = self.palette.as_ref()?.query.text.trim().to_lowercase();
        let words: Vec<&str> = q.split_whitespace().collect();
        if words.is_empty() {
            return None;
        }
        let title = self.item(id)?.title_or_untitled().to_lowercase();
        if words.iter().all(|w| title.contains(w)) {
            return None;
        }
        let Body::Page { blocks, .. } = &self.docs.get(id)?.body else {
            return None;
        };
        fn find(blocks: &[Block], words: &[&str]) -> Option<String> {
            for b in blocks {
                let line = match &b.kind {
                    BlockKind::Code { code, .. } => Some(code.clone()),
                    k => k.text().map(notion::Text::to_plain),
                };
                if let Some(line) = line {
                    let low = line.to_lowercase();
                    if words.iter().all(|w| low.contains(w)) {
                        return Some(line);
                    }
                }
                if let Some(hit) = find(&b.children, words) {
                    return Some(hit);
                }
            }
            None
        }
        let line = find(blocks, &words)?;
        let at = line.to_lowercase().find(words[0]).unwrap_or(0);
        let start = line[..at]
            .char_indices()
            .rev()
            .nth(30)
            .map_or(0, |(i, _)| i);
        let snippet: String = line[start..].chars().take(90).collect();
        Some(if start > 0 {
            format!("…{}", snippet.trim_start())
        } else {
            snippet
        })
    }

    pub fn palette_open_cursor(&mut self) {
        let Some(cursor) = self.palette.as_ref().map(Palette::cursor) else {
            return;
        };
        let id = self.palette_results().get(cursor).map(|i| i.id.clone());
        let moving = self.palette.take().and_then(|p| p.moving);
        match (id, moving) {
            (Some(to), Some(page)) => self.move_page(&page, &to),
            (Some(id), None) => self.navigate(&id, true),
            _ => {}
        }
    }

    /// Pages kept at the top of the sidebar, in the order they were added.
    pub fn is_favorite(&self, id: &str) -> bool {
        self.favorites.iter().any(|f| f == id)
    }

    pub fn toggle_favorite(&mut self, id: &str) {
        self.menu = None;
        if self.is_favorite(id) {
            self.favorites.retain(|f| f != id);
        } else {
            self.favorites.push(id.to_owned());
        }
        let _ = self.prefs.set("favorites", &self.favorites);
    }

    pub fn palette_move(&mut self, delta: isize) {
        let n = self.palette_results().len();
        if let Some(p) = &mut self.palette
            && n > 0
        {
            p.cursor = (p.cursor() as isize + delta).rem_euclid(n as isize) as usize;
            p.cursor_for.clone_from(&p.query.text);
        }
    }

    /// Shows one of the database's saved views: its layout, columns, and its own rows from
    /// Notion, filtered and sorted as the view says.
    pub fn select_view(&mut self, id: &str) {
        self.menu = None;
        let known = matches!(
            self.current_doc().map(|d| &d.body),
            Some(Body::Database { views, .. }) if views.iter().any(|v| v.id == id)
        );
        if !known {
            return;
        }
        self.db.view = Some(id.to_owned());
        self.reset_rules();
        self.query_view();
    }

    /// Asks Notion for the rows of the saved view showing, through its filter and sorts.
    fn query_view(&mut self) {
        let (Some(db), Some(id)) = (self.current.clone(), self.db.view.clone()) else {
            return;
        };
        let Some(Body::Database {
            columns,
            views,
            source,
            ..
        }) = self.docs.get(&db).map(|d| &d.body)
        else {
            return;
        };
        let Some(view) = views.iter().find(|v| v.id == id).cloned() else {
            return;
        };
        let (columns, source) = (columns.clone(), source.clone());
        if self.worker.is_some() && !source.is_empty() {
            self.view_loading = true;
            self.send(Job::QueryView {
                db,
                view: view.id,
                source,
                columns,
                filter: view.filter,
                sorts: view.sorts,
            });
        }
    }

    /// "Filter" → a property: a new filter on it, open to set.
    pub fn add_filter(&mut self, column: usize, kind: &str) {
        self.close_filter();
        self.db.rules.push(filters::Rule::new(column, kind));
        self.open_filter(self.db.rules.len() - 1);
    }

    pub fn open_filter(&mut self, i: usize) {
        self.close_filter();
        let Some(rule) = self.db.rules.get(i) else {
            return;
        };
        let mut edit = TextEdit::new(rule.value.as_str());
        edit.set_caret(rule.value.len());
        edit.focused = true;
        self.rule_edit = edit;
        self.db.rule_open = Some(i);
        self.db.op_open = false;
        self.menu = None;
    }

    /// Keeps what was typed into the open filter and closes it.
    pub fn close_filter(&mut self) {
        if let Some(rule) = self
            .db
            .rule_open
            .take()
            .and_then(|i| self.db.rules.get_mut(i))
        {
            rule.value.clone_from(&self.rule_edit.text);
        }
        self.db.op_open = false;
        self.rule_edit = TextEdit::new("");
    }

    /// Takes every filter and sort off.
    pub fn reset_rules(&mut self) {
        self.close_filter();
        self.db.rules.clear();
        self.db.sorts.clear();
    }

    pub fn set_filter_op(&mut self, i: usize, op: filters::Op) {
        if let Some(rule) = self.db.rules.get_mut(i) {
            rule.op = op;
        }
        self.db.op_open = false;
    }

    /// A select, status or multi-select filter's value, picked from its choices.
    pub fn set_filter_value(&mut self, i: usize, value: &str) {
        if let Some(rule) = self.db.rules.get_mut(i) {
            rule.value = value.to_owned();
        }
        if self.db.rule_open == Some(i) {
            self.rule_edit = TextEdit::new(value);
        }
    }

    pub fn remove_filter(&mut self, i: usize) {
        if self.db.rule_open == Some(i) {
            self.db.rule_open = None;
        }
        if i < self.db.rules.len() {
            self.db.rules.remove(i);
        }
    }

    /// The filters as they apply now: the open one with what's being typed into it.
    pub fn live_rules(&self) -> Vec<(filters::Rule, String)> {
        self.db
            .rules
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let v = if self.db.rule_open == Some(i) {
                    self.rule_edit.text.clone()
                } else {
                    r.value.clone()
                };
                (r.clone(), v)
            })
            .collect()
    }

    pub fn add_sort(&mut self, column: usize) {
        self.menu = None;
        self.db.sorts.retain(|(c, _)| *c != column);
        self.db.sorts.push((column, true));
    }

    pub fn flip_sort(&mut self, i: usize) {
        if let Some(s) = self.db.sorts.get_mut(i) {
            s.1 = !s.1;
        }
    }

    pub fn remove_sort(&mut self, i: usize) {
        if i < self.db.sorts.len() {
            self.db.sorts.remove(i);
        }
    }

    /// A Notion link to a page we know opens here; anything else goes to the browser.
    pub fn follow_link(&mut self, url: &str, tx: &mut Tx) {
        self.menu = None;
        let local = notion_page_id(url).and_then(|hex| {
            self.items
                .iter()
                .find(|i| i.id.replace('-', "") == hex)
                .map(|i| i.id.clone())
        });
        match local {
            Some(id) => self.go(&id, tx.mods().cmd),
            None => {
                let full = if url.starts_with('/') {
                    format!("https://www.notion.so{url}")
                } else {
                    url.to_owned()
                };
                if let Err(e) = tx.open_url(&full) {
                    self.say(format!("Couldn't open the link: {e}"), tx.clock());
                }
            }
        }
    }

    /// The open page, as Markdown, on the clipboard.
    pub fn copy_markdown(&mut self, tx: &mut Tx) {
        self.menu = None;
        self.commit_edit();
        let Some(md) = self.current_doc().map(export::page) else {
            return;
        };
        tx.copy(&md);
        self.say("Copied as Markdown", tx.clock());
    }

    pub fn copy_link(&mut self, id: &str, tx: &mut Tx) {
        self.menu = None;
        let url = self
            .docs
            .get(id)
            .map(|d| d.url.clone())
            .or_else(|| self.item(id).map(|i| i.url.clone()))
            .unwrap_or_default();
        if !url.is_empty() {
            tx.copy(&url);
        }
    }

    /// Copies a link that opens the page scrolled to block `id`, as Notion's own does.
    pub fn copy_block_link(&mut self, id: &str, tx: &mut Tx) {
        self.menu = None;
        let Some(page) = self.current.clone() else {
            return;
        };
        let url = self
            .docs
            .get(&page)
            .map(|d| d.url.clone())
            .or_else(|| self.item(&page).map(|i| i.url.clone()))
            .unwrap_or_default();
        if !url.is_empty() {
            tx.copy(format!("{url}#{}", id.replace('-', "")));
        }
    }

    /// Asks the worker for every image the doc shows that isn't loaded yet.
    pub fn want_images(&mut self, id: &str) {
        let Some(doc) = self.docs.get(id) else { return };
        let mut urls: Vec<String> = doc.cover.iter().cloned().collect();
        if let Body::Page { blocks, .. } = &doc.body {
            collect_images(blocks, &mut urls);
        }
        for url in urls {
            if !self.images.contains_key(&url)
                && self.worker.is_some()
                && self.image_cache.is_some()
            {
                self.images.insert(url.clone(), Err(String::new()));
                self.send(Job::Image { url });
            }
        }
    }

    /// The child databases on page `id`, each asked once whether it's inline and, if so, read
    /// to draw in the page.
    pub fn want_databases(&mut self, id: &str) {
        let Some(Body::Page { blocks, .. }) = self.docs.get(id).map(|d| &d.body) else {
            return;
        };
        let mut found = Vec::new();
        collect_databases(blocks, &mut found);
        for db in found {
            if self.docs.contains_key(&db) || !self.asked_inline.insert(db.clone()) {
                continue;
            }
            if self.worker.is_some() {
                self.send(Job::Inline { id: db });
            } else if let Some(d) = demo::doc(&db) {
                self.docs.insert(db, d);
            }
        }
    }

    fn replace_temp(&mut self, temp: &str, real: &str) {
        let swap = |s: &mut String| {
            if s == temp {
                *s = real.to_owned();
            }
        };
        if let Some(c) = &mut self.current {
            swap(c);
        }
        self.back.iter_mut().for_each(swap);
        self.forward.iter_mut().for_each(swap);
        if self.expanded.remove(temp) {
            self.expanded.insert(real.to_owned());
        }
        for item in &mut self.items {
            match &mut item.parent {
                Parent::Page(p) | Parent::Database(p) => swap(p),
                _ => {}
            }
        }
        if let Some(mut d) = self.docs.remove(temp) {
            d.id = real.to_owned();
            self.docs.insert(real.to_owned(), d);
        }
        for doc in self.docs.values_mut() {
            if let Body::Database { rows, .. } = &mut doc.body {
                rows.iter_mut().for_each(|r| swap(&mut r.id));
            }
        }
    }

    fn apply(&mut self, done: Done, now: f64) {
        match done {
            Done::Cached { items, name } => {
                if self.items.is_empty() {
                    self.items = items;
                    self.first_name = name;
                    self.open_first();
                }
            }
            Done::CachedDoc { doc } => {
                if !self.docs.contains_key(&doc.id) {
                    let id = doc.id.clone();
                    self.docs.insert(id.clone(), doc);
                    self.want_images(&id);
                    self.want_databases(&id);
                }
            }
            Done::UploadFailed { temp, name, error } => {
                for doc in self.docs.values_mut() {
                    if let Some(blocks) = doc.blocks_mut() {
                        remove_block(blocks, &temp);
                    }
                }
                self.say(format!("Couldn't upload “{name}”: {error}"), now);
            }
            Done::People(people) => self.people = people,
            Done::Children {
                page,
                block,
                children,
            } => {
                self.loading_toggles.remove(&block);
                match children {
                    Ok(list) => {
                        if let Some(b) = self
                            .docs
                            .get_mut(&page)
                            .and_then(Doc::blocks_mut)
                            .and_then(|bs| notion::find_block_mut(bs, &block))
                        {
                            b.children = list;
                            b.unloaded = false;
                        }
                        self.want_images(&page);
                    }
                    Err(e) => self.say(format!("Couldn't open the toggle: {e}"), now),
                }
            }
            Done::Inline { doc } => {
                if self.current.as_deref() != Some(doc.id.as_str()) {
                    self.docs.insert(doc.id.clone(), doc);
                }
            }
            Done::Synced { items, name, me } => {
                if let Some(me) = &me {
                    self.remember_workspace(me);
                    if let Some(token) = self.legacy_token.take()
                        && secret::save_for(&me.workspace_id, &token).is_ok()
                    {
                        let _ = secret::forget();
                        self.set_workspace(Some(me.workspace_id.clone()));
                    }
                }
                self.quiet_sync = false;
                self.sync = Sync::Ready;
                self.offline = false;
                let locals: Vec<Item> = self
                    .items
                    .iter()
                    .filter(|i| i.id.starts_with("local-"))
                    .cloned()
                    .collect();
                self.items = items;
                self.items.extend(locals);
                if name.is_some() {
                    self.first_name = name;
                }
                self.open_first();
            }
            Done::SyncFailed(_) if self.quiet_sync => self.quiet_sync = false,
            Done::SyncFailed(e) => {
                if self.items.is_empty() {
                    self.sync = Sync::Failed(e);
                } else {
                    self.sync = Sync::Ready;
                    self.offline = true;
                    self.say(format!("Offline. Showing the saved copy. {e}"), now);
                }
            }
            Done::Opened { seq, doc } => {
                if seq == self.seq {
                    self.load = Load::Idle;
                    self.offline = false;
                }
                if self.current.as_deref() == Some(doc.id.as_str()) {
                    let _ = self.prefs.set("last", &doc.id);
                }
                if let Some(item) = self.items.iter_mut().find(|i| i.id == doc.id) {
                    item.title.clone_from(&doc.title);
                    item.icon = doc.icon.clone();
                }
                let busy = self.current.as_deref() == Some(doc.id.as_str())
                    && (self.editing.is_some() || self.title_edit.is_some());
                let saving = seq == 0 && self.worker.as_ref().is_some_and(|w| !w.idle());
                if busy || saving {
                    return;
                }
                let id = doc.id.clone();
                let open = self.current.as_deref() == Some(id.as_str());
                if open
                    && let Some(Body::Database { columns: old, .. }) =
                        self.docs.get(&id).map(|d| &d.body)
                    && let Body::Database { columns: new, .. } = &doc.body
                {
                    let (old, new) = (old.clone(), new.clone());
                    self.follow_columns(&old, &new);
                }
                let database = matches!(doc.body, Body::Database { .. });
                self.docs.insert(id.clone(), doc);
                self.want_images(&id);
                self.want_databases(&id);
                if open && !database {
                    self.scan_comments(&id);
                    self.load_toggles(&id);
                }
                if open && database && self.db.view.is_some() {
                    self.query_view();
                }
            }
            Done::OpenFailed { seq, error } => {
                if seq == self.seq {
                    let cached = self
                        .current
                        .as_ref()
                        .is_some_and(|c| self.docs.contains_key(c));
                    if cached {
                        self.load = Load::Idle;
                        self.offline = true;
                        self.say(format!("Showing the saved copy. {error}"), now);
                    } else {
                        self.load = Load::Failed(error);
                    }
                }
            }
            Done::Placed { page, temp, block } => {
                self.history.placed(&temp, &block.id);
                if let Some(blocks) = self.docs.get_mut(&page).and_then(Doc::blocks_mut)
                    && let Some(b) = notion::find_block_mut(blocks, &temp)
                {
                    let keep_text = b.kind.text().cloned();
                    let mut placed = block.clone();
                    if let (Some(t), Some(nt)) = (keep_text, placed.kind.text_mut()) {
                        *nt = t;
                    }
                    if let BlockKind::Todo { checked, .. } = &mut placed.kind
                        && let BlockKind::Todo { checked: now, .. } = b.kind
                    {
                        *checked = now;
                    }
                    placed.children = std::mem::take(&mut b.children);
                    if let (BlockKind::Image { url: shown, .. }, BlockKind::Image { url, .. }) =
                        (&b.kind, &mut placed.kind)
                        && shown.starts_with("local:")
                    {
                        url.clone_from(shown);
                    }
                    *b = placed;
                }
                if self.draft_after.as_deref() == Some(temp.as_str()) {
                    self.draft_after = Some(block.id.clone());
                }
                if self.editing.as_ref().is_some_and(|e| e.block == temp)
                    && let Some(e) = &mut self.editing
                {
                    e.block.clone_from(&block.id);
                }
            }
            Done::Created { temp, item } => {
                let real = item.id.clone();
                if let Some(i) = self.items.iter_mut().find(|i| i.id == temp) {
                    i.id.clone_from(&real);
                    i.url.clone_from(&item.url);
                }
                self.replace_temp(&temp, &real);
                if let Some(d) = self.docs.get_mut(&real) {
                    d.url.clone_from(&item.url);
                }
            }
            Done::CreateFailed { temp, error } => {
                self.items.retain(|i| i.id != temp);
                self.docs.remove(&temp);
                for doc in self.docs.values_mut() {
                    if let Body::Database { rows, .. } = &mut doc.body {
                        rows.retain(|r| r.id != temp);
                    }
                }
                if self.current.as_deref() == Some(temp.as_str()) {
                    self.current = None;
                    self.title_edit = None;
                    if let Some(prev) = self.back.pop() {
                        self.navigate(&prev, false);
                    }
                }
                self.say(format!("Couldn't make the page: {error}"), now);
            }
            Done::BlockComments(found) => {
                for (block, list) in found {
                    self.comments.insert(block, Comments::Ready(list));
                }
            }
            Done::Comments { page, comments } => {
                let state = match comments {
                    Ok(list) => Comments::Ready(list),
                    Err(e) => Comments::Failed(e),
                };
                self.comments.insert(page, state);
            }
            Done::Commented {
                page,
                temp,
                comment,
            } => match comment {
                Ok(c) => {
                    if let Some(Comments::Ready(list)) = self.comments.get_mut(&page)
                        && let Some(x) = list.iter_mut().find(|x| x.id == temp)
                    {
                        *x = c;
                    }
                }
                Err(e) => {
                    if let Some(Comments::Ready(list)) = self.comments.get_mut(&page) {
                        list.retain(|x| x.id != temp);
                    }
                    self.say(format!("Couldn't add the comment: {e}"), now);
                }
            },
            Done::ViewRows { db, view, rows } => {
                if self.db.view.as_deref() != Some(view.as_str()) {
                    return;
                }
                self.view_loading = false;
                match rows {
                    Ok(new) => {
                        if let Some(Body::Database { rows, .. }) =
                            self.docs.get_mut(&db).map(|d| &mut d.body)
                        {
                            *rows = new;
                        }
                    }
                    Err(e) => self.say(format!("Couldn't load the view: {e}"), now),
                }
            }
            Done::Image { url, bytes } => {
                let loaded = match (bytes, &self.image_cache) {
                    (Ok(b), Some(cache)) => Ok(cache.load(b)),
                    (Err(e), _) => Err(e),
                    (Ok(_), None) => Err("No image cache".into()),
                };
                self.images.insert(url, loaded);
            }
            Done::Schema { doc, error } => {
                if let Some(e) = error {
                    self.say(format!("Couldn't change the property: {e}"), now);
                }
                if let Some(doc) = doc {
                    self.apply(Done::Opened { seq: 0, doc }, now);
                }
            }
            Done::WriteFailed(e) => self.say(format!("Couldn't save to Notion: {e}"), now),
        }
    }

    /// Picks up changes made in Notion: the open page when it changed there (never while
    /// something here is being typed or saved), and the sidebar now and then.
    fn refresh(&mut self, now: f64) {
        let Some(w) = &self.worker else {
            return;
        };
        let idle = w.idle();
        if now >= self.next_refresh {
            self.next_refresh = now + REFRESH_SECS;
            let busy =
                self.editing.is_some() || self.title_edit.is_some() || self.load == Load::Loading;
            if let (false, true, Some(id)) = (busy, idle, self.current.clone())
                && let Some(edited) = self.docs.get(&id).map(|d| d.edited.clone())
                && !edited.is_empty()
            {
                let kind = self.kind_of(&id);
                self.send(Job::Refresh { id, kind, edited });
            }
        }
        if now >= self.next_sync {
            if self.next_sync > 0.0 && self.sync == Sync::Ready && idle {
                self.quiet_sync = true;
                self.send(Job::Sync);
            }
            self.next_sync = now + SYNC_SECS;
        }
    }

    /// After a sync: keep the open page if it still exists, else the last one, else the first.
    fn open_first(&mut self) {
        let keep = self
            .current
            .as_ref()
            .is_some_and(|c| self.item(c).is_some());
        if keep {
            return;
        }
        let home = self.startup == settings::Startup::Home;
        if !home && self.restore_tabs() {
            return;
        }
        let first = self
            .prefs
            .get::<String>("last")
            .filter(|id| !home && self.item(id).is_some())
            .or_else(|| self.children_of(None).first().map(|i| i.id.clone()));
        self.current = None;
        self.back.clear();
        self.forward.clear();
        if let Some(id) = first {
            self.navigate(&id, false);
        }
    }
}

fn collect_databases(blocks: &[Block], out: &mut Vec<String>) {
    for b in blocks {
        if matches!(b.kind, BlockKind::ChildDatabase(_)) {
            out.push(b.id.clone());
        }
        collect_databases(&b.children, out);
    }
}

fn collect_images(blocks: &[Block], out: &mut Vec<String>) {
    for b in blocks {
        if let BlockKind::Image { url, .. } = &b.kind
            && !url.is_empty()
        {
            out.push(url.clone());
        }
        collect_images(&b.children, out);
    }
}

fn remove_block(blocks: &mut Vec<Block>, id: &str) {
    blocks.retain(|b| b.id != id);
    for b in blocks {
        remove_block(&mut b.children, id);
    }
}

/// The page id at the end of a Notion link ("/Page-title-<32 hex>" or notion.so/<32 hex>), without dashes.
pub fn notion_page_id(url: &str) -> Option<String> {
    if !(url.starts_with('/') || url.contains("notion.so")) {
        return None;
    }
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let last = path.rsplit('/').next().unwrap_or(path).replace('-', "");
    let hex: String = last
        .chars()
        .rev()
        .take(32)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    (hex.len() == 32 && hex.chars().all(|c| c.is_ascii_hexdigit())).then(|| hex.to_lowercase())
}

fn setup(s: &mut App, waker: rune::Waker) {
    s.image_cache = Some(ImageCache::new(waker.clone()));
    s.math.set_waker(waker.clone());
    s.updates = Some(Updates {
        done: std::sync::Arc::default(),
        waker: waker.clone(),
    });
    s.waker = Some(waker);
    if s.sync != Sync::Demo || std::env::var_os("RUNTION_DEMO").is_some() {
        return;
    }
    if let Some(token) = App::token() {
        s.go_live(token, TokenSource::Env);
        return;
    }
    let saved = s.workspace.clone().and_then(|ws| secret::load_for(&ws));
    if let Some(token) = saved {
        s.go_live(token, TokenSource::Vault);
    } else if let Some(token) = secret::load() {
        s.legacy_token = Some(token.clone());
        s.go_live(token, TokenSource::Vault);
    }
}

/// How often the open page and the sidebar look for changes made elsewhere.
const REFRESH_SECS: f64 = 30.0;
const SYNC_SECS: f64 = 300.0;

fn poll(s: &mut App, now: f64, tx: &mut Tx) -> bool {
    let mut changed = s.math.changed();
    s.keep_window(now, tx);
    s.refresh(now);
    if s.worker.is_some() {
        wake_by(tx, (s.next_refresh - now).min(s.next_sync - now));
    }
    if s.notice.as_ref().is_some_and(|(_, until)| now >= *until) {
        s.notice = None;
        changed = true;
    }
    if s.trashed.as_ref().is_some_and(|t| now >= t.until) {
        s.trashed = None;
        changed = true;
    }
    if let Some(t) = &s.trashed {
        wake_by(tx, t.until - now);
    }
    if s.copied.is_some() && now >= s.copied_until {
        s.copied = None;
        changed = true;
    }
    let checked = std::mem::take(&mut *s.checked.lock().expect("connect results"));
    for result in checked {
        changed = true;
        match result {
            Ok((token, me, note)) => {
                s.connect = None;
                s.remember_workspace(&me);
                s.set_workspace(Some(me.workspace_id.clone()));
                s.go_live(token, TokenSource::Vault);
                if me.first_name.is_some() {
                    s.first_name = me.first_name;
                }
                if let Some(n) = note {
                    s.say(n, now);
                }
            }
            Err(e) => {
                if let Some(c) = &mut s.connect {
                    c.checking = false;
                    c.error = Some(e);
                }
            }
        }
    }
    let found = s.updates.as_ref().map(Updates::take).unwrap_or_default();
    for u in found {
        if matches!(s.update, Update::Checking) && u == Update::UpToDate && now > 1.0 {
            s.say(
                format!("Runtion {} is the newest version.", updater::VERSION),
                now,
            );
        }
        s.update = u;
        changed = true;
    }
    if updater::enabled() && s.updates.is_some() {
        if s.next_update_check == 0.0 {
            s.next_update_check = now + 5.0;
        }
        if now >= s.next_update_check {
            s.next_update_check = now + 6.0 * 3600.0;
            if matches!(
                s.update,
                Update::Idle | Update::UpToDate | Update::Failed(_)
            ) && let Some(u) = &s.updates
            {
                u.run(None, s.auto_update);
            }
        }
        wake_by(tx, s.next_update_check - now);
    }
    let done = s.worker.as_ref().map(Worker::take).unwrap_or_default();
    for d in done {
        s.apply(d, now);
        changed = true;
    }
    if let Some((_, until)) = &s.notice {
        wake_by(tx, until - now);
    }
    changed
}

/// Wakes the app `secs` from now to clear something timed; "never" (a scene's pinned notice) doesn't.
fn wake_by(tx: &mut Tx, secs: f64) {
    if secs.is_finite() && secs < 86_400.0 {
        tx.wake_after(Duration::from_secs_f64(secs.max(0.05)));
    }
}

fn on_key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if SETTINGS.matches_tx(ev, tx) {
        s.open_settings();
        return true;
    }
    if SEARCH.matches_tx(ev, tx) || SEARCH_P.matches_tx(ev, tx) {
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
    if NEW_PAGE.matches_tx(ev, tx) {
        s.new_page(tx);
        return true;
    }
    if COMMENTS.matches_tx(ev, tx) {
        s.toggle_comments();
        return true;
    }
    if NEW_TAB.matches_tx(ev, tx) {
        s.new_tab_page(tx);
        return true;
    }
    if CLOSE_TAB.matches_tx(ev, tx) {
        s.close_active_tab(tx.clock());
        return true;
    }
    if NEXT_TAB.matches_tx(ev, tx) || PREV_TAB.matches_tx(ev, tx) {
        s.cycle_tab(ev.mods.shift);
        return true;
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
    match editing::undo_key(ev) {
        Some(true) => s.redo(),
        Some(false) => s.undo(),
        None => return false,
    }
    true
}

/// Up and Down move through the search results before the search field takes them as caret moves.
fn on_key_capture(s: &mut App, ev: &KeyEvent, _tx: &mut Tx) -> bool {
    if s.palette.is_none() || ev.mods.cmd || ev.mods.ctrl || ev.mods.alt {
        return false;
    }
    match ev.key {
        rune::Key::Down => s.palette_move(1),
        rune::Key::Up => s.palette_move(-1),
        _ => return false,
    }
    true
}

fn on_close(s: &mut App, _tx: &mut Tx) {
    s.commit_edit();
    s.commit_title();
    let _ = s.prefs.set("sidebar", &s.sidebar.width());
}

fn app(spec: AppSpec<App>) -> rune::App<App> {
    rune::App::new(spec)
        .on_key_capture(on_key_capture)
        .on_close(on_close)
}

/// A window as kept between launches: its size in points and whether it's maximized.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Frame {
    pub w: f32,
    pub h: f32,
    pub maximized: bool,
}

/// The window as the last session left it, unless this run renders a scene.
fn saved_frame() -> Option<Frame> {
    let rendering =
        std::env::args().any(|a| matches!(a.as_str(), "--snap" | "--scene" | "--script"));
    if rendering {
        return None;
    }
    Prefs::open(PREFS_ID)
        .get::<Frame>("window")
        .filter(|f| f.w.is_finite() && f.h.is_finite() && f.w >= 720.0 && f.h >= 480.0)
}

impl App {
    /// Keeps the window's size for the next launch once it has stopped changing for a second.
    fn keep_window(&mut self, now: f64, tx: &mut Tx) {
        let Some(f) = self.window.get() else {
            return;
        };
        if Some(f) == self.saved_window {
            return;
        }
        if self.window_moved_at == 0.0 {
            self.window_moved_at = now;
        }
        if now - self.window_moved_at < 1.0 {
            tx.wake_after(std::time::Duration::from_millis(1100));
            return;
        }
        self.window_moved_at = 0.0;
        self.saved_window = Some(f);
        let _ = self.prefs.set("window", &f);
    }
}

fn spec() -> AppSpec<App> {
    AppSpec::<App> {
        min_size: Some((720.0, 480.0)),
        scenes: &[
            ("page", |_| {}),
            ("reading", |s| s.navigate("reading", true)),
            ("serif", |s| {
                s.restyle(|l| {
                    l.font = style::Font::Serif;
                    l.wide = true;
                })
            }),
            ("tabs", |s| {
                s.open_in_new_tab("reading");
                s.open_in_new_tab("roadmap");
                s.select_tab("t2");
            }),
            ("trip", |s| s.navigate("trip", true)),
            ("database", |s| s.navigate("roadmap", true)),
            ("calendar", |s| {
                s.navigate("roadmap", true);
                s.select_view("v-calendar");
            }),
            ("gallery", |s| {
                s.navigate("roadmap", true);
                s.select_view("v-gallery");
            }),
            ("list", |s| {
                s.navigate("roadmap", true);
                s.select_view("v-items");
            }),
            ("database-sorted", |s| {
                s.navigate("roadmap", true);
                s.db.sorts = vec![(1, true)];
                s.db.filter = "progress".into();
                s.db_filter = TextEdit::new("progress");
            }),
            ("filters", |s| {
                s.navigate("roadmap", true);
                s.db.sorts = vec![(3, false)];
                s.add_filter(2, "rich_text");
                s.rule_edit = TextEdit::new("Lasse");
                s.close_filter();
                s.add_filter(1, "status");
                s.set_filter_value(1, "In progress");
            }),
            ("code", |s| {
                s.navigate("journal-dec-10", true);
            }),
            ("settings", |s| s.settings_open = true),
            ("column-menu", |s| {
                s.navigate("roadmap", true);
                s.col_name = TextEdit::new("Owner");
                s.menu = Some(MenuAt::Column(2));
                s.db.type_open = true;
            }),
            ("row", |s| {
                s.navigate("roadmap", true);
                s.navigate("r2", true);
            }),
            ("toggle-open", |s| {
                s.open_toggles.insert("h-tg".into());
            }),
            ("palette", |s| s.palette = Some(Palette::new(""))),
            ("palette-query", |s| s.palette = Some(Palette::new("dec"))),
            ("editing", |s| {
                s.open_editor("h-p1", editing::Caret::End);
            }),
            ("draft-after", |s| {
                s.draft_after = Some("h-t2".into());
                s.draft = TextEdit::new("[] Book the venue");
            }),
            ("title-edit", |s| {
                s.title_edit = Some(TextEdit::new("Home sweet home"))
            }),
            ("menu", |s| s.menu = Some(MenuAt::Account)),
            ("page-menu", |s| s.menu = Some(MenuAt::Page)),
            ("block-menu", |s| {
                s.menu = Some(MenuAt::Block(
                    "h-t2".into(),
                    PointerPress { x: 700.0, y: 380.0 },
                ))
            }),
            ("nav-menu", |s| {
                s.menu = Some(MenuAt::Nav(
                    "journal".into(),
                    PointerPress { x: 140.0, y: 120.0 },
                ))
            }),
            ("trash", |s| s.confirm_trash = Some("home".into())),
            ("comments", |s| {
                s.comments_pane = PaneState::new(320.0).range(260.0, 480.0);
                s.load_comments();
            }),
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
            ("sync-error", |s| {
                s.items.clear();
                s.docs.clear();
                s.current = None;
                s.sync = Sync::Failed("Notion didn't accept the token. Check NOTION_TOKEN.".into());
            }),
            ("error", |s| {
                s.docs.clear();
                s.load = Load::Failed("This page isn't shared with the integration.".into());
            }),
            ("empty-page", |s| s.navigate("recipes", true)),
            ("notice", |s| {
                s.notice = Some((
                    "Couldn't save to Notion: Notion took too long to answer.".into(),
                    f64::MAX,
                ))
            }),
            ("collapsed", |s| {
                s.sidebar = PaneState::new(264.0).range(200.0, 420.0).collapsed()
            }),
            ("glass", |s| s.assume_blur = true),
            ("glass-menu", |s| {
                s.assume_blur = true;
                s.menu = Some(MenuAt::Account);
            }),
            ("board", |s| {
                s.navigate("roadmap", true);
                s.db.board = true;
            }),
            ("row-status", |s| {
                s.navigate("roadmap", true);
                s.navigate("r2", true);
                s.menu = Some(MenuAt::Prop("Status".into()));
            }),
            ("row-date", |s| {
                s.navigate("roadmap", true);
                s.navigate("r2", true);
                let mut edit = TextEdit::new("2026-12-18");
                edit.focused = true;
                s.prop_edit = Some(PropEdit {
                    page: None,
                    name: "Due".into(),
                    edit,
                });
            }),
            ("icon-picker", |s| s.menu = Some(MenuAt::Icon)),
            ("undo", |s| {
                s.confirm_trash = Some("trip".into());
                s.trash(0.0);
                if let Some(t) = &mut s.trashed {
                    t.until = f64::MAX;
                }
            }),
            ("update-ready", |s| s.update = Update::Ready("0.2.0".into())),
            ("update-installing", |s| {
                s.update = Update::Installing("0.2.0".into())
            }),
            ("connect", |s| {
                let mut edit = TextEdit::new("ntn_1234567890abcdef");
                edit.set_secure(true);
                s.connect = Some(Connect {
                    edit,
                    error: None,
                    checking: false,
                });
            }),
            ("connect-error", |s| {
                let mut edit = TextEdit::new("ntn_wrong");
                edit.set_secure(true);
                s.connect = Some(Connect { edit, error: Some("Notion didn't accept that token. Copy the secret again from the integration's page.".into()), checking: false });
            }),
            ("solid", |s| s.translucent = false),
        ],
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(on_key),
        ..AppSpec::new("Runtion", (1180.0, 760.0), App::launch, view::view)
    }
}

/// The menu bar's File, View and Go menus (macOS; Windows and Linux have Runtion's own chrome),
/// with the same keys the window takes.
fn native_menus() -> Vec<rune::MenuItem<App>> {
    use rune::MenuItem as Native;
    let key = |s: &str| s.parse::<rune::Shortcut>().expect("a menu shortcut");
    vec![
        Native::new("Settings…", |s: &mut App, _: &mut Tx| s.open_settings())
            .id("settings")
            .key_equivalent(key("mod+comma")),
        Native::new("New Page", |s: &mut App, tx: &mut Tx| s.new_page(tx))
            .id("new-page")
            .menu("File")
            .key_equivalent(key("mod+n")),
        Native::new("New Tab", |s: &mut App, tx: &mut Tx| s.new_tab_page(tx))
            .id("new-tab")
            .menu("File")
            .key_equivalent(key("mod+t")),
        Native::new("Close Tab", |s: &mut App, tx: &mut Tx| {
            s.close_active_tab(tx.clock())
        })
        .id("close-tab")
        .menu("File")
        .key_equivalent(key("mod+w")),
        Native::separator().menu("File"),
        Native::new("Copy as Markdown", |s: &mut App, tx: &mut Tx| {
            s.copy_markdown(tx)
        })
        .id("copy-markdown")
        .menu("File"),
        Native::new("Reload", |s: &mut App, _: &mut Tx| s.reload())
            .id("reload")
            .menu("File")
            .key_equivalent(key("mod+r")),
        Native::new("Search", |s: &mut App, tx: &mut Tx| s.open_palette(tx))
            .id("search")
            .menu("View")
            .key_equivalent(key("mod+k")),
        Native::new("Sidebar", |s: &mut App, _: &mut Tx| s.sidebar.toggle())
            .id("sidebar")
            .menu("View")
            .key_equivalent(key("mod+shift+b")),
        Native::new("Comments", |s: &mut App, _: &mut Tx| s.toggle_comments())
            .id("comments")
            .menu("View")
            .key_equivalent(key("mod+shift+m")),
        Native::new("Back", |s: &mut App, _: &mut Tx| s.go_back())
            .id("back")
            .menu("Go")
            .key_equivalent(key("mod+bracketleft")),
        Native::new("Forward", |s: &mut App, _: &mut Tx| s.go_forward())
            .id("forward")
            .menu("Go")
            .key_equivalent(key("mod+bracketright")),
    ]
}

fn main() {
    rune::prewarm_gpu();
    let backdrop = if cfg!(target_os = "windows") {
        WindowBackdrop::Acrylic
    } else {
        WindowBackdrop::Blur
    };
    let chrome = Chrome {
        full_size_content: true,
        traffic_lights: Some((18.0, 21.0)),
        drag_regions: true,
    };
    let mut options = WindowOptions::default();
    options.transparent = true;
    let frame = saved_frame();
    let mut spec = spec();
    if let Some(f) = frame {
        spec.size = (f.w, f.h);
    }
    let mut runtion = app(spec).maximized(frame.is_some_and(|f| f.maximized));
    if cfg!(target_os = "macos") {
        for item in native_menus() {
            runtion = runtion.menu_item(item);
        }
    }
    runtion
        .chrome(chrome)
        .window_options(options)
        .window_backdrop(backdrop)
        .run();
}

#[cfg(test)]
mod tests;
