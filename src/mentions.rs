//! Notion's "@" menu: typing "@" in a block offers pages, people and dates to mention, and
//! picking one puts a mention there that moves as one piece and saves as Notion's mention.

use rune::{Key, KeyEvent, Tx};
use serde_json::{Value, json};

use crate::notion::{Atom, Icon, Kind, pretty_date};
use crate::{App, editor};

/// One row of the "@" menu.
#[derive(Clone, Debug, PartialEq)]
pub struct Mention {
    pub key: String,
    pub label: String,
    pub what: What,
    /// The mention as the API writes it, and the page it opens.
    pub json: Value,
    pub href: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Page(Icon, Kind),
    Person,
    Date,
}

impl App {
    /// The "@" being typed in the block being edited, and what follows it.
    pub fn mention_query(&self) -> Option<(usize, String)> {
        let e = self.editing.as_ref()?;
        let (a, b) = e.edit.range();
        if a != b {
            return None;
        }
        let before = e.edit.text.get(..b)?;
        let at = before.rfind('@')?;
        let query = &before[at + 1..];
        if query.chars().count() > 30
            || query.contains('\n')
            || query.starts_with(' ')
            || query.contains("  ")
        {
            return None;
        }
        if at > 0 && !before[..at].ends_with(char::is_whitespace) {
            return None;
        }
        if e.edit.pills().any(|(r, _)| r.start <= at && at < r.end) {
            return None;
        }
        if self
            .mention_closed
            .as_ref()
            .is_some_and(|(blk, p)| *blk == e.block && *p == at)
        {
            return None;
        }
        Some((at, query.to_owned()))
    }

    /// What the "@" menu offers for `query`: people, then dates, then pages, as Notion lists them.
    pub fn mentions(&self, query: &str) -> Vec<Mention> {
        let q = query.trim().to_lowercase();
        let hit = |s: &str| q.is_empty() || s.to_lowercase().contains(&q);
        let mut out = Vec::new();
        for (id, name) in self.people.iter().filter(|(_, n)| hit(n)).take(3) {
            out.push(Mention {
                key: format!("user-{id}"),
                label: format!("@{name}"),
                what: What::Person,
                json: json!({ "type": "user", "user": { "id": id } }),
                href: None,
            });
        }
        let today = crate::style::today();
        let iso = |days: i64| {
            let (y, m, d) = crate::style::civil(days);
            format!("{y:04}-{m:02}-{d:02}")
        };
        let mut dates: Vec<(String, String)> = [("Today", 0), ("Tomorrow", 1), ("Yesterday", -1)]
            .into_iter()
            .filter(|(name, _)| hit(name))
            .map(|(name, off)| (name.to_owned(), iso(today + off)))
            .collect();
        if q.len() == 10 && q.as_bytes()[4] == b'-' && q.as_bytes()[7] == b'-' {
            dates.insert(0, (pretty_date(&q), q.clone()));
        }
        for (name, day) in dates {
            out.push(Mention {
                key: format!("date-{day}"),
                label: if name.contains(',') {
                    name
                } else {
                    format!("{name}, {}", pretty_date(&day))
                },
                what: What::Date,
                json: json!({ "type": "date", "date": { "start": day } }),
                href: None,
            });
        }
        let pages = self
            .items
            .iter()
            .filter(|i| hit(&i.title) && !i.title.trim().is_empty())
            .take(if q.is_empty() { 4 } else { 6 });
        for i in pages {
            let ty = if i.kind == Kind::Database {
                "database"
            } else {
                "page"
            };
            out.push(Mention {
                key: format!("page-{}", i.id),
                label: i.title.clone(),
                what: What::Page(i.icon.clone(), i.kind),
                json: json!({ "type": ty, ty: { "id": i.id } }),
                href: Some(i.url.clone()),
            });
        }
        out
    }

    /// The "@" menu's rows and its highlighted one, while it's open.
    pub fn mention_menu(&self) -> Option<(Vec<Mention>, usize)> {
        let (_, query) = self.mention_query()?;
        let items = self.mentions(&query);
        if items.is_empty() {
            return None;
        }
        let active = if self.mention_active.0 == query {
            self.mention_active.1.min(items.len() - 1)
        } else {
            0
        };
        Some((items, active))
    }

    pub fn mention_hover(&mut self, i: usize) {
        if let Some((_, query)) = self.mention_query() {
            self.mention_active = (query, i);
        }
    }

    pub fn close_mentions(&mut self) {
        if let (Some((at, _)), Some(e)) = (self.mention_query(), self.editing.as_ref()) {
            self.mention_closed = Some((e.block.clone(), at));
        }
    }

    /// Puts mention `key` where "@" and what followed it were typed.
    pub fn apply_mention(&mut self, key: &str) {
        let Some((at, query)) = self.mention_query() else {
            return;
        };
        let Some(m) = self.mentions(&query).into_iter().find(|m| m.key == key) else {
            return;
        };
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        let end = at + 1 + query.len();
        let id = editor::pill_id(&Atom::Mention(m.json), m.href);
        e.edit.replace_with_pill(at..end, id, &m.label);
        e.edit.insert(" ");
    }

    /// Keys the "@" menu takes while it's open: Up and Down pick, Return or Tab mentions,
    /// Escape closes it and leaves the text.
    pub fn mention_key(&mut self, ev: &KeyEvent, _: &mut Tx) -> bool {
        let Some((items, active)) = self.mention_menu() else {
            return false;
        };
        let m = ev.mods;
        if m.cmd || m.ctrl || m.alt || m.logo {
            return false;
        }
        let n = items.len();
        match ev.key {
            Key::Up | Key::Down => {
                let next = if ev.key == Key::Down {
                    (active + 1) % n
                } else {
                    (active + n - 1) % n
                };
                self.mention_hover(next);
                true
            }
            Key::Enter | Key::Tab if !m.shift => {
                self.apply_mention(&items[active].key);
                true
            }
            Key::Escape => {
                self.close_mentions();
                true
            }
            _ => false,
        }
    }
}
