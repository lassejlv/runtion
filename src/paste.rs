//! Pasting onto a page as Notion does: several lines become several blocks, read as Markdown
//! (headings, lists, to-dos, quotes, dividers, code fences, and bold, italic, code, strikethrough
//! and links inside a line).

use std::path::PathBuf;

use crate::notion::{NewBlock, Run, Text};

/// The blocks pasted text makes, one per line, skipping blank lines; a fenced code block is
/// one block.
pub fn blocks_from(text: &str) -> Vec<NewBlock> {
    let text = text.replace("\r\n", "\n");
    let mut out = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if let Some(info) = line.trim_start().strip_prefix("```") {
            let mut code = Vec::new();
            for l in lines.by_ref() {
                if l.trim_start().starts_with("```") {
                    break;
                }
                code.push(l);
            }
            let language = info.trim();
            out.push(NewBlock {
                language: Some(code_language(language).to_owned()),
                ..NewBlock::of_kind("code", Text::plain(code.join("\n")))
            });
            continue;
        }
        if line.trim().is_empty() {
            continue;
        }
        out.push(block_from(line));
    }
    out
}

/// One line as a block: its Markdown prefix picks the type, the rest is styled text.
pub fn block_from(line: &str) -> NewBlock {
    let line = line.trim_end();
    let numbered = line
        .split_once(". ")
        .filter(|(n, _)| !n.is_empty() && n.len() <= 3 && n.bytes().all(|b| b.is_ascii_digit()));
    let mut b = match numbered {
        Some((_, rest)) => NewBlock::of_kind("numbered_list_item", Text::plain(rest)),
        None => {
            let deeper = line.strip_prefix("####").map(|r| format!("###{r}"));
            NewBlock::from_markdown(deeper.as_deref().unwrap_or(line))
        }
    };
    if b.kind != "divider" && b.kind != "code" {
        b.text = inline(&b.text.to_plain());
    }
    b
}

/// The API's name for a fence's language, "plain text" when it has none Notion knows.
fn code_language(info: &str) -> &str {
    match info.to_lowercase().as_str() {
        "" => "plain text",
        "rs" | "rust" => "rust",
        "js" | "javascript" | "jsx" => "javascript",
        "ts" | "typescript" | "tsx" => "typescript",
        "py" | "python" => "python",
        "sh" | "bash" | "zsh" | "shell" => "shell",
        "json" => "json",
        "html" => "html",
        "css" => "css",
        "go" => "go",
        "swift" => "swift",
        "sql" => "sql",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "md" | "markdown" => "markdown",
        "c" => "c",
        "cpp" | "c++" => "c++",
        "java" => "java",
        "kotlin" => "kotlin",
        "ruby" | "rb" => "ruby",
        _ => "plain text",
    }
}

/// A line's inline Markdown as styled runs: `code`, **bold**, *italic* or _italic_,
/// ~~strikethrough~~ and [links](url).
pub fn inline(line: &str) -> Text {
    let mut out = Text::default();
    parse(line, &Run::default(), &mut out);
    out
}

fn parse(s: &str, style: &Run, out: &mut Text) {
    let mut plain = String::new();
    let flush = |plain: &mut String, out: &mut Text| {
        if !plain.is_empty() {
            out.push(Run {
                text: std::mem::take(plain),
                ..style.clone()
            });
        }
    };
    let mut i = 0;
    'scan: while i < s.len() {
        let rest = &s[i..];
        if let Some(body) = rest.strip_prefix('`')
            && let Some(end) = body.find('`')
            && end > 0
        {
            flush(&mut plain, out);
            out.push(Run {
                text: body[..end].to_owned(),
                code: true,
                ..style.clone()
            });
            i += end + 2;
            continue;
        }
        for marker in ["**", "__", "~~", "*", "_"] {
            let Some(body) = rest.strip_prefix(marker) else {
                continue;
            };
            let Some(end) = body.find(marker).filter(|&e| e > 0) else {
                continue;
            };
            if marker == "_" {
                let before_ok = s[..i]
                    .chars()
                    .next_back()
                    .is_none_or(|c| !c.is_alphanumeric());
                let after_ok = body[end + 1..]
                    .chars()
                    .next()
                    .is_none_or(|c| !c.is_alphanumeric());
                if !(before_ok && after_ok) {
                    continue;
                }
            }
            if body[..end].starts_with(' ') || body[..end].ends_with(' ') {
                continue;
            }
            flush(&mut plain, out);
            let mut inner = style.clone();
            match marker {
                "**" | "__" => inner.bold = true,
                "~~" => inner.strike = true,
                _ => inner.italic = true,
            }
            parse(&body[..end], &inner, out);
            i += marker.len() * 2 + end;
            continue 'scan;
        }
        if let Some(body) = rest.strip_prefix('[')
            && let Some(close) = body.find("](")
            && let Some(paren) = body[close + 2..].find(')')
        {
            let url = &body[close + 2..close + 2 + paren];
            if !url.is_empty() && !url.contains(' ') {
                flush(&mut plain, out);
                let mut inner = style.clone();
                inner.href = Some(url.to_owned());
                parse(&body[..close], &inner, out);
                i += 1 + close + 2 + paren + 1;
                continue;
            }
        }
        let c = rest.chars().next().unwrap_or(' ');
        plain.push(c);
        i += c.len_utf8();
    }
    flush(&mut plain, out);
}

