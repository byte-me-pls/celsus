//! Pages photographed with the phone's camera, made into a PDF to translate.
//!
//! A photo of a page holds the table under it and is seen at a slant. The page is found in it (the largest
//! bright four-cornered shape), straightened to a flat rectangle, and its paper evened out so that shadows and the
//! fall of the light do not show; then the pages are laid one after another in a PDF, each the size of its
//! picture at the width of A4. When the page cannot be told from what is around it the photo is kept whole.

use std::io::Write as _;
use std::path::Path;

use image::{DynamicImage, ImageDecoder, ImageReader, RgbImage};

use crate::EngineError;

/// A photo, straightened.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Straightened {
    pub width: u32,
    pub height: u32,
    /// The page was found in the photo and cut out of it; otherwise the photo was kept whole.
    pub found: bool,
}

/// Straighten the photo at `source` and write it to `output`, a JPEG file.
#[uniffi::export]
pub fn straighten_photo(source: String, output: String) -> Result<Straightened, EngineError> {
    let refused = |message: String| EngineError::Refused { message };
    if !output.ends_with(".jpg") {
        return Err(refused(
            "the straightened photo is written to a .jpg file".into(),
        ));
    }
    let photo = open_photo(Path::new(&source)).map_err(refused)?;
    let (page, found) = straighten(&photo);
    let page = even_out(&page);
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 85)
        .encode_image(&page)
        .map_err(|e| refused(e.to_string()))?;
    write_whole(Path::new(&output), &jpeg).map_err(refused)?;
    Ok(Straightened {
        width: page.width(),
        height: page.height(),
        found,
    })
}

/// Lay the JPEG files `pages` one after another in a new PDF at `output`. Gives the number of pages.
#[uniffi::export]
pub fn photos_to_pdf(pages: Vec<String>, output: String) -> Result<u32, EngineError> {
    let refused = |message: String| EngineError::Refused { message };
    if pages.is_empty() {
        return Err(refused("there are no pages to put in the PDF".into()));
    }
    let mut jpegs = Vec::new();
    for page in &pages {
        jpegs.push(std::fs::read(page).map_err(|e| refused(format!("{page}: {e}")))?);
    }
    let pdf = pdf_of(&jpegs).ok_or_else(|| refused("a page is not a JPEG picture".into()))?;
    write_whole(Path::new(&output), &pdf).map_err(refused)?;
    Ok(pages.len() as u32)
}

fn write_whole(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let part = path.with_extension("part");
    std::fs::write(&part, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&part, path).map_err(|e| e.to_string())
}

/// The photo as it was seen: phones keep it as the sensor gives it and say in its EXIF how to turn it.
fn open_photo(path: &Path) -> Result<RgbImage, String> {
    let reader = ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let orientation = decoder.orientation().ok();
    let mut picture = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    if let Some(o) = orientation {
        picture.apply_orientation(o);
    }
    Ok(picture.to_rgb8())
}

/// The longest side a page is made, in pixels: about 240 dots an inch on A4.
const LONGEST: f64 = 2800.0;
/// The page is looked for in the photo made this small.
const LOOK: u32 = 480;

/// The page cut out of `photo` and made flat, or the photo whole when no page is found.
fn straighten(photo: &RgbImage) -> (RgbImage, bool) {
    let Some(corners) = find_page(photo) else {
        return (shrink(photo), false);
    };
    let [tl, tr, br, bl] = corners;
    let len = |a: (f64, f64), b: (f64, f64)| ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
    let mut w = len(tl, tr).max(len(bl, br));
    let mut h = len(tl, bl).max(len(tr, br));
    let fit = (LONGEST / w.max(h)).min(1.0);
    w *= fit;
    h *= fit;
    let (w, h) = (w.round().max(1.0) as u32, h.round().max(1.0) as u32);
    let Some(map) = homography(
        [
            (0.0, 0.0),
            (w as f64, 0.0),
            (w as f64, h as f64),
            (0.0, h as f64),
        ],
        [tl, tr, br, bl],
    ) else {
        return (shrink(photo), false);
    };
    let mut out = RgbImage::new(w, h);
    for (x, y, px) in out.enumerate_pixels_mut() {
        let (sx, sy) = project(&map, x as f64 + 0.5, y as f64 + 0.5);
        *px = sample(photo, sx - 0.5, sy - 0.5);
    }
    (out, true)
}

