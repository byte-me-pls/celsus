//! Translating a book on the phone.
//!
//! The PDF is read, laid out and written again here. The only thing sent anywhere is the text to translate, to
//! the one address the reader chose, and that address is checked before anything is sent to it: see
//! [`vet_address`].

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use celsus_core::Language;
use celsus_core::fonts::{Family, FontFace, FontSet};
use celsus_core::pipeline::{self, Cache, Options, translate_document};
use celsus_core::provider::{ANSWER_WAIT, OpenAiCompatible};
use celsus_core::render::Issue;

use crate::EngineError;

/// The model provider translations are asked of.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Provider {
    /// The address of an OpenAI-compatible API, ending in `/v1`.
    pub address: String,
    /// The key it asks for, if it asks for one. It is used for requests and nothing else: it is never written
    /// to a file and never put in a message.
    pub key: Option<String>,
    pub model: String,
    /// Allow plain HTTP to an address on the reader's own network (a model on their computer). Without it only
    /// this phone itself may be spoken to without encryption.
    pub local_network: bool,
}

/// One translation to make.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Plan {
    /// The PDF to translate, a plain file path.
    pub source: String,
    /// Where the translated PDF is written. It is replaced only by a complete file.
    pub output: String,
    /// Where the translations are kept, so that a translation that is stopped and started again asks for
    /// nothing twice.
    pub kept: String,
    /// Folders to look for the system's fonts in, the first with any in it being used.
    pub fonts: Vec<String>,
    /// A folder with the app's own fonts (`sans.ttf`, `sans-bold.ttf`, `sans-italic.ttf`, `sans-bold-italic.ttf`,
    /// `serif.ttf`, `serif-italic.ttf`), used when the system has none the engine knows.
    pub spare_fonts: Option<String>,
    /// The language to translate into, as a tag such as `tr` or `pt-BR`.
    pub to: String,
    /// The book's title, which helps the model choose the right sense of a word.
    pub title: String,
    pub provider: Provider,
    /// The folder of the models that read scanned pages, if they were fetched. Without them a page that is only
    /// a picture is left as it is.
    pub reading_models: Option<String>,
}

/// Where a translation stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, uniffi::Enum)]
pub enum Stage {
    #[default]
    Running,
    /// Reading the words off scanned pages, before they are translated.
    Reading,
    /// The provider asked to wait, or failed and is being asked again.
    Waiting,
    /// Every page was gone through.
    Done,
    /// Stopped by the reader. What was translated is kept.
    Stopped,
    /// It could not go on; [`Progress::problem`] says why. What was translated is kept.
    Failed,
}

/// A block that was left as it was in the original.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct LeftBlock {
    pub page: u32,
    pub why: String,
}

/// How far a translation has got.
#[derive(Debug, Clone, Default, uniffi::Record)]
pub struct Progress {
    pub stage: Stage,
    pub pages: u32,
    pub pages_done: u32,
    /// Blocks written in the new language.
    pub blocks_translated: u32,
    /// Blocks left in the original: the translation did not fit, could not be written, or never came.
    pub blocks_left: u32,
    pub requests: u32,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    /// Seconds until the provider is asked again, while waiting.
    pub wait_seconds: u32,
    /// The translated file exists, with the pages finished so far.
    pub written: bool,
    pub problem: Option<String>,
    /// It stopped because the account has no credit left.
    pub out_of_credit: bool,
    /// Why blocks were left in the original, the first hundred.
    pub left: Vec<LeftBlock>,
    /// Pages that are only pictures and are being read, and how many of them are read.
    pub scans: u32,
    pub scans_read: u32,
    /// Pages that are only pictures and were left as they are, for the models that read them are not there.
    pub scans_unread: u32,
}

/// A translation that is running, or has ended. It runs on a thread of its own; the app asks how far it is.
#[derive(uniffi::Object)]
pub struct Translation {
    progress: Arc<Mutex<Progress>>,
    stop: Arc<AtomicBool>,
}

