//! Writing translations into a PDF.
//!
//! For every translated block the original glyphs are taken out of the content stream (nothing else on the page
//! is touched) and the translation is drawn in its place with the closest bundled font, at the original size and
//! colour. Where each line goes is worked out for the page as a whole (see [`crate::place`]); a block that
//! cannot be set at a readable size keeps its original text and is reported instead.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::rc::Rc;

use celsus_pdf::edit::{Insertion, edit};
use celsus_pdf::embed::FontEmbedder;
use celsus_pdf::font::Font;
use celsus_pdf::interp::{Bounds, Matrix, PageContent, Source, TextRun, invert};
use celsus_pdf::write::{Saver, real};
use celsus_pdf::{Dict, Document, ObjRef, Object, Page, Stream};
use serde::{Deserialize, Serialize};

use crate::extract::{ExtractedPage, GlyphRef};
use crate::fit::Measure;
use crate::fonts::FontSet;
use crate::inline;
use crate::layout::{Align, BlockId, Rect, TextBlock, TextStyle};
use crate::mirror;
use crate::place;
use crate::shape::Shaper;
use crate::widen;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "reason")]
pub enum Issue {
    /// Even at the smallest readable size the translation does not fit; the original text was kept.
    DoesNotFit { id: BlockId },
    /// No bundled font has these characters; the original text was kept.
    MissingGlyphs { id: BlockId, chars: String },
    /// The id does not exist on this page.
    UnknownBlock { id: BlockId },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PageReport {
    pub page: u32,
    pub replaced: Vec<BlockId>,
    pub kept: Vec<Issue>,
    /// How each replaced block was set, in the order of `replaced`.
    #[serde(default)]
    pub set: Vec<SetAs>,
}

/// The type a translation was set in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct SetAs {
    /// The size, in points.
    pub size: f32,
    /// Horizontal scaling of the letters, 1.0 for none.
    pub squeeze: f32,
    pub lines: u32,
}

/// Collects translated pages of one document and writes the result.
pub struct BookWriter<'d> {
    doc: &'d Document,
    /// The faces to write with: the general ones, and those that stand in for the document's own families.
    fonts: Rc<FontSet>,
    saver: Saver<'d>,
    embedders: HashMap<usize, (FontEmbedder, ObjRef)>,
    /// Form XObjects already rewritten (shared forms are edited once).
    forms_done: BTreeSet<ObjRef>,
    /// Looks at the pages, from the first page that is written on.
    eye: std::cell::OnceCell<crate::see::Eye>,
    /// Set while a page is only tried: how its blocks would be set, and nothing is written.
    trial: Option<Vec<(BlockId, f32)>>,
}

/// On a page with more bodies than this, none is moved: it is a page of many small things, not of figures.
const MOST_BODIES: usize = 80;

/// Strokes at least this thick, against the size of the text, are of a heavy face, whatever the font says of
/// itself. Measured on thirty-four faces at sizes from 11 to 30 points, the regular ones stay under 0.16 and
/// the black and heavy ones over 0.2; bold ones fall between, and say that they are bold.
const HEAVY: f32 = 0.185;
/// Text smaller than this, in points, is not judged by its strokes.
const HEAVY_FROM: f32 = 14.0;

/// On a page whose content is longer than this, nothing is moved.
const HEAVY_CONTENT: usize = 2_000_000;

/// A page with a picture of more pixels than this is not looked at: drawing the page means unpacking the
/// picture whole, which takes four bytes a pixel. A page scanned at 600 dots to the inch has fewer.
const MOST_PICTURE: i64 = 40_000_000;

/// Text set smaller than it was is drawn with a pen around its letters, this wide for every point of size it
/// lost. A typeface cut for small sizes is heavier by about as much.
const PEN: f32 = 0.04;
/// Text that lost no more of its size than this is drawn as it is: beside text of the same kind that kept its
/// size, heavier letters stand out more than smaller ones.
const MUCH_SMALLER: f32 = 0.17;

/// The pen that makes a regular face read as bold, as a part of the size of the text.
const FAUX_BOLD: f32 = 0.035;

impl<'d> BookWriter<'d> {
    pub fn new(doc: &'d Document, fonts: &FontSet) -> Self {
        // Settled here for the whole document, whichever of its pages are written and in whatever order.
        let fonts = Rc::new(fonts.matched(&document_fonts(doc)));
        BookWriter {
            doc,
            fonts,
            saver: Saver::new(doc),
            embedders: HashMap::new(),
            forms_done: BTreeSet::new(),
            eye: std::cell::OnceCell::new(),
            trial: None,
        }
    }

    fn font_ref(&mut self, face: usize) -> ObjRef {
        if let Some((_, r)) = self.embedders.get(&face) {
            return *r;
        }
        let r = self.saver.reserve();
        let font = self.fonts.faces()[face].font.clone();
        self.embedders.insert(face, (FontEmbedder::new(font), r));
        r
    }

    /// Try the translations on the page without writing it: for each block that would be replaced, the size
    /// its own text needs as a part of the size of the original (1.0 where it fits as it is), and 0.0 for a
    /// block that finds no room at any size. A block set smaller only to match others of its kind counts by
    /// what it needs itself.
    pub fn fit(
        &mut self,
        page: &Page,
        extracted: &ExtractedPage,
        translations: &BTreeMap<BlockId, String>,
        to: &crate::Language,
    ) -> celsus_pdf::Result<Vec<(BlockId, f32)>> {
        self.trial = Some(Vec::new());
        let done = self.translate_page(page, extracted, translations, to);
        let fits = self.trial.take().unwrap_or_default();
        done.map(|_| fits)
    }

