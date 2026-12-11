//! Code and equation blocks as Notion draws them: code coloured by its language, written in
//! place, with a language to pick and Mermaid diagrams drawn under their source; equations set
//! as math, their TeX changed under them.

use rune::{Cursor, El, Key, KeyEvent, TextEdit, Tx, col, row, spacer, text, text_input};
use rune_kit::Markdown;
use rune_kit::markdown::MarkdownStyle;
use rune_kit::syntax::{Highlighter, SyntaxTheme};
use serde_json::json;

use crate::notion::{self, Block, BlockKind, Text};
use crate::view::Look;
use crate::worker::Job;
use crate::{App, MenuAt, icons};

/// The languages Notion's code blocks take, as its API names them.
pub const LANGUAGES: &[&str] = &[
    "plain text",
    "abap",
    "agda",
    "arduino",
    "ascii art",
    "assembly",
    "bash",
    "basic",
    "bnf",
    "c",
    "c#",
    "c++",
    "clojure",
    "coffeescript",
    "coq",
    "css",
    "dart",
    "dhall",
    "diff",
    "docker",
    "ebnf",
    "elixir",
    "elm",
    "erlang",
    "f#",
    "flow",
    "fortran",
    "gherkin",
    "glsl",
    "go",
    "graphql",
    "groovy",
    "haskell",
    "hcl",
    "html",
    "idris",
    "java",
    "javascript",
    "json",
    "julia",
    "kotlin",
    "latex",
    "less",
    "lisp",
    "livescript",
    "llvm ir",
    "lua",
    "makefile",
    "markdown",
    "markup",
    "matlab",
    "mathematica",
    "mermaid",
    "nix",
    "notion formula",
    "objective-c",
    "ocaml",
    "pascal",
    "perl",
    "php",
    "powershell",
    "prolog",
    "protobuf",
    "purescript",
    "python",
    "r",
    "racket",
    "reason",
    "ruby",
    "rust",
    "sass",
    "scala",
    "scheme",
    "scss",
    "shell",
    "smalltalk",
    "solidity",
    "sql",
    "swift",
    "toml",
    "typescript",
    "vb.net",
    "verilog",
    "vhdl",
    "visual basic",
    "webassembly",
    "xml",
    "yaml",
    "java/c/c++/c#",
];

/// The highlighter's name for a Notion language, when it colours that language.
pub fn lexer(language: &str) -> Option<&str> {
    let name = match language {
        "plain text" | "ascii art" | "notion formula" => return None,
        "c++" => "cpp",
        "c#" | "java/c/c++/c#" => "csharp",
        "f#" => "fsharp",
        "objective-c" => "objc",
        "docker" => "dockerfile",
        "shell" => "bash",
        "markup" => "html",
        "vb.net" | "visual basic" => "vb",
        "webassembly" => "wasm",
        "llvm ir" => "llvm",
        other => other,
    };
    rune_kit::syntax::known(name).then_some(name)
}

/// A code or equation block being written in.
pub struct CodeEdit {
    pub block: String,
    pub edit: TextEdit,
}

impl App {
    fn code_of(&self, id: &str) -> Option<String> {
        match &self.block(id)?.kind {
            BlockKind::Code { code, .. } => Some(code.clone()),
            BlockKind::Equation(expr) => Some(expr.clone()),
            _ => None,
        }
    }

    /// The field a code or equation block draws: its edit while it's being written, else a
    /// stand-in holding its text that takes the press's caret.
    pub fn code_field(&mut self, id: &str) -> Option<&mut TextEdit> {
        if self.code_edit.as_ref().is_some_and(|c| c.block == id) {
            return self.code_edit.as_mut().map(|c| &mut c.edit);
        }
        if self.code_standin.as_ref().is_none_or(|(b, _)| b != id) {
            let code = self.code_of(id)?;
            self.code_standin = Some((id.to_owned(), TextEdit::new(code.as_str())));
        }
        self.code_standin.as_mut().map(|(_, e)| e)
    }

