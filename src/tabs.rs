//! Tabs, as Notion's desktop app has them: each holds a page and its own back and forward.
//! The app's `current`, `back` and `forward` are the active tab's; switching tabs swaps them.
//! The tab bar's + is how new pages start.

use rune::Tx;

use crate::App;
use crate::notion::Kind;

pub struct Tab {
    pub id: String,
    pub page: Option<String>,
    back: Vec<String>,
    forward: Vec<String>,
    /// A page the + made, which goes back to the trash if the tab closes with it still empty.
    fresh: Option<String>,
}

impl Tab {
    fn new(id: String) -> Tab {
        Tab {
            id,
            page: None,
            back: Vec::new(),
            forward: Vec::new(),
            fresh: None,
        }
    }
}

pub struct Tabs {
    pub list: Vec<Tab>,
    pub active: usize,
    next: u64,
}

impl Default for Tabs {
    fn default() -> Tabs {
        Tabs {
            list: vec![Tab::new("t0".into())],
            active: 0,
            next: 1,
        }
    }
}

impl Tabs {
    fn make(&mut self) -> Tab {
        self.next += 1;
        Tab::new(format!("t{}", self.next))
    }

    pub fn active_id(&self) -> &str {
        &self.list[self.active].id
    }
}

impl App {
    /// Keeps the active tab's page and history in it, before another takes over.
    fn store_tab(&mut self) {
        let t = &mut self.tabs.list[self.tabs.active];
        t.page.clone_from(&self.current);
        t.back.clone_from(&self.back);
        t.forward.clone_from(&self.forward);
    }

    /// Shows the tab at `index`: its page, as it was left, and its history.
    fn show_tab(&mut self, index: usize) {
        self.commit_edit();
        self.commit_title();
        self.store_tab();
        self.tabs.active = index.min(self.tabs.list.len() - 1);
        let t = &self.tabs.list[self.tabs.active];
        let (page, back, forward) = (t.page.clone(), t.back.clone(), t.forward.clone());
        self.current = None;
        if let Some(p) = page {
            self.navigate(&p, false);
        }
        self.back = back;
        self.forward = forward;
        self.save_tabs();
    }

    pub fn select_tab(&mut self, id: &str) {
        if let Some(i) = self.tabs.list.iter().position(|t| t.id == id)
            && i != self.tabs.active
        {
            self.show_tab(i);
        }
    }

    /// Opens `page` in a new tab after the active one, and shows it.
    pub fn open_in_new_tab(&mut self, page: &str) {
        self.store_tab();
        let tab = self.tabs.make();
        let at = self.tabs.active + 1;
        self.tabs.list.insert(at, tab);
        self.show_tab(at);
        self.navigate(page, false);
        self.save_tabs();
    }

    /// The tab bar's +: a new tab with a new page in it, inside the page that was open (or a
    /// new row in the database that was).
    pub fn new_tab_page(&mut self, tx: &mut Tx) {
        let Some(cur) = self.current.clone() else {
            self.open_palette(tx);
            return;
        };
        self.store_tab();
        let tab = self.tabs.make();
        let at = self.tabs.active + 1;
        self.tabs.list.insert(at, tab);
        self.show_tab(at);
        self.current = Some(cur);
        self.new_page(tx);
        self.back.clear();
        if let Some(made) = self.current.clone() {
            self.tabs.list[self.tabs.active].fresh = Some(made);
        }
        self.save_tabs();
    }

    /// Closes a tab (never the last one), showing its neighbour if it was the active one. A page
    /// its + made that's still untitled and empty goes back to the trash.
    pub fn close_tab(&mut self, id: &str, now: f64) {
        if self.tabs.list.len() < 2 {
            return;
        }
        let Some(i) = self.tabs.list.iter().position(|t| t.id == id) else {
            return;
        };
        self.store_tab();
        let closing = self.tabs.list.remove(i);
        if let Some(fresh) = closing
            .fresh
            .filter(|p| closing.page.as_deref() == Some(p.as_str()))
            && self.untouched(&fresh)
        {
            self.discard_page(&fresh, now);
        }
        let active = self.tabs.active;
        if i == active {
            let next = i.min(self.tabs.list.len() - 1);
            self.tabs.active = next;
            let t = &self.tabs.list[next];
            let (page, back, forward) = (t.page.clone(), t.back.clone(), t.forward.clone());
            self.current = None;
            if let Some(p) = page {
                self.navigate(&p, false);
            }
            self.back = back;
            self.forward = forward;
        } else if i < active {
            self.tabs.active -= 1;
        }
        self.save_tabs();
    }

