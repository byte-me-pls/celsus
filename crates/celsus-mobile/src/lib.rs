//! The Celsus engine as the phone app calls it.
//!
//! Everything here runs on the phone: the PDF never leaves it. The app's JavaScript reaches these functions through
//! bindings generated from the `uniffi` attributes below (see `mobile/modules/celsus-engine`).

use std::sync::{Mutex, mpsc};

mod draw;
mod ocr;
mod photos;
mod translate;

pub use draw::{DrawnPage, PageDrawer};
pub use ocr::{DownloadProgress, ModelDownload, reading_models_ready, reading_models_size};
pub use photos::{Straightened, photos_to_pdf, straighten_photo};

pub use translate::{
    LeftBlock, Plan, Probe, Progress, Provider, Reached, Stage, TestProvider, Translation,
    check_address, test_provider, vet_address,
};

uniffi::setup_scaffolding!();

/// Why the engine could not do what was asked. The message is meant for a developer, not for the reader.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum EngineError {
    #[error("could not open the document: {message}")]
    Open { message: String },
    #[error("page {page}: {message}")]
    Page { page: u32, message: String },
    /// What was asked is not allowed or not complete; nothing was done.
    #[error("{message}")]
    Refused { message: String },
}

/// What one page holds, as far as translating it goes.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PageSummary {
    /// 1 for the first page.
    pub number: u32,
    /// Blocks of text that would be translated.
    pub blocks: u32,
    /// Blocks left as they are: formulas, code and the like.
    pub protected_blocks: u32,
    /// Pictures on the page.
    pub pictures: u32,
    /// Characters in the blocks that would be translated; what a translation is billed by.
    pub characters: u64,
}

/// One block of text on a page: a paragraph, a heading, a formula.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct BlockText {
    pub text: String,
    /// Left as it is by a translation: a formula, code and the like.
    pub protected: bool,
    /// Where it stands on the page, in points from the top-left corner.
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub font_size: f32,
    pub bold: bool,
    pub italic: bool,
    pub centered: bool,
}

/// The text of one page, block by block in reading order, and the page's size in points.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PageText {
    pub number: u32,
    pub width: f32,
    pub height: f32,
    pub blocks: Vec<BlockText>,
}

/// What can be asked about a page, and where to send the answer.
enum Request {
    Summary(u32, mpsc::Sender<Result<PageSummary, EngineError>>),
    Text(u32, mpsc::Sender<Result<PageText, EngineError>>),
}

/// An open PDF.
///
/// The document lives on a thread of its own, which answers one request at a time: the parser shares its caches
/// through `Rc`, so it cannot be handed between the app's threads.
#[derive(uniffi::Object)]
pub struct Book {
    ask: Mutex<mpsc::Sender<Request>>,
    pages: u32,
}

#[uniffi::export]
impl Book {
    /// Open the PDF at `path`, a plain file path the app can read.
    #[uniffi::constructor]
    pub fn open(path: String) -> Result<Self, EngineError> {
        let (ask, requests) = mpsc::channel::<Request>();
        let (opened, wait) = mpsc::channel();
        std::thread::spawn(move || {
            let open = |e: &dyn std::fmt::Display| EngineError::Open {
                message: e.to_string(),
            };
            let doc = match celsus_pdf::Document::open(&path) {
                Ok(doc) => doc,
                Err(e) => return drop(opened.send(Err(open(&e)))),
            };
            match doc.pages() {
                Ok(pages) => drop(opened.send(Ok(pages.len() as u32))),
                Err(e) => return drop(opened.send(Err(open(&e)))),
            }
            // Ends when the `Book` is dropped and its sender with it.
            for request in requests {
                match request {
                    Request::Summary(number, answer) => drop(answer.send(summarize(&doc, number))),
                    Request::Text(number, answer) => drop(answer.send(read(&doc, number))),
                }
            }
        });
        let pages = wait.recv().map_err(|_| gone())??;
        Ok(Self {
            ask: Mutex::new(ask),
            pages,
        })
    }

    pub fn page_count(&self) -> u32 {
        self.pages
    }

    /// Lay out one page and count what is on it. `number` is 1 for the first page.
    pub fn page_summary(&self, number: u32) -> Result<PageSummary, EngineError> {
        let (answer, wait) = mpsc::channel();
        self.ask
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .send(Request::Summary(number, answer))
            .map_err(|_| gone())?;
        wait.recv().map_err(|_| gone())?
    }

    /// The text of one page, to read it on the phone. `number` is 1 for the first page.
    pub fn page_text(&self, number: u32) -> Result<PageText, EngineError> {
        let (answer, wait) = mpsc::channel();
        self.ask
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .send(Request::Text(number, answer))
            .map_err(|_| gone())?;
        wait.recv().map_err(|_| gone())?
    }
}