#[uniffi::export]
impl Translation {
    /// Check the plan and start translating. Nothing is sent anywhere if the plan is refused.
    #[uniffi::constructor]
    pub fn start(plan: Plan) -> Result<Self, EngineError> {
        let refused = |message: String| EngineError::Refused { message };
        let address =
            vet_address(&plan.provider.address, plan.provider.local_network).map_err(refused)?;
        let to: Language = plan
            .to
            .parse()
            .map_err(|_| refused(format!("{} is not a language", plan.to)))?;
        if plan.provider.model.trim().is_empty() {
            return Err(refused("no model was named".into()));
        }
        let progress = Arc::new(Mutex::new(Progress::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (shared, stopped) = (progress.clone(), stop.clone());
        std::thread::spawn(move || {
            let key = plan.provider.key.clone().filter(|k| !k.is_empty());
            let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                translate(&plan, &address, to, &shared, &stopped)
            }));
            let failed = match run {
                Ok(Ok(())) => return,
                Ok(Err(why)) => why,
                Err(_) => "the engine stopped unexpectedly".into(),
            };
            let mut now = lock(&shared);
            now.stage = Stage::Failed;
            now.problem = Some(without(&failed, key.as_deref()));
        });
        Ok(Self { progress, stop })
    }

    pub fn progress(&self) -> Progress {
        lock(&self.progress).clone()
    }

    /// Stop after the request that is under way. The pages finished so far are written and kept.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Drop for Translation {
    fn drop(&mut self) {
        // A translation nobody is asking about any more is not left running.
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn lock(progress: &Mutex<Progress>) -> std::sync::MutexGuard<'_, Progress> {
    progress.lock().unwrap_or_else(|e| e.into_inner())
}

/// `message` with the key taken out, should a provider or a library ever repeat it.
fn without(message: &str, key: Option<&str>) -> String {
    match key {
        Some(key) if key.len() >= 4 => message.replace(key, "(key)"),
        _ => message.to_owned(),
    }
}

/// The translations kept from earlier runs, saved again as they grow.
struct Kept {
    path: PathBuf,
    all: BTreeMap<String, String>,
    unsaved: usize,
}

impl Kept {
    fn open(path: &Path) -> Self {
        let all = std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Kept {
            path: path.to_owned(),
            all,
            unsaved: 0,
        }
    }

    fn save(&mut self) {
        if self.unsaved > 0
            && replace(
                &self.path,
                &serde_json::to_vec(&self.all).unwrap_or_default(),
            )
            .is_ok()
        {
            self.unsaved = 0;
        }
    }
}

impl Cache for Kept {
    fn get(&self, key: &str) -> Option<String> {
        self.all.get(key).cloned()
    }
    fn put(&mut self, key: &str, translation: &str) {
        self.all.insert(key.to_owned(), translation.to_owned());
        self.unsaved += 1;
        // Often enough that a phone that kills the app loses a page or two at most.
        if self.unsaved >= 40 {
            self.save();
        }
    }
}

/// Write `bytes` beside `path` and move them into place, so that a file is never seen half written.
fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let part = path.with_extension("part");
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, path)
}

/// The fonts translations are written in: the system's where the engine knows them, else the app's own.
fn fonts(plan: &Plan, to: &Language) -> FontSet {
    for dir in &plan.fonts {
        let set = FontSet::for_language(Path::new(dir), to);
        if !set.is_empty() {
            return set;
        }
    }
    let Some(dir) = plan.spare_fonts.as_deref().map(Path::new) else {
        return FontSet::default();
    };
    let named = [
        ("sans.ttf", Family::Sans, false, false),
        ("sans-bold.ttf", Family::Sans, true, false),
        ("sans-italic.ttf", Family::Sans, false, true),
        ("sans-bold-italic.ttf", Family::Sans, true, true),
        ("serif.ttf", Family::Serif, false, false),
        ("serif-italic.ttf", Family::Serif, false, true),
    ];
    FontSet::new(
        named
            .iter()
            .filter_map(|(file, family, bold, italic)| {
                FontFace::from_file(&dir.join(file), *family, *bold, *italic).ok()
            })
            .collect(),
    )
}