fn shrink(photo: &RgbImage) -> RgbImage {
    let long = photo.width().max(photo.height()) as f64;
    if long <= LONGEST {
        return photo.clone();
    }
    let fit = LONGEST / long;
    image::imageops::resize(
        photo,
        (photo.width() as f64 * fit).round() as u32,
        (photo.height() as f64 * fit).round() as u32,
        image::imageops::FilterType::Triangle,
    )
}

/// The corners of the page in `photo` (top left, top right, bottom right, bottom left, in its pixels), if it can
/// be told from what is around it: a four-cornered shape unlike the photo's edges, over a good part of the photo
/// and not all of it.
fn find_page(photo: &RgbImage) -> Option<[(f64, f64); 4]> {
    let scale = LOOK as f64 / photo.width().max(photo.height()) as f64;
    let small = image::imageops::resize(
        photo,
        ((photo.width() as f64 * scale).round() as u32).max(8),
        ((photo.height() as f64 * scale).round() as u32).max(8),
        image::imageops::FilterType::Triangle,
    );
    let small = image::imageops::blur(&small, 1.5);
    let (w, h) = (small.width() as usize, small.height() as usize);
    // What lies around the page is what the photo's edges show most; the page is what is unlike it. Telling
    // them apart by colour, and not by light, keeps a page's dark parts (a black band, a photo) with the page.
    let mut edge: [Vec<u8>; 3] = Default::default();
    let band = (w.min(h) / 25).max(1);
    for (x, y, px) in small.enumerate_pixels() {
        let (x, y) = (x as usize, y as usize);
        if x < band || y < band || x + band >= w || y + band >= h {
            for (plane, v) in edge.iter_mut().zip(px.0) {
                plane.push(v);
            }
        }
    }
    let around: Vec<f64> = edge
        .iter_mut()
        .map(|v| {
            v.sort_unstable();
            v[v.len() / 2] as f64
        })
        .collect();
    let unlike: Vec<u8> = small
        .pixels()
        .map(|px| {
            let d: f64 = (0..3).map(|c| (px.0[c] as f64 - around[c]).abs()).sum();
            (d / 3.0).min(255.0) as u8
        })
        .collect();
    // As unlike as the edges are among themselves is still the table: its grain, its shading.
    let mut on_edge: Vec<u8> = (0..w * h)
        .filter(|&p| {
            let (x, y) = (p % w, p / w);
            x < band || y < band || x + band >= w || y + band >= h
        })
        .map(|p| unlike[p])
        .collect();
    on_edge.sort_unstable();
    let grain = on_edge[on_edge.len() * 9 / 10];
    let level = grain.saturating_add(14).max(18);
    let bright: Vec<bool> = unlike.iter().map(|&v| v > level).collect();
    // The shapes unlike what is around, found by filling; a page parted by a fold or a band is one page, so
    // every large shape is taken.
    let mut seen = vec![false; w * h];
    let mut best: Vec<usize> = Vec::new();
    for start in 0..w * h {
        if !bright[start] || seen[start] {
            continue;
        }
        let mut shape = vec![start];
        seen[start] = true;
        let mut i = 0;
        while i < shape.len() {
            let p = shape[i];
            i += 1;
            let (x, y) = (p % w, p / w);
            let mut near = |q: usize| {
                if bright[q] && !seen[q] {
                    seen[q] = true;
                    shape.push(q);
                }
            };
            if x > 0 {
                near(p - 1);
            }
            if x + 1 < w {
                near(p + 1);
            }
            if y > 0 {
                near(p - w);
            }
            if y + 1 < h {
                near(p + w);
            }
        }
        if shape.len() * 50 >= w * h {
            best.extend(shape);
        }
    }
    // What the page holds that is like the table (a dark band, a photo) is a hole in it; whatever the shapes
    // close in, out of reach of the photo's edges, is page.
    let mut page = vec![false; w * h];
    for &p in &best {
        page[p] = true;
    }
    let mut outside = vec![false; w * h];
    let mut todo: Vec<usize> = (0..w * h)
        .filter(|&p| {
            let (x, y) = (p % w, p / w);
            (x == 0 || y == 0 || x + 1 == w || y + 1 == h) && !page[p]
        })
        .collect();
    for &p in &todo {
        outside[p] = true;
    }
    while let Some(p) = todo.pop() {
        let (x, y) = (p % w, p / w);
        let mut near = |q: usize| {
            if !page[q] && !outside[q] {
                outside[q] = true;
                todo.push(q);
            }
        };
        if x > 0 {
            near(p - 1);
        }
        if x + 1 < w {
            near(p + 1);
        }
        if y > 0 {
            near(p - w);
        }
        if y + 1 < h {
            near(p + w);
        }
    }
    let best: Vec<usize> = (0..w * h).filter(|&p| !outside[p]).collect();
    let share = best.len() as f64 / (w * h) as f64;
    if !(0.15..=0.97).contains(&share) {
        return None;
    }
    // Its corners are its points furthest along the four diagonals.
    let at = |p: usize| ((p % w) as f64, (p / w) as f64);
    let most = |f: &dyn Fn((f64, f64)) -> f64| {
        best.iter()
            .map(|&p| at(p))
            .max_by(|a, b| f(*a).total_cmp(&f(*b)))
    };
    let tl = most(&|(x, y)| -(x + y))?;
    let br = most(&|(x, y)| x + y)?;
    let tr = most(&|(x, y)| x - y)?;
    let bl = most(&|(x, y)| y - x)?;
    let quad = [tl, tr, br, bl];
    // A page fills the shape its corners make; a shape that does not is not a page (a hand, a lamp's glare).
    let area = shoelace(&quad);
    if area <= 0.0 || (best.len() as f64) < area * 0.85 || area < (w * h) as f64 * 0.15 {
        return None;
    }
    // Every corner turns the same way: the shape is convex.
    let turn = |a: (f64, f64), b: (f64, f64), c: (f64, f64)| {
        (b.0 - a.0) * (c.1 - b.1) - (b.1 - a.1) * (c.0 - b.0)
    };
    if !(0..4).all(|i| turn(quad[i], quad[(i + 1) % 4], quad[(i + 2) % 4]) > 0.0) {
        return None;
    }
    let back = 1.0 / scale;
    Some(quad.map(|(x, y)| ((x + 0.5) * back, (y + 0.5) * back)))
}

