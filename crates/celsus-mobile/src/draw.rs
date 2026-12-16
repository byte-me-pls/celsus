//! Pages drawn as pictures, to show a page as it is laid out, with its figures, and the pages of a scan.
//!
//! Drawing takes a moment, so it happens on a thread of its own: the app asks for a page and looks for it. A
//! drawn page is written as a PNG file where the app said, so that it can be shown straight from there.

use std::sync::{Arc, Mutex, mpsc};

use crate::EngineError;

/// A page that was drawn, or could not be.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DrawnPage {
    /// 1 for the first page.
    pub number: u32,
    /// Where the picture was written; empty when it could not be drawn.
    pub path: String,
    pub width: u32,
    pub height: u32,
}

struct Ask {
    number: u32,
    width: u32,
    path: String,
}

/// Draws the pages of one PDF.
#[derive(uniffi::Object)]
pub struct PageDrawer {
    ask: Mutex<mpsc::Sender<Ask>>,
    done: Arc<Mutex<Vec<DrawnPage>>>,
    pages: u32,
}

#[uniffi::export]
impl PageDrawer {
    /// Open the PDF at `path` for drawing.
    #[uniffi::constructor]
    pub fn open(path: String) -> Result<Self, EngineError> {
        let file = std::fs::read(&path).map_err(|e| EngineError::Open {
            message: e.to_string(),
        })?;
        let (ask, asked) = mpsc::channel::<Ask>();
        let (opened, wait) = mpsc::channel();
        let done = Arc::new(Mutex::new(Vec::new()));
        let finished = done.clone();
        std::thread::Builder::new()
            .name("page-drawer".into())
            .stack_size(32 << 20)
            .spawn(move || {
                let drawer = celsus_core::see::Drawer::open(&file);
                drop(file);
                let _ = opened.send(drawer.pages() as u32);
                while let Ok(mut ask) = asked.recv() {
                    // Only the last of the pages asked for meanwhile is drawn: the reader has turned past
                    // the others, which are answered as not drawn.
                    let mut skipped = Vec::new();
                    while let Ok(next) = asked.try_recv() {
                        skipped.push(std::mem::replace(&mut ask, next));
                    }
                    let mut list = Vec::new();
                    for s in skipped {
                        list.push(DrawnPage {
                            number: s.number,
                            path: String::new(),
                            width: 0,
                            height: 0,
                        });
                    }
                    let drawn = ask
                        .number
                        .checked_sub(1)
                        .and_then(|i| drawer.draw(i as usize, ask.width))
                        .filter(|png| write(&ask.path, &png.data).is_ok());
                    list.push(match drawn {
                        Some(png) => DrawnPage {
                            number: ask.number,
                            path: ask.path,
                            width: png.width,
                            height: png.height,
                        },
                        None => DrawnPage {
                            number: ask.number,
                            path: String::new(),
                            width: 0,
                            height: 0,
                        },
                    });
                    finished
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .extend(list);
                }
            })
            .map_err(|e| EngineError::Open {
                message: e.to_string(),
            })?;
        let pages = wait.recv().map_err(|_| EngineError::Open {
            message: "the file could not be read for drawing".into(),
        })?;
        Ok(Self {
            ask: Mutex::new(ask),
            done,
            pages,
        })
    }

    /// Pages the drawer found: 0 when the file cannot be drawn at all.
    pub fn page_count(&self) -> u32 {
        self.pages
    }

    /// Draw page `number` (1 for the first) `width` pixels wide into a PNG file at `path`. The answer comes
    /// with `drawn`.
    pub fn draw(&self, number: u32, width: u32, path: String) -> Result<(), EngineError> {
        if !path.ends_with(".png") {
            return Err(EngineError::Refused {
                message: "a drawn page is written as a .png file".into(),
            });
        }
        self.ask
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .send(Ask {
                number,
                width,
                path,
            })
            .map_err(|_| EngineError::Open {
                message: "the drawer stopped".into(),
            })
    }

    /// The pages drawn since this was last asked, and those that could not be.
    pub fn drawn(&self) -> Vec<DrawnPage> {
        std::mem::take(&mut *self.done.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

/// Written next to its place and moved there, so that a picture is never shown half written.
fn write(path: &str, data: &[u8]) -> std::io::Result<()> {
    let part = format!("{path}.part");
    std::fs::write(&part, data)?;
    std::fs::rename(&part, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_drawn_into_a_png_file() {
        let dir = std::env::temp_dir().join(format!("celsus-draw-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pdf = dir.join("one.pdf");
        std::fs::write(&pdf, crate::tests::one_page_pdf()).unwrap();
        let drawer = PageDrawer::open(pdf.to_string_lossy().into()).unwrap();
        assert_eq!(drawer.page_count(), 1);
        let out = dir.join("one-1.png").to_string_lossy().to_string();
        assert!(drawer.draw(1, 300, "no-extension".into()).is_err());
        let answer = |drawer: &PageDrawer| {
            for _ in 0..250 {
                if let Some(page) = drawer.drawn().pop() {
                    return page;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            panic!("no answer from the drawer");
        };
        drawer.draw(1, 300, out.clone()).unwrap();
        let page = answer(&drawer);
        assert_eq!(
            (page.number, page.path.as_str(), page.width),
            (1, out.as_str(), 300)
        );
        assert!(page.height > 300, "a portrait page is taller than wide");
        assert_eq!(&std::fs::read(&out).unwrap()[..8], b"\x89PNG\r\n\x1a\n");
        drawer
            .draw(7, 300, dir.join("none.png").to_string_lossy().into())
            .unwrap();
        let missing = answer(&drawer);
        assert!(
            missing.number == 7 && missing.path.is_empty(),
            "there is no page 7"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
