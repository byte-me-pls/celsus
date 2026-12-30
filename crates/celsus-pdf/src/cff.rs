//! Reading CFF font programs (the outlines of OpenType fonts tagged `OTTO`) and cutting them down to the glyphs a
//! document uses.
//!
//! The result is a bare CFF table for a PDF `FontFile3` stream, made so that a character code equal to the
//! glyph's id in the whole font still draws that glyph:
//!
//! - A CID-keyed font (Chinese, Japanese, Korean) keeps only the glyphs used, renumbered, and its `charset` gives
//!   each of them its old glyph id as CID.
//! - A name-keyed font keeps every glyph where it was, since a viewer takes the CID for the glyph index there,
//!   and the outlines that are not needed are emptied.
//!
//! Subroutines no kept glyph calls are emptied too, in their place: their numbers are written into the outlines.

use std::collections::BTreeSet;

use crate::ttf::{u16_at, u32_at};

// DICT operators; the two-byte ones (12, then a second byte) as 0x0C00 with the second byte.
const UNIQUE_ID: u16 = 13;
const XUID: u16 = 14;
const CHARSET: u16 = 15;
const ENCODING: u16 = 16;
const CHARSTRINGS: u16 = 17;
const PRIVATE: u16 = 18;
const SUBRS: u16 = 19;
const CHARSTRING_TYPE: u16 = 0x0C06;
const ROS: u16 = 0x0C1E;
const CID_COUNT: u16 = 0x0C22;
const FD_ARRAY: u16 = 0x0C24;
const FD_SELECT: u16 = 0x0C25;

/// How deep subroutines may call each other, by the Type 2 charstring format.
const MAX_DEPTH: u8 = 10;
/// More numbers than a charstring may hold at once, with room to spare.
const MAX_STACK: usize = 192;
/// Operators followed while looking for the subroutines in use; past this the font is taken for a hostile one.
const MAX_STEPS: usize = 200_000_000;
/// What stands on the stack for a number that is not a whole one: never a subroutine number.
const NOT_WHOLE: i64 = i64::MIN;

/// An INDEX: a counted list of byte strings.
#[derive(Debug, Clone, Copy)]
struct Index<'a> {
    data: &'a [u8],
    at: usize,
    count: usize,
    off_size: usize,
    /// Just past the last byte of the INDEX.
    end: usize,
}

impl<'a> Index<'a> {
    fn read(data: &'a [u8], at: usize) -> Option<Self> {
        // Offsets come from the font and can be anything.
        if at >= data.len() {
            return None;
        }
        let count = usize::from(u16_at(data, at)?);
        let mut index = Index {
            data,
            at,
            count,
            off_size: 1,
            end: at + 2,
        };
        if count == 0 {
            return Some(index);
        }
        index.off_size = usize::from(*data.get(at + 2)?);
        if !(1..=4).contains(&index.off_size) {
            return None;
        }
        let end = index.base().checked_add(index.offset(count)?)?;
        if index.offset(0)? != 1 || end > data.len() {
            return None;
        }
        index.end = end;
        Some(index)
    }

    /// Offsets count from the byte before the first string.
    fn base(&self) -> usize {
        self.at + 2 + (self.count + 1) * self.off_size
    }

    fn offset(&self, i: usize) -> Option<usize> {
        let at = self.at + 3 + i * self.off_size;
        let bytes = self.data.get(at..at + self.off_size)?;
        Some(bytes.iter().fold(0, |v, &b| v << 8 | usize::from(b)))
    }

    fn get(&self, i: usize) -> Option<&'a [u8]> {
        if i >= self.count {
            return None;
        }
        let (start, end) = (self.offset(i)?, self.offset(i + 1)?);
        let (start, end) = (
            self.base().checked_add(start)?,
            self.base().checked_add(end)?,
        );
        if start > end || end > self.end {
            return None;
        }
        self.data.get(start..end)
    }

    /// The INDEX as it stands in the font.
    fn bytes(&self) -> &'a [u8] {
        self.data.get(self.at..self.end).unwrap_or(&[])
    }
}

fn write_index(out: &mut Vec<u8>, items: &[&[u8]]) -> Option<()> {
    let count = u16::try_from(items.len()).ok()?;
    out.extend(count.to_be_bytes());
    if count == 0 {
        return Some(());
    }
    let total = items
        .iter()
        .try_fold(1usize, |sum, item| sum.checked_add(item.len()))?;
    let off_size = match u32::try_from(total).ok()? {
        ..=0xFF => 1,
        0x100..=0xFFFF => 2,
        0x1_0000..=0xFF_FFFF => 3,
        _ => 4,
    };
    out.push(off_size as u8);
    let mut offset = 1u32;
    out.extend(&offset.to_be_bytes()[4 - off_size..]);
    for item in items {
        offset += item.len() as u32;
        out.extend(&offset.to_be_bytes()[4 - off_size..]);
    }
    for item in items {
        out.extend(*item);
    }
    Some(())
}

/// One entry of a DICT: an operator, and before it the numbers it applies to.
#[derive(Debug, Clone)]
struct Entry<'a> {
    op: u16,
    /// The operands as the font wrote them.
    raw: &'a [u8],
    /// The operands that are whole numbers; `None` stands for a real.
    numbers: Vec<Option<i32>>,
}