impl crate::App {
    /// A paste into the block being edited. One line goes in as the editor pastes it, keeping
    /// copied formatting; several lines become blocks, the first joining the text before the
    /// caret and the last taking the text after it; an image is uploaded into an image block
    /// below. False leaves the paste to the editor.
    pub fn paste_into_block(&mut self, content: &rune::ClipboardContent) -> bool {
        if let Some(img) = content.image() {
            if let Some(id) = self.editing.as_ref().map(|e| e.block.clone()) {
                self.commit_edit();
                self.paste_image(Some(&id), img.png().to_vec());
            }
            return true;
        }
        let text = content.text();
        if text.trim_end().lines().count() < 2 {
            return false;
        }
        let mut blocks = blocks_from(text);
        if blocks.is_empty() {
            return false;
        }
        let Some(mut e) = self.editing.take() else {
            return false;
        };
        e.edit.insert("");
        let (at, len) = (e.edit.focus, e.edit.text.len());
        let head = crate::editor::slice(&e.edit, 0..at);
        let tail = crate::editor::from_range(&e.edit, at..len);
        let id = e.block.clone();
        let mut last_id = id.clone();
        let mut caret = 0;
        if head.is_empty() {
            let mut prev: Option<String> = None;
            for b in blocks {
                caret = b.text.to_plain().len();
                let made = match &prev {
                    None => self.insert_beside(&id, true, b),
                    Some(p) => self.insert_after(p, b),
                };
                prev = made.or(prev);
            }
            last_id = prev.unwrap_or(last_id);
            if tail.is_empty() {
                self.delete_block(&id);
            } else {
                self.set_block_text(&id, tail);
            }
        } else {
            let first = blocks.remove(0);
            let mut joined = head;
            for r in first.text.0 {
                joined.push(r);
            }
            caret = joined.to_plain().len();
            if blocks.is_empty() {
                for r in tail.0 {
                    joined.push(r);
                }
                self.set_block_text(&id, joined);
            } else {
                self.set_block_text(&id, joined);
                let n = blocks.len();
                for (i, mut b) in blocks.into_iter().enumerate() {
                    if i == n - 1 {
                        caret = b.text.to_plain().len();
                        for r in tail.0.clone() {
                            b.text.push(r);
                        }
                    }
                    if let Some(made) = self.insert_after(&last_id, b) {
                        last_id = made;
                    }
                }
            }
        }
        self.open_editor(&last_id, crate::editing::Caret::At(caret));
        true
    }

    /// A paste into the page's new line: several lines, or an image, go in as blocks at once.
    pub fn paste_into_draft(&mut self, content: &rune::ClipboardContent) -> bool {
        if let Some(img) = content.image() {
            let after = self.draft_after.clone();
            self.paste_image(after.as_deref(), img.png().to_vec());
            return true;
        }
        let text = content.text();
        if text.trim_end().lines().count() < 2 {
            return false;
        }
        let blocks = blocks_from(text);
        if blocks.is_empty() {
            return false;
        }
        let mut prev = self.draft_after.clone();
        for b in blocks {
            prev = match &prev {
                Some(p) => self.insert_after(p, b),
                None => self.append_block(b),
            };
        }
        self.draft.clear();
        true
    }

    /// Adds `new` at the end of the open page, here and in Notion.
    fn append_block(&mut self, new: NewBlock) -> Option<String> {
        let page = self.current.clone()?;
        let temp = self.next_temp();
        self.current_blocks_mut()?.push(new.local(temp.clone()));
        self.send(crate::worker::Job::Append {
            parent: page.clone(),
            page,
            new,
            at: crate::notion::Place::End,
            temp: temp.clone(),
        });
        self.record(crate::undo::Step::Trash { id: temp.clone() });
        Some(temp)
    }

    /// Uploads a pasted PNG to Notion and puts it in an image block after `after` (at the end
    /// of the page when `None`), showing it at once from the pasted bytes.
    pub fn paste_image(&mut self, after: Option<&str>, png: Vec<u8>) {
        self.place_upload(after, "image", "Pasted image.png", "image/png", png);
    }

    /// Files from the file dialog or dropped on the page: each is uploaded to Notion and added
    /// as an image, PDF, video, audio or file block, in order, after `after` (else at the end).
    pub fn upload_files(&mut self, paths: &[PathBuf], after: Option<&str>, now: f64) {
        let mut after = after.map(str::to_owned);
        for path in paths {
            let name = path
                .file_name()
                .map_or_else(|| "File".to_owned(), |n| n.to_string_lossy().into_owned());
            let bytes = match std::fs::read(path) {
                Ok(b) if b.len() as u64 > MAX_UPLOAD => {
                    self.say(
                        format!("“{name}” is over 20 MB, the most Notion takes in one upload."),
                        now,
                    );
                    continue;
                }
                Ok(b) => b,
                Err(e) => {
                    self.say(format!("Couldn't read “{name}”: {e}"), now);
                    continue;
                }
            };
            let (kind, mime) = file_kind(&name);
            if let Some(made) = self.place_upload(after.as_deref(), kind, &name, mime, bytes) {
                after = Some(made);
            }
        }
    }