fn why(issue: &Issue) -> Option<String> {
    match issue {
        Issue::DoesNotFit { .. } => Some("Did not fit even at the smallest size".into()),
        Issue::MissingGlyphs { chars, .. } => {
            Some(format!("The typeface lacks letters it needs: {chars}"))
        }
        Issue::UnknownBlock { .. } => None,
    }
}

fn translate(
    plan: &Plan,
    address: &str,
    to: Language,
    shared: &Mutex<Progress>,
    stop: &Arc<AtomicBool>,
) -> Result<(), String> {
    let file =
        std::fs::read(&plan.source).map_err(|e| format!("could not open the document: {e}"))?;
    let doc = celsus_pdf::Document::load(file.clone())
        .map_err(|e| format!("could not open the document: {e}"))?;
    read_scans(plan, &file, &doc, shared, stop)?;
    drop(file);
    if stop.load(Ordering::Relaxed) {
        lock(shared).stage = Stage::Stopped;
        return Ok(());
    }
    let fonts = fonts(plan, &to);
    if fonts.is_empty() {
        return Err("no fonts were found on this phone to write the translation in".into());
    }
    let provider = OpenAiCompatible::new(
        address,
        plan.provider.key.clone(),
        plan.provider.model.trim(),
    )
    .answers_within(ANSWER_WAIT)
    .stopped_by(stop.clone());
    let mut options = Options::new(to);
    options.book.title = plan.title.clone();
    // The file is written as it grows, so that the pages done can be read while the rest are translated.
    options.written_every = 20;
    let output = Path::new(&plan.output);
    let mut kept = Kept::open(Path::new(&plan.kept));
    let mut report = |event: pipeline::Progress| {
        let mut now = lock(shared);
        match event {
            pipeline::Progress::Started { pages } => now.pages = pages as u32,
            pipeline::Progress::PageStarted { .. } => {
                now.stage = Stage::Running;
                now.wait_seconds = 0;
            }
            pipeline::Progress::PageDone {
                replaced,
                kept,
                missing,
                ..
            } => {
                now.pages_done += 1;
                now.blocks_translated += replaced as u32;
                now.blocks_left += (kept + missing) as u32;
            }
            pipeline::Progress::Waiting { seconds } => {
                now.stage = Stage::Waiting;
                now.wait_seconds = seconds as u32;
            }
            pipeline::Progress::Note { .. } => {}
            pipeline::Progress::Written { bytes } => {
                drop(now);
                if replace(output, &bytes).is_ok() {
                    lock(shared).written = true;
                }
            }
        }
    };
    let (bytes, outcome) = translate_document(
        &doc,
        &fonts,
        &provider,
        &options,
        &mut kept,
        &mut report,
        stop,
    )
    .map_err(|e| e.to_string())?;
    kept.unsaved += 1;
    kept.save();
    let written = outcome.pages > 0 && replace(output, &bytes).is_ok();
    let key = plan.provider.key.as_deref().filter(|k| !k.is_empty());
    let mut now = lock(shared);
    now.written |= written;
    now.requests = outcome.requests as u32;
    now.prompt_tokens = outcome.usage.prompt_tokens;
    now.completion_tokens = outcome.usage.completion_tokens;
    now.wait_seconds = 0;
    now.out_of_credit = outcome.out_of_credit;
    now.left = outcome
        .issues
        .iter()
        .filter_map(|(page, issue)| {
            Some(LeftBlock {
                page: *page,
                why: why(issue)?,
            })
        })
        .take(100)
        .collect();
    now.problem = outcome.failed.as_deref().map(|why| without(why, key));
    now.stage = if outcome.cancelled || stop.load(Ordering::Relaxed) {
        Stage::Stopped
    } else if outcome.failed.is_some() {
        Stage::Failed
    } else if outcome.pages > 0 && !written {
        now.problem = Some("the translated file could not be written".into());
        Stage::Failed
    } else {
        Stage::Done
    };
    Ok(())
}