impl Entry<'_> {
    fn write(&self, out: &mut Vec<u8>) {
        out.extend(self.raw);
        operator(out, self.op);
    }
}

fn operator(out: &mut Vec<u8>, op: u16) {
    if op > 0xFF {
        out.push(12);
    }
    out.push(op as u8);
}

/// An entry whose operands are offsets or sizes, each five bytes long whatever its value: the size of the DICT
/// is then known before the things it points at are laid out.
fn entry(out: &mut Vec<u8>, op: u16, values: &[usize]) {
    for &v in values {
        out.push(29);
        out.extend((v as u32).to_be_bytes());
    }
    operator(out, op);
}

fn read_dict(d: &[u8]) -> Option<Vec<Entry<'_>>> {
    let mut entries = Vec::new();
    let mut numbers = Vec::new();
    let (mut i, mut start) = (0, 0);
    while let Some(&b) = d.get(i) {
        i += 1;
        match b {
            0..=21 => {
                let raw = &d[start..i - 1];
                let op = if b == 12 {
                    i += 1;
                    0x0C00 | u16::from(*d.get(i - 1)?)
                } else {
                    u16::from(b)
                };
                entries.push(Entry {
                    op,
                    raw,
                    numbers: std::mem::take(&mut numbers),
                });
                start = i;
            }
            28 => {
                numbers.push(Some(i32::from(u16_at(d, i)? as i16)));
                i += 2;
            }
            29 => {
                numbers.push(Some(u32_at(d, i)? as i32));
                i += 4;
            }
            30 => {
                // A real: digits packed two to a byte, up to the one that says it is over.
                loop {
                    let packed = *d.get(i)?;
                    i += 1;
                    if packed >> 4 == 0xF || packed & 0xF == 0xF {
                        break;
                    }
                }
                numbers.push(None);
            }
            32..=246 => numbers.push(Some(i32::from(b) - 139)),
            247..=250 => {
                numbers.push(Some(
                    (i32::from(b) - 247) * 256 + i32::from(*d.get(i)?) + 108,
                ));
                i += 1;
            }
            251..=254 => {
                numbers.push(Some(
                    -(i32::from(b) - 251) * 256 - i32::from(*d.get(i)?) - 108,
                ));
                i += 1;
            }
            _ => return None,
        }
    }
    Some(entries)
}

/// Operand `n` of the entry `op`, where it is there and can be an offset or a size.
fn operand(entries: &[Entry], op: u16, n: usize) -> Option<usize> {
    let entry = entries.iter().find(|e| e.op == op)?;
    usize::try_from((*entry.numbers.get(n)?)?).ok()
}

/// Glyphs that share hinting and subroutines: the Private DICT of a name-keyed font, or one of the Font DICTs
/// of a CID-keyed one with its Private DICT.
#[derive(Debug, Clone)]
struct Group<'a> {
    /// The Font DICT; nothing for a name-keyed font.
    dict: Vec<Entry<'a>>,
    private: Vec<Entry<'a>>,
    subrs: Option<Index<'a>>,
}

/// A CFF table laid open.
#[derive(Debug, Clone)]
pub struct Cff<'a> {
    data: &'a [u8],
    name: &'a [u8],
    top: Vec<Entry<'a>>,
    strings: Index<'a>,
    global_subrs: Index<'a>,
    charstrings: Index<'a>,
    /// Of a CID-keyed font: its Font DICTs, and where the table is that tells which one a glyph belongs to.
    fonts: Option<(Index<'a>, usize)>,
}

impl<'a> Cff<'a> {
    /// The font program of a `CFF ` table. `None` for anything else, a `CFF2` table included.
    pub fn read(data: &'a [u8]) -> Option<Self> {
        if *data.first()? != 1 {
            return None;
        }
        let names = Index::read(data, usize::from(*data.get(2)?))?;
        let tops = Index::read(data, names.end)?;
        let strings = Index::read(data, tops.end)?;
        let global_subrs = Index::read(data, strings.end)?;
        // An OpenType font holds one font program, the first.
        let name = names.get(0)?;
        let top = read_dict(tops.get(0)?)?;
        // Outlines of the older kind (Type 1) are not read here.
        if let Some(entry) = top.iter().find(|e| e.op == CHARSTRING_TYPE)
            && entry.numbers.first() != Some(&Some(2))
        {
            return None;
        }
        let charstrings = Index::read(data, operand(&top, CHARSTRINGS, 0)?)?;
        if charstrings.count == 0 {
            return None;
        }
        let fonts = if top.iter().any(|e| e.op == ROS) {
            Some((
                Index::read(data, operand(&top, FD_ARRAY, 0)?)?,
                operand(&top, FD_SELECT, 0)?,
            ))
        } else {
            None
        };
        Some(Cff {
            data,
            name,
            top,
            strings,
            global_subrs,
            charstrings,
            fonts,
        })
    }

    /// Whether glyphs are known by number (CID), as in Chinese, Japanese and Korean fonts, and not by name.
    pub fn is_cid_keyed(&self) -> bool {
        self.fonts.is_some()
    }

