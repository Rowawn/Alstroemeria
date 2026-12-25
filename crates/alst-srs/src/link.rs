//! Which concept a term belongs to, and what happens to cards when that changes (SPEC §11.4, ADR 0001). Forms of a word
//! share the card of its dictionary form. A saved parent decides that form; without one a dictionary may, if it is sure.

use crate::concept::{self, cards_of_concept, concept_key};
use crate::{Result, replay};
use alst_core::srs::{concept_card_id, concept_id};
use alst_core::store::derive_id;
use alst_core::{Store, Term, TermPatch};
use rusqlite::types::Value;
use rusqlite::{OptionalExtension, params};
use serde_json::json;
use std::collections::BTreeMap;

/// A dictionary form, ready to be stored as a term.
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
    let sql = "SELECT id FROM terms t WHERE language = ?1 AND deleted = 0 AND concept_id IS NULL AND (text_lc = ?2 OR lower(lemma) = ?2)
               AND NOT EXISTS (SELECT 1 FROM term_parents p WHERE p.term_id = t.id AND p.deleted = 0)";
    let mut terms = ids(store, sql, params![term.language, key])?;
    terms.push(term.id.clone());
    for t in &terms {
        point(store, t, &cid)?;
    }
    Ok(cid)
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

/// Bring the links of terms with a saved parent in line with it, after a sync or an update of the app. Every device
/// reaches the same result, so it doesn't matter which of them does it. Returns how many terms moved.
pub fn follow_parents(store: &mut Store) -> Result<usize> {
    let sql = "SELECT DISTINCT t.id FROM term_parents p JOIN terms t ON t.id = p.term_id WHERE p.deleted = 0 AND t.deleted = 0 AND t.concept_id IS NOT NULL";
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
    Ok(n)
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
/// otherwise they stay, and the moved words get a card of their own.
fn settle(store: &mut Store, old: &str, new: &str, moved: &[String]) -> Result<()> {
    let cards = cards_of_concept(store, old)?;
    let stay: i64 = store.read_conn().query_row("SELECT count(*) FROM terms WHERE concept_id = ?1 AND deleted = 0 AND status != 0", [old], |r| r.get(0))?;
    if stay == 0 {
        for c in &cards {
            move_card(store, c, old, new)?;
        }
    }
    for n in ids(store, "SELECT id FROM notes WHERE concept_id = ?1 AND deleted = 0", [old])? {
        let term: Option<String> = store.read_conn().query_row("SELECT term_id FROM notes WHERE id = ?1", [&n], |r| r.get(0))?;
        // The app's own vocabulary note belongs to the word it was made for, a mined sentence to the form in it.
        if n != vocab_note_id(old) && (stay == 0 || term.is_some_and(|t| moved.contains(&t))) {
            store.srs_update("notes", &n, &[("concept_id", Value::Text(new.to_string()))])?;
        }
    }
    let mut learning = false;
    for id in moved {
        learning |= !matches!(store.get_term(id)?.status, 98 | 99);
    }
    if stay > 0 && learning && !cards.is_empty() && cards_of_concept(store, new)?.is_empty() {
        concept::create_cards(store, new)?;
    }
    Ok(())
}

pub fn vocab_note_id(concept: &str) -> String {
    derive_id("notes", &["vocab", concept])
}

/// Replace a card by the one of another concept. The history is not copied: a `review.merge` event tells the replay to
/// read the old card's too (`replay::history`), so nothing is lost or counted twice, and the old card can come back.
fn move_card(store: &mut Store, card: &str, old: &str, new: &str) -> Result<()> {
    type Row = (Option<String>, String, i64, Option<String>, i64, i64);
    let (note, deck, ord, dir, suspended, buried): Row = store.read_conn().query_row(
        "SELECT note_id, deck_id, ord, direction, suspended, buried_until FROM cards WHERE id = ?1",
        [card],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
    )?;
    let target = match (&note, &dir) {
        (Some(n), _) if *n == vocab_note_id(old) => concept::ensure_vocab_card(store, new, &deck)?.0,
        (Some(_), _) => return Ok(()), // a card with its own sentence: only its note's concept changes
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
    replay::replay_card(store, &target)
}
