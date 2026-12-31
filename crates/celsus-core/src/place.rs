//! Placing the translations of one page.
//!
//! A translation is rarely as long as the text it replaces, so the blocks of a page cannot be fitted one by one:
//! a paragraph that grows by a line has to move the paragraphs under it, and it must stop at a picture, a table
//! rule or text that stays where it is. The page is solved as a whole:
//!
//! - Every block gets a frame: the horizontal span its lines may use. Running text keeps its measure. A heading,
//!   a label or a table cell may grow into the empty space beside it, up to the nearest text or drawing.
//! - Blocks under one another form chains. A block that grows pushes the blocks below it down, never up, and
//!   never past its floor: the next thing that cannot move, or the end of the text area.
//! - When a chain does not fit, its blocks go down a ladder of ever stronger measures: slightly narrower
//!   letters, tighter line spacing, less space between paragraphs, then smaller sizes down to a readable floor.
//!   Paragraphs of the same size on a page end up at the same step, so the page keeps an even look.
//! - The result is checked line by line. Text that would touch other text or a drawing is confined to the place
//!   of its original, and if it still does not fit there, the original stays and is reported.

use std::collections::HashMap;

use crate::fit::{self, Indent, Measure};
use crate::layout::{Align, BlockId, PageLayout, Rect, TextBlock, TextStyle};

/// Translations may shrink to this fraction of the original size,
pub const MIN_SCALE: f32 = 0.7;
/// and never below this size in points.
pub const MIN_SIZE: f32 = 6.0;

/// A translated block to place.
pub struct Item<'a> {
    pub block: &'a TextBlock,
    pub text: &'a str,
    pub measure: &'a dyn Measure,
    /// Text that is not translated (a bullet, a page number) but sits on the same row as translated text, and is
    /// drawn again only if that row has to move.
    pub companion: bool,
    /// The room a large initial takes, drawn by the caller: `text` is what follows it, and runs around it.
    pub initial: Option<Rect>,
    /// The translation must not go lower than its original did: what lies under it on the page is not known.
    /// So it is with text on a scanned page, where a figure is part of the picture and nothing says where.
    pub confined: bool,
    /// The translation stays within the box of its original, no wider and no lower: the ground past it is not
    /// the ground it stands on.
    pub boxed: bool,
    /// From where to where the lines go, when the mark drawn before the first line (see [`mark_beside`]) is
    /// drawn behind the block instead by the caller, for a language read the other way: from where the mark
    /// stood to short of where it stands now, by the room there was between the two.
    pub mark: Option<(f32, f32)>,
}

/// The mark drawn before the first line of `block` or after it, among the things `drawn` on the page: the dot
/// of a list, a box to tick. Small, level with the line, and no further from it than a few letters.
pub fn mark_beside<'r>(
    block: &TextBlock,
    drawn: impl IntoIterator<Item = &'r Rect>,
) -> Option<Rect> {
    let (r, size, first) = (&block.rect, block.style.font_size, block.lines.first()?);
    drawn.into_iter().copied().find(|o| {
        let middle = (o.y0 + o.y1) / 2.0;
        let gap = (r.x0 - o.x1).max(o.x0 - r.x1);
        o.width() > 0.5
            && o.height() > 0.5
            && o.width() <= size * 1.6
            && o.height() <= size * 1.3
            && middle > first.baseline - size * 0.95
            && middle < first.baseline + size * 0.3
            && gap > -0.5
            && gap < size * 3.0
    })
}

/// Whether the letters of `block` are mostly ones read from right to left; `None` where it has no letters.
pub fn reads_from_the_right(block: &TextBlock) -> Option<bool> {
    reads_rtl(block)
}

/// Whether the translation of `block` opens with a large initial again.
pub fn takes_initial(block: &TextBlock) -> bool {
    block.initial.is_some()
        && is_running(block)
        && matches!(block.align, Align::Left | Align::Justify)
}

/// Something on the page that is not text to translate: a drawing, a rule, a listing that stays as it is. It
/// keeps its shape. Text that grows above it may move it down as it is, with what stands inside it, as far as
/// there is room under it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Body {
    pub rect: Rect,
    /// Whether it can be taken out of its place at all.
    pub movable: bool,
}

/// Where everything ended up.
#[derive(Debug, Clone, PartialEq)]
pub struct Solved {
    /// One entry per item, `None` where the translation cannot be placed legibly and the original has to stay.
    pub placed: Vec<Option<Placed>>,
    /// How far down each body moved; less than nothing for one that went up.
    pub moved: Vec<f32>,
    /// For each item, how far the body it stands in took it down.
    pub carried: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub text: String,
    /// Left edge and baseline, in points from the top-left of the page.
    pub x: f32,
    pub baseline: f32,
    /// Width as drawn.
    pub width: f32,
    /// The width a justified line is stretched to.
    pub fill: Option<f32>,
    /// The line is set from the right, as Arabic is: what a justified line is stretched by is added at its
    /// left end.
    pub from_right: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub size: f32,
    /// Horizontal scaling of the letters, 1.0 for none.
    pub squeeze: f32,
    pub lines: Vec<Line>,
    /// How far the block moved down from where its original stood.
    pub shift: f32,
    /// The size the block needed by itself, before the others of its kind were brought to one size with it:
    /// smaller than the original where its own text is too long for its place.
    pub own: f32,
}

/// One rung of the ladder. Every rung takes at most as much room as the one before.
struct Step {
    squeeze: f32,
    /// Line spacing, as a fraction of the original's.
    lead: f32,
    scale: f32,
    /// Space kept between paragraphs, as a fraction of the original's.
    gap: f32,
}

const fn step(squeeze: f32, lead: f32, scale: f32, gap: f32) -> Step {
    Step {
        squeeze,
        lead,
        scale,
        gap,
    }
}

const LADDER: &[Step] = DEEP_LADDER.split_at(12).0;

/// The ladder with the rungs under it that a label of a few lines goes down when nothing else left room for it,
/// before its original is kept: on two lines at a small size it still reads better than text left untranslated.
const DEEP_LADDER: [Step; 15] = [
    step(1.0, 1.0, 1.0, 1.0),
    step(0.97, 1.0, 1.0, 1.0),
    step(0.95, 0.97, 1.0, 0.9),
    step(0.93, 0.95, 1.0, 0.8),
    step(0.93, 0.95, 0.96, 0.7),
    step(0.93, 0.94, 0.92, 0.6),
    step(0.93, 0.93, 0.88, 0.5),
    step(0.93, 0.93, 0.84, 0.5),
    step(0.93, 0.93, 0.80, 0.5),
    step(0.93, 0.93, 0.76, 0.5),
    step(0.93, 0.93, 0.72, 0.5),
    step(0.93, 0.93, MIN_SCALE, 0.5),
    step(0.92, 0.93, 0.64, 0.5),
    step(0.9, 0.93, 0.58, 0.5),
    step(0.88, 0.93, 0.52, 0.5),
];

/// What is tried to keep a single line on one line, and the entries of a list on one line each, before the text
/// is allowed to wrap: (squeeze, scale).
const ONE_LINE: &[(f32, f32)] = &[
    (1.0, 1.0),
    (0.97, 1.0),
    (0.94, 1.0),
    (0.91, 1.0),
    (0.91, 0.95),
    (0.91, 0.9),
    (0.91, 0.85),
];
const PER_ENTRY: &[(f32, f32)] = &[
    (1.0, 1.0),
    (0.97, 1.0),
    (0.94, 1.0),
    (0.92, 1.0),
    (0.92, 0.95),
    (0.92, 0.9),
    (0.92, 0.85),
    (0.92, 0.8),
    (0.92, 0.75),
    (0.92, MIN_SCALE),
];

/// What a label or the entries of a list try, on one line each, when nothing else left room for them, before
/// their original is kept: a smaller size reads better than text left untranslated. (squeeze, scale)
const LAST_RESORT: &[(f32, f32)] = &[(0.9, 0.66), (0.88, 0.62), (0.88, 0.58), (0.86, 0.55)];
/// No last resort goes under this size, in points.
const LAST_RESORT_SIZE: f32 = 4.5;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    /// One line: a heading, a label, a table cell.
    Single,
    /// Lines that are separate entries.
    Entries,
    /// A paragraph.
    Running,
    /// Not text: a body of the page, which only ever moves.
    Body,
}

#[derive(Clone)]
struct Shape {
    size: f32,
    squeeze: f32,
    leading: f32,
    /// Each line: its text, its indent, and how far it stays clear of the right edge.
    lines: Vec<(String, f32, f32)>,
    height: f32,
    /// The lines stand on the baselines of the original lines.
    own: bool,
    gap: f32,
    /// A word had to be broken in two to fit its line, and would fit whole at a size further down the ladder.
    cramped: bool,
}

struct Node {
    /// Nothing else left room for it: it may go down the rungs of the last resort.
    deep: bool,
    r: Rect,
    size0: f32,
    /// Baseline distance as a multiple of the size.
    ratio: f32,
    /// From the top of the block to its first baseline, and from its last baseline to its bottom.
    base_off: f32,
    desc_off: f32,
    indent: Indent,
    align: Align,
    kind: Kind,
    /// The span the lines may use.
    left: f32,
    right: f32,
    floor: f32,
    /// The floor is the end of the page's text area rather than something on the page.
    page_floor: bool,
    /// How high the block may go, when the text above it came out shorter than it was and the block is short
    /// of room: up to the nearest thing above it that stays, with the space that was between the two.
    ceiling: f32,
    /// A paragraph that follows another with less than a blank line between them: the two are one run of
    /// text. It keeps its distance to the paragraph above, wherever that ends, so that a paragraph that came
    /// out shorter leaves no hole in the middle of the text.
    follows: bool,
    /// Tied to something that stays in place.
    anchored: bool,
    /// Blocks directly above, with the space that was between the two.
    above: Vec<(usize, f32)>,
    row: usize,
    fixed: Option<Shape>,
    /// Things the text runs around: a picture or a large initial that reaches into the block from a side.
    around: Vec<Rect>,
}

impl Node {
    fn width(&self) -> f32 {
        (self.right - self.left).max(self.size0)
    }

    /// How far line `n` has to stay clear of the left and the right edge of the frame, for lines of `size`
    /// that are `leading` apart.
    fn insets(&self, n: usize, size: f32, leading: f32) -> (f32, f32) {
        if self.around.is_empty() {
            return (0.0, 0.0);
        }
        let baseline = self.r.y0 + self.base_off * size / self.size0 + leading * n as f32;
        let (y0, y1) = (baseline - size * 0.75, baseline + size * 0.25);
        let middle = (self.left + self.right) / 2.0;
        let gap = size * 0.4;
        let (mut left, mut right) = (0.0f32, 0.0f32);
        for o in self
            .around
            .iter()
            .filter(|o| o.y0 < y1 - 0.5 && o.y1 > y0 + 0.5)
        {
            if (o.x0 + o.x1) / 2.0 < middle {
                left = left.max(o.x1 + gap - self.left);
            } else {
                right = right.max(self.right - (o.x0 - gap));
            }
        }
        // Never so much that no room is left for words.
        let most = (self.width() - size * 4.0).max(0.0);
        (left.min(most), right.min((most - left).max(0.0)))
    }

    /// The horizontal span the block can ever cover.
    fn span(&self) -> (f32, f32) {
        (self.left.min(self.r.x0), self.right.max(self.r.x1))
    }
}

struct State {
    /// 0: free. 1: no wider than the original. 2: also no lower.
    restrict: Vec<u8>,
    kept: Vec<bool>,
    /// Labels and entries that found no room at any usual size: they are tried once more at the last resort
    /// sizes before their original is kept.
    small: Vec<bool>,
    /// Bodies that stay where they are.
    held: Vec<bool>,
    /// The bottom margin may be used further than usual.
    deep: bool,
    /// Pairs of blocks of which the second began on the last line of the first and now begins under it: the
    /// first came out longer, and its last line has no room left for the start of the other.
    apart: Vec<(usize, usize)>,
}

enum Change {
    Keep(usize),
    Restrict(usize),
    /// This body stays where it is.
    Hold(usize),
    /// The second block begins under the first, not on its last line.
    Apart(usize, usize),
    Deep,
}

/// A measure with horizontally scaled letters.
struct Squeezed<'a> {
    inner: &'a dyn Measure,
    by: f32,
}

impl Measure for Squeezed<'_> {
    fn width(&self, text: &str, size: f32) -> f32 {
        self.inner.width(text, size) * self.by
    }
    fn keeps_together(&self, style: usize) -> bool {
        self.inner.keeps_together(style)
    }
    fn ascent(&self) -> f32 {
        self.inner.ascent()
    }
    fn descent(&self) -> f32 {
        self.inner.descent()
    }
}

type ShapeCache = HashMap<(usize, usize, u32), Shape>;

/// Place `items` on the page. The result has one entry per item, `None` where the translation cannot be placed
/// legibly and the original has to stay.
pub fn solve(
    layout: &PageLayout,
    obstacles: &[Rect],
    items: &[Item],
    rtl: bool,
) -> Vec<Option<Placed>> {
    solve_among(layout, obstacles, &[], items, rtl).placed
}

/// Place `items` on a page whose `bodies` are known: what is on it besides the text to translate. A body that
/// can move makes room for the text above it by going down, before that text is made smaller.
pub fn solve_among(
    layout: &PageLayout,
    obstacles: &[Rect],
    bodies: &[Body],
    items: &[Item],
    rtl: bool,
) -> Solved {
    let n = items.len();
    let mut state = State {
        restrict: vec![0; n],
        kept: items
            .iter()
            .map(|it| {
                let s = it.block.style.font_size;
                it.block.lines.is_empty() || !(s > 0.0 && s < 2000.0) || it.text.trim().is_empty()
            })
            .collect(),
        small: vec![false; n],
        held: bodies.iter().map(|b| !b.movable).collect(),
        deep: false,
        apart: Vec::new(),
    };
    let mut cache = ShapeCache::new();
    // Every change confines or gives up one more block, holds one more body or sets one more pair apart, so this
    // ends.
    for _ in 0..n * 6 + bodies.len() + 8 {
        match attempt(layout, obstacles, bodies, items, rtl, &state, &mut cache) {
            Ok(solved) => return solved,
            Err(Change::Deep) => state.deep = true,
            Err(Change::Apart(a, b)) => state.apart.push((a, b)),
            Err(Change::Hold(b)) => state.held[b] = true,
            Err(Change::Keep(i)) => {
                if state.small[i] {
                    state.kept[i] = true;
                } else {
                    state.small[i] = true;
                    cache.retain(|k, _| k.0 != i);
                }
            }
            Err(Change::Restrict(i)) => {
                if state.restrict[i] >= 2 {
                    state.kept[i] = true;
                } else {
                    state.restrict[i] += 1;
                    cache.retain(|k, _| k.0 != i);
                }
            }
        }
    }
    Solved {
        placed: vec![None; n],
        moved: vec![0.0; bodies.len()],
        carried: vec![0.0; n],
    }
}

