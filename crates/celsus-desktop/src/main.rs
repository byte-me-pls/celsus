// Hide the console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod jobs;
mod mcp_clients;

use celsus_store::{db, library, secrets};

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use celsus_core::metadata::{BookInfo, BookSample, identify};
use celsus_core::provider::OpenAiCompatible;
use celsus_core::translate::{BookContext, TranslationRequest, Translator};
use rusqlite::Connection;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;

struct App {
    db: Mutex<Connection>,
    library: PathBuf,
    db_path: PathBuf,
    runner: jobs::Runner,
}

/// The icon beside the clock, with the two entries of its menu, when the system has a place for one.
struct Tray {
    open: tauri::menu::MenuItem<tauri::Wry>,
    quit: tauri::menu::MenuItem<tauri::Wry>,
}

/// Bring the window back from the tray, from the taskbar or from behind the others.
fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        let _ = app.emit("window-shown", ());
    }
}

/// Put the window away in the tray. The window is told, so that it keeps what jobs do meanwhile to say later.
fn hide_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
        let _ = app.emit("window-hidden", ());
    }
}

/// The icon beside the clock. Closing the window leaves Celsus there, at work on its queue; its menu opens the
/// window again or quits.
fn make_tray(app: &AppHandle) -> tauri::Result<Tray> {
    use tauri::menu::{Menu, MenuItem};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
    let open = MenuItem::with_id(app, "open", "Open Celsus", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("Celsus")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_window(app),
            "quit" => quit_asking(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(Tray { open, quit })
}

/// Whether closing the window leaves Celsus running in the tray: when there is a tray, and the setting does not
/// say otherwise.
fn closes_to_tray(app: &AppHandle) -> bool {
    if app.try_state::<Tray>().is_none() {
        return false;
    }
    app.try_state::<App>().is_none_or(|state| {
        db::setting(&state.db.lock().unwrap(), "close_to_tray")
            .ok()
            .flatten()
            .is_none_or(|v| v != "0")
    })
}

/// The words of the tray's menu, in the language of the interface.
#[tauri::command]
fn tray_texts(app: AppHandle, open: String, quit: String) {
    if let Some(tray) = app.try_state::<Tray>() {
        let _ = tray.open.set_text(open);
        let _ = tray.quit.set_text(quit);
    }
}

/// What the tray icon says when the pointer is on it: what Celsus is doing, or what it did while the window was
/// closed.
#[tauri::command]
fn tray_status(app: AppHandle, text: String) {
    if let Some(tray) = app.tray_by_id("main") {
        let text = if text.is_empty() {
            "Celsus".to_owned()
        } else {
            format!("Celsus: {text}")
        };
        let _ = tray.set_tooltip(Some(text));
    }
}

/// Quit, unless a translation is running: then the window comes forward and asks first.
fn quit_asking(app: &AppHandle) {
    let busy = app.try_state::<App>().is_some_and(|a| a.runner.busy());
    if busy {
        show_window(app);
        let _ = app.emit("quit-asked", ());
    } else {
        app.exit(0);
    }
}

/// Quit, once the person has said so.
#[tauri::command]
fn app_quit(app: AppHandle) {
    app.exit(0);
}

/// Put the window away in the tray, once the person has said so.
#[tauri::command]
fn app_hide(app: AppHandle) {
    hide_window(&app);
}

type Res<T> = Result<T, String>;

pub use celsus_store::default_fonts_dir;

/// Values from a `.env` file in the working folder or one of its parents (used to set up a first provider while
/// developing).
fn dotenv() -> BTreeMap<String, String> {
    let mut dir = std::env::current_dir().ok();
    while let Some(d) = dir {
        if let Ok(text) = std::fs::read_to_string(d.join(".env")) {
            return text
                .lines()
                .filter_map(|l| l.split_once('='))
                .map(|(k, v)| (k.trim().to_owned(), v.trim().trim_matches('"').to_owned()))
                .collect();
        }
        dir = d.parent().map(Path::to_path_buf);
    }
    BTreeMap::new()
}

fn seed_provider(conn: &Connection) -> Res<()> {
    if !db::providers(conn)?.is_empty() {
        return Ok(());
    }
    let env = dotenv();
    let get = |k: &str| {
        std::env::var(k)
            .ok()
            .or_else(|| env.get(k).cloned())
            .filter(|v| !v.is_empty())
    };
    let (Some(url), Some(model)) = (get("CELSUS_API_URL"), get("CELSUS_MODEL")) else {
        return Ok(());
    };
    let name = if url.contains("nvidia") {
        "NVIDIA"
    } else if url.contains("openai") {
        "OpenAI"
    } else {
        "Model"
    };
    let id = db::save_provider(
        conn,
        &db::Provider {
            id: 0,
            name: name.into(),
            url,
            model,
            is_default: true,
            has_key: false,
        },
    )?;
    if let Some(key) = get("CELSUS_API_KEY")
        .or_else(|| get("NVIDIA_API_KEY"))
        .or_else(|| get("OPENAI_API_KEY"))
    {
        secrets::set_key(id, &key)?;
    }
    Ok(())
}

// ---------- library ----------

#[tauri::command]
fn library_list(app: State<App>) -> Res<Vec<db::Book>> {
    db::books(&app.db.lock().unwrap())
}

#[tauri::command]
fn book_get(app: State<App>, id: i64) -> Res<db::Book> {
    db::book(&app.db.lock().unwrap(), id)
}

#[tauri::command]
async fn pick_pdfs(handle: AppHandle) -> Vec<String> {
    handle
        .dialog()
        .file()
        .add_filter("PDF", &["pdf"])
        .blocking_pick_files()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|f| f.into_path().ok())
        .map(|p| p.display().to_string())
        .collect()
}

#[derive(Serialize)]
struct AddResult {
    added: Vec<db::Book>,
    failed: Vec<Failed>,
    /// Files that are in the library already: not added unless asked again with `again`.
    already: Vec<Already>,
    /// Books whose file was damaged and was read as far as it could be: some pages may be missing.
    repaired: Vec<i64>,
}

#[derive(Serialize)]
struct Failed {
    file: String,
    /// What went wrong, as a word the interface has text for (see library::add_failure).
    reason: String,
    detail: String,
}

#[derive(Serialize)]
struct Already {
    path: String,
    file: String,
    book: db::Book,
}

/// The PDF files among `paths`, with those in folders that were given (and their folders, down to a few
/// levels), and how many files were not PDFs.
#[tauri::command]
fn pdfs_in(paths: Vec<String>) -> (Vec<String>, usize) {
    fn walk(path: &Path, depth: usize, out: &mut Vec<String>, other: &mut usize) {
        if path.is_dir() {
            if depth > 4 {
                return;
            }
            let Ok(entries) = std::fs::read_dir(path) else {
                return;
            };
            let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
            entries.sort();
            for e in entries {
                walk(&e, depth + 1, out, other);
            }
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
        {
            out.push(path.display().to_string());
        } else if depth == 0 {
            *other += 1;
        }
    }
    let (mut out, mut other) = (Vec::new(), 0);
    for p in paths {
        walk(Path::new(&p), 0, &mut out, &mut other);
    }
    (out, other)
}

#[tauri::command]
async fn books_add(
    handle: AppHandle,
    paths: Vec<String>,
    ui_lang: Option<String>,
    again: Option<bool>,
) -> Res<AddResult> {
    let app = handle.state::<App>();
    let mut result = AddResult {
        added: Vec::new(),
        failed: Vec::new(),
        already: Vec::new(),
        repaired: Vec::new(),
    };
    for p in paths {
        let conn = app.db.lock().unwrap();
        let path = Path::new(&p);
        let file = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| p.clone());
        // The same file twice is one book, unless the user says otherwise.
        if again != Some(true)
            && let Ok(Some(book)) = library::same_file(&conn, &app.library, path)
        {
            result.already.push(Already {
                path: p.clone(),
                file,
                book,
            });
            continue;
        }
        match library::add_book_checked(&conn, &app.library, path) {
            Ok((b, repaired)) => {
                if repaired {
                    result.repaired.push(b.id);
                }
                result.added.push(b);
            }
            Err(e) => result.failed.push(Failed {
                file,
                reason: library::add_failure(&e).to_owned(),
                detail: e,
            }),
        }
    }
    let _ = handle.emit("library-changed", ());
    // Fill in what the file does not say (author, subject, language) in the background.
    let ids: Vec<i64> = result.added.iter().map(|b| b.id).collect();
    let lang = ui_lang.unwrap_or_else(|| "en".into());
    let h = handle.clone();
    std::thread::spawn(move || {
        for id in ids {
            if let Err(e) = recognise_and_fill(&h, id, &lang) {
                eprintln!("could not recognise book {id}: {e}");
            }
        }
    });
    Ok(result)
}

/// A client for the model chosen for `task`.
fn client_for(app: &App, task: &str) -> Res<OpenAiCompatible> {
    let (provider, model) = db::model_for(&app.db.lock().unwrap(), task)?.ok_or_else(|| {
        match task {
            "image" => "no_image_model",
            _ => "no_metadata_model",
        }
        .to_owned()
    })?;
    Ok(OpenAiCompatible::new(
        provider.url,
        secrets::get_key(provider.id),
        model,
    ))
}

/// Ask the book model what this book is.
fn recognise(app: &App, id: i64, ui_lang: &str) -> Res<BookInfo> {
    let book = db::book(&app.db.lock().unwrap(), id)?;
    let client = client_for(app, "metadata")?;
    let doc = library::open_book(&app.library, id)?;
    let sample = BookSample {
        file_name: book.original_name.clone(),
        title: book.title.clone(),
        author: book.author.clone(),
        text: library::opening_text(&doc, 3500),
        answer_language: ui_lang.to_owned(),
    };
    identify(&client, &sample)
        .map(|(info, _)| info)
        .map_err(|e| e.to_string())
}

/// Recognise a newly added book and fill the details that are still empty. A title taken from the file name is
/// replaced; one from the document's own metadata is kept.
fn recognise_and_fill(handle: &AppHandle, id: i64, ui_lang: &str) -> Res<()> {
    let app = handle.state::<App>();
    if db::model_for(&app.db.lock().unwrap(), "metadata")?.is_none() {
        return Ok(());
    }
    let info = recognise(&app, id, ui_lang)?;
    {
        let conn = app.db.lock().unwrap();
        let book = db::book(&conn, id)?;
        // A title made from the file name, or one a program left in the file ("Untitled", "Document1"), is not
        // the book's: what the book says of itself replaces it.
        let from_file_name = book.title
            == book
                .original_name
                .trim_end_matches(".pdf")
                .trim_end_matches(".PDF")
                .replace(['_', '-'], " ")
            || library::placeholder_title(&book.title);
        let pick = |current: &str, found: &str, replace: bool| {
            if (current.trim().is_empty() || replace) && !found.is_empty() {
                found.to_owned()
            } else {
                current.to_owned()
            }
        };
        db::update_book(
            &conn,
            id,
            &pick(&book.title, &info.title, from_file_name && info.recognised),
            &pick(&book.author, &info.author, false),
            &pick(&book.subject, &info.subject, false),
            &pick(&book.source_lang, &info.language, false),
        )?;
    }
    let _ = handle.emit("library-changed", ());
    let _ = handle.emit("book-recognised", id);
    Ok(())
}

/// What the book model says this book is, without saving it.
#[tauri::command]
async fn book_recognise(handle: AppHandle, id: i64, ui_lang: String) -> Res<BookInfo> {
    recognise(&handle.state::<App>(), id, &ui_lang)
}

#[tauri::command]
fn book_update(
    app: State<App>,
    id: i64,
    title: String,
    author: String,
    subject: String,
    source_lang: String,
) -> Res<db::Book> {
    let conn = app.db.lock().unwrap();
    db::update_book(
        &conn,
        id,
        title.trim(),
        author.trim(),
        subject.trim(),
        source_lang.trim(),
    )?;
    db::book(&conn, id)
}

#[tauri::command]
async fn book_delete(handle: AppHandle, id: i64) -> Res<()> {
    let app = handle.state::<App>();
    // A job on the book is stopped first, and waited for, so that it cannot write into the book's folder once
    // the book is gone (a new book may take its number and its folder).
    {
        let conn = app.db.lock().unwrap();
        for j in db::jobs(&conn, Some(id))? {
            if j.status == "queued" {
                db::set_status(&conn, j.id, "cancelled", None)?;
            }
        }
    }
    app.runner.cancel_book(id);
    for _ in 0..200 {
        let running = db::jobs(&app.db.lock().unwrap(), Some(id))?
            .iter()
            .any(|j| j.status == "running");
        if !running {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
    // Its translations go with it: the same file added again starts afresh.
    celsus_store::assistant::remove_book(&app.db, &app.library, id, || {
        let _ = handle.emit("library-changed", ());
    })?;
    Ok(())
}

#[derive(Serialize)]
struct BookFiles {
    source: String,
    cover: Option<String>,
    outputs: BTreeMap<String, String>,
}

/// Where a book's files are. `open` says the reader is opening it, which moves the book to the front of the
/// library; looking the files up for a cover does not.
#[tauri::command]
fn book_files(app: State<App>, id: i64, open: Option<bool>) -> Res<BookFiles> {
    let conn = app.db.lock().unwrap();
    let book = db::book(&conn, id)?;
    if open == Some(true) {
        db::touch_book(&conn, id)?;
    }
    let outputs = book
        .translated
        .keys()
        .map(|lang| (lang.clone(), library::output_file(&app.library, id, lang)))
        .filter(|(_, p)| p.exists())
        .map(|(l, p)| (l, p.display().to_string()))
        .collect();
    Ok(BookFiles {
        source: library::source_file(&app.library, id).display().to_string(),
        cover: book
            .has_cover
            .then(|| library::cover_file(&app.library, id).display().to_string()),
        outputs,
    })
}

/// Keep the cover the page drew for a book: its first page as a small JPEG.
#[tauri::command]
fn cover_save(app: State<App>, id: i64, jpeg: Vec<u8>) -> Res<()> {
    library::set_cover(&app.db.lock().unwrap(), &app.library, id, &jpeg)
}

#[tauri::command]
fn book_pages(app: State<App>, id: i64, lang: String) -> Res<Vec<(i64, i64)>> {
    db::translated_pages(&app.db.lock().unwrap(), id, &lang)
}

/// Characters of text on the given pages, for the cost estimate.
#[tauri::command]
async fn book_estimate(handle: AppHandle, id: i64, pages: Vec<i64>) -> Res<u64> {
    let app = handle.state::<App>();
    let doc = library::open_book(&app.library, id)?;
    let all = doc.pages().map_err(|e| e.to_string())?;
    let mut chars = 0u64;
    for n in pages {
        let Some(page) = all.get(n as usize - 1) else {
            continue;
        };
        if let Ok(e) = celsus_core::extract::extract_page(&doc, page, n as u32) {
            chars += e
                .layout
                .blocks
                .iter()
                .filter(|b| !b.protected)
                .map(|b| b.plain().chars().count() as u64)
                .sum::<u64>();
        }
    }
    Ok(chars)
}

/// Which of `pages` are scanned pictures without a text layer that have not been read yet.
#[tauri::command]
async fn book_scans(handle: AppHandle, id: i64, pages: Vec<i64>) -> Res<Vec<usize>> {
    let app = handle.state::<App>();
    let pages: Vec<usize> = pages.into_iter().map(|p| p as usize).collect();
    celsus_ocr::unread_pages(&app.library, id, &pages)
}

/// Whether the models that read scanned pages are here, and how many bytes they are to download.
#[tauri::command]
fn ocr_models() -> (bool, u64) {
    let dir = celsus_ocr::models_dir(&celsus_store::data_dir());
    (celsus_ocr::ready(&dir), celsus_ocr::download_size())
}

/// Download the models that read scanned pages, telling the window how far it got.
#[tauri::command]
async fn ocr_download(handle: AppHandle) -> Res<()> {
    let dir = celsus_ocr::models_dir(&celsus_store::data_dir());
    let mut said = u64::MAX;
    OCR_CANCEL.store(false, std::sync::atomic::Ordering::Relaxed);
    celsus_ocr::download(&dir, |done, total| {
        let percent = done * 100 / total.max(1);
        if percent != said {
            said = percent;
            let _ = handle.emit("ocr-download", percent);
        }
        !OCR_CANCEL.load(std::sync::atomic::Ordering::Relaxed)
    })
}

/// Set to stop the download of the OCR models.
static OCR_CANCEL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Stop downloading the OCR models.
#[tauri::command]
fn ocr_download_cancel() {
    OCR_CANCEL.store(true, std::sync::atomic::Ordering::Relaxed);
}

#[tauri::command]
async fn save_output(handle: AppHandle, id: i64, lang: String) -> Res<Option<String>> {
    let app = handle.state::<App>();
    // The language names a file: only a real language tag will do.
    parse_lang(&lang)?;
    let source = library::output_file(&app.library, id, &lang);
    let title = db::book(&app.db.lock().unwrap(), id)?.title;
    let suggested: String = title
        .chars()
        .map(|c| if r#"\/:*?"<>|"#.contains(c) { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_owned();
    let Some(target) = handle
        .dialog()
        .file()
        .add_filter("PDF", &["pdf"])
        .set_file_name(format!("{suggested} ({lang}).pdf"))
        .blocking_save_file()
        .and_then(|f| f.into_path().ok())
    else {
        return Ok(None);
    };
    std::fs::copy(&source, &target).map_err(|e| e.to_string())?;
    Ok(Some(target.display().to_string()))
}

/// A file's bytes, sent to the page as raw binary (PDF previews, covers).
#[tauri::command]
async fn read_file(path: String) -> Res<tauri::ipc::Response> {
    std::fs::read(&path)
        .map(tauri::ipc::Response::new)
        .map_err(|e| e.to_string())
}

// ---------- pictures ----------

#[derive(Serialize)]
struct ImageInfo {
    image: String,
    width: u32,
    height: u32,
    /// The redrawn file in the chosen language, if there is one.
    redrawn: Option<String>,
}

#[tauri::command]
async fn page_images(handle: AppHandle, id: i64, page: usize, lang: String) -> Res<Vec<ImageInfo>> {
    let app = handle.state::<App>();
    let doc = library::open_book(&app.library, id)?;
    let pages = doc.pages().map_err(|e| e.to_string())?;
    let p = pages.get(page.wrapping_sub(1)).ok_or("No such page.")?;
    Ok(celsus_pdf::image::page_images(&doc, p)
        .into_iter()
        .map(|i| {
            let file = library::find_redrawn(&app.library, id, &lang, page, i.id);
            ImageInfo {
                image: format!("{} {}", i.id.num, i.id.generation),
                width: i.width,
                height: i.height,
                redrawn: file.map(|f| f.display().to_string()),
            }
        })
        .collect())
}

/// The original picture as an image file (JPEG or PNG).
#[tauri::command]
async fn image_original(handle: AppHandle, id: i64, image: String) -> Res<tauri::ipc::Response> {
    let app = handle.state::<App>();
    let doc = library::open_book(&app.library, id)?;
    let obj = library::parse_image_id(&image).ok_or("bad picture id")?;
    let (bytes, _) =
        celsus_pdf::image::export(&doc, obj).ok_or("This picture's format cannot be read.")?;
    Ok(tauri::ipc::Response::new(bytes))
}

fn parse_lang(lang: &str) -> Res<celsus_core::Language> {
    lang.parse()
        .map_err(|e: celsus_core::language::InvalidLanguage| e.to_string())
}

/// Redraw a picture with its text in `lang`, then rewrite the translated book with it.
#[tauri::command]
async fn image_redraw(
    handle: AppHandle,
    id: i64,
    lang: String,
    page: usize,
    image: String,
    note: Option<String>,
) -> Res<String> {
    let app = handle.state::<App>();
    let to = parse_lang(&lang)?;
    let client = celsus_store::pictures::client(&app.db.lock().unwrap())?;
    // The model call takes a while; the database is locked only to write the book afterwards.
    let book = db::book(&app.db.lock().unwrap(), id)?;
    let doc = library::open_book(&app.library, id)?;
    let obj = library::parse_image_id(&image).ok_or("bad picture id")?;
    let pages = doc.pages().map_err(|e| e.to_string())?;
    let p = pages.get(page.wrapping_sub(1)).ok_or("No such page.")?;
    let info = celsus_pdf::image::page_images(&doc, p)
        .into_iter()
        .find(|i| i.id == obj)
        .ok_or("The picture is not on this page.")?;
    let (bytes, mime) =
        celsus_pdf::image::export(&doc, obj).ok_or("This picture's format cannot be read.")?;
    let aspect = info.width as f32 / info.height.max(1) as f32;
    let instructions = celsus_store::pictures::instructions(&book, page, &to, note.as_deref());
    let picture = client
        .edit_image(&bytes, mime, aspect, &instructions)
        .map_err(|e| {
            if celsus_core::provider::is_out_of_credit(&e) {
                "out_of_credit".to_owned()
            } else {
                e.to_string()
            }
        })?;
    let file = celsus_store::pictures::place(
        &app.db.lock().unwrap(),
        &app.library,
        id,
        &to,
        page,
        Some(&image),
        &picture,
    )?;
    let _ = handle.emit("library-changed", ());
    Ok(file.display().to_string())
}

/// Go back to the original picture.
#[tauri::command]
async fn image_restore(
    handle: AppHandle,
    id: i64,
    lang: String,
    page: usize,
    image: String,
) -> Res<()> {
    let app = handle.state::<App>();
    let to = parse_lang(&lang)?;
    celsus_store::pictures::restore(
        &app.db.lock().unwrap(),
        &app.library,
        id,
        &to,
        page,
        Some(&image),
    )?;
    let _ = handle.emit("library-changed", ());
    Ok(())
}

// ---------- jobs ----------

#[tauri::command]
fn job_create(
    handle: AppHandle,
    app: State<App>,
    book_id: i64,
    lang: String,
    pages: Vec<i64>,
    again: Option<bool>,
) -> Res<db::Job> {
    lang.parse::<celsus_core::Language>()
        .map_err(|e| e.to_string())?;
    // One spelling per language: "TR" and "tr" are the same translation, and the same file.
    let lang = lang.trim().to_lowercase();
    let mut pages = pages;
    pages.sort_unstable();
    pages.dedup();
    if pages.is_empty() {
        return Err("no_pages".into());
    }
    let job = {
        let conn = app.db.lock().unwrap();
        if db::model_for(&conn, "translate")?.is_none() {
            return Err("no_model".into());
        }
        // A book is not translated into the language it is written in: every page would be paid for, and
        // nothing would change.
        let source = db::book(&conn, book_id)?.source_lang.to_lowercase();
        let base = |l: &str| l.split(['-', '_']).next().unwrap_or("").to_owned();
        if !source.is_empty() && source != "auto" && base(&source) == base(&lang) {
            return Err("same_language".into());
        }
        // Pages to be translated anew: those translated already are asked for again, and keep their earlier
        // translation in the file until the new one is done.
        if again == Some(true) {
            let done: std::collections::BTreeSet<i64> =
                db::translated_pages(&conn, book_id, &lang)?
                    .into_iter()
                    .map(|(p, _)| p)
                    .collect();
            let redo: Vec<usize> = pages
                .iter()
                .filter(|p| done.contains(p))
                .map(|&p| p as usize)
                .collect();
            db::add_redo_pages(&conn, book_id, &lang, &redo)?;
        }
        // The same request sent twice (a double click) is one job.
        let same = db::jobs(&conn, Some(book_id))?.into_iter().find(|j| {
            matches!(j.status.as_str(), "queued" | "running")
                && j.target_lang == lang
                && j.pages == pages
        });
        match same {
            Some(j) => return Ok(j),
            None => {
                let id = db::insert_job(&conn, book_id, &lang, &pages)?;
                db::job(&conn, id)?
            }
        }
    };
    app.runner.wake();
    let _ = handle.emit("job-updated", job.clone());
    let _ = handle.emit("library-changed", ());
    Ok(job)
}

#[tauri::command]
fn jobs_list(app: State<App>, book_id: Option<i64>) -> Res<Vec<db::Job>> {
    db::jobs(&app.db.lock().unwrap(), book_id)
}

#[tauri::command]
fn job_cancel(handle: AppHandle, app: State<App>, id: i64) -> Res<()> {
    if !app.runner.cancel_running(id) {
        let conn = app.db.lock().unwrap();
        db::set_status(&conn, id, "cancelled", None)?;
        let _ = handle.emit("job-updated", db::job(&conn, id)?);
        let _ = handle.emit("library-changed", ());
    }
    Ok(())
}

/// Remove a book's translation into one language, and everything kept for it. A job on it is stopped first,
/// and waited for, so that it cannot write its pages back once they are gone.
#[tauri::command]
async fn translation_remove(handle: AppHandle, id: i64, lang: String) -> Res<()> {
    let app = handle.state::<App>();
    let to = parse_lang(&lang)?;
    let lang = db::lang_key(&lang);
    let running = {
        let conn = app.db.lock().unwrap();
        let mut running = None;
        for j in db::jobs(&conn, Some(id))? {
            if db::lang_key(&j.target_lang) != lang {
                continue;
            }
            match j.status.as_str() {
                "queued" => db::set_status(&conn, j.id, "cancelled", None)?,
                "running" => running = Some(j.id),
                _ => {}
            }
        }
        running
    };
    if let Some(job) = running
        && app.runner.cancel_running(job)
    {
        for _ in 0..200 {
            std::thread::sleep(std::time::Duration::from_millis(150));
            if db::job(&app.db.lock().unwrap(), job)?.status != "running" {
                break;
            }
        }
    }
    celsus_store::assistant::remove_translation(&app.db, &app.library, id, &to)?;
    let _ = handle.emit("jobs-changed", ());
    let _ = handle.emit("library-changed", ());
    Ok(())
}

/// The translations the cache holds for `texts` in `lang`, where it holds one: the titles of a book's outline
/// are the headings of its pages, and those were translated with the pages.
#[tauri::command]
fn cached_translations(
    app: State<App>,
    lang: String,
    texts: Vec<String>,
) -> Res<Vec<Option<String>>> {
    use celsus_core::pipeline::Cache;
    let to = parse_lang(&lang)?;
    let conn = app.db.lock().unwrap();
    let cache = db::DbCache(&conn);
    Ok(texts
        .iter()
        .take(5000)
        .map(|text| {
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            cache
                .get(&celsus_core::pipeline::cache_key(&to, &text))
                .map(|t| celsus_core::inline::strip_marks(&t))
        })
        .collect())
}

/// Take a job that has ended off the list, or with no id every job that has ended.
#[tauri::command]
fn job_remove(handle: AppHandle, app: State<App>, id: Option<i64>) -> Res<()> {
    let conn = app.db.lock().unwrap();
    match id {
        Some(id) => {
            db::hide_job(&conn, id)?;
        }
        None => {
            db::hide_finished(&conn)?;
        }
    }
    let _ = handle.emit("jobs-changed", ());
    Ok(())
}

#[tauri::command]
fn job_retry(handle: AppHandle, app: State<App>, id: i64) -> Res<()> {
    {
        let conn = app.db.lock().unwrap();
        db::set_status(&conn, id, "queued", None)?;
        let _ = handle.emit("job-updated", db::job(&conn, id)?);
    }
    app.runner.wake();
    Ok(())
}

// ---------- providers ----------

#[tauri::command]
fn providers_list(app: State<App>) -> Res<Vec<db::Provider>> {
    let mut list = db::providers(&app.db.lock().unwrap())?;
    for p in &mut list {
        p.has_key = secrets::get_key(p.id).is_some();
    }
    Ok(list)
}

/// Save a provider. `key`: `None` keeps the stored key, an empty string removes it.
#[tauri::command]
fn provider_save(app: State<App>, provider: db::Provider, key: Option<String>) -> Res<i64> {
    if !web_address(&provider.url) {
        return Err("bad_url".into());
    }
    let conn = app.db.lock().unwrap();
    let id = db::save_provider(&conn, &provider)?;
    if let Some(k) = key
        && let Err(e) = secrets::set_key(id, k.trim())
    {
        // A new connection without its key is no connection: it goes again, so that saving once more does not
        // make a second one.
        if provider.id == 0 {
            let _ = db::delete_provider(&conn, id);
        }
        eprintln!("the key store refused the key: {e}");
        return Err("key_store".into());
    }
    Ok(id)
}

#[tauri::command]
fn provider_delete(app: State<App>, id: i64) -> Res<()> {
    db::delete_provider(&app.db.lock().unwrap(), id)?;
    secrets::delete_key(id);
    Ok(())
}

#[tauri::command]
fn provider_default(app: State<App>, id: i64) -> Res<()> {
    db::set_default_provider(&app.db.lock().unwrap(), id)
}

#[derive(Serialize)]
struct TestResult {
    ok: bool,
    millis: u128,
    sample: String,
    error: Option<String>,
    /// The connection asked to wait this many seconds before the next request.
    wait: Option<u64>,
}

/// Ask the provider to translate one short sentence.
#[tauri::command]
async fn provider_test(
    url: String,
    model: String,
    key: Option<String>,
    id: Option<i64>,
) -> TestResult {
    let key = key
        .filter(|k| !k.is_empty())
        .or_else(|| id.and_then(secrets::get_key));
    translate_test(OpenAiCompatible::new(url, key, model))
}

fn translate_test(client: OpenAiCompatible) -> TestResult {
    let request = TranslationRequest {
        source_language: "en".parse().ok(),
        target_language: "tr".parse().unwrap(),
        book: BookContext::default(),
        previous_text: String::new(),
        next_text: String::new(),
        blocks: vec![(
            celsus_core::BlockId("b1".into()),
            "A library is a garden of books.".into(),
        )],
        feedback: Vec::new(),
        limits: Default::default(),
    };
    let start = std::time::Instant::now();
    match client.translate(&request) {
        Ok((t, _)) => TestResult {
            ok: true,
            millis: start.elapsed().as_millis(),
            sample: t.join(" "),
            error: None,
            wait: None,
        },
        Err(e) => TestResult {
            ok: false,
            millis: start.elapsed().as_millis(),
            sample: String::new(),
            wait: match &e {
                celsus_core::translate::TranslateError::RateLimited { retry_after_secs } => {
                    Some(*retry_after_secs)
                }
                _ => None,
            },
            error: Some(e.to_string()),
        },
    }
}

/// Whether `url` can be the address of a model service: http or https, with a host after it.
fn web_address(url: &str) -> bool {
    ["https://", "http://"].iter().any(|scheme| {
        url.trim()
            .strip_prefix(scheme)
            .is_some_and(|rest| !rest.trim_matches('/').is_empty())
    })
}

/// Try a connection before it is relied on: its address, whether it answers, and whether it takes the key.
/// Gives the number of models it lists.
#[tauri::command]
async fn provider_check(url: String, key: Option<String>, id: Option<i64>) -> Res<usize> {
    if !web_address(&url) {
        return Err("bad_url".into());
    }
    let key = key
        .filter(|k| !k.is_empty())
        .or_else(|| id.and_then(secrets::get_key));
    let client = OpenAiCompatible::new(url, key, String::new());
    // Some services list their models to anyone, so the list alone says nothing about the key.
    let refused = |e: &celsus_core::translate::TranslateError| matches!(e, celsus_core::translate::TranslateError::Fatal(why) if why.starts_with("HTTP 401") || why.starts_with("HTTP 403"));
    let models = match client.list_models() {
        Ok(models) => models.len(),
        Err(e) if refused(&e) => return Err("bad_key".into()),
        Err(e) if celsus_core::provider::is_out_of_credit(&e) => return Err("out_of_credit".into()),
        Err(e) => return Err(e.to_string()),
    };
    match client.check_key() {
        Ok(()) => Ok(models),
        Err(e) if refused(&e) => Err("bad_key".into()),
        // A key that works on an account with nothing left on it is said to be so.
        Err(e) if celsus_core::provider::is_out_of_credit(&e) => Err("out_of_credit".into()),
        // Anything else is about that one request, not about the key.
        Err(_) => Ok(models),
    }
}

#[tauri::command]
async fn provider_models(url: String, key: Option<String>, id: Option<i64>) -> Res<Vec<String>> {
    let key = key
        .filter(|k| !k.is_empty())
        .or_else(|| id.and_then(secrets::get_key));
    OpenAiCompatible::new(url, key, String::new())
        .list_models()
        .map_err(|e| e.to_string())
}

#[derive(Serialize)]
struct TaskModel {
    task: String,
    provider_id: Option<i64>,
    model: String,
    /// Chosen explicitly (rather than the fallback).
    chosen: bool,
}

/// Which connection and model does each job: translating, recognising books, redrawing pictures.
#[tauri::command]
fn task_models(app: State<App>) -> Res<Vec<TaskModel>> {
    let conn = app.db.lock().unwrap();
    db::TASKS
        .iter()
        .map(|&task| {
            let chosen =
                db::setting(&conn, &format!("model.{task}"))?.is_some_and(|v| !v.is_empty());
            let m = db::model_for(&conn, task)?;
            Ok(TaskModel {
                task: task.into(),
                provider_id: m.as_ref().map(|(p, _)| p.id),
                model: m.map(|(_, m)| m).unwrap_or_default(),
                chosen,
            })
        })
        .collect()
}

#[tauri::command]
fn task_model_set(
    handle: AppHandle,
    app: State<App>,
    task: String,
    provider_id: Option<i64>,
    model: String,
    ui_lang: Option<String>,
) -> Res<()> {
    if !db::TASKS.contains(&task.as_str()) {
        return Err(format!("unknown task {task}"));
    }
    let value = match provider_id {
        Some(id) if !model.trim().is_empty() => format!("{id}:{}", model.trim()),
        _ => String::new(),
    };
    let unknown = {
        let conn = app.db.lock().unwrap();
        let before = db::setting(&conn, &format!("model.{task}"))?.unwrap_or_default();
        db::set_setting(&conn, &format!("model.{task}"), &value)?;
        // Books added before there was a model to recognise them with are recognised now.
        if task == "metadata" && before.is_empty() && !value.is_empty() {
            db::books(&conn)?
                .into_iter()
                .filter(|b| b.author.is_empty() && b.subject.is_empty() && b.source_lang.is_empty())
                .map(|b| b.id)
                .collect()
        } else {
            Vec::new()
        }
    };
    // Jobs waiting for a model go on.
    app.runner.wake();
    if !unknown.is_empty() {
        let lang = ui_lang.unwrap_or_else(|| "en".into());
        std::thread::spawn(move || {
            for id in unknown {
                if let Err(e) = recognise_and_fill(&handle, id, &lang) {
                    eprintln!("could not recognise book {id}: {e}");
                }
            }
        });
    }
    Ok(())
}

/// Check a model: a one sentence translation for text models, a model list lookup for picture models (drawing a
/// test picture would cost money). `quick` is for trying many models in a row: one that is not there to answer
/// at once is not worth waiting for.
#[tauri::command]
async fn model_test(
    provider_id: i64,
    url: String,
    model: String,
    picture: bool,
    quick: Option<bool>,
) -> TestResult {
    let start = std::time::Instant::now();
    let key = match secrets::read_key(provider_id) {
        Ok(key) => key,
        Err(e) => {
            return TestResult {
                ok: false,
                millis: 0,
                sample: String::new(),
                error: Some(format!(
                    "The key of this connection could not be read from the system's key store ({e}). \
                     Allow Celsus to read it when the system asks, or enter the key again."
                )),
                wait: None,
            };
        }
    };
    let client =
        OpenAiCompatible::new(url, key, model.clone()).answers_within(if quick == Some(true) {
            30
        } else {
            celsus_core::provider::ANSWER_WAIT
        });
    if !picture {
        // Many models are tried at once, each waiting for its answer: that is no work for the threads that
        // run the app's other requests.
        return tauri::async_runtime::spawn_blocking(move || translate_test(client))
            .await
            .unwrap_or_else(|e| TestResult {
                ok: false,
                millis: start.elapsed().as_millis(),
                sample: String::new(),
                error: Some(e.to_string()),
                wait: None,
            });
    }
    let (ok, error) = match client.list_models() {
        Ok(list) if list.iter().any(|m| m == &model) => (true, None),
        Ok(_) => (
            false,
            Some(format!("{model} is not offered by this connection")),
        ),
        Err(e) => (false, Some(e.to_string())),
    };
    TestResult {
        ok,
        millis: start.elapsed().as_millis(),
        sample: if ok { model } else { String::new() },
        error,
        wait: None,
    }
}

// ---------- settings, profile, storage ----------

#[tauri::command]
fn settings_get(app: State<App>) -> Res<BTreeMap<String, String>> {
    let mut s = db::all_settings(&app.db.lock().unwrap())?;
    s.entry("fonts_dir".into())
        .or_insert_with(default_fonts_dir);
    s.entry("batch_chars".into())
        .or_insert_with(|| "5000".into());
    s.entry("answer_wait".into())
        .or_insert_with(|| celsus_core::provider::ANSWER_WAIT.to_string());
    s.entry("update_check".into()).or_insert_with(|| "1".into());
    s.entry("close_to_tray".into())
        .or_insert_with(|| "1".into());
    Ok(s)
}

#[tauri::command]
fn settings_set(app: State<App>, values: BTreeMap<String, String>) -> Res<()> {
    let conn = app.db.lock().unwrap();
    for (k, v) in values {
        db::set_setting(&conn, &k, &v)?;
    }
    Ok(())
}

#[tauri::command]
fn usage_stats(app: State<App>) -> Res<db::Usage> {
    db::usage(&app.db.lock().unwrap())
}

#[derive(Serialize)]
struct StorageInfo {
    library: String,
    database: String,
    data: String,
    library_bytes: u64,
    database_bytes: u64,
    models_bytes: u64,
    cached_translations: i64,
    cached_chars: i64,
}

fn dir_size(p: &Path) -> u64 {
    std::fs::read_dir(p)
        .map(|rd| {
            rd.flatten()
                .map(|e| match e.metadata() {
                    Ok(m) if m.is_dir() => dir_size(&e.path()),
                    Ok(m) => m.len(),
                    Err(_) => 0,
                })
                .sum()
        })
        .unwrap_or(0)
}

#[tauri::command]
async fn storage_info(handle: AppHandle) -> Res<StorageInfo> {
    let app = handle.state::<App>();
    let (n, chars) = db::cache_size(&app.db.lock().unwrap())?;
    let file = |p: &Path| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    Ok(StorageInfo {
        library: app.library.display().to_string(),
        database: app.db_path.display().to_string(),
        data: celsus_store::data_dir().display().to_string(),
        library_bytes: dir_size(&app.library),
        database_bytes: file(&app.db_path)
            + file(&app.db_path.with_extension("db-wal"))
            + file(&app.db_path.with_extension("db-shm")),
        models_bytes: dir_size(&celsus_store::data_dir().join("models")),
        cached_translations: n,
        cached_chars: chars,
    })
}

/// Clear the kept translations that no translated page uses. What the books in the library are written from
/// stays: without it, the next time a book is written its pages would go back to the original.
#[tauri::command]
async fn cache_clear(handle: AppHandle) -> Res<usize> {
    let app = handle.state::<App>();
    let translated = db::all_translated_pages(&app.db.lock().unwrap())?;
    // Reading the books takes a while; the database is free in the meantime.
    let keep = celsus_store::assistant::keys_in_use(&app.library, &translated);
    db::clear_cache_except(&app.db.lock().unwrap(), &keep)
}

/// Make a backup of the library in a folder the user picks. Says where it went, or nothing if no folder was
/// picked.
#[tauri::command]
async fn backup_make(handle: AppHandle) -> Res<Option<String>> {
    let Some(parent) = handle
        .dialog()
        .file()
        .blocking_pick_folder()
        .and_then(|f| f.into_path().ok())
    else {
        return Ok(None);
    };
    let app = handle.state::<App>();
    let dir = celsus_store::back_up(&app.db.lock().unwrap(), &parent)?;
    Ok(Some(dir.display().to_string()))
}

/// Put a backup the user picks in place of the library. It is done when Celsus starts again, which it does at
/// once; what was there is kept beside it.
#[tauri::command]
async fn backup_restore(handle: AppHandle) -> Res<bool> {
    let Some(dir) = handle
        .dialog()
        .file()
        .blocking_pick_folder()
        .and_then(|f| f.into_path().ok())
    else {
        return Ok(false);
    };
    if !celsus_store::is_backup(&dir) {
        return Err("not_backup".into());
    }
    let app = handle.state::<App>();
    if app.runner.busy() {
        return Err("busy_restore".into());
    }
    std::fs::write(celsus_store::restore_marker(), dir.display().to_string())
        .map_err(|e| e.to_string())?;
    handle.restart();
}

// ---------- MCP connection ----------

/// The MCP server other apps start: the program beside this one.
fn mcp_command() -> PathBuf {
    let name = if cfg!(windows) {
        "celsus-mcp.exe"
    } else {
        "celsus-mcp"
    };
    let beside = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join(name)))
        .unwrap_or_else(|| PathBuf::from(name));
    // An AppImage is mounted somewhere else every time it runs, so other apps are given a copy that stays put.
    if cfg!(target_os = "linux") && std::env::var_os("APPIMAGE").is_some() {
        static KEPT: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
        let kept = KEPT.get_or_init(|| {
            let to = celsus_store::data_dir().join("bin").join(name);
            keep_copy(&beside, &to).ok().map(|()| to)
        });
        if let Some(kept) = kept {
            return kept.clone();
        }
    }
    beside
}

/// Make `to` a copy of the program `from`, leaving it alone when it already is one. The copy is written beside
/// `to` and moved into place, so an app running the old one is not disturbed.
fn keep_copy(from: &Path, to: &Path) -> std::io::Result<()> {
    let new = std::fs::read(from)?;
    if std::fs::read(to).is_ok_and(|old| old == new) {
        return Ok(());
    }
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut part = to.as_os_str().to_owned();
    part.push(".new");
    let part = PathBuf::from(part);
    // Copying keeps the permission to run it.
    std::fs::copy(from, &part)?;
    std::fs::rename(&part, to).inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })
}