    /// A code or equation field took focus (start writing, where it was pressed) or lost it
    /// (keep what was written).
    pub fn code_focus(&mut self, id: &str, focused: bool) {
        let mine = self.code_edit.as_ref().is_some_and(|c| c.block == id);
        if !focused {
            if mine {
                self.commit_code();
            }
            return;
        }
        if mine || self.locked() {
            return;
        }
        self.commit_code();
        self.commit_edit();
        let Some(code) = self.code_of(id) else {
            return;
        };
        let mut edit = match self.code_standin.take() {
            Some((b, e)) if b == id => e,
            _ => {
                let mut e = TextEdit::new(code.as_str());
                e.set_caret(code.len());
                e
            }
        };
        edit.focused = true;
        self.code_edit = Some(CodeEdit {
            block: id.to_owned(),
            edit,
        });
    }

    /// Opens block `id` to write in, the caret at the end.
    pub fn open_code(&mut self, id: &str, tx: &mut Tx) {
        self.code_standin = None;
        self.code_focus(id, true);
        if let Some(c) = &mut self.code_edit {
            let end = c.edit.text.len();
            c.edit.set_caret(end);
        }
        tx.focus(code_key(id), false);
    }

    /// Saves the code or equation being written, here and in Notion, when it changed.
    pub fn commit_code(&mut self) {
        let Some(CodeEdit { block, edit }) = self.code_edit.take() else {
            return;
        };
        let new = edit.text.clone();
        let Some(b) = self
            .current_blocks_mut()
            .and_then(|bs| notion::find_block_mut(bs, &block))
        else {
            return;
        };
        let body = match &mut b.kind {
            BlockKind::Code { code, language } if *code != new => {
                code.clone_from(&new);
                json!({ "code": {
                    "rich_text": Text::plain(new).to_api(),
                    "language": language,
                } })
            }
            BlockKind::Equation(expr) if *expr != new => {
                expr.clone_from(&new);
                json!({ "equation": { "expression": new } })
            }
            _ => return,
        };
        self.send(Job::Patch { block, body });
    }

    fn code_is_equation(&self) -> bool {
        self.code_edit
            .as_ref()
            .and_then(|c| self.block(&c.block))
            .is_some_and(|b| matches!(b.kind, BlockKind::Equation(_)))
    }

    /// Return starts a line at the same indent and Tab indents, in code; Escape keeps what was
    /// written and leaves.
    pub fn code_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        let Some(c) = &mut self.code_edit else {
            return false;
        };
        let plain = !ev.mods.shift && !ev.mods.cmd && !ev.mods.ctrl && !ev.mods.alt;
        match ev.key {
            Key::Tab if plain => {
                c.edit.insert("  ");
                true
            }
            Key::Enter if plain && !self.code_is_equation() => {
                let Some(c) = &mut self.code_edit else {
                    return false;
                };
                let at = c.edit.anchor.min(c.edit.focus);
                let line = c.edit.text[..at].rfind('\n').map_or(0, |i| i + 1);
                let indent: String = c.edit.text[line..]
                    .chars()
                    .take_while(|ch| *ch == ' ' || *ch == '\t')
                    .collect();
                c.edit.insert(&format!("\n{indent}"));
                true
            }
            Key::Escape if plain => {
                self.commit_code();
                tx.blur();
                true
            }
            _ => false,
        }
    }

    /// Picks a code block's language, here and in Notion.
    pub fn set_language(&mut self, id: &str, lang: &str) {
        self.menu = None;
        self.option_query = TextEdit::new("");
        if self.code_edit.as_ref().is_some_and(|c| c.block == id) {
            self.commit_code();
        }
        let Some(b) = self
            .current_blocks_mut()
            .and_then(|bs| notion::find_block_mut(bs, id))
        else {
            return;
        };
        let BlockKind::Code { code, language } = &mut b.kind else {
            return;
        };
        if language == lang {
            return;
        }
        *language = lang.to_owned();
        let body = json!({ "code": {
            "rich_text": Text::plain(code.clone()).to_api(),
            "language": lang,
        } });
        self.send(Job::Patch {
            block: id.to_owned(),
            body,
        });
    }
}