    /// Replace the given blocks of one page with their translations.
    pub fn translate_page(
        &mut self,
        page: &Page,
        extracted: &ExtractedPage,
        translations: &BTreeMap<BlockId, String>,
        to: &crate::Language,
    ) -> celsus_pdf::Result<PageReport> {
        let rtl = to.is_rtl();
        let script = crate::languages::info(to).map(|i| i.script);
        // A page of columns, set for a language read from right to left, has its columns change places. The
        // translations are placed on the page as it will be; the columns themselves are moved further down.
        let plan = (rtl && page.rotate % 360 == 0)
            .then(|| mirror::plan(&extracted.layout, &extracted.obstacles))
            .flatten();
        let mirrored = plan.as_ref().map(|plan| {
            (
                plan.moved(&extracted.layout),
                plan.moved_rects(&extracted.obstacles),
            )
        });
        let (layout, obstacles) = match &mirrored {
            Some((layout, obstacles)) => (layout, obstacles.as_slice()),
            None => (&extracted.layout, extracted.obstacles.as_slice()),
        };
        let in_column: BTreeSet<&BlockId> = plan.as_ref().map_or_else(BTreeSet::new, |plan| {
            extracted
                .layout
                .blocks
                .iter()
                .filter(|b| plan.shift(&b.rect).is_some())
                .map(|b| &b.id)
                .collect()
        });
        let fonts = Rc::clone(&self.fonts);
        let fonts: &FontSet = &fonts;
        let mut report = PageReport {
            page: layout.page,
            ..Default::default()
        };
        // What to place: the translations, and with them short pieces of text that are not translated but stand
        // on the same line as one (a bullet, the number of a list entry, the page number in a table of
        // contents). Those move with their line when the page needs it.
        struct Entry<'b> {
            block: &'b TextBlock,
            /// With marks where the words set apart inside the block begin and end.
            text: String,
            /// The fonts of the block's own style, then of each style inside it that the text uses.
            chains: Vec<Vec<usize>>,
            companion: bool,
            /// The opening letters, set as a large initial.
            initial: String,
            /// The colour to write in, where it is not the block's own.
            colour: Option<u32>,
        }
        // The page with the new widths of its tables, where any were given: declared here so that it lasts as
        // long as the entries that refer to its blocks.
        let widened_layout: crate::layout::PageLayout;
        let widened_obstacles: Vec<Rect>;
        let mut entries: Vec<Entry> = Vec::new();
        for (id, text) in translations {
            let text = text.trim();
            let Some(block) = layout.blocks.iter().find(|b| &b.id == id) else {
                report.kept.push(Issue::UnknownBlock { id: id.clone() });
                continue;
            };
            // What comes back as it went (a name, a figure, a code, a brand on a photographed box) is left as
            // it is printed: writing it again could only make it look less like itself.
            let plain = |t: &str| {
                inline::without_tags(&inline::strip_marks(t))
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            if plain(text) == plain(&block.source()) {
                continue;
            }
            // The words set apart inside the block come back with tags around them. Tags that are out of order
            // are left out and the text is set in the block's own style, as text that runs right to left is.
            let tagged: String;
            let text = if !block.inline.is_empty() {
                let names = inline::names(&block.style, &block.inline);
                let bare = inline::strip_marks(text);
                tagged = (!rtl)
                    .then(|| inline::marked(&bare, &names))
                    .flatten()
                    .unwrap_or_else(|| inline::without_tags(&bare));
                tagged.trim()
            } else if inline::has_marks(text) {
                tagged = inline::strip_marks(text);
                tagged.trim()
            } else {
                text
            };
            if text.is_empty() {
                continue;
            }
            let chain = fonts.chain_for(&block.style, script);
            if chain.is_empty() {
                report.kept.push(Issue::MissingGlyphs {
                    id: id.clone(),
                    chars: text.into(),
                });
                continue;
            }
            // No font for some character: the original stays, and the report says which characters were missing,
            // rather than printing gaps.
            let shaper = Shaper::new(fonts, chain.clone(), rtl);
            let mut missing = shaper.missing(&inline::strip_marks(text));
            // Small raised letters are rare in fonts. Written as ordinary letters the text is still all there.
            let plain: String;
            let text = if missing
                .iter()
                .any(|c| crate::extract::plain_form(*c).is_some())
            {
                plain = text
                    .chars()
                    .map(|c| match crate::extract::plain_form(c) {
                        Some(p) if missing.contains(&c) => p,
                        _ => c,
                    })
                    .collect();
                missing = shaper.missing(&inline::strip_marks(&plain));
                plain.as_str()
            } else {
                text
            };
            if !missing.is_empty() {
                report.kept.push(Issue::MissingGlyphs {
                    id: id.clone(),
                    chars: missing.into_iter().collect(),
                });
                continue;
            }
            // A paragraph that opened with a large initial opens with one again: the first letter of the
            // translation, with whatever stands before it.
            let cut = (!rtl && place::takes_initial(block))
                .then(|| {
                    text.char_indices()
                        .filter(|(_, c)| inline::style_of(*c).is_none())
                        .take(3)
                        .find(|(_, c)| c.is_alphanumeric())
                })
                .flatten()
                .map_or(0, |(at, c)| at + c.len_utf8());
            let initial = inline::strip_marks(&text[..cut]);
            // What follows the initial goes on in the style the initial stood in.
            let mut rest = String::with_capacity(text.len());
            rest.extend(inline::last_mark(&text[..cut]));
            rest.push_str(text[cut..].trim_start());
            let mut chains = vec![chain];
            if inline::has_marks(&rest) {
                chains.extend(block.inline.iter().map(|s| fonts.chain_for(s, script)));
            }
            // A contents entry has its row of dots counted again for the room it has: on its own, or as one of the
            // entries of a list.
            let refilled = (block.lines.len() == 1 || block.keeps_lines())
                .then(|| {
                    let measure = Styled::new(fonts, &chains, rtl);
                    let width = block.rect.x1 - block.rect.x0;
                    let mut any = false;
                    let lines: Vec<String> = rest
                        .split('\n')
                        .map(|line| {
                            let filled = refill_leader(line, width, |t| {
                                measure.width(t, block.style.font_size)
                            });
                            any |= filled.is_some();
                            filled.unwrap_or_else(|| line.to_owned())
                        })
                        .collect();
                    any.then(|| lines.join("\n"))
                })
                .flatten();
            entries.push(Entry {
                block,
                text: refilled.unwrap_or(rest),
                chains,
                companion: false,
                initial,
                colour: None,
            });
        }
        let translated = entries.len();
        for b in &layout.blocks {
            if !b.protected || b.lines.len() != 1 || translations.contains_key(&b.id) {
                continue;
            }
            let text = b.lines[0].text.trim();
            if text.is_empty() || text.chars().count() > 6 {
                continue;
            }
            let beside_translation = entries[..translated].iter().any(|e| {
                let t = e.block;
                t.lines.len() <= 3
                    && (t.lines[0].baseline - b.lines[0].baseline).abs() <= 1.0
                    && (t.rect.x1 <= b.rect.x0 + 1.0 || b.rect.x1 <= t.rect.x0 + 1.0)
            });
            if !beside_translation {
                continue;
            }
            // It has to be drawn again if it moves, which is only safe for upright text in an ordinary font: a
            // bullet from a symbol font is some other character in any other font.
            let refs = extracted.glyphs.get(&b.id).map_or(&[][..], Vec::as_slice);
            let plain = !refs.is_empty()
                && refs.iter().all(|g| {
                    let run = &extracted.content.runs[g.run];
                    let name = run.font.name.to_ascii_lowercase();
                    run.angle.abs() < 0.01
                        && !["symbol", "dingbat", "wingding", "webding", "math", "extra"]
                            .iter()
                            .any(|s| name.contains(s))
                });
            let chain = fonts.chain_for(&b.style, script);
            if !plain || chain.is_empty() {
                continue;
            }
            let shaper = Shaper::new(fonts, chain.clone(), false);
            // Drawn again in a face much wider than the document's own (digits of an Arabic face are small),
            // the number would stand out from the ones of the rows around it, which are not drawn again.
            let wide = crate::fit::Measure::width(&shaper, text, b.style.font_size)
                > b.lines[0].rect.width() * 1.15 + 0.5;
            if wide || !shaper.missing(text).is_empty() {
                continue;
            }
            entries.push(Entry {
                block: b,
                text: text.into(),
                chains: vec![chain],
                companion: true,
                initial: String::new(),
                colour: None,
            });
        }

        let mut shapers: Vec<Styled> = entries
            .iter()
            .map(|e| {
                let mut shaper =
                    Styled::new(fonts, &e.chains, rtl && !e.companion).with_code_of(e.block);
                // A title set in a condensed face is drawn narrow again, so that it takes the room it took.
                // Not for text from a scan: what the scan's text layer says of the widths is rough.
                if !e.companion && !rtl && !extracted.scans.contains(&e.block.id) {
                    shaper.narrow = shaper.narrowness(e.block).unwrap_or(1.0);
                }
                shaper
            })
            .collect();
        // The page as a reader sees it: what is on it besides the text to place. A page whose columns change
        // places, or that is shown turned, is taken the way its content describes it.
        let lines: Vec<Rect> = entries
            .iter()
            .flat_map(|e| e.block.lines.iter().map(|l| l.rect))
            .collect();
        let pictures_fit = || {
            let Some(objects) = self.doc.get_in(&page.resources, "XObject") else {
                return true;
            };
            let Some(objects) = objects.as_dict() else {
                return true;
            };
            objects.values().all(|o| {
                let Ok(o) = self.doc.resolve(o) else {
                    return true;
                };
                let Object::Stream(s) = &*o else {
                    return true;
                };
                let side = |key: &str| {
                    self.doc
                        .get_in(&s.dict, key)
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0)
                        .max(0)
                };
                side("Width").saturating_mul(side("Height")) <= MOST_PICTURE
            })
        };
        let picture =
            (plan.is_none() && page.rotate % 360 == 0 && !lines.is_empty() && pictures_fit())
                .then(|| {
                    let eye = self.eye.get_or_init(|| {
                        let pages = self.doc.pages().map_or(0, |p| p.len());
                        crate::see::Eye::open(&self.doc.data, pages)
                    });
                    eye.look(layout.page as usize - 1, layout.width, layout.height)
                })
                .flatten();
        let staying: Vec<Rect> = layout
            .blocks
            .iter()
            .filter(|b| !entries.iter().any(|e| e.block.id == b.id))
            .map(|b| b.rect)
            .collect();
        // What it shows: where the ink of each line really is, the rows of dots that lead on from lines, and
        // the bodies. A picture that does not show the text where the content has it is not a picture of this
        // page as it will be read, and is not gone by.
        let seen = picture
            .map(|p| (p.find(&lines, &staying), p))
            .filter(|(seen, _)| seen.inks.iter().flatten().count() * 2 >= lines.len());
        let (picture, inks, leaders, found) = match seen {
            Some((seen, p)) => (Some(p), seen.inks, seen.leaders, seen.bodies),
            None => (None, Vec::new(), Vec::new(), Vec::new()),
        };
        // The words of a scan are covered in the colour of the paper around them, which is white only where it
        // was: paper that has yellowed is seldom of one colour from edge to edge.
        let paper_at = |r: &Rect| {
            picture
                .as_ref()
                .map_or([255; 3], |p| p.paper_near(r))
                .map(|c| real(f64::from(c) / 255.0))
                .join(" ")
        };
        // The words of a scan read off its picture are of no colour: they take the colour of the ink they stand
        // for where it is not the usual dark on light, so that light words on a dark band, or a stamp in red,
        // are written so again.
        if let Some(picture) = &picture {
            let light = |c: [u8; 3]| {
                (u32::from(c[0]) * 299 + u32::from(c[1]) * 587 + u32::from(c[2]) * 114) / 1000
            };
            for e in entries.iter_mut() {
                if !extracted.scans.contains(&e.block.id) {
                    continue;
                }
                let r = e.block.rect;
                let Some(ink) = picture.ink_in(&r) else {
                    continue;
                };
                let paper = picture.paper_near(&r);
                let coloured = ink.iter().max().unwrap_or(&0) - ink.iter().min().unwrap_or(&0) > 70;
                if light(paper) < 110 && light(ink) > light(paper) + 60 || coloured {
                    e.colour =
                        Some(u32::from(ink[0]) << 16 | u32::from(ink[1]) << 8 | u32::from(ink[2]));
                }
            }
        }
        // A face can look heavy and say it is regular: a display face drawn heavy is made that way and named
        // for nothing else. What the picture shows decides, and the translation is set in bold.
        if let Some(picture) = &picture {
            let mut at = 0;
            for (k, e) in entries.iter_mut().enumerate() {
                let lines = at..at + e.block.lines.len();
                at = lines.end;
                let style = &e.block.style;
                // Small text is drawn too few pixels high for its strokes to be told apart: a regular face can
                // look as thick as a heavy one there. Titles and headings, where heavy faces are used, are
                // large enough.
                if e.companion
                    || style.bold
                    || style.monospace
                    || style.font_size < HEAVY_FROM
                    || e.chains.is_empty()
                {
                    continue;
                }
                let mut strokes: Vec<f32> = inks[lines]
                    .iter()
                    .flatten()
                    .filter_map(|ink| picture.stroke(ink))
                    .collect();
                if strokes.is_empty() {
                    continue;
                }
                strokes.sort_by(f32::total_cmp);
                if strokes[strokes.len() / 2] < style.font_size * HEAVY {
                    continue;
                }
                let bold = TextStyle {
                    bold: true,
                    ..style.clone()
                };
                let chain = fonts.chain_for(&bold, script);
                let text = inline::strip_marks(&e.text);
                if chain.is_empty()
                    || !Shaper::new(fonts, chain.clone(), rtl)
                        .missing(&text)
                        .is_empty()
                {
                    continue;
                }
                e.chains[0] = chain;
                let mut shaper = Styled::new(fonts, &e.chains, rtl);
                if !rtl && !extracted.scans.contains(&e.block.id) {
                    shaper.narrow = shaper.narrowness(e.block).unwrap_or(1.0);
                }
                shapers[k] = shaper;
            }
        }
        let papers: Vec<Option<[u8; 3]>> = found
            .iter()
            .map(|r| picture.as_ref().and_then(|p| p.paper_around(r)))
            .collect();
        // The content of the page is written once more for each distance something moves down.
        let light = extracted
            .content
            .data
            .get(&Source::Page)
            .is_none_or(|d| d.len() <= HEAVY_CONTENT);
        let bodies: Vec<place::Body> = found
            .iter()
            .zip(&papers)
            .map(|(rect, paper)| place::Body {
                rect: *rect,
                movable: paper.is_some() && found.len() <= MOST_BODIES && light,
            })
            .collect();
        // On a scanned page nothing but the picture says where the figures are.
        let seen_obstacles: Vec<Rect>;
        let obstacles = if extracted.scans.is_empty() || picture.is_none() {
            obstacles
        } else {
            seen_obstacles = obstacles.iter().chain(&found).copied().collect();
            seen_obstacles.as_slice()
        };
        // Tables whose columns are too narrow for their translations take room from columns that have some to
        // spare. Not on a page whose columns change places, nor on a scanned one, nor where the content is long
        // (it is drawn once more for each piece of a table).
        let tables: Vec<widen::Plan> = if plan.is_none()
            && !rtl
            && page.rotate % 360 == 0
            && extracted.scans.is_empty()
            && extracted
                .content
                .data
                .get(&Source::Page)
                .is_none_or(|d| d.len() <= HEAVY_CONTENT / 4)
        {
            let wants: Vec<widen::Want> = entries
                .iter()
                .zip(&shapers)
                .filter(|(e, _)| !e.companion && e.initial.is_empty())
                .filter(|(e, _)| e.block.lines.len() == 1 || e.block.keeps_lines())
                .filter(|(e, _)| !is_stack(e.block))
                .filter_map(|(e, shaper)| {
                    let b = e.block;
                    let widest = e
                        .text
                        .split('\n')
                        .map(|l| shaper.width(l, b.style.font_size))
                        .fold(0.0, f32::max);
                    let more = widest - b.rect.width();
                    let block = layout.blocks.iter().position(|x| x.id == b.id)?;
                    (more > 0.5).then_some(widen::Want { block, more })
                })
                .collect();
            if wants.is_empty() {
                Vec::new()
            } else {
                let ink = table_ink(&extracted.content, page.crop_box);
                // Text drawn by a form would be drawn by every piece: such a table is left as it is.
                let from_forms: Vec<(f32, f32)> = extracted
                    .content
                    .runs
                    .iter()
                    .filter(|r| r.source != Source::Page)
                    .flat_map(|r| r.glyphs.iter())
                    .map(|g| {
                        let [x0, y0, x1, y1] = g.bounds;
                        (
                            (x0 + x1) / 2.0 - page.crop_box[0] as f32,
                            page.crop_box[3] as f32 - (y0 + y1) / 2.0,
                        )
                    })
                    .collect();
                widen::plan(layout, &wants, &ink)
                    .into_iter()
                    .filter(|t| !from_forms.iter().any(|&(x, y)| t.holds(x, y)))
                    .collect()
            }
        } else {
            Vec::new()
        };
        let mut tables = tables;
        let shifted = |r: &Rect| tables.iter().fold(*r, |r, t| t.rect(&r));
        let wide: Option<(crate::layout::PageLayout, Vec<Rect>, Vec<place::Body>)> =
            (!tables.is_empty()).then(|| {
                let mut moved = layout.clone();
                for t in &tables {
                    t.apply(&mut moved);
                }
                let bodies: Vec<place::Body> = bodies
                    .iter()
                    .map(|b| place::Body {
                        rect: shifted(&b.rect),
                        movable: b.movable,
                    })
                    .collect();
                let rules = tables
                    .iter()
                    .flat_map(|t| t.rules.iter().map(|r| t.rect(r)));
                (
                    moved,
                    obstacles.iter().map(shifted).chain(rules).collect(),
                    bodies,
                )
            });
        // In a language read from right to left, the dot before an item of a list stands at its right: where
        // the paper around it is of one colour it is painted over and drawn again behind the item, where the
        // lines now begin. Not on a page whose columns or tables are drawn in other places themselves.
        let marks: Vec<Option<Rect>> = entries
            .iter()
            .map(|e| {
                let b = e.block;
                if !rtl || plan.is_some() || !tables.is_empty() || e.companion {
                    return None;
                }
                if place::reads_from_the_right(b) != Some(false)
                    || !matches!(b.align, Align::Left | Align::Justify)
                {
                    return None;
                }
                let drawn = || obstacles.iter().chain(&found);
                let size = b.style.font_size;
                place::mark_beside(b, drawn())
                    .filter(|m| m.x1 <= b.rect.x0 + 0.5)
                    // One mark and no more: the squares between the entries of a legend stay where they are.
                    .filter(|m| {
                        !drawn().any(|o| {
                            o != m
                                && o.width() <= size * 3.0
                                && o.height() <= size * 3.0
                                && o.overlaps(&b.rect, 0.5)
                        })
                    })
                    .filter(|m| {
                        picture
                            .as_ref()
                            .is_some_and(|p| p.paper_around(m).is_some())
                    })
            })
            .collect();
        // The dots of one list stand under one another again: behind the item that reaches furthest. Where
        // something else stands there, the dot stays.
        let marks: Vec<Option<(Rect, f32)>> = entries
            .iter()
            .zip(&marks)
            .map(|(e, mark)| {
                let mark = (*mark)?;
                // A list: its dots stand one under another. Marks side by side are the squares of a legend
                // set in a row, and a mark alone may be anything.
                let others = || {
                    entries
                        .iter()
                        .zip(&marks)
                        .filter(|(o, _)| o.block.id != e.block.id)
                        .filter_map(|(o, other)| Some((o.block, (*other)?)))
                };
                let beside = others().any(|(o, _)| {
                    o.rect.y0 < e.block.rect.y1 - 1.0 && o.rect.y1 > e.block.rect.y0 + 1.0
                });
                let under = others().any(|(_, o)| (o.x0 - mark.x0).abs() < 1.5);
                if beside || !under {
                    return None;
                }
                let edge = entries
                    .iter()
                    .zip(&marks)
                    .filter(|(_, other)| other.is_some_and(|o| (o.x0 - mark.x0).abs() < 1.5))
                    .map(|(e, _)| e.block.rect.x1)
                    .fold(f32::MIN, f32::max);
                let there = Rect {
                    x0: edge - mark.width(),
                    x1: edge,
                    ..mark
                };
                let taken =
                    obstacles.iter().chain(&found).any(|o| {
                        *o != mark && o.overlaps(&there, 0.5) && !place::within(o, &there)
                    }) || layout
                        .blocks
                        .iter()
                        .any(|o| o.id != e.block.id && o.rect.overlaps(&there, 0.5));
                (!taken).then_some((mark, edge))
            })
            .collect();
        // The items to place, for the blocks where they stand and the bodies around them.
        macro_rules! items_of {
            ($blocks:expr, $bodies:expr) => {
            entries
            .iter()
            .zip(&shapers)
            .zip($blocks.iter())
            .zip(&marks)
            .map(|(((e, shaper), &block), mark)| place::Item {
                block,
                // No further from its mark than it was, and no further than text keeps from what is drawn.
                mark: mark.map(|(mark, edge)| {
                    let gap = (block.rect.x0 - mark.x1).min(block.style.font_size * 0.5);
                    (mark.x0, edge - mark.width() - gap)
                }),
                text: &e.text,
                measure: shaper,
                companion: e.companion,
                initial: e
                    .block
                    .initial
                    .filter(|_| !e.initial.is_empty())
                    .map(|cap| {
                        let width = shaper.width(&e.initial, cap.size);
                        crate::layout::Rect {
                            x1: cap.rect.x0 + width,
                            ..cap.rect
                        }
                    }),
                // What a scanned figure holds inside its box is not known: text in there stays in its place.
                // Nor do the words of a button or a tinted cell go lower: one line in a box little taller than
                // it, which would otherwise grow and push all below it down, away from what is drawn there.
                // They have the width of their box, though, which is theirs.
                confined: (extracted.scans.contains(&block.id)
                    && (picture.is_none()
                        || $bodies
                            .iter()
                            .any(|body| place::within(&body.rect, &block.rect))))
                    || (block.lines.len() == 1
                        && $bodies.iter().any(|body| {
                            place::within(&body.rect, &block.rect)
                                && body.rect.height() < block.style.font_size * 3.0
                        })),
                // Words of a colour of their own read off a scan, light words on a band among them, stay within
                // their box: past it the ground is another.
                boxed: extracted.scans.contains(&block.id) && e.colour.is_some(),
            })
            .collect()
        };
        }
        // How much the translations had to give up: the size they lost, by their length, and those that could
        // not be placed at all.
        let cost = |solved: &place::Solved| -> f32 {
            entries
                .iter()
                .zip(&solved.placed)
                .filter(|(e, _)| !e.companion)
                .map(|(e, placed)| {
                    let chars = e.text.chars().count() as f32;
                    match placed {
                        Some(p) => (1.0 - p.size / e.block.style.font_size).max(0.0) * chars,
                        None => 2.0 * chars,
                    }
                })
                .sum()
        };
        let blocks: Vec<&TextBlock> = entries.iter().map(|e| e.block).collect();
        let solved = {
            let items: Vec<place::Item> = items_of!(blocks, bodies);
            place::solve_among(layout, obstacles, &bodies, &items, rtl)
        };
        // The tables are given their new widths only where the page reads better for it.
        let (solved, _, _, bodies) = match wide {
            Some((moved, moved_obstacles, moved_bodies)) => {
                let blocks: Vec<&TextBlock> = entries
                    .iter()
                    .map(|e| {
                        moved
                            .blocks
                            .iter()
                            .find(|b| b.id == e.block.id)
                            .unwrap_or(e.block)
                    })
                    .collect();
                let widened = {
                    let items: Vec<place::Item> = items_of!(blocks, moved_bodies);
                    place::solve_among(&moved, &moved_obstacles, &moved_bodies, &items, rtl)
                };
                // A table goes down only with a body that holds all of it, and is cut no further than that body
                // reaches. Any other body that moved and lies across it would be drawn in two places.
                let mut fits = true;
                for t in tables.iter_mut() {
                    for (body, by) in moved_bodies.iter().zip(&widened.moved) {
                        if by.abs() <= 0.3 || !body.rect.overlaps(&t.rect, 0.0) {
                            continue;
                        }
                        let was = Rect {
                            x0: body.rect.x0 - 1.0,
                            y0: body.rect.y0 - 1.0,
                            x1: body.rect.x1 + 1.0,
                            y1: body.rect.y1 + 1.0,
                        };
                        fits &= t.tighten(&was);
                    }
                }
                // Text in a table keeps clear of its rules where they now stand: past one lies the next column.
                for (((e, block), placed), down) in entries
                    .iter()
                    .zip(&blocks)
                    .zip(&widened.placed)
                    .zip(&widened.carried)
                {
                    let Some(p) = placed else { continue };
                    if e.companion {
                        continue;
                    }
                    for t in tables
                        .iter()
                        .filter(|t| place::within(&t.rect, &block.rect))
                    {
                        for l in &p.lines {
                            // Where the line stands on the page as it was, before its body went down.
                            let (y0, y1) = (l.baseline - down - p.size * 0.7, l.baseline - down);
                            fits &= !t.rules.iter().any(|r| {
                                let x = t.x((r.x0 + r.x1) / 2.0);
                                r.y0 < y1 && r.y1 > y0 && x > l.x + 0.3 && x < l.x + l.width - 0.3
                            });
                        }
                    }
                }
                if fits && cost(&widened) + 0.5 < cost(&solved) {
                    widened_layout = moved;
                    widened_obstacles = moved_obstacles;
                    for e in entries.iter_mut() {
                        if let Some(b) = widened_layout.blocks.iter().find(|b| b.id == e.block.id) {
                            e.block = b;
                        }
                    }
                    (
                        widened,
                        &widened_layout,
                        widened_obstacles.as_slice(),
                        moved_bodies,
                    )
                } else {
                    tables.clear();
                    (solved, layout, obstacles, bodies)
                }
            }
            None => (solved, layout, obstacles, bodies),
        };
        let placed = solved.placed;
        if let Some(fits) = self.trial.as_mut() {
            for (entry, placed) in entries.iter().zip(&placed) {
                if !entry.companion {
                    let size = entry.block.style.font_size.max(0.1);
                    let part = placed.as_ref().map_or(0.0, |p| (p.own / size).min(1.0));
                    fits.push((entry.block.id.clone(), part));
                }
            }
            return Ok(report);
        }
        // The bodies that moved: where each was, with a point of the paper around it, how far down it went (or
        // up, counted below nothing), and the colour of the paper it leaves behind.
        let lowered = |r: &Rect, by: f32| Rect {
            y0: r.y0 + by,
            y1: r.y1 + by,
            ..*r
        };
        let moves: Vec<(Rect, f32, [u8; 3])> = bodies
            .iter()
            .zip(&solved.moved)
            .zip(&papers)
            .filter(|((_, by), _)| by.abs() > 0.3)
            .map(|((body, by), paper)| {
                let r = &body.rect;
                let was = Rect {
                    x0: r.x0 - 1.0,
                    y0: r.y0 - 1.0,
                    x1: r.x1 + 1.0,
                    y1: r.y1 + 1.0,
                };
                (was, *by, paper.unwrap_or([255; 3]))
            })
            .collect();