#[derive(Serialize)]
struct McpInfo {
    command: String,
    command_exists: bool,
    /// Apps that can use the server, and whether Celsus is set up in each.
    clients: Vec<mcp_clients::ClientInfo>,
    /// The entry most apps take, for any app not listed.
    generic_snippet: String,
    claude_code_command: String,
}

#[tauri::command]
fn mcp_info() -> McpInfo {
    let command = mcp_command().display().to_string();
    let generic = serde_json::json!({ "mcpServers": { mcp_clients::NAME: { "command": command, "args": [] } } });
    McpInfo {
        command_exists: mcp_command().exists(),
        clients: mcp_clients::list(&command),
        generic_snippet: serde_json::to_string_pretty(&generic).unwrap_or_default(),
        claude_code_command: format!("claude mcp add celsus -- \"{command}\""),
        command,
    }
}

/// Add Celsus to an app's MCP servers, keeping everything else in its settings.
#[tauri::command]
fn mcp_client_add(id: String) -> Res<String> {
    mcp_clients::add(&id, &mcp_command().display().to_string())
}

#[tauri::command]
fn mcp_client_remove(id: String) -> Res<()> {
    mcp_clients::remove(&id)
}

/// Open a web page (a provider's key page, a download page) in the default browser. Only https links.
/// How many of the fonts Celsus writes translations with are in `dir`, for `lang` (the interface's target
/// language): none means translations into it cannot be written from that folder.
#[tauri::command]
fn fonts_check(dir: String, lang: String) -> Res<usize> {
    let to = parse_lang(&lang)?;
    Ok(
        celsus_core::fonts::FontSet::for_language(Path::new(&dir), &to)
            .faces()
            .len(),
    )
}

