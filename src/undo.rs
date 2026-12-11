//! Undo and redo across a page's blocks, as Notion has them. Each change records the steps that
//! take it back: text put back, a block sent to Notion's trash or brought out of it (where it
//! comes back with its id, place and children), a to-do ticked or not. The steps one input
//! records (one key, one click: everything before the view runs again) undo together. Undoing
//! runs a change's steps backwards through the same paths that write to Notion, and what those
//! record is the redo.

use std::collections::HashMap;

use crate::App;
use crate::notion::{self, Block, NewBlock, Place, Text};
use crate::worker::Job;

/// One way back.
#[derive(Clone, Debug)]
pub enum Step {
    /// Put this text back in the block.
    Text { id: String, text: Text },
    /// Send the block to the trash.
    Trash { id: String },
    /// Bring the block back from the trash, into `owner` (the page when `None`) at `index`.
    Restore {
        id: String,
        owner: Option<String>,
        index: usize,
        block: Block,
    },
    /// Tick or untick the to-do.
    Check { id: String, checked: bool },
}

#[derive(Default)]
pub struct History {
    undo: Vec<Vec<Step>>,
    redo: Vec<Vec<Step>>,
    /// The steps of the change under way, and the view run they started in.
    open: Vec<Step>,
    open_run: u64,
    /// While undoing or redoing: the steps that take that back.
    replay: Option<Vec<Step>>,
    /// Ids Notion gave blocks that had a made-up one when a step recorded them.
    placed: HashMap<String, String>,
}

impl History {
    pub fn placed(&mut self, temp: &str, real: &str) {
        self.placed.insert(temp.to_owned(), real.to_owned());
    }

    fn real(&self, id: &str) -> String {
        self.placed
            .get(id)
            .cloned()
            .unwrap_or_else(|| id.to_owned())
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.open.clear();
    }

    fn close(&mut self) {
        if !self.open.is_empty() {
            self.undo.push(std::mem::take(&mut self.open));
            if self.undo.len() > 200 {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
    }
}

impl App {
    pub fn record(&mut self, step: Step) {
        let run = self.view_runs.get();
        let h = &mut self.history;
        if let Some(replay) = h.replay.as_mut() {
            replay.push(step);
            return;
        }
        if h.open_run != run {
            h.close();
            h.open_run = run;
        }
        h.open.push(step);
    }

    /// Where block `id` sits (its parent block, `None` for the page, and its index there) and
    /// the block itself: what bringing it back from the trash needs.
    pub fn restore_step(&mut self, id: &str) -> Option<Step> {
        let blocks = self.current_blocks_mut()?;
        let path = notion::block_path(blocks, id)?;
        let (list, owner) = notion::list_at(blocks, &path);
        let index = path[path.len() - 1];
        Some(Step::Restore {
            id: id.to_owned(),
            owner,
            index,
            block: list[index].clone(),
        })
    }

    pub fn undo(&mut self) {
        self.commit_edit();
        self.history.close();
        if let Some(steps) = self.history.undo.pop() {
            let back = self.replay(steps);
            self.history.redo.push(back);
        }
    }

    pub fn redo(&mut self) {
        self.commit_edit();
        self.history.close();
        if let Some(steps) = self.history.redo.pop() {
            let back = self.replay(steps);
            self.history.undo.push(back);
        }
    }

    fn replay(&mut self, steps: Vec<Step>) -> Vec<Step> {
        self.menu = None;
        self.history.replay = Some(Vec::new());
        for step in steps.into_iter().rev() {
            self.apply_step(step);
        }
        self.history.replay.take().unwrap_or_default()
    }

    fn apply_step(&mut self, step: Step) {
        match step {
            Step::Text { id, text } => {
                let id = self.history.real(&id);
                self.set_block_text(&id, text);
            }
            Step::Trash { id } => {
                let id = self.history.real(&id);
                self.delete_block(&id);
            }
            Step::Check { id, checked } => {
                let id = self.history.real(&id);
                self.set_checked(&id, checked);
            }
            Step::Restore {
                id,
                owner,
                index,
                block,
            } => self.bring_back(&id, owner, index, &block),
        }
    }

    /// Puts a deleted block back at `index` in `owner` (the page when `None`). Notion brings a
    /// block out of the trash at the end of its parent, not where it was, so a block the app can
    /// write is written again in its place, children and all; only one it can't (an image, a
    /// page) comes out of the trash, at the end.
    fn bring_back(&mut self, id: &str, owner: Option<String>, index: usize, block: &Block) {
        let Some(page) = self.current.clone() else {
            return;
        };
        let owner = owner.map(|o| self.history.real(&o));
        let parent = owner.clone().unwrap_or_else(|| page.clone());
        let at = {
            let Some(list) = self.list_of(owner.as_deref()) else {
                return;
            };
            match index.min(list.len()) {
                0 => Place::Start,
                i => Place::After(list[i - 1].id.clone()),
            }
        };
        let mut jobs = Vec::new();
        let rebuilt = self.rewrite(block, &parent, at, &page, &mut jobs);
        let real = self.history.real(id);
        let Some(list) = self.list_of(owner.as_deref()) else {
            return;
        };
        match rebuilt {
            Some(local) => {
                let made = local.id.clone();
                list.insert(index.min(list.len()), local);
                for job in jobs {
                    self.send(job);
                }
                self.record(Step::Trash { id: made });
            }
            None => {
                let mut block = block.clone();
                block.id.clone_from(&real);
                list.push(block);
                self.send(Job::RestoreBlock { id: real.clone() });
                self.record(Step::Trash { id: real });
            }
        }
    }

    /// `b` and what's inside it as new blocks, with the writes that make them in Notion;
    /// `None` when any of it can't be written.
    fn rewrite(
        &mut self,
        b: &Block,
        parent: &str,
        at: Place,
        page: &str,
        jobs: &mut Vec<Job>,
    ) -> Option<Block> {
        let new = NewBlock::like(b, b.kind.text().cloned().unwrap_or_default())?;
        let temp = self.next_temp();
        let mut local = new.local(temp.clone());
        jobs.push(Job::Append {
            page: page.to_owned(),
            parent: parent.to_owned(),
            new,
            at,
            temp: temp.clone(),
        });
        for c in &b.children {
            local
                .children
                .push(self.rewrite(c, &temp, Place::End, page, jobs)?);
        }
        self.history.placed(&b.id, &temp);
        Some(local)
    }

    fn list_of(&mut self, owner: Option<&str>) -> Option<&mut Vec<Block>> {
        let blocks = self.current_blocks_mut()?;
        match owner {
            None => Some(blocks),
            Some(o) => notion::find_block_mut(blocks, o).map(|b| &mut b.children),
        }
    }
}
