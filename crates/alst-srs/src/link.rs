//! Which concept a term belongs to, and what happens to cards when that changes (SPEC §11.4, ADR 0001). Forms of a word
//! share the card of its dictionary form. A saved parent decides that form; without one a dictionary may, if it is sure.

use crate::concept::{self, cards_of_concept, concept_key};
use crate::{Result, replay};
use alst_core::srs::{concept_card_id, concept_id};
use alst_core::store::{derive_id, term_id};
use alst_core::{Store, Term, TermPatch, TermRef};
use rusqlite::types::Value;
use rusqlite::{OptionalExtension, params};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

/// A dictionary form, ready to be stored as a term.
#[derive(Debug, Clone)]
pub struct Form {
    pub text: String,
    pub key: String,
    pub word_count: i64,
}

/// What the dictionaries say about a word. The app passes the installed ones.
pub trait Words {
    /// The one dictionary form `key` can be a form of; `None` when it has several, is one itself, or isn't found.
    fn dictionary_form(&self, store: &Store, language: &str, key: &str) -> Option<Form>;
    /// The first sense of a word in the user's first dictionary that has one; `None` when the word is ambiguous.
    fn first_sense(&self, store: &Store, language: &str, key: &str) -> Option<String>;
}

/// No dictionary: only saved parents and lemmas decide.
pub struct NoDictionary;

impl Words for NoDictionary {
    fn dictionary_form(&self, _: &Store, _: &str, _: &str) -> Option<Form> {
        None
    }
    fn first_sense(&self, _: &Store, _: &str, _: &str) -> Option<String> {
        None
    }
}

fn ids(store: &Store, sql: &str, args: impl rusqlite::Params) -> Result<Vec<String>> {
    let mut stmt = store.read_conn().prepare_cached(sql)?;
    Ok(stmt.query_map(args, |r| r.get(0))?.collect::<std::result::Result<_, _>>()?)
}

fn key_of(t: &Term) -> String {
    concept_key(t.lemma.as_deref(), &t.text_lc)
}

/// The key a saved parent gives a term: that of the last parent up the chain (the first parent counts where there are
/// several), or of the concept that one belongs to. `None` without a parent.
fn key_by_parent(store: &Store, term: &Term) -> Result<Option<String>> {
    let mut chain = vec![term.clone()];
    while let Some(p) = chain[chain.len() - 1].parents.first() {
        if let Some(at) = chain.iter().position(|t| t.id == p.id) {
            return Ok(chain[at..].iter().map(key_of).min()); // a loop: any device picks the same one
        }
        chain.push(store.get_term(&p.id)?);
    }
    if chain.len() == 1 {
        return Ok(None);
    }
    let top = &chain[chain.len() - 1];
    Ok(Some(linked_key(store, &top.id)?.unwrap_or_else(|| key_of(top))))
}

