//! Straighten photos of pages and lay them in a PDF, as the camera screen does.
//!
//! Usage: `straighten OUT.pdf PHOTO.jpg...`; the straightened pictures are written beside the PDF.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let out = args
        .next()
        .ok_or("usage: straighten OUT.pdf PHOTO.jpg...")?;
    let mut pages = Vec::new();
    for (i, photo) in args.enumerate() {
        let page = format!("{out}.{i}.jpg");
        let made = celsus_mobile::straighten_photo(photo.clone(), page.clone())?;
        println!(
            "{photo}: {}x{} found {}",
            made.width, made.height, made.found
        );
        pages.push(page);
    }
    celsus_mobile::photos_to_pdf(pages, out)?;
    Ok(())
}
