//! Commands of the setup of known words (SPEC §3.4): the frequency list of a language, the quick check, the sweep, and lists
//! of words. The logic is in `alst_text::{vocab, wordlist}` and `Store::mark_new_terms`.

use crate::{AppState, Res, err, header, file_body};
use alst_core::{MarkLog, MarkedBatch, NewWord};
use alst_dict::{Has, WordCheck};
use alst_text::langdata::{self, WordsPin};
use alst_text::vocab::{self, Answer, Estimate, Question, Sweep};
use alst_text::wordlist::{self, Dropped, FrequencyList, Listed, own};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use tauri::ipc::Request;
use tauri::{Emitter, State};

/// A list and what it was made from.
pub struct Loaded(String, Arc<FrequencyList>);

const WELL_KNOWN: i64 = 99;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Setup {
    /// Words that aren't New.
    marked: usize,
    /// File name of the learner's own frequency list. It is used rather than the package.
    own_list: Option<String>,
    /// The package with a list for this language, if the app knows one.
    package: Option<Package>,
    /// What can be undone, newest first.
    batches: Vec<MarkedBatch>,
}

#[derive(Serialize)]
struct Package {
    id: String,
    installed: bool,
    #[serde(flatten)]
    about: WordsPin,
}

#[tauri::command(async)]
pub fn setup_state(state: State<AppState>, language: String) -> Res<Setup> {
    state.lang(&language)?;
    let package = langdata::words_package(&state.data_dir, &language)
        .and_then(|(pin, dir)| Some(Package { id: pin.id, installed: dir.is_some(), about: pin.words? }));
    let own_list = own::find(&state.data_dir, &language).map(|(_, about)| about.name);
    let store = state.store()?;
    Ok(Setup {
        marked: store.marked_keys(&language).map_err(err)?.len(),
        own_list,
        package,
        batches: store.marked_batches(&language).map_err(err)?,
    })
}

/// The frequency list of a language, cleaned and checked against the dictionaries. The first time takes a moment; the store isn't
/// locked for it.
fn load(state: &AppState, language: &str) -> Res<Arc<FrequencyList>> {
    let lang = state.lang(language)?;
    state.require_langdata(&lang)?;
    let path = own::find(&state.data_dir, language)
        .map(|f| f.0)
        .or_else(|| Some(langdata::words_package(&state.data_dir, language)?.1?.join(langdata::WORDS_FILE)))
        .ok_or("there is no frequency list for this language")?;
    let conn = alst_core::db::open(&state.db_path).map_err(err)?;
    let dictionaries: Vec<i64> = alst_dict::list(&conn).map_err(err)?.iter().filter(|d| d.enabled && d.language == language).map(|d| d.id).collect();
    let file = std::fs::metadata(&path).map_err(err)?;
    let made_from = format!("{path:?} {:?} {} {dictionaries:?} {}", file.modified().ok(), file.len(), lang.fingerprint);
    if let Some(l) = state.word_lists.lock().map_err(err)?.get(language).filter(|l| l.0 == made_from) {
        return Ok(l.1.clone());
    }
    let mut list = wordlist::read_frequency(&alst_text::cues::decode(&std::fs::read(&path).map_err(err)?), &lang).map_err(err)?;
    if !dictionaries.is_empty() {
        let mut check = WordCheck::new(&conn, language).map_err(err)?;
        let has: Vec<Has> = list.words.iter().map(|w| check.has(&w.key)).collect::<Result<_, _>>().map_err(err)?;
        let bits = |f: &dyn Fn(Has) -> bool| has.iter().map(|h| f(*h)).collect::<Vec<bool>>();
        list.keep_listed(&bits(&|h| h == Has::Word), &bits(&|h| h != Has::No));
    }
    let list = Arc::new(list);
    state.word_lists.lock().map_err(err)?.insert(language.into(), Loaded(made_from, list.clone()));
    Ok(list)
}

#[derive(Serialize)]
pub struct ListSize {
    words: usize,
    dropped: Dropped,
}

/// Read the list, so that the questions come at once.
#[tauri::command(async)]
pub fn setup_list(state: State<AppState>, language: String) -> Res<ListSize> {
    let list = load(&state, &language)?;
    Ok(ListSize { words: list.words.len(), dropped: list.dropped })
}

/// Body: a text file with a frequency list. Headers: `x-language`, `x-filename`.
#[tauri::command(async)]
pub fn setup_keep_list(state: State<AppState>, request: Request<'_>) -> Res<()> {
    let lang = state.lang(&header(&request, "x-language")?)?;
    state.require_langdata(&lang)?;
    own::keep(&state.data_dir, &lang, &header(&request, "x-filename")?, &file_body(&state, &request)?).map_err(err)
}

#[tauri::command(async)]
pub fn setup_forget_list(state: State<AppState>, language: String) -> Res<()> {
    state.lang(&language)?;
    own::forget(&state.data_dir, &language);
    Ok(())
}

/// Body: a text file in any encoding. Returns its text.
#[tauri::command(async)]
pub fn setup_read_text(state: State<AppState>, request: Request<'_>) -> Res<String> {
    Ok(alst_text::cues::decode(&file_body(&state, &request)?))
}