/// Read the words off the pages of `doc` that are only pictures, and lay them on it. What was read before is
/// taken from beside the translations, so a page is read once.
fn read_scans(
    plan: &Plan,
    file: &[u8],
    doc: &celsus_pdf::Document,
    shared: &Mutex<Progress>,
    stop: &AtomicBool,
) -> Result<(), String> {
    let mut scans = crate::ocr::Scans::open(Path::new(&plan.kept).with_extension("scans.json"));
    let unread = scans.unread(doc);
    let models = plan
        .reading_models
        .as_deref()
        .map(Path::new)
        .filter(|m| celsus_ocr::ready(m));
    match models {
        Some(models) if !unread.is_empty() => {
            {
                let mut now = lock(shared);
                now.stage = Stage::Reading;
                now.scans = unread.len() as u32;
            }
            scans.read(models, file, doc, &unread, || {
                lock(shared).scans_read += 1;
                !stop.load(Ordering::Relaxed)
            })?;
            lock(shared).stage = Stage::Running;
        }
        _ => lock(shared).scans_unread = unread.len() as u32,
    }
    scans.lay_on(doc);
    Ok(())
}

/// Check where translations would be sent, and give the address back tidied.
///
/// A key and the text of a book go to this address, so it has to be one that keeps them private on the way:
///
/// - `https://` anywhere;
/// - `http://` to this phone itself (`127.0.0.1`, `localhost`), which never leaves it;
/// - `http://` to an address on the reader's own network (`192.168.…`, `10.…`, a `.local` name) only when
///   `local_network` says the reader asked for it.
///
/// An address with a name or password in it, or with a question mark, is refused.
pub fn vet_address(address: &str, local_network: bool) -> Result<String, String> {
    let address = address.trim().trim_end_matches('/');
    if address.is_empty() {
        return Err("no address was given".into());
    }
    if address.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("the address has a space in it".into());
    }
    let Some((scheme, rest)) = address.split_once("://") else {
        return Err("the address must start with https://".into());
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    if path.contains(['?', '#']) {
        return Err("the address must not have a ? or # in it".into());
    }
    if authority.contains('@') {
        return Err("the address must not carry a name or a password".into());
    }
    let (host, port) = match authority.strip_prefix('[') {
        Some(inner) => {
            let Some((host, after)) = inner.split_once(']') else {
                return Err("the address is not complete".into());
            };
            (host, after.strip_prefix(':'))
        }
        None => match authority.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        },
    };
    if host.is_empty() || port.is_some_and(|p| p.parse::<u16>().is_err()) {
        return Err("the address is not complete".into());
    }
    let host = host.to_ascii_lowercase();
    let v4 = host.parse::<Ipv4Addr>().ok();
    let v6 = host.parse::<Ipv6Addr>().ok();
    let this_phone = host == "localhost"
        || v4.is_some_and(|ip| ip.is_loopback())
        || v6.is_some_and(|ip| ip.is_loopback());
    let home =
        v4.is_some_and(|ip| ip.is_private() || ip.is_link_local()) || host.ends_with(".local");
    match scheme.to_ascii_lowercase().as_str() {
        "https" => {}
        "http" if this_phone || (home && local_network) => {}
        "http" if home => {
            return Err(
                "this address is not encrypted. Allow a model on your own network first, and use it only on a \
                 network you trust"
                    .into(),
            );
        }
        "http" => return Err("an address on the internet must start with https://".into()),
        _ => return Err("the address must start with https://".into()),
    }
    Ok(address.to_owned())
}

/// What became of asking a provider whether it is there and takes the key.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Reached {
    pub ok: bool,
    /// In words: how many models it offers, or what went wrong.
    pub message: String,
}