        // How far each table went down with the body it stands in.
        let table_dy: Vec<f32> = tables
            .iter()
            .map(|t| {
                moves
                    .iter()
                    .find(|(was, _, _)| place::within(was, &t.rect))
                    .map_or(0.0, |(_, by, _)| *by)
            })
            .collect();

        // New text. Each block is drawn where its original text was drawn (right after the text object that held
        // it), so it keeps its depth: text that a later drawing covered stays covered.
        let [cx0, _, _, cy1] = page.crop_box;
        let content = &extracted.content;
        let mut removals: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
        let mut drawn_last = String::new();
        // The white that covers the words of a scanned picture where translations go. All of it is laid down
        // before any of the new text, so that no cover falls on a translation written just before it.
        let mut whites = String::new();
        // The same for text that stands inside a body that moved: laid down once the body is in its new place.
        let mut whites_after = String::new();
        // The places of the words of a scanned picture that translations go over, and how far their text was
        // carried down with a body that moved.
        let mut scan_covers: Vec<(Rect, f32)> = Vec::new();
        let mut insertions: Vec<Insertion> = Vec::new();
        let mut used_faces = BTreeSet::new();
        let mut drawn = 0usize;
        let mut first_line = 0usize;
        for (k, ((entry, shaper), placed)) in entries.iter().zip(&shapers).zip(&placed).enumerate()
        {
            let b = entry.block;
            let own = entry.colour.unwrap_or(b.style.color);
            let line0 = first_line;
            first_line += b.lines.len();
            let carried = solved.carried[k];
            let Some(placed) = placed else {
                if !entry.companion {
                    report.kept.push(Issue::DoesNotFit { id: b.id.clone() });
                }
                continue;
            };
            // A companion whose line stayed where it was is left alone.
            if entry.companion && placed.shift.abs() < 0.3 {
                continue;
            }
            let refs = extracted.glyphs.get(&b.id).map_or(&[][..], Vec::as_slice);
            for g in refs {
                removals.entry(g.run).or_default().insert(g.glyph);
            }
            // A heading that is underlined: the rule goes with the words it was drawn under, and one as
            // long as the new words is drawn under them.
            let underlined = underlines(b, content, page.crop_box);
            for (under, line) in underlined.iter().flatten().zip(&b.lines) {
                let out = if carried > 0.3 {
                    &mut whites_after
                } else {
                    &mut whites
                };
                let r = &under.rule;
                writeln!(
                    out,
                    "{} rg {} {} {} {} re f",
                    paper_at(&line.rect),
                    real(cx0 + f64::from(r.x0 - 0.5)),
                    real(cy1 - f64::from(r.y1 + 0.5 + carried)),
                    real(f64::from(r.width() + 1.0)),
                    real(f64::from(r.height() + 1.0))
                )
                .unwrap();
            }
            // The letters are drawn as narrow as the placement measured them.
            let (size, squeeze) = (placed.size, placed.squeeze * shaper.narrow);
            // The original may have been drawn under a clipping path (a printable area, a frame). A translation
            // that reaches past it would be cut there, so it is drawn after the page's own content instead.
            // The same goes for a background painted later (the white ground of a figure further down): it left
            // the original alone, but would cover a translation that grew onto it.
            let last_run = refs.iter().map(|g| g.run).max().unwrap_or(0);
            let was = [
                cx0 as f32 + b.rect.x0,
                cy1 as f32 - b.rect.y1,
                cx0 as f32 + b.rect.x1,
                cy1 as f32 - b.rect.y0,
            ];
            let touches = |p: &[f32; 4], r: &[f32; 4]| {
                p[0] < r[2] - 1.0 && p[2] > r[0] + 1.0 && p[1] < r[3] - 1.0 && p[3] > r[1] + 1.0
            };
            let covers: Vec<[f32; 4]> = content
                .paths
                .iter()
                .filter(|p| p.filled && p.after > last_run && !touches(&p.bounds, &was))
                .map(|p| p.bounds)
                .collect();
            // Text of a column that moved is drawn after the page's own content as well: the place its original
            // was drawn in belongs to the column, and that is drawn somewhere else.
            // So is text read from a scanned page: it goes on top of the picture, over the picture's own words.
            let scan = extracted.scans.contains(&b.id);
            // And text in or near the old or the new place of a body that moved: the paper painted over the old
            // place, and the body drawn in its new one, come after the page's own content.
            let reach = placed.lines.iter().fold(b.rect, |r, l| {
                r.union(&Rect {
                    x0: l.x,
                    y0: l.baseline - size,
                    x1: l.x + l.width,
                    y1: l.baseline + size * 0.3,
                })
            });
            // And text whose mark changes sides: it reaches into the place the mark is painted out of.
            let by_a_move = carried > 0.3
                || marks[k].is_some()
                || moves
                    .iter()
                    .any(|(was, by, _)| was.union(&lowered(was, *by)).overlaps(&reach, -2.0));
            // And text in a table cut into pieces: its original place is drawn somewhere else.
            let in_table = tables
                .iter()
                .any(|t| t.holds((b.rect.x0 + b.rect.x1) / 2.0, (b.rect.y0 + b.rect.y1) / 2.0));
            // And text with a rule of its own under it: the old rule is painted out after the page's own
            // content, and would take the new one with it.
            let at = if in_column.contains(&b.id)
                || scan
                || by_a_move
                || in_table
                || underlined.is_some()
            {
                None
            } else {
                insertion_point(content, refs)
            };
            let at = at.filter(|(_, _, clip)| {
                placed.lines.iter().all(|line| {
                    let (x, y) = (cx0 as f32 + line.x, cy1 as f32 - line.baseline);
                    let ink = [x, y - size * 0.25, x + line.width, y + size * 0.75];
                    x >= clip[0] - 1.0
                        && x + line.width <= clip[2] + 1.0
                        && y - size * 0.25 >= clip[1] - 1.0
                        && y + size * 0.75 <= clip[3] + 1.0
                        && !covers.iter().any(|p| touches(p, &ink))
                })
            });
            // Smaller letters have thinner strokes and look paler than the text around them. They are drawn a
            // little heavier and a little darker, the more so the smaller they got, so that they read as well as
            // they did.
            let lost = (b.style.font_size - size).max(0.0);
            let pen = if lost > b.style.font_size * MUCH_SMALLER {
                PEN * lost
            } else {
                0.0
            };
            let darker = if pen > 0.0 {
                f64::from(size / b.style.font_size)
            } else {
                1.0
            };
            let ink = |c: u32| {
                [(c >> 16) & 0xFF, (c >> 8) & 0xFF, c & 0xFF]
                    .map(|v| real(f64::from(v) / 255.0 * darker))
            };
            let rgb = ink(own);
            // Inserted right after an operator: start on a new line so the two never run together.
            let mut draw = String::from("\nq ");
            if let Some((_, ctm, _)) = &at
                && let Some(inv) = invert(ctm)
            {
                writeln!(draw, "{} cm", inv.map(real).join(" ")).unwrap();
            }
            if scan {
                // The words of the original are in the picture: they are taken out of it, or covered, each line
                // with a little room around it for the strokes that reach above and below. Where the page was
                // looked at, the place is the box of the ink that was seen there.
                let (dx, dy) = (b.style.font_size * 0.3, b.style.font_size * 0.22);
                for (n, line) in b.lines.iter().enumerate() {
                    let r = match inks.get(line0 + n) {
                        Some(Some(ink)) => Rect {
                            x0: ink.x0.min(line.rect.x0) - 1.0,
                            y0: ink.y0.min(line.rect.y0) - 1.0,
                            x1: ink.x1.max(line.rect.x1) + 1.0,
                            y1: ink.y1.max(line.rect.y1) + 1.0,
                        },
                        Some(None) => line.rect,
                        None => Rect {
                            x0: line.rect.x0 - dx,
                            y0: line.rect.y0 - dy,
                            x1: line.rect.x1 + dx,
                            y1: line.rect.y1 + dy,
                        },
                    };
                    let mut cover = |r: &Rect| scan_covers.push((*r, carried));
                    cover(&r);
                    // A row of dots that led on from the line gives way to a longer line: as much of it is
                    // covered as the new text takes, and a little more, so that the dots begin after a space.
                    if let Some(Some(dots)) = leaders.get(line0 + n) {
                        let reach = placed
                            .lines
                            .iter()
                            .filter(|l| {
                                let foot = l.baseline - placed.shift;
                                foot > dots.y0 - size && foot < dots.y1 + size * 0.5
                            })
                            .map(|l| l.x + l.width + size * 0.4)
                            .fold(0.0, f32::max);
                        if reach > dots.x0 {
                            cover(&Rect {
                                x0: dots.x0 - 1.0,
                                y0: dots.y0 - 1.0,
                                x1: reach.min(dots.x1 + 1.0),
                                y1: dots.y1 + 1.0,
                            });
                        }
                    }
                }
            }
            // Text state is part of the graphics state the original may have left set.
            writeln!(
                draw,
                "{} {} {} rg 0 Tc 0 Tw {} Tz 0 Ts 0 Tr",
                rgb[0],
                rgb[1],
                rgb[2],
                real(f64::from(squeeze * 100.0))
            )
            .unwrap();
            if pen > 0.0 {
                writeln!(
                    draw,
                    "{} RG {} w 1 j [] 0 d",
                    rgb.join(" "),
                    real(f64::from(pen))
                )
                .unwrap();
            }
            draw.push_str("BT\n");
            if let Some(cap) = b.initial.filter(|_| !entry.initial.is_empty()) {
                let shaped = shaper.of(0).shape_line(&entry.initial, cap.size);
                let (px, py) = (
                    cx0 + f64::from(cap.rect.x0),
                    cy1 - f64::from(cap.rect.y1 + placed.shift),
                );
                writeln!(
                    draw,
                    "{} Tz 1 0 0 1 {} {} Tm",
                    real(f64::from(shaper.narrow * 100.0)),
                    real(px),
                    real(py)
                )
                .unwrap();
                for run in &shaped.runs {
                    self.font_ref(run.face);
                    used_faces.insert(run.face);
                    let font = &fonts.faces()[run.face].font;
                    let embedder = &mut self.embedders.get_mut(&run.face).unwrap().0;
                    write_run(&mut draw, run, font, embedder, cap.size, 0.0);
                }
                writeln!(draw, "{} Tz", real(f64::from(squeeze * 100.0))).unwrap();
            }
            // The pen is for the text that got smaller, not for an initial that kept its size.
            if pen > 0.0 {
                draw.push_str("2 Tr\n");
            }
            // The width of the pen the letters are being drawn with.
            let mut stroke = pen;
            // Words set apart inside the block may have a colour of their own.
            let mut colour = own;
            for line in &placed.lines {
                // Each stretch of the line in the fonts of its style.
                // What stands raised or lowered is set smaller, as an index or an exponent is.
                let shift_of = |style: usize| {
                    style
                        .checked_sub(1)
                        .and_then(|k| b.inline.get(k))
                        .map_or(0, |s| s.shift)
                };
                let size_of = |style: usize| {
                    if shift_of(style) == 0 {
                        size
                    } else {
                        size * SCRIPT_SIZE
                    }
                };
                let shaped: Vec<_> = inline::pieces(&line.text)
                    .into_iter()
                    .map(|(style, text)| (style, shaper.of(style).shape_line(text, size_of(style))))
                    .collect();
                // Justified lines spread the free space over their spaces. A line far too short for that (the
                // words would drift apart) is left ragged.
                let spaces = shaped
                    .iter()
                    .flat_map(|(_, piece)| &piece.runs)
                    .flat_map(|r| &r.glyphs)
                    .filter(|g| g.text == " ")
                    .count();
                let per_space = match line.fill {
                    Some(fill)
                        if spaces > 0 && fill > line.width && fill - line.width < fill * 0.25 =>
                    {
                        // The scaling of the letters applies to this too, so it is taken out again.
                        (fill - line.width) / spaces as f32 / squeeze
                    }
                    _ => 0.0,
                };
                // A line set from the right grows to the left by what it is stretched.
                let grown = match line.fill {
                    Some(fill) if line.from_right && per_space > 0.0 => fill - line.width,
                    _ => 0.0,
                };
                let (px, py) = (
                    cx0 + f64::from(line.x - grown),
                    cy1 - f64::from(line.baseline),
                );
                writeln!(draw, "1 0 0 1 {} {} Tm", real(px), real(py)).unwrap();
                for (style, piece) in &shaped {
                    let wanted = style
                        .checked_sub(1)
                        .and_then(|k| b.inline.get(k))
                        .map_or(own, |s| s.color);
                    if wanted != colour && !piece.runs.is_empty() {
                        colour = wanted;
                        let c = ink(colour).join(" ");
                        writeln!(draw, "{c} rg {c} RG").unwrap();
                    }
                    let heavy = style
                        .checked_sub(1)
                        .and_then(|k| b.inline.get(k))
                        .map_or(b.style.bold, |s| s.bold);
                    let rise = match shift_of(*style) {
                        0 => 0.0,
                        1.. => size * SCRIPT_RISE,
                        _ => -size * SCRIPT_DROP,
                    };
                    if rise != 0.0 && !piece.runs.is_empty() {
                        writeln!(draw, "{} Ts", real(f64::from(rise))).unwrap();
                    }
                    for run in &piece.runs {
                        self.font_ref(run.face);
                        used_faces.insert(run.face);
                        let face = &fonts.faces()[run.face];
                        // Bold words in a writing whose font has no bold are drawn with a pen around the
                        // letters, as heavy as a bold face is against its regular.
                        let wanted = if heavy && !face.bold && !face.symbols {
                            pen + size * FAUX_BOLD
                        } else {
                            pen
                        };
                        if (wanted - stroke).abs() > 0.001 {
                            stroke = wanted;
                            if stroke > 0.0 {
                                let c = ink(colour).join(" ");
                                writeln!(
                                    draw,
                                    "{c} RG {} w 1 j [] 0 d 2 Tr",
                                    real(f64::from(stroke))
                                )
                                .unwrap();
                            } else {
                                draw.push_str("0 Tr\n");
                            }
                        }
                        let embedder = &mut self.embedders.get_mut(&run.face).unwrap().0;
                        write_run(
                            &mut draw,
                            run,
                            &face.font,
                            embedder,
                            size_of(*style),
                            per_space,
                        );
                    }
                    if rise != 0.0 && !piece.runs.is_empty() {
                        draw.push_str("0 Ts\n");
                    }
                }
            }
            draw.push_str("ET\n");
            if let Some((under, first)) = underlined
                .as_deref()
                .and_then(|u| u.first())
                .zip(b.lines.first())
            {
                let colour = under.colour.map(|c| real(f64::from(c) / 255.0)).join(" ");
                let (drop, thick) = (under.rule.y0 - first.baseline, under.rule.height().max(0.3));
                for line in &placed.lines {
                    // As far as the line is drawn: a justified line is spread to its measure.
                    let width = line
                        .fill
                        .filter(|f| *f > line.width && *f - line.width < *f * 0.25)
                        .unwrap_or(line.width);
                    let x = if line.from_right {
                        line.x - (width - line.width)
                    } else {
                        line.x
                    };
                    writeln!(
                        draw,
                        "{colour} rg {} {} {} {} re f",
                        real(cx0 + f64::from(x)),
                        real(cy1 - f64::from(line.baseline + drop + thick)),
                        real(f64::from(width)),
                        real(f64::from(thick))
                    )
                    .unwrap();
                }
            }
            draw.push_str("Q\n");
            drawn += 1;
            if !entry.companion {
                report.replaced.push(b.id.clone());
                report.set.push(SetAs {
                    size,
                    squeeze,
                    lines: placed.lines.len() as u32,
                });
            }
            match at {
                Some((at, _, _)) => insertions.push(Insertion {
                    source: Source::Page,
                    at,
                    data: draw.into_bytes(),
                }),
                None => drawn_last.push_str(&draw),
            }
        }
        // On a mirrored page the page's own content is drawn once for what stays and once for each column, and
        // each time without the text of the others, so that no text is in the file twice.
        let without = |plan: &mirror::Plan, column: Option<usize>| {
            let mut out = removals.clone();
            for (r, run) in content.runs.iter().enumerate() {
                if run.source != Source::Page {
                    continue;
                }
                for (g, glyph) in run.glyphs.iter().enumerate() {
                    let [x0, y0, x1, y1] = glyph.bounds;
                    let (x, y) = ((x0 + x1) / 2.0 - cx0 as f32, cy1 as f32 - (y0 + y1) / 2.0);
                    if plan.column_at(x, y) != column {
                        out.entry(r).or_default().insert(g);
                    }
                }
            }
            out
        };
        // On a page where bodies moved, the page's own content is drawn once for what stays and once for each
        // distance something went down, and here too no text is in the file twice. `step` is that distance, or
        // `None` for what stays.
        let steps: Vec<f32> = {
            let mut steps: Vec<f32> = moves.iter().map(|(_, by, _)| *by).collect();
            steps.sort_by(f32::total_cmp);
            steps.dedup_by(|a, b| (*a - *b).abs() < 0.01);
            steps
        };
        let step_of = |by: f32| steps.iter().position(|s| (s - by).abs() < 0.01);
        let apart = |step: Option<usize>| {
            let mut out = removals.clone();
            for (r, run) in content.runs.iter().enumerate() {
                if run.source != Source::Page {
                    continue;
                }
                for (g, glyph) in run.glyphs.iter().enumerate() {
                    let [x0, y0, x1, y1] = glyph.bounds;
                    let (x, y) = ((x0 + x1) / 2.0 - cx0 as f32, cy1 as f32 - (y0 + y1) / 2.0);
                    let of = moves
                        .iter()
                        .find(|(was, _, _)| {
                            x >= was.x0 && x <= was.x1 && y >= was.y0 && y <= was.y1
                        })
                        .and_then(|(_, by, _)| step_of(*by));
                    if of != step {
                        out.entry(r).or_default().insert(g);
                    }
                }
            }
            out
        };
        // On a page whose tables were cut into pieces, each piece is drawn without the text of the others, and
        // what is not in a table without the text of any.
        let of_glyph = |r: usize, g: usize| -> Option<(usize, usize)> {
            let [x0, y0, x1, y1] = content.runs[r].glyphs[g].bounds;
            let (x, y) = ((x0 + x1) / 2.0 - cx0 as f32, cy1 as f32 - (y0 + y1) / 2.0);
            tables.iter().enumerate().find_map(|(t, plan)| {
                plan.holds(x, y)
                    .then(|| (t, plan.piece_at(x, y).unwrap_or(usize::MAX)))
            })
        };
        let in_pieces = |which: Option<(usize, usize)>| {
            let mut out = removals.clone();
            for (r, run) in content.runs.iter().enumerate() {
                if run.source != Source::Page {
                    continue;
                }
                for g in 0..run.glyphs.len() {
                    if of_glyph(r, g) != which {
                        out.entry(r).or_default().insert(g);
                    }
                }
            }
            out
        };
        let mut edited = match &plan {
            Some(plan) => edit(content, &without(plan, None), &insertions),
            None if !tables.is_empty() => {
                let mut set = in_pieces(None);
                if !moves.is_empty() {
                    for (r, glyphs) in apart(None) {
                        set.entry(r).or_default().extend(glyphs);
                    }
                }
                edit(content, &set, &insertions)
            }
            None if !moves.is_empty() => edit(content, &apart(None), &insertions),
            None => edit(content, &removals, &insertions),
        };

