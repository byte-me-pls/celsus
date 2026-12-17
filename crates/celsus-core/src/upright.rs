//! Pages turned with `/Rotate`, set upright.
//!
//! A page in landscape is often drawn on a portrait sheet and turned for viewing, its text running up the sheet
//! so that it reads across once turned. Text is only read and rewritten where it runs across the page as drawn,
//! so such a page would keep every word. Here the drawing of each such page is turned instead, with a matrix
//! around its content, and the page given the box it is seen in: it looks just as before, and its text runs
//! across.

use celsus_pdf::object::{Dict, Object, get, numbers};
use celsus_pdf::write::Saver;
use celsus_pdf::{Document, Page};

/// The file with its turned pages set upright, or None where there is none to set.
///
/// Only pages whose letters run up the sheet so as to read across once turned; and not those with annotations
/// other than links, whose appearance would no longer turn with the page.
pub fn upright(doc: &Document) -> celsus_pdf::Result<Option<Vec<u8>>> {
    let pages = doc.pages()?;
    let mut saver = Saver::new(doc);
    let mut any = false;
    for page in &pages {
        if page.rotate % 90 != 0 || page.rotate % 360 == 0 || !turnable(doc, page) {
            continue;
        }
        if !reads_turned(doc, page) {
            continue;
        }
        let Object::Dict(mut dict) = saver.get(page.id)? else {
            continue;
        };
        let media = get(&page.dict, "MediaBox")
            .and_then(|b| doc.resolve(b).ok())
            .and_then(|b| numbers(&b))
            .filter(|b| b.len() == 4)
            .map(|b| {
                [
                    b[0].min(b[2]),
                    b[1].min(b[3]),
                    b[0].max(b[2]),
                    b[1].max(b[3]),
                ]
            })
            .unwrap_or(page.crop_box);
        let m = turn(page.rotate, page.crop_box);
        let before = saver.add(Object::Stream(celsus_pdf::object::Stream {
            dict: Dict::new(),
            data: format!(
                "q {} {} {} {} {} {} cm\n",
                m[0], m[1], m[2], m[3], m[4], m[5]
            )
            .into_bytes(),
        }));
        let after = saver.add(Object::Stream(celsus_pdf::object::Stream {
            dict: Dict::new(),
            data: b"\nQ\n".to_vec(),
        }));
        let mut parts = vec![Object::Ref(before)];
        match get(&dict, "Contents") {
            Some(Object::Array(a)) => parts.extend(a.iter().cloned()),
            Some(other @ Object::Ref(_)) => match doc.resolve(other).ok().as_deref() {
                Some(Object::Array(a)) => parts.extend(a.iter().cloned()),
                _ => parts.push(other.clone()),
            },
            Some(other) => parts.push(other.clone()),
            None => {}
        }
        parts.push(Object::Ref(after));
        dict.insert(b"Contents".to_vec(), Object::Array(parts));
        let boxed = |b: [f64; 4]| {
            let r = map_rect(&m, b);
            Object::Array(r.iter().map(|&v| Object::Real(v)).collect())
        };
        dict.insert(b"MediaBox".to_vec(), boxed(media));
        dict.insert(b"CropBox".to_vec(), boxed(page.crop_box));
        for key in ["BleedBox", "TrimBox", "ArtBox"] {
            dict.remove(key.as_bytes());
        }
        dict.insert(b"Rotate".to_vec(), Object::Int(0));
        dict.insert(b"Resources".to_vec(), Object::Dict(page.resources.clone()));
        if let Some(annots) = get(&page.dict, "Annots").and_then(|a| doc.resolve(a).ok()) {
            let mut list = Vec::new();
            for a in annots.as_array().unwrap_or_default() {
                let Some(mut ad) = doc.resolve(a).ok().and_then(|o| o.as_dict().cloned()) else {
                    continue;
                };
                if let Some(r) = get(&ad, "Rect")
                    .and_then(|r| doc.resolve(r).ok())
                    .and_then(|r| numbers(&r))
                    .filter(|r| r.len() == 4)
                {
                    ad.insert(b"Rect".to_vec(), boxed([r[0], r[1], r[2], r[3]]));
                }
                if let Some(q) = get(&ad, "QuadPoints")
                    .and_then(|q| doc.resolve(q).ok())
                    .and_then(|q| numbers(&q))
                {
                    let turned: Vec<Object> = q
                        .chunks_exact(2)
                        .flat_map(|p| {
                            let (x, y) = apply(&m, p[0], p[1]);
                            [Object::Real(x), Object::Real(y)]
                        })
                        .collect();
                    ad.insert(b"QuadPoints".to_vec(), Object::Array(turned));
                }
                match a {
                    Object::Ref(r) => {
                        saver.set(*r, Object::Dict(ad));
                        list.push(a.clone());
                    }
                    _ => list.push(Object::Dict(ad)),
                }
            }
            dict.insert(b"Annots".to_vec(), Object::Array(list));
        }
        saver.set(page.id, Object::Dict(dict));
        any = true;
    }
    if !any {
        return Ok(None);
    }
    saver.save().map(Some)
}

