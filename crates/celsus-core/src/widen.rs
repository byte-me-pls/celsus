//! Tables whose columns are given other widths.
//!
//! A translation longer than its original fits a column of running text by taking more lines; in a table it
//! would have to be set smaller, cell by cell, and a table of tiny labels reads badly. Columns seldom need all of
//! their width, though: a column of figures has room to spare beside a column of labels that has none. Here the
//! room goes where it is wanted, and the table keeps its width.
//!
//! Nothing is redrawn in a style of its own. The table is cut, from top to bottom, along strips that nothing but
//! rules and grounds runs across (no letter, no picture, no side of a box): between two cuts the table is moved
//! as it is. Where a column grows, the strip a sliver wide at the cut is drawn wider, which carries its rules
//! and grounds across the gap; where one gives up room, a stretch of its empty strip is left out.
//!
//! Positions are in points from the top-left corner of the page, as in [`crate::layout`].

use crate::layout::{Align, PageLayout, Rect};

/// What is drawn on the page besides the text to place, as far as cutting it goes.
#[derive(Debug, Default, Clone)]
pub struct Ink {
    /// What may not be cut through or stretched: letters, pictures, curves and slanted lines.
    pub solid: Vec<Rect>,
    /// Boxes and straight rules: their sides may not be cut or stretched, what lies between them may.
    pub boxes: Vec<Rect>,
}

/// A block that needs more width than it had: its index in the layout, and how much more.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Want {
    pub block: usize,
    pub more: f32,
}

/// A stretch of the table moved as it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece {
    pub x0: f32,
    pub x1: f32,
    pub dx: f32,
}

/// A sliver of the table drawn wider: `from` the original, onto `to`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Filler {
    pub from: (f32, f32),
    pub to: (f32, f32),
}

/// The new widths of one table.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// The part of the page that is cut up: the table, from its first to its last row.
    pub rect: Rect,
    /// The box of the table's text.
    pub core: Rect,
    /// The upright rules of the table, where they were: text that grows keeps clear of them.
    pub rules: Vec<Rect>,
    /// From left to right; together they span `rect`, less what is left out.
    pub pieces: Vec<Piece>,
    pub fillers: Vec<Filler>,
    /// For each block that was given room: how far its left and its right edge go out.
    pub room: Vec<(usize, f32, f32)>,
}

/// The least room left between a column's text and what stands next to it.
const GAP: f32 = 4.0;
/// Strips narrower than this are not cut.
const NARROWEST: f32 = 2.5;
/// The sliver that is drawn wider.
const SLIVER: f32 = 0.8;
/// Room that is not worth moving the table for.
const LEAST: f32 = 1.5;
/// Pieces are drawn this much past where they meet, inside the empty strips, so that no hairline shows
/// between them, nor a pale dot where a thin rule crosses the seam: the soft edges of two clips that only
/// touch let some paper through. It stays within the room kept clear beside text (half of GAP).
pub const OVERLAP: f32 = 1.0;
/// So much of the page beside a table's text is taken as its margin: it is neither given nor taken.
const MARGIN: f32 = 24.0;

/// The new column widths of the tables on a page, for the blocks in `wants`.
pub fn plan(layout: &PageLayout, wants: &[Want], ink: &Ink) -> Vec<Plan> {
    let plans: Vec<Plan> = tables(layout)
        .into_iter()
        .filter_map(|table| plan_one(layout, &table, wants, ink))
        .collect();
    // Two tables that reach into one another would each draw the other's part again: neither is moved.
    let meets = |a: &Rect, b: &Rect| a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1;
    (0..plans.len())
        .filter(|&i| !(0..plans.len()).any(|j| j != i && meets(&plans[i].rect, &plans[j].rect)))
        .map(|i| plans[i].clone())
        .collect()
}