/// A question to a provider that is still on its way, or answered. Asking takes a moment, so it happens on a
/// thread of its own and the app looks for the answer.
#[derive(uniffi::Object)]
pub struct Probe {
    answer: Arc<Mutex<Option<Reached>>>,
}

#[uniffi::export]
impl Probe {
    /// Ask `provider` for its models and whether it takes the key. Nothing is spent by asking.
    #[uniffi::constructor]
    pub fn ask(provider: Provider) -> Result<Self, EngineError> {
        let address = vet_address(&provider.address, provider.local_network)
            .map_err(|message| EngineError::Refused { message })?;
        let answer = Arc::new(Mutex::new(None));
        let found = answer.clone();
        std::thread::spawn(move || {
            let key = provider.key.clone().filter(|k| !k.is_empty());
            let client = OpenAiCompatible::new(address, key.clone(), provider.model.trim())
                .answers_within(20);
            let model = provider.model.trim();
            let reached = match client.check_key().and_then(|()| client.list_models()) {
                Ok(models)
                    if model.is_empty()
                        || models.is_empty()
                        || models.iter().any(|m| m == model) =>
                {
                    Reached {
                        ok: true,
                        message: format!("Connected. {} models offered.", models.len()),
                    }
                }
                Ok(_) => Reached {
                    ok: false,
                    message: format!("Connected, but it offers no model named {model}."),
                },
                Err(e) if celsus_core::provider::is_out_of_credit(&e) => Reached {
                    ok: false,
                    message: "Connected, but the account has no credit left.".into(),
                },
                Err(e) => Reached {
                    ok: false,
                    message: without(&e.to_string(), key.as_deref()),
                },
            };
            *found.lock().unwrap_or_else(|e| e.into_inner()) = Some(reached);
        });
        Ok(Self { answer })
    }

