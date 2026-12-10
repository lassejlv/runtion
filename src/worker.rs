//! Notion calls run here, one short-lived thread per request, so a slow page never holds up a
//! checkbox. Answers land in a queue the app drains in `poll`.

use std::sync::{Arc, Mutex};

use rune::Waker;

use crate::notion::{Block, Client, Doc, Item, Kind};

pub enum Job {
    Sync,
    Open { seq: u64, id: String, kind: Kind },
    Check { block: String, checked: bool },
    Edit { block: String, kind: &'static str, text: String },
    Append { page: String, text: String, temp: String },
}

pub enum Done {
    Synced { items: Vec<Item>, name: Option<String> },
    SyncFailed(String),
    Opened { seq: u64, doc: Doc },
    OpenFailed { seq: u64, error: String },
    Appended { page: String, temp: String, block: Block },
    WriteFailed(String),
}

pub struct Worker {
    client: Arc<Client>,
    done: Arc<Mutex<Vec<Done>>>,
    waker: Waker,
}

impl Worker {
    pub fn start(token: String, waker: Waker) -> Worker {
        Worker { client: Arc::new(Client::new(token)), done: Arc::default(), waker }
    }

    pub fn send(&self, job: Job) {
        let client = Arc::clone(&self.client);
        let done = Arc::clone(&self.done);
        let waker = Arc::clone(&self.waker);
        let spawned = std::thread::Builder::new().name("runtion-notion".into()).spawn(move || {
            let answer = match job {
                Job::Sync => match client.workspace() {
                    Ok(items) => Done::Synced { items, name: client.owner_first_name() },
                    Err(e) => Done::SyncFailed(e),
                },
                Job::Open { seq, id, kind } => match client.open(&id, kind) {
                    Ok(doc) => Done::Opened { seq, doc },
                    Err(error) => Done::OpenFailed { seq, error },
                },
                Job::Check { block, checked } => match client.set_checked(&block, checked) {
                    Ok(()) => return,
                    Err(e) => Done::WriteFailed(e),
                },
                Job::Edit { block, kind, text } => match client.set_text(&block, kind, &text) {
                    Ok(()) => return,
                    Err(e) => Done::WriteFailed(e),
                },
                Job::Append { page, text, temp } => match client.append(&page, &text) {
                    Ok(block) => Done::Appended { page, temp, block },
                    Err(e) => Done::WriteFailed(e),
                },
            };
            done.lock().expect("worker results").push(answer);
            waker();
        });
        if let Err(e) = spawned {
            self.done.lock().expect("worker results").push(Done::WriteFailed(e.to_string()));
            (self.waker)();
        }
    }

    pub fn take(&self) -> Vec<Done> {
        std::mem::take(&mut *self.done.lock().expect("worker results"))
    }
}
