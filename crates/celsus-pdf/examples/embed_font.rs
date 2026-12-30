//! Write a one-page PDF with a line of text in each of the given fonts, to see that they are embedded right:
//! `cargo run -p celsus-pdf --example embed_font -- out.pdf "中文测试 汉字 2024" font.ttc:2 other.ttf`
//!
//! A number after a colon picks a font of a collection. With `--subsets`, what goes into the file for each
//! font is also written beside the PDF, as `out.pdf.0.font`, `out.pdf.1.font`...

use std::fmt::Write as _;
use std::sync::Arc;

use celsus_pdf::embed::FontEmbedder;
use celsus_pdf::ttf::TrueType;
use celsus_pdf::write::Saver;
use celsus_pdf::{Dict, Document, ObjRef, Object, Stream};

/// A PDF with one empty A4 page: object 3.
fn empty_page() -> Vec<u8> {
    let objects = [
        "<</Type/Catalog/Pages 2 0 R>>",
        "<</Type/Pages/Kids[3 0 R]/Count 1>>",
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 595 842]>>",
    ];
    let mut out = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        writeln!(out, "{} 0 obj\n{body}\nendobj", i + 1).unwrap();
    }
    let xref = out.len();
    writeln!(out, "xref\n0 {}\n0000000000 65535 f ", objects.len() + 1).unwrap();
    for at in offsets {
        writeln!(out, "{at:010} 00000 n ").unwrap();
    }
    writeln!(
        out,
        "trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF",
        objects.len() + 1
    )
    .unwrap();
    out.into_bytes()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let subsets = args.iter().any(|a| a == "--subsets");
    args.retain(|a| a != "--subsets");
    let [output, text, fonts @ ..] = &args[..] else {
        return Err("usage: embed_font [--subsets] out.pdf text font[:index]...".into());
    };
    let doc = Document::load(empty_page())?;
    let mut saver = Saver::new(&doc);
    let mut content = String::new();
    let mut resources = Dict::new();
    for (n, spec) in fonts.iter().enumerate() {
        let (path, index) = match spec.rsplit_once(':') {
            Some((path, index)) if index.parse::<u32>().is_ok() => (path, index.parse()?),
            _ => (spec.as_str(), 0),
        };
        let font = TrueType::parse_shared(Arc::new(std::fs::read(path)?), index)?;
        let kind = if font.is_cff() { "CFF" } else { "TrueType" };
        let mut embedder = FontEmbedder::new(font);
        let codes = embedder.encode(text);
        let hex: String = codes.iter().map(|b| format!("{b:02X}")).collect();
        let y = 780 - 60 * n;
        writeln!(content, "BT /F{n} 28 Tf 40 {y} Td <{hex}> Tj ET")?;
        let target = saver.reserve();
        embedder.write(&mut saver, &format!("Sample{n}"), target);
        resources.insert(format!("F{n}").into_bytes(), Object::Ref(target));
        let used = codes
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        let program = embedder.font.subset(&used);
        println!(
            "{spec}: {kind}, {} glyphs drawn, {} bytes embedded before compression",
            codes.len() / 2,
            program.len()
        );
        if subsets {
            std::fs::write(format!("{output}.{n}.font"), program)?;
        }
    }
    let stream = saver.add(Object::Stream(Stream {
        dict: Dict::new(),
        data: content.into_bytes(),
    }));
    let page = ObjRef {
        num: 3,
        generation: 0,
    };
    let Object::Dict(mut dict) = saver.get(page)? else {
        return Err("the page is not a dictionary".into());
    };
    let mut fonts = Dict::new();
    fonts.insert(b"Font".to_vec(), Object::Dict(resources));
    dict.insert(b"Resources".to_vec(), Object::Dict(fonts));
    dict.insert(b"Contents".to_vec(), Object::Ref(stream));
    saver.set(page, Object::Dict(dict));
    std::fs::write(output, saver.save()?)?;
    Ok(())
}