/// The document's thread stopped, which only a panic in the parser does.
fn gone() -> EngineError {
    EngineError::Open {
        message: "the document is no longer open".into(),
    }
}

/// Lay out page `number` of `doc`.
fn extract(
    doc: &celsus_pdf::Document,
    number: u32,
) -> Result<(celsus_pdf::Page, celsus_core::extract::ExtractedPage), EngineError> {
    let fail = |message: String| EngineError::Page {
        page: number,
        message,
    };
    let pages = doc.pages().map_err(|e| fail(e.to_string()))?;
    let count = pages.len();
    let page = number
        .checked_sub(1)
        .and_then(|i| pages.into_iter().nth(i as usize))
        .ok_or_else(|| fail(format!("the document has {count} pages")))?;
    let extracted =
        celsus_core::extract::extract_page(doc, &page, number).map_err(|e| fail(e.to_string()))?;
    Ok((page, extracted))
}

fn summarize(doc: &celsus_pdf::Document, number: u32) -> Result<PageSummary, EngineError> {
    let (page, extracted) = extract(doc, number)?;
    let blocks = &extracted.layout.blocks;
    Ok(PageSummary {
        number,
        blocks: blocks.iter().filter(|b| !b.protected).count() as u32,
        protected_blocks: blocks.iter().filter(|b| b.protected).count() as u32,
        pictures: celsus_pdf::image::page_images(doc, &page).len() as u32,
        characters: blocks
            .iter()
            .filter(|b| !b.protected)
            .map(|b| b.plain().chars().count() as u64)
            .sum(),
    })
}

fn read(doc: &celsus_pdf::Document, number: u32) -> Result<PageText, EngineError> {
    let (_, extracted) = extract(doc, number)?;
    let layout = extracted.layout;
    Ok(PageText {
        number,
        width: layout.width,
        height: layout.height,
        blocks: layout
            .blocks
            .iter()
            .map(|b| BlockText {
                text: b.plain(),
                protected: b.protected,
                left: b.rect.x0,
                top: b.rect.y0,
                right: b.rect.x1,
                bottom: b.rect.y1,
                font_size: b.style.font_size,
                bold: b.style.bold,
                italic: b.style.italic,
                centered: b.align == celsus_core::layout::Align::Center,
            })
            .collect(),
    })
}

/// The engine's version, to show in the app and to tell builds apart.
#[uniffi::export]
pub fn engine_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn a_missing_file_is_an_open_error() {
        let err = Book::open("/no/such/file.pdf".into()).err().unwrap();
        assert!(matches!(err, EngineError::Open { .. }));
    }

    /// A one-page PDF with a line of text, built by hand so the test needs no file.
    pub(crate) fn one_page_pdf() -> Vec<u8> {
        let text = "BT /F1 12 Tf 72 720 Td (A page of the book that is to be translated) Tj ET";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
             /Resources << /Font << /F1 5 0 R >> >> >>"
                .to_string(),
            format!("<< /Length {} >>\nstream\n{text}\nendstream", text.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend(format!("{} 0 obj\n{body}\nendobj\n", i + 1).bytes());
        }
        let xref = pdf.len();
        pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
        for at in offsets {
            pdf.extend(format!("{at:010} 00000 n \n").bytes());
        }
        pdf.extend(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .bytes(),
        );
        pdf
    }

    #[test]
    fn a_book_counts_its_pages_and_what_is_on_them() {
        let path = std::env::temp_dir().join(format!("celsus-mobile-{}.pdf", std::process::id()));
        std::fs::write(&path, one_page_pdf()).unwrap();
        let book = Book::open(path.to_str().unwrap().to_string()).unwrap();
        std::fs::remove_file(&path).unwrap();

        assert_eq!(book.page_count(), 1);
        let page = book.page_summary(1).unwrap();
        assert_eq!((page.number, page.blocks, page.protected_blocks), (1, 1, 0));
        assert_eq!(page.characters, 43);
        let text = book.page_text(1).unwrap();
        assert_eq!((text.width, text.height), (612.0, 792.0));
        assert_eq!(text.blocks.len(), 1);
        assert_eq!(
            text.blocks[0].text,
            "A page of the book that is to be translated"
        );
        assert!(text.blocks[0].left >= 72.0 && text.blocks[0].top < 100.0);
        for outside in [0, 2] {
            assert!(matches!(
                book.page_summary(outside),
                Err(EngineError::Page { .. })
            ));
        }
    }

    #[test]
    fn the_version_is_the_workspace_version() {
        assert_eq!(engine_version(), env!("CARGO_PKG_VERSION"));
    }
}
