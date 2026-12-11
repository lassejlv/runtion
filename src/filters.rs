//! A database's filters and sorts, built from its properties as Notion's Filter and Sort
//! buttons build them, and applied to the rows here.

use crate::notion::{Row, natural_key};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Contains,
    NotContains,
    Is,
    IsNot,
    Empty,
    NotEmpty,
    Checked,
    Unchecked,
    Greater,
    Less,
    Before,
    After,
}

impl Op {
    pub fn label(self) -> &'static str {
        match self {
            Op::Contains => "contains",
            Op::NotContains => "does not contain",
            Op::Is => "is",
            Op::IsNot => "is not",
            Op::Empty => "is empty",
            Op::NotEmpty => "is not empty",
            Op::Checked => "is checked",
            Op::Unchecked => "is not checked",
            Op::Greater => "is greater than",
            Op::Less => "is less than",
            Op::Before => "is before",
            Op::After => "is after",
        }
    }

    /// Whether it compares against a value the person gives.
    pub fn takes_value(self) -> bool {
        !matches!(self, Op::Empty | Op::NotEmpty | Op::Checked | Op::Unchecked)
    }
}

/// The conditions a property of `kind` offers, the first being the one a new filter starts on.
pub fn ops_for(kind: &str) -> &'static [Op] {
    match kind {
        "checkbox" => &[Op::Checked, Op::Unchecked],
        "select" | "status" => &[Op::Is, Op::IsNot, Op::Empty, Op::NotEmpty],
        "multi_select" => &[Op::Contains, Op::NotContains, Op::Empty, Op::NotEmpty],
        "number" => &[Op::Is, Op::Greater, Op::Less, Op::Empty, Op::NotEmpty],
        "date" | "created_time" | "last_edited_time" => {
            &[Op::Is, Op::Before, Op::After, Op::Empty, Op::NotEmpty]
        }
        _ => &[
            Op::Contains,
            Op::NotContains,
            Op::Is,
            Op::Empty,
            Op::NotEmpty,
        ],
    }
}

/// One filter: property, condition, and the value it compares with.
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub column: usize,
    pub op: Op,
    pub value: String,
}

impl Rule {
    pub fn new(column: usize, kind: &str) -> Rule {
        Rule {
            column,
            op: ops_for(kind)[0],
            value: String::new(),
        }
    }

    /// Whether `row` passes. A rule still waiting for its value lets every row through.
    pub fn passes(&self, row: &Row, value: &str) -> bool {
        let Some(c) = row.cells.get(self.column) else {
            return true;
        };
        let text = if self.column == 0 && c.text.is_empty() {
            row.title.as_str()
        } else {
            c.text.as_str()
        };
        let v = value.trim().to_lowercase();
        if self.op.takes_value() && v.is_empty() {
            return true;
        }
        let low = text.to_lowercase();
        let raw = if c.raw.is_empty() { &low } else { &c.raw };
        let empty = c.check.is_none() && text.trim().is_empty();
        match self.op {
            Op::Contains if !c.chosen.is_empty() => c.chosen.iter().any(|x| x.to_lowercase() == v),
            Op::NotContains if !c.chosen.is_empty() => {
                !c.chosen.iter().any(|x| x.to_lowercase() == v)
            }
            Op::Contains => low.contains(&v),
            Op::NotContains => !low.contains(&v),
            Op::Is if c.kind == "date" => raw.starts_with(&v),
            Op::Is => low == v || raw.to_lowercase() == v,
            Op::IsNot => low != v,
            Op::Empty => empty,
            Op::NotEmpty => !empty,
            Op::Checked => c.check == Some(true),
            Op::Unchecked => c.check != Some(true),
            Op::Greater | Op::Less => {
                let (Ok(a), Ok(b)) = (raw.parse::<f64>(), v.parse::<f64>()) else {
                    return false;
                };
                if self.op == Op::Greater { a > b } else { a < b }
            }
            Op::Before => !raw.is_empty() && raw.as_str() < v.as_str(),
            Op::After => !raw.is_empty() && raw.as_str() > v.as_str(),
        }
    }
}

/// The rows every rule lets through, sorted by each sort in turn (then left in their order).
pub fn apply<'a>(
    rows: Vec<&'a Row>,
    rules: &[(Rule, String)],
    sorts: &[(usize, bool)],
) -> Vec<&'a Row> {
    let mut v: Vec<&Row> = rows
        .into_iter()
        .filter(|r| rules.iter().all(|(rule, value)| rule.passes(r, value)))
        .collect();
    if !sorts.is_empty() {
        v.sort_by(|a, b| {
            for &(col, asc) in sorts {
                let o = sort_key(a, col).cmp(&sort_key(b, col));
                if o != std::cmp::Ordering::Equal {
                    return if asc { o } else { o.reverse() };
                }
            }
            std::cmp::Ordering::Equal
        });
    }
    v
}

/// What a row sorts by in a column: a date or number by its value, text as people read it.
fn sort_key(r: &Row, col: usize) -> String {
    let Some(c) = r.cells.get(col) else {
        return String::new();
    };
    match c.check {
        Some(on) => if on { "1" } else { "0" }.to_owned(),
        None if col == 0 && c.text.is_empty() => natural_key(&r.title),
        None if !c.raw.is_empty() && c.kind != "rich_text" => natural_key(&c.raw),
        None => natural_key(&c.text),
    }
}
