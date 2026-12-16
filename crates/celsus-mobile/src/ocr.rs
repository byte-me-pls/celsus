//! Reading scanned pages on the phone.
//!
//! A page that is only a picture has nothing to translate until its words are read off it. The models that read
//! them are fetched once, when the reader agrees (see [`ModelDownload`]); after that every scan is read here, on
//! the phone, and what was read is kept beside the book so that a page is read once.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use celsus_pdf::Document;
use celsus_pdf::interp::ScanLine;
use serde_json::{Value, json};

/// Whether the models are in `folder`, whole.
#[uniffi::export]
pub fn reading_models_ready(folder: String) -> bool {
    celsus_ocr::ready(Path::new(&folder))
}

/// How much fetching the models takes, in bytes.
#[uniffi::export]
pub fn reading_models_size() -> u64 {
    celsus_ocr::download_size()
}

/// How far fetching the models has got.
#[derive(Debug, Clone, Default, uniffi::Record)]
pub struct DownloadProgress {
    pub done: u64,
    pub total: u64,
    /// It ended: the models are there, or `problem` says why not.
    pub finished: bool,
    pub problem: Option<String>,
}

/// Fetching the reading models, on a thread of its own.
#[derive(uniffi::Object)]
pub struct ModelDownload {
    progress: Arc<Mutex<DownloadProgress>>,
    stop: Arc<AtomicBool>,
}

#[uniffi::export]
impl ModelDownload {
    /// Start fetching the models into `folder`. What is already there whole is not fetched again.
    #[uniffi::constructor]
    pub fn start(folder: String) -> Self {
        let progress = Arc::new(Mutex::new(DownloadProgress {
            total: celsus_ocr::download_size(),
            ..Default::default()
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (shared, stopped) = (progress.clone(), stop.clone());
        std::thread::spawn(move || {
            let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                celsus_ocr::download(Path::new(&folder), |done, total| {
                    let mut now = lock(&shared);
                    now.done = done;
                    now.total = total;
                    !stopped.load(Ordering::Relaxed)
                })
            }));
            let mut now = lock(&shared);
            now.finished = true;
            now.problem = match run {
                Ok(Ok(())) => None,
                Ok(Err(why)) => Some(why),
                Err(_) => Some("the download stopped unexpectedly".into()),
            };
        });
        ModelDownload { progress, stop }
    }

    pub fn progress(&self) -> DownloadProgress {
        lock(&self.progress).clone()
    }

    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What is known of a book's scanned pages: those found to carry text of their own, and the lines read off the
/// others. Kept as JSON beside the translations.
#[derive(Default)]
pub(crate) struct Scans {
    path: PathBuf,
    with_text: BTreeSet<usize>,
    read: BTreeMap<usize, Vec<ScanLine>>,
}

impl Scans {
    pub(crate) fn open(path: PathBuf) -> Self {
        let mut scans = Scans {
            path,
            ..Default::default()
        };
        let Some(value) = std::fs::read(&scans.path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        else {
            return scans;
        };
        if let Some(pages) = value["with_text"].as_array() {
            scans.with_text = pages
                .iter()
                .filter_map(|n| n.as_u64().map(|n| n as usize))
                .collect();
        }
        if let Some(read) = value["read"].as_object() {
            for (page, lines) in read {
                let (Ok(page), Some(lines)) = (page.parse::<usize>(), lines.as_array()) else {
                    continue;
                };
                let lines = lines
                    .iter()
                    .filter_map(|l| {
                        let b = l["bounds"].as_array()?;
                        let n = |i: usize| b.get(i).and_then(Value::as_f64).map(|v| v as f32);
                        Some(ScanLine {
                            text: l["text"].as_str()?.to_owned(),
                            bounds: [n(0)?, n(1)?, n(2)?, n(3)?],
                        })
                    })
                    .collect();
                scans.read.insert(page, lines);
            }
        }
        scans
    }

    fn save(&self) -> Result<(), String> {
        let read: serde_json::Map<String, Value> = self
            .read
            .iter()
            .map(|(page, lines)| {
                let lines: Vec<Value> = lines
                    .iter()
                    .map(|l| json!({"text": l.text, "bounds": l.bounds}))
                    .collect();
                (page.to_string(), Value::Array(lines))
            })
            .collect();
        let value = json!({"with_text": self.with_text, "read": read});
        let part = self.path.with_extension("part");
        std::fs::write(&part, value.to_string()).map_err(|e| e.to_string())?;
        std::fs::rename(&part, &self.path).map_err(|e| e.to_string())
    }

    /// The pages of `doc` that are only pictures and have not been read. What was found is kept.
    pub(crate) fn unread(&mut self, doc: &Document) -> Vec<usize> {
        let Ok(pages) = doc.pages() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut changed = false;
        for (i, page) in pages.iter().enumerate() {
            let n = i + 1;
            if self.read.contains_key(&n) || self.with_text.contains(&n) {
                continue;
            }
            if celsus_core::extract::picture_only(doc, page) {
                out.push(n);
            } else {
                self.with_text.insert(n);
                changed = true;
            }
        }
        if changed {
            let _ = self.save();
        }
        out
    }

    /// Read `pages` of `doc` (its bytes are `file`) with the models in `models`, keeping each page's lines as it
    /// is read. `go_on` is told each page done and says whether to go on.
    pub(crate) fn read(
        &mut self,
        models: &Path,
        file: &[u8],
        doc: &Document,
        pages: &[usize],
        mut go_on: impl FnMut() -> bool,
    ) -> Result<(), String> {
        if pages.is_empty() {
            return Ok(());
        }
        let reader = celsus_ocr::Reader::open(models)?;
        let all = doc.pages().map_err(|e| e.to_string())?;
        let todo: Vec<(usize, [f64; 4], i32)> = pages
            .iter()
            .filter_map(|&n| {
                all.get(n.wrapping_sub(1))
                    .map(|p| (n, p.crop_box, p.rotate))
            })
            .collect();
        let mut failed = None;
        reader.read(file, &todo, |n, lines| {
            self.read.insert(n, lines);
            if let Err(e) = self.save() {
                failed = Some(e);
                return false;
            }
            go_on()
        })?;
        failed.map_or(Ok(()), Err)
    }

    /// Give `doc` every page's lines that were read.
    pub(crate) fn lay_on(&self, doc: &Document) {
        for (&n, lines) in &self.read {
            if !lines.is_empty() {
                doc.set_read_lines(n, lines.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_read_is_kept_and_found_again() {
        let dir = std::env::temp_dir().join(format!("celsus-scans-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("book.scans.json");
        let mut scans = Scans::open(path.clone());
        scans.with_text.insert(1);
        scans.read.insert(
            2,
            vec![ScanLine {
                text: "Dear Sir,".into(),
                bounds: [72.0, 700.5, 160.0, 712.0],
            }],
        );
        scans.save().unwrap();
        let again = Scans::open(path);
        assert_eq!(again.with_text, BTreeSet::from([1]));
        assert_eq!(again.read[&2][0].text, "Dear Sir,");
        assert_eq!(again.read[&2][0].bounds, [72.0, 700.5, 160.0, 712.0]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