fn shoelace(q: &[(f64, f64); 4]) -> f64 {
    (0..4)
        .map(|i| {
            let (a, b) = (q[i], q[(i + 1) % 4]);
            a.0 * b.1 - b.0 * a.1
        })
        .sum::<f64>()
        / 2.0
}

/// The map that takes each of `from` to the same of `to`.
fn homography(from: [(f64, f64); 4], to: [(f64, f64); 4]) -> Option<[f64; 9]> {
    // Eight equations in the eight unknowns h0..h7, h8 being 1.
    let mut m = [[0f64; 9]; 8];
    for i in 0..4 {
        let ((x, y), (u, v)) = (from[i], to[i]);
        m[2 * i] = [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y, u];
        m[2 * i + 1] = [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y, v];
    }
    for col in 0..8 {
        let pivot = (col..8).max_by(|&a, &b| m[a][col].abs().total_cmp(&m[b][col].abs()))?;
        if m[pivot][col].abs() < 1e-12 {
            return None;
        }
        m.swap(col, pivot);
        for row in 0..8 {
            if row != col {
                let f = m[row][col] / m[col][col];
                let pivot_row = m[col];
                for (v, p) in m[row].iter_mut().zip(pivot_row).skip(col) {
                    *v -= f * p;
                }
            }
        }
    }
    let mut h = [0f64; 9];
    for i in 0..8 {
        h[i] = m[i][8] / m[i][i];
    }
    h[8] = 1.0;
    Some(h)
}

fn project(h: &[f64; 9], x: f64, y: f64) -> (f64, f64) {
    let d = h[6] * x + h[7] * y + h[8];
    (
        (h[0] * x + h[1] * y + h[2]) / d,
        (h[3] * x + h[4] * y + h[5]) / d,
    )
}

