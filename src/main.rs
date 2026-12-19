//! Runtion: a native Notion client drawn by Rune. The sidebar is the workspace's page tree, the
//! main panel a page or a database, and Ctrl/⌘ K jumps anywhere. Pages are written to in place:
//! to-dos tick, plain text edits, new lines take Notion's Markdown shortcuts, blocks turn into
//! other blocks or go away, and pages are made, renamed and moved to the trash. An ordered queue
//! sends edits to Notion. Confirmed copies and drafts are stored separately for offline use.
//!
//! ```sh
//! NOTION_TOKEN=ntn_… cargo run --release   # your workspace
//! cargo run                                # sign in or reopen the saved workspace
//! cargo run -- --snap out/page.png --scene page --theme dark --scale 2
//! ```

mod blocks;
mod cache;
mod code;
mod database;
#[cfg(any(test, debug_assertions, feature = "tooling"))]
mod demo;
mod editing;
mod editor;
mod export;
mod filters;
mod icons;
mod local;
mod login;
mod mentions;
mod notifications;
mod notion;
mod paste;
mod saves;
mod schema;
mod secret;
mod session;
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

// Keep existing preferences, account selection and recovery data across the rename.
const PREFS_ID: &str = "dev.runtion";

#[derive(Clone, Debug, PartialEq)]
pub enum Sync {
    /// No saved or temporary connection. Only the login form is available.
    SignedOut,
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
    /// Saved views that need more room than the tab strip has.
    Views,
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
    /// A newer release awaiting installation after a check.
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
    /// Discovering a release never starts an install. The UI makes that decision
    /// after checking the current preference and how the check was started.
    fn run(&self, install: Option<updater::Release>) {
        let done = self.done.clone();
        let wake = self.waker.clone();
        let task = std::thread::Builder::new()
            .name("runtion-update".into())
            .spawn(move || {
                let result = match install {
                    Some(r) => match updater::install(&r) {
                        Ok(()) => Update::Ready(r.version),
                        Err(e) => Update::Failed(e),
                    },
                    None => match updater::check() {
                        Ok(Some(r)) => Update::Available(r),
                        Ok(None) => Update::UpToDate,
                        Err(e) => Update::Failed(e),
                    },
                };
                done.lock().expect("update results").push(result);
                wake();
            });
        if let Err(error) = task {
            self.done
                .lock()
                .expect("update results")
                .push(Update::Failed(error.to_string()));
            (self.waker)();
        }
    }

    fn take(&self) -> Vec<Update> {
        std::mem::take(&mut *self.done.lock().expect("update results"))
    }
}

/// Shared secure form for the signed-out window and adding a workspace.
pub struct Connect {
    pub edit: TextEdit,
    pub error: Option<String>,
    pub checking: bool,
    pub help: bool,
    focus: bool,
}

impl Connect {
    fn new() -> Self {
        let mut edit = TextEdit::new("");
        edit.set_secure(true);
        Self {
            edit,
            checking: false,
            error: None,
            help: false,
            focus: true,
        }
    }
}

/// Where the token came from: the environment wins over the vault, and only a vault token can
/// be disconnected from inside the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenSource {
    Env,
    Vault,
    /// The credential works, but its vault write failed.
    Temporary,
}

/// A validated credential, identity and the workspace where this attempt began.
type Checked = Result<(String, notion::Me, Option<String>), String>;

/// Locations removed from other documents, kept so Undo can restore their exact order.
enum Detached {
    Row {
        db: String,
        index: usize,
        row: notion::Row,
    },
    Link {
        page: String,
        parent: Option<String>,
        index: usize,
        block: Block,
    },
}

pub struct Trashed {
    detached: Vec<Detached>,
    pub id: String,
    pub kind: Kind,
    pub items: Vec<Item>,
}

#[derive(Clone, Copy)]
enum OnOpen {
    Rename,
    NewRow,
    NewTab,
}

pub struct App {
    on_open: Option<(String, OnOpen)>,
    pub items: Vec<Item>,
    pub sync: Sync,
    pub first_name: Option<String>,
    pub expanded: HashSet<String>,
    pub sidebar: PaneState,
    sidebar_hidden: std::cell::Cell<bool>,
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
    toggle_errors: HashMap<String, String>,
    peek_error: Option<String>,
    pub palette: Option<Palette>,
    pub menu: Option<MenuAt>,
    /// The "Turn into" submenu of the block menu.
    pub submenu: bool,
    drafts: session::Drafts,
    reading_files: Vec<paste::ReadingFile>,
    pending_cache: session::PendingCache,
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
    /// Rows reside on their database, so their active view must travel with them.
    saved_views: HashMap<String, DbView>,
    previous_view: Option<DbView>,
    /// The value being typed into the open filter.
    pub rule_edit: TextEdit,
    /// When to look whether the open page changed in Notion, and when to sync the sidebar.
    now: f64,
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
    pub icon_style: settings::IconStyle,
    pub startup: settings::Startup,
    pub settings_open: bool,
    pub settings_pane: settings::Pane,
    pub settings_search: TextEdit,
    /// The workspaces connected on this computer, each with its token in the vault: id and name.
    pub workspaces: Vec<(String, String)>,
    /// The one showing.
    pub workspace: Option<String>,
    temporary_name: Option<String>,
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
    pub confirm_prop: Option<schema::DeleteTarget>,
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
    save_problem: Option<String>,
    confirm_exit: Option<saves::Exit>,
    disconnect_prompt: Option<bool>,
    pub(crate) notice: Option<notifications::Stack>,
    /// The code block whose Copy just ran, showing "Copied" until `copied_until`.
    pub copied: Option<String>,
    pub copied_until: f64,
    pub translucent: bool,
    /// Scenes set this to render the translucent look headless, where nothing blurs the desktop.
    pub assume_blur: bool,
    pub update: Update,
    automatic_check: bool,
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
    local: Option<local::Session>,
    opening_local: Option<local::Opening>,
    seq: u64,
    temp: u64,
}

impl App {
    fn new() -> App {
        App {
            on_open: None,
            items: Vec::new(),
            sync: Sync::SignedOut,
            first_name: None,
            expanded: HashSet::new(),
            sidebar_hidden: std::cell::Cell::new(false),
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
            toggle_errors: HashMap::new(),
            peek_error: None,
            palette: None,
            menu: None,
            submenu: false,
            drafts: session::Drafts::default(),
            reading_files: Vec::new(),
            pending_cache: session::PendingCache::default(),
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
            saved_views: HashMap::new(),
            previous_view: None,
            rule_edit: TextEdit::new(""),
            confirm_prop: None,
            col_name: TextEdit::new(""),
            option_query: TextEdit::new(""),
            now: 0.0,
            next_refresh: 0.0,
            next_sync: 0.0,
            quiet_sync: false,
            page_looks: HashMap::new(),
            default_look: style::PageLook::default(),
            theme: settings::Theme::System,
            icon_style: settings::IconStyle::default(),
            startup: settings::Startup::LastPage,
            settings_open: false,
            settings_pane: settings::Pane::All,
            settings_search: TextEdit::new(""),
            workspaces: Vec::new(),
            workspace: None,
            temporary_name: None,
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
            save_problem: None,
            confirm_exit: None,
            disconnect_prompt: None,
            notice: None,
            copied: None,
            copied_until: 0.0,
            translucent: true,
            assume_blur: false,
            update: Update::Idle,
            automatic_check: false,
            auto_update: true,
            updates: None,
            next_update_check: 0.0,
            connect: Some(Connect::new()),
            token_source: None,
            checked: std::sync::Arc::default(),
            waker: None,
            image_cache: None,
            prefs: Prefs::memory(),
            window: std::cell::Cell::new(None),
            saved_window: None,
            window_moved_at: 0.0,
            worker: None,
            local: None,
            opening_local: None,
            seq: 0,
            temp: 0,
        }
    }

    /// An isolated workspace for test and renderer fixtures only.
    #[cfg(any(test, debug_assertions, feature = "tooling"))]
    fn demo() -> App {
        let mut s = App::new();
        s.comments
            .insert("h-t3".into(), Comments::Ready(demo::block_comments()));
        s.sync = Sync::Ready;
        s.connect = None;
        s.items = demo::items();
        s.people = demo::people();
        s.first_name = Some("Lasse".into());
        s.expanded.insert("journal".into());
        s.navigate("home", false);
        s
    }

