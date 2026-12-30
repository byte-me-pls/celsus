//! Rewrite the first pages of a PDF with stand-in translations and say where every block was, to check the
//! layout of many files at once:
//!
//!     cargo run --release -p celsus-ocr --example stress -- in.pdf out.pdf blocks.json [--pages N]
//!         [--fonts DIR] [--grow PERCENT] [--ocr MODELS] [--sources FILE] [--translations FILE] [--to LANG]
//!
//! With `--sources`, the source text of every block that is to be translated is written to FILE as a JSON list.
//! With `--translations`, FILE is a JSON object from source text to its translation, and those are written in
//! place of stand-ins; a block whose source is not in it is left as printed and counted as `missing`.
//!
//! With `--ocr`, pages that are only a scanned picture are read first with the OCR models in MODELS (the
//! `ppocrv6-small` folder), as the app does.
//!
//! blocks.json lists, per page, its size and each block's box (top-left origin, points), whether it was
//! protected and whether its translation was written, and what was kept and why. A page that panics is
//! written as such and the run goes on with the next.

use std::collections::BTreeMap;
use std::path::PathBuf;

use celsus_core::BlockId;
use celsus_core::fonts::FontSet;
use celsus_core::render::BookWriter;
use serde_json::{Value, json};

fn stand_in(source: &str, grow: usize) -> String {
    source
        .split('\n')
        .map(|line| {
            let letters = |text: &str| -> String {
                text.chars()
                    .map(|c| match c {
                        'c' => 'ç',
                        's' => 'ş',
                        'g' => 'ğ',
                        'i' => 'ı',
                        'o' => 'ö',
                        'u' => 'ü',
                        'C' => 'Ç',
                        'S' => 'Ş',
                        'I' => 'İ',
                        c => c,
                    })
                    .collect()
            };
            let mut out = celsus_core::inline::map_text(line, letters, true);
            let extra = celsus_core::inline::without_tags(line).chars().count() * grow / 100;
            if extra > 0 {
                let filler: String = "ışığı ".chars().cycle().take(extra).collect();
                match celsus_core::layout::leader_span(&out) {
                    Some(span) => {
                        let gap = if out[..span.start].ends_with(' ') {
                            ""
                        } else {
                            " "
                        };
                        out.insert_str(span.start, &format!("{gap}{} ", filler.trim_end()));
                    }
                    None => {
                        out.push(' ');
                        out.push_str(&filler);
                    }
                }
            }
            out.trim_end().to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mut files: Vec<PathBuf> = Vec::new();
    let mut pages = 3usize;
    let mut fonts_dir = PathBuf::from("/usr/share/fonts/truetype");
    let mut grow = 20usize;
    let mut ocr: Option<PathBuf> = None;
    let mut sources_out: Option<PathBuf> = None;
    let mut given: Option<BTreeMap<String, String>> = None;
    let mut to = String::from("tr");
    while let Some(a) = args.next() {
        match a.as_str() {
            "--pages" => pages = args.next().ok_or("--pages needs a number")?.parse()?,
            "--fonts" => {
                fonts_dir = args
                    .next()
                    .map(PathBuf::from)
                    .ok_or("--fonts needs a directory")?
            }
            "--grow" => grow = args.next().ok_or("--grow needs a percentage")?.parse()?,
            "--ocr" => ocr = args.next().map(PathBuf::from),
            "--to" => to = args.next().ok_or("--to needs a language")?,
            "--sources" => sources_out = args.next().map(PathBuf::from),
            "--translations" => {
                let file = args.next().ok_or("--translations needs a file")?;
                given = Some(serde_json::from_slice(&std::fs::read(file)?)?);
            }
            _ => files.push(PathBuf::from(a)),
        }
    }
    let [input, output, report] =
        <[PathBuf; 3]>::try_from(files).map_err(|_| "need in.pdf out.pdf blocks.json")?;
    let to: celsus_core::Language = to.parse()?;
    let fonts = FontSet::for_language(&fonts_dir, &to);
    if fonts.is_empty() {
        return Err(format!("no usable fonts in {}", fonts_dir.display()).into());
    }
    std::panic::set_hook(Box::new(|_| {}));
    let start = std::time::Instant::now();
    let doc = celsus_pdf::Document::open(&input)?;
    let doc = match celsus_core::upright::upright(&doc)? {
        Some(bytes) => celsus_pdf::Document::load(bytes)?,
        None => doc,
    };
    let all = doc.pages()?;
    let mut read_by_ocr = Vec::new();
    if let Some(models) = &ocr {
        let scans: Vec<(usize, [f64; 4], i32)> = (1..=pages.min(all.len()))
            .filter(|&n| celsus_core::extract::picture_only(&doc, &all[n - 1]))
            .map(|n| (n, all[n - 1].crop_box, all[n - 1].rotate))
            .collect();
        if !scans.is_empty() {
            let reader = celsus_ocr::Reader::open(models)?;
            reader.read(&doc.data, &scans, |n, lines| {
                read_by_ocr.push(json!({"page": n, "lines": lines.len()}));
                doc.set_read_lines(n, lines);
                true
            })?;
        }
    }
    let mut writer = BookWriter::new(&doc, &fonts);
    let mut out_pages: Vec<Value> = Vec::new();
    let mut sources: Vec<String> = Vec::new();
    for n in 1..=pages.min(all.len()) {
        let page = &all[n - 1];
        let began = std::time::Instant::now();
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
            || -> Result<Value, String> {
                let extracted = celsus_core::extract::extract_page_in(&doc, page, n as u32, &[])
                    .map_err(|e| format!("extract: {e}"))?;
                let mut missing = 0usize;
                let translations: BTreeMap<BlockId, String> = extracted
                    .layout
                    .blocks
                    .iter()
                    .filter(|b| !b.protected)
                    .filter_map(|b| {
                        let source = b.source();
                        sources.push(source.clone());
                        match &given {
                            None => Some((b.id.clone(), stand_in(&source, grow))),
                            Some(given) => match given.get(&source) {
                                Some(t) => Some((b.id.clone(), t.clone())),
                                None => {
                                    missing += 1;
                                    None
                                }
                            },
                        }
                    })
                    .collect();
                // What the page would ask for again, shorter: the part of its size each block's own text needs.
                let fits: BTreeMap<_, f32> = writer
                    .fit(page, &extracted, &translations, &to)
                    .map_err(|e| format!("fit: {e}"))?
                    .into_iter()
                    .collect();
                let report = writer
                    .translate_page(page, &extracted, &translations, &to)
                    .map_err(|e| format!("write: {e}"))?;
                let blocks: Vec<Value> = extracted
                .layout
                .blocks
                .iter()
                .map(|b| {
                    json!({
                        "id": b.id.0,
                        "rect": [b.rect.x0, b.rect.y0, b.rect.x1, b.rect.y1],
                        "protected": b.protected,
                        "replaced": report.replaced.contains(&b.id),
                        "set": report.replaced.iter().position(|r| r == &b.id).and_then(|k| report.set.get(k)).map(|s| json!([s.size, s.squeeze, s.lines])),
                        "bold": b.style.bold,
                        "italic": b.style.italic,
                        "kind": if b.lines.len() == 1 { "single" } else if b.keeps_lines() { "entries" } else { "running" },
                        "written": translations.get(&b.id).map(|t| celsus_core::inline::without_tags(t)),
                        "size": b.style.font_size,
                        "chars": b.plain().chars().count(),
                        "room": celsus_core::pipeline::room(b, &to),
                        "fit": fits.get(&b.id),
                        "length": translations.get(&b.id).map(|t| celsus_core::pipeline::length_in(&celsus_core::inline::without_tags(t), &to)),
                        "source": b.source(),
                        "text": b.plain().chars().take(80).collect::<String>(),
                        "lines": b.lines.iter().map(|l| json!([l.rect.x0, l.rect.y0, l.rect.x1, l.rect.y1, l.text.chars().take(30).collect::<String>()])).collect::<Vec<_>>(),
                    })
                })
                .collect();
                Ok(json!({
                    "page": n,
                    "width": extracted.layout.width,
                    "height": extracted.layout.height,
                    "crop": page.crop_box,
                    "rotate": page.rotate,
                    "ocr": extracted.layout.ocr,
                    "blocks": blocks,
                    "kept": report.kept,
                    "missing": missing,
                }))
            },
        ));
        let ms = began.elapsed().as_millis() as u64;
        out_pages.push(match done {
            Ok(Ok(mut v)) => {
                v["ms"] = json!(ms);
                v
            }
            Ok(Err(e)) => json!({"page": n, "error": e, "ms": ms}),
            Err(p) => {
                let what = p
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                    .unwrap_or_default();
                json!({"page": n, "panic": what, "ms": ms})
            }
        });
    }
    let written = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| writer.finish()));
    let (finished, problem) = match written {
        Ok(Ok(bytes)) => {
            std::fs::write(&output, &bytes)?;
            (true, None)
        }
        Ok(Err(e)) => (false, Some(format!("finish: {e}"))),
        Err(_) => (false, Some("finish panicked".to_string())),
    };
    if let Some(file) = &sources_out {
        std::fs::write(file, serde_json::to_vec(&sources)?)?;
    }
    std::fs::write(
        &report,
        serde_json::to_vec(&json!({
            "pages_in_file": all.len(),
            "ocr": read_by_ocr,
            "pages": out_pages,
            "written": finished,
            "problem": problem,
            "ms": start.elapsed().as_millis() as u64,
        }))?,
    )?;
    Ok(())
}
