//! Notion calls run here, one short-lived thread per request, so a slow page never holds up a
//! checkbox. Answers land in a queue the app drains in `poll`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, mpsc};

use rune::Waker;

use crate::cache;
use crate::notion::{
    Block, Client, Comment, Doc, Item, Kind, NewBlock, Parent, Place, PropValue, Text,
};

#[derive(Clone)]
pub enum Job {
    Sync,
    Open {
        seq: u64,
        id: String,
        kind: Kind,
    },
    /// The rows of a database's saved view: its data source queried with the view's filter
    /// and sorts.
    QueryView {
        db: String,
        view: String,
        source: String,
        columns: Vec<crate::notion::Column>,
        filter: Option<serde_json::Value>,
        sorts: Option<serde_json::Value>,
    },
    /// Opens a page again if it changed in Notion since `edited`, quietly.
    Refresh {
        id: String,
        kind: Kind,
        edited: String,
    },
    Check {
        block: String,
        checked: bool,
    },
    Edit {
        block: String,
        kind: &'static str,
        text: Text,
    },
    /// Adds `new` inside `parent` (the page or a block) at `at`.
    Append {
        page: String,
        parent: String,
        new: NewBlock,
        at: Place,
        temp: String,
    },
    /// Writes `new` inside `parent` at `at`, then deletes `old`: how a block changes type or
    /// moves, which the API can't do in place.
    Replace {
        page: String,
        parent: String,
        old: String,
        new: NewBlock,
        at: Place,
        temp: String,
    },
    Delete {
        block: String,
    },
    /// Sets a page's cover to an image at `url`, or takes it off.
    SetCover {
        id: String,
        kind: Kind,
        url: Option<String>,
    },
    /// Moves a page into another page.
    MovePage {
        id: String,
        to: String,
    },
    /// Uploads a pasted image and puts it in an image block inside `parent` at `at`.
    /// Uploads a file to Notion and adds it as a block of `kind` (image, file, pdf, video or
    /// audio) inside `parent` at `at`.
    Upload {
        kind: &'static str,
        name: String,
        mime: String,
        page: String,
        parent: String,
        at: Place,
        temp: String,
        bytes: Vec<u8>,
    },
    /// Brings a block back from the trash, in its place, with what's inside it.
    RestoreBlock {
        id: String,
    },
    CreatePage {
        parent: Parent,
        title_prop: String,
        title: String,
        temp: String,
    },
    Rename {
        id: String,
        kind: Kind,
        title_prop: String,
        title: String,
    },
    Trash {
        id: String,
        kind: Kind,
    },
    Restore {
        id: String,
        kind: Kind,
    },
    SetProp {
        page: String,
        name: String,
        kind: String,
        value: PropValue,
    },
    SetIcon {
        id: String,
        kind: Kind,
        emoji: Option<String>,
    },
    /// Changes block `block` with a block update's `body`: a code block's code or language, an
    /// equation's TeX.
    Patch {
        block: String,
        body: serde_json::Value,
    },
    /// Changes database `db`'s properties (its data source's `properties`), then reads it again.
    Schema {
        db: String,
        source: String,
        props: serde_json::Value,
    },
    RemoveCover {
        id: String,
        kind: Kind,
    },
    Comments {
        page: String,
    },
    /// The workspace's people, to mention.
    People,
    /// A toggle's blocks, read when it opens.
    Children {
        page: String,
        block: String,
    },
    /// Which of these blocks have comments, asked one by one and slowly, in the background.
    ScanComments {
        blocks: Vec<String>,
    },
    /// A page's child database: read when it's inline, to draw in the page.
    Inline {
        id: String,
    },
    EditComment {
        id: String,
        text: Text,
    },
    DeleteComment {
        id: String,
    },
    AddComment {
        page: String,
        text: String,
        temp: String,
        /// `page` is a block: the comment goes on it.
        block: bool,
    },
    Image {
        url: String,
    },
}

impl Done {
    /// A write that failed only for want of a connection (or Notion's servers), worth trying again.
    fn transient(&self) -> bool {
        use crate::notion::is_transient;
        match self {
            Done::WriteFailed(e)
            | Done::CreateFailed { error: e, .. }
            | Done::UploadFailed { error: e, .. } => is_transient(e),
            Done::Commented {
                comment: Err(e), ..
            } => is_transient(e),
            Done::Schema { error: Some(e), .. } => is_transient(e),
            _ => false,
        }
    }
}

