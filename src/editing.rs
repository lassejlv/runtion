//! Writing on a page as in Notion: every text block is a field, and Return, Backspace, Delete,
//! the arrows and Tab move text and the caret from block to block.

use rune::{Drag, Icon, Key, KeyEvent, Mark, Phase, TextEdit, Tx};

use crate::notion::{self, Block, BlockKind, Body, NewBlock, Place, Text, Tint};
use crate::undo::Step;
use crate::worker::Job;
use crate::{App, Editing, editor, icons};

/// A row of the "/" menu: the block it makes (as the API names it), its name, other words
/// that find it, and its icon.
pub struct SlashItem {
    pub kind: &'static str,
    pub label: &'static str,
    words: &'static str,
    pub icon: &'static Icon,
}

pub static SLASH: [SlashItem; 18] = [
    SlashItem {
        kind: "paragraph",
        label: "Text",
        words: "plain paragraph",
        icon: &icons::TYPE,
    },
    SlashItem {
        kind: "heading_1",
        label: "Heading 1",
        words: "h1 title big",
        icon: &icons::HEADING_1,
    },
    SlashItem {
        kind: "heading_2",
        label: "Heading 2",
        words: "h2 subtitle medium",
        icon: &icons::HEADING_2,
    },
    SlashItem {
        kind: "heading_3",
        label: "Heading 3",
        words: "h3 small",
        icon: &icons::HEADING_3,
    },
    SlashItem {
        kind: "bulleted_list_item",
        label: "Bulleted list",
        words: "bullet ul unordered",
        icon: &icons::LIST,
    },
    SlashItem {
        kind: "numbered_list_item",
        label: "Numbered list",
        words: "number ol ordered",
        icon: &icons::LIST_ORDERED,
    },
    SlashItem {
        kind: "to_do",
        label: "To-do list",
        words: "todo task check checkbox",
        icon: &icons::CHECK_SQUARE,
    },
    SlashItem {
        kind: "toggle",
        label: "Toggle list",
        words: "collapse fold details",
        icon: &icons::CARET_RIGHT,
    },
    SlashItem {
        kind: "quote",
        label: "Quote",
        words: "blockquote citation",
        icon: &icons::QUOTE,
    },
    SlashItem {
        kind: "callout",
        label: "Callout",
        words: "info note box",
        icon: &icons::INFO_SQUARE,
    },
    SlashItem {
        kind: "image",
        label: "Image",
        words: "picture photo upload",
        icon: &icons::IMAGE,
    },
    SlashItem {
        kind: "file",
        label: "File",
        words: "upload attachment pdf video audio",
        icon: &icons::PAPERCLIP,
    },
    SlashItem {
        kind: "code",
        label: "Code",
        words: "snippet program fence",
        icon: &icons::CODE,
    },
    SlashItem {
        kind: "equation",
        label: "Block equation",
        words: "math tex latex formula",
        icon: &icons::SIGMA,
    },
    SlashItem {
        kind: "mermaid",
        label: "Mermaid diagram",
        words: "chart flowchart sequence graph",
        icon: &icons::FLOWCHART,
    },
    SlashItem {
        kind: "divider",
        label: "Divider",
        words: "line separator rule hr",
        icon: &icons::SEPARATOR_HORIZONTAL,
    },
    SlashItem {
        kind: "page",
        label: "Page",
        words: "subpage new",
        icon: &icons::FILE_TEXT,
    },
    SlashItem {
        kind: "table_of_contents",
        label: "Table of contents",
        words: "toc outline headings",
        icon: &icons::ALIGN_LEFT,
    },
];

/// The "/" menu rows that every word of `query` starts a word of.
pub fn slash_matches(query: &str) -> Vec<&'static SlashItem> {
    let q = query.to_lowercase();
    SLASH
        .iter()
        .filter(|item| {
            let hay = format!("{} {} {}", item.label, item.words, item.kind).to_lowercase();
            q.split_whitespace().all(|w| {
                hay.split(|c: char| c.is_whitespace() || c == '_' || c == '-')
                    .any(|h| h.starts_with(w))
            })
        })
        .collect()
}

/// Where the caret lands in a block that opens for editing.
#[derive(Clone, Copy, Debug)]
pub enum Caret {
    Start,
    End,
    At(usize),
}

/// Marks a block's element, so a point under the pointer finds its block.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockRef(pub String);

/// A block being dragged by its handle, and where it would land: before or after a block.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockDrag {
    pub id: String,
    pub over: Option<(String, bool)>,
    pub moved: bool,
}

/// Whether `ev` is undo (`Some(false)`) or redo (`Some(true)`): Ctrl/Cmd Z, with Shift to redo,
/// and Ctrl Y off macOS.
pub fn undo_key(ev: &KeyEvent) -> Option<bool> {
    let m = ev.mods;
    let Key::Command(c) = ev.key else {
        return None;
    };
    if !m.cmd || m.alt {
        return None;
    }
    match c.to_ascii_lowercase() {
        'z' => Some(m.shift),
        'y' if !cfg!(target_os = "macos") && !m.shift => Some(true),
        _ => None,
    }
}