    /// The answer, once there is one.
    pub fn answer(&self) -> Option<Reached> {
        self.answer
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

/// Check an address the reader typed, before it is saved. Gives it back tidied.
#[uniffi::export]
pub fn check_address(address: String, local_network: bool) -> Result<String, EngineError> {
    vet_address(&address, local_network).map_err(|message| EngineError::Refused { message })
}

/// The test provider that runs inside the app, and how to reach it.
#[derive(Debug, Clone, uniffi::Record)]
pub struct TestProvider {
    pub address: String,
    pub key: String,
    pub model: String,
}

/// Start the test provider inside the app, or give the one already started. It stands in for a real provider
/// so that translating can be tried without an account: it gives the text back with accents on its vowels. It
/// listens on this phone alone, on a port and with a key made anew each time the app starts.
#[uniffi::export]
pub fn test_provider() -> Result<TestProvider, EngineError> {
    static RUNNING: OnceLock<Result<(celsus_testapi::Server, String), String>> = OnceLock::new();
    let running = RUNNING.get_or_init(|| {
        let key = celsus_testapi::random_token().map_err(|e| e.to_string())?;
        let server = celsus_testapi::Server::start((Ipv4Addr::LOCALHOST, 0).into(), &key)
            .map_err(|e| e.to_string())?;
        Ok((server, key))
    });
    match running {
        Ok((server, key)) => Ok(TestProvider {
            address: server.base_url(),
            key: key.clone(),
            model: celsus_testapi::MODEL.into(),
        }),
        Err(why) => Err(EngineError::Refused {
            message: format!("the test provider could not start: {why}"),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Book;
    use std::time::{Duration, Instant};

    /// A folder of its own for one test, with the one-page book in it.
    fn desk(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("celsus-mobile-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("book.pdf"), crate::tests::one_page_pdf()).unwrap();
        dir
    }

    /// The fonts the tests write with, as the rest of the workspace finds them; none on a machine without.
    fn system_fonts() -> Option<String> {
        let dir = std::env::var("CELSUS_TEST_FONTS_DIR")
            .ok()
            .filter(|d| !d.is_empty())
            .unwrap_or_else(|| "/usr/share/fonts".into());
        (!FontSet::discover(Path::new(&dir)).is_empty()).then_some(dir)
    }

    fn plan(desk: &Path, fonts: &str, provider: Provider) -> Plan {
        let at = |name: &str| desk.join(name).to_str().unwrap().to_owned();
        Plan {
            source: at("book.pdf"),
            output: at("book.tr.pdf"),
            kept: at("book.tr.json"),
            fonts: vec![fonts.to_owned()],
            spare_fonts: None,
            to: "tr".into(),
            title: "A book".into(),
            provider,
            reading_models: None,
        }
    }

    fn finish(translation: &Translation) -> Progress {
        let started = Instant::now();
        loop {
            let now = translation.progress();
            if !matches!(now.stage, Stage::Running | Stage::Waiting | Stage::Reading) {
                return now;
            }
            assert!(
                started.elapsed() < Duration::from_secs(180),
                "still {:?}",
                now.stage
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn local(test: &TestProvider, key: &str, model: &str) -> Provider {
        Provider {
            address: test.address.clone(),
            key: Some(key.into()),
            model: model.into(),
            local_network: false,
        }
    }

    #[test]
    fn a_book_is_translated_through_the_test_provider_and_nothing_is_asked_twice() {
        let Some(fonts) = system_fonts() else { return };
        let desk = desk("whole");
        let test = test_provider().unwrap();
        let plan = plan(&desk, &fonts, local(&test, &test.key, &test.model));

        let first = finish(&Translation::start(plan.clone()).unwrap());
        assert_eq!(first.stage, Stage::Done, "{:?}", first.problem);
        assert_eq!(
            (
                first.pages,
                first.pages_done,
                first.blocks_translated,
                first.blocks_left
            ),
            (1, 1, 1, 0)
        );
        assert!(first.written && first.requests == 1 && first.prompt_tokens > 0);
        let translated = Book::open(plan.output.clone()).unwrap();
        assert_eq!(
            translated.page_text(1).unwrap().blocks[0].text,
            "Á págé óf thé bóók thát ís tó bé tránslátéd"
        );

        // The second time everything comes from what was kept.
        let again = finish(&Translation::start(plan).unwrap());
        assert_eq!(
            (again.stage, again.requests, again.blocks_translated),
            (Stage::Done, 0, 1)
        );
        std::fs::remove_dir_all(desk).unwrap();
    }

    /// A page that is only a picture is read, then translated, and read once. Run with `CELSUS_TEST_OCR_MODELS`
    /// set to the models' folder and `CELSUS_TEST_SCAN` to a PDF whose first page is a scan of printed text.
    #[test]
    fn a_scanned_page_is_read_and_then_translated() {
        let var = |name| std::env::var(name).ok().filter(|v: &String| !v.is_empty());
        let (Some(fonts), Some(models), Some(scan)) = (
            system_fonts(),
            var("CELSUS_TEST_OCR_MODELS"),
            var("CELSUS_TEST_SCAN"),
        ) else {
            return;
        };
        let desk = desk("scan");
        std::fs::copy(scan, desk.join("book.pdf")).unwrap();
        let test = test_provider().unwrap();
        let mut plan = plan(&desk, &fonts, local(&test, &test.key, &test.model));

        // Without the models the scan is left as it is, and said to be.
        let unread = finish(&Translation::start(plan.clone()).unwrap());
        assert!(unread.scans_unread >= 1 && unread.blocks_translated == 0);

        plan.reading_models = Some(models);
        let first = finish(&Translation::start(plan.clone()).unwrap());
        assert_eq!(first.stage, Stage::Done, "{:?}", first.problem);
        assert!(first.scans >= 1 && first.scans_read == first.scans);
        assert!(first.blocks_translated > 0, "{first:?}");
        let again = finish(&Translation::start(plan).unwrap());
        assert_eq!((again.scans, again.requests), (0, 0));
        std::fs::remove_dir_all(desk).unwrap();
    }

    /// The app's own fonts do when the system has none the engine knows. Run with `CELSUS_TEST_SPARE_FONTS` set
    /// to a folder holding them under the names the app gives them.
    #[test]
    fn the_apps_own_fonts_stand_in_for_the_systems() {
        let Some(spare) = std::env::var("CELSUS_TEST_SPARE_FONTS")
            .ok()
            .filter(|d| !d.is_empty())
        else {
            return;
        };
        let desk = desk("spare");
        let test = test_provider().unwrap();
        let mut plan = plan(
            &desk,
            "/no/fonts/here",
            local(&test, &test.key, &test.model),
        );
        plan.spare_fonts = Some(spare);
        let ended = finish(&Translation::start(plan.clone()).unwrap());
        assert_eq!(
            (ended.stage, ended.blocks_translated, ended.blocks_left),
            (Stage::Done, 1, 0),
            "{:?}",
            ended.problem
        );
        let translated = Book::open(plan.output).unwrap();
        assert!(
            translated.page_text(1).unwrap().blocks[0]
                .text
                .starts_with("Á págé")
        );
        std::fs::remove_dir_all(desk).unwrap();
    }

    /// A book translated through Celsus's own `translate` function, run on this computer with
    /// `supabase/functions/translate/dev.ts`. Run with `CELSUS_SERVICE_URL` (ending in `/v1`) and
    /// `CELSUS_SERVICE_TOKEN` set.
    #[test]
    fn a_book_is_translated_through_the_celsus_service() {
        let (Ok(address), Ok(token)) = (
            std::env::var("CELSUS_SERVICE_URL"),
            std::env::var("CELSUS_SERVICE_TOKEN"),
        ) else {
            return;
        };
        let Some(fonts) = system_fonts() else { return };
        let desk = desk("service");
        let service = Provider {
            address,
            key: Some(token),
            model: "celsus".into(),
            local_network: false,
        };
        let probe = Probe::ask(service.clone()).unwrap();
        let started = Instant::now();
        let reached = loop {
            if let Some(answer) = probe.answer() {
                break answer;
            }
            assert!(started.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(reached.ok, "{}", reached.message);
        let plan = plan(&desk, &fonts, service);
        let ended = finish(&Translation::start(plan.clone()).unwrap());
        assert_eq!(
            (ended.stage, ended.blocks_translated),
            (Stage::Done, 1),
            "{:?}",
            ended.problem
        );
        let translated = Book::open(plan.output).unwrap();
        assert!(
            translated.page_text(1).unwrap().blocks[0]
                .text
                .starts_with("Á págé")
        );
        std::fs::remove_dir_all(desk).unwrap();
    }

    #[test]
    fn a_refused_key_ends_the_translation_and_is_not_repeated_in_the_message() {
        let Some(fonts) = system_fonts() else { return };
        let desk = desk("key");
        let test = test_provider().unwrap();
        let wrong = "sk-a-key-that-is-not-the-right-one";
        let plan = plan(&desk, &fonts, local(&test, wrong, &test.model));
        let ended = finish(&Translation::start(plan.clone()).unwrap());
        assert_eq!(ended.stage, Stage::Failed);
        let problem = ended.problem.unwrap();
        assert!(
            problem.contains("401") && !problem.contains(wrong),
            "{problem}"
        );
        assert!(!Path::new(&plan.output).exists());
        // Nor is the key in anything that was written.
        for entry in std::fs::read_dir(&desk).unwrap() {
            let bytes = std::fs::read(entry.unwrap().path()).unwrap();
            assert!(!String::from_utf8_lossy(&bytes).contains(wrong));
        }
        std::fs::remove_dir_all(desk).unwrap();
    }

    #[test]
    fn an_account_without_credit_is_told_apart() {
        let Some(fonts) = system_fonts() else { return };
        let desk = desk("credit");
        let test = test_provider().unwrap();
        let plan = plan(
            &desk,
            &fonts,
            local(&test, &test.key, celsus_testapi::MODEL_NO_CREDIT),
        );
        let ended = finish(&Translation::start(plan).unwrap());
        assert!(ended.stage == Stage::Failed && ended.out_of_credit);
        std::fs::remove_dir_all(desk).unwrap();
    }

    #[test]
    fn a_plan_that_is_not_allowed_sends_nothing() {
        let desk = desk("refused");
        let provider = |address: &str| Provider {
            address: address.into(),
            key: Some("a-key".into()),
            model: "m".into(),
            local_network: false,
        };
        for address in [
            "http://example.com/v1",
            "ftp://example.com",
            "http://192.168.1.20:11434/v1",
            "",
        ] {
            let refused = Translation::start(plan(&desk, "/none", provider(address)));
            assert!(
                matches!(refused, Err(EngineError::Refused { .. })),
                "{address}"
            );
        }
        let mut no_language = plan(&desk, "/none", provider("https://example.com/v1"));
        no_language.to = "not a language".into();
        assert!(matches!(
            Translation::start(no_language),
            Err(EngineError::Refused { .. })
        ));
        std::fs::remove_dir_all(desk).unwrap();
    }

    #[test]
    fn only_addresses_that_keep_the_text_private_are_taken() {
        for (address, tidy) in [
            ("https://api.openai.com/v1", "https://api.openai.com/v1"),
            (
                " https://api.example.com/v1/ ",
                "https://api.example.com/v1",
            ),
            ("HTTPS://Example.com:8443/v1", "HTTPS://Example.com:8443/v1"),
            ("http://127.0.0.1:8787/v1", "http://127.0.0.1:8787/v1"),
            ("http://localhost:11434/v1", "http://localhost:11434/v1"),
            ("http://[::1]:8787/v1", "http://[::1]:8787/v1"),
        ] {
            assert_eq!(vet_address(address, false).as_deref(), Ok(tidy));
        }
        for address in [
            "http://example.com/v1",
            "http://8.8.8.8/v1",
            "example.com/v1",
            "file:///etc/passwd",
            "https://user:pass@example.com/v1",
            "http://127.0.0.1@example.com/v1",
            "https://example.com/v1?key=1",
            "https://example.com/v1#x",
            "https:///v1",
            "https://example.com:port/v1",
            "https://exa mple.com/v1",
            // Other ways of writing 127.0.0.1 are names as far as this goes, and names need https.
            "http://2130706433/v1",
            "http://0x7f.0.0.1/v1",
            "http://127.1/v1",
            "http://localhost.example.com/v1",
        ] {
            assert!(vet_address(address, true).is_err(), "{address}");
        }
        // The reader's own network only when they asked for it.
        for address in [
            "http://192.168.1.20:11434/v1",
            "http://10.0.2.2:8787/v1",
            "http://desk.local:1234/v1",
        ] {
            assert!(vet_address(address, false).is_err(), "{address}");
            assert!(vet_address(address, true).is_ok(), "{address}");
        }
    }

    #[test]
    fn a_provider_is_asked_whether_it_is_there() {
        let test = test_provider().unwrap();
        let answer = |provider: Provider| {
            let probe = Probe::ask(provider).unwrap();
            let started = Instant::now();
            loop {
                if let Some(answer) = probe.answer() {
                    return answer;
                }
                assert!(started.elapsed() < Duration::from_secs(30));
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        assert!(answer(local(&test, &test.key, &test.model)).ok);
        let wrong = answer(local(&test, "sk-not-the-key-at-all", &test.model));
        assert!(
            !wrong.ok && !wrong.message.contains("sk-not-the-key-at-all"),
            "{}",
            wrong.message
        );
        assert!(!answer(local(&test, &test.key, "some-other-model")).ok);
    }
}
