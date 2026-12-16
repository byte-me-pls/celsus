//! The visible glyphs of one page as the interpreter gives them, for looking into a page that reads wrong:
//!
//!     cargo run -p celsus-core --example glyphs_dump -- in.pdf PAGE [TEXT]
//!
//! One line per glyph: run, glyph, font, size, render mode, bounds (PDF space), origin and text. With TEXT, only
//! the runs whose text contains it.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let path = args.next().ok_or("usage: glyphs_dump in.pdf PAGE [TEXT]")?;
    let n: usize = args.next().ok_or("missing PAGE")?.parse()?;
    let filter = args.next();
    let doc = celsus_pdf::Document::open(&path)?;
    let page = &doc.pages()?[n - 1];
    let content = celsus_pdf::interp::interpret(&doc, page)?;
    for (ri, run) in content.runs.iter().enumerate() {
        let text: String = run.glyphs.iter().map(|g| g.text.as_str()).collect();
        if filter.as_deref().is_some_and(|f| !text.contains(f)) {
            continue;
        }
        println!(
            "run {ri} {:?} size {} mode {} angle {:.2}: {text:?}",
            run.font.name, run.size, run.render_mode, run.angle
        );
        for (gi, g) in run
            .glyphs
            .iter()
            .enumerate()
            .take(if std::env::var_os("ALL").is_some() {
                usize::MAX
            } else {
                6
            })
        {
            println!(
                "  {gi} {:?} bounds {:.2?} origin {:.2?} visible {}",
                g.text, g.bounds, g.origin, g.visible
            );
        }
    }
    Ok(())
}