    pub fn glyph_count(&self) -> usize {
        self.charstrings.count
    }

    /// The outline of a glyph, as the font program has it.
    pub fn charstring(&self, gid: u16) -> Option<&'a [u8]> {
        self.charstrings.get(usize::from(gid))
    }

    /// What each glyph is known by: its CID in a CID-keyed font, the string id of its name in a name-keyed one.
    /// `None` where the font uses one of the predefined lists of names.
    pub fn charset(&self) -> Option<Vec<u16>> {
        self.read_charset().map(|(ids, _)| ids)
    }

    /// The charset, and how many bytes it takes in the font.
    fn read_charset(&self) -> Option<(Vec<u16>, usize)> {
        let at = operand(&self.top, CHARSET, 0).filter(|&at| at > 2)?;
        let count = self.glyph_count();
        let format = *self.data.get(at)?;
        let mut ids = Vec::with_capacity(count);
        ids.push(0u16);
        let mut next = at + 1;
        while ids.len() < count {
            let (first, left) = match format {
                0 => (u16_at(self.data, next)?, 0),
                1 => (
                    u16_at(self.data, next)?,
                    usize::from(*self.data.get(next + 2)?),
                ),
                2 => (
                    u16_at(self.data, next)?,
                    usize::from(u16_at(self.data, next + 2)?),
                ),
                _ => return None,
            };
            next += [2, 3, 4][usize::from(format)];
            for k in 0..=left.min(count - ids.len() - 1) {
                ids.push(first.wrapping_add(k as u16));
            }
        }
        Some((ids, next - at))
    }

    /// Which group a glyph belongs to.
    fn group_of(&self, gid: u16) -> Option<usize> {
        let Some((_, at)) = self.fonts else {
            return Some(0);
        };
        match *self.data.get(at)? {
            0 => self
                .data
                .get(at + 1 + usize::from(gid))
                .map(|&fd| usize::from(fd)),
            3 => {
                // Ranges in ascending order, each three bytes: its first glyph and its group.
                let first = |i: usize| u16_at(self.data, at + 3 + 3 * i);
                let (mut low, mut high) = (0, usize::from(u16_at(self.data, at + 1)?));
                while low < high {
                    let middle = (low + high) / 2;
                    if first(middle)? <= gid {
                        low = middle + 1;
                    } else {
                        high = middle;
                    }
                }
                let range = low.checked_sub(1)?;
                self.data.get(at + 5 + 3 * range).map(|&fd| usize::from(fd))
            }
            _ => None,
        }
    }

    fn group(&self, dict: Vec<Entry<'a>>, size: usize, at: usize) -> Option<Group<'a>> {
        let private = read_dict(self.data.get(at..at.checked_add(size)?)?)?;
        // Local subroutines are found from the start of the Private DICT.
        let subrs = match operand(&private, SUBRS, 0) {
            Some(offset) => Some(Index::read(self.data, at.checked_add(offset)?)?),
            None => None,
        };
        Some(Group {
            dict,
            private,
            subrs,
        })
    }

    fn groups(&self) -> Option<Vec<Group<'a>>> {
        let Some((fonts, _)) = self.fonts else {
            let (size, at) = (
                operand(&self.top, PRIVATE, 0)?,
                operand(&self.top, PRIVATE, 1)?,
            );
            return Some(vec![self.group(Vec::new(), size, at)?]);
        };
        (0..fonts.count)
            .map(|k| {
                let dict = read_dict(fonts.get(k)?)?;
                let (size, at) = (operand(&dict, PRIVATE, 0)?, operand(&dict, PRIVATE, 1)?);
                self.group(dict, size, at)
            })
            .collect()
    }
}

/// The subroutines the kept glyphs call.
struct Calls {
    global: BTreeSet<usize>,
    /// For each group, whether a kept glyph belongs to it, and the local subroutines called.
    local: Vec<(bool, BTreeSet<usize>)>,
    /// A glyph is made of two others, found by their place in the standard encoding.
    composed: bool,
}

/// What is added to a subroutine number in an outline to find its place in a list of `count`.
fn bias(count: usize) -> i64 {
    match count {
        ..1240 => 107,
        1240..33900 => 1131,
        _ => 32768,
    }
}

/// A walk through outlines that follows the calls to subroutines. Nothing is drawn; numbers are kept only to
/// know which subroutine is called, and hints are counted because the masks that follow them have no length
/// written anywhere.
struct Walk<'a, 'c> {
    global: Index<'a>,
    local: Option<Index<'a>>,
    used_global: &'c mut BTreeSet<usize>,
    used_local: &'c mut BTreeSet<usize>,
    stack: Vec<i64>,
    hints: usize,
    steps: &'c mut usize,
    composed: bool,
}

impl Walk<'_, '_> {
    fn push(&mut self, v: i64) -> Option<()> {
        self.stack.push(v);
        (self.stack.len() <= MAX_STACK).then_some(())
    }