/// The concept a term points at now, and that concept's key.
fn linked(store: &Store, term_id: &str) -> Result<Option<(String, String)>> {
    let sql = "SELECT k.id, k.key FROM terms t JOIN concepts k ON k.id = t.concept_id WHERE t.id = ?1";
    Ok(store.read_conn().query_row(sql, [term_id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?)
}

fn linked_key(store: &Store, term_id: &str) -> Result<Option<String>> {
    Ok(linked(store, term_id)?.map(|l| l.1))
}

/// Terms recorded as forms of `term_id`, directly or through others.
fn descendants(store: &Store, term_id: &str) -> Result<Vec<String>> {
    let mut out = vec![term_id.to_string()];
    let mut i = 0;
    while i < out.len() {
        let sql = "SELECT p.term_id FROM term_parents p JOIN terms t ON t.id = p.term_id AND t.deleted = 0 WHERE p.parent_id = ?1 AND p.deleted = 0";
        for id in ids(store, sql, [&out[i]])? {
            if !out.contains(&id) {
                out.push(id);
            }
        }
        i += 1;
    }
    out.remove(0);
    Ok(out)
}

/// The key of the dictionary form a term's card is for. `keep` leaves a term without parent where it is when the
/// dictionaries have no answer: another device may have a dictionary that did.
fn resolve(store: &mut Store, term: &Term, words: &dyn Words, keep: bool) -> Result<String> {
    if let Some(k) = key_by_parent(store, term)? {
        return Ok(k);
    }
    if term.lemma.as_deref().is_none_or(|l| l.trim().is_empty())
        && let Some(f) = words.dictionary_form(store, &term.language, &term.text_lc)
        && f.key != term.text_lc
    {
        if store.find_term(&term.language, &f.key)?.is_none() {
            store.save_term(&term.language, &f.text, &f.key, f.word_count, &TermPatch::default())?;
        }
        return Ok(f.key.to_lowercase());
    }
    let own = key_of(term);
    Ok(if keep { linked_key(store, &term.id)?.unwrap_or(own) } else { own })
}

/// Find or create the concept of a term and point the term, its forms and the dictionary form itself at it.
pub fn concept_for_term(store: &mut Store, term_id: &str, words: &dyn Words) -> Result<String> {
    let term = store.get_term(term_id)?;
    let key = resolve(store, &term, words, true)?;
    join(store, &term, &key)
}

fn join(store: &mut Store, term: &Term, key: &str) -> Result<String> {
    let cid = store.ensure_concept(&term.language, "lexeme", key)?;
    let sql = "SELECT id FROM terms t WHERE id IN (SELECT id FROM terms WHERE language = ?1 AND text_lc = ?2
                                                 UNION ALL SELECT id FROM terms WHERE language = ?1 AND lower(lemma) = ?2)
               AND deleted = 0 AND concept_id IS NULL AND NOT EXISTS (SELECT 1 FROM term_parents p WHERE p.term_id = t.id AND p.deleted = 0)";
    let mut terms = ids(store, sql, params![term.language, key])?;
    terms.push(term.id.clone());
    for t in &terms {
        point(store, t, &cid)?;
    }
    Ok(cid)
}

/// What the user did to a word's parents. Parents not named here are left alone.
#[derive(Default)]
pub struct ParentChanges {
    pub add: Vec<Form>,
    pub remove: Vec<Form>,
    /// The parent the app suggested. It is saved only if the word still has no status and no parent, so it never comes on
    /// top of what a sync brought meanwhile.
    pub proposed: Option<Form>,
}

/// Save what the user changed about a word, and take its cards along when its parents changed.
pub fn save_word(
    store: &mut Store,
    language: &str,
    word: &Form,
    patch: &TermPatch,
    parents: &ParentChanges,
    words: &dyn Words,
) -> Result<Term> {
    let fresh = store.find_term(language, &word.key)?.is_none_or(|t| t.status == 0 && t.parents.is_empty());
    let term = store.save_term(language, &word.text, &word.key, word.word_count, patch)?;
    let mut add = Vec::new();
    for p in parents.add.iter().chain(parents.proposed.iter().filter(|_| fresh)) {
        let id = store.save_term(language, &p.text, &p.key, p.word_count, &TermPatch::default())?.id;
        if id != term.id && !add.contains(&id) && !term.parents.iter().any(|have| have.id == id) {
            add.push(id);
        }
    }
    let gone = |have: &TermRef| parents.remove.iter().any(|p| p.text == have.text || term_id(language, &p.key) == have.id);
    let remove: Vec<String> = term.parents.iter().filter(|have| gone(have)).map(|have| have.id.clone()).collect();
    if add.is_empty() && remove.is_empty() {
        return Ok(term);
    }
    store.change_term_parents(&term.id, &add, &remove)?;
    parents_changed(store, &term.id, words)?;
    Ok(store.get_term(&term.id)?)
}

/// Call after a term's parents were saved. Its cards follow: they move to the new dictionary form's card with their
/// history, unless other forms are still learned with them. A word that wasn't in review joins an existing card.
pub fn parents_changed(store: &mut Store, term_id: &str, words: &dyn Words) -> Result<()> {
    let term = store.get_term(term_id)?;
    let key = resolve(store, &term, words, false)?;
    let cid = concept_id(&term.language, "lexeme", &key);
    let in_review = match linked(store, term_id)? {
        Some((now, _)) if now == cid => return Ok(()),
        Some(_) => true,
        None => false,
    };
    if in_review || !cards_of_concept(store, &cid)?.is_empty() {
        join(store, &term, &key)?;
    }
    Ok(())
}

/// Bring the links of terms with a saved parent in line with it, and cards in line with the links, after a sync or an
/// update of the app. Every device reaches the same result, so it doesn't matter which of them does it, or if several do.
/// Returns how many terms and concepts moved.
pub fn follow_parents(store: &mut Store) -> Result<usize> {
    let sql = "SELECT DISTINCT t.id FROM term_parents p JOIN terms t ON t.id = p.term_id WHERE p.deleted = 0 AND t.deleted = 0 AND t.concept_id IS NOT NULL ORDER BY t.id";
    let mut n = 0;
    for id in ids(store, sql, [])? {
        let term = store.get_term(&id)?;
        if let (Some(want), now) = (key_by_parent(store, &term)?, linked_key(store, &id)?)
            && now.as_deref() != Some(want.as_str())
        {
            join(store, &term, &want)?;
            n += 1;
        }
    }
    Ok(n + revive_lost(store)? + gather_strays(store)?)
}

/// Two devices can each move a card into the other's (opposite parents set offline), which leaves neither. Bring one back;
/// it counts the history of both. Cards that a user deleted stay deleted.
fn revive_lost(store: &mut Store) -> Result<usize> {
    // Moving a card deletes it at once; a deletion long after a move was the user's.
    let sql = "SELECT json_extract(e.payload, '$.from') AS card, e.subject_id, c.deleted,
                 EXISTS (SELECT 1 FROM _changes h WHERE h.tbl = 'cards' AND h.col = 'deleted' AND h.row_id = c.id AND h.site_id = e.site_id
                           AND h.hlc > e.hlc AND (h.hlc >> 16) - (e.hlc >> 16) < 10000)
               FROM events e JOIN cards c ON c.id = card WHERE e.type = 'review.merge' ORDER BY card";
    let mut into: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut moved: BTreeSet<String> = BTreeSet::new();
    {
        let mut stmt = store.read_conn().prepare(sql)?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let card: String = r.get(0)?;
            into.entry(card.clone()).or_default().push(r.get(1)?);
            if r.get::<_, i64>(2)? == 1 && r.get(3)? {
                moved.insert(card);
            }
        }
    }
    let reach = |from: &str| {
        let mut out = vec![from.to_string()];
        let mut i = 0;
        while i < out.len() {
            for to in into.get(&out[i]).into_iter().flatten() {
                if !out.contains(to) {
                    out.push(to.clone());
                }
            }
            i += 1;
        }
        out
    };
    let mut back: BTreeSet<String> = BTreeSet::new();
    for card in &moved {
        let heirs = reach(card);
        // Only where every one of them was moved on is there no card left.
        if heirs.iter().all(|h| moved.contains(h)) {
            back.extend(heirs.into_iter().min_by_key(|h| (reach(h).len(), h.clone())));
        }
    }
    for card in &back {
        store.srs_put("cards", card, &[])?;
        let note: Option<String> = store.read_conn().query_row("SELECT note_id FROM cards WHERE id = ?1", [card], |r| r.get(0))?;
        if let Some(n) = note {
            store.srs_put("notes", &n, &[])?;
        }
    }
    replay::replay_with_heirs(store, &back.iter().cloned().collect::<Vec<_>>())?;
    Ok(back.len())
}