    /// Adds a block of `kind` for a file on its way to Notion after `after` (at the end when
    /// `None`), an image showing at once from its bytes, and returns its id until Notion answers.
    fn place_upload(
        &mut self,
        after: Option<&str>,
        kind: &'static str,
        name: &str,
        mime: &str,
        bytes: Vec<u8>,
    ) -> Option<String> {
        let page = self.current.clone()?;
        let temp = self.next_temp();
        let block = if kind == "image" {
            let local_url = format!("local:{temp}");
            if let Some(cache) = &self.image_cache {
                self.images
                    .insert(local_url.clone(), Ok(cache.load(bytes.clone())));
            }
            crate::notion::Block::new(
                temp.clone(),
                crate::notion::BlockKind::Image {
                    url: local_url,
                    caption: String::new(),
                },
            )
        } else {
            NewBlock {
                name: Some(name.to_owned()),
                ..NewBlock::of_kind(kind, Text::default())
            }
            .local(temp.clone())
        };
        let (parent, at) = {
            let blocks = self.current_blocks_mut()?;
            match after.and_then(|a| crate::notion::block_path(blocks, a)) {
                Some(path) => {
                    let (list, owner) = crate::notion::list_at(blocks, &path);
                    let i = path[path.len() - 1];
                    let at = crate::notion::Place::After(list[i].id.clone());
                    list.insert(i + 1, block);
                    (owner.unwrap_or_else(|| page.clone()), at)
                }
                None => {
                    blocks.push(block);
                    (page.clone(), crate::notion::Place::End)
                }
            }
        };
        self.send(crate::worker::Job::Upload {
            kind,
            name: name.to_owned(),
            mime: mime.to_owned(),
            page,
            parent,
            at,
            temp: temp.clone(),
            bytes,
        });
        self.record(crate::undo::Step::Trash { id: temp.clone() });
        Some(temp)
    }
}

/// The most one upload to Notion takes from here (its single-part limit).
const MAX_UPLOAD: u64 = 20 * 1024 * 1024;

/// The block a file becomes, by its extension, and its media type.
pub fn file_kind(name: &str) -> (&'static str, &'static str) {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" => ("image", "image/png"),
        "jpg" | "jpeg" => ("image", "image/jpeg"),
        "gif" => ("image", "image/gif"),
        "webp" => ("image", "image/webp"),
        "svg" => ("image", "image/svg+xml"),
        "heic" => ("image", "image/heic"),
        "tif" | "tiff" => ("image", "image/tiff"),
        "pdf" => ("pdf", "application/pdf"),
        "mp4" => ("video", "video/mp4"),
        "mov" => ("video", "video/quicktime"),
        "webm" => ("video", "video/webm"),
        "mp3" => ("audio", "audio/mpeg"),
        "wav" => ("audio", "audio/wav"),
        "m4a" => ("audio", "audio/mp4"),
        "ogg" => ("audio", "audio/ogg"),
        "txt" | "md" => ("file", "text/plain"),
        "csv" => ("file", "text/csv"),
        "json" => ("file", "application/json"),
        "zip" => ("file", "application/zip"),
        "docx" => (
            "file",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        ),
        "xlsx" => (
            "file",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        ),
        "pptx" => (
            "file",
            "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        ),
        _ => ("file", "application/octet-stream"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_lines_become_blocks() {
        let b = blocks_from(
            "# Plan\n\n- **Ship** the _first_ build\n2. Write [notes](https://example.com)\n[] Book `venue`\n```rust\nfn main() {}\n```\n---\nsnake_case stays",
        );
        let kinds: Vec<&str> = b.iter().map(|n| n.kind).collect();
        assert_eq!(
            kinds,
            [
                "heading_1",
                "bulleted_list_item",
                "numbered_list_item",
                "to_do",
                "code",
                "divider",
                "paragraph"
            ]
        );
        let list = &b[1].text;
        assert_eq!(list.to_plain(), "Ship the first build");
        assert!(list.0[0].bold && list.0[0].text == "Ship");
        assert!(list.0.iter().any(|r| r.italic && r.text == "first"));
        assert!(
            b[2].text
                .0
                .iter()
                .any(|r| r.href.as_deref() == Some("https://example.com"))
        );
        assert!(b[3].text.0.iter().any(|r| r.code && r.text == "venue"));
        assert_eq!(b[4].text.to_plain(), "fn main() {}");
        assert_eq!(b[4].language.as_deref(), Some("rust"));
        assert_eq!(b[6].text.to_plain(), "snake_case stays");
    }
}
