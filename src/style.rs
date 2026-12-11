//! How a page reads, as Notion's page menu sets it: its font, small text, full width, and a
//! lock against edits. The API doesn't carry these, so they're kept on this computer.

use serde::{Deserialize, Serialize};

use crate::App;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Font {
    #[default]
    Default,
    Serif,
    Mono,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageLook {
    #[serde(default)]
    pub font: Font,
    #[serde(default)]
    pub small: bool,
    #[serde(default)]
    pub wide: bool,
    #[serde(default)]
    pub locked: bool,
}

/// The covers "Add cover" and "Change cover" offer: Notion's own gallery.
pub const COVERS: [&str; 12] = [
    "solid_red.png",
    "solid_yellow.png",
    "solid_blue.png",
    "solid_beige.png",
    "gradients_2.png",
    "gradients_3.png",
    "gradients_4.png",
    "gradients_5.png",
    "gradients_8.png",
    "gradients_10.jpg",
    "gradients_11.jpg",
    "webb1.jpg",
];

/// This month, as the calendar opens on when nothing is dated.
pub fn this_month() -> (i32, u32) {
    let (y, m, _) = civil(today());
    (y, m)
}

/// Today, in days since 1970-01-01 (UTC).
pub fn today() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() / 86_400) as i64
}

/// Days since 1970-01-01 as a civil date: year, month, day (Howard Hinnant's algorithm).
pub fn civil(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year as i32, month as u32, day as u32)
}

pub fn cover_url(name: &str) -> String {
    format!("https://www.notion.so/images/page-cover/{name}")
}

impl App {
    pub fn page_look(&self, id: &str) -> PageLook {
        self.page_looks
            .get(id)
            .copied()
            .unwrap_or(self.default_look)
    }

    /// The open page's look.
    pub fn current_look(&self) -> PageLook {
        self.current
            .as_deref()
            .map(|c| self.page_look(c))
            .unwrap_or_default()
    }

    /// Whether the open page is locked against edits here.
    pub fn locked(&self) -> bool {
        self.current_look().locked
    }

    /// Changes the open page's look and keeps it for next time.
    pub fn restyle(&mut self, f: impl FnOnce(&mut PageLook)) {
        self.menu = None;
        let Some(id) = self.current.clone() else {
            return;
        };
        let mut look = self.page_look(&id);
        f(&mut look);
        if look.locked {
            self.commit_edit();
            self.commit_title();
        }
        if look == self.default_look {
            self.page_looks.remove(&id);
        } else {
            self.page_looks.insert(id, look);
        }
        let _ = self.prefs.set("page_looks", &self.page_looks);
    }

    /// Sets the open page's cover to `url`, or takes it off.
    pub fn set_cover(&mut self, url: Option<String>) {
        self.menu = None;
        let Some(id) = self.current.clone() else {
            return;
        };
        let kind = self.kind_of(&id);
        if let Some(d) = self.docs.get_mut(&id) {
            d.cover.clone_from(&url);
        }
        self.want_images(&id);
        self.send(crate::worker::Job::SetCover { id, kind, url });
    }

    /// "Add cover": one from the gallery, as Notion picks one at random.
    pub fn add_cover(&mut self) {
        let pick = (self.view_runs.get() as usize) % COVERS.len();
        self.set_cover(Some(cover_url(COVERS[pick])));
    }

    /// Loads the gallery's covers, for the picker's tiles.
    pub fn want_gallery(&mut self) {
        for name in COVERS {
            let url = cover_url(name);
            if !self.images.contains_key(&url) && self.worker.is_some() {
                self.images.insert(url.clone(), Err(String::new()));
                self.send(crate::worker::Job::Image { url });
            }
        }
    }
}