fn x_overlap(a: (f32, f32), b: (f32, f32)) -> bool {
    a.0 < b.1 - 0.5 && a.1 > b.0 + 0.5
}

/// Whether `o` lies under `r`: it starts in the lower half of `r` or below, and ends below it.
fn is_below(r: &Rect, o: &Rect) -> bool {
    o.y0 >= r.y0 + r.height() * 0.5 && o.y1 > r.y1
}

fn encloses(o: &Rect, r: &Rect) -> bool {
    o.x0 <= r.x0 + 0.5 && o.x1 >= r.x1 - 0.5 && o.y0 <= r.y0 + 0.5 && o.y1 >= r.y1 - 0.5
}

/// First-line and hanging indents of a block, measured from its left edge.
fn indent_of(block: &TextBlock) -> Indent {
    if block.lines.len() < 2 || !matches!(block.align, Align::Left | Align::Justify) {
        return Indent::default();
    }
    let size = block.style.font_size;
    let first = block.lines[0].rect.x0 - block.rect.x0;
    let mut rest: Vec<f32> = block.lines[1..]
        .iter()
        .map(|l| l.rect.x0 - block.rect.x0)
        .collect();
    rest.sort_by(f32::total_cmp);
    let rest = rest[rest.len() / 2];
    let keep = |v: f32| {
        if v > size * 0.4 && v < size * 6.0 {
            v
        } else {
            0.0
        }
    };
    Indent {
        first: keep(first),
        rest: keep(rest),
    }
}

fn is_running(b: &TextBlock) -> bool {
    !b.protected && b.lines.len() >= 2 && !b.keeps_lines()
}

/// The page as one attempt sees it.
struct Frame {
    /// A node for each item, then one for each body. `None` for what takes no part: a block that keeps its
    /// original, a body that stays where it is.
    nodes: Vec<Option<Node>>,
    /// For each item, the body it stands in and goes with.
    rides: Vec<Option<usize>>,
    /// For each obstacle, and for each block that stays as it is, the body it is part of and goes with.
    obstacle_of: Vec<Option<usize>>,
    block_of: HashMap<BlockId, usize>,
}

/// Whether `r` is part of the body in `outer`. A body is the box around ink as it was seen, to the pixel. What
/// the content says is there (a frame, a line of a label) is measured otherwise and may reach a little out of
/// that box. Nothing else on the page is this close to a body: it would have been seen as part of it.
pub(crate) fn within(outer: &Rect, r: &Rect) -> bool {
    const SLACK: f32 = 3.0;
    outer.x0 <= r.x0 + SLACK
        && outer.x1 >= r.x1 - SLACK
        && outer.y0 <= r.y0 + SLACK
        && outer.y1 >= r.y1 - SLACK
}

/// A body is not moved for less room than this under it.
const LEAST_ROOM: f32 = 3.0;