fn code_key(id: &str) -> String {
    format!("code-{id}")
}

/// The field a code or equation block writes in: colours for code, the page's mono face.
fn code_input(s: &App, b: &Block, code: &str, lang: Option<&str>, look: &Look) -> El {
    let id = b.id.clone();
    let editing = s.code_edit.as_ref().filter(|c| c.block == b.id);
    let fresh;
    let edit = match editing {
        Some(c) => &c.edit,
        None => {
            fresh = TextEdit::new(code);
            &fresh
        }
    };
    let theme = SyntaxTheme::from_kit(&look.k);
    let mut field = text_input(edit, look.mono())
        .key(code_key(&b.id))
        .w_full()
        .color(look.text())
        .caret(look.fg(1.0), look.fg(0.18))
        .placeholder(
            if matches!(b.kind, BlockKind::Equation(_)) {
                "E = mc^2"
            } else {
                "Write code"
            },
            look.faint(),
        )
        .label(if matches!(b.kind, BlockKind::Equation(_)) {
            "Equation"
        } else {
            "Code"
        })
        .on_edit_opt({
            let id = id.clone();
            move |s: &mut App| s.code_field(&id)
        })
        .on_focus_change({
            let id = id.clone();
            move |s: &mut App, focused: bool, _: &mut Tx| s.code_focus(&id, focused)
        })
        .on_input_key(|s: &mut App, ev: &KeyEvent, tx: &mut Tx| s.code_key(ev, tx));
    if let Some(spans) = Highlighter::builtin().shared_color_spans(lang, &edit.text, &theme, 0) {
        field = field.color_spans_shared(spans);
    }
    field
}