/// Pick a folder; nothing when none was picked.
#[tauri::command]
async fn pick_folder(handle: AppHandle) -> Option<String> {
    handle
        .dialog()
        .file()
        .blocking_pick_folder()
        .and_then(|f| f.into_path().ok())
        .map(|p| p.display().to_string())
}

/// Open a file with the program the system uses for it, such as a translated PDF in the user's PDF reader.
#[tauri::command]
fn open_path(path: String) -> Res<()> {
    let path = Path::new(&path);
    if !path.exists() {
        return Err(format!("{} is not there any more", path.display()));
    }
    #[cfg(windows)]
    let mut cmd = {
        let mut c = std::process::Command::new("explorer");
        c.arg(path);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg(path);
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(path);
        c
    };
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Show a file in its folder, marked, or a folder itself.
#[tauri::command]
fn show_in_folder(path: String) -> Res<()> {
    let path = Path::new(&path);
    if !path.exists() {
        return Err(format!("{} is not there any more", path.display()));
    }
    #[cfg(windows)]
    let result = if path.is_dir() {
        std::process::Command::new("explorer").arg(path).spawn()
    } else {
        std::process::Command::new("explorer")
            .arg(format!("/select,{}", path.display()))
            .spawn()
    };
    #[cfg(target_os = "macos")]
    let result = if path.is_dir() {
        std::process::Command::new("open").arg(path).spawn()
    } else {
        std::process::Command::new("open")
            .arg("-R")
            .arg(path)
            .spawn()
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let result = std::process::Command::new("xdg-open")
        .arg(if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        })
        .spawn();
    result.map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command]
fn open_url(url: String) -> Res<()> {
    // Web addresses only, given to the browser: links in books are often plain http. Nothing else (a file, a
    // program) is opened this way.
    let web = url.starts_with("https://") || url.starts_with("http://");
    if !web || url.chars().any(|c| c.is_whitespace() || c == '"') {
        return Err("Only web links can be opened.".into());
    }
    #[cfg(windows)]
    let child = std::process::Command::new("explorer").arg(&url).spawn();
    #[cfg(target_os = "macos")]
    let child = std::process::Command::new("open").arg(&url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let child = std::process::Command::new("xdg-open").arg(&url).spawn();
    child.map(|_| ()).map_err(|e| e.to_string())
}

/// The languages books can be translated into, with their names and writing direction.
#[tauri::command]
fn languages() -> &'static [celsus_core::languages::LanguageInfo] {
    celsus_core::languages::LANGUAGES
}

#[tauri::command]
fn app_version() -> String {
    env!("CARGO_PKG_VERSION").into()
}

/// A newer release, and whether this copy of the app can put it in place by itself.
#[derive(Serialize)]
struct Update {
    #[serde(flatten)]
    release: celsus_core::release::Release,
    installs_itself: bool,
    /// What it brings, in short.
    headlines: Vec<String>,
}

/// The changelog, as this version was built with it.
const CHANGELOG: &str = include_str!("../../../CHANGELOG.md");

/// What this version brought, in short: shown once after an update.
#[tauri::command]
fn release_notes() -> Vec<String> {
    celsus_core::release::section(CHANGELOG, env!("CARGO_PKG_VERSION"))
        .map(celsus_core::release::headlines)
        .unwrap_or_default()
}

/// The Windows and macOS apps and the AppImage can replace themselves. A package installed through the system's
/// package manager (.deb, .rpm) is the system's to update.
fn installs_itself() -> bool {
    cfg!(any(windows, target_os = "macos")) || std::env::var_os("APPIMAGE").is_some()
}

/// The newest release of Celsus on GitHub, if it is newer than this one.
#[tauri::command]
async fn update_check() -> Res<Option<Update>> {
    let release = celsus_core::release::latest("byte-me-pls/celsus", env!("CARGO_PKG_VERSION"))?;
    Ok(release.map(|release| Update {
        headlines: celsus_core::release::headlines(&release.notes),
        release,
        installs_itself: installs_itself(),
    }))
}

/// Download the newest release, check that it is signed with the project's key, put it in place and start the
/// app again. A job that is running is taken up again after the restart.
#[tauri::command]
async fn update_install(handle: AppHandle) -> Res<()> {
    use tauri_plugin_updater::UpdaterExt;
    let update = handle
        .updater()
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("no_update")?;
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|e| e.to_string())?;
    handle.restart()
}