/// Cards whose word has moved to another concept without them follow it: they were made on a device that didn't know of
/// the move, by one that didn't know of the cards, or the app stopped halfway.
fn gather_strays(store: &mut Store) -> Result<usize> {
    let sql = "SELECT id FROM concepts WHERE kind = 'lexeme'
                 AND id IN (SELECT concept_id FROM cards WHERE deleted = 0 UNION SELECT concept_id FROM notes WHERE deleted = 0)
                 AND id NOT IN (SELECT concept_id FROM terms WHERE concept_id IS NOT NULL AND deleted = 0 AND status != 0) ORDER BY id";
    let mut n = 0;
    for old in ids(store, sql, [])? {
        let mut path = vec![old.clone()];
        let target = loop {
            match moved_to(store, &path[path.len() - 1])? {
                Some(next) if path.contains(&next) => break None, // a loop: they stay where they are
                Some(next) => path.push(next),
                None => break path.pop().filter(|t| *t != old),
            }
        };
        if let Some(new) = target {
            n += settle(store, &old, &new, &[])? as usize;
        }
    }
    Ok(n)
}

/// Where the word a concept is named after belongs now, if that is another concept and no word is learned with this one.
fn moved_to(store: &Store, cid: &str) -> Result<Option<String>> {
    // The word itself decides, or else one it is the lemma of (a learned one first).
    let sql = "SELECT t.concept_id FROM concepts k JOIN terms t ON t.id IN (SELECT w.id FROM terms w WHERE w.language = k.language AND w.text_lc = k.key
                                                          UNION ALL SELECT w.id FROM terms w WHERE w.language = k.language AND lower(w.lemma) = k.key)
               WHERE k.id = ?1 AND t.deleted = 0 AND t.concept_id IS NOT NULL
                 AND NOT EXISTS (SELECT 1 FROM terms l WHERE l.concept_id = k.id AND l.deleted = 0 AND l.status != 0)
               ORDER BY t.text_lc != k.key, t.status = 0, t.id LIMIT 1";
    let at: Option<String> = store.read_conn().query_row(sql, [cid], |r| r.get(0)).optional()?;
    Ok(at.filter(|c| c != cid))
}