        if drawn == 0 {
            return Ok(report);
        }

        // Form XObjects that lost text.
        for (source, data) in edited.iter() {
            if let Source::Form(id) = source
                && self.forms_done.insert(*id)
            {
                let Object::Stream(original) = self.saver.get(*id)? else {
                    continue;
                };
                let mut dict = original.dict.clone();
                for key in ["Filter", "DecodeParms", "Length"] {
                    dict.remove(key.as_bytes());
                }
                dict.insert(b"Filter".to_vec(), Object::Name(b"FlateDecode".to_vec()));
                self.saver.set(
                    *id,
                    Object::Stream(Stream {
                        dict,
                        data: celsus_pdf::filters::deflate(data),
                    }),
                );
            }
        }

        // The page: original content (edited) wrapped in q/Q so its graphics state cannot leak, then the new text.
        let original = match edited.remove(&Source::Page) {
            Some(d) => d,
            None => extracted
                .content
                .data
                .get(&Source::Page)
                .cloned()
                .unwrap_or_default(),
        };
        // Close any graphics states the original leaves open (and with them its clipping paths), then our own.
        let wrapped = |out: &mut Vec<u8>, data: &[u8]| {
            let open = celsus_pdf::content::parse(data)
                .iter()
                .fold(0usize, |depth, op| match op.operator.as_slice() {
                    b"q" => depth + 1,
                    b"Q" => depth.saturating_sub(1),
                    _ => depth,
                });
            out.extend_from_slice(b"q\n");
            out.extend_from_slice(data);
            out.push(b'\n');
            out.extend_from_slice(&b"Q\n".repeat(open + 1));
        };
        // Content drawn again in another place takes the page's patterns with it only inside a form of its own:
        // a pattern is laid out in the space of the page or form that uses it, and moving the content with `cm`
        // moves what is filled but not its pattern (a bar's lettering, a texture), which then shows wrong.
        let patterned = self
            .doc
            .get_in(&page.resources, "Pattern")
            .and_then(|p| p.as_dict().map(|d| !d.is_empty()))
            .unwrap_or(false);
        let mut forms: Vec<(Vec<u8>, ObjRef)> = Vec::new();
        let mut moved = |saver: &mut Saver<'d>, out: &mut Vec<u8>, data: &[u8]| {
            if !patterned {
                wrapped(out, data);
                return;
            }
            let mut body = Vec::new();
            wrapped(&mut body, data);
            let form = saver.add(Object::Stream(Stream {
                dict: [
                    (b"Type".to_vec(), Object::Name(b"XObject".to_vec())),
                    (b"Subtype".to_vec(), Object::Name(b"Form".to_vec())),
                    (
                        b"BBox".to_vec(),
                        Object::Array([-32768, -32768, 32768, 32768].map(Object::Int).to_vec()),
                    ),
                    (b"Resources".to_vec(), Object::Dict(page.resources.clone())),
                    (b"Filter".to_vec(), Object::Name(b"FlateDecode".to_vec())),
                ]
                .into_iter()
                .collect(),
                data: celsus_pdf::filters::deflate(&body),
            }));
            let name = format!("CelsusMoved{}", forms.len()).into_bytes();
            out.push(b'/');
            out.extend_from_slice(&name);
            out.extend_from_slice(b" Do\n");
            forms.push((name, form));
        };
        let mut stream = Vec::new();
        // The strip of a table from `x0` to `x1`, `dy` lower than it was.
        let strip = |t: &widen::Plan, x0: f32, x1: f32, dy: f32| {
            format!(
                "{} {} {} {} re\n",
                real(cx0 + f64::from(x0)),
                real(cy1 - f64::from(t.rect.y1 + dy)),
                real(f64::from(x1 - x0)),
                real(f64::from(t.rect.y1 - t.rect.y0))
            )
        };
        match &plan {
            None if !tables.is_empty() => {
                // What stays: everything but the tables.
                let mut rest = String::from("q\n-32768 -32768 65536 65536 re\n");
                for t in &tables {
                    rest.push_str(&strip(t, t.rect.x0, t.rect.x1, 0.0));
                }
                rest.push_str("W* n\n");
                stream.extend_from_slice(rest.as_bytes());
                wrapped(&mut stream, &original);
                stream.extend_from_slice(b"Q\n");
            }
            None => wrapped(&mut stream, &original),
            Some(plan) => {
                // The strip of a column in each stretch of the page where the columns stand, moved by `dx`.
                let strips = |column: &mirror::Column, dx: f32| -> String {
                    plan.bands
                        .iter()
                        .map(|&(y0, y1)| {
                            format!(
                                "{} {} {} {} re\n",
                                real(cx0 + f64::from(column.x0 + dx)),
                                real(cy1 - f64::from(y1)),
                                real(f64::from(column.x1 - column.x0)),
                                real(f64::from(y1 - y0))
                            )
                        })
                        .collect()
                };
                // What stays: everything but the columns.
                let mut rest = String::from("q\n-32768 -32768 65536 65536 re\n");
                for column in &plan.columns {
                    rest.push_str(&strips(column, 0.0));
                }
                rest.push_str("W* n\n");
                stream.extend_from_slice(rest.as_bytes());
                wrapped(&mut stream, &original);
                stream.extend_from_slice(b"Q\n");
                // Each column, in its new place.
                for (i, column) in plan.columns.iter().enumerate() {
                    let own = edit(content, &without(plan, Some(i)), &[])
                        .remove(&Source::Page)
                        .unwrap_or_default();
                    let lead = format!(
                        "q\n{}W n\n1 0 0 1 {} 0 cm\n",
                        strips(column, column.dx),
                        real(f64::from(column.dx))
                    );
                    stream.extend_from_slice(lead.as_bytes());
                    moved(&mut self.saver, &mut stream, &own);
                    stream.extend_from_slice(b"Q\n");
                }
            }
        }
        // The old place of each body that moved is painted over with the paper around it.
        for (was, _, paper) in &moves {
            let colour = paper.map(|v| real(f64::from(v) / 255.0)).join(" ");
            let fill = format!(
                "q {colour} rg {} {} {} {} re f Q\n",
                real(cx0 + f64::from(was.x0)),
                real(cy1 - f64::from(was.y1)),
                real(f64::from(was.x1 - was.x0)),
                real(f64::from(was.y1 - was.y0))
            );
            stream.extend_from_slice(fill.as_bytes());
        }
        // The words of a scanned picture that can be taken apart are taken out of it, so that the paper shows
        // as it is; elsewhere (a picture in one bit a pixel, whose paper is white, or one in a form that is not
        // read) they are covered in the colour of the paper around them.
        if !scan_covers.is_empty() {
            let mut seen = BTreeSet::new();
            let mut scans: Vec<crate::erase::Scan> = extracted
                .content
                .pictures
                .iter()
                .filter(|(id, _)| seen.insert(*id))
                .filter_map(|(id, ctm)| crate::erase::Scan::open(self.doc, *id, ctm))
                .collect();
            for (r, carried) in &scan_covers {
                let on_page = [
                    cx0 + f64::from(r.x0),
                    cy1 - f64::from(r.y1),
                    cx0 + f64::from(r.x1),
                    cy1 - f64::from(r.y0),
                ];
                if scans.iter_mut().any(|s| s.clear(on_page)) {
                    continue;
                }
                let out = if *carried > 0.3 {
                    &mut whites_after
                } else {
                    &mut whites
                };
                writeln!(
                    out,
                    "{} rg {} {} {} {} re f",
                    paper_at(r),
                    real(cx0 + f64::from(r.x0)),
                    real(cy1 - f64::from(r.y1 + carried)),
                    real(f64::from(r.x1 - r.x0)),
                    real(f64::from(r.y1 - r.y0))
                )
                .unwrap();
            }
            for scan in scans.into_iter().filter(crate::erase::Scan::changed) {
                let id = scan.id;
                if let Some(stream) = scan
                    .finish()
                    .and_then(|jpeg| celsus_pdf::image::jpeg_xobject(&jpeg))
                {
                    self.saver.set(id, Object::Stream(stream));
                }
            }
        }
        if !whites.is_empty() {
            stream.extend_from_slice(format!("q\n{whites}Q\n").as_bytes());
        }
        // Then each body in its new place: the page's content once more, moved down, and of it only what shows
        // through the new places of the bodies that went this far.
        for (n, step) in steps.iter().enumerate() {
            let mut lead = String::from("q\n");
            for (was, _, _) in moves.iter().filter(|(_, by, _)| step_of(*by) == Some(n)) {
                writeln!(
                    lead,
                    "{} {} {} {} re",
                    real(cx0 + f64::from(was.x0)),
                    real(cy1 - f64::from(was.y1 + step)),
                    real(f64::from(was.x1 - was.x0)),
                    real(f64::from(was.y1 - was.y0))
                )
                .unwrap();
            }
            // A table that went down with a body is drawn in pieces of its own: it is left out here.
            let mut clip = "W";
            for (ti, t) in tables.iter().enumerate() {
                if step_of(table_dy[ti]) == Some(n) {
                    lead.push_str(&strip(t, t.rect.x0, t.rect.x1, *step));
                    clip = "W*";
                }
            }
            writeln!(lead, "{clip} n\n1 0 0 1 0 {} cm", real(f64::from(-step))).unwrap();
            let mut set = apart(Some(n));
            if !tables.is_empty() {
                for (r, glyphs) in in_pieces(None) {
                    set.entry(r).or_default().extend(glyphs);
                }
            }
            let own = edit(content, &set, &[])
                .remove(&Source::Page)
                .or_else(|| extracted.content.data.get(&Source::Page).cloned())
                .unwrap_or_default();
            stream.extend_from_slice(lead.as_bytes());
            moved(&mut self.saver, &mut stream, &own);
            stream.extend_from_slice(b"Q\n");
        }
        // The tables, cut into pieces, each piece in its new place: after the bodies that moved, as a table may
        // have gone down with the one it stands in.
        if !tables.is_empty() {
            let page_of = |set: &BTreeMap<usize, BTreeSet<usize>>| {
                edit(content, set, &[])
                    .remove(&Source::Page)
                    .or_else(|| extracted.content.data.get(&Source::Page).cloned())
                    .unwrap_or_default()
            };
            let bare = page_of(&in_pieces(Some((usize::MAX, usize::MAX))));
            for (ti, t) in tables.iter().enumerate() {
                let dy = table_dy[ti];
                // Each piece in its new place.
                for (pi, piece) in t.pieces.iter().enumerate() {
                    if piece.x1 - piece.x0 < 0.01 {
                        continue;
                    }
                    let own = page_of(&in_pieces(Some((ti, pi))));
                    let lead = format!(
                        "q\n{}W n\n1 0 0 1 {} {} cm\n",
                        strip(
                            t,
                            piece.x0 + piece.dx - widen::OVERLAP,
                            piece.x1 + piece.dx + widen::OVERLAP,
                            dy
                        ),
                        real(f64::from(piece.dx)),
                        real(f64::from(-dy))
                    );
                    stream.extend_from_slice(lead.as_bytes());
                    moved(&mut self.saver, &mut stream, &own);
                    stream.extend_from_slice(b"Q\n");
                }
                // The slivers drawn wider, with no text in them.
                for f in &t.fillers {
                    let k = f64::from(f.to.1 - f.to.0) / f64::from(f.from.1 - f.from.0);
                    let e = (cx0 + f64::from(f.to.0)) - (cx0 + f64::from(f.from.0)) * k;
                    let lead = format!(
                        "q\n{}W n\n{} 0 0 1 {} {} cm\n",
                        strip(t, f.to.0 - widen::OVERLAP, f.to.1 + widen::OVERLAP, dy),
                        real(k),
                        real(e),
                        real(f64::from(-dy))
                    );
                    stream.extend_from_slice(lead.as_bytes());
                    moved(&mut self.saver, &mut stream, &bare);
                    stream.extend_from_slice(b"Q\n");
                }
            }
        }
        // The marks that change sides, each as far down as its item went: painted over where it was, and the
        // page's content once more without its text, moved, of which only what shows through their new places.
        let turned: Vec<(Rect, f32, f32, [u8; 3])> = marks
            .iter()
            .zip(&placed)
            .zip(&solved.carried)
            .filter(|((_, placed), _)| placed.is_some())
            .filter_map(|((mark, _), carried)| {
                let (mark, edge) = (*mark)?;
                let paper = picture.as_ref()?.paper_around(&mark)?;
                let was = Rect {
                    x0: mark.x0 - 0.7,
                    y0: mark.y0 - 0.7 + carried,
                    x1: mark.x1 + 0.7,
                    y1: mark.y1 + 0.7 + carried,
                };
                Some((was, edge - mark.x1, *carried, paper))
            })
            .collect();
        if !turned.is_empty() {
            let mut bare = removals.clone();
            for (r, run) in content.runs.iter().enumerate() {
                if run.source == Source::Page {
                    bare.entry(r).or_default().extend(0..run.glyphs.len());
                }
            }
            let own = edit(content, &bare, &[])
                .remove(&Source::Page)
                .or_else(|| extracted.content.data.get(&Source::Page).cloned())
                .unwrap_or_default();
            let re = |r: &Rect, dx: f32| {
                format!(
                    "{} {} {} {} re",
                    real(cx0 + f64::from(r.x0 + dx)),
                    real(cy1 - f64::from(r.y1)),
                    real(f64::from(r.x1 - r.x0)),
                    real(f64::from(r.y1 - r.y0))
                )
            };
            for (was, _, _, paper) in &turned {
                let colour = paper.map(|v| real(f64::from(v) / 255.0)).join(" ");
                stream
                    .extend_from_slice(format!("q {colour} rg {} f Q\n", re(was, 0.0)).as_bytes());
            }
            let mut ways: Vec<(f32, f32)> =
                turned.iter().map(|(_, dx, dy, _)| (*dx, *dy)).collect();
            ways.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
            ways.dedup_by(|a, b| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01);
            for (dx, dy) in ways {
                let mut lead = String::from("q\n");
                for (was, _, _, _) in turned
                    .iter()
                    .filter(|(_, x, y, _)| (x - dx).abs() < 0.01 && (y - dy).abs() < 0.01)
                {
                    writeln!(lead, "{}", re(was, dx)).unwrap();
                }
                writeln!(
                    lead,
                    "W n\n1 0 0 1 {} {} cm",
                    real(f64::from(dx)),
                    real(f64::from(-dy))
                )
                .unwrap();
                stream.extend_from_slice(lead.as_bytes());
                moved(&mut self.saver, &mut stream, &own);
                stream.extend_from_slice(b"Q\n");
            }
        }
        if !whites_after.is_empty() {
            stream.extend_from_slice(format!("q\n{whites_after}Q\n").as_bytes());
        }
        stream.extend_from_slice(drawn_last.as_bytes());
        let contents = self.saver.add(Object::Stream(Stream {
            dict: [(b"Filter".to_vec(), Object::Name(b"FlateDecode".to_vec()))]
                .into_iter()
                .collect(),
            data: celsus_pdf::filters::deflate(&stream),
        }));

        let mut resources = page.resources.clone();
        let mut font_dict: Dict = self
            .doc
            .get_in(&resources, "Font")
            .and_then(|f| f.as_dict().cloned())
            .unwrap_or_default();
        for face in used_faces {
            let r = self.font_ref(face);
            font_dict.insert(format!("CelsusF{face}").into_bytes(), Object::Ref(r));
        }
        resources.insert(b"Font".to_vec(), Object::Dict(font_dict));
        if !forms.is_empty() {
            let mut xobjects: Dict = self
                .doc
                .get_in(&resources, "XObject")
                .and_then(|f| f.as_dict().cloned())
                .unwrap_or_default();
            for (name, form) in forms {
                xobjects.insert(name, Object::Ref(form));
            }
            resources.insert(b"XObject".to_vec(), Object::Dict(xobjects));
        }
        let Object::Dict(mut page_dict) = self.saver.get(page.id)? else {
            return Err(celsus_pdf::Error::Corrupt(
                "page is not a dictionary".into(),
            ));
        };
        page_dict.insert(b"Resources".to_vec(), Object::Dict(resources));
        page_dict.insert(b"Contents".to_vec(), Object::Ref(contents));
        let rewritten: Vec<Rect> = extracted
            .layout
            .blocks
            .iter()
            .filter(|b| report.replaced.contains(&b.id))
            .map(|b| b.rect)
            .collect();
        self.hide_link_frames(&mut page_dict, &rewritten, cx0, cy1)?;
        if let Some(plan) = &plan {
            self.move_annotations(&mut page_dict, plan, cx0, cy1)?;
        }
        self.saver.set(page.id, Object::Dict(page_dict));
        Ok(report)
    }

    /// A link drawn with a frame (a citation or a cross reference, as LaTeX's hyperref draws them) stays where its
    /// words were, and the translation puts other words there: its frame is taken away, so that it does not box
    /// a word it has nothing to do with. The link itself still works where it was.
    fn hide_link_frames(
        &mut self,
        page: &mut Dict,
        rewritten: &[Rect],
        cx0: f64,
        cy1: f64,
    ) -> celsus_pdf::Result<()> {
        if rewritten.is_empty() {
            return Ok(());
        }
        let mut list = match page.get(b"Annots".as_slice()) {
            Some(Object::Array(list)) => list.clone(),
            Some(Object::Ref(id)) => match self.saver.get(*id)? {
                Object::Array(list) => list,
                _ => return Ok(()),
            },
            _ => return Ok(()),
        };
        let unframe = |annotation: &mut Dict| -> bool {
            if celsus_pdf::object::get(annotation, "Subtype").and_then(Object::as_name)
                != Some(b"Link".as_slice())
            {
                return false;
            }
            let Some(rect) = celsus_pdf::object::get(annotation, "Rect")
                .and_then(celsus_pdf::object::numbers)
                .filter(|r| r.len() == 4)
            else {
                return false;
            };
            let (x, y) = (
                ((rect[0] + rect[2]) / 2.0 - cx0) as f32,
                (cy1 - (rect[1] + rect[3]) / 2.0) as f32,
            );
            let over_text = rewritten
                .iter()
                .any(|r| x >= r.x0 && x <= r.x1 && y >= r.y0 && y <= r.y1);
            if !over_text {
                return false;
            }
            annotation.insert(
                b"Border".to_vec(),
                Object::Array(vec![Object::Int(0), Object::Int(0), Object::Int(0)]),
            );
            annotation.remove(b"BS".as_slice());
            annotation.remove(b"AP".as_slice());
            true
        };
        let mut direct = false;
        for entry in &mut list {
            match entry {
                Object::Ref(id) => {
                    if let Object::Dict(mut annotation) = self.saver.get(*id)?
                        && unframe(&mut annotation)
                    {
                        self.saver.set(*id, Object::Dict(annotation));
                    }
                }
                Object::Dict(annotation) => direct |= unframe(annotation),
                _ => {}
            }
        }
        if direct {
            page.insert(b"Annots".to_vec(), Object::Array(list));
        }
        Ok(())
    }

    /// Links and notes that stand in a column go with it.
    fn move_annotations(
        &mut self,
        page: &mut Dict,
        plan: &mirror::Plan,
        cx0: f64,
        cy1: f64,
    ) -> celsus_pdf::Result<()> {
        let mut list = match page.get(b"Annots".as_slice()) {
            Some(Object::Array(list)) => list.clone(),
            Some(Object::Ref(id)) => match self.saver.get(*id)? {
                Object::Array(list) => list,
                _ => return Ok(()),
            },
            _ => return Ok(()),
        };
        let slide = |annotation: &mut Dict| -> bool {
            let numbers = |key: &str| {
                celsus_pdf::object::get(annotation, key).and_then(celsus_pdf::object::numbers)
            };
            let Some(rect) = numbers("Rect").filter(|r| r.len() == 4) else {
                return false;
            };
            let (x, y) = (
                (rect[0] + rect[2]) / 2.0 - cx0,
                cy1 - (rect[1] + rect[3]) / 2.0,
            );
            let Some(column) = plan.column_at(x as f32, y as f32) else {
                return false;
            };
            let dx = f64::from(plan.columns[column].dx);
            // Every other number is a distance from the left.
            let slid = |values: Vec<f64>| {
                Object::Array(
                    values
                        .iter()
                        .enumerate()
                        .map(|(i, v)| Object::Real(if i % 2 == 0 { v + dx } else { *v }))
                        .collect(),
                )
            };
            let quads = numbers("QuadPoints");
            annotation.insert(b"Rect".to_vec(), slid(rect));
            if let Some(quads) = quads {
                annotation.insert(b"QuadPoints".to_vec(), slid(quads));
            }
            true
        };
        let mut direct = false;
        for entry in &mut list {
            match entry {
                Object::Ref(id) => {
                    if let Object::Dict(mut annotation) = self.saver.get(*id)?
                        && slide(&mut annotation)
                    {
                        self.saver.set(*id, Object::Dict(annotation));
                    }
                }
                Object::Dict(annotation) => direct |= slide(annotation),
                _ => {}
            }
        }
        if direct {
            page.insert(b"Annots".to_vec(), Object::Array(list));
        }
        Ok(())
    }

    /// Put a redrawn picture (a JPEG or PNG) in place of the image XObject `id`. The page keeps drawing it in the same
    /// place and size, so nothing else changes.
    pub fn replace_image(&mut self, id: ObjRef, jpeg: &[u8]) -> celsus_pdf::Result<()> {
        let stream = celsus_pdf::image::xobject(jpeg).ok_or_else(|| {
            celsus_pdf::Error::Corrupt("redrawn picture is not a JPEG or PNG".into())
        })?;
        self.saver.set(id, Object::Stream(stream));
        Ok(())
    }

    /// Mark the file as written in `to` (the catalog's `/Lang`), and put the translations of the outline's titles
    /// (bookmarks) and of the document's title in place of the originals, where `translated` knows them. It is
    /// given a title with its spaces collapsed, as the cache keeps headings; what it does not know stays as it
    /// was. Always worked out from the original document, so it can be done again as more becomes known.
    pub fn label(&mut self, to: &crate::Language, translated: &dyn Fn(&str) -> Option<String>) {
        /// More entries than any book's outline has; a file made to waste time stops here.
        const MOST: usize = 20_000;
        let doc = self.doc;
        let title_of = |dict: &Dict| -> Option<String> {
            let original = doc.get_in(dict, "Title")?;
            let text = celsus_pdf::object::decode_text(original.as_str_bytes()?);
            let text = text.replace('\0', "");
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            if text.is_empty() {
                return None;
            }
            let translation = inline::strip_marks(&translated(&text)?);
            let translation = translation.trim();
            (!translation.is_empty() && translation != text).then(|| translation.to_owned())
        };
        let retitle = |saver: &mut Saver, id: ObjRef, title: String| {
            if let Ok(Object::Dict(mut dict)) = saver.get(id) {
                dict.insert(
                    b"Title".to_vec(),
                    Object::String(celsus_pdf::object::encode_text(&title)),
                );
                saver.set(id, Object::Dict(dict));
            }
        };

        let Some(root) = doc.trailer.get(&b"Root"[..]).and_then(Object::as_ref) else {
            return;
        };
        if let Ok(Object::Dict(mut catalog)) = self.saver.get(root) {
            catalog.insert(
                b"Lang".to_vec(),
                Object::String(to.as_str().as_bytes().to_vec()),
            );
            self.saver.set(root, Object::Dict(catalog));
        }

        // The outline is a tree of entries linked by /First and /Next.
        let outlines = doc
            .catalog()
            .ok()
            .and_then(|c| c.as_dict().and_then(|c| c.get(&b"Outlines"[..]).cloned()));
        let mut stack: Vec<ObjRef> = outlines
            .and_then(|o| doc.resolve(&o).ok())
            .and_then(|o| {
                o.as_dict()
                    .and_then(|d| d.get(&b"First"[..]))
                    .and_then(Object::as_ref)
            })
            .into_iter()
            .collect();
        let mut seen = BTreeSet::new();
        while let Some(id) = stack.pop() {
            if seen.len() >= MOST || !seen.insert(id.num) {
                continue;
            }
            let Ok(entry) = doc.get(id) else { continue };
            let Some(dict) = entry.as_dict() else {
                continue;
            };
            for key in ["Next", "First"] {
                if let Some(next) = dict.get(key.as_bytes()).and_then(Object::as_ref) {
                    stack.push(next);
                }
            }
            if let Some(title) = title_of(dict) {
                retitle(&mut self.saver, id, title);
            }
        }

        // The document's title, when its information dictionary is an object of its own.
        if let Some(info) = doc.trailer.get(&b"Info"[..]).and_then(Object::as_ref)
            && let Ok(dict) = doc.get(info)
            && let Some(title) = dict.as_dict().and_then(title_of)
        {
            retitle(&mut self.saver, info, title);
        }
    }

    /// Embed the fonts and produce the new file.
    pub fn finish(mut self) -> celsus_pdf::Result<Vec<u8>> {
        let mut saver = std::mem::replace(&mut self.saver, Saver::new(self.doc));
        self.embed(&mut saver);
        saver.save()
    }

    /// The file as it stands, with the pages translated so far, while the writer goes on. For showing a long
    /// translation as it grows.
    pub fn snapshot(&self) -> celsus_pdf::Result<Vec<u8>> {
        // The fonts go into a copy: they are written again, with more glyphs, the next time.
        let mut saver = self.saver.clone();
        self.embed(&mut saver);
        saver.save()
    }

    /// Put the fonts used so far, each cut down to the glyphs it needed, into `saver`.
    fn embed(&self, saver: &mut Saver) {
        let mut faces: Vec<usize> = self.embedders.keys().copied().collect();
        faces.sort_unstable();
        for face in faces {
            let (embedder, target) = &self.embedders[&face];
            let written = &self.fonts.faces()[face];
            let name = if written.postscript.is_empty() {
                std::path::Path::new(&written.name)
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| format!("CelsusFont{face}"))
            } else {
                written.postscript.clone()
            };
            embedder.write(saver, &name, *target);
        }
    }
}