    /// Follow one outline or subroutine; `true` when it ended the glyph. `None` for anything not understood.
    fn run(&mut self, code: &[u8], depth: u8) -> Option<bool> {
        let mut i = 0;
        while let Some(&b) = code.get(i) {
            i += 1;
            *self.steps = self.steps.checked_sub(1)?;
            match b {
                28 => {
                    self.push(i64::from(u16_at(code, i)? as i16))?;
                    i += 2;
                }
                32..=246 => self.push(i64::from(b) - 139)?,
                247..=250 => {
                    self.push((i64::from(b) - 247) * 256 + i64::from(*code.get(i)?) + 108)?;
                    i += 1;
                }
                251..=254 => {
                    self.push(-(i64::from(b) - 251) * 256 - i64::from(*code.get(i)?) - 108)?;
                    i += 1;
                }
                255 => {
                    code.get(i..i + 4)?;
                    self.push(NOT_WHOLE)?;
                    i += 4;
                }
                // Stem hints: two numbers each, after the width the first of them may carry.
                1 | 3 | 18 | 23 => {
                    self.hints = self.hints.saturating_add(self.stack.len() / 2);
                    self.stack.clear();
                }
                // Hint masks, one bit for each hint; numbers before the first one are more stem hints.
                19 | 20 => {
                    self.hints = self.hints.saturating_add(self.stack.len() / 2);
                    self.stack.clear();
                    i = i.saturating_add(self.hints.div_ceil(8));
                    if i > code.len() {
                        return None;
                    }
                }
                10 | 29 => {
                    let number = self.stack.pop()?;
                    let (index, used) = if b == 10 {
                        (self.local?, &mut *self.used_local)
                    } else {
                        (self.global, &mut *self.used_global)
                    };
                    let at = usize::try_from(number.checked_add(bias(index.count))?).ok()?;
                    let subr = index.get(at)?;
                    used.insert(at);
                    if depth >= MAX_DEPTH {
                        return None;
                    }
                    if self.run(subr, depth + 1)? {
                        return Some(true);
                    }
                }
                11 => return Some(false),
                14 => {
                    // With four numbers left, the glyph is an accented letter put together from two others.
                    self.composed |= self.stack.len() >= 4;
                    return Some(true);
                }
                12 => {
                    // The flex curves, and an old operator that does nothing. The others compute numbers, and
                    // a subroutine number could come out of them.
                    if !matches!(*code.get(i)?, 0 | 34..=37) {
                        return None;
                    }
                    i += 1;
                    self.stack.clear();
                }
                // Moves, lines and curves.
                4..=8 | 21 | 22 | 24..=27 | 30 | 31 => self.stack.clear(),
                _ => return None,
            }
        }
        Some(false)
    }
}

impl Cff<'_> {
    /// The subroutines that drawing `glyphs` goes through. `None` when an outline cannot be followed.
    fn calls(&self, glyphs: &[u16], groups: &[Group]) -> Option<Calls> {
        let mut calls = Calls {
            global: BTreeSet::new(),
            local: vec![(false, BTreeSet::new()); groups.len()],
            composed: false,
        };
        let mut steps = MAX_STEPS;
        for &gid in glyphs {
            let group = self.group_of(gid)?;
            let (belongs, used_local) = calls.local.get_mut(group)?;
            *belongs = true;
            let mut walk = Walk {
                global: self.global_subrs,
                local: groups[group].subrs,
                used_global: &mut calls.global,
                used_local,
                stack: Vec::new(),
                hints: 0,
                steps: &mut steps,
                composed: false,
            };
            walk.run(self.charstring(gid)?, 0)?;
            calls.composed |= walk.composed;
        }
        Some(calls)
    }
}

/// A list of subroutines with only those in `used` filled in; all of them where `used` is `None`.
fn subrs_kept(index: &Index, used: Option<&BTreeSet<usize>>) -> Option<Vec<u8>> {
    let Some(used) = used else {
        return Some(index.bytes().to_vec());
    };
    // The length of the list decides what is added to the numbers in the outlines, so it can only be cut down
    // to the shortest list with the same addition.
    let floor = match index.count {
        ..1240 => 0,
        1240..33900 => 1240,
        _ => 33900,
    };
    let count = match used.last() {
        Some(&last) => (last + 1).max(floor),
        None => 0,
    };
    let items = (0..count)
        .map(|i| {
            if used.contains(&i) {
                index.get(i)
            } else {
                Some(&[][..])
            }
        })
        .collect::<Option<Vec<&[u8]>>>()?;
    let mut out = Vec::new();
    write_index(&mut out, &items)?;
    Some(out)
}

/// A Private DICT written again, with the local subroutines `subrs` (already an INDEX) right after it. Without
/// subroutines the DICT no longer speaks of any.
fn private_with(group: &Group, subrs: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for e in group.private.iter().filter(|e| e.op != SUBRS) {
        e.write(&mut out);
    }
    if !subrs.is_empty() {
        // The offset counts from the start of the DICT; the entry itself takes six bytes.
        let size = out.len() + 6;
        entry(&mut out, SUBRS, &[size]);
        out.extend(subrs);
    }
    out
}