/// Point a term and the forms under it at a concept, and settle the cards of the concepts they leave.
fn point(store: &mut Store, term_id: &str, cid: &str) -> Result<()> {
    let mut left: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut family = descendants(store, term_id)?;
    family.insert(0, term_id.to_string());
    for id in family {
        let old = linked(store, &id)?.map(|l| l.0);
        if old.as_deref() == Some(cid) {
            continue;
        }
        // A form can hang off this family by its second parent only: its first one decides.
        if id != term_id {
            let t = store.get_term(&id)?;
            let key = key_by_parent(store, &t)?.unwrap_or_default();
            if concept_id(&t.language, "lexeme", &key) != cid {
                continue;
            }
        }
        store.set_term_concept(&id, cid)?;
        if let Some(o) = old {
            left.entry(o).or_default().push(id);
        }
    }
    for (old, moved) in left {
        settle(store, &old, cid, &moved)?;
    }
    Ok(())
}

/// `moved` left the concept `old` for `new`. If no other form is being learned with the old cards, these move along;
/// otherwise they stay, and the moved words get a card of their own. Returns whether anything moved.
fn settle(store: &mut Store, old: &str, new: &str, moved: &[String]) -> Result<bool> {
    let cards = cards_of_concept(store, old)?;
    let stay: i64 = store.read_conn().query_row("SELECT count(*) FROM terms WHERE concept_id = ?1 AND deleted = 0 AND status != 0", [old], |r| r.get(0))?;
    let mut any = false;
    if stay == 0 {
        for c in &cards {
            any |= move_card(store, c, old, new)?;
        }
    }
    for n in ids(store, "SELECT id FROM notes WHERE concept_id = ?1 AND deleted = 0", [old])? {
        let term: Option<String> = store.read_conn().query_row("SELECT term_id FROM notes WHERE id = ?1", [&n], |r| r.get(0))?;
        // The app's own vocabulary note belongs to the word it was made for, a mined sentence to the form in it.
        if n != vocab_note_id(old) && (stay == 0 || term.is_some_and(|t| moved.contains(&t))) {
            store.srs_update("notes", &n, &[("concept_id", Value::Text(new.to_string()))])?;
            any = true;
        }
    }
    let mut learning = false;
    for id in moved {
        learning |= !matches!(store.get_term(id)?.status, 98 | 99);
    }
    if stay > 0 && learning && !cards.is_empty() && cards_of_concept(store, new)?.is_empty() {
        concept::create_cards(store, new)?;
    }
    Ok(any)
}

pub fn vocab_note_id(concept: &str) -> String {
    derive_id("notes", &["vocab", concept])
}

/// Replace a card by the one of another concept. The history is not copied: a `review.merge` event tells the replay to
/// read the old card's too (`replay::history`), so nothing is lost or counted twice, and the old card can come back.
/// Returns false for a card that stays with its own note.
fn move_card(store: &mut Store, card: &str, old: &str, new: &str) -> Result<bool> {
    type Row = (Option<String>, String, i64, Option<String>, i64, i64);
    let (note, deck, ord, dir, suspended, buried): Row = store.read_conn().query_row(
        "SELECT note_id, deck_id, ord, direction, suspended, buried_until FROM cards WHERE id = ?1",
        [card],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
    )?;
    let target = match (&note, &dir) {
        (Some(n), _) if *n == vocab_note_id(old) => concept::ensure_vocab_card(store, new, &deck)?.0,
        (Some(_), _) => return Ok(false), // a card with its own sentence: only its note's concept changes
        (None, dir) => {
            let dir = dir.as_deref().unwrap_or("recognition");
            let id = concept_card_id(new, dir);
            if !concept::exists(store, "cards", &id)? {
                store.srs_put(
                    "cards",
                    &id,
                    &[
                        ("concept_id", Value::Text(new.into())),
                        ("deck_id", Value::Text(deck)),
                        ("ord", ord.into()),
                        ("direction", Value::Text(dir.into())),
                        ("suspended", suspended.into()),
                        ("buried_until", buried.into()),
                    ],
                )?;
            }
            id
        }
    };
    // A word that was being reviewed must not vanish into a suspended card.
    if suspended == 0 {
        store.srs_update("cards", &target, &[("suspended", 0.into())])?;
    }
    let language = replay::card_row(store, card)?.and_then(|c| c.language);
    store.emit_event_id("review.merge", language.as_deref(), Some(("card", &target)), &json!({"from": card}))?;
    store.srs_delete("cards", card)?;
    if let Some(n) = note {
        store.srs_delete("notes", &n)?;
    }
    replay::replay_with_heirs(store, &[card.to_string(), target])?;
    Ok(true)
}
