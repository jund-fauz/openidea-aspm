//! Splits texts into the blocks that the comparison and the merge dialog show side by side.

use serde::Serialize;
use similar::{Algorithm, DiffOp, capture_diff_slices};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Same,
    /// Only the left text changed it.
    Left,
    Right,
    /// Both made the same change.
    Both,
    Conflict,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Block {
    pub kind: Kind,
    pub left: String,
    pub base: String,
    pub right: String,
}

/// The same text with `\n` line ends, which is what a page's text fields give back.
pub fn unix(text: &str) -> String {
    text.replace("\r\n", "\n")
}

fn lines(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

/// The changed ranges of `base`, each with how many lines `side` has instead.
fn edits(base: &[&str], side: &[&str]) -> Vec<(Range<usize>, usize)> {
    capture_diff_slices(Algorithm::Myers, base, side)
        .into_iter()
        .filter(|op| !matches!(op, DiffOp::Equal { .. }))
        .map(|op| (op.old_range(), op.new_range().len()))
        .collect()
}

/// One side of the merge while walking through the base.
struct Side<'a> {
    lines: Vec<&'a str>,
    edits: std::iter::Peekable<std::vec::IntoIter<(Range<usize>, usize)>>,
    /// The line reached.
    at: usize,
}

impl<'a> Side<'a> {
    fn new(base: &[&str], text: &'a str) -> Self {
        let lines = lines(text);
        let edits = edits(base, &lines).into_iter().peekable();
        Self {
            lines,
            edits,
            at: 0,
        }
    }

    fn start(&mut self) -> Option<usize> {
        self.edits.peek().map(|(base, _)| base.start)
    }

    /// Takes the edits that touch the block ending at `end`, which they may extend. Adds to `grown`
    /// how many more lines this side has.
    fn take(&mut self, end: &mut usize, grown: &mut isize) -> bool {
        let mut any = false;
        while let Some((base, len)) = self.edits.next_if(|(base, _)| base.start <= *end) {
            *grown += len as isize - base.len() as isize;
            *end = base.end.max(*end);
            any = true;
        }
        any
    }

    fn text(&mut self, len: usize) -> String {
        let from = self.at;
        self.at += len;
        self.lines[from..self.at].concat()
    }
}

/// A three-way comparison. Changes that touch count as one, as in ASPM's own merge.
pub fn three_way(left: &str, base: &str, right: &str) -> Vec<Block> {
    let base = lines(base);
    let (mut left, mut right) = (Side::new(&base, left), Side::new(&base, right));
    let mut blocks = Vec::new();
    let mut at = 0;
    loop {
        let start = left.start().into_iter().chain(right.start()).min();
        let same = start.unwrap_or(base.len()) - at;
        if same > 0 {
            let text = base[at..at + same].concat();
            blocks.push(Block {
                kind: Kind::Same,
                left: left.text(same),
                right: right.text(same),
                base: text,
            });
        }
        let Some(start) = start else { return blocks };
        let mut end = start;
        let (mut more_left, mut more_right) = (0, 0);
        while left.take(&mut end, &mut more_left) | right.take(&mut end, &mut more_right) {}
        let len = (end - start) as isize;
        let (l, r) = (
            left.text((len + more_left) as usize),
            right.text((len + more_right) as usize),
        );
        let b = base[start..end].concat();
        let kind = match (l == b, r == b) {
            (_, true) => Kind::Left,
            (true, _) => Kind::Right,
            _ if l == r => Kind::Both,
            _ => Kind::Conflict,
        };
        blocks.push(Block {
            kind,
            left: l,
            base: b,
            right: r,
        });
        at = end;
    }
}

/// A two-way comparison: every difference is a change of the right text.
pub fn two_way(left: &str, right: &str) -> Vec<Block> {
    three_way(left, left, right)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(left: &str, base: &str, right: &str) -> Vec<Kind> {
        let blocks = three_way(left, base, right);
        let join = |side: fn(&Block) -> &str| blocks.iter().map(side).collect::<String>();
        assert_eq!(join(|b| &b.left), left);
        assert_eq!(join(|b| &b.base), base);
        assert_eq!(join(|b| &b.right), right);
        blocks.iter().map(|b| b.kind).collect()
    }

    #[test]
    fn a_merge_is_split_into_changes_and_conflicts() {
        use Kind::*;
        let base = "a\nb\nc\nd\ne\nf\ng\n";
        assert_eq!(kinds(base, base, base), [Same]);
        assert_eq!(
            kinds("A\nb\nc\nX\ne\nf\ng\n", base, "a\nb\nc\nY\ne\nf\ng\nnew"),
            [Left, Same, Conflict, Same, Right]
        );
        assert_eq!(
            kinds("a\nb\nc\nX\ne\nf\ng\n", base, "a\nb\nc\nX\ne\nf\n"),
            [Same, Both, Same, Right]
        );
        // One side's change spans two of the other
        assert_eq!(
            kinds("a\n1\n2\n3\ng\n", base, "a\nB\nc\nd\nE\nf\ng\n"),
            [Same, Conflict, Same]
        );
        assert_eq!(kinds("x\n", "", "y\n"), [Conflict]);
        assert_eq!(kinds("", base, base), [Left]);
        assert_eq!(kinds("", "", ""), []);
    }

    #[test]
    fn two_texts_differ_on_the_right() {
        let blocks = two_way("a\nb\n", "a\nc\n");
        assert_eq!(blocks[1].kind, Kind::Right);
        assert_eq!((&*blocks[1].left, &*blocks[1].right), ("b\n", "c\n"));
    }
}