fn sample(img: &RgbImage, x: f64, y: f64) -> image::Rgb<u8> {
    let (w, h) = (img.width() as i64, img.height() as i64);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let at = |dx: i64, dy: i64| {
        let px = (x0 as i64 + dx).clamp(0, w - 1) as u32;
        let py = (y0 as i64 + dy).clamp(0, h - 1) as u32;
        img.get_pixel(px, py).0
    };
    let (a, b, c, d) = (at(0, 0), at(1, 0), at(0, 1), at(1, 1));
    let mut out = [0u8; 3];
    for k in 0..3 {
        let top = a[k] as f64 * (1.0 - fx) + b[k] as f64 * fx;
        let bottom = c[k] as f64 * (1.0 - fx) + d[k] as f64 * fx;
        out[k] = (top * (1.0 - fy) + bottom * fy).round().clamp(0.0, 255.0) as u8;
    }
    image::Rgb(out)
}

/// The page with its paper made even: each pixel is lightened by as much as the paper around it is darker than
/// white, so that a shadow or the fall of the light goes and the ink keeps its colour.
fn even_out(page: &RgbImage) -> RgbImage {
    let (w, h) = (page.width(), page.height());
    // The paper's light, from a small copy: the lightest of each neighbourhood is paper, not ink.
    let step = 16u32;
    let (sw, sh) = (w.div_ceil(step).max(1), h.div_ceil(step).max(1));
    let small = image::imageops::resize(
        &DynamicImage::ImageRgb8(page.clone()).to_luma8(),
        sw,
        sh,
        image::imageops::FilterType::Triangle,
    );
    let mut light = small.clone();
    let reach = 2i64;
    for y in 0..sh as i64 {
        for x in 0..sw as i64 {
            let mut most = 0u8;
            for dy in -reach..=reach {
                for dx in -reach..=reach {
                    let (px, py) = (
                        (x + dx).clamp(0, sw as i64 - 1),
                        (y + dy).clamp(0, sh as i64 - 1),
                    );
                    most = most.max(small.get_pixel(px as u32, py as u32).0[0]);
                }
            }
            light.put_pixel(x as u32, y as u32, image::Luma([most]));
        }
    }
    let light = image::imageops::blur(&light, 1.5);
    let light = image::imageops::resize(&light, w, h, image::imageops::FilterType::Triangle);
    let mut out = page.clone();
    for (x, y, px) in out.enumerate_pixels_mut() {
        let paper = light.get_pixel(x, y).0[0].max(40) as f64;
        // A page that is dark all over (a photo, a dark cover) is left as it is.
        if paper < 90.0 {
            continue;
        }
        let gain = 245.0 / paper;
        for c in px.0.iter_mut() {
            *c = (*c as f64 * gain).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// A PDF of the JPEG files `jpegs`, a page each, each as wide as A4 and as tall as its picture makes it.
fn pdf_of(jpegs: &[Vec<u8>]) -> Option<Vec<u8>> {
    let mut out: Vec<u8> = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets: Vec<usize> = Vec::new();
    let n = jpegs.len();
    // 1 catalog, 2 pages, then for each page: the page, its content, its picture.
    let page_id = |i: usize| 3 + i * 3;
    let object = |out: &mut Vec<u8>, offsets: &mut Vec<usize>, body: &[u8]| {
        offsets.push(out.len());
        let id = offsets.len();
        let _ = writeln!(out, "{id} 0 obj");
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    };
    object(&mut out, &mut offsets, b"<< /Type /Catalog /Pages 2 0 R >>");
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", page_id(i))).collect();
    object(
        &mut out,
        &mut offsets,
        format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")).as_bytes(),
    );
    for (i, jpeg) in jpegs.iter().enumerate() {
        let picture = celsus_pdf::image::jpeg_xobject(jpeg)?;
        let w = picture.dict.get(b"Width".as_slice())?.as_i64()? as f64;
        let h = picture.dict.get(b"Height".as_slice())?.as_i64()? as f64;
        let (pw, ph) = (595.28, (595.28 * h / w * 100.0).round() / 100.0);
        let id = page_id(i);
        object(
            &mut out,
            &mut offsets,
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw} {ph}] /Resources << /XObject << /Im0 {} 0 R >> >> /Contents {} 0 R >>",
                id + 2,
                id + 1
            )
            .as_bytes(),
        );
        let content = format!("q\n{pw} 0 0 {ph} 0 0 cm\n/Im0 Do\nQ\n");
        object(
            &mut out,
            &mut offsets,
            format!(
                "<< /Length {} >>\nstream\n{content}endstream",
                content.len()
            )
            .as_bytes(),
        );
        let space = match picture.dict.get(b"ColorSpace".as_slice()) {
            Some(celsus_pdf::Object::Name(n)) => String::from_utf8_lossy(n).into_owned(),
            _ => "DeviceRGB".into(),
        };
        let mut body = format!(
            "<< /Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /{space} /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
            jpeg.len()
        )
        .into_bytes();
        body.extend_from_slice(jpeg);
        body.extend_from_slice(b"\nendstream");
        object(&mut out, &mut offsets, &body);
    }
    let xref = out.len();
    let _ = write!(out, "xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1);
    for o in &offsets {
        let _ = writeln!(out, "{o:010} 00000 n ");
    }
    let _ = write!(
        out,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        offsets.len() + 1
    );
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A photo of a white page lying askew on a dark table, with lines of "ink" across it.
    fn photo_of_a_page() -> RgbImage {
        let (w, h) = (1200u32, 1600u32);
        let quad = [
            (250.0, 180.0),
            (1000.0, 260.0),
            (930.0, 1450.0),
            (160.0, 1360.0),
        ];
        let inside = |x: f64, y: f64| {
            (0..4).all(|i| {
                let (a, b) = (quad[i], quad[(i + 1) % 4]);
                (b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0) > 0.0
            })
        };
        RgbImage::from_fn(w, h, |x, y| {
            let (fx, fy) = (x as f64, y as f64);
            if inside(fx, fy) {
                // Paper lit from the left, with a dark line every 80 pixels.
                let lit = (230.0 - fx / 30.0) as u8;
                if (y / 8) % 10 == 0 && x % 50 < 40 {
                    image::Rgb([30, 30, 40])
                } else {
                    image::Rgb([lit, lit, lit - 5])
                }
            } else {
                image::Rgb([60, 45, 35])
            }
        })
    }

    #[test]
    fn the_page_is_found_and_made_flat() {
        let photo = photo_of_a_page();
        let corners = find_page(&photo).expect("the page is found");
        let want = [
            (250.0, 180.0),
            (1000.0, 260.0),
            (930.0, 1450.0),
            (160.0, 1360.0),
        ];
        for (got, want) in corners.iter().zip(want) {
            assert!(
                (got.0 - want.0).abs() < 20.0 && (got.1 - want.1).abs() < 20.0,
                "{got:?} {want:?}"
            );
        }
        let (page, found) = straighten(&photo);
        assert!(found);
        // As wide as the page's longer top or bottom, as tall as its longer side.
        assert!((page.width() as i64 - 775).abs() < 25, "{}", page.width());
        assert!(
            (page.height() as i64 - 1192).abs() < 25,
            "{}",
            page.height()
        );
        // No table is left at its corners, and the paper comes out even.
        let page = even_out(&page);
        for (x, y) in [
            (5, 5),
            (page.width() - 6, 5),
            (5, page.height() - 6),
            (page.width() - 6, page.height() - 6),
        ] {
            assert!(
                page.get_pixel(x, y).0[0] > 150,
                "{:?} at {x},{y}",
                page.get_pixel(x, y)
            );
        }
    }

    #[test]
    fn a_photo_with_no_page_in_it_is_kept_whole() {
        let dark = RgbImage::from_pixel(800, 600, image::Rgb([50, 50, 50]));
        assert!(find_page(&dark).is_none());
        let (kept, found) = straighten(&dark);
        assert!(!found && kept.dimensions() == (800, 600));
    }

    #[test]
    fn photos_become_a_pdf_that_opens() {
        let dir = std::env::temp_dir().join(format!("celsus-photos-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("photo.jpg");
        DynamicImage::ImageRgb8(photo_of_a_page())
            .save(&source)
            .unwrap();
        let page = dir.join("page.jpg");
        let made =
            straighten_photo(source.display().to_string(), page.display().to_string()).unwrap();
        assert!(made.found);
        let pdf = dir.join("pages.pdf");
        let pages = photos_to_pdf(
            vec![page.display().to_string(), page.display().to_string()],
            pdf.display().to_string(),
        )
        .unwrap();
        assert_eq!(pages, 2);
        let doc = celsus_pdf::Document::open(&pdf).unwrap();
        let all = doc.pages().unwrap();
        assert_eq!(all.len(), 2);
        assert!(celsus_core::extract::picture_only(&doc, &all[0]));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