/// Whether most of the page's letters run so that they read across once the page is turned: up the sheet for a
/// page turned a quarter clockwise. Pages whose text runs across the sheet as drawn are turned to be read
/// sideways (a wide table set on its side), and are best left so. A page that is one picture has no letters.
fn reads_turned(doc: &Document, page: &Page) -> bool {
    let Ok(content) = celsus_pdf::interp::interpret(doc, page) else {
        return false;
    };
    let want = (page.rotate as f32).to_radians();
    let (mut turned, mut all) = (0usize, 0usize);
    for run in content
        .runs
        .iter()
        .filter(|r| r.render_mode != 3 && r.render_mode != 7)
    {
        let letters = run
            .glyphs
            .iter()
            .filter(|g| g.visible && g.text.chars().any(char::is_alphanumeric))
            .count();
        all += letters;
        let off = (run.angle - want).rem_euclid(std::f32::consts::TAU);
        if off.min(std::f32::consts::TAU - off) < 0.02 {
            turned += letters;
        }
    }
    all > 0 && turned * 2 > all
}

/// Whether the page's annotations all turn with it: links only, which are no more than a place on the page.
fn turnable(doc: &Document, page: &Page) -> bool {
    let Some(annots) = get(&page.dict, "Annots").and_then(|a| doc.resolve(a).ok()) else {
        return true;
    };
    annots.as_array().unwrap_or_default().iter().all(|a| {
        doc.resolve(a)
            .ok()
            .and_then(|o| o.as_dict().cloned())
            .is_some_and(|d| {
                get(&d, "Subtype").and_then(Object::as_name) == Some(b"Link")
                    && get(&d, "F")
                        .and_then(Object::as_i64)
                        .is_none_or(|f| f & 16 == 0)
            })
    })
}

/// The matrix that takes the page as drawn to the page as seen, turned clockwise by `rotate`, with the seen box's
/// lower left corner at the origin.
fn turn(rotate: i32, b: [f64; 4]) -> [f64; 6] {
    let [x0, y0, x1, y1] = b;
    match rotate.rem_euclid(360) {
        90 => [0.0, -1.0, 1.0, 0.0, -y0, x1],
        180 => [-1.0, 0.0, 0.0, -1.0, x1, y1],
        270 => [0.0, 1.0, -1.0, 0.0, y1, -x0],
        _ => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
    }
}

fn apply(m: &[f64; 6], x: f64, y: f64) -> (f64, f64) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

fn map_rect(m: &[f64; 6], b: [f64; 4]) -> [f64; 4] {
    let (ax, ay) = apply(m, b[0], b[1]);
    let (bx, by) = apply(m, b[2], b[3]);
    [ax.min(bx), ay.min(by), ax.max(bx), ay.max(by)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turned_box_lands_on_the_seen_one() {
        let b = [10.0, 20.0, 110.0, 220.0];
        for r in [90, 180, 270] {
            let m = turn(r, b);
            let seen = map_rect(&m, b);
            let (w, h) = if r == 180 {
                (100.0, 200.0)
            } else {
                (200.0, 100.0)
            };
            assert_eq!(seen, [0.0, 0.0, w, h], "rotate {r}");
        }
        // Turned clockwise by a quarter, the drawing's left edge is the top of what is seen.
        let m = turn(90, b);
        assert_eq!(apply(&m, 10.0, 120.0), (100.0, 100.0));
        assert_eq!(apply(&m, 60.0, 20.0), (0.0, 50.0));
    }
}
