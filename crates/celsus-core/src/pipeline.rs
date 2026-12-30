//! Translating a PDF end to end: find the blocks, ask the model in batches, check the answers, write the pages.
//!
//! Only block text and a little context go to the model. Translations are cached by source text, so translating
//! the same text again (a second run, a repeated header) costs nothing.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::extract::extract_page;
use crate::fonts::FontSet;
use crate::render::{BookWriter, Issue};
use crate::translate::{
    BookContext, TranslateError, TranslationRequest, Translator, Usage, check, describe,
    strip_source_glosses,
};
use crate::{BlockId, Language};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Options {
    pub from: Option<Language>,
    pub to: Language,
    pub book: BookContext,
    /// Pages to translate, 1-based. Empty means the whole document.
    pub pages: Vec<usize>,
    /// Characters of source text per request.
    pub batch_chars: usize,
    /// Seconds to wait before asking again after the provider failed; the wait grows with every try.
    #[serde(default = "default_retry_secs")]
    pub retry_secs: u64,
    /// Pictures redrawn in the target language (image XObject, JPEG), put in place of the originals.
    #[serde(skip)]
    pub images: Vec<(celsus_pdf::ObjRef, Vec<u8>)>,
    /// Pages among `pages` that were translated before and are only written again. They are written from the
    /// translations that were kept and nothing is asked for them: their text was paid for once. A page whose
    /// translations are no longer all there stays as it was in the original and is reported with what is
    /// missing, so that whoever keeps count can stop calling it translated.
    #[serde(default)]
    pub settled: Vec<usize>,
    /// Hand out the file as it stands this often while pages are being translated, in seconds, so that a long
    /// translation can be read as it grows. Zero: only at the end.
    #[serde(default)]
    pub written_every: u64,
}

fn default_retry_secs() -> u64 {
    5
}

/// The least and the most text one request may carry, in characters. A setting outside this is a slip of the
/// hand: one character a request, or a whole chapter in one.
pub const BATCH_CHARS: std::ops::RangeInclusive<usize> = 500..=20_000;

impl Options {
    pub fn new(to: Language) -> Self {
        Options {
            from: None,
            to,
            book: BookContext::default(),
            pages: Vec::new(),
            batch_chars: 5000,
            retry_secs: default_retry_secs(),
            images: Vec::new(),
            settled: Vec::new(),
            written_every: 0,
        }
    }
}

