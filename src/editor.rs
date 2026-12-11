//! Notion rich text in Rune's rich editor and back: styles become marks, mentions and inline
//! equations become pills that carry what the API needs to write them again.

use rune::{Mark, MarkRange, TextEdit};
use serde::{Deserialize, Serialize};

use crate::notion::{Atom, Run, Text, Tint};
use crate::view::tint_color;

/// What a pill's id holds, so a mention survives the editor whole.
#[derive(Serialize, Deserialize)]
struct Pill {
    atom: Atom,
    href: Option<String>,
}

/// A text colour as the editor stores it: `#rrggbb` for the theme.
pub fn tint_hex(t: Tint, dark: bool) -> String {
    tint_color(t, dark).hex()[..7].to_owned()
}

/// The Notion colour an editor colour stands for, in either theme.
pub fn tint_of(hex: &str) -> Option<Tint> {
    [false, true]
        .into_iter()
        .flat_map(|dark| Tint::ALL.into_iter().map(move |t| (t, dark)))
        .find(|&(t, dark)| tint_hex(t, dark).eq_ignore_ascii_case(hex))
        .map(|(t, _)| t)
}

/// The id a pill for `atom` carries, opening `href` when it's followed.
pub fn pill_id(atom: &Atom, href: Option<String>) -> String {
    serde_json::to_string(&Pill {
        atom: atom.clone(),
        href,
    })
    .unwrap_or_default()
}

/// The atom a pill stands for and the page it opens, read back from its id.
pub fn pill_atom(id: &str) -> Option<Atom> {
    serde_json::from_str::<Pill>(id).ok().map(|p| p.atom)
}

/// A rich editor holding `t`, coloured for the theme, with the caret at the end.
pub fn to_edit(t: &Text, dark: bool) -> TextEdit {
    let mut text = String::new();
    let mut marks = Vec::new();
    for r in &t.0 {
        let start = text.len();
        text.push_str(&r.text);
        let range = start..text.len();
        if range.is_empty() {
            continue;
        }
        let mut mark = |m: Mark| marks.push(MarkRange::new(range.clone(), m));
        for (on, m) in [
            (r.bold, Mark::Bold),
            (r.italic, Mark::Italic),
            (r.underline, Mark::Underline),
            (r.strike, Mark::Strike),
            (r.code, Mark::Code),
        ] {
            if on {
                mark(m);
            }
        }
        if let Some(c) = r.color {
            mark(Mark::Color(tint_hex(c, dark)));
        }
        match &r.atom {
            Some(atom) => {
                let pill = Pill {
                    atom: atom.clone(),
                    href: r.href.clone(),
                };
                if let Ok(id) = serde_json::to_string(&pill) {
                    mark(Mark::Pill(id));
                }
            }
            None => {
                if let Some(h) = &r.href {
                    mark(Mark::Link(h.clone()));
                }
            }
        }
    }
    TextEdit::from_parts(text, marks, Vec::new()).allow_color(true)
}

/// The text an editor holds, as Notion runs, without trailing whitespace.
pub fn from_edit(edit: &TextEdit) -> Text {
    from_range(edit, 0..edit.text.len())
}

/// The bytes `range` of what an editor holds, as Notion runs, without trailing whitespace.
pub fn from_range(edit: &TextEdit, range: std::ops::Range<usize>) -> Text {
    let mut out = slice(edit, range);
    trim_end(&mut out);
    out
}

/// The bytes `range` of what an editor holds, as Notion runs, spaces and all.
pub fn slice(edit: &TextEdit, range: std::ops::Range<usize>) -> Text {
    let text = edit.text.as_str();
    let marks = edit.marks();
    let in_pill = |i: usize| {
        marks
            .iter()
            .any(|m| matches!(m.mark, Mark::Pill(_)) && m.start < i && i < m.end)
    };
    let (lo, hi) = (range.start.min(text.len()), range.end.min(text.len()));
    let mut cuts = vec![lo, hi];
    cuts.extend(marks.iter().flat_map(|m| [m.start, m.end]));
    cuts.retain(|&i| (lo..=hi).contains(&i) && text.is_char_boundary(i) && !in_pill(i));
    cuts.sort_unstable();
    cuts.dedup();
    let mut out = Text::default();
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let mut run = Run {
            text: text[a..b].to_owned(),
            ..Run::default()
        };
        let mut pill = None;
        for m in marks.iter().filter(|m| m.start <= a && b <= m.end) {
            match &m.mark {
                Mark::Bold => run.bold = true,
                Mark::Italic => run.italic = true,
                Mark::Underline => run.underline = true,
                Mark::Strike => run.strike = true,
                Mark::Code => run.code = true,
                Mark::Link(u) => run.href = Some(u.clone()),
                Mark::Color(hex) => run.color = tint_of(hex),
                Mark::Pill(id) => pill = serde_json::from_str::<Pill>(id).ok(),
                _ => {}
            }
        }
        if let Some(p) = pill {
            run.atom = Some(p.atom);
            run.href = p.href;
        }
        out.push(run);
    }
    out
}

fn trim_end(t: &mut Text) {
    while let Some(last) = t.0.last_mut() {
        if last.atom.is_some() {
            return;
        }
        let kept = last.text.trim_end().len();
        last.text.truncate(kept);
        if kept > 0 {
            return;
        }
        t.0.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(text: &str) -> Run {
        Run {
            text: text.into(),
            ..Run::default()
        }
    }

    #[test]
    fn styles_links_colours_and_mentions_survive_the_editor() {
        let t = Text(vec![
            run("Ship "),
            Run {
                bold: true,
                italic: true,
                ..run("the build")
            },
            run(" with "),
            Run {
                atom: Some(Atom::Mention(
                    json!({ "type": "user", "user": { "id": "u1" } }),
                )),
                ..run("@Lasse")
            },
            run(", see "),
            Run {
                href: Some("https://example.com".into()),
                underline: true,
                ..run("notes")
            },
            run(" and "),
            Run {
                color: Some(Tint::Red),
                code: true,
                ..run("cargo test")
            },
        ]);
        for dark in [false, true] {
            assert_eq!(from_edit(&to_edit(&t, dark)), t);
        }
    }

    #[test]
    fn typing_inside_bold_stays_bold_and_trailing_space_goes() {
        let t = Text(vec![
            run("a "),
            Run {
                bold: true,
                ..run("bold")
            },
        ]);
        let mut edit = to_edit(&t, false);
        edit.set_caret(4);
        edit.insert("er");
        edit.set_caret(edit.text.len());
        edit.insert("  ");
        let back = from_edit(&edit);
        assert_eq!(back.to_plain(), "a boerld");
        assert!(back.0[1].bold, "{back:?}");
    }

    #[test]
    fn a_pill_is_written_as_the_mention_it_was() {
        let page = json!({ "type": "page", "page": { "id": "p1" } });
        let t = Text(vec![Run {
            atom: Some(Atom::Mention(page.clone())),
            href: Some("https://www.notion.so/p1".into()),
            ..run("Roadmap")
        }]);
        let back = from_edit(&to_edit(&t, true));
        assert_eq!(back, t);
        let api = back.to_api();
        assert_eq!(api[0]["type"], "mention");
        assert_eq!(api[0]["mention"], page);
    }
}