fn main() {
    tauri::Builder::default()
        // One Celsus at a time: starting it again brings the open window forward instead of opening a second
        // app on the same library, with a second queue that would run the same jobs.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            // The same folder the MCP server uses, so both see one library.
            // A backup asked for at the last start is put in place before anything is opened.
            if let Err(e) = celsus_store::restore_if_asked() {
                eprintln!("could not restore the backup: {e}");
            }
            let library = celsus_store::library_dir();
            let db_path = celsus_store::database_path();
            let conn = celsus_store::open().map_err(std::io::Error::other)?;
            if let Err(e) = seed_provider(&conn) {
                eprintln!("could not set up the first provider: {e}");
            }
            let runner = jobs::start(app.handle().clone(), db_path.clone(), library.clone());
            // A system without a place for tray icons closes the app with its window, as before.
            match make_tray(app.handle()) {
                Ok(tray) => {
                    app.manage(tray);
                }
                Err(e) => eprintln!("no tray icon: {e}"),
            }
            app.manage(App {
                db: Mutex::new(conn),
                library,
                db_path,
                runner,
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            library_list,
            book_get,
            pick_pdfs,
            books_add,
            pdfs_in,
            fonts_check,
            pick_folder,
            open_path,
            show_in_folder,
            book_update,
            translation_remove,
            book_delete,
            book_files,
            cover_save,
            book_pages,
            book_estimate,
            book_scans,
            ocr_models,
            ocr_download,
            ocr_download_cancel,
            book_recognise,
            page_images,
            image_original,
            image_redraw,
            image_restore,
            task_models,
            task_model_set,
            model_test,
            save_output,
            read_file,
            job_create,
            jobs_list,
            job_cancel,
            job_retry,
            job_remove,
            cached_translations,
            providers_list,
            provider_save,
            provider_delete,
            provider_default,
            provider_test,
            provider_models,
            provider_check,
            settings_get,
            settings_set,
            usage_stats,
            storage_info,
            cache_clear,
            backup_make,
            backup_restore,
            mcp_info,
            mcp_client_add,
            mcp_client_remove,
            app_version,
            update_check,
            update_install,
            languages,
            open_url,
            tray_texts,
            tray_status,
            app_quit,
            app_hide,
            release_notes
        ])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event
                && window.label() == "main"
            {
                let app = window.app_handle();
                if closes_to_tray(app) {
                    api.prevent_close();
                    // The first time, the window says where Celsus goes, and lets the person quit instead.
                    let told = app.try_state::<App>().is_some_and(|a| {
                        db::setting(&a.db.lock().unwrap(), "tray_told")
                            .ok()
                            .flatten()
                            .is_some()
                    });
                    if told {
                        hide_window(app);
                    } else {
                        let _ = app.emit("tray-first", ());
                    }
                } else if app.try_state::<App>().is_some_and(|a| a.runner.busy()) {
                    // Closing quits, and a translation is running: it is stopped only if the person says so.
                    api.prevent_close();
                    let _ = app.emit("quit-asked", ());
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building Celsus")
        .run(|app, event| {
            // On a Mac, a click on the icon in the Dock brings the window back.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = event {
                show_window(app);
            }
            let _ = (app, event);
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kept_server_follows_the_one_beside_the_app() {
        let dir = std::env::temp_dir().join(format!("celsus-kept-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (from, to) = (dir.join("celsus-mcp"), dir.join("bin").join("celsus-mcp"));
        std::fs::write(&from, b"first build").unwrap();
        keep_copy(&from, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"first build");
        // Unchanged: the copy is not written again.
        let written = std::fs::metadata(&to).unwrap().modified().unwrap();
        keep_copy(&from, &to).unwrap();
        assert_eq!(std::fs::metadata(&to).unwrap().modified().unwrap(), written);
        // A newer app brings a newer server.
        std::fs::write(&from, b"second build").unwrap();
        keep_copy(&from, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"second build");
        assert!(!dir.join("bin").join("celsus-mcp.new").exists());
        // Nothing to copy: an error, and the copy that is there stays.
        std::fs::remove_file(&from).unwrap();
        assert!(keep_copy(&from, &to).is_err());
        assert_eq!(std::fs::read(&to).unwrap(), b"second build");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