/// What is happening, for a progress display.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Progress {
    Started {
        pages: usize,
    },
    PageStarted {
        page: usize,
        blocks: usize,
    },
    PageDone {
        page: usize,
        translated: usize,
        replaced: usize,
        kept: usize,
        /// Blocks that should have been translated and got no usable answer. A page with any is not finished.
        missing: usize,
    },
    Waiting {
        seconds: u64,
    },
    Note {
        message: String,
    },
    /// The file as it stands, with every page translated so far.
    Written {
        #[serde(skip)]
        bytes: Vec<u8>,
    },
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Outcome {
    pub pages: usize,
    pub replaced: usize,
    pub kept: usize,
    pub requests: usize,
    pub usage: Usage,
    pub issues: Vec<(u32, Issue)>,
    pub cancelled: bool,
    /// Why the run stopped early, if it did. The file still holds every page that was finished before that.
    pub failed: Option<String>,
    /// It stopped because the model stayed silent.
    pub no_answer: bool,
    /// It stopped because the account has no credit left. [`Outcome::failed`] is then exactly
    /// [`crate::provider::OUT_OF_CREDIT`], a code the interface puts in words of its own.
    pub out_of_credit: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum PipelineError {
    #[error(transparent)]
    Pdf(#[from] celsus_pdf::Error),
    #[error(transparent)]
    Translate(#[from] TranslateError),
    #[error("no usable fonts were found")]
    NoFonts,
}

struct Session<'a> {
    provider: &'a dyn Translator,
    options: &'a Options,
    cache: &'a mut dyn Cache,
    usage: Usage,
    requests: usize,
    progress: &'a mut dyn FnMut(Progress),
    cancel: &'a AtomicBool,
    /// Set once the run is stopped or has failed: from then on nothing is asked, and only pages whose text is
    /// all in the cache are written.
    offline: bool,
    /// The model has answered at least once in this run.
    answered: bool,
    /// Answers in a row that could not be read or did not line up with the blocks asked for.
    unusable: usize,
    /// The room of the page's blocks that cannot take more: see [`room`].
    limits: BTreeMap<BlockId, usize>,
}

/// A label, a cell or a line of a list whose own text has to be set smaller than this part of the original's
/// size is asked for again, shorter.
pub const SMALL: f32 = 0.85;
/// Running text is asked for again only when it comes out smaller than this: a paragraph a little smaller than
/// it was still reads, and loses more by being cut down than a label does.
pub const VERY_SMALL: f32 = 0.7;
/// The part of its size a shorter translation is asked to fit at.
const NEARLY: f32 = 0.93;

/// After this many unusable answers in a row the run stops: the model is not up to the job.
const UNUSABLE: usize = 8;

impl Session<'_> {
    /// Wait, giving up early when the job is stopped.
    fn wait(&self, seconds: u64) {
        let until = std::time::Instant::now() + Duration::from_secs(seconds);
        while std::time::Instant::now() < until && !self.cancel.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn key(&self, source: &str) -> String {
        cache_key(&self.options.to, source)
    }

    fn ask(
        &mut self,
        blocks: Vec<(BlockId, String)>,
        before: &str,
        after: &str,
        feedback: Vec<String>,
    ) -> Result<Vec<String>, TranslateError> {
        let blocks_asked: Vec<BlockId> = blocks.iter().map(|(id, _)| id.clone()).collect();
        let request = TranslationRequest {
            source_language: self.options.from.clone(),
            target_language: self.options.to.clone(),
            book: self.options.book.clone(),
            previous_text: before.to_owned(),
            next_text: after.to_owned(),
            // Rows of leader dots go to the model cut short; see `short_leaders`.
            blocks: blocks
                .into_iter()
                .map(|(id, text)| (id, crate::layout::short_leaders(&text)))
                .collect(),
            feedback,
            limits: self
                .limits
                .iter()
                .filter(|(id, _)| blocks_asked.contains(id))
                .map(|(id, max)| (id.clone(), *max))
                .collect(),
        };
        for attempt in 0..6u64 {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(TranslateError::Provider("cancelled".into()));
            }
            self.requests += 1;
            match self.provider.translate(&request) {
                Ok((texts, usage)) => {
                    self.usage.prompt_tokens += usage.prompt_tokens;
                    self.usage.completion_tokens += usage.completion_tokens;
                    self.answered = true;
                    return Ok(texts);
                }
                // A model that has answered before in this run and now stays silent gets one more try. One that
                // never answered is not waited for a second time.
                Err(TranslateError::NoAnswer { seconds }) if self.answered && attempt == 0 => {
                    (self.progress)(Progress::Note {
                        message: format!("no answer in {seconds} seconds, asking again"),
                    });
                }
                Err(TranslateError::RateLimited { retry_after_secs }) => {
                    (self.progress)(Progress::Waiting {
                        seconds: retry_after_secs,
                    });
                    self.wait(retry_after_secs);
                }
                Err(TranslateError::Provider(e)) if attempt < 2 => {
                    (self.progress)(Progress::Note {
                        message: format!("provider error, retrying: {e}"),
                    });
                    self.wait(self.options.retry_secs * (attempt + 1));
                }
                Err(e) => return Err(e),
            }
        }
        // Not to be tried again block by block: every one of them would wait as long and be refused as well.
        Err(TranslateError::Fatal(
            "the provider kept refusing requests: the rate limit is too low or the quota is used up".into(),
        ))
    }

    /// What to tell the model when its translation of a block is well past the room the block has.
    fn too_long(&self, id: &BlockId, text: &str) -> Option<String> {
        let max = *self.limits.get(id)?;
        let used = length_in(&crate::inline::without_tags(text), &self.options.to);
        (used * 4 > max * 5).then(|| {
            format!(
                "The translation has {used} characters, but there is room for only {max} where it stands: \
                 say the same in fewer characters."
            )
        })
    }

    /// Ask once more for the translations that came out too small on the page. `fits` says, for each of them,
    /// what size its text needs as a part of the original's ([`BookWriter::fit`]). Each is asked for again with
    /// the count of characters that would let it stand near its full size; an answer is taken where it is
    /// sound and shorter. One request, and no error from it stops the page: what cannot be had shorter is set
    /// as it is.
    fn shorten(
        &mut self,
        fits: &[(BlockId, f32)],
        blocks: &[(BlockId, String)],
        translations: &mut BTreeMap<BlockId, String>,
        before: &str,
        after: &str,
    ) {
        let mut again: Vec<(BlockId, String, usize)> = Vec::new();
        for (id, part) in fits {
            let (Some(text), Some((_, source))) =
                (translations.get(id), blocks.iter().find(|(b, _)| b == id))
            else {
                continue;
            };
            let used = length_in(&crate::inline::without_tags(text), &self.options.to);
            // What would fit at nearly the full size; a text that found no room at all is asked at half.
            let part = if *part > 0.0 { *part / NEARLY } else { 0.5 };
            let most = (used as f32 * part.clamp(0.5, 0.95)) as usize;
            if used < 4 || most < 2 {
                continue;
            }
            self.limits.insert(id.clone(), most);
            again.push((id.clone(), source.clone(), used));
        }
        for batch in again.chunks(40) {
            let asked: Vec<(BlockId, String)> = batch
                .iter()
                .map(|(id, source, _)| (id.clone(), source.clone()))
                .collect();
            let feedback = vec![
                "Set on the page, the translations of these blocks came out much smaller than the text \
                 around them, because they are longer than the room where they stand. Say the same in at \
                 most max_chars characters: a shorter word, or an abbreviation a reader still understands, \
                 reads better than type too small to read."
                    .to_owned(),
            ];
            let Ok(texts) = self.ask(asked, before, after, feedback) else {
                return;
            };
            for ((id, source, used), text) in batch.iter().zip(texts) {
                let text = strip_source_glosses(source, &text);
                let now = length_in(&crate::inline::without_tags(&text), &self.options.to);
                if now < *used && check(&crate::layout::short_leaders(source), &text).is_empty() {
                    let key = self.key(source);
                    self.cache.put(&key, &text);
                    translations.insert(id.clone(), text);
                }
            }
        }
    }

    /// Take note of an answer that could not be used. Too many in a row end the run.
    fn unusable(&mut self, e: &TranslateError) -> Result<(), TranslateError> {
        if matches!(
            e,
            TranslateError::BadAnswer(_) | TranslateError::BoundaryMismatch { .. }
        ) {
            self.unusable += 1;
            if self.unusable >= UNUSABLE {
                return Err(TranslateError::Unusable {
                    times: self.unusable,
                });
            }
        }
        Ok(())
    }

    /// Translate blocks in batches; a batch that does not line up, or a translation that fails the local checks,
    /// is asked again one block at a time with what was wrong. A provider that cannot be reached is an error:
    /// carrying on would leave text untranslated without anyone noticing.
    fn translate(
        &mut self,
        blocks: &[(BlockId, String)],
        before: &str,
        after: &str,
    ) -> Result<BTreeMap<BlockId, String>, TranslateError> {
        let mut out = BTreeMap::new();
        let mut pending: Vec<(BlockId, String)> = Vec::new();
        for (id, source) in blocks {
            match self.cache.get(&self.key(source)) {
                Some(t) => {
                    out.insert(id.clone(), t.clone());
                }
                None => pending.push((id.clone(), source.clone())),
            }
        }
        if self.offline {
            return Ok(out);
        }
        let mut batches: Vec<Vec<(BlockId, String)>> = vec![Vec::new()];
        let mut size = 0;
        for block in pending {
            if size + block.1.len() > self.options.batch_chars
                && !batches.last().unwrap().is_empty()
            {
                batches.push(Vec::new());
                size = 0;
            }
            size += block.1.len();
            batches.last_mut().unwrap().push(block);
        }
        for batch in batches.into_iter().filter(|b| !b.is_empty()) {
            let mut retry_alone = Vec::new();
            match self.ask(batch.clone(), before, after, Vec::new()) {
                Ok(texts) => {
                    self.unusable = 0;
                    for ((id, source), text) in batch.into_iter().zip(texts) {
                        let text = strip_source_glosses(&source, &text);
                        if check(&crate::layout::short_leaders(&source), &text).is_empty()
                            && self.too_long(&id, &text).is_none()
                        {
                            let key = self.key(&source);
                            self.cache.put(&key, &text);
                            out.insert(id, text);
                        } else {
                            retry_alone.push((id, source, Some(text)));
                        }
                    }
                }
                Err(
                    e @ (TranslateError::Fatal(_)
                    | TranslateError::NoAnswer { .. }
                    | TranslateError::Unusable { .. }),
                ) => {
                    return Err(e);
                }
                Err(_) if self.cancel.load(Ordering::Relaxed) => return Ok(out),
                Err(e) => {
                    self.unusable(&e)?;
                    retry_alone.extend(batch.into_iter().map(|(id, s)| (id, s, None)));
                }
            }
            for (id, source, first) in retry_alone {
                let feedback: Vec<String> = first
                    .as_deref()
                    .map(|f| {
                        check(&crate::layout::short_leaders(&source), f)
                            .iter()
                            .map(describe)
                            .chain(self.too_long(&id, f))
                            .collect()
                    })
                    .unwrap_or_default();
                let second =
                    match self.ask(vec![(id.clone(), source.clone())], before, after, feedback) {
                        Err(_) if self.cancel.load(Ordering::Relaxed) => return Ok(out),
                        Err(
                            e @ (TranslateError::Fatal(_)
                            | TranslateError::Provider(_)
                            | TranslateError::NoAnswer { .. }),
                        ) => {
                            return Err(e);
                        }
                        Err(e) => {
                            self.unusable(&e)?;
                            None
                        }
                        Ok(texts) => {
                            self.unusable = 0;
                            texts.into_iter().next()
                        }
                    }
                    .map(|t| strip_source_glosses(&source, &t));
                // The translation is held against the text as the model was given it.
                let asked = crate::layout::short_leaders(&source);
                // A sound answer that is too long is still sound: of two, the shorter is kept.
                let faults = |t: &str| {
                    (
                        check(&asked, t).len(),
                        self.too_long(&id, t).is_some(),
                        t.chars().count(),
                    )
                };
                let chosen = match (first, second) {
                    (_, Some(t)) if faults(&t).0 == 0 && !faults(&t).1 => Some(t),
                    (Some(f), Some(t)) => Some(if faults(&f) <= faults(&t) { f } else { t }),
                    (f, t) => t.or(f),
                };
                if let Some(t) = chosen {
                    let key = self.key(&source);
                    self.cache.put(&key, &t);
                    out.insert(id, t);
                }
            }
        }
        Ok(out)
    }
}

/// The most characters a translation of `block` into `to` should have, for text that cannot take more room than
/// its original: a line on its own (a cell, a label, a button) or lines kept apart (a list, a column of a table).
/// Running text flows into more lines, and has no limit. A translation as long as the original fits where it
/// stood; a little more is let in, for what the face and the size can still give.
///
/// Writings differ in how wide their characters are: four Chinese characters take the room of eight Latin
/// letters. So the room is also counted by its width, in characters of the writing it is translated into: a
/// Chinese label leaves more Latin letters than it has characters, and a Latin one fewer Chinese characters.
pub fn room(block: &crate::layout::TextBlock, to: &Language) -> Option<usize> {
    if block.protected || (block.lines.len() >= 2 && !block.keeps_lines()) {
        return None;
    }
    let chars = block.plain().chars().filter(|c| !c.is_whitespace()).count();
    let all = block.plain().chars().count();
    let ems =
        block.lines.iter().map(|l| l.rect.width()).sum::<f32>() / block.style.font_size.max(1.0);
    // Too short to be held to a count: a word or two changes length as it must.
    if (chars < 8 && ems < 4.0) || all > 160 {
        return None;
    }
    let each = crate::languages::info(to).map_or(0.5, |i| character_width(i.script));
    let breaks = block.lines.len().saturating_sub(1);
    let wide = (ems / each) as usize + breaks;
    let most = if each >= 0.9 {
        all.min(wide)
    } else {
        all.max(wide)
    };
    Some(most + most.div_ceil(6) + 2)
}

/// How long `text` is, in characters of the writing of `to`. In a writing of wide characters a name or a figure
/// left in Latin letters takes half the room of as many characters of that writing.
pub fn length_in(text: &str, to: &Language) -> usize {
    let each = crate::languages::info(to).map_or(0.5, |i| character_width(i.script));
    if each < 0.9 {
        return text.chars().count();
    }
    let wide = |c: char| {
        matches!(u32::from(c),
            0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6)
    };
    let halves: usize = text.chars().map(|c| if wide(c) { 2 } else { 1 }).sum();
    halves.div_ceil(2)
}

/// How wide a character of running text in `script` is on average, spaces counted, in parts of its size.
fn character_width(script: crate::languages::Script) -> f32 {
    use crate::languages::Script::*;
    match script {
        Hans | Hant | Jpan | Kore => 1.0,
        Ethi => 0.8,
        Deva | Beng | Guru | Gujr | Orya | Taml | Telu | Knda | Mlym | Sinh | Tibt => 0.6,
        Thai | Laoo | Khmr | Mymr => 0.55,
        Arab | Thaa => 0.45,
        Latn | Cyrl | Grek | Armn | Geor | Hebr => 0.5,
    }
}

/// The cache key of a block: the same text in the same target language is translated once, whoever translates
/// it (a model through an API or an assistant in a chat). Whose cache it is, one person's or one book's, is up to
/// the [`Cache`].
pub fn cache_key(to: &Language, source: &str) -> String {
    format!("{to}|{source}")
}

/// The cache keys under which the translations of `pages` are kept, in every form they were ever stored in.
/// For whoever tidies a cache and has to leave alone what translated pages are written from.
pub fn keys_of(doc: &celsus_pdf::Document, to: &Language, pages: &[usize]) -> Vec<String> {
    let all = doc.pages().unwrap_or_default();
    let mut keys = Vec::new();
    for &n in pages {
        let Some(page) = all.get(n.wrapping_sub(1)) else {
            continue;
        };
        let Ok(extracted) = extract_page(doc, page, n as u32) else {
            continue;
        };
        for b in extracted.layout.blocks.iter().filter(|b| !b.protected) {
            keys.push(cache_key(to, &b.source()));
            // The forms `adopt_earlier` looks for.
            keys.push(cache_key(to, &b.plain()));
            keys.push(cache_key(
                to,
                &crate::layout::join_lines(b.lines.iter().map(|l| l.text.as_str())),
            ));
        }
    }
    keys
}

/// Translations made before a block's lines were kept apart (tables of contents, lists) are stored under the
/// joined text, and those made before the words in another style were told apart under the text alone. Copy them
/// under the current key so earlier work, paid for or done by hand, is not lost.
pub fn adopt_earlier(cache: &mut dyn Cache, to: &Language, blocks: &[crate::layout::TextBlock]) {
    let changed =
        |b: &&crate::layout::TextBlock| !b.protected && (b.keeps_lines() || !b.inline.is_empty());
    for b in blocks.iter().filter(changed) {
        let key = cache_key(to, &b.source());
        if cache.get(&key).is_some() {
            continue;
        }
        let joined = crate::layout::join_lines(b.lines.iter().map(|l| l.text.as_str()));
        let earlier = [b.plain(), joined]
            .iter()
            .find_map(|text| cache.get(&cache_key(to, text)));
        if let Some(t) = earlier {
            cache.put(&key, &t);
        }
    }
}

/// Where translations are kept between runs, keyed by [`cache_key`].
pub trait Cache {
    fn get(&self, key: &str) -> Option<String>;
    fn put(&mut self, key: &str, translation: &str);
}

impl Cache for BTreeMap<String, String> {
    fn get(&self, key: &str) -> Option<String> {
        BTreeMap::get(self, key).cloned()
    }
    fn put(&mut self, key: &str, translation: &str) {
        self.insert(key.to_owned(), translation.to_owned());
    }
}

/// Translate `doc` and return the new file. `cache` maps source text to translations and is updated as pages
/// finish; `cancel` stops after the current request and still writes what was done.
///
/// A run that cannot go on (the provider is unreachable, the key is refused, a page cannot be read) also returns
/// the file, with [`Outcome::failed`] saying why. Either way the pages after the stop that are already in the
/// cache are still written, so a book translated earlier does not lose them.
pub fn translate_document(
    doc: &celsus_pdf::Document,
    fonts: &FontSet,
    provider: &dyn Translator,
    options: &Options,
    cache: &mut dyn Cache,
    progress: &mut dyn FnMut(Progress),
    cancel: &AtomicBool,
) -> Result<(Vec<u8>, Outcome), PipelineError> {
    if fonts.is_empty() {
        return Err(PipelineError::NoFonts);
    }
    // Turned pages are set upright first, so their text runs across and can be rewritten.
    if let Some(bytes) = crate::upright::upright(doc)?
        && let Ok(turned) = celsus_pdf::Document::load(bytes)
    {
        let count = turned.pages()?.len();
        if count == doc.pages()?.len() {
            for n in 1..=count {
                if let Some(lines) = doc.read_lines(n) {
                    turned.set_read_lines(n, lines);
                }
            }
            return translate_document(&turned, fonts, provider, options, cache, progress, cancel);
        }
    }
    let pages = doc.pages()?;
    let mut wanted: Vec<usize> = if options.pages.is_empty() {
        (1..=pages.len()).collect()
    } else {
        options
            .pages
            .iter()
            .copied()
            .filter(|&n| n >= 1 && n <= pages.len())
            .collect()
    };
    wanted.sort_unstable();
    wanted.dedup();
    // The pages translated before come first, so that the file handed out while the others are being
    // translated has all of them in it.
    wanted.sort_by_key(|n| !options.settled.contains(n));
    progress(Progress::Started {
        pages: wanted.len(),
    });

    let page_text = |n: usize| -> String {
        if n == 0 || n > pages.len() {
            return String::new();
        }
        extract_page(doc, &pages[n - 1], n as u32)
            .map(|e| {
                e.layout
                    .blocks
                    .iter()
                    .map(|b| b.plain())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default()
    };
    let mut writer = BookWriter::new(doc, fonts);
    for (id, jpeg) in &options.images {
        writer.replace_image(*id, jpeg)?;
    }
    let mut outcome = Outcome::default();
    let mut session = Session {
        provider,
        options,
        cache,
        usage: Usage::default(),
        requests: 0,
        answered: false,
        unusable: 0,
        progress,
        cancel,
        offline: false,
        limits: BTreeMap::new(),
    };
    let mut written = std::time::Instant::now();
    for n in wanted {
        if !session.offline && cancel.load(Ordering::Relaxed) {
            outcome.cancelled = true;
            session.offline = true;
        }
        let page = &pages[n - 1];
        let extracted = match extract_page(doc, page, n as u32) {
            Ok(e) => e,
            Err(e) => {
                if !session.offline {
                    outcome.failed = Some(format!("page {n}: {e}"));
                    session.offline = true;
                }
                continue;
            }
        };
        adopt_earlier(session.cache, &options.to, &extracted.layout.blocks);
        let blocks: Vec<(BlockId, String)> = extracted
            .layout
            .blocks
            .iter()
            .filter(|b| !b.protected)
            .map(|b| (b.id.clone(), b.source()))
            .collect();
        session.limits = extracted
            .layout
            .blocks
            .iter()
            .filter_map(|b| Some((b.id.clone(), room(b, &options.to)?)))
            .collect();
        if options.settled.contains(&n) {
            let was = std::mem::replace(&mut session.offline, true);
            let translations = session.translate(&blocks, "", "").unwrap_or_default();
            session.offline = was;
            let missing = blocks
                .iter()
                .filter(|(id, _)| !translations.contains_key(id))
                .count();
            let written = if missing == 0 {
                writer
                    .translate_page(page, &extracted, &translations, &options.to)
                    .ok()
            } else {
                None
            };
            if let Some(report) = &written {
                outcome.pages += 1;
                outcome.replaced += report.replaced.len();
                outcome.kept += report.kept.len();
            }
            (session.progress)(Progress::PageDone {
                page: n,
                translated: translations.len(),
                replaced: written.as_ref().map_or(0, |r| r.replaced.len()),
                kept: written.as_ref().map_or(0, |r| r.kept.len()),
                // A page that could not be written again counts as missing something, whatever the reason.
                missing: if written.is_some() { 0 } else { missing.max(1) },
            });
            continue;
        }
        let (mut before, mut after) = (String::new(), String::new());
        if !session.offline {
            (session.progress)(Progress::PageStarted {
                page: n,
                blocks: blocks.len(),
            });
            let t = page_text(n - 1);
            let chars: Vec<char> = t.chars().collect();
            before = chars[chars.len().saturating_sub(1200)..].iter().collect();
            after = page_text(n + 1).chars().take(1200).collect();
        }
        let translations = match session.translate(&blocks, &before, &after) {
            Ok(t) => t,
            Err(e) => {
                outcome.no_answer = matches!(e, TranslateError::NoAnswer { .. });
                outcome.out_of_credit = crate::provider::is_out_of_credit(&e);
                outcome.failed = Some(if outcome.out_of_credit {
                    crate::provider::OUT_OF_CREDIT.to_owned()
                } else {
                    format!("page {n}: {e}")
                });
                session.offline = true;
                // What the page already got is in the cache; the rest of it is missing.
                session.translate(&blocks, "", "").unwrap_or_default()
            }
        };
        let missing = blocks
            .iter()
            .filter(|(id, _)| !translations.contains_key(id))
            .count();
        if missing > 0 && !session.offline && cancel.load(Ordering::Relaxed) {
            outcome.cancelled = true;
            session.offline = true;
        }
        if missing > 0 && session.offline {
            // A page that is only partly translated stays as it was.
            continue;
        }
        // What came out too small where it stands is asked for once more, shorter.
        let mut translations = translations;
        if missing == 0
            && !session.offline
            && let Ok(fits) = writer.fit(page, &extracted, &translations, &options.to)
        {
            let fits: Vec<(BlockId, f32)> = fits
                .into_iter()
                .filter(|(id, part)| {
                    let running = extracted
                        .layout
                        .blocks
                        .iter()
                        .find(|b| &b.id == id)
                        .is_some_and(|b| b.lines.len() >= 2 && !b.keeps_lines());
                    *part < if running { VERY_SMALL } else { SMALL }
                })
                .collect();
            session.shorten(&fits, &blocks, &mut translations, &before, &after);
        }
        let report = match writer.translate_page(page, &extracted, &translations, &options.to) {
            Ok(r) => r,
            Err(e) => {
                if !session.offline {
                    outcome.failed = Some(format!("page {n}: {e}"));
                    session.offline = true;
                }
                continue;
            }
        };
        outcome.pages += 1;
        outcome.replaced += report.replaced.len();
        outcome.kept += report.kept.len();
        outcome
            .issues
            .extend(report.kept.iter().map(|i| (n as u32, i.clone())));
        (session.progress)(Progress::PageDone {
            page: n,
            translated: translations.len(),
            replaced: report.replaced.len(),
            kept: report.kept.len(),
            missing,
        });
        if options.written_every > 0
            && !session.offline
            && written.elapsed() >= Duration::from_secs(options.written_every)
        {
            label(&mut writer, &*session.cache, &options.to);
            if let Ok(bytes) = writer.snapshot() {
                (session.progress)(Progress::Written { bytes });
            }
            written = std::time::Instant::now();
        }
    }
    outcome.requests = session.requests;
    outcome.usage = session.usage.clone();
    label(&mut writer, &*session.cache, &options.to);
    Ok((writer.finish()?, outcome))
}

/// Give the file its language, and its bookmarks and title in that language where their text was translated
/// with the pages (a chapter's title is the heading on its first page).
fn label(writer: &mut BookWriter, cache: &dyn Cache, to: &Language) {
    writer.label(to, &|text| cache.get(&cache_key(to, text)));
}