/// A contents entry keeps its row of dots as long as the room allows: the translated title is longer or shorter
/// than the original one, so the dots between it and the page number are counted again for `width`.
/// The fonts the pages of a document name in their resources.
fn document_fonts(doc: &Document) -> Vec<Font> {
    // More than any book has; a file made to waste time stops here.
    const MOST: usize = 4096;
    let mut seen = BTreeSet::new();
    let mut fonts = Vec::new();
    for page in doc.pages().unwrap_or_default() {
        let Some(named) = doc.get_in(&page.resources, "Font") else {
            continue;
        };
        let Some(named) = named.as_dict() else {
            continue;
        };
        for entry in named.values() {
            let id = entry.as_ref();
            if fonts.len() >= MOST || id.is_some_and(|id| !seen.insert(id)) {
                continue;
            }
            if let Some(dict) = doc.resolve(entry).ok().as_deref().and_then(Object::as_dict) {
                fonts.push(Font::load(doc, dict, id));
            }
        }
    }
    fonts
}

/// The fonts of a block: of its own style, and of each style of the words set apart inside it. Text measured
/// with it says with marks where each style begins (see [`crate::inline`]).
struct Styled<'f> {
    shapers: Vec<Shaper<'f>>,
    /// The styles set in a monospaced face inside the block: code, kept whole on a line.
    code: Vec<bool>,
    /// How much narrower the letters are drawn than the fonts have them: the original was set in a condensed
    /// face, and none of the fonts is one.
    narrow: f32,
}

