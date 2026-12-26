//! Concepts, card creation and the status link (SPEC §11.2, §11.4, §11.5, §11.7).

use crate::fsrs::Rating;
use crate::link::{Words, concept_for_term, vocab_note_id};
use crate::pool::{self, Example, Segmenter};
use crate::replay::{self, Answered};
use crate::{Error, Result};
use alst_core::srs::{classic_card_id, concept_card_id};
use alst_core::store::derive_id;
use alst_core::{Store, TermPatch};
use rusqlite::{Connection, OptionalExtension, params, types::Value};
use serde::Serialize;
use serde_json::json;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardCreation {
    OptIn,
    Automatic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusLink {
    Linked,
    ReviewsOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeckKind {
    Classic,
    Concept,
}

/// The `srs.*` settings (SPEC §11.5, §11.7, §11.9).
#[derive(Debug, Clone, Copy)]
pub struct Settings {
    pub card_creation: CardCreation,
    pub status_link: StatusLink,
    pub production_cards: bool,
    pub deck_kind: DeckKind,
}

pub fn settings(store: &Store) -> Result<Settings> {
    let text = |k: &str| store.get_setting(k).ok().flatten().and_then(|v| v.as_str().map(String::from));
    Ok(Settings {
        card_creation: if text("srs.cardCreation").as_deref() == Some("automatic") { CardCreation::Automatic } else { CardCreation::OptIn },
        status_link: if text("srs.statusLink").as_deref() == Some("reviews-only") { StatusLink::ReviewsOnly } else { StatusLink::Linked },
        production_cards: store.get_setting("srs.productionCards")?.and_then(|v| v.as_bool()).unwrap_or(false),
        deck_kind: if text("srs.defaultDeckKind").as_deref() == Some("classic") { DeckKind::Classic } else { DeckKind::Concept },
    })
}

fn t(s: &str) -> Value {
    Value::Text(s.to_string())
}

fn i(n: i64) -> Value {
    Value::Integer(n)
}

pub(crate) fn exists(store: &Store, tbl: &str, id: &str) -> Result<bool> {
    Ok(store.read_conn().query_row(&format!("SELECT count(*) FROM {tbl} WHERE id = ?1 AND deleted = 0"), [id], |r| Ok(r.get::<_, i64>(0)? > 0))?)
}

/// The built-in note types (SPEC §11.4, §11.5), with templates in the Anki language (§11.8).
pub const BUILTIN: [(&str, &str, &str, &str, &str); 2] = [
    (
        "vocab",
        "Alstroemeria Vocabulary",
        r#"["Term","Reading","Meaning","Notes"]"#,
        r#"[{"name":"Term to meaning","qfmt":"<div class=\"term\">{{Term}}</div>","afmt":"{{FrontSide}}<hr id=answer>{{#Reading}}<div class=\"reading\">{{Reading}}</div>{{/Reading}}<div class=\"meaning\">{{Meaning}}</div>{{#Notes}}<div class=\"notes\">{{Notes}}</div>{{/Notes}}"}]"#,
        ".card{font-family:system-ui,sans-serif;font-size:1.2em;text-align:center}.term{font-size:1.8em}.reading,.notes{opacity:.7}",
    ),
    (
        "sentence",
        "Alstroemeria Sentence",
        r#"["Sentence","Target","Meaning","SentenceMeaning","Audio","Source"]"#,
        r#"[{"name":"Sentence","qfmt":"<div class=\"sentence\">{{Sentence}}</div>","afmt":"{{FrontSide}}<hr id=answer><div class=\"target\">{{Target}}</div><div class=\"meaning\">{{Meaning}}</div>{{#SentenceMeaning}}<div class=\"tr\">{{SentenceMeaning}}</div>{{/SentenceMeaning}}{{Audio}}{{#Source}}<div class=\"source\">{{Source}}</div>{{/Source}}"}]"#,
        ".card{font-family:system-ui,sans-serif;font-size:1.2em;text-align:center}.sentence b{color:#c0392b}.tr,.source{opacity:.7;font-size:.85em}",
    ),
];

/// Make sure a built-in note type exists; returns its id.
pub fn ensure_builtin(store: &mut Store, key: &str) -> Result<String> {
    let id = derive_id("note_types", &[key]);
    if !exists(store, "note_types", &id)? {
        let (_, name, fields, templates, css) = BUILTIN.iter().find(|b| b.0 == key).ok_or_else(|| Error::Invalid(format!("no built-in note type {key}")))?;
        let kind = "standard";
        store.srs_put("note_types", &id, &[("name", t(name)), ("kind", t(kind)), ("fields", t(fields)), ("templates", t(templates)), ("css", t(css)), ("builtin", t(key))])?;
    }
    Ok(id)
}

/// The app's default config for a language (derived id, so devices agree).
pub fn ensure_config(store: &mut Store, language: &str) -> Result<String> {
    let id = derive_id("deck_configs", &[language]);
    if !exists(store, "deck_configs", &id)? {
        store.srs_put("deck_configs", &id, &[("name", t(&format!("Default ({language})")))])?;
    }
    Ok(id)
}

/// The app-made deck of a language and kind (derived id).
pub fn ensure_deck(store: &mut Store, language: &str, kind: DeckKind) -> Result<String> {
    let k = if kind == DeckKind::Concept { "concept" } else { "classic" };
    let id = derive_id("decks", &[language, k]);
    if !exists(store, "decks", &id)? {
        let config = ensure_config(store, language)?;
        let name = if kind == DeckKind::Concept { format!("Vocabulary ({language})") } else { format!("Vocabulary cards ({language})") };
        store.srs_put("decks", &id, &[("name", t(&name)), ("kind", t(k)), ("language", t(language)), ("config_id", t(&config))])?;
    }
    Ok(id)
}

/// The key a term's concept is found by: its lemma, else its text key (SPEC §16.3).
pub fn concept_key(lemma: Option<&str>, text_lc: &str) -> String {
    lemma.map(str::trim).filter(|l| !l.is_empty()).unwrap_or(text_lc).to_lowercase()
}

/// Cards (ids) that exist for a term's concept, live and not tombstoned.
pub fn cards_of_concept(store: &Store, concept_id: &str) -> Result<Vec<String>> {
    let mut stmt = store.read_conn().prepare(
        "SELECT c.id FROM cards c WHERE c.deleted = 0 AND (c.concept_id = ?1 OR c.note_id IN (SELECT n.id FROM notes n WHERE n.concept_id = ?1 AND n.deleted = 0))
         ORDER BY c.created_at, c.id",
    )?;
    Ok(stmt.query_map([concept_id], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?)
}

/// "Add to review" (SPEC §11.5): the term's concept gets its card(s) in the app's deck, and its dictionary form a meaning
/// from the dictionary if it has none. Existing cards are kept. With `only_if_automatic` the call does nothing unless
/// `srs.cardCreation` is `automatic` and the term has status 1-5 and no card yet (the module's status listener uses
/// this). Returns the ids of the cards created.
pub fn add_term(store: &mut Store, term_id: &str, only_if_automatic: bool, words: &dyn Words) -> Result<Vec<String>> {
    if only_if_automatic && (settings(store)?.card_creation != CardCreation::Automatic || !(1..=5).contains(&store.get_term(term_id)?.status)) {
        return Ok(vec![]);
    }
    let cid = concept_for_term(store, term_id, words)?;
    if only_if_automatic && !cards_of_concept(store, &cid)?.is_empty() {
        return Ok(vec![]);
    }
    fill_meaning(store, &cid, words)?;
    start_learning(store, term_id)?;
    create_cards(store, &cid)
}

/// A word the user puts in review is no longer New.
fn start_learning(store: &mut Store, term_id: &str) -> Result<()> {
    let m = store.get_term(term_id)?;
    if m.status == 0 {
        store.save_term(&m.language, &m.text, &m.text_lc, m.word_count, &TermPatch { status: Some(1), ..Default::default() })?;
    }
    Ok(())
}

/// The cards a concept should have by the settings; returns those that are new.
pub(crate) fn create_cards(store: &mut Store, cid: &str) -> Result<Vec<String>> {
    let s = settings(store)?;
    let (language, _) = concept_word(store, cid)?;
    let deck = ensure_deck(store, &language, s.deck_kind)?;
    if s.deck_kind == DeckKind::Classic {
        let (card, new) = ensure_vocab_card(store, cid, &deck)?;
        return Ok(if new { vec![card] } else { vec![] });
    }
    ensure_concept_cards(store, cid, &deck, s.production_cards)
}

fn ensure_concept_cards(store: &mut Store, cid: &str, deck: &str, production: bool) -> Result<Vec<String>> {
    let mut created = vec![];
    for (dir, ord) in [("recognition", 0), ("production", 1)].into_iter().take(1 + production as usize) {
        let id = concept_card_id(cid, dir);
        if !exists(store, "cards", &id)? {
            store.srs_put("cards", &id, &[("concept_id", t(cid)), ("deck_id", t(deck)), ("ord", i(ord)), ("direction", t(dir))])?;
            replay::replay_with_heirs(store, std::slice::from_ref(&id))?; // it may have a history from before it was deleted or merged
            created.push(id);
        }
    }
    Ok(created)
}

/// The app's plain card (word -> meaning) of a concept: `(card id, it is new)`.
pub(crate) fn ensure_vocab_card(store: &mut Store, cid: &str, deck: &str) -> Result<(String, bool)> {
    let w = word_content(store, cid)?;
    let note = vocab_note_id(cid);
    if !exists(store, "notes", &note)? {
        let nt = ensure_builtin(store, "vocab")?;
        let fields = json!([w.term, w.reading.unwrap_or_default(), w.meaning.unwrap_or_default(), w.notes.unwrap_or_default()]);
        store.srs_put("notes", &note, &[("note_type_id", t(&nt)), ("deck_id", t(deck)), ("fields", t(&fields.to_string())), ("concept_id", t(cid)), ("tags", t("[]"))])?;
    } else if let Some(m) = w.meaning {
        fill_note(store, &note, &m)?;
    }
    let id = classic_card_id(&note, 0);
    let new = !exists(store, "cards", &id)?;
    if new {
        store.srs_put("cards", &id, &[("note_id", t(&note)), ("deck_id", t(deck)), ("ord", i(0))])?;
        replay::replay_with_heirs(store, std::slice::from_ref(&id))?;
    }
    Ok((id, new))
}

/// Set the Meaning of one of the app's own notes if it is empty (field 2 in both built-in types).
fn fill_note(store: &mut Store, note: &str, meaning: &str) -> Result<()> {
    let fields: String = store.read_conn().query_row("SELECT fields FROM notes WHERE id = ?1", [note], |r| r.get(0))?;
    let mut fields: Vec<String> = serde_json::from_str(&fields).unwrap_or_default();
    if fields.get(2).is_some_and(|m| m.trim().is_empty()) {
        fields[2] = meaning.to_string();
        store.srs_update("notes", note, &[("fields", t(&json!(fields).to_string()))])?;
    }
    Ok(())
}

/// A concept's language and key.
fn concept_word(store: &Store, cid: &str) -> Result<(String, String)> {
    Ok(store.read_conn().query_row("SELECT language, key FROM concepts WHERE id = ?1", [cid], |r| Ok((r.get(0)?, r.get(1)?)))?)
}

/// What a card says about a concept: its dictionary form, with that form's meaning, or else one the user wrote for
/// another form.
pub struct WordContent {
    pub term: String,
    pub reading: Option<String>,
    pub meaning: Option<String>,
    pub notes: Option<String>,
}

pub fn word_content(store: &Store, cid: &str) -> Result<WordContent> {
    let (lang, key) = concept_word(store, cid)?;
    let main = store.find_term(&lang, &key)?;
    let full = |s: &Option<String>| s.as_deref().is_some_and(|s| !s.trim_matches(['\t', '\n', '\r', ' ']).is_empty()); // as in HAS_MEANING
    let meaning = match main.as_ref().map(|m| m.translation.clone()).filter(full) {
        Some(m) => m,
        None => store
            .read_conn()
            .query_row(&format!("SELECT translation FROM terms t WHERE concept_id = ?1 AND {HAS_MEANING} ORDER BY word_count, created_at, id LIMIT 1"), [cid], |r| r.get(0))
            .optional()?,
    };
    Ok(match main {
        Some(m) => WordContent { term: m.text, reading: m.reading, meaning, notes: m.notes },
        None => WordContent { term: key, reading: None, meaning, notes: None },
    })
}

/// Give the dictionary form of a concept the first sense of the dictionary, if no form of it has a meaning.
fn fill_meaning(store: &mut Store, cid: &str, words: &dyn Words) -> Result<()> {
    let (lang, key) = concept_word(store, cid)?;
    let own = store.find_term(&lang, &key)?.and_then(|m| m.translation).unwrap_or_default();
    if own.trim().is_empty()
        && let Some(sense) = words.first_sense(store, &lang, &key)
    {
        set_translation(store, &lang, &key, &sense)?;
    }
    Ok(())
}

fn set_translation(store: &mut Store, lang: &str, key: &str, meaning: &str) -> Result<()> {
    let (text, wc) = store.find_term(lang, key)?.map_or((key.to_string(), 1 + key.matches(' ').count() as i64), |m| (m.text, m.word_count));
    store.save_term(lang, &text, key, wc, &TermPatch { translation: Some(meaning.to_string()), ..Default::default() })?;
    Ok(())
}

/// SQL: the term `t` is live and has a meaning.
const HAS_MEANING: &str = "t.deleted = 0 AND trim(COALESCE(t.translation, ''), char(9, 10, 13, 32)) != ''";

/// A word in review that has no meaning, so its cards are held back (SPEC §11.5).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeldWord {
    /// One of its cards, for `set_meaning`.
    pub card_id: String,
    pub cards: Vec<String>,
    pub language: Option<String>,
    /// The key of the word, and the word as the card would show it.
    pub key: String,
    pub word: String,
    /// The forms of it that the user marked; empty until `add_forms`.
    pub forms: Vec<String>,
    pub concept_id: Option<String>,
}

/// Cards that would have nothing on their answer side: cards of a concept for which `word_content` finds no meaning, and the
/// app's own notes without one. Imported notes are never held back. Suspended cards don't count: they aren't reviewed anyway.
pub fn held_words(conn: &Connection) -> Result<Vec<HeldWord>> {
    let trim = |n: u8| format!("trim(COALESCE(json_extract(n.fields, '$[{n}]'), ''), char(9, 10, 13, 32))");
    let mut stmt = conn.prepare(&format!(
        "SELECT c.id, COALESCE(c.note_id, c.concept_id), k.language, COALESCE(k.key, ''), COALESCE(m.text, json_extract(n.fields, '$[' || (y.builtin = 'sentence') || ']'), k.key, ''), k.id
         FROM cards c LEFT JOIN notes n ON n.id = c.note_id LEFT JOIN note_types y ON y.id = n.note_type_id
         LEFT JOIN concepts k ON k.id = COALESCE(c.concept_id, n.concept_id)
         LEFT JOIN terms m ON m.language = k.language AND m.text_lc = k.key AND m.deleted = 0
         WHERE c.deleted = 0 AND c.suspended = 0
           AND CASE WHEN c.note_id IS NULL
                 THEN c.concept_id IS NOT NULL AND NOT EXISTS (SELECT 1 FROM terms t WHERE t.concept_id = c.concept_id AND {HAS_MEANING})
                   AND NOT EXISTS (SELECT 1 FROM terms t WHERE t.language = k.language AND t.text_lc = k.key AND {HAS_MEANING})
                 ELSE n.deleted = 0 AND y.builtin IN ('vocab', 'sentence') AND {} = '' AND (y.builtin = 'vocab' OR {} = '') END
         ORDER BY c.created_at, c.ord, c.id",
        trim(2),
        trim(3)
    ))?;
    let mut out: Vec<HeldWord> = vec![];
    let mut at: HashMap<String, usize> = HashMap::new();
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let (id, group): (String, String) = (r.get(0)?, r.get(1)?);
        if let Some(i) = at.get(&group) {
            out[*i].cards.push(id);
            continue;
        }
        at.insert(group, out.len());
        out.push(HeldWord { cards: vec![id.clone()], card_id: id, language: r.get(2)?, key: r.get(3)?, word: r.get(4)?, forms: vec![], concept_id: r.get(5)? });
    }
    Ok(out)
}

/// Fill in the forms of these words, where they are shown.
pub fn add_forms(conn: &Connection, words: &mut [HeldWord]) -> Result<()> {
    let mut forms = conn.prepare("SELECT text FROM terms WHERE concept_id = ?1 AND deleted = 0 AND status != 0 AND text_lc != ?2 ORDER BY created_at, id")?;
    for w in words {
        w.forms = forms.query_map(params![w.concept_id, w.key], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?;
    }
    Ok(())
}

/// Give a held-back word the meaning the user chose; its cards can then be reviewed.
pub fn set_meaning(store: &mut Store, card_id: &str, meaning: &str) -> Result<()> {
    let meaning = meaning.trim();
    if meaning.is_empty() {
        return Err(Error::Invalid("a meaning is required".into()));
    }
    let note: Option<String> = store
        .read_conn()
        .query_row("SELECT note_id FROM cards WHERE id = ?1 AND deleted = 0", [card_id], |r| r.get(0))
        .map_err(|_| Error::Invalid(format!("no card {card_id}")))?;
    let cid = concept_of_card(store, card_id)?;
    if let Some(cid) = &cid
        && word_content(store, cid)?.meaning.is_none()
    {
        let (lang, key) = concept_word(store, cid)?;
        set_translation(store, &lang, &key, meaning)?;
    }
    if let Some(n) = note {
        fill_note(store, &n, meaning)?;
    }
    Ok(())
}

/// Terms at status 1-5 that have no card yet (the "Add all learning words" preview and its work list).
pub fn learning_terms_without_cards(store: &Store, language: &str) -> Result<Vec<String>> {
    let mut stmt = store.read_conn().prepare(
        "SELECT t.id FROM terms t WHERE t.language = ?1 AND t.deleted = 0 AND t.status BETWEEN 1 AND 5
           AND NOT EXISTS (SELECT 1 FROM cards c WHERE c.concept_id = t.concept_id AND c.deleted = 0)
           AND NOT EXISTS (SELECT 1 FROM notes n JOIN cards c ON c.note_id = n.id WHERE n.concept_id = t.concept_id AND c.deleted = 0)
         ORDER BY t.created_at, t.id",
    )?;
    Ok(stmt.query_map([language], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?)
}

/// "Add all learning words": creates cards for every such term; returns how many terms got cards. Terms that
/// share a concept (forms of one word) get one set of cards.
pub fn add_all_learning(store: &mut Store, language: &str, words: &dyn Words) -> Result<usize> {
    let mut n = 0;
    for id in learning_terms_without_cards(store, language)? {
        if !add_term(store, &id, false, words)?.is_empty() {
            n += 1;
        }
    }
    Ok(n)
}

/// A mined sentence (SPEC §11.5): the note of type "Alstroemeria Sentence" linked to the term's concept.
#[derive(Debug, Clone, Default)]
pub struct Mined {
    pub term_id: String,
    pub sentence: String,
    pub target: String,
    pub meaning: String,
    pub sentence_meaning: String,
    pub audio: String,
    pub source_label: String,
    /// `{workId, partId, start, end, cue?}`
    pub source: serde_json::Value,
    pub tags: Vec<String>,
    pub deck_id: Option<String>,
}

/// Save a mined sentence. In a concept deck it joins the concept's pool; in a classic deck it is a card with this
/// fixed sentence. Mining the same sentence for the same word twice is the same note. Returns `(note_id, card_ids)`.
pub fn mine_sentence(store: &mut Store, m: &Mined, words: &dyn Words) -> Result<(String, Vec<String>)> {
    let term = store.get_term(&m.term_id)?;
    let cid = concept_for_term(store, &m.term_id, words)?;
    fill_meaning(store, &cid, words)?;
    start_learning(store, &m.term_id)?;
    let meaning = if m.meaning.trim().is_empty() { word_content(store, &cid)?.meaning.unwrap_or_default() } else { m.meaning.clone() };
    let nt = ensure_builtin(store, "sentence")?;
    let deck = match &m.deck_id {
        Some(d) => d.clone(),
        None => ensure_deck(store, &term.language, settings(store)?.deck_kind)?,
    };
    let kind: String = store.read_conn().query_row("SELECT kind FROM decks WHERE id = ?1 AND deleted = 0", [&deck], |r| r.get(0)).map_err(|_| Error::Invalid(format!("no deck {deck}")))?;
    let note = derive_id("notes", &["sentence", &cid, &m.sentence, &m.target]);
    let fields = json!([m.sentence, m.target, meaning, m.sentence_meaning, m.audio, m.source_label]);
    store.srs_put(
        "notes",
        &note,
        &[
            ("note_type_id", t(&nt)),
            ("deck_id", t(&deck)),
            ("fields", t(&fields.to_string())),
            ("tags", t(&serde_json::to_string(&m.tags).unwrap())),
            ("concept_id", t(&cid)),
            ("term_id", t(&m.term_id)),
            ("source", t(&m.source.to_string())),
        ],
    )?;
    let mut cards = vec![];
    if kind == "concept" {
        // The sentence feeds the concept's pool; the concept's own cards carry the review.
        let production = settings(store)?.production_cards;
        cards = ensure_concept_cards(store, &cid, &deck, production)?;
    } else {
        let id = classic_card_id(&note, 0);
        if !exists(store, "cards", &id)? {
            store.srs_put("cards", &id, &[("note_id", t(&note)), ("deck_id", t(&deck)), ("ord", i(0))])?;
            cards.push(id);
        }
    }
    Ok((note, cards))
}

/// Status from stability (SPEC §11.7).
pub fn status_for_stability(s: f64) -> i64 {
    match s {
        s if s < 1.0 => 1,
        s if s < 3.0 => 2,
        s if s < 7.0 => 3,
        s if s < 21.0 => 4,
        _ => 5,
    }
}

fn concept_of_card(store: &Store, card_id: &str) -> Result<Option<String>> {
    Ok(store
        .read_conn()
        .query_row("SELECT COALESCE(c.concept_id, n.concept_id) FROM cards c LEFT JOIN notes n ON n.id = c.note_id WHERE c.id = ?1", [card_id], |r| r.get::<_, Option<String>>(0))
        .optional()?
        .flatten())
}

/// The highest stability among a card's concept's cards, as a status (0: not reviewed yet).
fn card_level(store: &Store, cid: &str) -> Result<i64> {
    let stab: Option<f64> = store.read_conn().query_row(
        "SELECT MAX(c.stability) FROM cards c WHERE c.deleted = 0 AND (c.concept_id = ?1 OR c.note_id IN (SELECT n.id FROM notes n WHERE n.concept_id = ?1))",
        [cid],
        |r| r.get(0),
    )?;
    Ok(stab.map_or(0, status_for_stability))
}

/// After an answer took the card from level `before` to where it is now, its forms move with it (SPEC §11.7, both modes,
/// ADR 0001). A form the user marked higher than the card ever was keeps its own status, as do 98 and 99, and one that is
/// still New: a dictionary form saved only as a parent.
fn move_statuses(store: &mut Store, cid: &str, before: i64) -> Result<()> {
    let now = card_level(store, cid)?;
    if now == 0 {
        return Ok(());
    }
    let forms: Vec<(String, String, String, i64)> = {
        let mut stmt = store.read_conn().prepare("SELECT language, text, text_lc, word_count FROM terms WHERE concept_id = ?1 AND deleted = 0 AND status BETWEEN 1 AND ?2 AND status != ?3")?;
        stmt.query_map(params![cid, before.max(now), now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<std::result::Result<_, _>>()?
    };
    for (lang, text, lc, wc) in forms {
        store.save_term(&lang, &text, &lc, wc, &TermPatch { status: Some(now), ..Default::default() })?;
    }
    Ok(())
}

/// Take back a card's last answer, and what it did to the statuses of the word's forms. Answers from before M12 didn't note
/// those: there the statuses follow the restored level.
pub fn undo_answer(store: &mut Store, card_id: &str) -> Result<bool> {
    let Some(cid) = concept_of_card(store, card_id)? else { return replay::undo(store, card_id) };
    let before = card_level(store, &cid)?;
    let last = replay::last_review(store, card_id)?;
    let undone = replay::undo(store, card_id)?;
    match last.as_ref().and_then(|e| Some((e.hlc, e.payload.get("statuses")?.as_object()?))) {
        Some((hlc, statuses)) => {
            for (term, was) in statuses {
                if let Some(was) = was.as_i64() {
                    restore_status(store, term, was, hlc)?;
                }
            }
        }
        None => move_statuses(store, &cid, before)?,
    }
    Ok(undone)
}

/// Give a term the status it had before the review at `hlc`, if that review is the only thing that changed it since.
fn restore_status(store: &mut Store, term_id: &str, was: i64, hlc: i64) -> Result<()> {
    let mut since: Vec<(i64, i64)> = vec![];
    {
        let mut stmt = store.read_conn().prepare_cached(
            "SELECT json_extract(payload, '$.from'), json_extract(payload, '$.to') FROM events
             WHERE subject_type = 'term' AND subject_id = ?1 AND type = 'term.status' AND hlc > ?2 ORDER BY hlc, site_id, id",
        )?;
        let mut rows = stmt.query(params![term_id, hlc])?;
        while let Some(r) = rows.next()? {
            let (from, to): (i64, i64) = (r.get(0)?, r.get(1)?);
            // A change that was taken back, as by the undo of a later answer, is no change.
            if since.last() == Some(&(to, from)) {
                since.pop();
            } else {
                since.push((from, to));
            }
        }
    }
    let term: Option<(String, String, String, i64, i64)> = store
        .read_conn()
        .query_row("SELECT language, text, text_lc, word_count, status FROM terms WHERE id = ?1 AND deleted = 0", [term_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .optional()?;
    if let Some((lang, text, lc, wc, now)) = term
        && since == [(was, now)]
    {
        store.save_term(&lang, &text, &lc, wc, &TermPatch { status: Some(was), ..Default::default() })?;
    }
    Ok(())
}

/// The forms an answer can move, as `{term_id: status}`.
fn statuses_of(store: &Store, cid: &str) -> Result<serde_json::Value> {
    let mut stmt = store.read_conn().prepare("SELECT id, status FROM terms WHERE concept_id = ?1 AND deleted = 0 AND status BETWEEN 1 AND 5")?;
    let rows = stmt.query_map([cid], |r| Ok((r.get::<_, String>(0)?, json!(r.get::<_, i64>(1)?))))?;
    Ok(serde_json::Value::Object(rows.collect::<std::result::Result<_, _>>()?))
}

/// Reaction to a term's status change made on this device (SPEC §11.5, §11.7): in `linked` mode, 98/99 suspends the
/// concept's cards (suspended = 2, "by status") once no other form of it is being learned, and 0-5 releases those (0: a word marked known by mistake is New again); in `automatic` creation mode a term that moves
/// to 1-5 gets its cards. Cards the user suspended by hand (suspended = 1) are never touched.
pub fn handle_status_change(store: &mut Store, term_id: &str, to: i64, words: &dyn Words) -> Result<()> {
    let s = settings(store)?;
    let term = store.get_term(term_id)?;
    let cid: Option<String> = store.read_conn().query_row("SELECT concept_id FROM terms WHERE id = ?1", [term_id], |r| r.get(0))?;
    if let Some(cid) = cid.filter(|_| s.status_link == StatusLink::Linked) {
        let learning: i64 = store.read_conn().query_row("SELECT count(*) FROM terms WHERE concept_id = ?1 AND deleted = 0 AND status BETWEEN 1 AND 5", [&cid], |r| r.get(0))?;
        let change = match to {
            98 | 99 if learning == 0 => Some((0, 2)),
            0..=5 => Some((2, 0)),
            _ => None,
        };
        if let Some((from, set)) = change {
            for card in cards_of_concept(store, &cid)? {
                let cur: i64 = store.read_conn().query_row("SELECT suspended FROM cards WHERE id = ?1", [&card], |r| r.get(0))?;
                if cur == from {
                    store.srs_update("cards", &card, &[("suspended", i(set))])?;
                }
            }
        }
    }
    if s.card_creation == CardCreation::Automatic {
        add_term(store, &term.id, true, words)?;
    }
    Ok(())
}

/// After a sync, in `linked` mode: release cards that the status link suspended here or elsewhere while a form of their word is being
/// learned, which its status now says. Returns how many. Every device does it; all write the same value.
pub fn release_learned(store: &mut Store) -> Result<usize> {
    if settings(store)?.status_link != StatusLink::Linked {
        return Ok(0);
    }
    let cards: Vec<String> = {
        let mut stmt = store.read_conn().prepare(
            "SELECT c.id FROM cards c LEFT JOIN notes n ON n.id = c.note_id
             WHERE c.deleted = 0 AND c.suspended = 2 AND (c.note_id IS NULL OR n.deleted = 0)
               AND COALESCE(c.concept_id, n.concept_id) IN (SELECT concept_id FROM terms WHERE deleted = 0 AND status BETWEEN 1 AND 5)",
        )?;
        stmt.query_map([], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?
    };
    for card in &cards {
        store.srs_update("cards", card, &[("suspended", i(0))])?;
    }
    Ok(cards.len())
}

/// A concept card ready to show (SPEC §11.4).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConceptCard {
    pub card_id: String,
    pub concept_id: String,
    pub direction: String,
    pub language: String,
    pub term: String,
    pub reading: Option<String>,
    pub meaning: Option<String>,
    pub example: Option<Example>,
}

/// The content of a concept card now: the concept's main term and the example the rotation picks.
pub fn concept_card(store: &Store, card_id: &str, seg: &dyn Segmenter) -> Result<ConceptCard> {
    let (cid, dir): (String, Option<String>) = store
        .read_conn()
        .query_row("SELECT concept_id, direction FROM cards WHERE id = ?1 AND concept_id IS NOT NULL", [card_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(|_| Error::Invalid(format!("{card_id} is not a concept card")))?;
    let (language, _) = concept_word(store, &cid)?;
    let WordContent { term, reading, meaning, .. } = word_content(store, &cid)?;
    Ok(ConceptCard { card_id: card_id.to_string(), concept_id: cid.clone(), direction: dir.unwrap_or_else(|| "recognition".into()), language, term, reading, meaning, example: pool::pick(store, &cid, seg)? })
}

/// Record an answer for a card (concept or classic): history event, cache, example rotation and the status link.
pub fn answer_card(
    store: &mut Store,
    card_id: &str,
    rating: Rating,
    duration_ms: i64,
    example: Option<(&str, i64)>,
    now: i64,
    tz_offset_min: i64,
) -> Result<Answered> {
    let cid = concept_of_card(store, card_id)?;
    let before = cid.as_ref().map_or(Ok(0), |c| card_level(store, c))?;
    let statuses = cid.as_ref().map(|c| statuses_of(store, c)).transpose()?;
    let a = replay::answer_noting(store, card_id, rating, duration_ms, example, now, tz_offset_min, statuses)?;
    if let Some(cid) = cid {
        if let Some((part, start)) = example {
            pool::mark_shown(store, &cid, part, start, now)?;
        }
        move_statuses(store, &cid, before)?;
    }
    Ok(a)
}

/// An `exposure` event for a part that was read (SPEC §11.6): the concepts of its known terms. No effect on scheduling.
pub fn emit_exposure(store: &mut Store, part_id: &str, seg: &dyn Segmenter) -> Result<usize> {
    let (text, lang): (String, String) = store.read_conn().query_row(
        "SELECT p.text, w.language FROM parts p JOIN works w ON w.id = p.work_id WHERE p.id = ?1",
        [part_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let keys: std::collections::HashSet<String> = seg.tokens(&text).into_iter().map(|t| t.key).collect();
    let mut ids = std::collections::BTreeSet::new();
    let mut stmt = store.read_conn().prepare("SELECT concept_id FROM terms WHERE language = ?1 AND text_lc = ?2 AND concept_id IS NOT NULL AND deleted = 0")?;
    for k in &keys {
        for id in stmt.query_map(params![lang, k], |r| r.get::<_, String>(0))? {
            ids.insert(id?);
        }
    }
    drop(stmt);
    if ids.is_empty() {
        return Ok(0);
    }
    let n = ids.len();
    store.emit_event("exposure", Some(&lang), Some(("part", part_id)), &json!({"concept_ids": ids, "part_id": part_id}))?;
    Ok(n)
}