/// The tables of a page: two or more rows of blocks that stand side by side, one under the other. Each is the
/// box of its blocks.
fn tables(layout: &PageLayout) -> Vec<Rect> {
    let blocks = &layout.blocks;
    let n = blocks.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn root(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    for i in 0..n {
        for j in i + 1..n {
            let (a, b) = (&blocks[i].rect, &blocks[j].rect);
            let over = a.y1.min(b.y1) - a.y0.max(b.y0);
            let apart = a.x1 <= b.x0 + 1.0 || b.x1 <= a.x0 + 1.0;
            if apart && over > 0.3 * a.height().min(b.height()) {
                let (ri, rj) = (root(&mut parent, i), root(&mut parent, j));
                parent[ri] = rj;
            }
        }
    }
    let mut rows: Vec<(Rect, usize, f32)> = Vec::new();
    let mut seen: Vec<Option<usize>> = vec![None; n];
    for (i, block) in blocks.iter().enumerate() {
        let r = root(&mut parent, i);
        match seen[r] {
            Some(k) => {
                rows[k].0 = rows[k].0.union(&block.rect);
                rows[k].1 += 1;
                rows[k].2 = rows[k].2.max(block.style.font_size);
            }
            None => {
                seen[r] = Some(rows.len());
                rows.push((block.rect, 1, block.style.font_size));
            }
        }
    }
    let mut rows: Vec<(Rect, f32)> = rows
        .into_iter()
        .filter(|(_, count, _)| *count >= 2)
        .map(|(r, _, size)| (r, size))
        .collect();
    rows.sort_by(|a, b| a.0.y0.total_cmp(&b.0.y0));
    let mut out: Vec<(Rect, usize)> = Vec::new();
    for (r, size) in rows {
        if let Some((last, count)) = out.last_mut() {
            let across = r.x1.min(last.x1) - r.x0.max(last.x0);
            if r.y0 - last.y1 <= size * 2.5 && across >= 0.5 * r.width().min(last.width()) {
                *last = last.union(&r);
                *count += 1;
                continue;
            }
        }
        out.push((r, 1));
    }
    out.into_iter()
        .filter(|(_, rows)| *rows >= 2)
        .map(|(r, _)| r)
        .collect()
}

fn crosses(r: &Rect, y0: f32, y1: f32) -> bool {
    r.y0 < y1 && r.y1 > y0
}

fn plan_one(layout: &PageLayout, table: &Rect, wants: &[Want], ink: &Ink) -> Option<Plan> {
    let (x0, x1) = (
        (table.x0 - MARGIN).max(0.0),
        (table.x1 + MARGIN).min(layout.width),
    );
    let inside = |x: f32| x > x0 + 0.5 && x < x1 - 0.5;
    // From its first row to its last, and down and up to the ends of any box that has a side among its columns:
    // a rule that runs on past the table would be cut where it leaves it.
    let (mut y0, mut y1) = (table.y0 - 2.0, table.y1 + 2.0);
    for _ in 0..6 {
        let before = (y0, y1);
        let lines = ink
            .solid
            .iter()
            .filter(|s| s.width() <= 1.5 && s.height() >= 6.0);
        for b in ink.boxes.iter().chain(lines) {
            // A rule that starts just past the band goes on from it: the cells below share its columns.
            if crosses(b, y0 - 3.0, y1 + 3.0) && (inside(b.x0) || inside(b.x1)) {
                y0 = y0.min(b.y0 - 0.5);
                y1 = y1.max(b.y1 + 0.5);
            }
        }
        if before == (y0, y1) {
            break;
        }
    }
    let (y0, y1) = (y0.max(0.0), y1.min(layout.height));
    // Text that runs on past the table's sides would be cut by it.
    if layout.blocks.iter().any(|b| {
        crosses(&b.rect, y0, y1)
            && (b.rect.x0 < x0 || b.rect.x1 > x1)
            && !(b.rect.x1 <= x0 || b.rect.x0 >= x1)
    }) {
        return None;
    }
    // What may not be cut, across the whole height.
    let mut marks: Vec<(f32, f32)> = Vec::new();
    for s in ink.solid.iter().filter(|s| crosses(s, y0, y1)) {
        marks.push((s.x0 - 1.0, s.x1 + 1.0));
    }
    for b in ink.boxes.iter().filter(|b| crosses(b, y0, y1)) {
        for x in [b.x0, b.x1] {
            if inside(x) {
                marks.push((x - 1.0, x + 1.0));
            }
        }
    }
    for b in layout.blocks.iter().filter(|b| crosses(&b.rect, y0, y1)) {
        marks.push((b.rect.x0 - 1.0, b.rect.x1 + 1.0));
    }
    marks.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut strips: Vec<(f32, f32)> = Vec::new();
    let mut at = x0;
    for (a, b) in marks {
        if a > at + NARROWEST {
            strips.push((at, a.min(x1)));
        }
        at = at.max(b);
        if at >= x1 {
            break;
        }
    }
    if x1 > at + NARROWEST {
        strips.push((at, x1));
    }
    // The strips at the ends lie in the margin: the table does not grow into it.
    let inner = |k: usize| strips[k].0 > x0 + 0.5 && strips[k].1 < x1 - 0.5;

    // What each strip is asked for, by the text on its left and on its right.
    let mut left_use = vec![0.0f32; strips.len()];
    let mut right_use = vec![0.0f32; strips.len()];
    let mut asked: Vec<(usize, Align, Option<usize>, Option<usize>)> = Vec::new();
    for w in wants {
        let Some(b) = layout.blocks.get(w.block) else {
            continue;
        };
        if !crosses(&b.rect, y0, y1) || b.rect.x0 < x0 || b.rect.x1 > x1 {
            continue;
        }
        // Only the strip that touches the text: one past a rule or a letter is not its to take.
        let right = strips
            .iter()
            .position(|s| s.0 >= b.rect.x1 - 1.5)
            .filter(|&k| strips[k].0 <= b.rect.x1 + 1.05);
        let left = strips
            .iter()
            .rposition(|s| s.1 <= b.rect.x0 + 1.5)
            .filter(|&k| strips[k].1 >= b.rect.x0 - 1.05);
        let align = b.align;
        match align {
            Align::Right => {
                if let Some(k) = left {
                    right_use[k] = right_use[k].max(w.more);
                }
            }
            Align::Center => {
                if let (Some(l), Some(r)) = (left, right) {
                    right_use[l] = right_use[l].max(w.more / 2.0);
                    left_use[r] = left_use[r].max(w.more / 2.0);
                }
            }
            Align::Left | Align::Justify => {
                if let Some(k) = right {
                    left_use[k] = left_use[k].max(w.more);
                }
            }
        }
        asked.push((w.block, align, left, right));
    }
    let width = |k: usize| strips[k].1 - strips[k].0;
    let used = |k: usize| left_use[k] + right_use[k];
    let free = |k: usize| (width(k) - GAP).max(0.0);
    let need: Vec<f32> = (0..strips.len())
        .map(|k| {
            if inner(k) {
                (used(k) - free(k)).max(0.0)
            } else {
                0.0
            }
        })
        .collect();
    let spare: Vec<f32> = (0..strips.len())
        .map(|k| {
            if inner(k) && need[k] == 0.0 {
                (free(k) - used(k)).max(0.0)
            } else {
                0.0
            }
        })
        .collect();
    let (needed, spared): (f32, f32) = (need.iter().sum(), spare.iter().sum());
    let given = needed.min(spared);
    if given < LEAST {
        return None;
    }
    // The changes, from left to right: room put in at a point, or a stretch left out.
    enum Op {
        Put(f32, f32),
        Out(f32, f32),
    }
    let mut ops: Vec<(f32, Op)> = Vec::new();
    let mut grown = vec![0.0f32; strips.len()];
    for k in 0..strips.len() {
        let (a, b) = strips[k];
        if need[k] > 0.0 {
            let d = need[k] * given / needed;
            grown[k] = d;
            let c = (a + b) / 2.0;
            ops.push((c, Op::Put(c, d)));
        } else if spare[k] > 0.0 {
            let d = spare[k] * given / spared;
            let (lo, hi) = (a + left_use[k] + GAP / 2.0, b - right_use[k] - GAP / 2.0);
            let m = (lo + hi) / 2.0;
            ops.push((m, Op::Out(m - d / 2.0, m + d / 2.0)));
        }
    }
    ops.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut pieces = Vec::new();
    let mut fillers = Vec::new();
    let (mut start, mut off) = (x0, 0.0f32);
    for (_, op) in ops {
        match op {
            Op::Put(c, d) => {
                pieces.push(Piece {
                    x0: start,
                    x1: c,
                    dx: off,
                });
                fillers.push(Filler {
                    from: (c - SLIVER, c),
                    to: (c + off, c + off + d),
                });
                off += d;
                start = c;
            }
            Op::Out(a, b) => {
                pieces.push(Piece {
                    x0: start,
                    x1: a,
                    dx: off,
                });
                off -= b - a;
                start = b;
            }
        }
    }
    pieces.push(Piece {
        x0: start,
        x1,
        dx: 0.0,
    });
    // Each block given room takes its part of what its strip has now.
    let share = |k: usize, mine: f32| -> f32 {
        let total = used(k);
        if total <= 0.0 || !inner(k) {
            return 0.0;
        }
        mine * ((free(k) + grown[k]) / total).min(1.0)
    };
    let room = asked
        .into_iter()
        .filter_map(|(block, align, left, right)| {
            let more = wants.iter().find(|w| w.block == block)?.more;
            let (l, r) = match align {
                Align::Right => (left.map_or(0.0, |k| share(k, more)), 0.0),
                Align::Center => (
                    left.map_or(0.0, |k| share(k, more / 2.0)),
                    right.map_or(0.0, |k| share(k, more / 2.0)),
                ),
                Align::Left | Align::Justify => (0.0, right.map_or(0.0, |k| share(k, more))),
            };
            (l + r > 0.0).then_some((block, l, r))
        })
        .collect();
    // The sides of its boxes: a rule is a box little wider than nothing, a frame a box with two sides.
    let rules = ink
        .boxes
        .iter()
        .filter(|b| crosses(b, y0, y1) && b.height() >= 6.0)
        .flat_map(|b| {
            [b.x0, b.x1].map(|x| Rect {
                x0: x - 0.3,
                x1: x + 0.3,
                ..*b
            })
        })
        .chain(
            // A rule drawn as a line, not a box.
            ink.solid
                .iter()
                .filter(|s| crosses(s, y0, y1) && s.width() <= 1.5 && s.height() >= 6.0)
                .copied(),
        )
        .filter(|r| inside(r.x0) && inside(r.x1))
        .collect();
    Some(Plan {
        rect: Rect { x0, y0, x1, y1 },
        core: *table,
        rules,
        pieces,
        fillers,
        room,
    })
}

impl Plan {
    /// Where a point of the original table goes across. A point in a stretch that is left out goes to where
    /// that stretch was.
    pub fn x(&self, x: f32) -> f32 {
        if x < self.rect.x0 || x > self.rect.x1 {
            return x;
        }
        for p in &self.pieces {
            if x <= p.x1 {
                // A point left out goes to where the next piece now begins.
                return x.max(p.x0) + p.dx;
            }
        }
        x
    }

    /// Keep the cutting within `body`, a box that goes down with the table in it: whether it holds the table, and
    /// all that moves of it.
    pub fn tighten(&mut self, body: &Rect) -> bool {
        let holds = body.x0 <= self.core.x0
            && body.x1 >= self.core.x1
            && body.y0 <= self.core.y0
            && body.y1 >= self.core.y1;
        let r = Rect {
            x0: self.rect.x0.max(body.x0),
            y0: self.rect.y0.max(body.y0),
            x1: self.rect.x1.min(body.x1),
            y1: self.rect.y1.min(body.y1),
        };
        let inside = |a: f32, b: f32| a >= r.x0 && b <= r.x1;
        let moving = self
            .pieces
            .iter()
            .filter(|p| p.dx.abs() > 0.01)
            .all(|p| inside(p.x0, p.x1))
            && self.fillers.iter().all(|f| inside(f.from.0, f.to.1));
        if !holds || !moving {
            return false;
        }
        self.rect = r;
        if let Some(first) = self.pieces.first_mut() {
            first.x0 = first.x0.max(r.x0);
        }
        if let Some(last) = self.pieces.last_mut() {
            last.x1 = last.x1.min(r.x1);
        }
        true
    }

    /// Whether a point lies in the table.
    pub fn holds(&self, x: f32, y: f32) -> bool {
        x >= self.rect.x0 && x <= self.rect.x1 && y >= self.rect.y0 && y <= self.rect.y1
    }

    /// The piece that holds a point of the original table.
    pub fn piece_at(&self, x: f32, y: f32) -> Option<usize> {
        if !self.holds(x, y) {
            return None;
        }
        self.pieces.iter().position(|p| x >= p.x0 && x < p.x1)
    }

    /// A box of the page where it is now: its sides go where their points go.
    pub fn rect(&self, r: &Rect) -> Rect {
        if !crosses(r, self.rect.y0, self.rect.y1) || r.x1 < self.rect.x0 || r.x0 > self.rect.x1 {
            return *r;
        }
        Rect {
            x0: self.x(r.x0),
            x1: self.x(r.x1),
            ..*r
        }
    }

    /// The layout as it is with the new widths: blocks moved with their piece, and those given room made wider.
    pub fn apply(&self, layout: &mut PageLayout) {
        for (i, b) in layout.blocks.iter_mut().enumerate() {
            let (cx, cy) = ((b.rect.x0 + b.rect.x1) / 2.0, (b.rect.y0 + b.rect.y1) / 2.0);
            if !self.holds(cx, cy) {
                continue;
            }
            b.rect = self.rect(&b.rect);
            for line in &mut b.lines {
                line.rect = self.rect(&line.rect);
            }
            if let Some(&(_, l, r)) = self.room.iter().find(|(k, _, _)| *k == i) {
                b.rect.x0 -= l;
                b.rect.x1 += r;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{TextBlock, TextLine, TextStyle};

    fn cell(id: usize, x0: f32, x1: f32, y: f32, align: Align) -> TextBlock {
        let rect = Rect {
            x0,
            y0: y,
            x1,
            y1: y + 10.0,
        };
        TextBlock {
            id: crate::layout::BlockId(format!("b{id}")),
            rect,
            lines: vec![TextLine {
                rect,
                text: "cell".into(),
                baseline: y + 8.0,
                spans: Vec::new(),
            }],
            style: TextStyle {
                font_name: None,
                font_size: 10.0,
                color: 0,
                bold: false,
                italic: false,
                serif: false,
                monospace: false,
                shift: 0,
            },
            align,
            protected: false,
            separate_lines: false,
            initial: None,
            inline: Vec::new(),
        }
    }

    /// A table of three rows: labels from 100 to 160 in a column that ends at a rule at 165, and figures set to the
    /// right, ending at 300, in a column from 165 to 305 with a rule at each side.
    fn table() -> (PageLayout, Ink) {
        let mut blocks = Vec::new();
        for (row, y) in [100.0, 120.0, 140.0].into_iter().enumerate() {
            blocks.push(cell(2 * row, 100.0, 160.0, y, Align::Left));
            blocks.push(cell(2 * row + 1, 270.0, 300.0, y, Align::Right));
        }
        let layout = PageLayout {
            page: 1,
            width: 612.0,
            height: 792.0,
            ocr: false,
            blocks,
        };
        let rule = |x: f32| Rect {
            x0: x,
            y0: 95.0,
            x1: x,
            y1: 155.0,
        };
        let ink = Ink {
            solid: Vec::new(),
            boxes: vec![rule(95.0), rule(165.0), rule(305.0)],
        };
        (layout, ink)
    }

    #[test]
    fn a_column_short_of_room_takes_it_from_one_with_room_to_spare() {
        let (layout, ink) = table();
        let plans = plan(
            &layout,
            &[Want {
                block: 0,
                more: 30.0,
            }],
            &ink,
        );
        assert_eq!(plans.len(), 1);
        let p = &plans[0];
        // The rule after the labels moves right by all they lack: the little room they had before it is the
        // least that is kept clear. The table ends where it did.
        let moved = p.x(165.0) - 165.0;
        assert!((moved - 30.0).abs() < 0.01, "{moved}");
        assert!((p.x(305.0) - 305.0).abs() < 0.01);
        assert!((p.x(300.0) - 300.0).abs() < 0.01);
        // The figures are set to the right and stay; the empty room before them gives what was taken.
        assert!((p.x(270.0) - 270.0).abs() < 0.01);
        // The labels may now reach as far as they need.
        let mut moved_layout = layout.clone();
        p.apply(&mut moved_layout);
        assert!(moved_layout.blocks[0].rect.x1 >= 160.0 + 30.0 - 0.01);
        assert_eq!(moved_layout.blocks[1].rect, layout.blocks[1].rect);
        // One sliver drawn wider fills the gap that opened.
        assert_eq!(p.fillers.len(), 1);
        let f = p.fillers[0];
        assert!((f.to.1 - f.to.0 - 30.0).abs() < 0.01);
    }

    #[test]
    fn nothing_moves_where_no_column_has_room_to_give() {
        let (mut layout, ink) = table();
        // The figures fill their column.
        for b in layout.blocks.iter_mut().filter(|b| b.align == Align::Right) {
            b.rect.x0 = 170.0;
        }
        assert!(
            plan(
                &layout,
                &[Want {
                    block: 0,
                    more: 30.0
                }],
                &ink
            )
            .is_empty()
        );
    }

    #[test]
    fn a_single_row_is_no_table() {
        let (mut layout, ink) = table();
        layout.blocks.truncate(2);
        assert!(
            plan(
                &layout,
                &[Want {
                    block: 0,
                    more: 30.0
                }],
                &ink
            )
            .is_empty()
        );
    }

    #[test]
    fn text_against_the_frame_is_given_no_room_beyond_it() {
        let (mut layout, ink) = table();
        // The figures run on to the frame, and a line of them is longer than it.
        for b in layout.blocks.iter_mut().filter(|b| b.align == Align::Right) {
            b.align = Align::Left;
            b.rect.x0 = 200.0;
            b.rect.x1 = 304.5;
        }
        let wants = [
            Want {
                block: 0,
                more: 30.0,
            },
            Want {
                block: 1,
                more: 20.0,
            },
        ];
        let plans = plan(&layout, &wants, &ink);
        assert_eq!(plans.len(), 1);
        let mut moved = layout.clone();
        plans[0].apply(&mut moved);
        assert!(
            moved.blocks[1].rect.x1 <= 305.0,
            "{:?}",
            moved.blocks[1].rect
        );
    }
}