pub enum Done {
    /// The last copy on disk, before the network answers.
    Cached {
        items: Vec<Item>,
        name: Option<String>,
    },
    CachedDoc {
        doc: Doc,
    },
    Synced {
        items: Vec<Item>,
        name: Option<String>,
        me: Option<crate::notion::Me>,
    },
    SyncFailed(String),
    Opened {
        seq: u64,
        doc: Doc,
    },
    OpenFailed {
        seq: u64,
        error: String,
    },
    Placed {
        page: String,
        temp: String,
        block: Block,
    },
    Created {
        temp: String,
        item: Item,
    },
    CreateFailed {
        temp: String,
        error: String,
    },
    Comments {
        page: String,
        comments: Result<Vec<Comment>, String>,
    },
    ViewRows {
        db: String,
        view: String,
        rows: Result<Vec<crate::notion::Row>, String>,
    },
    Commented {
        page: String,
        temp: String,
        comment: Result<Comment, String>,
    },
    Image {
        url: String,
        bytes: Result<Vec<u8>, String>,
    },
    People(Vec<(String, String)>),
    Children {
        page: String,
        block: String,
        children: Result<Vec<Block>, String>,
    },
    /// The comments on blocks that have some.
    BlockComments(Vec<(String, Vec<Comment>)>),
    /// A file didn't reach Notion; its block, made while it uploaded, goes.
    UploadFailed {
        temp: String,
        name: String,
        error: String,
    },
    /// An inline database a page holds, read to draw in it.
    Inline {
        doc: Doc,
    },
    /// A database's properties changed (or not, with the error), and the database read again.
    Schema {
        doc: Option<Doc>,
        error: Option<String>,
    },
    WriteFailed(String),
}

pub struct Worker {
    client: Arc<Client>,
    token: Arc<str>,
    done: Arc<Mutex<Vec<Done>>>,
    waker: Waker,
    writes: mpsc::Sender<Job>,
    /// Writes sent and not yet done: a page isn't reread while its changes are on the way.
    pending: Arc<std::sync::atomic::AtomicUsize>,
    /// The write at the head of the line can't reach Notion and is being tried again.
    stalled: Arc<std::sync::atomic::AtomicBool>,
}

impl Job {
    /// Writes run one at a time, in order, so a line added after a line still being saved lands
    /// after it, and an edit to a new block waits for the block to exist.
    fn is_write(&self) -> bool {
        matches!(
            self,
            Job::Check { .. }
                | Job::Edit { .. }
                | Job::Append { .. }
                | Job::Replace { .. }
                | Job::Delete { .. }
                | Job::RestoreBlock { .. }
                | Job::Upload { .. }
                | Job::MovePage { .. }
                | Job::SetCover { .. }
                | Job::CreatePage { .. }
                | Job::Rename { .. }
                | Job::Trash { .. }
                | Job::Restore { .. }
                | Job::SetProp { .. }
                | Job::SetIcon { .. }
                | Job::Schema { .. }
                | Job::Patch { .. }
                | Job::RemoveCover { .. }
                | Job::AddComment { .. }
                | Job::EditComment { .. }
                | Job::DeleteComment { .. }
        )
    }