/// Original letters narrower than this, against the letters of the font that stands in for them, are of a
/// condensed face. Less than that is the ordinary difference between two faces of one kind.
const CONDENSED: f32 = 0.85;
/// Letters are never drawn narrower than this.
const NARROWEST: f32 = 0.72;

impl<'f> Styled<'f> {
    fn new(fonts: &'f FontSet, chains: &[Vec<usize>], rtl: bool) -> Self {
        Styled {
            shapers: chains
                .iter()
                .map(|chain| Shaper::new(fonts, chain.clone(), rtl))
                .collect(),
            code: Vec::new(),
            narrow: 1.0,
        }
    }

    /// Know which of the styles of `block` are code: monospaced words in a text that is not.
    fn with_code_of(mut self, block: &TextBlock) -> Self {
        self.code = std::iter::once(false)
            .chain(
                block
                    .inline
                    .iter()
                    .map(|s| s.monospace && !block.style.monospace),
            )
            .collect();
        self
    }

    /// How wide the original letters of `block` are against these fonts' letters for the same words, when the
    /// original face is clearly the narrower: the middle of what its lines say. `None` when they are about as
    /// wide, or the fonts lack some of the original's letters.
    fn narrowness(&self, block: &TextBlock) -> Option<f32> {
        let size = block.style.font_size;
        let mut ratios: Vec<f32> = block
            .lines
            .iter()
            // Lines of words: a row of leader dots, or letters spaced out, say nothing of the face.
            .filter(|l| {
                let all = l.text.trim().chars().count();
                let letters = l.text.chars().filter(|c| c.is_alphabetic()).count();
                all >= 4 && letters * 10 >= all * 7
            })
            .filter(|l| self.shapers[0].missing(&l.text).is_empty())
            .filter_map(|l| {
                let wide = self.shapers[0].width(l.text.trim(), size);
                (wide > 0.0).then(|| l.rect.width() / wide)
            })
            .collect();
        if ratios.is_empty() {
            return None;
        }
        ratios.sort_by(f32::total_cmp);
        let ratio = ratios[ratios.len() / 2];
        // Much narrower than that is not a face but something else: letters drawn in another size than the
        // one read, or squeezed by the document itself.
        (ratio < CONDENSED && ratio > NARROWEST * 0.85).then_some(ratio.max(NARROWEST))
    }