/// A code block: its language (a menu to change it), Copy, the code, and for Mermaid the
/// diagram it draws.
pub fn code_block(
    s: &App,
    b: &Block,
    code: &str,
    language: &str,
    look: &Look,
    layer: &mut Vec<El>,
) -> El {
    let k = &look.k;
    let copied = s.copied.as_deref() == Some(b.id.as_str());
    let (id, code_text) = (b.id.clone(), code.to_owned());
    let copy = text(if copied { "Copied" } else { "Copy" })
        .key("copy")
        .font(k.ty.small)
        .color(if copied { look.text() } else { look.muted() })
        .cursor(Cursor::Pointer)
        .role("button")
        .label("Copy code")
        .on_press(move |s: &mut App, tx: &mut Tx| {
            tx.copy(&code_text);
            s.copied = Some(id.clone());
            s.copied_until = tx.clock() + 1.5;
            tx.wake_after(std::time::Duration::from_millis(1500));
        });
    let at = MenuAt::CodeLang(b.id.clone());
    let open = s.menu.as_ref() == Some(&at);
    let trigger = row()
        .key("lang")
        .h(24.0)
        .px(6.0)
        .ml(-6.0)
        .gap(4.0)
        .radius(6.0)
        .center_y()
        .hover_fill(look.wash())
        .cursor(Cursor::Pointer)
        .role("button")
        .label(format!("Language: {language}"))
        .child(text(capital(language)).font(k.ty.small).color(look.muted()))
        .child(rune::icon(&icons::CHEVRON_DOWN, 12.0).color(look.faint()))
        .on_press(move |s: &mut App, tx: &mut Tx| {
            s.menu = if open { None } else { Some(at.clone()) };
            s.option_query = TextEdit::new("");
            if !open {
                tx.focus("lang-query", false);
            }
        });
    let query = s.option_query.text.trim().to_lowercase();
    let t = &look.t;
    let find = row().w_full().px(4.0).pt(2.0).pb(4.0).child(
        notra_ui::Input::new(&s.option_query)
            .size(notra_ui::InputSize::Sm)
            .placeholder("Search for a language")
            .label("Search languages")
            .on_edit(|s: &mut App| &mut s.option_query)
            .on_submit({
                let id = b.id.clone();
                move |s: &mut App, _: &mut Tx| {
                    let q = s.option_query.text.trim().to_lowercase();
                    if let Some(l) = LANGUAGES.iter().find(|l| l.contains(q.as_str())) {
                        s.set_language(&id, l);
                    }
                }
            })
            .build(t)
            .key("lang-query"),
    );
    let mut rows = col().w_full().gap(2.0);
    for &l in LANGUAGES
        .iter()
        .filter(|l| l.contains(query.as_str()))
        .take(40)
    {
        let id = b.id.clone();
        rows = rows.child(
            crate::ui::item(
                t,
                format!("lang-{l}"),
                capital(l),
                None,
                Some(l == language),
            )
            .on_press(move |s: &mut App| s.set_language(&id, l)),
        );
    }
    let content = crate::ui::list().w(240.0).child(find).child(
        col()
            .key("lang-list")
            .w_full()
            .max_h(320.0)
            .child(rows)
            .scroll(rune::ScrollSpec {
                stick_bottom: false,
            }),
    );
    let menu = crate::ui::Pop::new(format!("lang-menu-{}", b.id), open).build(
        t,
        trigger,
        content,
        |s: &mut App| s.menu = None,
        layer,
    );
    let mut block = col()
        .w_full()
        .my(4.0)
        .radius(14.0)
        .continuous_corners()
        .fill(look.wash())
        .child(
            row()
                .key("code-bar")
                .w_full()
                .px(16.0)
                .pt(8.0)
                .center_y()
                .child(menu)
                .child(spacer())
                .child(copy),
        )
        .child(row().w_full().px(16.0).pt(4.0).pb(14.0).child(code_input(
            s,
            b,
            code,
            lexer(language),
            look,
        )));
    if language == "mermaid" && !code.trim().is_empty() {
        let style = MarkdownStyle::from_kit(k);
        block = block.child(match rune_kit::mermaid::render(code, &style) {
            Some(diagram) => row()
                .key("diagram")
                .w_full()
                .px(16.0)
                .pb(16.0)
                .center()
                .child(diagram),
            None => row().key("diagram").w_full().px(16.0).pb(14.0).child(
                text("This diagram doesn't read as Mermaid yet.")
                    .font(k.ty.small)
                    .color(look.faint()),
            ),
        });
    }
    block
}

/// A block equation: the math, centred, and its TeX to change while it's being written.
pub fn equation_block(s: &App, b: &Block, expr: &str, look: &Look) -> El {
    let editing = s.code_edit.as_ref().is_some_and(|c| c.block == b.id);
    let shown = if editing {
        s.code_edit.as_ref().map_or(expr, |c| c.edit.text.as_str())
    } else {
        expr
    };
    let id = b.id.clone();
    let math = if shown.trim().is_empty() {
        text("Add a TeX equation")
            .font(look.style(15.0, 24.0, 400.0))
            .color(look.faint())
    } else {
        Markdown::new(format!("$$\n{}\n$$", shown.trim())).build(&look.k)
    };
    col()
        .w_full()
        .my(4.0)
        .gap(6.0)
        .child(
            row()
                .key("math")
                .w_full()
                .py(10.0)
                .center()
                .radius(10.0)
                .hover_fill(look.wash())
                .cursor(Cursor::Pointer)
                .role("button")
                .label("Edit equation")
                .child(math)
                .on_press(move |s: &mut App, tx: &mut Tx| s.open_code(&id, tx)),
        )
        .children(editing.then(|| {
            col()
                .w_full()
                .px(12.0)
                .py(8.0)
                .radius(10.0)
                .fill(look.wash())
                .child(code_input(s, b, expr, lexer("latex"), look))
        }))
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}