    /// Swaps ids the app made up for the ones Notion gave back.
    fn resolve(self, ids: &HashMap<String, String>) -> Job {
        let r = |s: String| ids.get(&s).cloned().unwrap_or(s);
        let place = |p: Place| match p {
            Place::After(a) => Place::After(r(a)),
            other => other,
        };
        match self {
            Job::Check { block, checked } => Job::Check {
                block: r(block),
                checked,
            },
            Job::Patch { block, body } => Job::Patch {
                block: r(block),
                body,
            },
            Job::Edit { block, kind, text } => Job::Edit {
                block: r(block),
                kind,
                text,
            },
            Job::Append {
                page,
                parent,
                new,
                at,
                temp,
            } => Job::Append {
                page: r(page),
                parent: r(parent),
                new,
                at: place(at),
                temp,
            },
            Job::Replace {
                page,
                parent,
                old,
                new,
                at,
                temp,
            } => Job::Replace {
                page: r(page),
                parent: r(parent),
                old: r(old),
                new,
                at: place(at),
                temp,
            },
            Job::Delete { block } => Job::Delete { block: r(block) },
            Job::RestoreBlock { id } => Job::RestoreBlock { id: r(id) },
            Job::SetCover { id, kind, url } => Job::SetCover {
                id: r(id),
                kind,
                url,
            },
            Job::MovePage { id, to } => Job::MovePage {
                id: r(id),
                to: r(to),
            },
            Job::Upload {
                kind,
                name,
                mime,
                page,
                parent,
                at,
                temp,
                bytes,
            } => Job::Upload {
                kind,
                name,
                mime,
                page: r(page),
                parent: r(parent),
                at: place(at),
                temp,
                bytes,
            },
            Job::CreatePage {
                parent,
                title_prop,
                title,
                temp,
            } => {
                let parent = match parent {
                    Parent::Page(p) => Parent::Page(r(p)),
                    Parent::Database(p) => Parent::Database(r(p)),
                    other => other,
                };
                Job::CreatePage {
                    parent,
                    title_prop,
                    title,
                    temp,
                }
            }
            Job::Rename {
                id,
                kind,
                title_prop,
                title,
            } => Job::Rename {
                id: r(id),
                kind,
                title_prop,
                title,
            },
            Job::Trash { id, kind } => Job::Trash { id: r(id), kind },
            Job::Restore { id, kind } => Job::Restore { id: r(id), kind },
            Job::SetProp {
                page,
                name,
                kind,
                value,
            } => Job::SetProp {
                page: r(page),
                name,
                kind,
                value,
            },
            Job::SetIcon { id, kind, emoji } => Job::SetIcon {
                id: r(id),
                kind,
                emoji,
            },
            Job::RemoveCover { id, kind } => Job::RemoveCover { id: r(id), kind },
            Job::EditComment { id, text } => Job::EditComment { id: r(id), text },
            Job::DeleteComment { id } => Job::DeleteComment { id: r(id) },
            Job::AddComment {
                page,
                text,
                temp,
                block,
            } => Job::AddComment {
                page: r(page),
                text,
                temp,
                block,
            },
            other => other,
        }
    }
}

impl Worker {
    pub fn start(token: String, waker: Waker) -> Worker {
        Worker::with(Client::new(token.clone()), token, waker)
    }

    /// A worker writing to a stand-in of Notion's API at `api`.
    #[cfg(test)]
    pub fn at(api: &str, waker: Waker) -> Worker {
        Worker::with(Client::at(api), "test".into(), waker)
    }

    fn with(client: Client, token: String, waker: Waker) -> Worker {
        let (writes, rx) = mpsc::channel::<Job>();
        let w = Worker {
            client: Arc::new(client),
            token: token.into(),
            done: Arc::default(),
            waker,
            writes,
            pending: Arc::default(),
            stalled: Arc::default(),
        };
        let pending = Arc::clone(&w.pending);
        let stalled = Arc::clone(&w.stalled);
        let (client, token, done, waker) = (
            Arc::clone(&w.client),
            Arc::clone(&w.token),
            Arc::clone(&w.done),
            Arc::clone(&w.waker),
        );
        let _ = std::thread::Builder::new()
            .name("runtion-writes".into())
            .spawn(move || {
                let mut ids: HashMap<String, String> = HashMap::new();
                for job in rx {
                    let job = job.resolve(&ids);
                    let page_of = match &job {
                        Job::Append { page, .. } | Job::Replace { page, .. } => Some(page.clone()),
                        _ => None,
                    };
                    // A write that can't reach Notion waits and goes again, holding the line,
                    // so the changes after it land after it once Notion is back.
                    let mut wait = 2;
                    let answer = loop {
                        let answer = run(&client, &token, job.clone());
                        if !answer.as_ref().is_some_and(Done::transient) {
                            break answer;
                        }
                        if !stalled.swap(true, std::sync::atomic::Ordering::SeqCst) {
                            waker();
                        }
                        std::thread::sleep(std::time::Duration::from_secs(wait));
                        wait = (wait * 2).min(30);
                    };
                    if stalled.swap(false, std::sync::atomic::Ordering::SeqCst) {
                        waker();
                    }
                    if let Some(d) = &answer {
                        match d {
                            Done::Placed { temp, block, .. } => {
                                ids.insert(temp.clone(), block.id.clone());
                            }
                            Done::Created { temp, item } => {
                                ids.insert(temp.clone(), item.id.clone());
                            }
                            Done::Commented {
                                temp,
                                comment: Ok(c),
                                ..
                            } => {
                                ids.insert(temp.clone(), c.id.clone());
                            }
                            _ => {}
                        }
                    }
                    let _ = page_of;
                    pending.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                    if let Some(d) = answer {
                        done.lock().expect("worker results").push(d);
                        waker();
                    }
                }
            });
        w
    }

