//! Notion calls run here, one short-lived thread per request, so a slow page never holds up a
//! checkbox. Answers land in a queue the app drains in `poll`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

mod inbox;
mod outbox;
mod writes;
use inbox::Inbox;

pub(crate) const RECONNECTED: &str = "The previous change failed. Retry with your new connection.";

use rune::Waker;

use crate::cache;
use crate::notion::{
    Block, Client, Comment, Doc, Item, Kind, NewBlock, Parent, Place, PropValue, Text,
};

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub enum Job {
    #[serde(skip)]
    Sync,
    #[serde(skip)]
    Open {
        view: Option<String>,
        seq: u64,
        id: String,
        kind: Kind,
    },
    /// The rows of a database's saved view: its data source queried with the view's filter
    /// and sorts.
    #[serde(skip)]
    QueryView {
        cursor: Option<String>,
        db: String,
        view: String,
        source: String,
        columns: Vec<crate::notion::Column>,
        filter: Option<serde_json::Value>,
        sorts: Option<serde_json::Value>,
    },
    /// Opens a page again if it changed in Notion since `edited`, quietly.
    #[serde(skip)]
    Refresh {
        view: Option<String>,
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
        #[serde(deserialize_with = "crate::notion::block_type")]
        kind: crate::notion::BlockType,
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
    /// Uploads a file to Notion and adds it as a block of `kind` (image, file, pdf, video or
    /// audio) inside `parent` at `at`.
    Upload {
        #[serde(deserialize_with = "crate::notion::block_type")]
        kind: crate::notion::BlockType,
        name: String,
        mime: String,
        page: String,
        parent: String,
        at: Place,
        temp: String,
        // File contents are kept separately so retrying another job does
        // not re-encode a large binary payload into the queue.
        #[serde(skip)]
        bytes: crate::paste::UploadBytes,
    },
    /// Brings a block back from the trash, in its place, with what's inside it.
    RestoreBlock {
        id: String,
    },
    CreatePage {
        source: Option<String>,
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
        view: Option<String>,
        db: String,
        source: String,
        props: serde_json::Value,
    },
    RemoveCover {
        id: String,
        kind: Kind,
    },
    #[serde(skip)]
    Comments {
        page: String,
    },
    /// The workspace's people, to mention.
    #[serde(skip)]
    People,
    /// A toggle's blocks, read when it opens.
    #[serde(skip)]
    Children {
        page: String,
        block: String,
    },
    /// Which of these blocks have comments, asked one by one and slowly, in the background.
    #[serde(skip)]
    ScanComments {
        blocks: Vec<String>,
    },
    /// A page's child database: read when it's inline, to draw in the page.
    #[serde(skip)]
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
    #[serde(skip)]
    Image {
        url: String,
    },
}

pub enum Done {
    Recovered {
        snapshot: Option<Box<crate::session::Recovery>>,
        floor: u64,
    },
    QueueUnavailable(String),
    Stale(Box<Done>),
    CachedSession {
        identity: Option<(String, String)>,
        drafts: crate::session::Drafts,
    },
    Waiting,
    PeekFailed {
        id: String,
        error: String,
    },
    InlineFailed {
        id: String,
    },
    Written,
    RemovalFailed {
        page: String,
        temp: String,
        block: Block,
        error: String,
    },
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
    ViewLoaded {
        db: String,
        view: String,
        source: String,
        columns: Vec<crate::notion::Column>,
        batch: crate::notion::RowBatch,
        append: bool,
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
        downloaded: bool,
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
    done: Arc<Mutex<Inbox>>,
    waker: Waker,
    writes: writes::Writer,
    store: Option<cache::Store>,
    first_sync: std::cell::Cell<bool>,
    scope: Option<String>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        // A request already in flight can finish. No retries, pagination or
        // new comment scans should contact this workspace after disconnect.
        self.client.cancel();
    }
}

impl Job {
    /// Writes run one at a time, in order, so a line added after a line still being saved lands
    /// after it, and an edit to a new block waits for the block to exist.
    pub(crate) fn is_write(&self) -> bool {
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
    fn resolve(mut self, ids: &HashMap<String, String>) -> Job {
        if ids.is_empty() {
            return self;
        }
        // Page IDs can also be embedded in rich text. Only rewrite typed
        // mention objects; user content can legitimately say "local-1".
        let text = match &mut self {
            Job::Append { new, .. } | Job::Replace { new, .. } => Some(&mut new.text),
            Job::Edit { text, .. } | Job::EditComment { text, .. } => Some(text),
            _ => None,
        };
        if let Some(text) = text {
            for run in &mut text.0 {
                if let Some(crate::notion::Atom::Mention(mention)) = &mut run.atom {
                    for kind in ["page", "database"] {
                        if let Some(serde_json::Value::String(id)) =
                            mention.get_mut(kind).and_then(|v| v.get_mut("id"))
                            && let Some(real) = ids.get(id)
                        {
                            id.clone_from(real);
                        }
                    }
                }
            }
        }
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
                source,
                parent,
                title_prop,
                title,
                temp,
            } => {
                let parent = match parent {
                    Parent::Page(p) => Parent::Page(r(p)),
                    Parent::Block(p) => Parent::Block(r(p)),
                    Parent::Database(p) => Parent::Database(r(p)),
                    other => other,
                };
                Job::CreatePage {
                    source,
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

/// What a read reports when its thread stops before answering, so nothing waits on it forever.
fn unfinished(job: &Job) -> Option<Done> {
    let error = || CRASHED.to_owned();
    Some(match job {
        Job::Sync => Done::SyncFailed(error()),
        Job::Open { seq: 0, id, .. } => Done::PeekFailed {
            id: id.clone(),
            error: error(),
        },
        Job::Open { seq, .. } => Done::OpenFailed {
            seq: *seq,
            error: error(),
        },
        Job::QueryView { db, view, .. } => Done::ViewRows {
            db: db.clone(),
            view: view.clone(),
            rows: Err(error()),
        },
        Job::Comments { page } => Done::Comments {
            page: page.clone(),
            comments: Err(error()),
        },
        Job::Children { page, block } => Done::Children {
            page: page.clone(),
            block: block.clone(),
            children: Err(error()),
        },
        Job::Inline { id } => Done::InlineFailed { id: id.clone() },
        _ => return None,
    })
}

const CRASHED: &str = "Runtion couldn’t read Notion’s answer. Try again.";

fn credential_scope(token: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("credential:{:x}", Sha256::digest(token.as_bytes()))
}

impl Worker {
    pub fn start(token: String, workspace: Option<&str>, waker: Waker) -> Worker {
        let credential = credential_scope(&token);
        let scope = workspace
            .filter(|id| !id.is_empty() && !outbox::pending(&credential))
            .map(|id| format!("workspace:{id}"))
            .unwrap_or(credential);
        Worker::with(
            Arc::new(Client::new(token.clone())),
            token.into(),
            waker,
            Some(scope),
        )
    }

    /// A worker writing to a stand-in of Notion's API at `api`.
    #[cfg(test)]
    pub fn at(api: &str, waker: Waker) -> Worker {
        Worker::with(Arc::new(Client::at(api)), "test".into(), waker, None)
    }

    #[cfg(test)]
    pub(crate) fn with_cache(api: &str, key: &str, waker: Waker) -> Worker {
        Worker::with(
            Arc::new(Client::at(api)),
            key.into(),
            waker,
            Some(credential_scope(key)),
        )
    }

    #[cfg(test)]
    pub(crate) fn at_workspace(api: &str, id: &str) -> Worker {
        Worker::with(
            Arc::new(Client::at(api)),
            "test".into(),
            Arc::new(|| {}),
            Some(format!("workspace:{id}")),
        )
    }

    fn with(client: Arc<Client>, token: Arc<str>, waker: Waker, scope: Option<String>) -> Worker {
        let done = Arc::default();
        let writes = writes::Writer::start(
            Arc::clone(&client),
            Arc::clone(&done),
            waker.clone(),
            scope.as_deref(),
        );
        let store = if scope.is_some() && !writes.unavailable() {
            cache::Store::new(Arc::clone(&token))
        } else {
            None
        };
        Worker {
            client,
            token,
            done,
            waker,
            writes,
            store,
            first_sync: std::cell::Cell::new(true),
            scope,
        }
    }

    #[cfg(test)]
    pub(crate) fn queue_path(key: &str) -> std::path::PathBuf {
        outbox::folder(&credential_scope(key)).unwrap()
    }

    pub fn fresh(&self) -> Worker {
        Worker::with(
            Arc::new(self.client.with_token(self.token.to_string())),
            self.token.clone(),
            self.waker.clone(),
            self.scope.clone(),
        )
    }

    pub fn unavailable(&self) -> bool {
        self.writes.unavailable()
    }

    pub fn set_closing(&self, closing: bool) -> bool {
        self.writes.set_closing(closing)
    }

    pub fn checkpoint(&self, snapshot: crate::session::Recovery) -> Result<(), String> {
        self.writes.checkpoint(snapshot)
    }

    pub fn discard(&self) -> Result<(), String> {
        self.writes.discard()
    }

    pub fn cache(&self) -> Option<&cache::Store> {
        self.store.as_ref()
    }

    pub fn retry(&self) -> bool {
        self.writes.retry(self.client.clone())
    }

    pub fn paused(&self) -> bool {
        self.writes.paused()
    }

    pub fn bind_verified_workspace(&mut self, workspace: &str) -> Result<(), String> {
        if let Some(old) = &self.scope
            && old.starts_with("credential:")
        {
            let scope = format!("workspace:{workspace}");
            self.writes.rebind(scope.clone())?;
            self.scope = Some(scope);
        }
        Ok(())
    }

    /// The caller verified the workspace ID. The paused writer and all of
    /// its dependent changes stay intact until the user chooses Retry.
    pub fn renew(&mut self, token: String) {
        self.writes.reconnected();
        self.done.lock().expect("worker results").invalidate_reads();
        self.client.cancel();
        self.client = Arc::new(self.client.with_token(token.clone()));
        self.token = token.into();
        if self.store.is_some() {
            self.store = cache::Store::new(self.token.clone());
        }
    }

    #[cfg(test)]
    pub fn waiting(&self) -> Option<usize> {
        self.writes.waiting()
    }

    pub fn idle(&self) -> bool {
        self.writes.idle()
    }

    pub fn send(&self, job: Job) {
        if job.is_write() {
            let mut done = self.done.lock().expect("worker results");
            done.write_started();
            if !self.writes.send(job) {
                done.push(Done::WriteFailed(
                    "The save worker stopped. Copy your changes before leaving.".into(),
                ));
                drop(done);
                (self.waker)();
            }
            return;
        }
        let client = Arc::clone(&self.client);
        let token = Arc::clone(&self.token);
        let done = Arc::clone(&self.done);
        let waker = Arc::clone(&self.waker);
        let ticket = done
            .lock()
            .expect("worker results")
            .begin(&job, !self.idle());
        let post = move |d: Done| {
            done.lock().expect("worker results").post(&ticket, d);
            waker();
        };
        let disk = self.scope.is_some();
        let first = disk && matches!(job, Job::Sync) && self.first_sync.replace(false);
        let unfinished = unfinished(&job);
        let spawned = std::thread::Builder::new()
            .name("runtion-notion".into())
            .spawn(move || {
                let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match job {
                    Job::Sync => {
                        if first {
                            post(Done::CachedSession {
                                identity: cache::load_identity(&token),
                                drafts: cache::load_drafts(&token).unwrap_or_default(),
                            });
                        }
                        if first && let Some((items, name)) = cache::load_items(&token) {
                            post(Done::Cached { items, name });
                        }
                        match client.workspace() {
                            Ok(items) => {
                                let me = client.me().ok();
                                let name = me.as_ref().and_then(|m| m.first_name.clone());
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
                        cursor,
                    } => {
                        let append = cursor.is_some();
                        let columns = if columns.is_empty() {
                            client.columns(&source)
                        } else {
                            Ok(columns)
                        };
                        let result = columns.and_then(|cols| {
                            let batch = client.query_rows(
                                &source,
                                &cols,
                                filter.as_ref(),
                                sorts.as_ref(),
                                cursor,
                            )?;
                            Ok((cols, batch))
                        });
                        match result {
                            Ok((columns, batch)) => post(Done::ViewLoaded {
                                db,
                                view,
                                source,
                                columns,
                                batch,
                                append,
                            }),
                            Err(error) => post(Done::ViewRows {
                                db,
                                view,
                                rows: Err(error),
                            }),
                        }
                    }
                    Job::Refresh {
                        id,
                        kind,
                        edited,
                        view,
                    } => {
                        let changed = client.edited_at(&id, kind).is_ok_and(|e| e != edited);
                        if changed && let Ok(doc) = client.open_view(&id, kind, view.as_deref()) {
                            post(Done::Opened { seq: 0, doc });
                        }
                    }
                    Job::Open {
                        seq,
                        id,
                        kind,
                        mut view,
                    } => {
                        if disk && let Some(doc) = cache::load_doc(&token, &id) {
                            if view.is_none()
                                && let crate::Body::Database { result_view, .. } = &doc.body
                            {
                                view.clone_from(result_view);
                            }
                            post(Done::CachedDoc { doc });
                        }
                        match client.open_view(&id, kind, view.as_deref()) {
                            Ok(doc) => {
                                post(Done::Opened { seq, doc });
                            }
                            Err(error) if seq == 0 => post(Done::PeekFailed { id, error }),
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
                    Job::Inline { id } => match client.inline_database(&id) {
                        Ok(Some(doc)) => post(Done::Inline { doc }),
                        Ok(None) => {}
                        Err(_) => post(Done::InlineFailed { id }),
                    },
                    Job::Comments { page } => post(Done::Comments {
                        comments: client.comments(&page),
                        page,
                    }),
                    Job::Image { url } => {
                        let cached = disk.then(|| cache::load_image(&token, &url)).flatten();
                        let downloaded = cached.is_none();
                        let bytes = cached.map_or_else(|| client.download(&url), Ok);
                        post(Done::Image {
                            bytes,
                            url,
                            downloaded,
                        });
                    }
                    mut write => {
                        if let Some(d) = run(&client, &mut write) {
                            post(d);
                        }
                    }
                }));
                if ran.is_err()
                    && let Some(d) = unfinished
                {
                    post(d);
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

    pub fn take_writes(&self) -> Vec<Done> {
        self.done.lock().expect("worker results").take_writes()
    }

    pub fn take(&self) -> Vec<Done> {
        self.done.lock().expect("worker results").take()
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

fn run(client: &Client, job: &mut Job) -> Option<Done> {
    let failed = |e: String| Some(Done::WriteFailed(e));
    match job.clone() {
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
            new,
            at,
            temp,
            ..
        } => match client.append_at(&parent, &new, &at) {
            Ok(block) => Some(Done::Placed { page, temp, block }),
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
            let upload = match bytes
                .wait()
                .as_ref()
                .map_err(Clone::clone)
                .and_then(|data| client.upload(&name, &mime, data))
            {
                Ok(upload) => upload,
                Err(error) => return Some(Done::UploadFailed { temp, name, error }),
            };
            // Only the append can make a visible duplicate. Release the file
            // buffer and keep the upload ID for retries of that last request.
            let new = NewBlock {
                upload: Some(upload),
                name: Some(name),
                ..NewBlock::of_kind(kind, Text::default())
            };
            *job = Job::Append {
                page,
                parent,
                new,
                at,
                temp,
            };
            None
        }
        Job::CreatePage {
            source,
            parent,
            title_prop,
            title,
            temp,
        } => Some(
            match client.create_in(&parent, source.as_deref(), &title_prop, &title) {
                Ok(item) => Done::Created { temp, item },
                Err(error) => Done::CreateFailed { temp, error },
            },
        ),
        Job::Rename {
            id,
            kind,
            title_prop,
            title,
        } => client
            .set_title(&id, kind, &title_prop, &title)
            .err()
            .and_then(failed),
        Job::Trash { id, kind } => client.trash(&id, kind).err().and_then(failed),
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
        Job::Schema {
            db,
            source,
            props,
            view,
        } => {
            let error = client.update_schema(&source, &props).err();
            let doc = if error.is_none() {
                client.open_view(&db, Kind::Database, view.as_deref()).ok()
            } else {
                None
            };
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