fn build(
    layout: &PageLayout,
    obstacles: &[Rect],
    bodies: &[Body],
    items: &[Item],
    rtl: bool,
    state: &State,
) -> Frame {
    let n = items.len();
    let live: HashMap<&BlockId, usize> = (0..n)
        .filter(|&i| !state.kept[i])
        .map(|i| (&items[i].block.id, i))
        .collect();
    // Text that stays where it is.
    let fixed: Vec<&TextBlock> = layout
        .blocks
        .iter()
        .filter(|b| !live.contains_key(&b.id))
        .collect();
    let running: Vec<Rect> = layout
        .blocks
        .iter()
        .filter(|b| is_running(b))
        .map(|b| b.rect)
        .collect();
    // Text that shows how wide its column is: two ragged lines do not.
    let measures: Vec<Rect> = layout
        .blocks
        .iter()
        .filter(|b| is_running(b) && (b.lines.len() >= 3 || b.align == Align::Justify))
        .map(|b| b.rect)
        .collect();
    let content_left = layout
        .blocks
        .iter()
        .map(|b| b.rect.x0)
        .fold(f32::MAX, f32::min);
    let content_right = layout
        .blocks
        .iter()
        .map(|b| b.rect.x1)
        .fold(f32::MIN, f32::max);
    // A page with little on it (a title, the last lines of a chapter) does not show how wide its text area is:
    // it is taken to have the margins of an ordinary page.
    let (content_left, content_right) = if content_right - content_left < layout.width * 0.5 {
        let margin = content_left
            .min(layout.width - content_right)
            .clamp(0.0, layout.width * 0.12);
        (
            content_left.min(margin),
            content_right.max(layout.width - margin),
        )
    } else {
        (content_left, content_right)
    };
    let content_top = layout
        .blocks
        .iter()
        .map(|b| b.rect.y0)
        .fold(f32::MAX, f32::min);
    let content_bottom = layout.blocks.iter().map(|b| b.rect.y1).fold(0.0, f32::max);
    // Where the text of the page begins, under its running head.
    let text_top = layout
        .blocks
        .iter()
        .filter(|b| b.rect.y1 >= layout.height * 0.08)
        .map(|b| b.rect.y0)
        .fold(f32::MAX, f32::min);
    // Where text may end: a little into the bottom margin of a full page, and on a page that ends early, as far
    // down as a full page would go.
    let margin = (layout.height - content_bottom).max(0.0);
    let page_bottom = {
        let into_margin = if state.deep {
            margin * 0.6
        } else {
            (margin * 0.35).min(28.0)
        };
        let full_page = layout.height - (content_top * 1.5).max(layout.height * 0.09);
        (content_bottom + into_margin).max(full_page)
    };
    // The bodies that may move: not held, not part of the head or foot of the page, clear of the text to be
    // placed (unless that text stands inside the body, and goes with it), and with room under them.
    let m = bodies.len();
    let area = |r: &Rect| r.width() * r.height();
    // A body inside the box of another is part of that one.
    let nested: Vec<Option<usize>> = (0..m)
        .map(|k| {
            (0..m).find(|&j| {
                j != k
                    && within(&bodies[j].rect, &bodies[k].rect)
                    && (area(&bodies[j].rect) > area(&bodies[k].rect) || j < k)
            })
        })
        .collect();
    let mut active: Vec<bool> = (0..m)
        .map(|k| {
            let r = &bodies[k].rect;
            !state.held[k]
                && nested[k].is_none()
                && r.y1 > layout.height * 0.08
                && r.y0 < layout.height * 0.9
                && live
                    .values()
                    .map(|&i| &items[i].block.rect)
                    .all(|t| !t.overlaps(r, 0.5) || within(r, t))
                // Nor does the mark of an item of a list go anywhere: the item stays beside its mark, so the
                // mark stays where it is, whatever the text over it does.
                && live
                    .values()
                    .all(|&i| mark_beside(items[i].block, [r]).is_none())
                // Nor is it cut out of something the content draws across it or around it: a tinted ground
                // too pale to be seen as ink, a frame it stands in.
                && obstacles
                    .iter()
                    .all(|o| !o.overlaps(r, 0.5) || within(r, o))
        })
        .collect();
    loop {
        let part_of = |r: &Rect| (0..m).find(|&k| active[k] && within(&bodies[k].rect, r));
        let mut room = vec![f32::MAX; m];
        for k in (0..m).filter(|&k| active[k]) {
            let r = &bodies[k].rect;
            let mut hard = page_bottom.max(r.y1);
            let under = |o: &Rect| is_below(r, o) && x_overlap((r.x0, r.x1), (o.x0, o.x1));
            for o in obstacles
                .iter()
                .filter(|o| part_of(o).is_none() && under(o))
            {
                hard = hard.min((o.y0 - 1.0).max(r.y1));
            }
            for f in fixed
                .iter()
                .filter(|f| part_of(&f.rect).is_none() && under(&f.rect))
            {
                hard = hard.min((f.rect.y0 - 0.5).max(r.y1));
            }
            for j in (0..m).filter(|&j| !active[j] && !nested[j].is_some_and(|o| active[o])) {
                if under(&bodies[j].rect) {
                    hard = hard.min((bodies[j].rect.y0 - 1.0).max(r.y1));
                }
            }
            room[k] = hard - r.y1;
        }
        // Bodies one under the other: the upper goes no further than the lower can.
        loop {
            let mut changed = false;
            for k in (0..m).filter(|&k| active[k]) {
                for j in (0..m).filter(|&j| j != k && active[j]) {
                    let (a, b) = (&bodies[k].rect, &bodies[j].rect);
                    if is_below(a, b)
                        && x_overlap((a.x0, a.x1), (b.x0, b.x1))
                        && room[j] < room[k] - 0.01
                    {
                        room[k] = room[j];
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        let stuck: Vec<usize> = (0..m)
            .filter(|&k| active[k] && room[k] < LEAST_ROOM)
            .collect();
        if stuck.is_empty() {
            break;
        }
        for k in stuck {
            active[k] = false;
        }
    }
    let part_of = |r: &Rect| (0..m).find(|&k| active[k] && within(&bodies[k].rect, r));
    let obstacle_of: Vec<Option<usize>> = obstacles.iter().map(&part_of).collect();
    let block_of: HashMap<BlockId, usize> = fixed
        .iter()
        .filter_map(|f| part_of(&f.rect).map(|k| (f.id.clone(), k)))
        .collect();
    let rides: Vec<Option<usize>> = items
        .iter()
        .enumerate()
        .map(|(i, it)| {
            if state.kept[i] {
                None
            } else {
                part_of(&it.block.rect)
            }
        })
        .collect();
    // The usual line spacing of multi-line text of a size, for a single line that has to wrap.
    let usual_ratio = |size: f32| -> f32 {
        let mut ratios: Vec<f32> = layout
            .blocks
            .iter()
            .filter(|b| b.lines.len() >= 2 && (b.style.font_size - size).abs() <= 0.5)
            .map(|b| {
                (b.lines.last().unwrap().baseline - b.lines[0].baseline)
                    / (b.lines.len() - 1) as f32
                    / b.style.font_size
            })
            .filter(|r| (0.9..=2.5).contains(r))
            .collect();
        ratios.sort_by(f32::total_cmp);
        ratios.get(ratios.len() / 2).copied().unwrap_or(1.2)
    };
    let first_baseline = |b: &TextBlock| b.lines[0].baseline;
    let same_row = |a: &TextBlock, b: &TextBlock| {
        a.lines.len() <= 3
            && b.lines.len() <= 3
            && (first_baseline(a) - first_baseline(b)).abs() <= 1.0
            && (a.rect.x1 <= b.rect.x0 + 1.0 || b.rect.x1 <= a.rect.x0 + 1.0)
    };

    // Text that turns round (from a language read from the left to one read from the right, or back) lines up on
    // the other side of its column.
    let mut turned = turned_edges(layout, items, rtl);
    // An item of a list stays beside its bullet, which is a drawing and does not change sides: its lines end
    // at the bullet as they did.
    let mut hugs = vec![false; n];
    if !rtl {
        for (i, it) in items.iter().enumerate() {
            let (line, size) = (&it.block.lines[0].rect, it.block.style.font_size);
            if turned[i].is_some()
                && obstacles.iter().any(|o| {
                    let y = (o.y0 + o.y1) / 2.0;
                    o.width() < size * 0.8
                        && o.height() < size * 0.8
                        && (-0.5..=size * 2.5).contains(&(o.x0 - line.x1))
                        && y > line.y0
                        && y < line.y1
                })
            {
                turned[i] = None;
                hugs[i] = true;
            }
        }
    }

    // Kind and alignment first: how far a block may grow sideways depends on which way its neighbours grow.
    let mut basics: Vec<Option<(Kind, Align)>> = vec![None; n];
    for (i, it) in items.iter().enumerate() {
        if state.kept[i] {
            continue;
        }
        let b = it.block;
        let r = &b.rect;
        let size = b.style.font_size;
        let kind = if b.lines.len() == 1 {
            Kind::Single
        } else if b.keeps_lines() {
            Kind::Entries
        } else {
            Kind::Running
        };
        let mut align = b.align;
        if it.companion {
            // A page number at the end of its row keeps its right edge.
            let row = || {
                layout
                    .blocks
                    .iter()
                    .filter(|o| o.id != b.id && same_row(o, b))
            };
            if row().any(|o| o.rect.x1 <= r.x0 + 1.0) && !row().any(|o| o.rect.x0 >= r.x1 - 1.0) {
                align = Align::Right;
            }
        } else if kind == Kind::Single {
            // One line says nothing about its alignment; its place in the column does.
            let column = running
                .iter()
                .filter(|c| c.x0 <= r.x0 + 0.5 && c.x1 >= r.x1 - 0.5)
                .fold(None, |u: Option<Rect>, c| {
                    Some(u.map_or(*c, |u| u.union(c)))
                });
            let (c0, c1) = column.map_or((0.0, layout.width), |c| (c.x0, c.x1));
            if ((r.x0 + r.x1) - (c0 + c1)).abs() / 2.0 < 1.5 && r.x0 - c0 > size * 1.5 {
                align = Align::Center;
            } else if column.is_some() && (r.x1 - c1).abs() < 1.0 && r.x0 - c0 > (c1 - c0) * 0.3 {
                align = Align::Right;
            }
        }
        if align == Align::Justify && kind != Kind::Running {
            align = Align::Left;
        }
        if (rtl && matches!(align, Align::Left | Align::Justify)) || hugs[i] {
            align = Align::Right;
        } else if !rtl && align == Align::Right && turned[i].is_some() {
            // Arabic set from the right is set from the left in a language read that way.
            align = Align::Left;
        }
        basics[i] = Some((kind, align));
    }

    let mut nodes: Vec<Option<Node>> = (0..n + m).map(|_| None).collect();
    for (i, it) in items.iter().enumerate() {
        let Some((kind, align)) = basics[i] else {
            continue;
        };
        let b = it.block;
        let r = b.rect;
        let ride = rides[i];
        let size0 = b.style.font_size;
        let gap = size0 * 0.5;

        // How far the lines may reach on each side.
        let (mut lim_l, mut lim_r) = (content_left, content_right);
        for o in obstacles.iter().filter(|o| encloses(o, &r)) {
            lim_r = lim_r.min(o.x1 - 2.0);
            lim_l = lim_l.max(o.x0 + 2.0);
        }
        let beside = |o: &Rect| o.y0 < r.y1 && o.y1 > r.y0;
        for o in obstacles.iter().filter(|o| beside(o)) {
            // The box of a line is the box of its font, which can reach past a rule its letters stop short
            // of: a rule standing near an edge of the line, not across its middle, is the edge of its cell.
            let rule = o.width() <= 1.5 && o.height() >= size0;
            if o.x0 >= r.x1 - 0.5 || (rule && o.x0 >= r.x1 - size0 * 0.6) {
                lim_r = lim_r.min(o.x0 - gap);
            } else if o.x1 <= r.x0 + 0.5 || (rule && o.x1 <= r.x0 + size0 * 0.6) {
                lim_l = lim_l.max(o.x1 + gap);
            }
        }
        for o in layout
            .blocks
            .iter()
            .filter(|o| o.id != b.id && beside(&o.rect))
        {
            // A neighbour that grows towards this block shares the space between the two.
            let grows = |toward_left: bool| {
                live.get(&o.id)
                    .and_then(|&j| basics[j])
                    .is_some_and(|(k, a)| {
                        k != Kind::Running
                            && (a == Align::Center
                                || a == if toward_left {
                                    Align::Right
                                } else {
                                    Align::Left
                                })
                    })
            };
            // A neighbour that keeps its lines stands beside this block with those of them that are level
            // with it: the second line of a label, centred under a longer first one, leaves more room than
            // the label's box says.
            let (near_x0, near_x1) = if o.keeps_lines() && o.lines.len() > 1 {
                let level = o
                    .lines
                    .iter()
                    .filter(|l| l.rect.y0 < r.y1 && l.rect.y1 > r.y0);
                let (x0, x1) = level.fold((f32::MAX, f32::MIN), |(x0, x1), l| {
                    (x0.min(l.rect.x0), x1.max(l.rect.x1))
                });
                if x0 > x1 {
                    continue;
                }
                (x0, x1)
            } else {
                (o.rect.x0, o.rect.x1)
            };
            if o.rect.x0 >= r.x1 - 0.5 {
                let mut lim = near_x0 - gap;
                if grows(true) {
                    lim = lim.min((r.x1 + near_x0 - gap) / 2.0);
                }
                lim_r = lim_r.min(lim);
            } else if o.rect.x1 <= r.x0 + 0.5 {
                let mut lim = near_x1 + gap;
                if grows(false) {
                    lim = lim.max((r.x0 + near_x1 + gap) / 2.0);
                }
                lim_l = lim_l.max(lim);
            }
        }
        let (mut lim_l, mut lim_r) = (lim_l.min(r.x0), lim_r.max(r.x1));
        if let Some(k) = ride {
            // Text inside a body stays inside it.
            lim_l = lim_l.max(bodies[k].rect.x0.min(r.x0));
            lim_r = lim_r.min(bodies[k].rect.x1.max(r.x1));
        }
        if state.restrict[i] >= 1 || it.boxed {
            (lim_l, lim_r) = (r.x0, r.x1);
        } else if kind == Kind::Running {
            // A paragraph keeps its measure. A ragged one may use the measure of the column it stands in.
            let column = running
                .iter()
                .filter(|c| {
                    c.x0 <= r.x0 + size0 * 3.0
                        && c.x1 >= r.x1
                        && c.x1 - r.x1 <= c.width() * 0.15
                        && c.x0 < r.x1
                })
                .map(|c| c.x1)
                .fold(r.x1, f32::max);
            lim_r = if align == Align::Left {
                lim_r.min(column)
            } else {
                r.x1
            };
            lim_l = r.x0;
        } else if align == Align::Left && !it.companion {
            // A heading inside a column of text does not run past the column.
            let column = measures
                .iter()
                .filter(|c| c.x0 <= r.x0 + size0 * 3.0 && c.x1 >= r.x1 - 0.5 && c.x0 < r.x1)
                .map(|c| c.x1)
                .fold(None, |m: Option<f32>, x| Some(m.map_or(x, |m| m.max(x))));
            if let Some(column) = column {
                lim_r = lim_r.min(column).max(r.x1);
            }
        }
        let edge = turned[i].filter(|_| state.restrict[i] == 0 && !it.boxed && !it.companion);
        let (left, right) = match align {
            Align::Left | Align::Justify => (edge.map_or(r.x0, |x| x.clamp(lim_l, r.x0)), lim_r),
            Align::Right => (lim_l, edge.map_or(r.x1, |x| x.clamp(r.x1, lim_r.max(r.x1)))),
            Align::Center => {
                let grow = (r.x0 - lim_l).min(lim_r - r.x1).max(0.0);
                (r.x0 - grow, r.x1 + grow)
            }
        };
        // A mark that goes behind the block takes there the room it had before it.
        let (left, right) = match it.mark {
            Some((from, to)) if align == Align::Right => (left.min(from), to.min(lim_r.max(r.x1))),
            _ => (left, right),
        };
        let span = (left.min(r.x0), right.max(r.x1));

        // The floor: the first thing below that does not move.
        let mut floor = page_bottom.max(r.y1);
        let mut page_floor = true;
        let mut lower = |y: f32, floor: &mut f32| {
            if y.max(r.y1) < *floor {
                *floor = y.max(r.y1);
                page_floor = false;
            }
        };
        // What is part of a body that moves is no floor to the text outside it: the body stands in the chain
        // of what is pushed down. To the text inside the body, only what is in there with it counts.
        for o in obstacles
            .iter()
            .enumerate()
            .filter(|(k, _)| obstacle_of[*k] == ride)
            .map(|(_, o)| o)
        {
            if encloses(o, &r) {
                lower(o.y1 - 2.0, &mut floor);
            } else if is_below(&r, o) && x_overlap(span, (o.x0, o.x1)) {
                lower(o.y0 - 1.0, &mut floor);
            }
        }
        for f in fixed
            .iter()
            .filter(|f| block_of.get(&f.id).copied() == ride)
        {
            if is_below(&r, &f.rect) && x_overlap(span, (f.rect.x0, f.rect.x1)) {
                lower(f.rect.y0 - 0.5, &mut floor);
            }
        }
        if let Some(k) = ride {
            lower(bodies[k].rect.y1, &mut floor);
        }
        // The ceiling: the same from above. Of the space over the block a line and a half is kept at most, as
        // it is between blocks. With nothing over it the block is the first of its column, and stays.
        let over = |o: &Rect| {
            o.y1 <= r.y0 + r.height() * 0.5 && o.y0 < r.y0 && x_overlap(span, (o.x0, o.x1))
        };
        let under = |y1: f32| y1 + (r.y0 - y1).clamp(0.0, size0 * 1.5);
        let mut ceiling = f32::MIN;
        for o in obstacles
            .iter()
            .enumerate()
            .filter(|(k, _)| obstacle_of[*k] == ride)
            .map(|(_, o)| o)
        {
            if encloses(o, &r) {
                ceiling = ceiling.max(o.y0 + 2.0);
            } else if over(o)
                && kind == Kind::Single
                && o.height() <= 1.5
                && r.y0 - o.y1 < size0 * 1.5
            {
                // A label under the rule of its cell: the room over it is the cell's, and a label that has to
                // go onto two lines takes it, as it takes the room under it, rather than stay untranslated.
                ceiling = ceiling.max(o.y1 + 1.0);
            } else if over(o) {
                ceiling = ceiling.max(under(o.y1));
            }
        }
        for f in fixed
            .iter()
            .filter(|f| block_of.get(&f.id).copied() == ride && over(&f.rect))
        {
            ceiling = ceiling.max(under(f.rect.y1));
        }
        // A body that stays is a ceiling too. One that moves stands in the chain, and the text under it
        // keeps its distance to it.
        for j in (0..m).filter(|&j| !active[j] && !nested[j].is_some_and(|o| active[o])) {
            if over(&bodies[j].rect) {
                ceiling = ceiling.max(under(bodies[j].rect.y1));
            }
        }
        if let Some(k) = ride {
            ceiling = ceiling.max(bodies[k].rect.y0);
        }
        // Running heads and feet stay where they are on every page.
        let mut anchored =
            b.lines.len() == 1 && (r.y0 > layout.height * 0.9 || r.y1 < layout.height * 0.08);
        anchored |= fixed
            .iter()
            .any(|f| block_of.get(&f.id).copied() == ride && same_row(f, b));
        // So is a mark drawn before its first line or after it: the dot of a list, a box to tick. It is not
        // text and stays where it is, and the line stays with it.
        let drawn = obstacles.iter().chain(bodies.iter().map(|body| &body.rect));
        anchored |= mark_beside(b, drawn).is_some();
        // And so is a cell of a table whose next column was read as one text of several lines: the cells
        // stand beside its lines, one each, and a cell that went onto a second line would stand on the row
        // under it.
        if b.lines.len() == 1 {
            let level = |o: &TextBlock, c: &TextBlock| {
                o.lines
                    .iter()
                    .any(|l| (l.baseline - c.lines[0].baseline).abs() < size0 * 0.3)
            };
            anchored |= layout.blocks.iter().any(|o| {
                o.id != b.id
                    && o.lines.len() >= 2
                    && (o.rect.x1 <= r.x0 || o.rect.x0 >= r.x1)
                    && level(o, b)
                    && layout.blocks.iter().any(|c| {
                        c.id != b.id
                            && c.id != o.id
                            && c.lines.len() == 1
                            && c.rect.x0 < r.x1
                            && c.rect.x1 > r.x0
                            && level(o, c)
                    })
            });
        }
        // A block that has to stay in its place does not go lower than its original did. It may still take the
        // empty room beside it, as any heading may.
        if state.restrict[i] >= 2 || it.confined || it.boxed {
            anchored = true;
            lower(r.y1 + size0 * 0.25, &mut floor);
        }

        // What the text runs around: something that reaches into the block from a side, and that none of the
        // original lines ran over (text on a tinted background does, and may again).
        let mut around: Vec<Rect> = Vec::new();
        let mut beside_picture = false;
        if kind == Kind::Running && matches!(align, Align::Left | Align::Justify) {
            let width = right - left;
            let ran_over = |o: &Rect| {
                b.lines
                    .iter()
                    .any(|l| core(l.rect.x0, l.rect.x1, l.baseline, size0).overlaps(o, 1.0))
            };
            let from_a_side = |o: &Rect| {
                (o.x0 <= left + width * 0.15 && o.x1 < left + width * 0.6)
                    || (o.x1 >= right - width * 0.15 && o.x0 > left + width * 0.4)
            };
            let drawings: Vec<&Rect> = obstacles
                .iter()
                .filter(|o| !encloses(o, &r) && o.width() > 3.0 && o.height() > 3.0)
                .collect();
            let texts = fixed.iter().map(|f| &f.rect);
            for o in drawings.iter().copied().chain(texts) {
                if o.overlaps(&r, 0.5) && from_a_side(o) && !ran_over(o) {
                    around.push(*o);
                }
            }
            beside_picture = !around.is_empty();
            // And what stands past the end of a line: a small picture set in the text after the last words
            // before it, or the text that goes on behind that picture. The line ends before it again.
            let past_the_end = |o: &Rect| {
                let mut level = b
                    .lines
                    .iter()
                    .filter(|l| {
                        let c = core(l.rect.x0, l.rect.x1, l.baseline, size0);
                        c.y0 < o.y1 - 1.0 && c.y1 > o.y0 + 1.0
                    })
                    .peekable();
                level.peek().is_some() && level.all(|l| l.rect.x1 <= o.x0 + 0.5)
            };
            let others = layout
                .blocks
                .iter()
                .filter(|o| o.id != b.id)
                .map(|o| &o.rect);
            for o in drawings.iter().copied().chain(others) {
                let known = around.iter().any(|a| a.x0 == o.x0 && a.y0 == o.y0);
                if o.overlaps(&r, 0.5) && !known && past_the_end(o) {
                    // To the edge of the block, so that it counts as standing on the right.
                    around.push(Rect {
                        x1: o.x1.max(right),
                        ..*o
                    });
                }
            }
            // The lines are worked out for where the block stands now.
            anchored |= !around.is_empty();
        }
        // An initial moves with its paragraph.
        around.extend(it.initial);

        let ratio = if b.lines.len() > 1 {
            let leading = (b.lines.last().unwrap().baseline - b.lines[0].baseline)
                / (b.lines.len() - 1) as f32;
            Some(leading / size0).filter(|r| (0.9..=2.5).contains(r))
        } else if kind == Kind::Single {
            // A label that has to go onto a second line is set close, as labels of two lines are: in its cell
            // the room is the cell's, not that of a paragraph.
            Some(usual_ratio(size0).min(1.15))
        } else {
            None
        }
        .unwrap_or_else(|| usual_ratio(size0));
        nodes[i] = Some(Node {
            deep: state.small[i] && b.lines.len() <= 4,
            r,
            size0,
            ratio,
            base_off: (b.lines[0].baseline - r.y0).clamp(0.0, size0 * 1.5),
            desc_off: (r.y1 - b.lines.last().unwrap().baseline).clamp(0.0, size0),
            // Lines set around something began where that left room, which says nothing about indents.
            indent: if rtl || turned[i].is_some() || beside_picture || it.initial.is_some() {
                Indent::default()
            } else {
                indent_of(b)
            },
            align,
            kind,
            left,
            right,
            floor,
            page_floor,
            ceiling,
            follows: false,
            anchored,
            above: Vec::new(),
            row: i,
            fixed: None,
            around,
        });
    }

    // The bodies that may move stand among the text: they are pushed down and push in turn, and never change.
    for k in (0..m).filter(|&k| active[k]) {
        let r = bodies[k].rect;
        let mut floor = page_bottom.max(r.y1);
        let mut page_floor = true;
        let mut lower = |y: f32| {
            if y.max(r.y1) < floor {
                floor = y.max(r.y1);
                page_floor = false;
            }
        };
        let under = |o: &Rect| is_below(&r, o) && x_overlap((r.x0, r.x1), (o.x0, o.x1));
        for (_, o) in obstacles
            .iter()
            .enumerate()
            .filter(|(j, o)| obstacle_of[*j].is_none() && under(o))
        {
            lower(o.y0 - 1.0);
        }
        for f in fixed
            .iter()
            .filter(|f| !block_of.contains_key(&f.id) && under(&f.rect))
        {
            lower(f.rect.y0 - 0.5);
        }
        for j in (0..m).filter(|&j| !active[j] && !nested[j].is_some_and(|o| active[o])) {
            if under(&bodies[j].rect) {
                lower(bodies[j].rect.y0 - 1.0);
            }
        }
        // How high it may go after text that came out shorter: not past what stays above it, and of the space
        // to that a line and a half is kept at most.
        let over = |o: &Rect| {
            o.y1 <= r.y0 + r.height() * 0.5 && o.y0 < r.y0 && x_overlap((r.x0, r.x1), (o.x0, o.x1))
        };
        let below = |y1: f32| y1 + (r.y0 - y1).clamp(0.0, 18.0);
        let mut ceiling = f32::MIN;
        for (_, o) in obstacles
            .iter()
            .enumerate()
            .filter(|(j, o)| obstacle_of[*j].is_none() && over(o))
        {
            ceiling = ceiling.max(below(o.y1));
        }
        for f in fixed
            .iter()
            .filter(|f| !block_of.contains_key(&f.id) && over(&f.rect))
        {
            ceiling = ceiling.max(below(f.rect.y1));
        }
        for j in (0..m).filter(|&j| !active[j] && !nested[j].is_some_and(|o| active[o])) {
            if over(&bodies[j].rect) {
                ceiling = ceiling.max(below(bodies[j].rect.y1));
            }
        }
        nodes[n + k] = Some(Node {
            deep: false,
            r,
            size0: 0.0,
            ratio: 1.0,
            base_off: 0.0,
            desc_off: 0.0,
            indent: Indent::default(),
            align: Align::Left,
            kind: Kind::Body,
            left: r.x0,
            right: r.x1,
            floor,
            page_floor,
            ceiling,
            follows: false,
            anchored: false,
            above: Vec::new(),
            row: n + k,
            fixed: Some(Shape {
                size: 0.0,
                squeeze: 1.0,
                leading: 0.0,
                lines: Vec::new(),
                height: r.height(),
                own: true,
                gap: 1.0,
                cramped: false,
            }),
            around: Vec::new(),
        });
    }

    // Who pushes whom: the blocks directly above each block, in its span. Text inside a body is pushed only
    // by the text in there with it.
    let ids: Vec<usize> = (0..n + m).filter(|&i| nodes[i].is_some()).collect();
    let node = |i: usize| nodes[i].as_ref().unwrap();
    let group = |i: usize| if i < n { rides[i] } else { None };
    let under = |a: usize, b: usize| {
        group(a) == group(b)
            && is_below(&node(a).r, &node(b).r)
            && x_overlap(node(a).span(), node(b).span())
    };
    let mut above: Vec<Vec<(usize, f32)>> = vec![Vec::new(); n + m];
    for &j in &ids {
        for &i in &ids {
            if i == j || !under(i, j) {
                continue;
            }
            let between = ids
                .iter()
                .any(|&m| m != i && m != j && under(i, m) && under(m, j));
            if !between {
                let gap = node(j).r.y0 - node(i).r.y1;
                let gap = if state.apart.contains(&(i, j)) {
                    gap.max(0.0)
                } else {
                    gap
                };
                above[j].push((i, gap));
            }
        }
    }
    // Rows: short pieces of text on one baseline (the cells of a table row, a bullet and its text) move together.
    let mut row: Vec<usize> = (0..n + m).collect();
    for (k, &i) in ids.iter().enumerate() {
        for &j in &ids[k + 1..] {
            if i < n && j < n && rides[i] == rides[j] && same_row(items[i].block, items[j].block) {
                let (a, b) = (row[i], row[j]);
                if a != b {
                    for r in row.iter_mut().filter(|r| **r == b) {
                        *r = a;
                    }
                }
            }
        }
    }
    let follows: Vec<bool> = (0..n + m)
        .map(|i| {
            let (Some(nd), [(a, gap)]) = (nodes[i].as_ref(), above[i].as_slice()) else {
                return false;
            };
            let over = node(*a);
            if nd.anchored || (i < n && rides[i].is_some()) {
                return false;
            }
            match (over.kind, nd.kind) {
                // A paragraph after a paragraph, with less than a blank line between them.
                (Kind::Running, Kind::Running) => {
                    (-0.5..=nd.size0 * 0.75).contains(gap)
                        && (nd.r.x0 - over.r.x0).abs() <= nd.size0 * 3.0
                }
                // A listing or a figure set into the text, no further from it than a line; and the text that
                // goes on after it, or the line that names it.
                (_, Kind::Body) => (0.0..=over.size0.max(10.0)).contains(gap),
                (Kind::Body, _) => (0.0..=nd.size0).contains(gap),
                _ => false,
            }
        })
        .collect();
    for &i in &ids {
        let nd = nodes[i].as_mut().unwrap();
        nd.follows = follows[i];
        nd.above = std::mem::take(&mut above[i]);
        nd.row = row[i];
        if nd.above.is_empty() && nd.ceiling == f32::MIN {
            nd.ceiling = nd.r.y0;
        }
        // Never into the margin over the text of the page.
        nd.ceiling = nd.ceiling.max(text_top).min(nd.r.y0);
    }
    // A line that still fits its place keeps it. A line of the running text is not made smaller for that: it
    // goes onto two lines as a paragraph would, and the text under it makes room.
    let lines = in_the_text(&nodes, items);
    for i in ids.into_iter().filter(|&i| i < n) {
        let nd = nodes[i].as_mut().unwrap();
        // Such a line ends where the paragraphs end, not at whatever stands beside them.
        if let Some(right) = lines[i] {
            nd.right = nd.right.min(right.max(nd.r.x1));
        }
        nd.fixed = fixed_shape(&items[i], nd, state.small[i], lines[i].is_some());
    }
    Frame {
        nodes,
        rides,
        obstacle_of,
        block_of,
    }
}

/// For every item whose translation is read the other way round than its source: the edge its lines begin at.
///
/// Labels that began at one edge end wherever each of them does. Set from the other side they would each begin
/// somewhere else: they begin together, at the far edge of the longest of them. In a table those are the
/// labels of its column, which stops short of the next one; elsewhere, whatever stands in the same column.
fn turned_edges(layout: &PageLayout, items: &[Item], rtl: bool) -> Vec<Option<f32>> {
    let blocks = &layout.blocks;
    // Everything as if the source were read from the left: the edge looked for is on the right.
    let forward = |r: &Rect| if rtl { (r.x0, r.x1) } else { (-r.x1, -r.x0) };
    let next: Vec<Option<f32>> = blocks
        .iter()
        .map(|a| {
            let (_, end) = forward(&a.rect);
            blocks
                .iter()
                .filter(|b| b.rect.y0 < a.rect.y1 && b.rect.y1 > a.rect.y0)
                .filter(|b| {
                    (b.lines[0].baseline - a.lines[0].baseline).abs() <= a.style.font_size * 0.5
                })
                .map(|b| forward(&b.rect).0)
                .filter(|x| *x >= end - 0.5)
                .min_by(f32::total_cmp)
        })
        .collect();
    items
        .iter()
        .map(|it| {
            let b = it.block;
            if reads_rtl(b)? == rtl {
                return None;
            }
            let (start, end) = forward(&b.rect);
            let in_row = blocks
                .iter()
                .position(|o| o.id == b.id)
                .is_some_and(|k| next[k].is_some());
            // The labels of the column: those that begin where this one does, one under the other without a
            // break of more than a few lines.
            let mut column: Vec<(&TextBlock, Option<f32>)> = blocks
                .iter()
                .zip(&next)
                .filter(|(o, next)| {
                    (forward(&o.rect).0 - start).abs() <= 1.0
                        && next.is_some() == in_row
                        && (o.style.font_size - b.style.font_size).abs() <= b.style.font_size * 0.6
                })
                .map(|(o, next)| (o, *next))
                .collect();
            column.sort_by(|x, y| x.0.rect.y0.total_cmp(&y.0.rect.y0));
            let at = column.iter().position(|(o, _)| o.id == b.id)?;
            let near =
                |x: &TextBlock, y: &TextBlock| y.rect.y0 - x.rect.y1 <= b.style.font_size * 4.0;
            let mut from = at;
            while from > 0 && near(column[from - 1].0, column[from].0) {
                from -= 1;
            }
            let mut to = at;
            while to + 1 < column.len() && near(column[to].0, column[to + 1].0) {
                to += 1;
            }
            let mut edge = end;
            let mut stop = f32::MAX;
            for (o, next) in &column[from..=to] {
                edge = edge.max(forward(&o.rect).1);
                if let Some(next) = next {
                    stop = stop.min(next - b.style.font_size * 0.5);
                }
            }
            let edge = edge.min(stop).max(end);
            Some(if rtl { edge } else { -edge })
        })
        .collect()
}

/// Whether the text of a block is read from right to left. `None` for a block without letters.
fn reads_rtl(b: &TextBlock) -> Option<bool> {
    let (mut rtl, mut ltr) = (0usize, 0usize);
    for c in b.lines.iter().flat_map(|l| l.text.chars()) {
        if crate::extract::is_rtl(c) {
            rtl += 1;
        } else if c.is_alphabetic() {
            ltr += 1;
        }
    }
    (rtl + ltr > 0).then_some(rtl > ltr)
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The entries of a list or table of contents, if the translation kept one per original line.
fn entries<'t>(item: &'t Item, node: &Node) -> Option<Vec<&'t str>> {
    let e: Vec<&str> = item
        .text
        .split('\n')
        .filter(|l| !l.trim().is_empty())
        .collect();
    (node.kind == Kind::Entries && e.len() == item.block.lines.len()).then_some(e)
}

/// The indent of each entry: where its original line began.
fn entry_indent(item: &Item, node: &Node, k: usize) -> f32 {
    if node.align == Align::Left {
        (item.block.lines[k].rect.x0 - node.r.x0).max(0.0)
    } else {
        0.0
    }
}

/// The rungs a block may go down.
fn ladder(node: &Node) -> &'static [Step] {
    if node.deep { &DEEP_LADDER } else { LADDER }
}

fn smallest(size0: f32) -> f32 {
    (size0 * MIN_SCALE).max(MIN_SIZE).min(size0)
}

/// The floor for a size tried at `scale`: the usual one, or for the last resort sizes a lower one.
fn floor_at(size0: f32, scale: f32) -> f32 {
    if scale >= MIN_SCALE {
        smallest(size0)
    } else {
        (size0 * scale).max(LAST_RESORT_SIZE).min(size0)
    }
}

/// A single line that still fits on one line, or entries that still fit on one line each: they keep the
/// baselines of the original and so need no room of their own.
fn fixed_shape(item: &Item, node: &Node, last_resort: bool, in_text: bool) -> Option<Shape> {
    let m = item.measure;
    let width = node.width();
    let shape = |lines: Vec<(String, f32, f32)>, squeeze: f32, size: f32| Shape {
        size,
        squeeze,
        leading: node.size0 * node.ratio,
        lines,
        height: node.r.height(),
        own: true,
        gap: 1.0,
        cramped: false,
    };
    match node.kind {
        Kind::Single => {
            let text = one_line(item.text);
            // A companion keeps its size, and so does a line of the running text.
            let tries = if item.companion || (in_text && !last_resort) {
                &ONE_LINE[..4]
            } else {
                ONE_LINE
            };
            let tries: Vec<(f32, f32)> = if last_resort && !item.companion {
                tries.iter().chain(LAST_RESORT).copied().collect()
            } else {
                tries.to_vec()
            };
            tries.iter().find_map(|&(squeeze, scale)| {
                let size = (node.size0 * scale).max(floor_at(node.size0, scale));
                (m.width(&text, size) * squeeze <= width + 0.05)
                    .then(|| shape(vec![(text.clone(), 0.0, 0.0)], squeeze, size))
            })
        }
        Kind::Entries => {
            let e = entries(item, node)?;
            let tries: Vec<(f32, f32)> = if last_resort {
                PER_ENTRY.iter().chain(LAST_RESORT).copied().collect()
            } else {
                PER_ENTRY.to_vec()
            };
            tries.iter().find_map(|&(squeeze, scale)| {
                let size = (node.size0 * scale).max(floor_at(node.size0, scale));
                let lines: Vec<(String, f32, f32)> = e
                    .iter()
                    .enumerate()
                    .map(|(k, t)| (one_line(t), entry_indent(item, node, k), 0.0))
                    .collect();
                lines
                    .iter()
                    .all(|(t, indent, _)| m.width(t, size) * squeeze <= width - indent + 0.05)
                    .then(|| shape(lines, squeeze, size))
            })
        }
        Kind::Running | Kind::Body => None,
    }
}

/// The lines and height of a block at one rung of the ladder.
fn shape_at(i: usize, item: &Item, node: &Node, level: usize, cache: &mut ShapeCache) -> Shape {
    if let Some(s) = &node.fixed {
        return s.clone();
    }
    let width = node.width();
    let key = (i, level, width.to_bits());
    if let Some(s) = cache.get(&key) {
        return s.clone();
    }
    let step = &ladder(node)[level];
    let size = (node.size0 * step.scale).max(floor_at(node.size0, step.scale));
    let m = Squeezed {
        inner: item.measure,
        by: step.squeeze,
    };
    let ratio = (node.ratio * step.lead).max(node.ratio.min(1.08));
    let leading = size * ratio;
    let lines: Vec<(String, f32, f32)> = if let Some(e) = entries(item, node) {
        // An entry too long for its line continues under itself, a little further in.
        let mut lines = Vec::new();
        for (k, entry) in e.iter().enumerate() {
            let own = entry_indent(item, node, k);
            let indent = Indent {
                first: own,
                rest: own + node.size0,
            };
            for (n, l) in fit::wrap_indented(entry, width, indent, size, &m)
                .into_iter()
                .enumerate()
            {
                lines.push((l, indent.of_line(n), 0.0));
            }
        }
        lines
    } else {
        let indent =
            if node.kind == Kind::Single || !matches!(node.align, Align::Left | Align::Justify) {
                Indent::default()
            } else {
                node.indent
            };
        let clear = |n: usize| node.insets(n, size, leading);
        let width_at = |n: usize| {
            let (l, r) = clear(n);
            width - indent.of_line(n) - l - r
        };
        fit::wrap_widths(item.text, &width_at, size, &m)
            .into_iter()
            .enumerate()
            .map(|(n, l)| (l, indent.of_line(n) + clear(n).0, clear(n).1))
            .collect()
    };
    // A word wider than a line is broken in two. That reads worse than a smaller size, as long as some rung
    // further down gives it a line of its own: a long address may not fit at any size, and is not worth the
    // smaller type.
    let room = width - node.indent.first.max(node.indent.rest);
    let last = &ladder(node)[ladder(node).len() - 1];
    let narrowest = Squeezed {
        inner: item.measure,
        by: last.squeeze,
    };
    let cramped = level + 1 < ladder(node).len()
        && item.text.split_whitespace().any(|word| {
            m.width(word, size) > room + 0.05
                && narrowest.width(word, floor_at(node.size0, last.scale)) <= room + 0.05
        });
    let scale = size / node.size0;
    let shape = Shape {
        height: (node.base_off + node.desc_off) * scale
            + leading * lines.len().saturating_sub(1) as f32,
        size,
        squeeze: step.squeeze,
        leading,
        lines,
        own: false,
        gap: step.gap,
        cramped,
    };
    cache.insert(key, shape.clone());
    shape
}

/// The top of every block once the blocks above have taken their room, and for each block that moved, the block
/// that moved it.
///
/// A block starts out from where its original stood, or up to `lift` higher where it has been allowed to go up,
/// and never over its ceiling.
fn push_down(
    nodes: &[Option<Node>],
    shapes: &[Option<Shape>],
    lift: &[f32],
) -> (Vec<f32>, Vec<Option<usize>>) {
    let n = nodes.len();
    let mut order: Vec<usize> = (0..n).filter(|&i| nodes[i].is_some()).collect();
    order.sort_by(|&a, &b| {
        let (a, b) = (nodes[a].as_ref().unwrap(), nodes[b].as_ref().unwrap());
        a.r.y0.total_cmp(&b.r.y0)
    });
    let mut top: Vec<f32> = nodes
        .iter()
        .zip(lift)
        .map(|(nd, lift)| {
            nd.as_ref()
                .map_or(0.0, |nd| (nd.r.y0 - lift).max(nd.ceiling.min(nd.r.y0)))
        })
        .collect();
    let mut pusher: Vec<Option<usize>> = vec![None; n];
    for _ in 0..24 {
        let mut changed = false;
        for &i in &order {
            let nd = nodes[i].as_ref().unwrap();
            let shape = shapes[i].as_ref().unwrap();
            for &(a, gap) in &nd.above {
                let bottom = top[a] + shapes[a].as_ref().unwrap().height;
                // Ordinary paragraph spacing is kept (less of it on the lower rungs). Wide white space, above a
                // heading for one, is room to grow into.
                // Bodies under one another keep their distance. Above a body, as above text, no more is kept
                // than a line and a half of the text that pushes.
                let pushes = nodes[a].as_ref().unwrap();
                let keep = if gap <= 0.0 || (nd.kind == Kind::Body && pushes.kind == Kind::Body) {
                    gap
                } else if nd.kind == Kind::Body {
                    gap.min(pushes.size0 * 1.5)
                } else {
                    gap.min(nd.size0 * 1.5) * shape.gap
                };
                if bottom + keep > top[i] + 0.01 {
                    top[i] = bottom + keep;
                    pusher[i] = Some(a);
                    changed = true;
                }
            }
        }
        for &i in &order {
            let row = nodes[i].as_ref().unwrap().row;
            let lead = order
                .iter()
                .copied()
                .filter(|&j| nodes[j].as_ref().unwrap().row == row)
                .max_by(|&a, &b| {
                    let shift = |k: usize| top[k] - nodes[k].as_ref().unwrap().r.y0;
                    shift(a).total_cmp(&shift(b))
                })
                .unwrap();
            let shift = top[lead] - nodes[lead].as_ref().unwrap().r.y0;
            let mine = nodes[i].as_ref().unwrap().r.y0 + shift;
            // A row goes down as one. A cell of it that went up into its own room (a label on two lines
            // now) stays there while the row stands where it stood.
            if lead != i && shift > 0.01 && mine > top[i] + 0.01 {
                top[i] = mine;
                pusher[i] = Some(lead);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    (top, pusher)
}

/// The shape of a node: a body has the one it always has, text the one of its rung.
fn shape_of(i: usize, items: &[Item], node: &Node, level: usize, cache: &mut ShapeCache) -> Shape {
    match &node.fixed {
        Some(s) => s.clone(),
        None => shape_at(i, &items[i], node, level, cache),
    }
}

fn attempt(
    layout: &PageLayout,
    obstacles: &[Rect],
    bodies: &[Body],
    items: &[Item],
    rtl: bool,
    state: &State,
    cache: &mut ShapeCache,
) -> Result<Solved, Change> {
    let (n, m) = (items.len(), bodies.len());
    let frame = build(layout, obstacles, bodies, items, rtl, state);
    let nodes = &frame.nodes;
    let node = |i: usize| nodes[i].as_ref().unwrap();
    let ids: Vec<usize> = (0..n + m).filter(|&i| nodes[i].is_some()).collect();
    // A companion that cannot be drawn on its line stays as it is, and holds its row in place.
    if let Some(&i) = ids
        .iter()
        .find(|&&i| i < n && items[i].companion && node(i).fixed.is_none())
    {
        return Err(Change::Keep(i));
    }

    let mut level = vec![0usize; n + m];
    // How far each block may go up from its place, and how often that was tried. A paragraph that follows
    // another goes wherever that one ends.
    let mut lift: Vec<f32> = nodes
        .iter()
        .map(|nd| match nd {
            Some(nd) if nd.follows => f32::INFINITY,
            _ => 0.0,
        })
        .collect();
    let mut lifts = 0usize;
    let mut evened = false;
    // The rung each block stood on when the page first fitted, before any was moved for the sake of others.
    let mut own: Option<Vec<usize>> = None;
    let (shapes, top) = loop {
        let mut shapes: Vec<Option<Shape>> = (0..n + m)
            .map(|i| {
                nodes[i]
                    .as_ref()
                    .map(|nd| shape_of(i, items, nd, level[i], cache))
            })
            .collect();
        if let Some(i) = (0..n).find(|&i| {
            shapes[i].as_ref().is_some_and(|s| s.cramped) && level[i] + 1 < ladder(node(i)).len()
        }) {
            level[i] += 1;
            continue;
        }
        let (top, pusher) = push_down(nodes, &shapes, &lift);
        let height = |i: usize| shapes[i].as_ref().unwrap().height;
        // The first block, from the top, that ends below its floor or left a place it is tied to.
        let mut order = ids.clone();
        order.sort_by(|&a, &b| top[a].total_cmp(&top[b]));
        let violation = order.iter().copied().find_map(|i| {
            let nd = node(i);
            if nd.anchored && top[i] > nd.r.y0 + 0.3 {
                Some((i, false))
            } else if top[i] + height(i) > nd.floor + 0.3 {
                Some((i, true))
            } else {
                None
            }
        });
        let Some((v, bottom)) = violation else {
            if !evened {
                evened = true;
                own = Some(level.clone());
                if even_out(nodes, items, &mut level) {
                    continue;
                }
            }
            even_columns(nodes, items, &mut shapes);
            break (shapes, top);
        };
        // The blocks that brought it there: itself and whatever pushed it, up the chain.
        let mut chain = Vec::new();
        let mut next = if bottom { Some(v) } else { pusher[v] };
        while let Some(i) = next {
            if chain.contains(&i) {
                break;
            }
            chain.push(i);
            next = pusher[i];
        }
        // Room first. Where the text above came out shorter than its original, it left room: the blocks that
        // are short of room go up into it, as far as they are short, before any of them is made smaller.
        let short = |top: &[f32]| {
            if bottom {
                top[v] + height(v) - node(v).floor
            } else {
                top[v] - node(v).r.y0
            }
        };
        // Text inside a body rises only inside it: a label of a shaded cell, whose ceiling is the cell's top.
        let rises = |i: usize| {
            i >= n
                || (!node(i).anchored && (frame.rides[i].is_none() || node(i).kind == Kind::Single))
        };
        if lifts < ids.len() * 4 && chain.iter().any(|&i| rises(i)) {
            let mut higher = lift.clone();
            for &i in chain.iter().filter(|&&i| rises(i)) {
                higher[i] += short(&top);
            }
            let (raised, _) = push_down(nodes, &shapes, &higher);
            if short(&raised) < short(&top) - 0.05 {
                lift = higher;
                lifts += 1;
                continue;
            }
        }
        // Take the block that has given the least so far one rung down, to the next rung that gains room.
        let mut best: Option<(usize, usize)> = None;
        for &i in &chain {
            if node(i).fixed.is_some() {
                continue;
            }
            let now = height(i);
            let Some(to) = (level[i] + 1..ladder(node(i)).len())
                .find(|&l| shape_at(i, &items[i], node(i), l, cache).height < now - 0.05)
            else {
                continue;
            };
            let lines = |k: usize| shapes[k].as_ref().unwrap().lines.len();
            if best.is_none_or(|(b, _)| (level[i], lines(b)) < (level[b], lines(i))) {
                best = Some((i, to));
            }
        }
        match best {
            Some((i, to)) => level[i] = to,
            None if bottom && node(v).page_floor && !state.deep => return Err(Change::Deep),
            None => {
                // Nothing left to give: the block that grew the most keeps its original.
                let grown = |i: usize| height(i) - node(i).r.height();
                let victim = chain
                    .iter()
                    .copied()
                    .filter(|&i| i < n)
                    .max_by(|&a, &b| grown(a).total_cmp(&grown(b)));
                return Err(match victim {
                    Some(i) => Change::Keep(i),
                    None if v >= n => Change::Hold(v - n),
                    None => Change::Keep(v),
                });
            }
        }
    };

    // Where every line ends up. Text inside a body goes down with it.
    let moved: Vec<f32> = (0..m)
        .map(|k| nodes[n + k].as_ref().map_or(0.0, |nd| top[n + k] - nd.r.y0))
        .collect();
    let mut placed: Vec<Option<Placed>> = vec![None; n];
    for &i in ids.iter().filter(|&&i| i < n) {
        let (nd, shape) = (node(i), shapes[i].as_ref().unwrap());
        let b = items[i].block;
        let top = top[i] + frame.rides[i].map_or(0.0, |k| moved[k]);
        let shift = top - nd.r.y0;
        let width = nd.width();
        let last = shape.lines.len().saturating_sub(1);
        let lines = shape
            .lines
            .iter()
            .enumerate()
            .map(|(k, (text, indent, clear))| {
                let w = items[i].measure.width(text, shape.size) * shape.squeeze;
                let baseline = if shape.own {
                    b.lines[k.min(b.lines.len() - 1)].baseline + shift
                } else {
                    top + nd.base_off * shape.size / nd.size0 + shape.leading * k as f32
                };
                // A justified paragraph written in a language read from the right is justified there too:
                // its lines begin at the right edge and reach the left one.
                let spread = nd.align == Align::Right
                    && b.align == Align::Justify
                    && nd.kind == Kind::Running;
                let x = match nd.align {
                    Align::Left | Align::Justify => nd.left + indent,
                    Align::Center => (nd.left + nd.right - w) / 2.0,
                    // (What a line keeps clear of at the left is its indent here, at the right its `clear`.)
                    Align::Right => nd.right - clear - w,
                };
                Line {
                    text: text.clone(),
                    x,
                    baseline,
                    width: w,
                    fill: ((nd.align == Align::Justify || spread) && k < last)
                        .then_some(width - indent - clear),
                    from_right: spread,
                }
            })
            .collect();
        let alone = own
            .as_ref()
            .map_or(shape.size, |own| shape_of(i, items, nd, own[i], cache).size);
        placed[i] = Some(Placed {
            size: shape.size,
            squeeze: shape.squeeze,
            lines,
            shift,
            own: alone.max(shape.size),
        });
    }
    match conflict(
        layout, obstacles, bodies, items, &placed, &moved, &frame, state,
    ) {
        Some(change) => Err(change),
        None => Ok(Solved {
            carried: (0..n)
                .map(|i| frame.rides[i].map_or(0.0, |k| moved[k]))
                .collect(),
            placed,
            moved,
        }),
    }
}

/// Whether two blocks are set in one type: of one size and one style.
fn alike(p: &Node, s: &TextStyle, q: &Node, t: &TextStyle) -> bool {
    (p.size0 - q.size0).abs() < 0.25 && s.bold == t.bold && s.italic == t.italic
}

/// The single lines that read as part of the running text: a paragraph of one line among paragraphs, the item
/// of a list that takes one line where others take two. Such a line stands alone on its baseline, right over
/// or under a paragraph in the same type that begins or ends where it does, or over or under another such
/// line. For each such line, how far to the right the paragraphs it stands among may reach.
fn in_the_text(nodes: &[Option<Node>], items: &[Item]) -> Vec<Option<f32>> {
    let n = items.len();
    let mut in_row = std::collections::HashMap::new();
    for (i, nd) in nodes.iter().enumerate().take(n) {
        if let Some(nd) = nd.as_ref().filter(|_| !items[i].companion) {
            *in_row.entry(nd.row).or_insert(0usize) += 1;
        }
    }
    let alone = |i: usize| {
        nodes[i].as_ref().is_some_and(|nd| {
            nd.kind == Kind::Single && !items[i].companion && in_row[&nd.row] == 1
        })
    };
    // The pairs of blocks that stand right under one another in the same type, on one edge.
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for (j, nd) in nodes.iter().enumerate().take(n) {
        let Some(nd) = nd else { continue };
        for &(i, gap) in nd.above.iter().filter(|(i, _)| *i < n) {
            let over = nodes[i].as_ref().unwrap();
            let edge = (nd.r.x0 - over.r.x0).abs() < 1.5 || (nd.r.x1 - over.r.x1).abs() < 1.5;
            // The items of a list are set in from the paragraph over them, and those of a list within the
            // list further in.
            let inset = (nd.r.x0 - over.r.x0).abs() <= nd.size0 * 4.0
                && nd.align == Align::Left
                && over.align == Align::Left;
            if (edge || inset)
                && gap <= nd.size0 * 1.5
                && alike(nd, &items[j].block.style, over, &items[i].block.style)
            {
                pairs.push((i, j));
            }
        }
    }
    let mut part: Vec<Option<f32>> = (0..n)
        .map(|i| {
            nodes[i]
                .as_ref()
                .filter(|nd| nd.kind == Kind::Running)
                .map(|nd| nd.right)
        })
        .collect();
    loop {
        let mut grew = false;
        for &(a, b) in &pairs {
            for (x, y) in [(a, b), (b, a)] {
                if part[x].is_some() && part[y].is_none() && alone(y) {
                    part[y] = part[x];
                    grew = true;
                }
            }
        }
        if !grew {
            break;
        }
    }
    (0..n).map(|i| part[i].filter(|_| alone(i))).collect()
}

/// The first rung of the ladder that sets text no larger than `scale` of its size.
fn rung_for(scale: f32) -> usize {
    LADDER
        .iter()
        .position(|s| s.scale <= scale + 0.005)
        .unwrap_or(LADDER.len() - 1)
}

/// Bring the paragraphs of one size to the same rung, so a page does not mix sizes that were one size. A few
/// paragraphs that had to go far down the ladder do not drag the others along. The single lines among them
/// count as paragraphs: one that had to become smaller takes the paragraphs with it. Returns whether anything
/// changed.
fn even_out(nodes: &[Option<Node>], items: &[Item], level: &mut [usize]) -> bool {
    // The rung where sizes fall under 85%.
    let far = LADDER
        .iter()
        .position(|s| s.scale < 0.85)
        .unwrap_or(LADDER.len());
    let lines: Vec<bool> = in_the_text(nodes, items)
        .iter()
        .map(Option::is_some)
        .collect();
    // The rung each member stands on; a line that keeps its place stands on the rung of its size and is not
    // moved from here.
    let rung = |level: &[usize], i: usize| match nodes[i].as_ref().and_then(|nd| nd.fixed.as_ref())
    {
        Some(shape) => rung_for(shape.size / nodes[i].as_ref().unwrap().size0),
        None => level[i],
    };
    let mut classes: std::collections::BTreeMap<(u32, bool, bool), Vec<usize>> = Default::default();
    for (i, nd) in nodes.iter().enumerate() {
        let Some(nd) = nd else { continue };
        let member = match nd.kind {
            Kind::Running => nd.fixed.is_none(),
            Kind::Single => lines.get(i).copied().unwrap_or(false),
            Kind::Entries | Kind::Body => false,
        };
        if member {
            let s = &items[i].block.style;
            classes
                .entry(((nd.size0 * 4.0).round() as u32, s.bold, s.italic))
                .or_default()
                .push(i);
        }
    }
    let mut changed = false;
    for members in classes.values() {
        let weight = |i: usize| items[i].block.lines.len();
        let total: usize = members.iter().map(|&i| weight(i)).sum();
        let deep: usize = members
            .iter()
            .filter(|&&i| rung(level, i) >= far)
            .map(|&i| weight(i))
            .sum();
        let target = members
            .iter()
            .map(|&i| rung(level, i))
            .filter(|&l| l < far || deep * 4 >= total)
            .max()
            .unwrap_or(0);
        for &i in members {
            let Some(nd) = nodes[i].as_ref().filter(|nd| nd.fixed.is_none()) else {
                continue;
            };
            // No further down than its own ladder goes: the last rungs are only there for labels.
            let target = target.min(ladder(nd).len() - 1);
            if level[i] < target {
                level[i] = target;
                changed = true;
            }
        }
    }
    changed
}

/// A cell set smaller than this, against its size, is far smaller than the others of its table.
const FAR_SMALLER: f32 = 0.895;

/// Lines that keep their place, of one size and style, that belong together: the cells of a table, which stand
/// one under the other on one edge or beside one another on one baseline; a column of labels. Each found its
/// own size, the longer translations a smaller one; they are all set in the smallest, so that what was one
/// size stays one size. A few that had to become much smaller do not drag the others down. Smaller text on
/// the same baseline takes no more room, so nothing else has to change. The single lines among the paragraphs
/// of a text go by those paragraphs.
fn even_columns(nodes: &[Option<Node>], items: &[Item], shapes: &mut [Option<Shape>]) {
    let lines: Vec<bool> = in_the_text(nodes, items)
        .iter()
        .map(Option::is_some)
        .collect();
    let scale = |shapes: &[Option<Shape>], i: usize| {
        shapes[i].as_ref().unwrap().size / nodes[i].as_ref().unwrap().size0
    };
    let cells: Vec<usize> = (0..items.len())
        .filter(|&i| {
            let Some(nd) = &nodes[i] else { return false };
            let kept = shapes[i].as_ref().is_some_and(|s| s.own);
            matches!(nd.kind, Kind::Single | Kind::Entries)
                && !items[i].companion
                && !lines[i]
                && kept
        })
        .collect();
    // One table or column: of one size and style, and on one edge (left, right or middle) or one baseline with
    // another of it.
    let mut root: Vec<usize> = (0..cells.len()).collect();
    fn find(root: &mut [usize], k: usize) -> usize {
        let mut k = k;
        while root[k] != k {
            root[k] = root[root[k]];
            k = root[k];
        }
        k
    }
    for a in 0..cells.len() {
        for b in a + 1..cells.len() {
            let (i, j) = (cells[a], cells[b]);
            let (p, q) = (nodes[i].as_ref().unwrap(), nodes[j].as_ref().unwrap());
            let edge = (p.r.x0 - q.r.x0).abs() < 1.5
                || (p.r.x1 - q.r.x1).abs() < 1.5
                || ((p.r.x0 + p.r.x1) - (q.r.x0 + q.r.x1)).abs() < 3.0;
            // Under one another with no more than a row's height between them: what shares a margin with a
            // table further down the page is not of that table.
            let apart = (q.r.y0 - p.r.y1).max(p.r.y0 - q.r.y1);
            let joined = (edge && apart <= p.size0 * 3.0) || p.row == q.row;
            if joined && alike(p, &items[i].block.style, q, &items[j].block.style) {
                let (ra, rb) = (find(&mut root, a), find(&mut root, b));
                root[ra] = rb;
            }
        }
    }
    let mut classes: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    for (a, &cell) in cells.iter().enumerate() {
        let r = find(&mut root, a);
        classes.entry(r).or_default().push(cell);
    }
    for members in classes.values().filter(|m| m.len() >= 3) {
        // What stands beside these in a table and is not translated, its figures, keeps its size: a little
        // smaller than that does not show, much smaller does.
        let deep = members
            .iter()
            .filter(|&&i| scale(shapes, i) < FAR_SMALLER)
            .count();
        let target = members
            .iter()
            .map(|&i| scale(shapes, i))
            .filter(|&s| s >= FAR_SMALLER || deep * 4 >= members.len())
            .fold(f32::INFINITY, f32::min);
        if !target.is_finite() {
            continue;
        }
        for &i in members {
            let size0 = nodes[i].as_ref().unwrap().size0;
            let shape = shapes[i].as_mut().unwrap();
            if shape.size > size0 * target + 0.01 {
                shape.size = size0 * target;
            }
        }
    }
    // A line among paragraphs is no larger than the paragraphs came out: those of its type that did not have
    // to go far down. Nor are a paragraph of one line on their edge, and the items of a list set in from them,
    // whatever their weight and however many lines they take: a list is not larger than the text it stands
    // in. The cells of a table and the lines
    // of a heading are not of that text, and keep the size they found.
    type Type = (u32, bool, bool);
    let mut in_row = std::collections::HashMap::new();
    for (i, nd) in nodes.iter().enumerate().take(items.len()) {
        if let Some(nd) = nd.as_ref().filter(|_| !items[i].companion) {
            *in_row.entry(nd.row).or_insert(0usize) += 1;
        }
    }
    let mut text: std::collections::BTreeMap<Type, f32> = Default::default();
    // By size alone: the smallest, how many lines there are, and the columns.
    type Body = (f32, usize, Vec<(f32, f32)>);
    let mut body: std::collections::BTreeMap<u32, Body> = Default::default();
    for (i, nd) in nodes.iter().enumerate().take(items.len()) {
        let Some(nd) = nd.as_ref().filter(|nd| nd.kind == Kind::Running) else {
            continue;
        };
        let s = &items[i].block.style;
        let now = scale(shapes, i);
        if now >= 0.85 {
            let size = (nd.size0 * 4.0).round() as u32;
            let least = text.entry((size, s.bold, s.italic)).or_insert(1.0);
            *least = least.min(now);
            let (least, n, columns) = body.entry(size).or_insert((1.0, 0, Vec::new()));
            *least = least.min(now);
            *n += items[i].block.lines.len();
            columns.push((nd.r.x0, nd.r.x1.max(nd.right)));
        }
    }
    for i in 0..items.len() {
        if !shapes[i].as_ref().is_some_and(|s| s.own) {
            continue;
        }
        let nd = nodes[i].as_ref().unwrap();
        let s = &items[i].block.style;
        let size = (nd.size0 * 4.0).round() as u32;
        // A paragraph of one line under a heading: alone on its line, on the edge of the paragraphs, and a
        // sentence long, which the cell of a table that has wrapped cells over it is not.
        let paragraph = nd.kind == Kind::Single
            && !items[i].companion
            && nd.align == Align::Left
            && in_row[&nd.row] == 1
            && body.get(&size).is_some_and(|(_, n, columns)| {
                *n >= 4
                    && columns.iter().any(|c| {
                        (nd.r.x0 - c.0).abs() <= 1.5
                            && nd.r.x1 <= c.1 + 1.5
                            && nd.r.width() >= nd.size0 * 20.0
                    })
            });
        let least = if lines[i] || paragraph {
            text.get(&(size, s.bold, s.italic)).copied()
        } else {
            body.get(&size)
                .filter(|(_, n, columns)| {
                    *n >= 4
                        && matches!(nd.kind, Kind::Single | Kind::Entries)
                        && !items[i].companion
                        && nd.align == Align::Left
                        && columns.iter().any(|c| {
                            nd.r.x0 > c.0 + 1.5
                                && nd.r.x0 <= c.0 + nd.size0 * 4.0
                                && nd.r.x1 <= c.1 + 1.5
                        })
                })
                .map(|(least, _, _)| *least)
        };
        let Some(least) = least else {
            continue;
        };
        let shape = shapes[i].as_mut().unwrap();
        if shape.size > nd.size0 * least + 0.01 {
            shape.size = nd.size0 * least;
        }
    }
}

/// The part of a line of text that must stay clear: from above the x-height to just under the baseline.
fn core(x0: f32, x1: f32, baseline: f32, size: f32) -> Rect {
    Rect {
        x0,
        y0: baseline - size * 0.7,
        x1,
        y1: baseline + size * 0.18,
    }
}

/// Check the placed lines against each other, against the text that stays and against the drawings. Returns what
/// to do about the first clash, if there is one.
#[allow(clippy::too_many_arguments)]
fn conflict(
    layout: &PageLayout,
    obstacles: &[Rect],
    bodies: &[Body],
    items: &[Item],
    placed: &[Option<Placed>],
    moved: &[f32],
    frame: &Frame,
    state: &State,
) -> Option<Change> {
    let n = items.len();
    let boxes: Vec<Vec<Rect>> = placed
        .iter()
        .map(|p| {
            p.iter()
                .flat_map(|p| {
                    p.lines
                        .iter()
                        .map(|l| core(l.x, l.x + l.width, l.baseline, p.size))
                })
                .collect()
        })
        .collect();
    // How far a block reaches out of the place of its original.
    let outside = |i: usize| -> f32 {
        let r = &items[i].block.rect;
        boxes[i]
            .iter()
            .map(|b| (b.x1 - r.x1).max(0.0) + (r.x0 - b.x0).max(0.0) + (b.y1 - r.y1).max(0.0))
            .fold(0.0, f32::max)
    };
    let confine = |i: usize| {
        if state.restrict[i] >= 2 {
            Change::Keep(i)
        } else {
            Change::Restrict(i)
        }
    };
    let clash = |a: &[Rect], b: &[Rect]| a.iter().any(|x| b.iter().any(|y| x.overlaps(y, 0.6)));
    let live: Vec<usize> = (0..n).filter(|&i| placed[i].is_some()).collect();
    let is_live = |id: &BlockId| live.iter().any(|&i| &items[i].block.id == id);
    let lower = |r: &Rect, by: f32| Rect {
        y0: r.y0 + by,
        y1: r.y1 + by,
        ..*r
    };
    // What is part of a body is where the body went.
    let carried = |part: Option<usize>| part.map_or(0.0, |b| moved[b]);
    let lines_of = |f: &TextBlock| -> Vec<Rect> {
        let by = carried(frame.block_of.get(&f.id).copied());
        f.lines
            .iter()
            .map(|l| core(l.rect.x0, l.rect.x1, l.baseline + by, f.style.font_size))
            .collect()
    };
    // Where the lines of a block stood. Two blocks whose boxes overlap need not have had lines over one another
    // (a list entry that begins on the last line of the one before, a bubble that a drawn line cut in two), and
    // their translations must not run over one another either. Only lines that stood over one another already
    // may do so again.
    let stood = |b: &TextBlock| -> Vec<Rect> {
        b.lines
            .iter()
            .map(|l| core(l.rect.x0, l.rect.x1, l.baseline, b.style.font_size))
            .collect()
    };
    let crossed =
        |a: &TextBlock, b: &TextBlock| a.rect.overlaps(&b.rect, 0.5) && clash(&stood(a), &stood(b));
    for &i in &live {
        let r = &items[i].block.rect;
        let ride = frame.rides[i];
        // A companion that did not move is still the original text.
        let still = items[i].companion && placed[i].as_ref().unwrap().shift.abs() < 0.3;
        // Text that a body ran into when it moved is left alone: the body stays where it was instead. So it
        // does when the text it took along ran into something that stayed behind.
        let settle = |part: Option<usize>| match (part, ride) {
            (Some(b), _) | (_, Some(b)) if part != ride && moved[b].abs() > 0.3 => Change::Hold(b),
            _ => confine(i),
        };
        for (k, o) in obstacles.iter().enumerate() {
            let part = frame.obstacle_of[k];
            let now = lower(o, carried(part));
            if encloses(o, r) {
                let out = boxes[i]
                    .iter()
                    .any(|b| b.x1 > now.x1 + 0.5 || b.x0 < now.x0 - 0.5 || b.y1 > now.y1 + 0.5);
                if out && !still {
                    return Some(settle(part));
                }
            } else if !o.overlaps(r, 0.5)
                && boxes[i].iter().any(|b| b.overlaps(&now, 0.6))
                && !still
            {
                return Some(settle(part));
            }
        }
        for f in layout.blocks.iter().filter(|f| !is_live(&f.id)) {
            // Something that stays inside the box of the block (a sign or a small picture in a line of it) is
            // run around where it can be, and written over where it cannot: a paragraph is not left untranslated
            // for it.
            if still || crossed(f, items[i].block) || encloses(r, &f.rect) {
                continue;
            }
            if clash(&boxes[i], &lines_of(f)) {
                return Some(settle(frame.block_of.get(&f.id).copied()));
            }
        }
        for &j in live.iter().filter(|&&j| j > i) {
            if crossed(items[j].block, items[i].block) || !clash(&boxes[i], &boxes[j]) {
                continue;
            }
            // A block that began on the last line of the one before it (a paragraph cut in two by a small
            // picture in its line, an entry that follows on the line of the last) begins under it instead.
            let (up, down) = if items[i].block.rect.y0 <= items[j].block.rect.y0 {
                (i, j)
            } else {
                (j, i)
            };
            let (ru, rd) = (&items[up].block.rect, &items[down].block.rect);
            if rd.y0 < ru.y1 - 0.5 && is_below(ru, rd) && !state.apart.contains(&(up, down)) {
                return Some(Change::Apart(up, down));
            }
            // Confine the one that strayed further, unless it is confined already.
            let (far, near) = if outside(i) >= outside(j) {
                (i, j)
            } else {
                (j, i)
            };
            return Some(if state.restrict[far] < 2 {
                Change::Restrict(far)
            } else if state.restrict[near] < 2 {
                Change::Restrict(near)
            } else {
                Change::Keep(far)
            });
        }
    }
    // A body that moved must have come to rest on empty paper: clear of the text placed outside it and of the
    // text that stays.
    for (b, &by) in moved.iter().enumerate().filter(|(_, by)| by.abs() > 0.3) {
        let now = lower(&bodies[b].rect, by);
        let hit = |boxes: &[Rect]| boxes.iter().any(|x| x.overlaps(&now, 0.6));
        let text = live
            .iter()
            .any(|&i| frame.rides[i] != Some(b) && hit(&boxes[i]));
        let stays = layout
            .blocks
            .iter()
            .filter(|f| !is_live(&f.id) && frame.block_of.get(&f.id) != Some(&b))
            .any(|f| hit(&lines_of(f)));
        if text || stays {
            return Some(Change::Hold(b));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{TextLine, TextStyle};

    /// Every character is half an em wide.
    struct Mono;
    impl Measure for Mono {
        fn width(&self, text: &str, size: f32) -> f32 {
            text.chars().count() as f32 * size * 0.5
        }
        fn ascent(&self) -> f32 {
            0.8
        }
        fn descent(&self) -> f32 {
            0.2
        }
    }

    /// A block of `lines` full lines of 10pt text, 12pt apart, starting at `y`.
    fn block(id: &str, x0: f32, x1: f32, y: f32, lines: usize, protected: bool) -> TextBlock {
        let lines: Vec<TextLine> = (0..lines)
            .map(|k| {
                let top = y + 12.0 * k as f32;
                TextLine {
                    rect: Rect {
                        x0,
                        y0: top,
                        x1,
                        y1: top + 11.0,
                    },
                    text: "x".repeat(((x1 - x0) / 5.0) as usize),
                    baseline: top + 8.5,
                    spans: Vec::new(),
                }
            })
            .collect();
        TextBlock {
            id: BlockId(id.into()),
            rect: Rect {
                x0,
                y0: y,
                x1,
                y1: lines.last().unwrap().rect.y1,
            },
            lines,
            style: TextStyle {
                font_name: None,
                font_size: 10.0,
                color: 0,
                bold: false,
                italic: false,
                serif: true,
                monospace: false,
                shift: 0,
            },
            align: Align::Left,
            protected,
            separate_lines: false,
            initial: None,
            inline: Vec::new(),
        }
    }

    fn page(blocks: Vec<TextBlock>) -> PageLayout {
        PageLayout {
            page: 1,
            width: 400.0,
            height: 600.0,
            ocr: false,
            blocks,
        }
    }

    /// `lines` lines' worth of words for a 200pt measure.
    fn words(lines: f32) -> String {
        let n = (lines * 40.0 / 5.0) as usize;
        vec!["word"; n].join(" ")
    }

    fn solve_page(layout: &PageLayout, texts: &[(&str, String)]) -> Vec<Option<Placed>> {
        let items: Vec<Item> = texts
            .iter()
            .map(|(id, text)| Item {
                block: layout.blocks.iter().find(|b| b.id.0 == *id).unwrap(),
                text,
                measure: &Mono,
                companion: false,
                initial: None,
                confined: false,
                boxed: false,
                mark: None,
            })
            .collect();
        solve(layout, &[], &items, false)
    }

    fn bottom(p: &Placed) -> f32 {
        p.lines.last().unwrap().baseline + p.size * 0.18
    }

    #[test]
    fn a_longer_paragraph_moves_the_one_below_instead_of_shrinking() {
        let layout = page(vec![
            block("a", 100.0, 300.0, 100.0, 3, false),
            block("b", 100.0, 300.0, 142.0, 3, false),
        ]);
        let out = solve_page(&layout, &[("a", words(3.8)), ("b", words(2.5))]);
        let (a, b) = (out[0].as_ref().unwrap(), out[1].as_ref().unwrap());
        assert_eq!((a.size, a.squeeze), (10.0, 1.0));
        assert_eq!(a.lines.len(), 4);
        assert!(b.shift > 11.0, "the second paragraph moved a line down");
        assert!(b.lines[0].baseline - a.size * 0.7 > bottom(a));
    }

    #[test]
    fn an_item_of_one_line_is_as_large_as_the_item_of_two_under_it() {
        // Two items of a list, then something that stays. The second came out longer and had to become
        // smaller; the first would fit as it is.
        let layout = page(vec![
            block("a", 100.0, 300.0, 88.0, 1, false),
            block("b", 100.0, 300.0, 100.0, 2, false),
            block("code", 100.0, 300.0, 126.0, 2, true),
        ]);
        let out = solve_page(&layout, &[("a", words(0.5)), ("b", words(2.3))]);
        let (a, b) = (out[0].as_ref().unwrap(), out[1].as_ref().unwrap());
        assert!(b.size < 10.0 && b.size >= 8.5, "{}", b.size);
        assert_eq!(a.size, b.size);
        assert_eq!(a.shift, 0.0);
    }

    #[test]
    fn a_paragraph_of_one_line_goes_onto_two_rather_than_become_smaller() {
        let layout = page(vec![
            block("a", 100.0, 300.0, 88.0, 1, false),
            block("b", 100.0, 300.0, 100.0, 3, false),
        ]);
        let out = solve_page(&layout, &[("a", words(1.3)), ("b", words(2.5))]);
        let (a, b) = (out[0].as_ref().unwrap(), out[1].as_ref().unwrap());
        assert_eq!((a.size, a.lines.len()), (10.0, 2));
        assert_eq!(b.size, 10.0);
        assert!(b.shift > 11.0, "the paragraph under it moved a line down");
    }

    #[test]
    fn an_item_stays_beside_the_dot_drawn_before_it() {
        let layout = page(vec![
            block("a", 100.0, 300.0, 100.0, 2, false),
            block("b", 100.0, 300.0, 126.0, 2, false),
        ]);
        let dot = |y: f32| Rect {
            x0: 88.0,
            y0: y + 3.0,
            x1: 92.0,
            y1: y + 7.0,
        };
        let items: Vec<(&str, String)> = vec![("a", words(2.4)), ("b", words(1.5))];
        let solve_with = |marks: &[Rect]| {
            let items: Vec<Item> = items
                .iter()
                .map(|(id, text)| Item {
                    block: layout.blocks.iter().find(|b| b.id.0 == *id).unwrap(),
                    text,
                    measure: &Mono,
                    companion: false,
                    initial: None,
                    confined: false,
                    boxed: false,
                    mark: None,
                })
                .collect();
            solve(&layout, marks, &items, false)
        };
        // With nothing drawn beside them the first item takes a third line and the second goes down.
        let free = solve_with(&[]);
        assert!(free[1].as_ref().unwrap().shift > 11.0);
        // The dots stay, and so does the second item: the first is set smaller instead.
        let out = solve_with(&[dot(100.0), dot(126.0)]);
        let (a, b) = (out[0].as_ref().unwrap(), out[1].as_ref().unwrap());
        assert_eq!(b.shift, 0.0);
        assert!(
            a.size < 10.0 && a.lines.len() == 2,
            "{} {}",
            a.size,
            a.lines.len()
        );
        assert_eq!(a.size, b.size);
    }

    #[test]
    fn a_cell_that_had_to_become_smaller_takes_its_table_with_it() {
        let cell = |id: &str, column: usize, row: usize| {
            let x = 100.0 + 100.0 * column as f32;
            block(id, x, x + 80.0, 100.0 + 20.0 * row as f32, 1, false)
        };
        let layout = page(vec![
            cell("a1", 0, 0),
            cell("b1", 1, 0),
            cell("a2", 0, 1),
            cell("b2", 1, 1),
            cell("a3", 0, 2),
            cell("b3", 1, 2),
            block("far", 100.0, 180.0, 20.0, 1, false),
        ]);
        let short = || "word word".to_string();
        let out = solve_page(
            &layout,
            &[
                ("a1", short()),
                ("b1", short()),
                ("a2", "a longer label of 23 ch".to_string()),
                ("b2", short()),
                ("a3", short()),
                ("b3", short()),
                ("far", short()),
            ],
        );
        let sizes: Vec<f32> = out.iter().map(|p| p.as_ref().unwrap().size).collect();
        assert!(sizes[2] < 10.0 && sizes[2] >= 8.9, "{sizes:?}");
        assert!(sizes[..6].iter().all(|&s| s == sizes[2]), "{sizes:?}");
        assert_eq!(
            sizes[6], 10.0,
            "what shares its margin further up is not of the table"
        );
    }

    #[test]
    fn text_that_stays_is_a_floor_and_the_page_keeps_one_size() {
        // A paragraph, then code that is not translated, then another paragraph with room below.
        let layout = page(vec![
            block("a", 100.0, 300.0, 100.0, 4, false),
            block("code", 100.0, 300.0, 152.0, 2, true),
            block("b", 100.0, 300.0, 190.0, 4, false),
        ]);
        let out = solve_page(&layout, &[("a", words(4.6)), ("b", words(3.5))]);
        let (a, b) = (out[0].as_ref().unwrap(), out[1].as_ref().unwrap());
        assert!(bottom(a) <= 152.0, "stops above the code");
        assert!(a.size >= 7.0);
        assert_eq!((a.size, a.squeeze), (b.size, b.squeeze));
        assert_eq!(b.shift, 0.0);
    }

    #[test]
    fn what_cannot_fit_legibly_keeps_its_original() {
        let layout = page(vec![
            block("a", 100.0, 300.0, 100.0, 2, false),
            block("code", 100.0, 300.0, 124.0, 2, true),
        ]);
        let out = solve_page(&layout, &[("a", words(9.0))]);
        assert!(out[0].is_none());
    }

    #[test]
    fn labels_that_began_at_one_edge_end_at_one_edge_when_read_the_other_way() {
        // Three labels of a form, one under the other, each as long as its words: in Arabic they begin at the
        // right, together, where the longest of them ended.
        let layout = page(vec![
            block("a", 50.0, 100.0, 100.0, 1, false),
            block("b", 50.0, 150.0, 120.0, 1, false),
            block("c", 50.0, 130.0, 140.0, 1, false),
        ]);
        let items: Vec<Item> = layout
            .blocks
            .iter()
            .map(|block| Item {
                block,
                text: "word word",
                measure: &Mono,
                companion: false,
                initial: None,
                confined: false,
                boxed: false,
                mark: None,
            })
            .collect();
        for (rtl, edge) in [(true, 150.0), (false, 50.0)] {
            for p in solve(&layout, &[], &items, rtl) {
                let line = &p.expect("placed").lines[0];
                let at = if rtl { line.x + line.width } else { line.x };
                assert!((at - edge).abs() < 0.5, "{rtl}: {at}");
            }
        }
    }

    #[test]
    fn a_paragraph_goes_no_further_down_than_its_own_sizes() {
        // Two paragraphs of one size that fill the page to its foot. The first, of two lines, has a
        // translation many times too long and goes down the last resort sizes that only a few lines have;
        // the second, of eight lines, is brought to the same size as far as its own sizes go.
        let layout = page(vec![
            block("a", 100.0, 300.0, 460.0, 2, false),
            block("b", 100.0, 300.0, 490.0, 8, false),
        ]);
        let out = solve_page(&layout, &[("a", words(14.0)), ("b", words(9.5))]);
        let sizes: Vec<f32> = out
            .iter()
            .map(|p| p.as_ref().map_or(0.0, |p| p.size))
            .collect();
        assert!(sizes[0] < 10.0 * MIN_SCALE, "{sizes:?}");
        assert!((sizes[1] - smallest(10.0)).abs() < 0.01, "{sizes:?}");
    }

    #[test]
    fn a_label_far_too_long_for_its_cell_goes_onto_two_small_lines() {
        // A cell 50 points wide and 17 high, its label one line of 10 points. The translation is three times
        // as long: too long for one line at any size a last resort allows, and it fits on two small ones.
        let layout = page(vec![
            block("cell", 50.0, 100.0, 100.0, 1, false),
            block("title", 50.0, 150.0, 60.0, 1, false),
        ]);
        let rule = |y: f32| Rect {
            x0: 40.0,
            y0: y,
            x1: 110.0,
            y1: y + 0.5,
        };
        let wall = |x: f32| Rect {
            x0: x,
            y0: 95.5,
            x1: x + 0.5,
            y1: 113.5,
        };
        let obstacles = [rule(95.5), rule(113.0), wall(47.0), wall(102.5)];
        let items = [Item {
            block: &layout.blocks[0],
            text: "word wordwordwordw wordword",
            measure: &Mono,
            companion: false,
            initial: None,
            confined: false,
            boxed: false,
            mark: None,
        }];
        let out = solve(&layout, &obstacles, &items, false);
        let p = out[0].as_ref().expect("translated, not kept");
        assert_eq!(p.lines.len(), 2);
        assert!(p.size >= 4.5 && p.size < 7.0, "{}", p.size);
        for line in &p.lines {
            assert!(line.x >= 47.5 && line.x + line.width <= 102.5, "{line:?}");
        }
        let (top, bottom) = (
            p.lines[0].baseline - p.size * 0.8,
            p.lines[1].baseline + p.size * 0.2,
        );
        assert!(top >= 96.0 && bottom <= 113.0, "{top} to {bottom}");
    }

    #[test]
    fn a_label_on_two_lines_takes_the_room_over_it_in_its_cell() {
        // A cell from 94 to 111.5 between two rules, its label one line from 100 to 111, as wide as the cell.
        // A title over the table, so the cell is not the top of the page's text.
        let layout = page(vec![
            block("cell", 50.0, 150.0, 100.0, 1, false),
            block("title", 50.0, 150.0, 60.0, 1, false),
        ]);
        let rule = |y: f32| Rect {
            x0: 40.0,
            y0: y,
            x1: 160.0,
            y1: y + 0.5,
        };
        let wall = |x: f32| Rect {
            x0: x,
            y0: 93.5,
            x1: x + 0.5,
            y1: 112.0,
        };
        let obstacles = [rule(93.5), rule(112.0), wall(47.0), wall(152.5)];
        // Half as long again as the cell is wide: two lines, a little smaller, which need more than the
        // room under the label.
        let text = ["word"; 10].join(" ");
        let items = [Item {
            block: &layout.blocks[0],
            text: &text,
            measure: &Mono,
            companion: false,
            initial: None,
            confined: false,
            boxed: false,
            mark: None,
        }];
        let out = solve(&layout, &obstacles, &items, false);
        let p = out[0].as_ref().expect("translated, not kept");
        assert_eq!(p.lines.len(), 2);
        let first_top = p.lines[0].baseline - p.size * 0.8;
        let last_bottom = p.lines[1].baseline + p.size * 0.2;
        assert!(
            first_top >= 94.0 && last_bottom <= 111.5 && first_top < 100.0,
            "{first_top} to {last_bottom}"
        );
    }

    #[test]
    fn a_cell_stops_at_the_rule_its_box_reaches_past() {
        // The box of the line runs 3pt past the rule of its cell, as the box of a font can.
        // A title over the table, so the cell is not the top of the page's text.
        let layout = page(vec![
            block("cell", 50.0, 150.0, 100.0, 1, false),
            block("title", 50.0, 150.0, 60.0, 1, false),
        ]);
        let rule = Rect {
            x0: 147.0,
            y0: 80.0,
            x1: 147.5,
            y1: 140.0,
        };
        let text = "abcdefghij klmnopqrstu abcdefg".to_string();
        let items = [Item {
            block: &layout.blocks[0],
            text: &text,
            measure: &Mono,
            companion: false,
            initial: None,
            confined: false,
            boxed: false,
            mark: None,
        }];
        let out = solve(&layout, &[rule], &items, false);
        let p = out[0].as_ref().unwrap();
        for l in &p.lines {
            assert!(l.x + l.width <= 150.5, "{} past the rule", l.x + l.width);
        }
    }

    #[test]
    fn a_heading_grows_sideways_up_to_its_neighbour() {
        let layout = page(vec![
            block("label", 50.0, 100.0, 100.0, 1, false),
            block("other", 180.0, 260.0, 100.0, 1, true),
        ]);
        // 22 characters need 110pt at full size; 125pt are free before the neighbour.
        let out = solve_page(&layout, &[("label", "abcdefghij klmnopqrstu".into())]);
        let p = out[0].as_ref().unwrap();
        assert_eq!((p.lines.len(), p.size, p.squeeze), (1, 10.0, 1.0));
        assert!(p.lines[0].x + p.lines[0].width <= 175.0);
        // Twice as long: it has to become narrower and smaller, but stays on its line and clear of the other.
        let out = solve_page(
            &layout,
            &[("label", "abcdefghij klmnopqrstu abcdefg".into())],
        );
        let p = out[0].as_ref().unwrap();
        assert_eq!(p.lines.len(), 1);
        assert!(p.size < 10.0 && p.size >= 8.5);
        assert!(p.lines[0].x + p.lines[0].width <= 175.0);
    }

    #[test]
    fn a_line_ends_before_what_stands_behind_it() {
        // The last line of a paragraph stops short, and other text goes on from there on the same line, as
        // it does behind a small picture set in the text.
        let mut first = block("a", 100.0, 300.0, 100.0, 3, false);
        first.lines[2].rect.x1 = 180.0;
        let layout = page(vec![first, block("rest", 200.0, 300.0, 124.0, 1, true)]);
        // Two lines' worth and most of a third: more than the third line has room for.
        let out = solve_page(&layout, &[("a", words(2.9))]);
        let a = out[0].as_ref().expect("the paragraph is placed");
        assert!(a.lines.len() >= 3);
        for line in a
            .lines
            .iter()
            .filter(|l| l.baseline > 126.0 && l.baseline < 138.0)
        {
            assert!(
                line.x + line.width <= 200.0,
                "ends at {}",
                line.x + line.width
            );
        }
    }

    fn solve_bodies(layout: &PageLayout, bodies: &[Body], texts: &[(&str, String)]) -> Solved {
        let items: Vec<Item> = texts
            .iter()
            .map(|(id, text)| Item {
                block: layout.blocks.iter().find(|b| b.id.0 == *id).unwrap(),
                text,
                measure: &Mono,
                companion: false,
                initial: None,
                confined: false,
                boxed: false,
                mark: None,
            })
            .collect();
        let obstacles: Vec<Rect> = bodies.iter().map(|b| b.rect).collect();
        solve_among(layout, &obstacles, bodies, &items, false)
    }

    fn figure(y0: f32, y1: f32, movable: bool) -> Body {
        Body {
            rect: Rect {
                x0: 100.0,
                y0,
                x1: 300.0,
                y1,
            },
            movable,
        }
    }

    #[test]
    fn a_figure_goes_down_to_make_room_for_the_text_above_it() {
        // A paragraph, a figure under it, a paragraph under the figure, and half a page of room below.
        let layout = page(vec![
            block("a", 100.0, 300.0, 100.0, 3, false),
            block("b", 100.0, 300.0, 262.0, 3, false),
        ]);
        let texts = [("a", words(4.8)), ("b", words(2.5))];
        let out = solve_bodies(&layout, &[figure(150.0, 250.0, true)], &texts);
        let (a, b) = (
            out.placed[0].as_ref().unwrap(),
            out.placed[1].as_ref().unwrap(),
        );
        assert_eq!((a.size, a.squeeze, a.lines.len()), (10.0, 1.0, 5));
        assert_eq!(out.moved, [24.0], "two lines down, the space above it kept");
        assert_eq!(b.shift, 24.0, "and the paragraph under it with it");
        // A figure that cannot be taken from its place is a floor, as it was: the text gets smaller.
        let out = solve_bodies(&layout, &[figure(150.0, 250.0, false)], &texts);
        let a = out.placed[0].as_ref().unwrap();
        assert!(a.size < 10.0 || a.squeeze < 1.0);
        assert!(bottom(a) <= 150.0);
        assert_eq!(out.moved, [0.0]);
    }

    #[test]
    fn the_dot_of_a_list_stays_beside_its_item() {
        // A paragraph whose translation is a line shorter, and right under it an item of a list with its dot
        // drawn before it. The item stays on its line, and so does the dot: it does not close up to the
        // paragraph as a figure that stood there would.
        let layout = page(vec![
            block("a", 100.0, 300.0, 100.0, 3, false),
            block("item", 115.0, 300.0, 137.0, 1, false),
        ]);
        let dot = Body {
            rect: Rect {
                x0: 104.0,
                y0: 141.0,
                x1: 108.0,
                y1: 145.0,
            },
            movable: true,
        };
        let texts = [("a", words(1.6)), ("item", words(0.6))];
        let out = solve_bodies(&layout, &[dot], &texts);
        let item = out.placed[1].as_ref().unwrap();
        assert_eq!(item.lines[0].baseline, 145.5);
        assert_eq!(out.moved, [0.0]);
    }

    #[test]
    fn a_figure_with_no_room_under_it_stays() {
        // Right under the figure stands text that is not translated and is no body: nothing can go down.
        let layout = page(vec![
            block("a", 100.0, 300.0, 100.0, 3, false),
            block("code", 100.0, 300.0, 252.0, 2, true),
        ]);
        let out = solve_bodies(&layout, &[figure(150.0, 250.0, true)], &[("a", words(4.2))]);
        let a = out.placed[0].as_ref().unwrap();
        assert!(bottom(a) <= 150.0);
        assert_eq!(out.moved, [0.0]);
    }

    #[test]
    fn a_figure_goes_no_further_than_the_room_under_it() {
        // Fourteen points under the figure, then text that stays. The paragraph needs two lines more: the
        // figure gives what it has, and the text makes up the rest.
        let layout = page(vec![
            block("a", 100.0, 300.0, 100.0, 3, false),
            block("code", 100.0, 300.0, 264.5, 2, true),
        ]);
        let out = solve_bodies(&layout, &[figure(150.0, 250.0, true)], &[("a", words(4.8))]);
        let a = out.placed[0].as_ref().unwrap();
        assert!(
            out.moved[0] > 3.0 && out.moved[0] <= 14.0,
            "{:?}",
            out.moved
        );
        assert!(bottom(a) <= 150.0 + out.moved[0]);
        assert!(a.size >= 7.0);
    }

    #[test]
    fn text_inside_a_figure_goes_with_it() {
        let layout = page(vec![
            block("a", 100.0, 300.0, 100.0, 3, false),
            block("label", 120.0, 170.0, 180.0, 1, false),
        ]);
        let out = solve_bodies(
            &layout,
            &[figure(150.0, 250.0, true)],
            &[("a", words(4.8)), ("label", "label".into())],
        );
        assert_eq!(out.moved, [24.0]);
        let label = out.placed[1].as_ref().unwrap();
        assert_eq!(label.shift, 24.0);
        assert_eq!(label.lines[0].baseline, 188.5 + 24.0);
    }

    #[test]
    fn bodies_under_one_another_keep_their_distance() {
        // A rule, a listing and a rule: three bodies that are one thing to the eye of a reader.
        let layout = page(vec![block("a", 100.0, 300.0, 100.0, 3, false)]);
        let bodies = [
            figure(150.0, 151.0, true),
            figure(158.0, 200.0, true),
            figure(207.0, 208.0, true),
        ];
        let out = solve_bodies(&layout, &bodies, &[("a", words(3.8))]);
        assert_eq!(out.placed[0].as_ref().unwrap().size, 10.0);
        assert_eq!(out.moved, [12.0, 12.0, 12.0]);
    }

    #[test]
    fn text_goes_up_into_the_room_a_shorter_translation_left() {
        // Two paragraphs with a blank line between them, over text that stays. The first comes out two lines
        // shorter, the second one line longer: it has no room below, and goes up as far as it is short of room
        // instead of getting smaller.
        let layout = page(vec![
            block("a", 100.0, 300.0, 100.0, 4, false),
            block("b", 100.0, 300.0, 160.0, 3, false),
            block("code", 100.0, 300.0, 197.0, 2, true),
        ]);
        let out = solve_page(&layout, &[("a", words(1.8)), ("b", words(3.8))]);
        let (a, b) = (out[0].as_ref().unwrap(), out[1].as_ref().unwrap());
        assert_eq!((a.shift, a.lines.len()), (0.0, 2));
        assert_eq!((b.size, b.squeeze, b.lines.len()), (10.0, 1.0, 4));
        assert_eq!(b.shift, -10.5);
        assert!(bottom(b) <= 197.0);
        // A second paragraph that fits stays where it is: nothing moves that does not have to.
        let out = solve_page(&layout, &[("a", words(1.8)), ("b", words(2.8))]);
        assert_eq!(out[1].as_ref().unwrap().shift, 0.0);
        // With the first paragraph as long as it was there is no room over the second, and it gets smaller.
        let out = solve_page(&layout, &[("a", words(3.8)), ("b", words(3.8))]);
        let b = out[1].as_ref().unwrap();
        assert!(b.size < 10.0 || b.squeeze < 1.0);
        assert!(bottom(b) <= 197.0);
    }

    #[test]
    fn a_paragraph_follows_the_one_above_it() {
        // Three paragraphs with no blank line between them, then a heading after a wide space. The first
        // comes out two lines shorter: the others close up, the heading stays where it is.
        let mut heading = block("h", 100.0, 300.0, 260.0, 1, false);
        heading.style.font_size = 14.0;
        let layout = page(vec![
            block("a", 100.0, 300.0, 100.0, 4, false),
            block("b", 100.0, 300.0, 148.0, 3, false),
            block("c", 100.0, 300.0, 184.0, 3, false),
            heading,
        ]);
        let out = solve_page(
            &layout,
            &[
                ("a", words(1.8)),
                ("b", words(2.8)),
                ("c", words(2.8)),
                ("h", "Heading".into()),
            ],
        );
        let shifts: Vec<f32> = out.iter().map(|p| p.as_ref().unwrap().shift).collect();
        assert_eq!(shifts, [0.0, -24.0, -24.0, 0.0]);
    }

    #[test]
    fn a_listing_follows_the_text_above_it_and_takes_what_is_under_it_along() {
        // A paragraph, a listing right under it, a paragraph right under that. The first comes out two lines
        // shorter: the listing closes up, and so does the paragraph after it.
        let layout = page(vec![
            block("a", 100.0, 300.0, 100.0, 4, false),
            block("b", 100.0, 300.0, 208.0, 3, false),
        ]);
        let texts = [("a", words(1.8)), ("b", words(2.8))];
        let out = solve_bodies(&layout, &[figure(155.0, 200.0, true)], &texts);
        assert_eq!(out.moved, [-24.0]);
        assert_eq!(out.placed[1].as_ref().unwrap().shift, -24.0);
        // A figure set apart by more than a line stays where it is, and so does what is under it.
        let out = solve_bodies(&layout, &[figure(165.0, 200.0, true)], &texts);
        assert_eq!(out.moved, [0.0]);
        assert_eq!(out.placed[1].as_ref().unwrap().shift, 0.0);
    }

    #[test]
    fn a_word_is_not_broken_while_a_smaller_size_keeps_it_whole() {
        // A narrow block, and a word of 22 letters: 110 points at full size, 100 points of room.
        let layout = page(vec![block("a", 100.0, 200.0, 100.0, 2, false)]);
        let text = format!("one {} two", "w".repeat(22));
        let out = solve_page(&layout, &[("a", text.clone())]);
        let a = out[0].as_ref().unwrap();
        assert!(a.size < 10.0, "{a:?}");
        assert!(
            a.lines.iter().any(|l| l.text.contains(&"w".repeat(22))),
            "{a:?}"
        );
        // A word that no size would fit is broken, and the text keeps its size.
        let text = format!("one {} two", "w".repeat(40));
        let a = solve_page(&layout, &[("a", text)])[0].clone().unwrap();
        assert_eq!(a.size, 10.0);
    }

    #[test]
    fn blocks_whose_boxes_overlap_do_not_write_over_one_another() {
        // A block of two lines, the second short, and a block that begins on the same row after it: their boxes
        // overlap, their lines do not. The first comes out longer, and its second line would run into the other.
        let mut a = block("a", 100.0, 300.0, 100.0, 2, false);
        a.lines[1].rect.x1 = 180.0;
        let mut b = block("b", 100.0, 300.0, 112.0, 2, false);
        b.lines[0].rect.x0 = 200.0;
        b.rect.x0 = 100.0;
        let layout = page(vec![a, b]);
        let out = solve_page(&layout, &[("a", words(1.9)), ("b", words(1.2))]);
        let lines: Vec<Vec<Rect>> = out
            .iter()
            .map(|p| {
                p.as_ref().map_or_else(Vec::new, |p| {
                    p.lines
                        .iter()
                        .map(|l| core(l.x, l.x + l.width, l.baseline, p.size))
                        .collect()
                })
            })
            .collect();
        let over = lines[0]
            .iter()
            .any(|x| lines[1].iter().any(|y| x.overlaps(y, 0.6)));
        assert!(!over, "{out:?}");
        // Both are translated: the second begins under the first.
        let (a, b) = (out[0].as_ref().unwrap(), out[1].as_ref().unwrap());
        assert!(b.lines[0].baseline > a.lines.last().unwrap().baseline + 5.0);
        assert_eq!(b.lines[0].x, 100.0, "from the start of the line");
    }

    #[test]
    fn a_row_moves_together() {
        // A paragraph over a row of two cells; the first cell is under the paragraph, the second beside it.
        let layout = page(vec![
            block("a", 50.0, 150.0, 100.0, 2, false),
            block("left", 50.0, 150.0, 130.0, 1, false),
            block("right", 250.0, 350.0, 130.0, 1, false),
        ]);
        let out = solve_page(
            &layout,
            &[
                ("a", ["word"; 12].join(" ")),
                ("left", "cell".into()),
                ("right", "cell".into()),
            ],
        );
        let shifts: Vec<f32> = out.iter().map(|p| p.as_ref().unwrap().shift).collect();
        assert!(shifts[1] > 5.0);
        assert_eq!(shifts[1], shifts[2]);
    }
}