    /// The fonts of a style; the block's own where the text uses none of the others.
    fn of(&self, style: usize) -> &Shaper<'f> {
        self.shapers.get(style).unwrap_or(&self.shapers[0])
    }
}

impl Measure for Styled<'_> {
    fn keeps_together(&self, style: usize) -> bool {
        self.code.get(style).copied().unwrap_or(false)
    }

    fn width(&self, text: &str, size: f32) -> f32 {
        if self.shapers.len() == 1 {
            return self.shapers[0].width(text, size) * self.narrow;
        }
        inline::pieces(text)
            .into_iter()
            .map(|(style, piece)| self.of(style).width(piece, size))
            .sum::<f32>()
            * self.narrow
    }

    fn ascent(&self) -> f32 {
        self.shapers[0].ascent()
    }

    fn descent(&self) -> f32 {
        self.shapers[0].descent()
    }
}

/// A rule drawn under a line of text, in the page's own measure from its top left: where it is, how thick,
/// and its colour.
#[derive(Debug, Clone, Copy)]
struct Underline {
    rule: Rect,
    colour: [u8; 3],
}

/// The rule under each line of `block`, where every line has one as long as itself: a heading that is
/// underlined. A longer rule is the side of a box or the line of a table, a shorter one marks a word.
fn underlines(block: &TextBlock, content: &PageContent, crop: [f64; 4]) -> Option<Vec<Underline>> {
    let [cx0, _, _, cy1] = crop.map(|v| v as f32);
    let size = block.style.font_size;
    block
        .lines
        .iter()
        .map(|l| {
            content.paths.iter().find_map(|p| {
                // A stroked line has no height of its own: its pen gives it one.
                let half = if p.stroked && !p.filled {
                    p.pen / 2.0
                } else {
                    0.0
                };
                let rule = Rect {
                    x0: p.bounds[0] - cx0,
                    y0: cy1 - p.bounds[3] - half,
                    x1: p.bounds[2] - cx0,
                    y1: cy1 - p.bounds[1] + half,
                };
                let under = rule.y0 - l.baseline;
                (rule.height() <= (size * 0.12).max(1.2)
                    && rule.width() >= size
                    && under >= -size * 0.05
                    && under <= size * 0.35
                    && (rule.x0 - l.rect.x0).abs() <= size * 0.4
                    && (rule.x1 - l.rect.x1).abs() <= size * 0.4)
                    .then_some(Underline {
                        rule,
                        colour: if p.filled { p.fill } else { p.stroke },
                    })
            })
        })
        .collect()
}