/// The CFF table `table` with only the glyphs in `used` (and glyph 0), for a `FontFile3` stream of a PDF whose
/// character codes are the glyph ids of the whole font. See the top of this file for what is kept and how.
///
/// `None` when the table cannot be read, or when a glyph is put together from others in a way that needs the
/// whole font.
pub fn subset(table: &[u8], used: &BTreeSet<u16>) -> Option<Vec<u8>> {
    let font = Cff::read(table)?;
    let mut keep: BTreeSet<u16> = used
        .iter()
        .copied()
        .filter(|&g| usize::from(g) < font.glyph_count())
        .collect();
    keep.insert(0);
    let keep: Vec<u16> = keep.into_iter().collect();
    let groups = font.groups()?;
    let calls = font.calls(&keep, &groups);
    if !font.is_cid_keyed() && calls.as_ref().is_none_or(|c| c.composed) {
        return None;
    }

    let global_subrs = subrs_kept(&font.global_subrs, calls.as_ref().map(|c| &c.global))?;
    // Each Private DICT with its subroutines behind it, and the length of the DICT alone.
    let mut privates = Vec::with_capacity(groups.len());
    for (k, group) in groups.iter().enumerate() {
        let subrs = match (&group.subrs, &calls) {
            (Some(index), Some(calls)) => {
                let (_, used) = calls.local.get(k)?;
                if used.is_empty() {
                    Vec::new()
                } else {
                    subrs_kept(index, Some(used))?
                }
            }
            (Some(index), None) => index.bytes().to_vec(),
            (None, _) => Vec::new(),
        };
        let private = private_with(group, &subrs);
        let size = private.len() - subrs.len();
        privates.push((private, size));
    }

    let dropped: &[u16] = if font.is_cid_keyed() {
        &[
            ROS,
            UNIQUE_ID,
            XUID,
            CHARSET,
            ENCODING,
            CHARSTRINGS,
            PRIVATE,
            CID_COUNT,
            FD_ARRAY,
            FD_SELECT,
        ]
    } else {
        &[UNIQUE_ID, XUID, CHARSET, ENCODING, CHARSTRINGS, PRIVATE]
    };
    // Everything up to the first thing the Top DICT points at, given the entries that point.
    let head = |pointers: &[(u16, &[usize])]| -> Option<Vec<u8>> {
        let mut top = Vec::new();
        // A CID-keyed font is known by this entry coming first.
        for e in font.top.iter().filter(|e| e.op == ROS).take(1) {
            e.write(&mut top);
        }
        for e in font.top.iter().filter(|e| !dropped.contains(&e.op)) {
            e.write(&mut top);
        }
        for (op, values) in pointers {
            entry(&mut top, *op, values);
        }
        let mut out = vec![1, 0, 4, 4];
        write_index(&mut out, &[font.name])?;
        write_index(&mut out, &[&top])?;
        out.extend(font.strings.bytes());
        out.extend(&global_subrs);
        Some(out)
    };

    let out = if font.is_cid_keyed() {
        // Glyph 0 has no entry in a charset; the others take their old glyph id as CID.
        let mut charset = vec![0u8];
        for gid in &keep[1..] {
            charset.extend(gid.to_be_bytes());
        }
        let mut select = vec![0u8];
        for &gid in &keep {
            select.push(u8::try_from(font.group_of(gid)?).ok()?);
        }
        let outlines = keep
            .iter()
            .map(|&gid| font.charstring(gid))
            .collect::<Option<Vec<&[u8]>>>()?;
        let mut charstrings = Vec::new();
        write_index(&mut charstrings, &outlines)?;
        // The Font DICTs, given where the first Private DICT is.
        let font_dicts = |mut at: usize| -> Option<Vec<u8>> {
            let mut dicts = Vec::with_capacity(groups.len());
            for (group, (private, size)) in groups.iter().zip(&privates) {
                let mut dict = Vec::new();
                for e in group.dict.iter().filter(|e| e.op != PRIVATE) {
                    e.write(&mut dict);
                }
                entry(&mut dict, PRIVATE, &[*size, at]);
                at += private.len();
                dicts.push(dict);
            }
            let items: Vec<&[u8]> = dicts.iter().map(Vec::as_slice).collect();
            let mut out = Vec::new();
            write_index(&mut out, &items)?;
            Some(out)
        };
        // Every CID is below the number of glyphs the whole font has.
        let cids = font.glyph_count();
        let pointers = |charset_at: usize| -> [(u16, [usize; 1]); 5] {
            let select_at = charset_at + charset.len();
            let charstrings_at = select_at + select.len();
            [
                (CID_COUNT, [cids]),
                (CHARSET, [charset_at]),
                (FD_SELECT, [select_at]),
                (CHARSTRINGS, [charstrings_at]),
                (FD_ARRAY, [charstrings_at + charstrings.len()]),
            ]
        };
        let with = |charset_at: usize| -> Option<Vec<u8>> {
            let pointers = pointers(charset_at);
            let pointers: Vec<(u16, &[usize])> =
                pointers.iter().map(|(op, v)| (*op, &v[..])).collect();
            head(&pointers)
        };
        // Offsets take the same room whatever they are, so a first pass with any value gives the sizes.
        let start = with(0)?.len();
        let mut out = with(start)?;
        out.extend(&charset);
        out.extend(&select);
        out.extend(&charstrings);
        let privates_at = out.len() + font_dicts(0)?.len();
        out.extend(font_dicts(privates_at)?);
        out
    } else {
        // The names of the glyphs stay with them; one of the predefined lists needs no bytes.
        let charset = match font.read_charset() {
            Some((_, len)) => {
                let at = operand(&font.top, CHARSET, 0)?;
                table.get(at..at.checked_add(len)?)?
            }
            None => &[],
        };
        let predefined = operand(&font.top, CHARSET, 0).unwrap_or(0);
        // A glyph that is not used ends as soon as it starts.
        let outlines = (0..font.glyph_count())
            .map(|g| {
                let gid = g as u16;
                if keep.binary_search(&gid).is_ok() {
                    font.charstring(gid)
                } else {
                    Some(&[14u8][..])
                }
            })
            .collect::<Option<Vec<&[u8]>>>()?;
        let mut charstrings = Vec::new();
        write_index(&mut charstrings, &outlines)?;
        let (_, private_size) = privates.first()?;
        let with = |charset_at: usize| -> Option<Vec<u8>> {
            let charstrings_at = charset_at + charset.len();
            let charset_at = if charset.is_empty() {
                predefined
            } else {
                charset_at
            };
            head(&[
                (CHARSET, &[charset_at][..]),
                (CHARSTRINGS, &[charstrings_at][..]),
                (
                    PRIVATE,
                    &[*private_size, charstrings_at + charstrings.len()][..],
                ),
            ])
        };
        let start = with(0)?.len();
        let mut out = with(start)?;
        out.extend(charset);
        out.extend(&charstrings);
        out
    };
    let mut out = out;
    for (private, _) in &privates {
        out.extend(private);
    }
    // Offsets in a DICT are signed, four bytes.
    i32::try_from(out.len()).ok()?;
    Some(out)
}