    /// No document is visible until setup identifies the launch credential.
    fn launch() -> App {
        // Scenes, snapshots and scripts start from nothing, so every render is the same and none
        // of them touch the settings a real session keeps.
        let rendering = rendering();
        let prefs = if rendering {
            Prefs::memory()
        } else {
            Prefs::open(PREFS_ID)
        };
        let mut s = App::new();
        #[cfg(any(test, debug_assertions, feature = "tooling"))]
        if std::env::args().any(|a| matches!(a.as_str(), "--scene" | "--script")) {
            s = App::demo();
        }
        s.translucent = prefs.get("translucent").unwrap_or(true);
        s.auto_update = prefs.get("auto_update").unwrap_or(true);
        if let Some(w) = prefs.get::<f32>("sidebar") {
            s.sidebar = PaneState::new(w).range(200.0, 420.0);
        }
        s.favorites = prefs.get("favorites").unwrap_or_default();
        s.recent = prefs.get("recent").unwrap_or_default();
        s.page_looks = prefs.get("page_looks").unwrap_or_default();
        s.forget_temporary_preferences();
        s.default_look = prefs.get("default_look").unwrap_or_default();
        s.theme = prefs.get("theme").unwrap_or_default();
        s.icon_style = prefs.get("icon_style").unwrap_or_default();
        crate::ui::use_icon_style(s.icon_style);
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

    fn send(&mut self, job: Job) {
        if let Some(local) = &mut self.local {
            local.changed(job);
            return;
        }
        if self.worker.is_some() && job.is_write() {
            self.track_write(&job);
        }
        if let Some(w) = &self.worker {
            w.send(job);
        }
    }

    fn next_temp(&mut self) -> String {
        if self.is_local() {
            return local::new_id();
        }
        self.temp += 1;
        format!("local-{}", self.temp)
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
                (Parent::Database(_), Some(_)) => false,
                (Parent::Page(p), Some(want)) => p == want,
                (Parent::Page(p) | Parent::Database(p), None) => !known.contains(p.as_str()),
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
        self.flush_document_inputs();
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
        self.on_open = None;
        self.palette = None;
        self.menu = None;
        self.restore_drafts(id);
        self.previous_view = None;
        self.view_loading = false;
        self.confirm_prop = None;
        self.db = self.saved_views.get(id).cloned().unwrap_or_default();
        if let Some(Body::Database { result_view, .. }) = self.docs.get(id).map(|d| &d.body) {
            self.db.view.clone_from(result_view);
        }
        self.db_filter = TextEdit::new(self.db.filter.as_str());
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
        // Even a local page supersedes any foreground read still in flight.
        self.seq += 1;
        if self.is_local() {
            self.load = if self.docs.contains_key(id) {
                Load::Idle
            } else {
                Load::Failed("This local page is unavailable.".into())
            };
            self.want_images(id);
            return;
        }
        if id.starts_with("local-") {
            self.load = Load::Idle;
            return;
        }
        let kind = self.kind_of(id);
        if self.worker.is_some() {
            self.load = Load::Loading;
            self.send(Job::Open {
                view: self.db.view.clone(),
                seq: self.seq,
                id: id.to_owned(),
                kind,
            });
            return;
        }
        self.load = Load::Idle;
        #[cfg(any(test, debug_assertions, feature = "tooling"))]
        if !self.docs.contains_key(id) {
            let fallback = self.item(id).map(|i| Doc {
                id: i.id.clone(),
                title: i.title.clone(),
                icon: i.icon.clone(),
                url: i.url.clone(),
                cover: None,
                title_prop: "title".into(),
                row_source: None,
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
        self.commit_prop_edit(self.now);
        self.commit_peek_title();
        self.peek_error = None;
        self.peek = Some(id.to_owned());
        if self.docs.contains_key(id) {
            return;
        }
        if self.worker.is_some() {
            self.send(Job::Open {
                view: None,
                seq: 0,
                id: id.to_owned(),
                kind: Kind::Page,
            });
        } else {
            #[cfg(any(test, debug_assertions, feature = "tooling"))]
            if let Some(d) = demo::doc(id) {
                self.docs.insert(id.to_owned(), d);
            }
        }
    }

    pub fn close_peek(&mut self) {
        self.commit_prop_edit(self.now);
        self.commit_peek_title();
        self.peek_error = None;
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
            let Some(database) = self.database_of(id) else {
                return;
            };
            let Body::Database { rows, .. } = &database.body else {
                return;
            };
            let Some(r) = rows.iter().find(|r| r.id == id).cloned() else {
                return;
            };
            let db = database.id.clone();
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

    fn editing_document(&self) -> bool {
        self.editing.is_some()
            || self.code_edit.is_some()
            || self.cell_edit.is_some()
            || self.title_edit.is_some()
            || self.prop_edit.is_some()
            || self.peek_title.is_some()
    }

    fn flush_document_inputs(&mut self) {
        if self.current.is_some() {
            self.remember_drafts();
            self.save_drafts();
        }
        if let Some(d) = self
            .current_doc()
            .filter(|d| matches!(d.body, Body::Database { .. }))
        {
            let id = d.id.clone();
            self.close_filter();
            let view = if self.view_loading {
                self.previous_view.as_ref().unwrap_or(&self.db)
            } else {
                &self.db
            };
            self.saved_views.insert(id, view.clone());
        }
        self.commit_edit();
        self.commit_code();
        self.commit_cell();
        self.commit_title();
        self.commit_peek_title();
        self.commit_prop_edit(self.now);
    }

    pub fn go_back(&mut self) {
        if let Some(prev) = self.back.pop() {
            if let Some(cur) = self.current.clone() {
                self.forward.push(cur);
            }
            self.navigate(&prev, false);
        }
    }

    pub fn go_forward(&mut self) {
        if let Some(next) = self.forward.pop() {
            if let Some(cur) = self.current.clone() {
                self.back.push(cur);
            }
            self.navigate(&next, false);
        }
    }

    fn retry_media(&mut self) {
        self.images
            .retain(|_, entry| !matches!(entry,Err(e) if !e.is_empty()));
        self.toggle_errors.clear();
        self.asked_inline.clear();
    }

    pub fn reload(&mut self) {
        self.menu = None;
        self.retry_media();
        if let Some(local) = &mut self.local {
            local.cloud.request();
        }
        if self.worker.is_some() {
            if !self.needs_reconnect() {
                self.sync = Sync::Loading;
            }
            self.quiet_sync = false;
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
            self.toggle_errors.remove(id);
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
                let folded = matches!(
                    b.kind,
                    BlockKind::Toggle(_) | BlockKind::Heading { toggle: true, .. }
                );
                if folded && !open.contains(&b.id) {
                    continue;
                }
                if b.unloaded {
                    out.push(b.id.clone());
                } else {
                    walk(&b.children, open, out);
                }
            }
        }
        let mut want = Vec::new();
        walk(blocks, &self.open_toggles, &mut want);
        for block in want {
            if self.worker.is_some()
                && !self.toggle_errors.contains_key(&block)
                && self.loading_toggles.insert(block.clone())
            {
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
            self.say(format!("Couldn’t save the setting. {e}"), self.now);
        }
    }

    pub fn open_connect(&mut self, tx: &mut Tx) {
        self.menu = None;
        self.cancel_connect();
        self.connect = Some(Connect {
            focus: false,
            ..Connect::new()
        });
        tx.focus("connect-token", false);
    }

    /// Checks the pasted token with Notion off the UI thread, then saves it to the vault.
    pub fn submit_connect(&mut self) {
        let Some(c) = &mut self.connect else { return };
        if c.checking || self.opening_local.is_some() {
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
        if rendering() {
            c.error = Some("Sign in from a regular Runtion window.".into());
            return;
        }
        c.checking = true;
        c.error = None;
        let (out, waker) = (std::sync::Arc::clone(&self.checked), self.waker.clone());
        let origin = self.workspace.clone();
        let task = std::thread::Builder::new()
            .name("runtion-connect".into())
            .spawn(move || {
                let result = notion::Client::new(token.clone()).me().and_then(|me| {
                    if me.workspace_id.is_empty() {
                        return Err("Notion did not return a workspace ID.".into());
                    }
                    Ok((token, me, origin))
                });
                out.lock().expect("connect results").push(result);
                if let Some(w) = waker {
                    w();
                }
            });
        if let Err(e) = task {
            c.checking = false;
            c.error = Some(format!("Couldn't check the connection. {e}"));
        }
    }

    pub(crate) fn cancel_connect(&mut self) {
        self.connect = (self.sync == Sync::SignedOut).then(Connect::new);
        // A late response can only write to its own abandoned mailbox.
        self.checked = std::sync::Arc::default();
    }

    fn can_change_workspace(&mut self, now: f64) -> bool {
        if !self.prepare_to_leave(now) {
            self.say(
                "Can’t change workspaces while this one has unsent edits.",
                now,
            );
            return false;
        }
        true
    }

    /// Only a verified credential for the exact same workspace may resume
    /// paused writes. An unrelated connection must start with an empty queue.
    fn accept_connection(
        &mut self,
        token: String,
        me: notion::Me,
        now: f64,
        save: impl FnOnce(&str, &str) -> Result<(), String>,
    ) {
        let same_workspace = self.workspace.as_deref() == Some(&me.workspace_id)
            && !me.workspace_id.is_empty()
            && self.worker.is_some();
        let can_leave = self.prepare_to_leave(now);
        let renew = same_workspace
            && self
                .save_problem
                .as_ref()
                .is_some_and(|e| e.contains(notion::AUTH_ERROR))
            && self.worker.as_ref().is_some_and(Worker::paused);
        if !can_leave && !renew {
            if let Some(c) = &mut self.connect {
                c.checking = false;
                c.error = Some(
                    "This workspace has unsent edits. Reconnect to the same workspace to retry."
                        .into(),
                );
            }
            return;
        }
        if renew
            && let Some(worker) = &mut self.worker
            && let Err(error) = worker.bind_verified_workspace(&me.workspace_id)
        {
            if let Some(form) = &mut self.connect {
                form.checking = false;
                form.error = Some(format!("Couldn’t transfer pending changes. {error}"));
            }
            return;
        }
        self.cancel_connect();
        self.legacy_token = None;
        let result = save(&me.workspace_id, &token);
        let source = if result.is_ok() {
            self.remember_workspace(&me);
            self.set_workspace(Some(me.workspace_id.clone()));
            TokenSource::Vault
        } else {
            // A one-session credential must not change the default vault entry.
            self.workspace = Some(me.workspace_id.clone());
            TokenSource::Temporary
        };
        if renew && let Some(worker) = &mut self.worker {
            worker.renew(token);
            self.token_source = Some(source);
            self.temporary_name = None;
            self.offline = false;
            self.quiet_sync = false;
            self.sync = Sync::Ready;
            self.loading_toggles.clear();
            self.scanned.clear();
            self.asked_inline.clear();
            self.images.retain(|_, entry| entry.is_ok());
            self.comments.retain(|_, v| matches!(v, Comments::Ready(_)));
            if self.view_loading {
                self.db = self.previous_view.take().unwrap_or_default();
                self.db_filter = TextEdit::new(self.db.filter.as_str());
                self.view_loading = false;
            }
            self.pending_cache.workspace_changed();
            self.save_drafts();
            self.save_failed(worker::RECONNECTED.into());
            self.next_sync = now + 1.0;
            self.next_refresh = now + 1.0;
            if self.current_doc().is_none()
                && let Some(id) = self.current.clone()
            {
                self.fetch(&id);
            } else {
                self.load = Load::Idle;
            }
            if self
                .peek
                .as_ref()
                .is_some_and(|id| !self.docs.contains_key(id))
            {
                self.peek_error = Some("Reconnected. Reload this row.".into());
            }
            if self.comments_pane.is_open() {
                self.load_comments();
            }
        } else {
            let carry = same_workspace.then(|| std::mem::take(&mut self.drafts));
            self.go_live(token, source);
            if let Some(drafts) = carry {
                self.drafts = drafts;
            }
        }
        if me.first_name.is_some() {
            self.first_name = me.first_name;
        }
        if let Err(e) = result {
            self.temporary_name = Some(me.workspace_name);
            self.say(
                format!(
                    "Connected for this session. {} couldn’t save this token. {e}",
                    secret::vault_name()
                ),
                now,
            );
        }
    }

    /// Opens a workspace using the verified token or the saved launch credential.
    fn go_live(&mut self, token: String, source: TokenSource) {
        let Some(waker) = self.waker.clone() else {
            return;
        };
        let workspace = if source == TokenSource::Env {
            None
        } else {
            self.workspace.as_deref()
        };
        // The previous, already flushed session may own this same workspace.
        // Release its lease before opening the replacement connection.
        self.local = None;
        self.opening_local = None;
        self.worker = None;
        let w = Worker::start(token, workspace, waker);
        w.send(Job::Sync);
        w.send(Job::People);
        self.worker = Some(w);
        self.token_source = Some(source);
        self.sync = Sync::Loading;
        self.clear_session();
        if source == TokenSource::Env {
            self.workspace = None;
        }
    }

    fn forget_temporary_preferences(&mut self) {
        self.favorites.retain(|p| !p.starts_with("local-"));
        self.recent.retain(|p| !p.starts_with("local-"));
        self.page_looks.retain(|p, _| !p.starts_with("local-"));
    }

    fn clear_session(&mut self) {
        self.cancel_connect();
        self.forget_temporary_preferences();
        self.disconnect_prompt = None;
        self.settings_open = false;
        self.on_open = None;
        self.people.clear();
        self.drafts = session::Drafts::default();
        self.reading_files.clear();
        self.pending_cache = session::PendingCache::default();
        self.comment_on = None;
        self.comment_edit = None;
        self.comment_draft = TextEdit::new("");
        self.comments_pane.set_open(false);
        self.draft = TextEdit::new("");
        self.draft_after = None;
        self.trashed = None;
        self.confirm_trash = None;
        self.confirm_prop = None;
        self.menu = None;
        self.palette = None;
        self.standin = None;
        self.code_standin = None;
        self.cell_standin = None;
        self.code_edit = None;
        self.cell_edit = None;
        self.prop_edit = None;
        self.peek = None;
        self.peek_title = None;
        self.link_draft = None;
        self.drag = None;
        self.card_drag = None;
        self.slash_closed = None;
        self.mention_closed = None;
        self.loading_toggles.clear();
        self.toggle_errors.clear();
        self.peek_error = None;
        self.open_toggles.clear();
        self.asked_inline.clear();
        self.scanned.clear();
        self.saved_views.clear();
        self.previous_view = None;
        self.view_loading = false;
        self.db = DbView::default();
        self.db_filter = TextEdit::new("");
        self.quiet_sync = false;
        self.next_sync = 0.0;
        self.next_refresh = 0.0;
        self.load = Load::Idle;
        self.offline = false;
        self.notice = None;
        self.save_problem = None;
        self.confirm_exit = None;
        self.temporary_name = None;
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
        if self.is_local() {
            return "Local workspace".into();
        }
        if let Some(name) = &self.temporary_name {
            return name.clone();
        }
        self.workspace
            .as_ref()
            .and_then(|ws| self.workspaces.iter().find(|w| &w.0 == ws))
            .map_or_else(|| "Notion".into(), |w| w.1.clone())
    }

    /// Shows another connected workspace, with its own token from the vault.
    pub fn switch_workspace(&mut self, ws: &str, now: f64) {
        self.menu = None;
        if self.workspace.as_deref() == Some(ws) && self.sync != Sync::SignedOut {
            return;
        }
        if ws == local::ID {
            self.open_local();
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
        if !self.can_change_workspace(now) {
            return;
        }
        self.legacy_token = None;
        self.set_workspace(Some(ws.to_owned()));
        self.go_live(token, TokenSource::Vault);
    }

    /// Do not change the active account until the vault confirms removal.
    pub fn disconnect(&mut self, now: f64) {
        self.menu = None;
        if self.token_source != Some(TokenSource::Vault) || !self.can_change_workspace(now) {
            return;
        }
        let result = match &self.workspace {
            Some(ws) => secret::forget_for(ws),
            None => secret::forget(),
        };
        self.finish_disconnect(result, now);
    }

    fn finish_disconnect(&mut self, result: Result<(), String>, now: f64) {
        if let Err(e) = result {
            self.say(
                format!(
                    "Couldn't remove the token from {}. {e}",
                    secret::vault_name()
                ),
                now,
            );
            return;
        }
        let clear = self.disconnect_prompt.take().unwrap_or(false);
        let cache_error = if clear {
            self.worker
                .as_ref()
                .and_then(Worker::cache)
                .ok_or_else(|| "The cache is unavailable.".to_string())
                .and_then(cache::Store::clear_downloads)
                .err()
        } else {
            None
        };
        if let Some(ws) = self.workspace.take() {
            self.workspaces.retain(|w| w.0 != ws);
            let _ = self.prefs.set("workspaces", &self.workspaces);
        }
        self.set_workspace(None);
        self.legacy_token = None;
        self.worker = None;
        self.token_source = None;
        self.clear_session();
        if let Some((id, token)) = self
            .workspaces
            .iter()
            .find_map(|(id, _)| secret::load_for(id).map(|token| (id.clone(), token)))
        {
            self.set_workspace(Some(id));
            self.go_live(token, TokenSource::Vault);
        } else {
            self.sync = Sync::SignedOut;
            self.connect = Some(Connect::new());
        }
        if let Some(error) = cache_error {
            self.say(
                format!("Disconnected. Could not clear all downloads. {error}"),
                now,
            );
        } else {
            self.info("Disconnected. The saved token was removed.", now);
        }
    }

    /// "Check now" only checks. Installation is always a separate user action here.
    pub fn check_for_updates(&mut self, now: f64) {
        self.menu = None;
        if !updater::enabled() {
            self.info("Updates are disabled in this build.", now);
            return;
        }
        if matches!(
            self.update,
            Update::Checking | Update::Installing(_) | Update::Ready(_)
        ) {
            return;
        }
        if let Some(u) = &self.updates {
            self.automatic_check = false;
            self.update = Update::Checking;
            u.run(None);
            self.update_toast(now);
        }
    }

    fn should_auto_install(&self) -> bool {
        self.automatic_check && self.auto_update && matches!(self.update, Update::Available(_))
    }

    pub fn install_update(&mut self) {
        if let (Update::Available(r), Some(u)) = (&self.update, &self.updates) {
            let r = r.clone();
            self.update = Update::Installing(r.version.clone());
            u.run(Some(r));
            self.update_toast(self.now);
        }
    }

    pub fn toggle_auto_update(&mut self) {
        self.auto_update = !self.auto_update;
        self.menu = None;
        let _ = self.prefs.set("auto_update", &self.auto_update);
    }

    /// The split view may temporarily hide a docked sidebar on a narrow screen.
    /// If the user asks for it, trade the inspector for it instead of toggling a hidden state.
    fn sidebar_control(&mut self) -> &mut PaneState {
        if self.sidebar_hidden.replace(false) {
            self.close_peek();
            self.comments_pane.set_open(false);
            self.sidebar.set_open(false);
        }
        &mut self.sidebar
    }

    pub fn toggle_comments(&mut self) {
        if self.sync == Sync::SignedOut {
            return;
        }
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
        self.remember_comment();
        self.save_drafts();
        self.comment_on = Some(id.to_owned());
        self.restore_comment();
        self.comments_pane.set_open(true);
        self.peek = None;
        self.load_comments();
        tx.focus("comment-draft", false);
    }

    /// Back to the page's own comments.
    pub fn page_comments(&mut self) {
        self.remember_comment();
        self.save_drafts();
        self.comment_on = None;
        self.restore_comment();
        self.load_comments();
    }

    fn load_comments(&mut self) {
        let Some(page) = self.thread() else {
            return;
        };
        if self.comment_on.is_none() && self.kind_of(&page) == Kind::Database {
            return;
        }
        if self.is_local() || page.starts_with("local-") {
            self.comments
                .entry(page)
                .or_insert_with(|| Comments::Ready(Vec::new()));
        } else if self.worker.is_some() {
            self.comments
                .entry(page.clone())
                .or_insert(Comments::Loading);
            self.send(Job::Comments { page });
        } else {
            #[cfg(any(test, debug_assertions, feature = "tooling"))]
            let demo = if self.comment_on.is_some() {
                Vec::new()
            } else {
                demo::comments()
            };
            #[cfg(any(test, debug_assertions, feature = "tooling"))]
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
        if self.workspace_read_only() {
            self.say(
                "This workspace is read-only. Your draft is still here.",
                now,
            );
            return;
        }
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
        self.keep_page(&page);
        self.comment_draft.clear();
        self.remember_comment();
        self.save_drafts();
        if self.worker.is_some() || self.is_local() {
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
        if self.workspace_read_only() {
            return;
        }
        let dark = self.dark.get();
        let Some(c) = self.comment_mut(id) else {
            return;
        };
        let mut edit = editor::to_edit(&c.text, dark);
        edit.focused = true;
        self.comment_edit = Some((id.to_owned(), edit));
    }

    pub fn save_comment_edit(&mut self) {
        if self.workspace_read_only() {
            self.say(
                "This workspace is read-only. Your draft is still here.",
                self.now,
            );
            return;
        }
        let Some((id, edit)) = self.comment_edit.take() else {
            return;
        };
        self.remember_comment();
        self.save_drafts();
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
        if self.workspace_read_only() {
            return;
        }
        if self.comment_edit.as_ref().is_some_and(|(e, _)| e == id) {
            self.comment_edit = None;
            self.remember_comment();
            self.save_drafts();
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
        if self.locked() {
            return;
        }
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
        let after = self
            .draft_after
            .clone()
            .filter(|id| self.block(id).is_some());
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
        self.remember_drafts();
        self.save_drafts();
    }

    pub fn delete_block(&mut self, block: &str) {
        if self.locked() {
            return;
        }
        self.menu = None;
        let Some(back) = self.restore_step(block) else {
            return;
        };
        if let Some(blocks) = self.current_blocks_mut() {
            remove_block(blocks, block);
        }
        self.send(Job::Delete {
            block: block.to_owned(),
        });
        self.record(back);
    }

    /// Makes an "Untitled" page inside the current page (or a row in the current database) and
    /// opens it with its title ready to type.
    pub fn new_page(&mut self, tx: &mut Tx) {
        if self.sync == Sync::SignedOut {
            return;
        }
        self.menu = None;
        let parent = match self.current.clone() {
            Some(cur) if self.kind_of(&cur) == Kind::Database => Parent::Database(cur),
            Some(cur) => Parent::Page(cur),
            None if self.is_local() => Parent::Workspace,
            None => {
                self.say("Open a page first: new pages go inside it.", tx.clock());
                return;
            }
        };
        self.new_page_in(parent, tx);
    }

    fn ready_for_row(&mut self, db: &str, action: OnOpen) -> bool {
        if self.current.as_deref() == Some(db) && (self.load == Load::Loading || self.view_loading)
        {
            self.on_open = Some((db.to_owned(), action));
            return false;
        }
        let ready = matches!(self.docs.get(db).map(|d|&d.body),Some(Body::Database{columns,source,..})
            if !source.is_empty() && columns.iter().any(|c|c.kind=="title"));
        if !ready {
            self.say(
                "Reload the database to get its title property before adding a row.",
                self.now,
            );
        }
        ready
    }

    pub fn new_page_in(&mut self, parent: Parent, tx: &mut Tx) {
        if self.workspace_read_only() || parent == Parent::Workspace && !self.is_local() {
            return;
        }
        if let Parent::Database(db) = &parent
            && !self.ready_for_row(db, OnOpen::NewRow)
        {
            return;
        }
        if matches!(&parent, Parent::Page(id) | Parent::Database(id) if self.read_only(id)) {
            return;
        }
        self.menu = None;
        self.flush_document_inputs();
        let temp = self.create_page(parent);
        self.navigate(&temp, true);
        self.start_title_edit(tx);
    }

    /// Makes an untitled page under `parent` (a row when it's a database), here and in Notion,
    /// and returns the id it has until Notion answers.
    fn create_page(&mut self, parent: Parent) -> String {
        let source = match &parent {
            Parent::Database(db) => self.docs.get(db).and_then(|d| match &d.body {
                Body::Database { source, .. } => Some(source.clone()),
                _ => None,
            }),
            _ => None,
        };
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
        let url = if self.is_local() {
            format!("{}{temp}", local::LINK_PREFIX)
        } else {
            String::new()
        };
        let item = Item {
            id: temp.clone(),
            kind: Kind::Page,
            title: String::new(),
            icon: notion::Icon::None,
            parent: parent.clone(),
            url: url.clone(),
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
            self.keep_page(p);
            self.expanded.insert(p.clone());
        }
        self.docs.insert(
            temp.clone(),
            Doc {
                id: temp.clone(),
                title: String::new(),
                icon: notion::Icon::None,
                url,
                cover: None,
                title_prop: title_prop.clone(),
                schema,
                row_source: source.clone(),
                body: Body::Page {
                    props,
                    blocks: Vec::new(),
                },
                edited: String::new(),
            },
        );
        if self.worker.is_some() || self.is_local() {
            self.send(Job::CreatePage {
                source,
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
        if self.locked() {
            return;
        }
        self.menu = None;
        let Some(db) = self.current.clone() else {
            return;
        };
        if !self.ready_for_row(&db, OnOpen::NewRow) {
            return;
        }
        let temp = self.create_page(Parent::Database(db));
        if let Some(v) = value {
            self.set_prop_on(Some(&temp), column, PropValue::Choose(Some(v)), tx.clock());
        }
        self.open_peek(&temp);
        self.start_peek_title(tx);
    }

    /// Clicking the side peek's title: type a new one.
    pub fn start_peek_title(&mut self, tx: &mut Tx) {
        if self.locked() || self.peek.as_deref().is_some_and(|id| self.read_only(id)) {
            return;
        }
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
            if self.load == Load::Loading {
                self.on_open = self.current.clone().map(|id| (id, OnOpen::Rename));
            }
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
        if self.read_only(id) {
            return;
        }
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
        self.keep_page(&id);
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
        if self.read_only(id) {
            return;
        }
        self.menu = None;
        self.confirm_trash = Some(id.to_owned());
    }

    /// Moves a page (and the sub-pages under it) to Notion's trash and leaves it.
    pub fn trash(&mut self, now: f64) {
        if let Some(id) = self.confirm_trash.take() {
            self.trash_page(id, now);
        }
    }

    fn trash_page(&mut self, id: String, now: f64) {
        if self.read_only(&id) {
            return;
        }
        self.flush_document_inputs();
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
        let mut detached = Vec::new();
        self.items.retain(|i| !gone.contains(&i.id));
        for (page, doc) in &mut self.docs {
            if gone.contains(page) {
                continue;
            }
            match &mut doc.body {
                Body::Database { rows, .. } => {
                    if let Some(index) = rows.iter().position(|r| r.id == id) {
                        detached.push(Detached::Row {
                            db: page.clone(),
                            index,
                            row: rows.remove(index),
                        });
                    }
                }
                Body::Page { blocks, .. } => {
                    if let Some(path) = notion::block_path(blocks, &id) {
                        let (list, parent) = notion::list_at(blocks, &path);
                        let index = path[path.len() - 1];
                        detached.push(Detached::Link {
                            page: page.clone(),
                            parent,
                            index,
                            block: list.remove(index),
                        });
                    }
                }
            }
        }
        self.show_trash(&title, now);
        self.trashed = Some(Trashed {
            id: id.clone(),
            kind,
            items: removed,
            detached,
        });
        self.tabs.remove_pages(&gone);
        if self.peek.as_ref().is_some_and(|p| gone.contains(p)) {
            self.close_peek();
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
        self.save_tabs();
        self.send(Job::Trash { id, kind });
    }

    /// Takes the page just trashed back out and opens it.
    pub fn undo_trash(&mut self) {
        let Some(t) = self.trashed.take() else { return };
        self.hide_trash();
        if self.worker.is_some() {
            self.pending_cache.restore(&t);
        }
        for item in t.items {
            if self.item(&item.id).is_none() {
                self.items.push(item);
            }
        }
        self.send(Job::Restore {
            id: t.id.clone(),
            kind: t.kind,
        });
        for entry in t.detached {
            match entry {
                Detached::Row { db, index, row } => {
                    if let Some(Body::Database { rows, .. }) =
                        self.docs.get_mut(&db).map(|d| &mut d.body)
                        && !rows.iter().any(|r| r.id == row.id)
                    {
                        rows.insert(index.min(rows.len()), row);
                    }
                }
                Detached::Link {
                    page,
                    parent,
                    index,
                    block,
                } => {
                    let Some(blocks) = self.docs.get_mut(&page).and_then(Doc::blocks_mut) else {
                        continue;
                    };
                    if notion::find_block(blocks, &block.id).is_some() {
                        continue;
                    }
                    let list = match parent {
                        None => blocks,
                        Some(id) => match notion::find_block_mut(blocks, &id) {
                            Some(p) => &mut p.children,
                            None => continue,
                        },
                    };
                    list.insert(index.min(list.len()), block);
                }
            }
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

    /// Inline tables live under a page, so the active document is not always the owner.
    fn database_of(&self, page: &str) -> Option<&Doc> {
        let source = self.docs.get(page).and_then(|d| d.row_source.as_deref());
        let owns = |d: &Doc| {
            matches!(&d.body, Body::Database { source: db_source, .. }
            if source.is_none_or(|id| id == db_source))
        };
        if let Some(Parent::Database(id)) = self.item(page).map(|i| &i.parent)
            && let Some(db) = self.docs.get(id).filter(|d| owns(d))
        {
            return Some(db);
        }
        let holds = |d: &Doc| {
            owns(d)
                && matches!(&d.body, Body::Database { rows, .. } if rows.iter().any(|r| r.id == page))
        };
        self.current_doc()
            .filter(|d| holds(d))
            .or_else(|| self.docs.values().find(|d| holds(d)))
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

    fn set_row_prop(&mut self, page: &str, col: &notion::Column, value: PropValue, now: f64) {
        if self.locked() || self.read_only(page) {
            return;
        }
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
        self.keep_page(page);
        self.send(Job::SetProp {
            page: page.to_owned(),
            name: col.name.clone(),
            kind: col.kind.clone(),
            value,
        });
    }

    pub fn start_prop_edit(&mut self, page: Option<&str>, name: &str, tx: &mut Tx) {
        if self.locked() || page.is_some_and(|id| self.read_only(id)) {
            return;
        }
        self.commit_prop_edit(tx.clock());
        self.menu = None;
        let Some(target) = page.map(str::to_owned).or_else(|| self.current.clone()) else {
            return;
        };
        let raw = self
            .prop_cell(&target, name)
            .map(|c| c.input().to_owned())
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
        let Some(cell) = self.prop_cell(&target, &name) else {
            return;
        };
        if cell.input() == edit.text.trim() {
            return;
        }
        match cell.edited_value(&edit.text) {
            Ok(value) => self.set_prop_on(page.as_deref(), &name, value, now),
            Err(error) => self.say(error, now),
        }
    }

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

    /// Sets or clears the open page’s emoji icon.
    pub fn set_icon(&mut self, emoji: Option<&str>) {
        if self.locked() {
            return;
        }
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
        self.keep_page(&id);
        self.send(Job::SetIcon {
            id,
            kind,
            emoji: emoji.map(str::to_owned),
        });
    }

    pub fn remove_cover(&mut self) {
        if self.locked() {
            return;
        }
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
        if self.sync == Sync::SignedOut || self.settings_open || self.connect.is_some() {
            return;
        }
        self.menu = None;
        self.commit_edit();
        self.palette = Some(Palette::new(""));
        tx.focus("palette-query", false);
    }

    /// "Move to": the palette lists the pages `id` can move into.
    pub fn open_move(&mut self, id: &str, tx: &mut Tx) {
        if self.read_only(id) {
            return;
        }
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
        if self.read_only(id) || self.read_only(to) {
            return;
        }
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
            if self.docs.contains_key(&i.id)
                && !out.iter().any(|o| o.id == i.id)
                && self.palette_snippet(&i.id).is_some()
            {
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
                    BlockKind::TableRow(cells) => Some(
                        cells
                            .iter()
                            .map(notion::Text::to_plain)
                            .collect::<Vec<_>>()
                            .join(" "),
                    ),
                    BlockKind::Equation(tex) => Some(tex.clone()),
                    BlockKind::Image { caption, .. } => Some(caption.clone()),
                    BlockKind::Link { label, .. } => Some(label.clone()),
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
        // Lowercasing can expand a character (İ becomes i + a combining dot).
        // Map the match back to the original instead of slicing at a folded byte offset.
        let folded_at = line.to_lowercase().find(words[0])?;
        let mut bytes = 0;
        let at = line
            .char_indices()
            .find_map(|(i, c)| {
                bytes += c.to_lowercase().map(char::len_utf8).sum::<usize>();
                (bytes > folded_at).then_some(i)
            })
            .unwrap_or(0);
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

    pub fn palette_move(&mut self, delta: isize, tx: &mut Tx) {
        let Some(p) = &self.palette else { return };
        let results = self.palette_results();
        if results.is_empty() {
            return;
        }
        let cursor = (p.cursor() as isize + delta).rem_euclid(results.len() as isize) as usize;
        tx.scroll_into_view(format!("palette-{}", results[cursor].id));
        if let Some(p) = &mut self.palette {
            p.cursor = cursor;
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
        if !self.view_loading {
            self.previous_view = Some(self.db.clone());
        }
        self.on_open = None;
        self.db.month = None;
        self.db.view = Some(id.to_owned());
        self.reset_rules();
        if self.worker.is_none() {
            if let Some(Body::Database { result_view, .. }) =
                self.current_doc_mut().map(|d| &mut d.body)
            {
                *result_view = Some(id.to_owned());
            }
        } else {
            self.query_view();
        }
    }

    /// Asks Notion for the rows of the saved view showing, through its filter and sorts.
    fn query_view(&mut self) {
        self.request_rows(None);
    }

    fn selected_view(&self, db: &str, view: &str) -> bool {
        self.current.as_deref() == Some(db) && self.db.view.as_deref().unwrap_or_default() == view
    }

    pub fn load_more(&mut self) {
        if self.view_loading {
            return;
        }
        let Some(Body::Database {
            next_cursor: Some(cursor),
            ..
        }) = self.current_doc().map(|d| &d.body)
        else {
            return;
        };
        let cursor = cursor.clone();
        self.previous_view = Some(self.db.clone());
        self.request_rows(Some(cursor));
    }

    fn request_rows(&mut self, cursor: Option<String>) {
        let Some(doc) = self.current_doc() else {
            return;
        };
        let Body::Database {
            columns,
            views,
            source,
            ..
        } = &doc.body
        else {
            return;
        };
        let view = self
            .db
            .view
            .as_ref()
            .and_then(|id| views.iter().find(|v| v.id == *id))
            .or_else(|| views.first());
        let target = view.and_then(|v| v.source.as_ref()).unwrap_or(source);
        if self.worker.is_none() || target.is_empty() {
            return;
        }
        let job = Job::QueryView {
            db: doc.id.clone(),
            view: self.db.view.clone().unwrap_or_default(),
            source: target.clone(),
            columns: if target == source {
                columns.clone()
            } else {
                Vec::new()
            },
            filter: view.and_then(|v| v.filter.clone()),
            sorts: view.and_then(|v| v.sorts.clone()),
            cursor,
        };
        self.view_loading = true;
        self.send(job);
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
        if let Some(link) = url
            .strip_prefix(local::LINK_PREFIX)
            .or_else(|| url.strip_prefix("produktive://page/"))
        {
            let id = link.split('#').next().unwrap_or_default();
            if self.is_local() && self.item(id).is_some() {
                self.go(id, tx.mods().cmd);
            } else {
                self.say("That page isn’t in the open local workspace.", tx.clock());
            }
            return;
        }
        if local::attachment_id(url).is_some() {
            self.save_attachment(url, "Attachment", tx);
            return;
        }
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
        let Some(doc) = self.current_doc() else {
            return;
        };
        if self.view_loading {
            self.say("Wait for the selected view to finish loading.", tx.clock());
            return;
        }
        let (md, message) = export::current(self, doc);
        tx.copy(&md);
        self.info(message, tx.clock());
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
            if let Some(local) = &mut self.local
                && local::attachment_id(&url).is_some()
                && self.image_cache.is_some()
                && !self.images.contains_key(&url)
            {
                self.images.insert(url.clone(), Err(String::new()));
                local.image(&url);
            }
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
            } else {
                #[cfg(any(test, debug_assertions, feature = "tooling"))]
                if let Some(d) = demo::doc(&db) {
                    self.docs.insert(db, d);
                }
            }
        }
    }

    fn deliver(&mut self, done: Done, now: f64, tx: &mut Tx) {
        let focus = match &done {
            Done::Placed { temp, block, .. } | Done::RemovalFailed { temp, block, .. } => {
                if self
                    .editing
                    .as_ref()
                    .is_some_and(|e| e.block == *temp && e.edit.focused)
                {
                    Some(format!("b-{}/text", block.id))
                } else if self
                    .code_edit
                    .as_ref()
                    .is_some_and(|e| e.block == *temp && e.edit.focused)
                {
                    Some(format!("code-{}", block.id))
                } else {
                    self.cell_edit
                        .as_ref()
                        .filter(|e| e.row == *temp && e.edit.focused)
                        .map(|e| tables::cell_key(&block.id, e.col))
                }
            }
            _ => None,
        };
        let result = match &done {
            Done::Stale(inner) => inner.as_ref(),
            other => other,
        };
        let completed = match result {
            Done::Opened { seq, doc } => *seq == self.seq && self.current.as_ref() == Some(&doc.id),
            Done::ViewLoaded { db, view, .. } => self.selected_view(db, view),
            Done::OpenFailed { seq, .. } if *seq == self.seq => {
                self.on_open = None;
                false
            }
            Done::ViewRows {
                db,
                view,
                rows: Err(_),
            } if self.selected_view(db, view) => {
                self.on_open = None;
                false
            }
            _ => false,
        };
        self.apply(done, now);
        if completed
            && self.load == Load::Idle
            && !self.view_loading
            && let Some((id, action)) = self.on_open.take()
            && self.current.as_ref() == Some(&id)
        {
            match action {
                OnOpen::Rename => self.start_title_edit(tx),
                OnOpen::NewRow => self.new_page(tx),
                OnOpen::NewTab => self.new_tab_page(tx),
            }
        }
        if let Some(key) = focus {
            tx.focus(key, false);
        }
    }

    fn apply(&mut self, done: Done, now: f64) {
        match done {
            Done::QueueUnavailable(error) => {
                self.say(
                    format!("Can’t open local changes. {error} Reopen Runtion to retry."),
                    now,
                );
            }
            Done::Recovered { snapshot, floor } => {
                self.temp = self.temp.max(floor);
                if let Some(data) = snapshot {
                    self.restore_recovery(*data);
                }
            }
            Done::Stale(result) => self.stale_read(*result, now),
            Done::CachedSession { identity, drafts } => {
                if matches!(
                    self.token_source,
                    Some(TokenSource::Env | TokenSource::Temporary)
                ) && let Some((id, name)) = identity
                {
                    self.workspace = Some(id);
                    self.temporary_name = Some(name);
                }
                self.load_drafts(drafts);
            }
            Done::Cached { items, name } => {
                if self.items.is_empty() && !self.pending_cache.workspace_pending() {
                    self.items = items;
                    self.first_name = name;
                    self.open_first();
                }
            }
            Done::CachedDoc { doc } => {
                if !self.docs.contains_key(&doc.id) {
                    let id = doc.id.clone();
                    if self.current.as_ref() == Some(&id)
                        && let Body::Database { result_view, .. } = &doc.body
                    {
                        self.db.view.clone_from(result_view);
                    }
                    self.docs.insert(id.clone(), doc);
                    self.want_images(&id);
                    self.want_databases(&id);
                }
            }
            Done::UploadFailed { temp, name, error } => {
                self.images.remove(&format!("local:{temp}"));
                self.images.remove(&format!("{}{temp}", local::FILE_PREFIX));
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
                    Ok(mut list) => {
                        self.toggle_errors.remove(&block);
                        if let Some(b) = self
                            .docs
                            .get_mut(&page)
                            .and_then(Doc::blocks_mut)
                            .and_then(|bs| notion::find_block_mut(bs, &block))
                        {
                            notion::merge_children(&mut list, &mut b.children);
                            b.children = list;
                            b.unloaded = false;
                        }
                        self.cache_doc(&page);
                        self.want_images(&page);
                        self.want_databases(&page);
                        self.load_toggles(&page);
                    }
                    Err(e) => {
                        self.toggle_errors.insert(block, e.clone());
                        self.say(format!("Couldn't load nested content. {e}"), now);
                    }
                }
            }
            Done::InlineFailed { id } => {
                self.asked_inline.remove(&id);
            }
            Done::Inline { doc } => {
                if self.current.as_deref() != Some(doc.id.as_str()) {
                    self.docs.insert(doc.id.clone(), doc);
                }
            }
            Done::Synced { items, name, me } => {
                if let Some(me) = me.as_ref().filter(|me| !me.workspace_id.is_empty()) {
                    if let Some(store) = self.worker.as_ref().and_then(Worker::cache) {
                        store.save(cache::Save::Identity(
                            me.workspace_id.clone(),
                            me.workspace_name.clone(),
                        ));
                    }
                    if matches!(
                        self.token_source,
                        Some(TokenSource::Env | TokenSource::Temporary)
                    ) {
                        // Never overwrite the preferred vault account or create an unusable vault menu entry.
                        self.workspace = Some(me.workspace_id.clone());
                        self.temporary_name = Some(me.workspace_name.clone());
                    } else {
                        self.remember_workspace(me);
                    }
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
                self.cache_workspace();
                self.open_first();
            }
            Done::SyncFailed(e) if e == notion::AUTH_ERROR => {
                if self.items.is_empty() && self.docs.is_empty() && !self.unsaved() {
                    // The empty shell has nothing to offer offline. Keep the saved
                    // account intact until verification of a replacement succeeds.
                    let from_env = self.token_source == Some(TokenSource::Env);
                    self.worker = None;
                    self.token_source = None;
                    self.legacy_token = None;
                    self.sync = Sync::SignedOut;
                    self.clear_session();
                    self.connect = Some(Connect {
                        error: Some(if from_env {
                            "Notion rejected NOTION_TOKEN. Update or unset it before the next launch.".into()
                        } else {
                            "Your saved connection expired. Paste a new secret to sign in again."
                                .into()
                        }),
                        ..Connect::new()
                    });
                } else {
                    self.reject_credential();
                }
            }
            Done::SyncFailed(e) if self.needs_reconnect() => {
                self.quiet_sync = false;
                self.say(format!("Couldn't verify the connection. {e}"), now);
            }
            Done::SyncFailed(_) if self.quiet_sync => self.quiet_sync = false,
            Done::SyncFailed(e) => {
                if self.items.is_empty() && !self.pending_cache.workspace_pending() {
                    self.sync = Sync::Failed(e);
                } else {
                    self.sync = Sync::Ready;
                    // The sidebar already signals an offline copy. A refusal
                    // needs an explanation even when cached pages are visible.
                    self.offline = notion::is_transient(&e);
                    if !self.offline {
                        self.say(format!("Couldn’t refresh this workspace. {e}"), now);
                    }
                }
            }
            Done::Opened { seq, mut doc } => {
                if seq != 0 && (seq != self.seq || self.current.as_ref() != Some(&doc.id)) {
                    return;
                }
                if seq != 0 {
                    self.load = Load::Idle;
                    self.offline = false;
                }
                let active = self.current.as_deref() == Some(&doc.id)
                    || self.peek.as_deref() == Some(&doc.id);
                if self.docs.contains_key(&doc.id)
                    && ((active && self.editing_document())
                        || self.worker.as_ref().is_some_and(|w| !w.idle()))
                {
                    return;
                }
                if let Body::Database {
                    result_view, views, ..
                } = &doc.body
                {
                    let open = self.current.as_ref() == Some(&doc.id);
                    let desired = if open {
                        self.db.view.as_ref()
                    } else {
                        self.saved_views
                            .get(&doc.id)
                            .and_then(|db| db.view.as_ref())
                    };
                    if open && self.view_loading {
                        return;
                    }
                    if desired != result_view.as_ref() {
                        if desired.is_some_and(|id| !views.iter().any(|v| &v.id == id)) {
                            self.saved_views.remove(&doc.id);
                            if open {
                                self.db = DbView::default();
                                self.db_filter.clear();
                                self.say(
                                    "That view no longer exists. Showing the first view.",
                                    now,
                                );
                            }
                        } else if self.docs.contains_key(&doc.id) {
                            // A later selection superseded this whole-database read.
                            return;
                        }
                    }
                }
                if self.current.as_deref() == Some(doc.id.as_str()) {
                    let _ = self.prefs.set("last", &doc.id);
                }
                if let Some(item) = self.items.iter_mut().find(|i| i.id == doc.id) {
                    item.title.clone_from(&doc.title);
                    item.icon = doc.icon.clone();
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
                if let Some(blocks) = doc.blocks_mut()
                    && let Some(old) = self.docs.get_mut(&id).and_then(Doc::blocks_mut)
                {
                    notion::merge_children(blocks, old);
                }
                if self.peek.as_deref() == Some(&id) {
                    self.peek_error = None;
                }
                self.docs.insert(id.clone(), doc);
                self.cache_doc(&id);
                self.want_images(&id);
                self.want_databases(&id);
                if open && !database {
                    self.scan_comments(&id);
                    self.load_toggles(&id);
                }
                if database {
                    self.reconcile_rows(&id);
                }
            }
            Done::PeekFailed { id, error } => {
                if self.peek.as_deref() == Some(&id) {
                    self.apply(Done::OpenFailed { seq: 0, error }, now);
                }
            }
            Done::OpenFailed { seq, error } => {
                if error == notion::AUTH_ERROR {
                    self.reject_credential();
                }
                if seq == 0 && self.peek.is_some() {
                    self.peek_error = Some(error.clone());
                    self.say(format!("Couldn't load this row. {error}"), now);
                    return;
                }
                if seq == self.seq {
                    let cached = self
                        .current
                        .as_ref()
                        .is_some_and(|c| self.docs.contains_key(c));
                    if cached {
                        self.load = Load::Idle;
                        self.offline = notion::is_transient(&error);
                        if !self.offline && error != notion::AUTH_ERROR {
                            self.say(format!("Couldn’t refresh this page. {error}"), now);
                        }
                    } else {
                        self.load = Load::Failed(error);
                    }
                }
            }
            Done::Placed { page, temp, block } => self.placed(&page, &temp, block),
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
                self.keep_page(&temp);
                self.save_failed(format!(
                    "Couldn't create this page. Your draft is still here. {error}"
                ));
            }
            Done::RemovalFailed {
                page,
                temp,
                block,
                error,
                ..
            } => {
                self.placed(&page, &temp, block);
                self.save_failed(format!("The new block was saved, but the original remains. Retry removes only the original. {error}"));
            }
            Done::Waiting => {}
            Done::Written => {
                if self.worker.as_ref().is_some_and(Worker::idle) {
                    self.save_finished();
                    self.cache_accepted_writes();
                    if self.offline {
                        // Recheck the connection promptly after replay.
                        self.next_sync = now + 1.;
                    }
                    self.confirm_exit = None;
                }
            }
            Done::BlockComments(found) => {
                for (id, list) in found {
                    self.merge_comments(id, list);
                }
            }
            Done::Comments { page, comments } => match comments {
                Ok(list) => self.merge_comments(page, list),
                Err(e) if matches!(self.comments.get(&page),Some(Comments::Ready(v)) if !v.is_empty()) => {
                    self.say(e, now)
                }
                Err(e) => {
                    self.comments.insert(page, Comments::Failed(e));
                }
            },
            Done::Commented {
                page,
                temp,
                comment,
            } => self.complete_comment(page, temp, comment, now),
            Done::ViewLoaded {
                db,
                view,
                source,
                columns,
                batch,
                append,
            } => {
                if !self.selected_view(&db, &view) {
                    return;
                }
                let Some(Body::Database {
                    source: old_source,
                    columns: old_columns,
                    rows,
                    next_cursor,
                    result_view,
                    ..
                }) = self.docs.get_mut(&db).map(|d| &mut d.body)
                else {
                    return;
                };
                if append && *old_source != source {
                    self.view_loading = false;
                    self.say("The data source changed. Reload the view.", now);
                    return;
                }
                *old_source = source;
                *old_columns = columns;
                *next_cursor = batch.next;
                *result_view = self.db.view.clone();
                let mut incoming = batch.rows;
                if append {
                    let ids: HashSet<_> = rows.iter().map(|row| row.id.as_str()).collect();
                    incoming.retain(|row| !ids.contains(row.id.as_str()));
                    rows.extend(incoming);
                } else {
                    *rows = incoming;
                }
                self.view_loading = false;
                self.previous_view = None;
                self.reconcile_rows(&db);
                self.cache_doc(&db);
            }
            Done::ViewRows { db, view, rows } => {
                if !self.selected_view(&db, &view) {
                    return;
                }
                self.view_loading = false;
                match rows {
                    Ok(new) => {
                        if let Some(Body::Database {
                            rows, result_view, ..
                        }) = self.docs.get_mut(&db).map(|d| &mut d.body)
                        {
                            result_view.clone_from(&self.db.view);
                            *rows = new;
                        }
                        self.previous_view = None;
                        self.reconcile_rows(&db);
                    }
                    Err(e) => {
                        self.db = self.previous_view.take().unwrap_or_default();
                        if let Some(Body::Database { result_view, .. }) =
                            self.docs.get_mut(&db).map(|d| &mut d.body)
                        {
                            result_view.clone_from(&self.db.view);
                        }
                        self.db_filter = TextEdit::new(self.db.filter.as_str());
                        self.say(format!("Couldn't load the view. {e}"), now);
                    }
                }
            }
            Done::Image {
                url,
                bytes,
                downloaded,
            } => {
                let loaded = match (bytes, &self.image_cache) {
                    (Ok(b), Some(images)) => {
                        let data: std::sync::Arc<[u8]> = b.into();
                        if downloaded
                            && let Some(store) = self.worker.as_ref().and_then(Worker::cache)
                        {
                            store.save(cache::Save::Image(url.clone(), data.clone()));
                        }
                        Ok(images.load(data))
                    }
                    (Err(e), _) => Err(e),
                    (Ok(_), None) => Err("No image cache".into()),
                };
                self.images.insert(url, loaded);
            }
            Done::Schema { doc, error } => {
                if let Some(e) = error {
                    self.save_failed(format!("Couldn't change the property. {e}"));
                    return;
                }
                if let Some(doc) = doc {
                    self.apply(Done::Opened { seq: 0, doc }, now);
                }
            }
            Done::WriteFailed(e) => self.save_failed(format!("Couldn't save to Notion. {e}")),
        }
    }

    /// Picks up changes made in Notion: the open page when it changed there (never while
    /// something here is being typed or saved), and the sidebar now and then.
    fn refresh(&mut self, now: f64) {
        if self.needs_reconnect() {
            self.next_refresh = now + REFRESH_SECS;
            self.next_sync = now + SYNC_SECS;
            return;
        }
        let Some(w) = &self.worker else {
            return;
        };
        let idle = w.idle();
        if now >= self.next_refresh {
            self.next_refresh = now + REFRESH_SECS;
            let busy = self.editing_document() || self.view_loading || self.load == Load::Loading;
            if let (false, true, Some(id)) = (busy, idle, self.current.clone())
                && let Some(edited) = self.docs.get(&id).map(|d| d.edited.clone())
                && !edited.is_empty()
            {
                let kind = self.kind_of(&id);
                self.send(Job::Refresh {
                    id,
                    kind,
                    edited,
                    view: self.db.view.clone(),
                });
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
        // An external removal is a navigation too. Save the original page’s
        // fields before either tab restoration or an empty workspace clears it.
        if self.current.is_some() {
            self.flush_document_inputs();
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
        } else {
            self.tabs = tabs::Tabs::default();
            self.peek = None;
            self.menu = None;
            self.comment_on = None;
            self.comment_edit = None;
            self.comment_draft.clear();
            self.draft.clear();
            self.draft_after = None;
            self.history.clear();
            self.load = Load::Idle;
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
    let path = if url.starts_with('/') && !url.starts_with("//") {
        url.split(['?', '#']).next()?.to_owned()
    } else {
        let parsed = url::Url::parse(url).ok()?;
        let host = parsed.host_str()?;
        if !matches!(parsed.scheme(), "http" | "https")
            || !(host == "notion.so" || host.ends_with(".notion.so"))
        {
            return None;
        }
        parsed.path().to_owned()
    };
    let last = path
        .trim_end_matches('/')
        .rsplit('/')
        .next()?
        .replace('-', "");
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

fn isolated_run() -> bool {
    std::env::var_os("RUNTION_DEMO").is_some()
        || std::env::var_os("PRODUKTIVE_DEMO").is_some()
        || rendering()
}

fn rendering() -> bool {
    std::env::args().any(|a| {
        matches!(
            a.as_str(),
            "--snap" | "--scene" | "--script" | "--tree" | "--plan" | "--list-scenes" | "--trace"
        )
    })
}

fn setup(s: &mut App, waker: rune::Waker) {
    s.image_cache = Some(ImageCache::new(waker.clone()));
    s.math.set_waker(waker.clone());
    s.updates = Some(Updates {
        done: std::sync::Arc::default(),
        waker: waker.clone(),
    });
    s.waker = Some(waker);
    if s.sync != Sync::SignedOut || isolated_run() {
        return;
    }
    if let Some(token) = App::token() {
        s.go_live(token, TokenSource::Env);
        return;
    }
    if matches!(s.workspace.as_deref(), Some(local::ID | "produktive:local")) {
        s.open_local();
        return;
    }
    let saved = s.workspace.clone().and_then(|ws| secret::load_for(&ws));
    if let Some(token) = saved {
        s.go_live(token, TokenSource::Vault);
    } else if let Some(token) = secret::load() {
        s.workspace = None;
        s.legacy_token = Some(token.clone());
        s.go_live(token, TokenSource::Vault);
    }
}

/// How often the open page and the sidebar look for changes made elsewhere.
const REFRESH_SECS: f64 = 30.0;
const SYNC_SECS: f64 = 300.0;

fn poll(s: &mut App, now: f64, tx: &mut Tx) -> bool {
    s.now = now;
    // Windows can cancel a session shutdown after the quit hook ran.
    #[cfg(windows)]
    if !rune::quitting()
        && let Some(w) = &s.worker
    {
        w.set_closing(false);
    }
    let mut changed = s.math.changed();
    if let Some(c) = &mut s.connect
        && !s.settings_open
        && !c.checking
        && std::mem::take(&mut c.focus)
    {
        tx.focus("connect-token", false);
        changed = true;
    }
    changed |= s.finish_file_reads(now);
    changed |= s.poll_local(tx);
    s.keep_window(now, tx);
    s.refresh(now);
    if s.worker.is_some() {
        wake_by(tx, (s.next_refresh - now).min(s.next_sync - now));
    }
    if s.copied.is_some() && now >= s.copied_until {
        s.copied = None;
        changed = true;
    }
    let checked = std::mem::take(&mut *s.checked.lock().expect("connect results"));
    for result in checked {
        changed = true;
        if !s.connect.as_ref().is_some_and(|c| c.checking) {
            continue;
        }
        match result {
            Ok((token, me, origin)) => {
                if s.workspace != origin || s.waker.is_none() {
                    s.cancel_connect();
                    continue;
                }
                s.accept_connection(token, me, now, secret::save_for);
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
        s.update = u;
        if s.should_auto_install() {
            s.install_update();
        } else {
            s.update_toast(now);
        }
        s.automatic_check = false;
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
                s.automatic_check = true;
                s.update = Update::Checking;
                u.run(None);
                changed = true;
            }
        }
        wake_by(tx, s.next_update_check - now);
    }
    let done = s.worker.as_ref().map(Worker::take).unwrap_or_default();
    for d in done {
        s.deliver(d, now, tx);
        changed = true;
    }
    changed |= s.tick_notices(now, tx);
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
    if s.sync == Sync::SignedOut || s.settings_open || s.connect.is_some() {
        return false;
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
        s.sidebar_control().toggle();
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
fn on_key_capture(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.palette.is_none() || ev.mods.cmd || ev.mods.ctrl || ev.mods.alt {
        return false;
    }
    match ev.key {
        rune::Key::Down => s.palette_move(1, tx),
        rune::Key::Up => s.palette_move(-1, tx),
        _ => return false,
    }
    true
}

fn on_close(s: &mut App, _tx: &mut Tx) {
    s.prepare_exit();
    let _ = s.prefs.set("sidebar", &s.sidebar.width());
}

fn app(spec: AppSpec<App>) -> rune::App<App> {
    ui::install_icons();
    rune::App::new(spec)
        .on_key_capture(on_key_capture)
        .on_close_request(App::request_close)
        .on_quit_request(App::request_quit)
        .on_close(on_close)
        .on_quit(on_close)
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
    let rendering = rendering();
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
        #[cfg(any(test, debug_assertions, feature = "tooling"))]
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
            ("code-menu", |s| {
                s.navigate("journal-dec-10", true);
                s.menu = Some(MenuAt::CodeLang("j10-code".into()));
            }),
            ("filter-conditions", |s| {
                s.navigate("roadmap", true);
                s.add_filter(2, "rich_text");
                s.db.op_open = true;
            }),
            ("settings", App::open_settings),
            ("settings-appearance", |s| {
                s.open_settings();
                s.settings_pane = settings::Pane::Appearance;
            }),
            ("icons-outline", |s| {
                s.set_icon_style(settings::IconStyle::Outline);
                s.menu = Some(MenuAt::Page);
            }),
            ("icons-solid", |s| {
                s.set_icon_style(settings::IconStyle::Solid);
                s.menu = Some(MenuAt::Page);
            }),
            ("settings-pages", |s| {
                s.open_settings();
                s.settings_pane = settings::Pane::Pages;
            }),
            ("settings-search", |s| {
                s.open_settings();
                s.settings_search = TextEdit::new("updates");
            }),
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
            ("workspace-menu", |s| s.menu = Some(MenuAt::Workspace)),
            ("turn-into", |s| {
                s.submenu = true;
                s.menu = Some(MenuAt::Block(
                    "h-t2".into(),
                    PointerPress { x: 224.0, y: 120.0 },
                ));
            }),
            ("block-comments", |s| {
                s.comment_on = Some("h-t3".into());
                s.comments_pane.set_open(true);
                s.load_comments();
            }),
            ("view-picker", |s| {
                s.navigate("roadmap", true);
                s.menu = Some(MenuAt::Views);
            }),
            ("peek", |s| {
                s.navigate("roadmap", true);
                s.open_peek("r2");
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
            ("notice", |s| s.say("Couldn’t open the link.", 0.)),
            ("update-error", |s| {
                s.update = Update::Failed("Check your connection and try again.".into());
                s.update_toast(0.);
            }),
            ("save-failed", |s| {
                s.save_failed(
                    "Couldn’t save to Notion. This page isn’t shared with the integration.".into(),
                );
            }),
            ("save-quit", |s| {
                s.save_failed(
                    "Couldn’t keep pending changes on this computer. The disk is full.".into(),
                );
                s.confirm_exit = Some(saves::Exit::Quit);
            }),
            ("empty-workspace", |s| {
                s.clear_session();
                s.sync = Sync::Ready;
            }),
            ("reconnect", |s| s.reject_credential()),
            ("disconnect", |s| s.disconnect_prompt = Some(false)),
            ("peek-error", |s| {
                s.navigate("roadmap", true);
                s.peek = Some("r1".into());
                s.peek_error = Some("This row couldn’t be loaded.".into());
            }),
            ("database-more", |s| {
                s.navigate("roadmap", true);
                if let Some(Body::Database { next_cursor, .. }) =
                    s.current_doc_mut().map(|d| &mut d.body)
                {
                    *next_cursor = Some("demo".into());
                }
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
                s.select_view("v-board");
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
            }),
            ("update-ready", |s| {
                s.update = Update::Ready("0.2.0".into());
                s.update_toast(0.);
            }),
            ("update-installing", |s| {
                s.update = Update::Installing("0.2.0".into());
                s.update_toast(0.);
            }),
            ("local-empty", App::preview_local),
            ("local-settings", |s| {
                s.preview_local();
                s.open_settings();
                s.settings_pane = settings::Pane::Workspace;
            }),
            ("local-page", |s| {
                s.preview_local();
                let id = s.create_page(Parent::Workspace);
                s.rename_page(&id, "Weekend plans".into());
                s.navigate(&id, false);
                if let Some(blocks) = s.current_blocks_mut() {
                    for line in [
                        "Things to do before the trip",
                        "[] Book the train",
                        "[] Pack the camera",
                    ] {
                        blocks.push(NewBlock::from_markdown(line).local(local::new_id()));
                    }
                }
            }),
            ("local-database", |s| {
                s.preview_local();
                let id = s.create_local_database();
                s.rename_page(&id, "Projects".into());
                s.navigate(&id, false);
                for (title, status) in [
                    ("Build a reading list", "To do"),
                    ("Plan a trip", "In progress"),
                    ("Book a studio", "Done"),
                ] {
                    let row = s.create_page(Parent::Database(id.clone()));
                    s.rename_page(&row, title.into());
                    s.set_prop_on(
                        Some(&row),
                        "Status",
                        PropValue::Choose(Some(status.into())),
                        0.,
                    );
                }
            }),
            ("login", |s| *s = App::new()),
            ("login-help", |s| {
                *s = App::new();
                s.connect.as_mut().unwrap().help = true;
            }),
            ("login-checking", |s| {
                *s = App::new();
                s.connect.as_mut().unwrap().checking = true;
            }),
            ("login-error", |s| {
                *s = App::new();
                s.connect.as_mut().unwrap().error = Some(
                    "Notion didn’t accept this secret. Copy it again and try connecting.".into(),
                );
            }),
            ("connect", |s| s.connect = Some(Connect::new())),
            ("connect-error", |s| {
                s.connect = Some(Connect {
                    error: Some(
                        "Notion didn’t accept this secret. Copy it again and try connecting."
                            .into(),
                    ),
                    ..Connect::new()
                });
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
        Native::new("Sidebar", |s: &mut App, _: &mut Tx| {
            if s.sync != Sync::SignedOut {
                s.sidebar_control().toggle()
            }
        })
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
    // Rune omits the headless CLI from its regular release binary. A script
    // must not accidentally start an interactive desktop session instead.
    #[cfg(not(any(debug_assertions, feature = "tooling")))]
    if rendering() {
        eprintln!(
            "Runtion needs the tooling feature to render scenes. Build with cargo build --release --features tooling or use a debug build."
        );
        std::process::exit(2);
    }
    if !rendering()
        && let Err(e) = rune::set_app_icon(include_bytes!("../packaging/icon.png").as_slice())
    {
        eprintln!("Couldn’t load the Runtion icon. {e}");
    }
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