    pub fn close_active_tab(&mut self, now: f64) {
        let id = self.tabs.active_id().to_owned();
        self.close_tab(&id, now);
    }

    /// Ctrl Tab and Ctrl Shift Tab.
    pub fn cycle_tab(&mut self, back: bool) {
        let n = self.tabs.list.len();
        if n > 1 {
            let i = (self.tabs.active + if back { n - 1 } else { 1 }) % n;
            self.show_tab(i);
        }
    }

    pub fn reorder_tab(&mut self, from: usize, to: usize) {
        if from >= self.tabs.list.len() || to >= self.tabs.list.len() {
            return;
        }
        let active = self.tabs.list[self.tabs.active].id.clone();
        let t = self.tabs.list.remove(from);
        self.tabs.list.insert(to, t);
        self.tabs.active = self
            .tabs
            .list
            .iter()
            .position(|t| t.id == active)
            .unwrap_or(0);
        self.save_tabs();
    }

    /// Whether a page is as the + made it: no title and nothing on it.
    fn untouched(&self, page: &str) -> bool {
        self.docs.get(page).is_some_and(|d| {
            d.title.trim().is_empty()
                && match &d.body {
                    crate::notion::Body::Page { blocks, .. } => blocks.is_empty(),
                    crate::notion::Body::Database { .. } => false,
                }
        })
    }

    fn discard_page(&mut self, page: &str, now: f64) {
        let kind = self.kind_of(page);
        if kind != Kind::Page {
            return;
        }
        self.items.retain(|i| i.id != page);
        self.docs.remove(page);
        self.send(crate::worker::Job::Trash {
            id: page.to_owned(),
            kind,
        });
        let _ = now;
    }

    /// Where the tabs are kept: per workspace, as page ids differ.
    fn tabs_keys(&self) -> (String, String) {
        match &self.workspace {
            Some(ws) => (format!("tabs:{ws}"), format!("tab:{ws}")),
            None => ("tabs".into(), "tab".into()),
        }
    }

    /// The tabs' pages and which one is showing, for the next launch.
    pub fn save_tabs(&mut self) {
        let pages: Vec<String> = self
            .tabs
            .list
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                if i == self.tabs.active {
                    self.current.clone()
                } else {
                    t.page.clone()
                }
            })
            .collect();
        let (key, at) = self.tabs_keys();
        let _ = self.prefs.set(&key, &pages);
        let _ = self.prefs.set(&at, &self.tabs.active);
    }

    /// The tabs the last session left, keeping the pages that still exist. False when there
    /// are none to bring back.
    pub fn restore_tabs(&mut self) -> bool {
        let (key, at) = self.tabs_keys();
        let pages: Vec<String> = self
            .prefs
            .get::<Vec<String>>(&key)
            .unwrap_or_default()
            .into_iter()
            .filter(|p| self.item(p).is_some())
            .collect();
        if pages.is_empty() {
            return false;
        }
        let active = self
            .prefs
            .get::<usize>(&at)
            .unwrap_or(0)
            .min(pages.len() - 1);
        let mut tabs = Tabs::default();
        tabs.list.clear();
        for p in &pages {
            let mut t = tabs.make();
            t.page = Some(p.clone());
            tabs.list.push(t);
        }
        tabs.active = active;
        self.tabs = tabs;
        self.current = None;
        self.back.clear();
        self.forward.clear();
        self.navigate(&pages[active], false);
        true
    }

    /// What a tab shows as its title: its page's, or "New tab".
    pub fn tab_title(&self, index: usize) -> String {
        let page = if index == self.tabs.active {
            self.current.as_deref()
        } else {
            self.tabs.list[index].page.as_deref()
        };
        let Some(page) = page else {
            return "New tab".into();
        };
        let title = self
            .docs
            .get(page)
            .map(|d| d.title.clone())
            .or_else(|| self.item(page).map(|i| i.title.clone()))
            .unwrap_or_default();
        if title.trim().is_empty() {
            "Untitled".into()
        } else {
            title
        }
    }

    pub fn tab_page(&self, index: usize) -> Option<&str> {
        if index == self.tabs.active {
            self.current.as_deref()
        } else {
            self.tabs.list[index].page.as_deref()
        }
    }
}