/// What is drawn on a page, for cutting its tables: letters, pictures and curves may not be cut through, the
/// sides of boxes and rules may not be stretched.
fn table_ink(content: &PageContent, crop: [f64; 4]) -> widen::Ink {
    let [cx0, _, _, cy1] = crop.map(|v| v as f32);
    let to_rect = |b: &[f32; 4]| Rect {
        x0: b[0] - cx0,
        y0: cy1 - b[3],
        x1: b[2] - cx0,
        y1: cy1 - b[1],
    };
    let mut ink = widen::Ink::default();
    for run in content
        .runs
        .iter()
        .filter(|r| r.render_mode != 3 && r.render_mode != 7)
    {
        ink.solid.extend(
            run.glyphs
                .iter()
                .filter(|g| g.visible && !g.text.trim().is_empty())
                .map(|g| to_rect(&g.bounds)),
        );
    }
    let letters = ink.solid.clone();
    for p in &content.paths {
        let r = to_rect(&p.bounds);
        if p.is_rect && !is_figure(p, &r, &letters) {
            ink.boxes.push(r);
        } else {
            ink.solid.push(r);
        }
    }
    ink.solid.extend(content.images.iter().map(to_rect));
    ink
}

/// Text written downwards, one letter to a line, as beside the axis of a chart: it is as wide as one letter
/// whatever it says, and no table is given other widths for it.
fn is_stack(block: &crate::layout::TextBlock) -> bool {
    block.lines.len() >= 2
        && block
            .lines
            .iter()
            .all(|l| l.text.trim().chars().count() == 1)
}

/// A coloured shape with no letter on it is part of a figure, the bar of a chart, and not the ground of a
/// cell: drawn wider it would show another value. Grounds are pale, or have their text on them; rules are thin.
fn is_figure(path: &celsus_pdf::interp::PathItem, r: &Rect, letters: &[Rect]) -> bool {
    let [red, green, blue] = path.fill.map(f32::from);
    let pale = 0.3 * red + 0.59 * green + 0.11 * blue > 200.0;
    path.filled
        && !pale
        && r.width() > 3.0
        && r.height() > 3.0
        && !letters.iter().any(|l| {
            let (x, y) = ((l.x0 + l.x1) / 2.0, (l.y0 + l.y1) / 2.0);
            x > r.x0 && x < r.x1 && y > r.y0 && y < r.y1
        })
}

fn refill_leader(text: &str, width: f32, measure: impl Fn(&str) -> f32) -> Option<String> {
    let span = crate::layout::leader_span(text)?;
    let unit = if text[span.clone()].contains(char::is_whitespace) {
        " ."
    } else {
        "."
    };
    let head = text[..span.start].trim_end();
    let tail = text[span.end..].trim();
    let free = width - measure(head) - measure(tail) - measure(" ") * 2.0;
    let dots = ((free / measure(unit).max(0.1)) as usize).clamp(3, 400);
    let mut out = String::with_capacity(text.len());
    out.push_str(head);
    if unit == "." && !head.is_empty() {
        out.push(' ');
    }
    out.push_str(&unit.repeat(dots));
    if !tail.is_empty() {
        out.push(' ');
        out.push_str(tail);
    }
    Some(out)
}

/// Where to draw a block's translation: just after the text object (`ET`) that drew its last glyph in the page's
/// own content, with the transformation matrix and the clipping area in effect there. `None` (text inside a form
/// XObject) means drawing at the end of the page instead.
fn insertion_point(content: &PageContent, glyphs: &[GlyphRef]) -> Option<(usize, Matrix, Bounds)> {
    let runs: Vec<&TextRun> = glyphs.iter().map(|g| &content.runs[g.run]).collect();
    if runs.is_empty() || runs.iter().any(|r| r.source != Source::Page) {
        return None;
    }
    let last = runs.iter().max_by_key(|r| r.op)?;
    let ops = content.ops.get(&Source::Page)?;
    let et = ops
        .iter()
        .enumerate()
        .skip(last.op)
        .find(|(_, o)| o.operator == b"ET")?
        .0;
    // The matrix cannot change inside a text object, so the run's matrix still holds after its ET.
    Some((ops[et].end, last.ctm, last.clip))
}

/// The size of an index or an exponent against the text it stands in, how far up an exponent stands and how far
/// down an index, as parts of the text's size.
const SCRIPT_SIZE: f32 = 0.75;
const SCRIPT_RISE: f32 = 0.4;
const SCRIPT_DROP: f32 = 0.25;

/// Draw one shaped run: glyph ids in a `TJ` array, with adjustments wherever the shaped position differs from the
/// font's own advance (kerning, joined Arabic letters, marks), and marks raised or lowered with `Ts`.
fn write_run(
    draw: &mut String,
    run: &crate::shape::Run,
    font: &celsus_pdf::ttf::TrueType,
    embedder: &mut FontEmbedder,
    size: f32,
    per_space: f32,
) {
    let upem = f32::from(font.units_per_em);
    let thousandths = |pt: f32| -> String { real(f64::from(pt / size * 1000.0)) };
    writeln!(draw, "/CelsusF{} {} Tf", run.face, real(f64::from(size))).unwrap();
    let mut open = false;
    // Movement still owed before the next glyph, in points (positive moves right).
    let mut owed = 0.0f32;
    let flush_owed = |draw: &mut String, owed: &mut f32| {
        if owed.abs() > 0.001 {
            write!(draw, " {} ", thousandths(-*owed)).unwrap();
        }
        *owed = 0.0;
    };
    for g in &run.glyphs {
        let code = hex(&embedder.encode_glyph(g.gid, &g.text));
        let natural = f32::from(font.advance(g.gid)) * size / upem;
        owed += g.dx;
        if g.dy.abs() > 0.001 {
            // A raised or lowered mark: leave the array, set the rise, draw it, and come back.
            if open {
                draw.push_str("] TJ\n");
                open = false;
            }
            if owed.abs() > 0.001 {
                write!(draw, "[{}] TJ ", thousandths(-owed)).unwrap();
                owed = 0.0;
            }
            writeln!(draw, "{} Ts [<{code}>] TJ 0 Ts", real(f64::from(g.dy))).unwrap();
        } else {
            if !open {
                draw.push('[');
                open = true;
            }
            flush_owed(draw, &mut owed);
            write!(draw, "<{code}>").unwrap();
        }
        let extra = if g.text == " " { per_space } else { 0.0 };
        // After the glyph the pen sits at dx + natural; it should sit at advance (+ any justification).
        owed += g.advance + extra - natural - g.dx;
    }
    if open {
        flush_owed(draw, &mut owed);
        draw.push_str("] TJ\n");
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_coloured_shape_without_a_letter_on_it_is_not_cut_as_a_ground() {
        let path = |fill: [u8; 3]| celsus_pdf::interp::PathItem {
            bounds: [0.0; 4],
            is_rect: true,
            stroked: false,
            filled: true,
            fill,
            stroke: [0; 3],
            pen: 0.0,
            covers: None,
            after: 0,
        };
        let rect = |x0: f32, y0: f32, x1: f32, y1: f32| Rect { x0, y0, x1, y1 };
        let letter = [rect(104.0, 52.0, 110.0, 60.0)];
        // The bar of a chart.
        assert!(is_figure(
            &path([90, 90, 90]),
            &rect(200.0, 50.0, 240.0, 300.0),
            &letter
        ));
        // The dark ground of a heading cell, its label on it.
        assert!(!is_figure(
            &path([90, 90, 90]),
            &rect(100.0, 50.0, 180.0, 64.0),
            &letter
        ));
        // The pale ground of an empty cell, and a rule drawn as a thin filled box.
        assert!(!is_figure(
            &path([235, 235, 235]),
            &rect(200.0, 50.0, 240.0, 64.0),
            &letter
        ));
        assert!(!is_figure(
            &path([0, 0, 0]),
            &rect(40.0, 70.0, 500.0, 71.0),
            &letter
        ));
    }

    /// A file of numbered objects with a cross-reference table.
    fn file(objects: &[&str]) -> Vec<u8> {
        let mut pdf = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (i, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", i + 1).as_bytes());
        }
        let at = pdf.len();
        let mut xref = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
        for o in offsets {
            xref.push_str(&format!("{o:010} 00000 n \n"));
        }
        pdf.extend_from_slice(
            format!(
                "{xref}trailer\n<< /Size {} /Root 1 0 R /Info 7 0 R >>\nstartxref\n{at}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        pdf
    }

    fn title(doc: &Document, id: u32) -> String {
        let obj = doc
            .get(ObjRef {
                num: id,
                generation: 0,
            })
            .unwrap();
        let title = doc.get_in(obj.as_dict().unwrap(), "Title").unwrap();
        celsus_pdf::object::decode_text(title.as_str_bytes().unwrap())
    }

    #[test]
    fn bookmarks_and_title_are_written_in_the_language_of_the_translation() {
        let pdf = file(&[
            "<< /Type /Catalog /Pages 2 0 R /Outlines 4 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>",
            "<< /Type /Outlines /First 5 0 R /Last 6 0 R /Count 2 >>",
            // Spaces in a title are collapsed before it is looked up; a child is reached through /First.
            "<< /Title (The  First\nChapter) /Parent 4 0 R /Next 6 0 R /First 8 0 R /Last 8 0 R >>",
            "<< /Title <FEFF0049006E006400650078> /Parent 4 0 R /Prev 5 0 R >>",
            "<< /Title (A Book) /Producer (tests) >>",
            "<< /Title (A Section) /Parent 5 0 R >>",
        ]);
        let doc = Document::load(pdf).unwrap();
        let mut writer = BookWriter::new(&doc, &FontSet::default());
        let known: BTreeMap<&str, &str> = [
            ("The First Chapter", "Birinci Bölüm"),
            ("A Section", "Bir \u{F0001}Kısım"),
        ]
        .into_iter()
        .collect();
        let to: crate::Language = "tr".parse().unwrap();
        writer.label(&to, &|text| known.get(text).map(|t| t.to_string()));
        let out = Document::load(writer.finish().unwrap()).unwrap();
        let catalog = out.catalog().unwrap();
        let lang = out.get_in(catalog.as_dict().unwrap(), "Lang").unwrap();
        assert_eq!(lang.as_str_bytes(), Some(&b"tr"[..]));
        assert_eq!(title(&out, 5), "Birinci Bölüm");
        // Marks of style that translations carry are taken out.
        assert_eq!(title(&out, 8), "Bir Kısım");
        // Without a translation the original stays, the document's title too.
        assert_eq!(title(&out, 6), "Index");
        assert_eq!(title(&out, 7), "A Book");
    }
}