    /// How many changes are waiting for Notion to be reachable again, when the oldest can't
    /// get through.
    pub fn waiting(&self) -> Option<usize> {
        self.stalled
            .load(std::sync::atomic::Ordering::SeqCst)
            .then(|| self.pending.load(std::sync::atomic::Ordering::SeqCst))
    }

    /// Whether every write sent so far has reached Notion.
    pub fn idle(&self) -> bool {
        self.pending.load(std::sync::atomic::Ordering::SeqCst) == 0
    }

    pub fn send(&self, job: Job) {
        if job.is_write() {
            self.pending
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if self.writes.send(job).is_err() {
                self.pending
                    .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
            }
            return;
        }
        let client = Arc::clone(&self.client);
        let token = Arc::clone(&self.token);
        let done = Arc::clone(&self.done);
        let waker = Arc::clone(&self.waker);
        let post = move |d: Done| {
            done.lock().expect("worker results").push(d);
            waker();
        };
        let spawned = std::thread::Builder::new()
            .name("runtion-notion".into())
            .spawn(move || match job {
                Job::Sync => {
                    if let Some((items, name)) = cache::load_items(&token) {
                        post(Done::Cached { items, name });
                    }
                    match client.workspace() {
                        Ok(items) => {
                            let me = client.me().ok();
                            let name = me.as_ref().and_then(|m| m.first_name.clone());
                            cache::save_items(&token, &items, &name);
                            post(Done::Synced { items, name, me });
                        }
                        Err(e) => post(Done::SyncFailed(e)),
                    }
                }
                Job::QueryView {
                    db,
                    view,
                    source,
                    columns,
                    filter,
                    sorts,
                } => post(Done::ViewRows {
                    rows: client.view_rows(&source, &columns, filter.as_ref(), sorts.as_ref()),
                    db,
                    view,
                }),
                Job::Refresh { id, kind, edited } => {
                    let changed = client.edited_at(&id, kind).is_ok_and(|e| e != edited);
                    if changed && let Ok(doc) = client.open(&id, kind) {
                        cache::save_doc(&token, &doc);
                        post(Done::Opened { seq: 0, doc });
                    }
                }
                Job::Open { seq, id, kind } => {
                    if let Some(doc) = cache::load_doc(&token, &id) {
                        post(Done::CachedDoc { doc });
                    }
                    match client.open(&id, kind) {
                        Ok(doc) => {
                            cache::save_doc(&token, &doc);
                            post(Done::Opened { seq, doc });
                        }
                        Err(error) => post(Done::OpenFailed { seq, error }),
                    }
                }
                Job::ScanComments { blocks } => {
                    let mut found = Vec::new();
                    for b in blocks {
                        match client.comments(&b) {
                            Ok(list) if !list.is_empty() => found.push((b, list)),
                            Ok(_) => {}
                            Err(_) => break,
                        }
                        std::thread::sleep(std::time::Duration::from_millis(350));
                    }
                    if !found.is_empty() {
                        post(Done::BlockComments(found));
                    }
                }
                Job::Children { page, block } => post(Done::Children {
                    children: client.block_children(&block),
                    page,
                    block,
                }),
                Job::People => {
                    if let Ok(people) = client.people() {
                        post(Done::People(people));
                    }
                }
                Job::Inline { id } => {
                    if let Ok(Some(doc)) = client.inline_database(&id) {
                        post(Done::Inline { doc });
                    }
                }
                Job::Comments { page } => post(Done::Comments {
                    comments: client.comments(&page),
                    page,
                }),
                Job::Image { url } => {
                    let bytes = match cache::load_image(&token, &url) {
                        Some(b) => Ok(b),
                        None => client.download(&url).inspect(|b| {
                            cache::save_image(&token, &url, b);
                        }),
                    };
                    post(Done::Image { bytes, url });
                }
                write => {
                    if let Some(d) = run(&client, &token, write) {
                        post(d);
                    }
                }
            });
        if let Err(e) = spawned {
            self.done
                .lock()
                .expect("worker results")
                .push(Done::WriteFailed(e.to_string()));
            (self.waker)();
        }
    }

    pub fn take(&self) -> Vec<Done> {
        std::mem::take(&mut *self.done.lock().expect("worker results"))
    }
}