/// Whether the editor can hold all of `b`'s text, so its field takes typing.
pub fn editable(b: &Block) -> bool {
    b.kind.api_name().is_some() && b.kind.text().is_some_and(Text::is_editable)
}

impl App {
    fn current_blocks(&self) -> Option<&[Block]> {
        match &self.current_doc()?.body {
            Body::Page { blocks, .. } => Some(blocks),
            Body::Database { .. } => None,
        }
    }

    pub fn block(&self, id: &str) -> Option<&Block> {
        notion::find_block(self.current_blocks()?, id)
    }

    fn editing_id(&self) -> Option<String> {
        self.editing.as_ref().map(|e| e.block.clone())
    }

    /// The open page's blocks as they read, top to bottom, leaving out what closed toggles hide.
    fn reading_order(&self) -> Vec<&Block> {
        fn walk<'a>(s: &App, blocks: &'a [Block], out: &mut Vec<&'a Block>) {
            for b in blocks {
                out.push(b);
                let folds = matches!(
                    b.kind,
                    BlockKind::Toggle(_) | BlockKind::Heading { toggle: true, .. }
                );
                if !folds || s.open_toggles.contains(&b.id) {
                    walk(s, &b.children, out);
                }
            }
        }
        let mut out = Vec::new();
        if let Some(blocks) = self.current_blocks() {
            walk(self, blocks, &mut out);
        }
        out
    }

    /// The editor behind block `id`'s field. A field that isn't the one being edited gets a
    /// stand-in, so a press can put its caret there before the field's focus opens the block.
    pub fn field(&mut self, id: &str) -> Option<&mut TextEdit> {
        if self.editing.as_ref().is_some_and(|e| e.block == id) {
            return self.editing.as_mut().map(|e| &mut e.edit);
        }
        if self.standin.as_ref().is_none_or(|(b, _)| b != id) {
            let text = self.block(id).filter(|b| editable(b))?.kind.text()?.clone();
            self.standin = Some((id.to_owned(), editor::to_edit(&text, self.dark.get())));
        }
        self.standin.as_mut().map(|(_, e)| e)
    }

    /// A field took or lost focus: open its block for editing, or save it. Typing a link for
    /// the selection takes the focus without leaving the block.
    pub fn field_focus(&mut self, id: &str, focused: bool) {
        let mine = self.editing.as_ref().is_some_and(|e| e.block == id);
        if !focused {
            if mine && self.link_draft.is_none() {
                self.commit_edit();
            }
            return;
        }
        if mine {
            return;
        }
        let pressed = match self.standin.take() {
            Some((b, e)) if b == id => Some(e),
            _ => None,
        };
        let caret = pressed.as_ref().map(|e| (e.anchor, e.focus));
        if self.open_editor(id, Caret::End)
            && let (Some((anchor, focus)), Some(e)) = (caret, self.editing.as_mut())
        {
            e.edit.set_selection(anchor, focus);
        }
    }

    /// Starts editing a block's text with the caret at `caret`, saving any other block first.
    /// False when the editor can't hold the block's text.
    pub fn open_editor(&mut self, block: &str, caret: Caret) -> bool {
        if self.editing.as_ref().is_some_and(|e| e.block == block) {
            return true;
        }
        if self.locked() {
            return false;
        }
        self.commit_edit();
        self.commit_title();
        self.menu = None;
        let Some(text) = self
            .block(block)
            .filter(|b| editable(b))
            .and_then(|b| b.kind.text().cloned())
        else {
            return false;
        };
        let mut edit = editor::to_edit(&text, self.dark.get());
        match caret {
            Caret::Start => edit.set_caret(0),
            Caret::End => edit.set_caret(edit.text.len()),
            Caret::At(i) => edit.set_caret(i),
        }
        edit.focused = true;
        self.editing = Some(Editing {
            block: block.to_owned(),
            before: editor::from_edit(&edit),
            edit,
        });
        true
    }

    /// Writes the block being edited back into the page and to Notion, if it changed.
    pub fn commit_edit(&mut self) {
        let Some(Editing {
            block,
            edit,
            before,
        }) = self.editing.take()
        else {
            return;
        };
        let text = editor::from_edit(&edit);
        if text != before {
            self.set_block_text(&block, text);
        }
    }

    /// Escape: saves the block and leaves it, as Notion selects it.
    pub fn leave_edit(&mut self, tx: &mut Tx) {
        self.commit_edit();
        tx.blur();
    }

    /// Puts `text` in block `id`, here and in Notion.
    pub fn set_block_text(&mut self, id: &str, text: Text) {
        let Some(b) = self
            .current_blocks_mut()
            .and_then(|bs| notion::find_block_mut(bs, id))
        else {
            return;
        };
        let Some(kind) = b.kind.api_name() else {
            return;
        };
        if b.kind.text() == Some(&text) {
            return;
        }
        let Some(t) = b.kind.text_mut() else {
            return;
        };
        let old = std::mem::replace(t, text.clone());
        self.send(Job::Edit {
            block: id.to_owned(),
            kind,
            text,
        });
        self.record(Step::Text {
            id: id.to_owned(),
            text: old,
        });
    }

    /// The "/" being typed in the block being edited, as Notion's menu reads it: where the
    /// "/" is (at the start or after a space) and the words typed after it.
    pub fn slash_query(&self) -> Option<(usize, String)> {
        let e = self.editing.as_ref()?;
        let (a, b) = e.edit.range();
        if a != b {
            return None;
        }
        let before = e.edit.text.get(..b)?;
        let at = before.rfind('/')?;
        let query = &before[at + 1..];
        if query.len() > 24 || query.contains('\n') || query.starts_with(' ') {
            return None;
        }
        if at > 0 && !before[..at].ends_with(char::is_whitespace) {
            return None;
        }
        if self
            .slash_closed
            .as_ref()
            .is_some_and(|(blk, p)| *blk == e.block && *p == at)
        {
            return None;
        }
        Some((at, query.to_owned()))
    }

    /// The "/" menu's rows and its highlighted one, while it's open.
    pub fn slash_menu(&self) -> Option<(Vec<&'static SlashItem>, usize)> {
        let (_, query) = self.slash_query()?;
        let items = slash_matches(&query);
        if items.is_empty() {
            return None;
        }
        let active = if self.slash_active.0 == query {
            self.slash_active.1.min(items.len() - 1)
        } else {
            0
        };
        Some((items, active))
    }

    pub fn slash_hover(&mut self, i: usize) {
        if let Some((_, query)) = self.slash_query() {
            self.slash_active = (query, i);
        }
    }

    pub fn close_slash(&mut self) {
        if let (Some((at, _)), Some(id)) = (self.slash_query(), self.editing_id()) {
            self.slash_closed = Some((id, at));
        }
    }

    /// Keys the "/" menu takes while it's open: Up and Down pick, Return or Tab makes the
    /// block, Escape closes it and leaves the text.
    fn slash_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        let Some((items, active)) = self.slash_menu() else {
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
                self.slash_hover(next);
                true
            }
            Key::Enter | Key::Tab if !m.shift => {
                self.apply_slash(items[active].kind, tx);
                true
            }
            Key::Escape => {
                self.close_slash();
                true
            }
            _ => false,
        }
    }

    /// Makes the block picked in the "/" menu. The "/" and what was typed after it go. In an
    /// empty line the line itself becomes the new block; otherwise the new one goes below.
    pub fn apply_slash(&mut self, kind: &'static str, tx: &mut Tx) {
        let Some((at, _)) = self.slash_query() else {
            return;
        };
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        let end = e.edit.focus;
        e.edit.set_selection(at, end);
        e.edit.insert("");
        let id = e.block.clone();
        let empty = editor::from_edit(&e.edit).is_empty();
        let current = self.block(&id).and_then(|b| b.kind.api_name());
        match kind {
            "page" => {
                self.commit_edit();
                if empty {
                    self.delete_block(&id);
                }
                self.new_page(tx);
            }
            "divider" | "table_of_contents" => {
                self.commit_edit();
                let Some(made) = self.insert_after(&id, NewBlock::of_kind(kind, Text::default()))
                else {
                    return;
                };
                let line = self.insert_after(&made, NewBlock::paragraph(""));
                if empty {
                    self.delete_block(&id);
                }
                if let Some(line) = line {
                    self.open_editor(&line, Caret::Start);
                }
            }
            "image" | "file" => {
                self.commit_edit();
                let options = if kind == "image" {
                    rune::FileDialogOptions::new().filter(
                        "Images",
                        &[
                            "png", "jpg", "jpeg", "gif", "webp", "svg", "heic", "tif", "tiff",
                        ],
                    )
                } else {
                    rune::FileDialogOptions::new()
                };
                tx.open_files(options, move |s: &mut App, picked, tx: &mut Tx| {
                    let Ok(Some(paths)) = picked else {
                        return;
                    };
                    s.upload_files(&paths, Some(&id), tx.clock());
                    if empty {
                        s.delete_block(&id);
                    }
                });
            }
            "code" | "equation" | "mermaid" => {
                self.commit_edit();
                let new = match kind {
                    "mermaid" => NewBlock {
                        language: Some("mermaid".into()),
                        ..NewBlock::of_kind("code", Text::default())
                    },
                    "code" => NewBlock {
                        language: Some("plain text".into()),
                        ..NewBlock::of_kind("code", Text::default())
                    },
                    _ => NewBlock::of_kind("equation", Text::default()),
                };
                let Some(made) = self.insert_after(&id, new) else {
                    return;
                };
                if empty {
                    self.delete_block(&id);
                }
                self.open_code(&made, tx);
            }
            _ if empty => {
                if current != Some(kind) {
                    self.turn_into(&id, kind, tx.clock());
                }
            }
            _ => {
                self.commit_edit();
                if let Some(made) = self.insert_after(&id, NewBlock::of_kind(kind, Text::default()))
                {
                    self.open_editor(&made, Caret::Start);
                }
            }
        }
    }

    /// Puts `new` right after block `id`, beside it in the same parent, here and in Notion,
    /// and returns the id it has until Notion answers.
    pub fn insert_after(&mut self, id: &str, new: NewBlock) -> Option<String> {
        self.insert_beside(id, false, new)
    }

    /// Puts `new` just before (or after) block `id`, in the same parent, here and in Notion,
    /// and returns the id it has until Notion answers.
    pub fn insert_beside(&mut self, id: &str, before: bool, new: NewBlock) -> Option<String> {
        let page = self.current.clone()?;
        let temp = self.next_temp();
        let blocks = self.current_blocks_mut()?;
        let path = notion::block_path(blocks, id)?;
        let (list, owner) = notion::list_at(blocks, &path);
        let i = path[path.len() - 1];
        let at = match (before, i) {
            (false, _) => Place::After(id.to_owned()),
            (true, 0) => Place::Start,
            (true, i) => Place::After(list[i - 1].id.clone()),
        };
        list.insert(if before { i } else { i + 1 }, new.local(temp.clone()));
        self.send(Job::Append {
            parent: owner.unwrap_or_else(|| page.clone()),
            page,
            new,
            at,
            temp: temp.clone(),
        });
        self.record(Step::Trash { id: temp.clone() });
        Some(temp)
    }

    /// The selection in the block being edited, when there is one.
    pub fn selecting(&self) -> bool {
        self.editing.as_ref().is_some_and(|e| {
            let (a, b) = e.edit.range();
            a != b
        })
    }

    /// Whether the selection carries `mark` all through.
    pub fn has_format(&self, mark: &Mark) -> bool {
        self.editing.as_ref().is_some_and(|e| e.edit.has_mark(mark))
    }

    /// The Notion colour of the selection's text, if it has one.
    pub fn selection_tint(&self) -> Option<Tint> {
        let hex = self.editing.as_ref()?.edit.active_color()?;
        editor::tint_of(hex)
    }

    pub fn toggle_format(&mut self, mark: Mark) {
        if let Some(e) = self.editing.as_mut() {
            e.edit.toggle_mark(mark);
        }
    }

    pub fn set_tint(&mut self, tint: Option<Tint>) {
        let dark = self.dark.get();
        if let Some(e) = self.editing.as_mut() {
            let hex = tint.map(|t| editor::tint_hex(t, dark));
            e.edit.set_color(hex.as_deref());
        }
        self.colors_open = false;
    }

    /// Opens the link box for the selection, holding the link it has.
    pub fn open_link(&mut self) {
        if !self.selecting() {
            return;
        }
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        let mut draft = TextEdit::new(e.edit.active_link().unwrap_or_default());
        draft.set_caret(draft.text.len());
        draft.focused = true;
        e.edit.focused = false;
        self.link_draft = Some(draft);
        self.colors_open = false;
    }

    /// Links the selection to what was typed (an empty box takes the link off), then goes back
    /// to the text.
    pub fn apply_link(&mut self) {
        let Some(draft) = self.link_draft.take() else {
            return;
        };
        let url = draft.text.trim();
        let url = if url.is_empty() || url.contains("://") || url.starts_with('/') {
            url.to_owned()
        } else {
            format!("https://{url}")
        };
        if let Some(e) = self.editing.as_mut() {
            e.edit
                .set_link(Some(url.as_str()).filter(|u| !u.is_empty()));
            e.edit.focused = true;
        }
    }

    pub fn close_link(&mut self) {
        if self.link_draft.take().is_some()
            && let Some(e) = self.editing.as_mut()
        {
            e.edit.focused = true;
        }
    }

    /// The link box lost focus to something other than the text: the edit ends there.
    pub fn link_blur(&mut self) {
        if self.link_draft.take().is_some() {
            self.commit_edit();
        }
    }

    /// Undo and redo in a block: its own typing first, then the page's changes, staying in the
    /// block when it's still there.
    fn history_key(&mut self, ev: &KeyEvent) -> bool {
        let Some(redo) = undo_key(ev) else {
            return false;
        };
        let Some(e) = self.editing.as_ref() else {
            return false;
        };
        let (undos, redos) = e.edit.history_len();
        if (redo && redos > 0) || (!redo && undos > 0) {
            return false;
        }
        let id = e.block.clone();
        if redo {
            self.redo();
        } else {
            self.undo();
        }
        self.open_editor(&id, Caret::End);
        true
    }

    /// Notion's formatting keys the editor doesn't have: strikethrough, inline code and link.
    fn format_key(&mut self, ev: &KeyEvent) -> bool {
        let m = ev.mods;
        if !m.cmd || m.alt {
            return false;
        }
        let Key::Command(c) = ev.key else {
            return false;
        };
        match (c.to_ascii_lowercase(), m.shift) {
            ('s', true) => self.toggle_format(Mark::Strike),
            ('e', false) => self.toggle_format(Mark::Code),
            ('k', false) if self.selecting() => self.open_link(),
            _ => return false,
        }
        true
    }

    /// Keys the field gets before its editor: the ones that cross from block to block.
    pub fn field_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        if self.slash_key(ev, tx)
            || self.mention_key(ev, tx)
            || self.format_key(ev)
            || self.history_key(ev)
        {
            return true;
        }
        let Some(e) = &self.editing else {
            return false;
        };
        let m = ev.mods;
        let plain = !m.cmd && !m.ctrl && !m.alt && !m.logo && !m.shift;
        let (a, b) = e.edit.range();
        let collapsed = a == b;
        let (at, len) = (e.edit.focus, e.edit.text.len());
        match ev.key {
            Key::Enter if m.cmd && !m.shift && !m.alt => {
                self.toggle_editing_todo();
                true
            }
            Key::Escape if plain => {
                self.leave_edit(tx);
                true
            }
            Key::Backspace if plain && collapsed && at == 0 => self.backspace_at_start(tx),
            Key::Delete if plain && collapsed && at == len => self.delete_at_end(),
            Key::Up if plain && collapsed && self.caret_on_edge(false) => self.step(false, tx),
            Key::Down if plain && collapsed && self.caret_on_edge(true) => self.step(true, tx),
            Key::Left if plain && collapsed && at == 0 => self.step(false, tx),
            Key::Right if plain && collapsed && at == len => self.step(true, tx),
            Key::Tab if !m.cmd && !m.ctrl && !m.alt => {
                if m.shift {
                    self.outdent();
                } else {
                    self.indent();
                }
                true
            }
            _ => false,
        }
    }

    /// Whether the caret sits on the field's first line (or last, for `down`), as last drawn.
    fn caret_on_edge(&self, down: bool) -> bool {
        let Some(e) = &self.editing else {
            return false;
        };
        let [_, fy, _, fh] = self.field_rect.get();
        match self.caret.get() {
            Some([_, y, _, h]) if fh > 0.0 => {
                if down {
                    y + h > fy + fh - h * 0.5
                } else {
                    y < fy + h * 0.5
                }
            }
            _ => e.edit.focus == if down { e.edit.text.len() } else { 0 },
        }
    }

    /// Moves the caret into the next text block down (at its start) or up (at its end). Past
    /// the last one, down goes to the page's new line.
    fn step(&mut self, down: bool, tx: &mut Tx) -> bool {
        let Some(cur) = self.editing_id() else {
            return false;
        };
        let order: Vec<String> = self
            .reading_order()
            .into_iter()
            .filter(|b| editable(b))
            .map(|b| b.id.clone())
            .collect();
        let Some(i) = order.iter().position(|id| *id == cur) else {
            return false;
        };
        let next = if down {
            order.get(i + 1)
        } else {
            i.checked_sub(1).and_then(|j| order.get(j))
        };
        match next.cloned() {
            Some(id) => self.open_editor(&id, if down { Caret::Start } else { Caret::End }),
            None if down && self.draft_after.is_none() => {
                self.commit_edit();
                self.draft.focused = true;
                tx.focus("draft", false);
                true
            }
            None => false,
        }
    }

    /// Up, Left or Backspace at the start of the page's new line goes back into the text above.
    pub fn draft_key(&mut self, ev: &KeyEvent) -> bool {
        let m = ev.mods;
        if m.cmd || m.ctrl || m.alt || m.logo || m.shift || self.draft.focus != 0 {
            return false;
        }
        let back = match ev.key {
            Key::Up | Key::Left => true,
            Key::Backspace => self.draft.text.is_empty(),
            _ => false,
        };
        if !back {
            return false;
        }
        let target = match &self.draft_after {
            Some(id) => Some(id.clone()),
            None => self
                .reading_order()
                .into_iter()
                .rev()
                .find(|b| editable(b))
                .map(|b| b.id.clone()),
        };
        let Some(id) = target else { return false };
        if self.draft.text.trim().is_empty() {
            self.draft_after = None;
        }
        self.draft.focused = false;
        self.open_editor(&id, Caret::End)
    }

    fn toggle_editing_todo(&mut self) {
        let Some(id) = self.editing_id() else { return };
        if let Some(BlockKind::Todo { checked, .. }) = self.block(&id).map(|b| &b.kind) {
            let checked = !*checked;
            self.set_checked(&id, checked);
        }
    }

    /// Return: the text after the caret goes into a new block below, which takes the caret.
    /// Lists and to-dos continue as lists and to-dos; an empty one turns into text. Return at
    /// the start of a line opens an empty line above it instead.
    pub fn split_block(&mut self, tx: &mut Tx) {
        let Some(mut e) = self.editing.take() else {
            return;
        };
        e.edit.insert("");
        let (at, len) = (e.edit.focus, e.edit.text.len());
        let head = editor::from_range(&e.edit, 0..at);
        let tail = editor::from_range(&e.edit, at..len);
        let id = e.block.clone();
        let Some(b) = self.block(&id).cloned() else {
            return;
        };
        let plainish = matches!(b.kind, BlockKind::Paragraph(_) | BlockKind::Heading { .. });
        if head.is_empty() && tail.is_empty() && !plainish {
            self.editing = Some(e);
            self.turn_into(&id, "paragraph", tx.clock());
            return;
        }
        let next_kind = match b.kind {
            BlockKind::Bulleted(_) => "bulleted_list_item",
            BlockKind::Numbered(_) => "numbered_list_item",
            BlockKind::Todo { .. } => "to_do",
            BlockKind::Toggle(_) => "toggle",
            _ => "paragraph",
        };
        if at == 0 && !tail.is_empty() {
            let kind = if plainish { "paragraph" } else { next_kind };
            self.editing = Some(e);
            self.insert_beside(&id, true, NewBlock::of_kind(kind, Text::default()));
            return;
        }
        let new = if at == 0 {
            NewBlock::like(&b, tail)
        } else {
            Some(NewBlock::of_kind(next_kind, tail))
        };
        let Some(new) = new else {
            self.editing = Some(e);
            return;
        };
        if head != e.before {
            self.set_block_text(&id, head);
        }
        if let Some(made) = self.insert_after(&id, new) {
            self.open_editor(&made, Caret::Start);
        }
    }

    /// Backspace at a block's start: a list item, to-do, heading, quote, toggle or callout turns
    /// into text first; text joins the block above, and an empty line under something that
    /// holds no text (a divider, an image) goes.
    fn backspace_at_start(&mut self, tx: &mut Tx) -> bool {
        let Some(id) = self.editing_id() else {
            return false;
        };
        let Some(b) = self.block(&id) else {
            return false;
        };
        if !matches!(b.kind, BlockKind::Paragraph(_)) {
            self.turn_into(&id, "paragraph", tx.clock());
            return true;
        }
        if !b.children.is_empty() {
            return true;
        }
        let order = self.reading_order();
        let Some(i) = order.iter().position(|b| b.id == id) else {
            return false;
        };
        let Some(above) = i.checked_sub(1).map(|j| order[j]) else {
            return false;
        };
        let above_id = above.id.clone();
        let joins = editable(above);
        let Some(e) = self.editing.take() else {
            return false;
        };
        let text = editor::from_edit(&e.edit);
        if !joins {
            if text.is_empty() {
                self.delete_block(&id);
            } else {
                self.editing = Some(e);
            }
            return true;
        }
        self.delete_block(&id);
        self.join_into(&above_id, text);
        true
    }

    /// Delete at a block's end pulls the text block below up into it.
    fn delete_at_end(&mut self) -> bool {
        let Some(id) = self.editing_id() else {
            return false;
        };
        let order = self.reading_order();
        let Some(i) = order.iter().position(|b| b.id == id) else {
            return false;
        };
        let Some(below) = order.get(i + 1) else {
            return false;
        };
        if !editable(below) || !below.children.is_empty() {
            return true;
        }
        let below_id = below.id.clone();
        let text = below.kind.text().cloned().unwrap_or_default();
        let Some(e) = self.editing.take() else {
            return false;
        };
        let at = e.edit.focus;
        let mut joined = editor::from_edit(&e.edit);
        for r in text.0 {
            joined.push(r);
        }
        self.delete_block(&below_id);
        self.set_block_text(&id, joined);
        self.open_editor(&id, Caret::At(at));
        true
    }

    /// Adds `text` to the end of block `id` and edits it with the caret where they meet.
    fn join_into(&mut self, id: &str, text: Text) {
        let Some(mut joined) = self.block(id).and_then(|b| b.kind.text()).cloned() else {
            return;
        };
        let at = editor::to_edit(&joined, self.dark.get()).text.len();
        for r in text.0 {
            joined.push(r);
        }
        self.set_block_text(id, joined);
        self.open_editor(id, Caret::At(at));
    }

    /// Tab: the block moves inside the one above it, as its last child.
    fn indent(&mut self) {
        let (Some(page), Some(id)) = (self.current.clone(), self.editing_id()) else {
            return;
        };
        let Some(blocks) = self.current_blocks() else {
            return;
        };
        let Some(path) = notion::block_path(blocks, &id) else {
            return;
        };
        let i = path[path.len() - 1];
        if i == 0 {
            return;
        }
        let mut up = path.clone();
        up[path.len() - 1] = i - 1;
        let Some(above) = block_at(blocks, &up) else {
            return;
        };
        if !above.takes_children() {
            return;
        }
        let above_id = above.id.clone();
        let folds = matches!(
            above.kind,
            BlockKind::Toggle(_) | BlockKind::Heading { toggle: true, .. }
        );
        if folds {
            self.open_toggles.insert(above_id.clone());
        }
        self.move_editing(&page, &path, Some(above_id), None);
    }

    /// Shift+Tab: a nested block moves out of its parent, to just below it.
    fn outdent(&mut self) {
        let (Some(page), Some(id)) = (self.current.clone(), self.editing_id()) else {
            return;
        };
        let Some(blocks) = self.current_blocks() else {
            return;
        };
        let Some(path) = notion::block_path(blocks, &id) else {
            return;
        };
        if path.len() < 2 {
            return;
        }
        let up = &path[..path.len() - 1];
        let Some(parent) = block_at(blocks, up) else {
            return;
        };
        if parent.kind.text().is_none() {
            return;
        }
        let parent_id = parent.id.clone();
        let grand =
            (up.len() > 1).then(|| block_at(blocks, &up[..up.len() - 1]).map(|g| g.id.clone()));
        let into = match grand {
            Some(Some(g)) => Some(g),
            Some(None) => return,
            None => None,
        };
        self.move_editing(&page, &path, into, Some(parent_id));
    }

    /// Writes the block being edited (at `path`) again inside `into` (the page when `None`),
    /// after `after` or at the end, and deletes the old one: the API can't move a block.
    fn move_editing(
        &mut self,
        page: &str,
        path: &[usize],
        into: Option<String>,
        after: Option<String>,
    ) {
        let Some(e) = self.editing.as_ref() else {
            return;
        };
        let at = e.edit.focus;
        let text = editor::from_edit(&e.edit);
        let id = e.block.clone();
        let Some(b) = self.block(&id) else { return };
        if !b.children.is_empty() {
            return;
        }
        let Some(new) = NewBlock::like(b, text) else {
            return;
        };
        let temp = self.next_temp();
        self.editing = None;
        let back = self.restore_step(&id);
        let Some(blocks) = self.current_blocks_mut() else {
            return;
        };
        let (list, _) = notion::list_at(blocks, path);
        list.remove(path[path.len() - 1]);
        let local = new.local(temp.clone());
        match (&into, &after) {
            (Some(p), None) => {
                if let Some(p) = notion::find_block_mut(blocks, p) {
                    p.children.push(local);
                }
            }
            (_, Some(a)) => {
                if let Some(apath) = notion::block_path(blocks, a) {
                    let (list, _) = notion::list_at(blocks, &apath);
                    list.insert(apath[apath.len() - 1] + 1, local);
                }
            }
            (None, None) => blocks.push(local),
        }
        self.send(Job::Replace {
            page: page.to_owned(),
            parent: into.unwrap_or_else(|| page.to_owned()),
            old: id,
            new,
            at: after.map_or(Place::End, Place::After),
            temp: temp.clone(),
        });
        self.record_replace(back, &temp);
        self.open_editor(&temp, Caret::At(at));
    }

    /// The "+" beside a block: an empty line below it, with the "/" menu open.
    pub fn add_below(&mut self, id: &str) {
        self.menu = None;
        self.commit_edit();
        let Some(made) = self.insert_after(id, NewBlock::paragraph("")) else {
            return;
        };
        if self.open_editor(&made, Caret::Start)
            && let Some(e) = self.editing.as_mut()
        {
            e.edit.insert("/");
        }
    }

    /// "Duplicate" in the block menu: a copy right below.
    pub fn duplicate_block(&mut self, id: &str) {
        self.menu = None;
        self.commit_edit();
        let Some(b) = self.block(id) else { return };
        let text = b.kind.text().cloned().unwrap_or_default();
        if let Some(copy) = NewBlock::like(b, text) {
            self.insert_after(id, copy);
        }
    }

    /// The handle's gesture: a click opens the block menu, a drag moves the block to where it's
    /// let go, before or after the block under the pointer.
    pub fn drag_block(&mut self, id: &str, d: &mut Drag, tx: &mut Tx) {
        match d.phase {
            Phase::Down => {
                self.drag = Some(BlockDrag {
                    id: id.to_owned(),
                    over: None,
                    moved: false,
                });
            }
            Phase::Move => {
                let Some(drag) = self.drag.as_mut() else {
                    return;
                };
                if !drag.moved && d.dx.abs().max(d.dy.abs()) < 4.0 {
                    tx.live_only();
                    return;
                }
                drag.moved = true;
                self.menu = None;
                let [x, y] = d.window_point();
                tx.element_at(x, y, move |s: &mut App, picked, _| {
                    let over = picked.and_then(|p| {
                        let target = p.data::<BlockRef>()?.0.clone();
                        let [_, top, _, h] = p.rect();
                        Some((target, y < top + h / 2.0))
                    });
                    let ok = over.as_ref().is_some_and(|(t, _)| s.can_drop(t));
                    if let Some(drag) = s.drag.as_mut() {
                        drag.over = over.filter(|_| ok);
                    }
                });
            }
            Phase::Up => {
                let Some(drag) = self.drag.take() else { return };
                if d.cancelled() {
                    return;
                }
                if !drag.moved {
                    self.submenu = false;
                    let open = self.menu == Some(crate::MenuAt::Handle(drag.id.clone()));
                    self.menu = (!open).then(|| crate::MenuAt::Handle(drag.id.clone()));
                } else if let Some((target, before)) = drag.over {
                    self.move_block(&drag.id, &target, before, tx.clock());
                }
            }
        }
    }

    /// Whether the block being dragged can land beside `target`: not on itself or inside itself.
    fn can_drop(&self, target: &str) -> bool {
        let Some(drag) = &self.drag else { return false };
        target != drag.id
            && self
                .block(&drag.id)
                .is_some_and(|b| notion::find_block(&b.children, target).is_none())
    }

    /// Moves block `id` just before or after `target`, in `target`'s parent. The API can't move
    /// a block, so it's written again there and the old one deleted; a block with blocks inside
    /// it, or one the app can't write (an image, a code block), stays where it is.
    pub fn move_block(&mut self, id: &str, target: &str, before: bool, now: f64) {
        if id == target {
            return;
        }
        if self.editing.as_ref().is_some_and(|e| e.block == id) {
            self.commit_edit();
        }
        let Some(page) = self.current.clone() else {
            return;
        };
        let Some(b) = self.block(id) else { return };
        if !b.children.is_empty() {
            self.say(
                "Notion can't move a block with blocks inside it. Move those first.",
                now,
            );
            return;
        }
        let text = b.kind.text().cloned().unwrap_or_default();
        let Some(new) = NewBlock::like(b, text) else {
            self.say("Notion's API can't move this kind of block.", now);
            return;
        };
        let temp = self.next_temp();
        let back = self.restore_step(id);
        let Some(blocks) = self.current_blocks_mut() else {
            return;
        };
        let Some(path) = notion::block_path(blocks, id) else {
            return;
        };
        let (list, _) = notion::list_at(blocks, &path);
        list.remove(path[path.len() - 1]);
        let Some(tpath) = notion::block_path(blocks, target) else {
            return;
        };
        let (list, owner) = notion::list_at(blocks, &tpath);
        let i = tpath[tpath.len() - 1];
        let at = match (before, i) {
            (false, _) => Place::After(target.to_owned()),
            (true, 0) => Place::Start,
            (true, i) => Place::After(list[i - 1].id.clone()),
        };
        list.insert(if before { i } else { i + 1 }, new.local(temp.clone()));
        self.send(Job::Replace {
            parent: owner.unwrap_or_else(|| page.clone()),
            page,
            old: id.to_owned(),
            new,
            at,
            temp: temp.clone(),
        });
        self.record_replace(back, &temp);
    }

    /// A block written again somewhere as `temp`, its old self gone: undo brings the old one back
    /// and drops the new.
    fn record_replace(&mut self, old: Option<Step>, temp: &str) {
        if let Some(old) = old {
            self.record(old);
        }
        self.record(Step::Trash {
            id: temp.to_owned(),
        });
    }

    /// "Turn into": Notion can't change a block's type, so a new block of the new type takes
    /// the old one's place and the old one goes. A block being edited stays in the editor.
    pub fn turn_into(&mut self, block: &str, kind: &'static str, now: f64) {
        self.menu = None;
        let Some(page) = self.current.clone() else {
            return;
        };
        let Some(b) = self.block(block).cloned() else {
            return;
        };
        if !b.children.is_empty() {
            self.say(
                "Notion can't change the type of a block with blocks inside it.",
                now,
            );
            return;
        }
        let editing = self.editing.as_ref().filter(|e| e.block == block);
        let caret = editing.map(|e| e.edit.focus);
        let text = match (editing, &b.kind) {
            (Some(e), _) => editor::from_edit(&e.edit),
            (None, BlockKind::Code { code, .. }) => Text::plain(code.clone()),
            (None, k) => k.text().cloned().unwrap_or_default(),
        };
        if caret.is_some() {
            self.editing = None;
        }
        let mut new = NewBlock::like(&b, text.clone())
            .filter(|n| n.kind == kind)
            .unwrap_or_else(|| NewBlock::of_kind(kind, text));
        new.kind = kind;
        let temp = self.next_temp();
        let Some(blocks) = self.current_blocks_mut() else {
            return;
        };
        let Some(path) = notion::block_path(blocks, block) else {
            return;
        };
        let (list, owner) = notion::list_at(blocks, &path);
        let index = path[path.len() - 1];
        let back = Step::Restore {
            id: block.to_owned(),
            owner: owner.clone(),
            index,
            block: list[index].clone(),
        };
        list[index] = new.local(temp.clone());
        self.send(Job::Replace {
            parent: owner.unwrap_or_else(|| page.clone()),
            page,
            old: block.to_owned(),
            new,
            at: Place::After(block.to_owned()),
            temp: temp.clone(),
        });
        self.record_replace(Some(back), &temp);
        if let Some(at) = caret {
            self.open_editor(&temp, Caret::At(at));
        }
    }
}

fn block_at<'a>(blocks: &'a [Block], path: &[usize]) -> Option<&'a Block> {
    let (first, rest) = path.split_first()?;
    let b = blocks.get(*first)?;
    if rest.is_empty() {
        Some(b)
    } else {
        block_at(&b.children, rest)
    }
}