/// A small font program for tests, CID-keyed or name-keyed: four glyphs, three global subroutines and two
/// local ones. Glyph 1 calls local subroutine 0; glyph 2 has a hint mask and calls global subroutine 1, which
/// calls global subroutine 2. In the CID-keyed one glyph 2 is in a second group, which has no subroutines, and
/// the glyphs have the CIDs 10, 20 and 30.
#[cfg(test)]
pub(crate) fn sample(cid_keyed: bool) -> Vec<u8> {
    let index = |items: &[&[u8]]| {
        let mut out = Vec::new();
        write_index(&mut out, items).unwrap();
        out
    };
    let strings = index(&[b"Adobe", b"Identity"]);
    let global = index(&tests::GLOBAL);
    let local = index(&tests::LOCAL);
    let charstrings = index(&tests::GLYPHS);
    // The width all glyphs have; then where the local subroutines are, counted from the start of the DICT.
    let private = |subrs: Option<usize>| {
        let mut out = vec![248, 136, 20];
        if let Some(at) = subrs {
            entry(&mut out, SUBRS, &[at]);
        }
        out
    };
    // The whole table, given where the things after the global subroutines start.
    let build = |start: usize| -> (usize, Vec<u8>) {
        let (mut top, mut body) = (Vec::new(), Vec::new());
        if cid_keyed {
            entry(&mut top, ROS, &[391, 392, 0]);
            entry(&mut top, CHARSET, &[start]);
            body.extend([0, 0, 10, 0, 20, 0, 30]);
            entry(&mut top, FD_SELECT, &[start + body.len()]);
            body.extend([3, 0, 3, 0, 0, 0, 0, 2, 1, 0, 3, 0, 0, 4]);
            entry(&mut top, CHARSTRINGS, &[start + body.len()]);
            body.extend(&charstrings);
            entry(&mut top, FD_ARRAY, &[start + body.len()]);
            // Two Font DICTs of eleven bytes in an INDEX; then both Private DICTs, and only then the local
            // subroutines of the first, as large fonts lay them out.
            let privates_at = start + body.len() + 28;
            let (first, second) = (private(Some(9 + 3)), private(None));
            let (mut a, mut b) = (Vec::new(), Vec::new());
            entry(&mut a, PRIVATE, &[first.len(), privates_at]);
            entry(&mut b, PRIVATE, &[second.len(), privates_at + first.len()]);
            body.extend(index(&[&a, &b]));
            body.extend(first);
            body.extend(second);
        } else {
            entry(&mut top, CHARSET, &[start]);
            body.extend([0, 0, 1, 0, 2, 0, 3]);
            entry(&mut top, CHARSTRINGS, &[start + body.len()]);
            body.extend(&charstrings);
            entry(&mut top, PRIVATE, &[9, start + body.len()]);
            body.extend(private(Some(9)));
        }
        body.extend(&local);
        let mut out = vec![1, 0, 4, 1];
        out.extend(index(&[b"Sample"]));
        out.extend(index(&[&top]));
        out.extend(&strings);
        out.extend(&global);
        let start = out.len();
        out.extend(body);
        (start, out)
    };
    let (start, _) = build(0);
    build(start).1
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) const GLYPHS: [&[u8]; 4] = [
        // Nothing.
        &[14],
        // Local subroutine 0 (written -107), and the end.
        &[32, 10, 14],
        // One stem hint; a mask of one byte, which reads like a call; global subroutine 1 (written -106).
        &[139, 149, 18, 19, 10, 33, 29, 14],
        // A move, and one number too many before the end.
        &[149, 149, 21, 139, 14],
    ];
    pub(super) const GLOBAL: [&[u8]; 3] = [
        &[149, 4, 11],
        // Global subroutine 2 (written -105).
        &[34, 29, 11],
        &[149, 149, 5, 11],
    ];
    pub(super) const LOCAL: [&[u8]; 2] = [&[149, 149, 5, 11], &[149, 22, 11]];

    fn used(glyphs: &[u16]) -> BTreeSet<u16> {
        glyphs.iter().copied().collect()
    }

    /// The table with one run of bytes changed for another of the same length.
    fn with(table: &[u8], old: &[u8], new: &[u8]) -> Vec<u8> {
        let at = table.windows(old.len()).position(|w| w == old).unwrap();
        let mut out = table.to_vec();
        out[at..at + new.len()].copy_from_slice(new);
        out
    }

    #[test]
    fn a_dict_gives_its_numbers_however_they_are_written() {
        let bytes = [
            139, 248, 136, 252, 136, 28, 3, 232, 29, 0, 1, 134, 160, 30, 0x2A, 0x5F, 5, 139, 12, 30,
        ];
        let entries = read_dict(&bytes).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(
            entries[0].numbers,
            [
                Some(0),
                Some(500),
                Some(-500),
                Some(1000),
                Some(100_000),
                None
            ]
        );
        assert_eq!((entries[0].op, entries[0].raw), (5, &bytes[..16]));
        assert_eq!((entries[1].op, entries[1].raw), (ROS, &bytes[17..18]));
        // Written again, the DICT is what it was.
        let mut again = Vec::new();
        entries.iter().for_each(|e| e.write(&mut again));
        assert_eq!(again, bytes);
        // A number cut short, a byte that is neither number nor operator.
        assert!(read_dict(&[28, 3]).is_none());
        assert!(read_dict(&[139, 255, 5]).is_none());
    }

    #[test]
    fn an_index_is_read_as_it_was_written() {
        let mut bytes = vec![7, 7];
        write_index(&mut bytes, &[b"one", b"", b"three"]).unwrap();
        assert_eq!(
            bytes[2..],
            [0, 3, 1, 1, 4, 4, 9, 111, 110, 101, 116, 104, 114, 101, 101]
        );
        let index = Index::read(&bytes, 2).unwrap();
        assert_eq!((index.count, index.end), (3, bytes.len()));
        assert_eq!(
            [index.get(0), index.get(1), index.get(2), index.get(3)],
            [Some(&b"one"[..]), Some(&b""[..]), Some(&b"three"[..]), None]
        );
        // An empty one is two bytes and no more.
        let mut empty = Vec::new();
        write_index(&mut empty, &[]).unwrap();
        assert_eq!(empty, [0, 0]);
        assert_eq!(
            Index::read(&empty, 0).map(|i| (i.count, i.end)),
            Some((0, 2))
        );
        // One that says it goes on past the end of the font.
        assert!(Index::read(&bytes[..bytes.len() - 1], 2).is_none());
        assert!(Index::read(&bytes, bytes.len()).is_none());
    }

    #[test]
    fn a_cid_keyed_font_keeps_only_the_glyphs_used_under_their_old_ids() {
        let table = sample(true);
        let whole = Cff::read(&table).unwrap();
        assert!(whole.is_cid_keyed());
        assert_eq!(whole.charset(), Some(vec![0, 10, 20, 30]));
        assert_eq!(
            (0..4).map(|g| whole.group_of(g)).collect::<Vec<_>>(),
            [Some(0), Some(0), Some(1), Some(0)]
        );

        let cut = subset(&table, &used(&[2])).unwrap();
        let font = Cff::read(&cut).unwrap();
        assert!(font.is_cid_keyed());
        assert_eq!(font.glyph_count(), 2);
        // The CID of a glyph is its glyph id in the whole font, whatever CID it had there.
        assert_eq!(font.charset(), Some(vec![0, 2]));
        assert_eq!(font.charstring(0), Some(GLYPHS[0]));
        assert_eq!(font.charstring(1), Some(GLYPHS[2]));
        assert_eq!((font.group_of(0), font.group_of(1)), (Some(0), Some(1)));
        // The global subroutines the glyph goes through are there, in their places; the other is empty.
        let global = font.global_subrs;
        assert_eq!(
            [global.get(0), global.get(1), global.get(2)],
            [Some(&[][..]), Some(GLOBAL[1]), Some(GLOBAL[2])]
        );
        // No glyph left calls a local subroutine, and no Private DICT speaks of any.
        let groups = font.groups().unwrap();
        assert_eq!(groups.len(), 2);
        assert!(groups.iter().all(|g| g.subrs.is_none()));
        assert_eq!(groups[0].private.len(), 1);

        let cut = subset(&table, &used(&[1, 3, 900])).unwrap();
        let font = Cff::read(&cut).unwrap();
        assert_eq!(font.charset(), Some(vec![0, 1, 3]));
        assert_eq!(font.charstring(1), Some(GLYPHS[1]));
        assert_eq!(font.charstring(2), Some(GLYPHS[3]));
        assert_eq!(font.global_subrs.count, 0);
        // The list of local subroutines ends with the last one called.
        let groups = font.groups().unwrap();
        let local = groups[0].subrs.unwrap();
        assert_eq!((local.count, local.get(0)), (1, Some(LOCAL[0])));
        assert!(groups[1].subrs.is_none());
        // What the font says of itself is kept: its name, its strings, the entries of its Private DICTs.
        assert_eq!(font.name, b"Sample");
        assert_eq!(font.strings.bytes(), whole.strings.bytes());
        assert_eq!(groups[0].private[0].raw, [248, 136]);
    }

    #[test]
    fn a_name_keyed_font_keeps_every_glyph_in_its_place() {
        let table = sample(false);
        let whole = Cff::read(&table).unwrap();
        assert!(!whole.is_cid_keyed());
        let cut = subset(&table, &used(&[2])).unwrap();
        let font = Cff::read(&cut).unwrap();
        assert!(!font.is_cid_keyed());
        assert_eq!(font.glyph_count(), 4);
        assert_eq!(font.charset(), whole.charset());
        // A glyph that is not used is an end and nothing else.
        assert_eq!(
            (0..4).map(|g| font.charstring(g)).collect::<Vec<_>>(),
            [
                Some(GLYPHS[0]),
                Some(&[14][..]),
                Some(GLYPHS[2]),
                Some(&[14][..])
            ]
        );
        assert_eq!(font.global_subrs.get(2), Some(GLOBAL[2]));
        assert!(font.groups().unwrap()[0].subrs.is_none());

        let cut = subset(&table, &used(&[1])).unwrap();
        let font = Cff::read(&cut).unwrap();
        let local = font.groups().unwrap()[0].subrs.unwrap();
        assert_eq!((local.count, local.get(0)), (1, Some(LOCAL[0])));
        assert_eq!(font.charstring(1), Some(GLYPHS[1]));
    }

    #[test]
    fn subroutines_are_all_kept_where_an_outline_cannot_be_followed() {
        // Glyph 3 computes a number: 0 0 add.
        let odd = [139, 139, 12, 10, 14];
        let table = with(&sample(true), GLYPHS[3], &odd);
        let cut = subset(&table, &used(&[1, 3])).unwrap();
        let (whole, font) = (Cff::read(&table).unwrap(), Cff::read(&cut).unwrap());
        assert_eq!(font.charset(), Some(vec![0, 1, 3]));
        assert_eq!(font.charstring(2), Some(&odd[..]));
        assert_eq!(font.global_subrs.bytes(), whole.global_subrs.bytes());
        let local = font.groups().unwrap()[0].subrs.unwrap();
        assert_eq!(
            (local.count, local.get(0), local.get(1)),
            (2, Some(LOCAL[0]), Some(LOCAL[1]))
        );
        // A name-keyed font is then not cut down at all: the glyph could be made of any of the others.
        let table = with(&sample(false), GLYPHS[3], &odd);
        assert!(subset(&table, &used(&[1, 3])).is_none());
        assert!(subset(&table, &used(&[1])).is_some());
    }

    #[test]
    fn a_name_keyed_font_with_a_glyph_made_of_two_others_is_not_cut_down() {
        // Four numbers before the end: an accent and a letter, found by their codes.
        let table = with(&sample(false), GLYPHS[3], &[139, 139, 180, 204, 14]);
        assert!(subset(&table, &used(&[3])).is_none());
        assert!(subset(&table, &used(&[2])).is_some());
    }

    #[test]
    fn a_damaged_font_program_is_refused_and_never_panics() {
        assert!(Cff::read(&[]).is_none());
        assert!(Cff::read(&[1, 0, 4, 1]).is_none());
        assert!(subset(b"OTTO, and nothing like a font program", &used(&[1])).is_none());
        // The format that variable fonts have starts with a 2.
        let mut second = sample(true);
        second[0] = 2;
        assert!(Cff::read(&second).is_none());
        // A subroutine that calls itself.
        let table = with(&sample(true), GLOBAL[1], &[33, 29, 11]);
        let cut = subset(&table, &used(&[2])).unwrap();
        assert_eq!(Cff::read(&cut).unwrap().global_subrs.count, 3);

        let all = used(&[1, 2, 3]);
        for table in [sample(true), sample(false)] {
            for len in 0..table.len() {
                let _ = subset(&table[..len], &all);
            }
            for at in 0..table.len() {
                for value in [
                    0,
                    1,
                    0x7F,
                    0xFF,
                    table[at].wrapping_add(1),
                    table[at] ^ 0x80,
                ] {
                    let mut damaged = table.clone();
                    damaged[at] = value;
                    // Whatever comes out can be read again, or nothing comes out.
                    if let Some(cut) = subset(&damaged, &all) {
                        assert!(Cff::read(&cut).is_some(), "byte {at} set to {value}");
                    }
                }
            }
        }
    }
}