/// One write, and what the app should hear about it (nothing when it simply worked).
/// Notion answers "not found" for a comment the integration didn't write.
fn not_ours(e: String) -> String {
    if e.contains("404")
        || e.contains("object_not_found")
        || e.contains("Could not find")
        || e.contains("isn't shared")
    {
        "Notion only lets Runtion change comments written through it.".to_owned()
    } else {
        e
    }
}

fn run(client: &Client, token: &str, job: Job) -> Option<Done> {
    let failed = |e: String| Some(Done::WriteFailed(e));
    match job {
        Job::Check { block, checked } => client.set_checked(&block, checked).err().and_then(failed),
        Job::Edit { block, kind, text } => {
            client.set_text(&block, kind, &text).err().and_then(failed)
        }
        Job::Append {
            page,
            parent,
            new,
            at,
            temp,
        } => match client.append_at(&parent, &new, &at) {
            Ok(block) => Some(Done::Placed { page, temp, block }),
            Err(e) => failed(e),
        },
        Job::Replace {
            page,
            parent,
            old,
            new,
            at,
            temp,
        } => match client.append_at(&parent, &new, &at) {
            Ok(block) => {
                let _ = client.delete_block(&old);
                Some(Done::Placed { page, temp, block })
            }
            Err(e) => failed(e),
        },
        Job::Delete { block } => client.delete_block(&block).err().and_then(failed),
        Job::RestoreBlock { id } => client.restore_block(&id).err().and_then(failed),
        Job::MovePage { id, to } => client.move_page(&id, &to).err().and_then(failed),
        Job::SetCover { id, kind, url } => client
            .set_cover(&id, kind, url.as_deref())
            .err()
            .and_then(failed),
        Job::Upload {
            kind,
            name,
            mime,
            page,
            parent,
            at,
            temp,
            bytes,
        } => {
            let made = client.upload(&name, &mime, &bytes).and_then(|up| {
                let new = NewBlock {
                    upload: Some(up),
                    name: Some(name.clone()),
                    ..NewBlock::of_kind(kind, Text::default())
                };
                client.append_at(&parent, &new, &at)
            });
            Some(match made {
                Ok(block) => Done::Placed { page, temp, block },
                Err(error) => Done::UploadFailed { temp, name, error },
            })
        }
        Job::CreatePage {
            parent,
            title_prop,
            title,
            temp,
        } => Some(match client.create_page(&parent, &title_prop, &title) {
            Ok(item) => Done::Created { temp, item },
            Err(error) => Done::CreateFailed { temp, error },
        }),
        Job::Rename {
            id,
            kind,
            title_prop,
            title,
        } => client
            .set_title(&id, kind, &title_prop, &title)
            .err()
            .and_then(failed),
        Job::Trash { id, kind } => match client.trash(&id, kind) {
            Ok(()) => {
                cache::forget_doc(token, &id);
                None
            }
            Err(e) => failed(e),
        },
        Job::Restore { id, kind } => client.restore(&id, kind).err().and_then(failed),
        Job::SetProp {
            page,
            name,
            kind,
            value,
        } => client
            .set_prop(&page, &name, &kind, &value)
            .err()
            .and_then(failed),
        Job::SetIcon { id, kind, emoji } => client
            .set_icon(&id, kind, emoji.as_deref())
            .err()
            .and_then(failed),
        Job::RemoveCover { id, kind } => client.remove_cover(&id, kind).err().and_then(failed),
        Job::Patch { block, body } => client.patch_block(&block, &body).err().and_then(failed),
        Job::Schema { db, source, props } => {
            let error = client.update_schema(&source, &props).err();
            let doc = client.open(&db, Kind::Database).ok();
            if let Some(doc) = &doc {
                cache::save_doc(token, doc);
            }
            Some(Done::Schema { doc, error })
        }
        Job::EditComment { id, text } => client
            .update_comment(&id, &text)
            .err()
            .map(not_ours)
            .and_then(failed),
        Job::DeleteComment { id } => client
            .delete_comment(&id)
            .err()
            .map(not_ours)
            .and_then(failed),
        Job::AddComment {
            page,
            text,
            temp,
            block,
        } => Some(Done::Commented {
            comment: client.add_comment(&page, &text, block),
            page,
            temp,
        }),
        Job::Sync
        | Job::Open { .. }
        | Job::Refresh { .. }
        | Job::QueryView { .. }
        | Job::Comments { .. }
        | Job::Inline { .. }
        | Job::People
        | Job::Children { .. }
        | Job::ScanComments { .. }
        | Job::Image { .. } => None,
    }
}