/// The first round of the quick check, or with its answers and words the second.
#[tauri::command(async)]
pub fn setup_questions(state: State<AppState>, language: String, seed: u32, answers: Vec<Answer>, shown: Vec<String>) -> Res<Vec<Question>> {
    let list = load(&state, &language)?;
    let conn = alst_core::db::open(&state.db_path).map_err(err)?;
    let check = std::cell::RefCell::new(WordCheck::new(&conn, &language).map_err(err)?);
    // If the dictionaries can't be asked, a word isn't safe to show as invented.
    let is_word = |w: &str| check.borrow_mut().has(w).map_or(true, |h| h != Has::No);
    let fit = |w: &str| alst_dict::fit_to_ask(&conn, &language, w).unwrap_or(true);
    Ok(vocab::questions(&list, seed.into(), &answers, &shown, &is_word, &fit))
}

#[tauri::command(async)]
pub fn setup_estimate(state: State<AppState>, language: String, answers: Vec<Answer>) -> Res<Option<Estimate>> {
    Ok(vocab::estimate(&answers, load(&state, &language)?.words.len()))
}

#[derive(Serialize)]
pub struct Page {
    start: usize,
    end: usize,
    words: Vec<PageWord>,
}

#[derive(Serialize)]
struct PageWord {
    text: String,
    key: String,
}

/// The New words from a rank on, or those just before it.
#[tauri::command(async)]
pub fn setup_page(state: State<AppState>, language: String, at: usize, before: bool) -> Res<Page> {
    let list = load(&state, &language)?;
    let marked = state.store()?.marked_keys(&language).map_err(err)?;
    let (span, words) = if before { vocab::page_before(&list, &marked, at) } else { vocab::page_from(&list, &marked, at) };
    let words = words.into_iter().map(|w| PageWord { text: w.text.clone(), key: w.key.clone() }).collect();
    Ok(Page { start: span.start, end: span.end, words })
}

/// What to mark as well known.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", tag = "from")]
pub enum Pick {
    /// `total`: how long the list was, since the ranks mean nothing for another one.
    Sweep {
        total: usize,
        #[serde(flatten)]
        sweep: Sweep,
    },
    Pasted { text: String },
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    /// Words that will be marked, and how many of them were never shown (`Settled`).
    words: usize,
    assumed: usize,
    doubtful: usize,
    rarest_assumed: Vec<String>,
    /// Left as they are because they have a status.
    already: usize,
    /// The learner said they don't know them.
    refused: usize,
    /// Of a pasted list: lines without a word, and words that came twice.
    skipped: usize,
    repeated: usize,
    /// Some of the words, in the list's order.
    sample: Vec<String>,
}

fn settle(state: &AppState, language: &str, pick: Pick) -> Res<(Preview, Vec<NewWord>, &'static str)> {
    let item = |w: &Listed| (w.text.clone(), w.key.clone(), w.word_count as i64);
    let (preview, words, source) = match pick {
        Pick::Sweep { total, sweep } => {
            let list = load(state, language)?;
            if list.words.len() != total {
                return Err("The word list or a dictionary changed in the meantime. Start the check again.".into());
            }
            let marked = state.store()?.marked_keys(language).map_err(err)?;
            let s = sweep.settle(&list, &marked);
            let preview = Preview {
                assumed: s.assumed,
                doubtful: s.doubtful,
                rarest_assumed: s.rarest_assumed.iter().map(|w| w.to_string()).collect(),
                already: s.already,
                refused: s.refused,
                ..Default::default()
            };
            (preview, s.words.into_iter().map(item).collect::<Vec<_>>(), "sweep")
        }
        Pick::Pasted { text } => {
            let lang = state.lang(language)?;
            state.require_langdata(&lang)?;
            let list = wordlist::read_words(&text, &lang);
            let marked = state.store()?.marked_keys(language).map_err(err)?;
            let new: Vec<NewWord> = list.words.iter().filter(|w| !marked.contains(&w.key)).map(item).collect();
            let already = list.words.len() - new.len();
            (Preview { already, skipped: list.skipped, repeated: list.repeated, ..Default::default() }, new, "list")
        }
    };
    let sample = words.iter().take(12).map(|w| w.0.clone()).collect();
    Ok((Preview { words: words.len(), sample, ..preview }, words, source))
}

#[tauri::command(async)]
pub fn setup_preview(state: State<AppState>, language: String, pick: Pick) -> Res<Preview> {
    Ok(settle(&state, &language, pick)?.0)
}

#[derive(Serialize)]
pub struct Saved {
    marked: usize,
    undo: String,
}

#[tauri::command(async)]
pub fn setup_save(app: tauri::AppHandle, state: State<AppState>, language: String, pick: Pick) -> Res<Saved> {
    let (_, words, source) = settle(&state, &language, pick)?;
    let mut store = state.store()?;
    let made = store.mark_new_terms(&language, &words, WELL_KNOWN, MarkLog::Batch(source)).map_err(err)?;
    forward_batch(&app, &state, &store);
    Ok(Saved { marked: made.count, undo: made.stamp.to_string() })
}

/// Take back a whole batch, except words changed since. Returns how many.
#[tauri::command(async)]
pub fn setup_undo(app: tauri::AppHandle, state: State<AppState>, undo: String) -> Res<usize> {
    let mut store = state.store()?;
    let restored = store.undo_mark_new(undo.parse().map_err(err)?).map_err(err)?;
    forward_batch(&app, &state, &store);
    Ok(restored)
}

/// Like `AppState::forward_events`, without an event for each of thousands of words.
fn forward_batch(app: &tauri::AppHandle, state: &AppState, store: &alst_core::Store) {
    let after = state.event_cursor.load(Ordering::SeqCst);
    if let (Ok(events), Ok(last)) = (store.batch_events_after(after), store.last_event_rowid()) {
        for ev in &events {
            let _ = app.emit("alst:event", ev);
        }
        state.event_cursor.fetch_max(last, Ordering::SeqCst);
    }
}
