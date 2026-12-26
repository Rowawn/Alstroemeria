//! Forms share the card of their dictionary form (ADR 0001), cards follow a changed parent, and words without a meaning
//! are held back (SPEC §11.4, §11.5).
mod common;
use alst_core::{NewWork, Store, TermPatch};
use alst_srs::concept::{self, held_words, word_content};
use alst_srs::fsrs::Rating;
use alst_srs::link::{self, Form, NoDictionary, Words};
use alst_srs::pool::{self, SimpleSegmenter};
use alst_srs::{replay, sched};
use common::*;
use serde_json::json;

/// hablaron and hablé can only be hablar; casas and fue have two dictionary forms.
struct Dict;

impl Words for Dict {
    fn dictionary_form(&self, _: &Store, _: &str, key: &str) -> Option<Form> {
        matches!(key, "hablaron" | "hablé").then(|| Form { text: "hablar".into(), key: "hablar".into(), word_count: 1 })
    }
    fn first_sense(&self, _: &Store, _: &str, key: &str) -> Option<String> {
        [("hablar", "to talk"), ("ir", "to go"), ("ser", "to be"), ("casa", "house")].iter().find(|(k, _)| *k == key).map(|(_, v)| v.to_string())
    }
}

fn new() -> Store {
    alst_srs::open_in_memory().unwrap()
}

fn save(s: &mut Store, text: &str, status: i64, translation: &str) -> String {
    let p = TermPatch { status: Some(status), translation: Some(translation.into()), ..Default::default() };
    s.save_term("es", text, &text.to_lowercase(), 1, &p).unwrap().id
}

/// What the app's save command does with parents.
fn parent(s: &mut Store, term: &str, parents: &[&str], words: &dyn Words) {
    let ids: Vec<String> = parents.iter().map(|p| s.save_term("es", p, &p.to_lowercase(), 1, &TermPatch::default()).unwrap().id).collect();
    s.set_term_parents(term, &ids).unwrap();
    link::parents_changed(s, term, words).unwrap();
}

/// Live cards as (word, reviews), by word.
fn cards(s: &Store) -> Vec<(String, i64)> {
    let mut stmt = s.read_conn().prepare("SELECT concept_id, reps FROM cards WHERE deleted = 0 AND concept_id IS NOT NULL").unwrap();
    let rows: Vec<(String, i64)> = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(|r| r.unwrap()).collect();
    let mut out: Vec<(String, i64)> = rows.into_iter().map(|(c, n)| (word_content(s, &c).unwrap().term, n)).collect();
    out.sort();
    out
}

fn list(v: &[(&str, i64)]) -> Vec<(String, i64)> {
    v.iter().map(|(w, n)| (w.to_string(), *n)).collect()
}

fn add(s: &mut Store, term: &str, words: &dyn Words) -> String {
    concept::add_term(s, term, false, words).unwrap();
    let cid: String = s.read_conn().query_row("SELECT concept_id FROM terms WHERE id = ?1", [term], |r| r.get(0)).unwrap();
    concept::cards_of_concept(s, &cid).unwrap().remove(0)
}

fn review(s: &mut Store, card: &str, rating: Rating, day: i64) {
    concept::answer_card(s, card, rating, 500, None, T0 + day * DAY, 0).unwrap();
}

fn status(s: &Store, id: &str) -> i64 {
    s.get_term(id).unwrap().status
}

fn sync(a: &mut Store, b: &mut Store) {
    for _ in 0..2 {
        send(a, b);
        link::follow_parents(b).unwrap();
        send(b, a);
        link::follow_parents(a).unwrap();
    }
}

fn send(from: &Store, to: &mut Store) {
    let mut out = alst_core::sync::Cursor::new(to.vector().unwrap());
    loop {
        let batch = from.next_batch(&mut out, 500).unwrap();
        if batch.is_empty() {
            return;
        }
        to.apply(&batch).unwrap();
    }
}

#[test]
fn two_forms_give_one_card_with_examples_of_either() {
    let mut s = new();
    s.create_work(NewWork::text("es", "A", "Ayer hablaron mucho con mi madre. Yo hablé poco con mi padre.")).unwrap();
    let (a, b) = (save(&mut s, "Hablaron", 3, ""), save(&mut s, "hablé", 1, "I spoke"));
    let card = add(&mut s, &a, &Dict);
    pool::refresh_language(&mut s, "es", &SimpleSegmenter).unwrap();
    assert_eq!(add(&mut s, &b, &Dict), card);
    assert_eq!(cards(&s), list(&[("hablar", 0)]));
    assert!(pool::refresh_language(&mut s, "es", &SimpleSegmenter).unwrap().is_some(), "a new form means new examples");
    let c = concept::concept_card(&s, &card, &SimpleSegmenter).unwrap();
    assert_eq!((c.term.as_str(), c.meaning.as_deref()), ("hablar", Some("to talk")));
    let first = c.example.unwrap();
    pool::mark_shown(&s, &c.concept_id, &first.part_id, first.start as i64, T0).unwrap();
    let second = concept::concept_card(&s, &card, &SimpleSegmenter).unwrap().example.unwrap();
    let mut texts = [first.text, second.text];
    texts.sort();
    assert_eq!(texts, ["Ayer hablaron mucho con mi madre.", "Yo hablé poco con mi padre."]);
    assert!(first.target.is_some() && second.target.is_some());
    // The forms keep their own status and translation.
    assert_eq!((status(&s, &a), status(&s, &b)), (3, 1));
    assert_eq!(s.get_term(&b).unwrap().translation.as_deref(), Some("I spoke"));
}

#[test]
fn a_saved_parent_decides_and_ambiguous_words_are_not_guessed() {
    let mut s = new();
    let fue = save(&mut s, "fue", 1, "");
    add(&mut s, &fue, &Dict);
    assert_eq!(cards(&s), list(&[("fue", 0)]));
    assert_eq!(held_words(s.read_conn()).unwrap().len(), 1, "no meaning is guessed either");
    parent(&mut s, &fue, &["Ir"], &Dict);
    assert_eq!(cards(&s), list(&[("Ir", 0)]));
    let hablaron = save(&mut s, "hablaron", 1, "");
    parent(&mut s, &hablaron, &["ser"], &Dict);
    add(&mut s, &hablaron, &Dict);
    assert_eq!(cards(&s), list(&[("Ir", 0), ("ser", 0)]), "the parent wins over the dictionary");
    // Parents that point at each other end somewhere, and always at the same word.
    let (x, y) = (save(&mut s, "xa", 1, "x"), save(&mut s, "xb", 1, "y"));
    parent(&mut s, &x, &["xb"], &Dict);
    parent(&mut s, &y, &["xa"], &Dict);
    assert_eq!(add(&mut s, &x, &Dict), add(&mut s, &y, &Dict));
}

#[test]
fn a_card_and_its_history_follow_the_parent() {
    let mut s = new();
    let fue = save(&mut s, "fue", 1, "was");
    let card = add(&mut s, &fue, &NoDictionary);
    review(&mut s, &card, Rating::Good, 0);
    review(&mut s, &card, Rating::Good, 1);
    let before = replay::card_state(&s, &card).unwrap().unwrap();
    parent(&mut s, &fue, &["ir"], &NoDictionary);
    assert_eq!(cards(&s), list(&[("ir", 2)]));
    let ir = concept::cards_of_concept(&s, &alst_core::srs::concept_id("es", "lexeme", "ir")).unwrap().remove(0);
    let moved = replay::card_state(&s, &ir).unwrap().unwrap();
    assert_eq!((moved.stability, moved.difficulty, moved.last_review), (before.stability, before.difficulty, before.last_review));
    // Changed again, then removed: each time the whole history is there, also what was answered since.
    review(&mut s, &ir, Rating::Good, 5);
    parent(&mut s, &fue, &["ser"], &NoDictionary);
    assert_eq!(cards(&s), list(&[("ser", 3)]));
    assert_eq!(status(&s, &s.find_term("es", "ir").unwrap().unwrap().id), 0, "reviews don't mark a word that is only a parent");
    parent(&mut s, &fue, &[], &NoDictionary);
    assert_eq!(cards(&s), list(&[("fue", 3)]));
    // With a dictionary, a word without parent goes back to its only dictionary form.
    let h = save(&mut s, "hablaron", 1, "");
    let c = add(&mut s, &h, &Dict);
    parent(&mut s, &h, &["ir"], &Dict);
    parent(&mut s, &h, &[], &Dict);
    assert_eq!(add(&mut s, &h, &Dict), c);
}

#[test]
fn a_word_joins_the_card_its_new_parent_already_has() {
    let mut s = new();
    let (inf, form) = (save(&mut s, "hablar", 1, "speak"), save(&mut s, "hablaron", 1, "they spoke"));
    let (ci, cf) = (add(&mut s, &inf, &NoDictionary), add(&mut s, &form, &NoDictionary));
    review(&mut s, &ci, Rating::Good, 0);
    review(&mut s, &cf, Rating::Good, 1);
    review(&mut s, &cf, Rating::Good, 2);
    s.srs_update("cards", &ci, &[("suspended", i(1))]).unwrap();
    parent(&mut s, &form, &["hablar"], &NoDictionary);
    assert_eq!(cards(&s), list(&[("hablar", 3)]), "one card with both histories");
    assert_eq!(sched::plan(s.read_conn(), T0 + 90 * DAY, 0).unwrap().items.len(), 1, "a word in review stays in review");
    let c = concept::concept_card(&s, &ci, &SimpleSegmenter).unwrap();
    assert_eq!(c.meaning.as_deref(), Some("speak"));
    // The parent taken away again: hablar keeps the card, hablaron gets its own back with its own reviews.
    parent(&mut s, &form, &[], &NoDictionary);
    assert_eq!(cards(&s), list(&[("hablar", 3), ("hablaron", 2)]));
    review(&mut s, &cf, Rating::Good, 40_000);
    replay::replay_card(&mut s, &ci).unwrap();
    assert_eq!(cards(&s), list(&[("hablar", 3), ("hablaron", 3)]), "separate again");
    // A word that isn't in review joins the card without getting one of its own.
    let third = save(&mut s, "hablé", 1, "");
    parent(&mut s, &third, &["hablar"], &NoDictionary);
    assert_eq!(cards(&s).len(), 2);
    review(&mut s, &ci, Rating::Easy, 40_001);
    assert!(status(&s, &third) > 1);
    // One whose parent has no card stays out of review.
    let other = save(&mut s, "comió", 1, "");
    parent(&mut s, &other, &["comer"], &NoDictionary);
    assert_eq!(cards(&s).len(), 2);
}

#[test]
fn plain_cards_follow_too() {
    let mut s = new();
    s.set_setting("srs.defaultDeckKind", &json!("classic")).unwrap();
    let a = save(&mut s, "hablaron", 1, "");
    let card = concept::add_term(&mut s, &a, false, &NoDictionary).unwrap().remove(0);
    review(&mut s, &card, Rating::Good, 0);
    assert_eq!(held_words(s.read_conn()).unwrap()[0].word, "hablaron");
    parent(&mut s, &a, &["hablar"], &NoDictionary);
    let mut held = held_words(s.read_conn()).unwrap();
    concept::add_forms(s.read_conn(), &mut held).unwrap();
    assert_eq!((held.len(), held[0].word.as_str(), held[0].forms.clone()), (1, "hablar", vec!["hablaron".to_string()]));
    assert_eq!(replay::card_state(&s, &held[0].card_id).unwrap().unwrap().reps, 1);
    concept::set_meaning(&mut s, &held[0].card_id, "speak").unwrap();
    assert!(held_words(s.read_conn()).unwrap().is_empty());
    let html = alst_srs::render::render_card(&s, &held[0].card_id, &SimpleSegmenter).unwrap();
    assert!(html.front.contains("hablar") && html.back.contains("speak"));
}

#[test]
fn forms_move_up_together_but_keep_a_higher_status_and_known_or_ignored() {
    let mut s = new();
    let forms: Vec<String> = [("hablar", 1), ("hablaron", 4), ("hablé", 99), ("habló", 98)]
        .map(|(w, st)| save(&mut s, w, st, "x")).to_vec();
    for f in &forms[1..] {
        parent(&mut s, f, &["hablar"], &NoDictionary);
    }
    let card = add(&mut s, &forms[0], &NoDictionary);
    let all = |s: &Store| forms.iter().map(|f| status(s, f)).collect::<Vec<_>>();
    review(&mut s, &card, Rating::Good, 0);
    assert_eq!(all(&s), [2, 4, 99, 98]);
    for d in [3, 20, 80] {
        review(&mut s, &card, Rating::Easy, d);
    }
    assert_eq!(all(&s), [5, 5, 99, 98]);
    review(&mut s, &card, Rating::Again, 200);
    let low = status(&s, &forms[0]);
    assert!(low < 5 && all(&s) == [low, low, 99, 98]);
    assert!(concept::undo_answer(&mut s, &card).unwrap());
    assert_eq!(all(&s), [5, 5, 99, 98]);
    // Knowing one form doesn't stop the review of the others; knowing the last one does.
    let off = |s: &Store| -> i64 { s.read_conn().query_row("SELECT suspended FROM cards WHERE id = ?1", [&card], |r| r.get(0)).unwrap() };
    for (f, want) in [(0, 0), (1, 2)] {
        let t = s.get_term(&forms[f]).unwrap();
        save(&mut s, &t.text, 99, "x");
        concept::handle_status_change(&mut s, &forms[f], 99, &NoDictionary).unwrap();
        assert_eq!(off(&s), want);
    }
}

#[test]
fn a_meaning_is_filled_once_and_never_overwritten() {
    let mut s = new();
    let form = save(&mut s, "hablaron", 1, "they spoke");
    let card = add(&mut s, &form, &Dict);
    assert_eq!(concept::concept_card(&s, &card, &SimpleSegmenter).unwrap().meaning.as_deref(), Some("to talk"));
    assert_eq!(s.get_term(&form).unwrap().translation.as_deref(), Some("they spoke"));
    save(&mut s, "hablar", 1, "mine");
    add(&mut s, &form, &Dict);
    assert_eq!(s.find_term("es", "hablar").unwrap().unwrap().translation.as_deref(), Some("mine"));
}

#[test]
fn words_without_a_meaning_are_held_back_until_they_have_one() {
    let mut s = new();
    let (a, b) = (save(&mut s, "zzz", 1, " \n"), save(&mut s, "sol", 1, "sun"));
    let held = add(&mut s, &a, &Dict);
    add(&mut s, &b, &Dict);
    let due = |s: &Store| { let p = sched::plan(s.read_conn(), T0, 0).unwrap(); (p.items.len(), p.counts[0].new) };
    assert_eq!(due(&s), (1, 1));
    let list = held_words(s.read_conn()).unwrap();
    assert_eq!((list.len(), list[0].word.as_str(), list[0].card_id.as_str()), (1, "zzz", held.as_str()));
    assert!(concept::set_meaning(&mut s, &held, "  ").is_err());
    concept::set_meaning(&mut s, &held, "a snore").unwrap();
    assert_eq!((due(&s), held_words(s.read_conn()).unwrap().len()), ((2, 2), 0));
    assert_eq!(s.get_term(&a).unwrap().translation.as_deref(), Some("a snore"));
    // Emptied again, or without its term: held again. A suspended card isn't reviewed, so it isn't listed.
    save(&mut s, "zzz", 1, "");
    assert_eq!(due(&s), (1, 1));
    s.srs_update("cards", &held, &[("suspended", i(1))]).unwrap();
    assert!(held_words(s.read_conn()).unwrap().is_empty());
}

#[test]
fn two_devices_agree_when_one_reviews_while_the_other_sets_a_parent() {
    let (mut a, mut b) = (new(), new());
    let (inf, form) = (save(&mut a, "hablar", 1, "speak"), save(&mut a, "hablaron", 1, "they spoke"));
    let (ci, cf) = (add(&mut a, &inf, &NoDictionary), add(&mut a, &form, &NoDictionary));
    review(&mut a, &cf, Rating::Good, 0);
    sync(&mut a, &mut b);
    // B reviews both cards while A joins them; B's answers are not lost.
    parent(&mut a, &form, &["hablar"], &NoDictionary);
    review(&mut b, &cf, Rating::Good, 40_000);
    review(&mut b, &ci, Rating::Good, 40_002);
    sync(&mut a, &mut b);
    for s in [&a, &b] {
        assert_eq!(cards(s), list(&[("hablar", 3)]));
    }
    assert_eq!(replay::card_state(&a, &ci).unwrap(), replay::card_state(&b, &ci).unwrap());
    // Different parents on both devices, and a device without the dictionary that decided before.
    let w = save(&mut a, "fue", 1, "was");
    let c = add(&mut a, &w, &NoDictionary);
    review(&mut a, &c, Rating::Good, 0);
    sync(&mut a, &mut b);
    parent(&mut a, &w, &["ir"], &NoDictionary);
    parent(&mut b, &w, &["ser"], &NoDictionary);
    sync(&mut a, &mut b);
    assert_eq!(cards(&a), cards(&b));
    let mine: Vec<_> = cards(&a).into_iter().filter(|c| c.0 != "hablar").collect();
    assert!(mine.iter().any(|c| c.1 == 1), "the review of fue survives: {mine:?}");
    let h = save(&mut a, "hablé", 1, "");
    add(&mut a, &h, &Dict);
    sync(&mut a, &mut b);
    add(&mut b, &h, &NoDictionary);
    assert_eq!(cards(&b), cards(&a), "a device without the dictionary leaves the link alone");
}

/// Two devices have hablar in review and hablaron only marked. B puts hablaron in review offline, answers it twice and
/// keeps a sentence; A, which never saw that card, saves hablar as its parent.
fn stranded(n: usize) -> Vec<Store> {
    let mut d: Vec<Store> = (0..n).map(|_| new()).collect();
    let inf = save(&mut d[0], "hablar", 1, "speak");
    let ci = add(&mut d[0], &inf, &NoDictionary);
    let form = save(&mut d[0], "hablaron", 1, "");
    review(&mut d[0], &ci, Rating::Good, 0);
    for i in 1..n {
        let (a, rest) = d.split_at_mut(i);
        sync(&mut a[0], &mut rest[0]);
    }
    let cf = add(&mut d[1], &form, &NoDictionary);
    review(&mut d[1], &cf, Rating::Good, 1);
    review(&mut d[1], &cf, Rating::Good, 2);
    let mined = concept::Mined { term_id: form.clone(), sentence: "Ayer hablaron.".into(), target: "hablaron".into(), ..Default::default() };
    concept::mine_sentence(&mut d[1], &mined, &NoDictionary).unwrap();
    parent(&mut d[0], &form, &["hablar"], &NoDictionary);
    d
}

fn hablar() -> String {
    alst_core::srs::concept_id("es", "lexeme", "hablar")
}

fn events(s: &Store) -> i64 {
    s.read_conn().query_row("SELECT count(*) FROM events", [], |r| r.get(0)).unwrap()
}

#[test]
fn a_card_made_offline_joins_the_parent_another_device_set_meanwhile() {
    // Either device first; only one of them doing the repair; both on their own before they meet again.
    for order in 0..4 {
        let mut d = stranded(2);
        let (a, b) = d.split_at_mut(1);
        let (a, b) = (&mut a[0], &mut b[0]);
        match order {
            0 => sync(a, b),
            1 => sync(b, a),
            2 => {
                send(b, a);
                link::follow_parents(a).unwrap();
                send(a, b);
            }
            _ => {
                send(a, b);
                send(b, a);
                link::follow_parents(a).unwrap();
                link::follow_parents(b).unwrap();
            }
        }
        sync(a, b);
        let before = (events(a), events(b));
        sync(a, b);
        sync(b, a);
        assert_eq!((events(a), events(b)), before, "more syncs change nothing");
        for s in [&mut *a, &mut *b] {
            assert_eq!(cards(s), list(&[("hablar", 3)]), "one card with every answer, order {order}");
            assert!(held_words(s.read_conn()).unwrap().is_empty());
            let left: i64 = s.read_conn().query_row("SELECT count(*) FROM notes WHERE deleted = 0 AND concept_id != ?1", [hablar()], |r| r.get(0)).unwrap();
            assert_eq!(left, 0, "the sentence came along");
            assert_eq!(link::follow_parents(s).unwrap(), 0, "nothing left to do");
        }
        let ci = concept::cards_of_concept(a, &hablar()).unwrap().remove(0);
        assert_eq!(replay::card_state(a, &ci).unwrap(), replay::card_state(b, &ci).unwrap());
    }
}

#[test]
fn a_third_device_with_late_answers_ends_with_the_same_card() {
    let mut d = stranded(3);
    let cf = alst_core::srs::concept_card_id(&alst_core::srs::concept_id("es", "lexeme", "hablaron"), "recognition");
    let (ab, c) = d.split_at_mut(2);
    let (a, b) = ab.split_at_mut(1);
    // C hears of B's card only, and answers it while A and B join the cards without it.
    send(&b[0], &mut c[0]);
    review(&mut c[0], &cf, Rating::Good, 40_000);
    sync(&mut a[0], &mut b[0]);
    sync(&mut c[0], &mut b[0]);
    sync(&mut a[0], &mut c[0]);
    sync(&mut a[0], &mut b[0]);
    for s in &mut d {
        assert_eq!(cards(s), list(&[("hablar", 4)]));
        assert_eq!(link::follow_parents(s).unwrap(), 0);
    }
}

#[test]
fn a_move_that_was_cut_short_is_finished_later() {
    let mut s = new();
    let form = save(&mut s, "hablaron", 1, "spoke");
    let card = add(&mut s, &form, &NoDictionary);
    review(&mut s, &card, Rating::Good, 0);
    let inf = save(&mut s, "hablar", 0, "speak");
    // The app stopped after the word was pointed at its new concept, before the card moved.
    s.set_term_parents(&form, &[inf]).unwrap();
    let cid = s.ensure_concept("es", "lexeme", "hablar").unwrap();
    s.set_term_concept(&form, &cid).unwrap();
    assert_eq!(link::follow_parents(&mut s).unwrap(), 1);
    assert_eq!(cards(&s), list(&[("hablar", 1)]));
}

#[test]
fn the_same_rule_holds_a_word_back_and_shows_its_meaning() {
    // puesto (translated) and puestos share a card; then puesto gets the parent poner. The card stays for puestos.
    let mut s = new();
    let (one, many) = (save(&mut s, "puesto", 1, "job"), save(&mut s, "puestos", 1, ""));
    let card = add(&mut s, &one, &NoDictionary);
    let cid = alst_core::srs::concept_id("es", "lexeme", "puesto");
    s.set_term_concept(&many, &cid).unwrap(); // by a dictionary
    parent(&mut s, &one, &["poner"], &NoDictionary);
    let shown = concept::concept_card(&s, &card, &SimpleSegmenter).unwrap();
    assert_eq!((shown.term.as_str(), shown.meaning.as_deref()), ("puesto", Some("job")));
    let held = |s: &Store| held_words(s.read_conn()).unwrap().into_iter().map(|h| h.word).collect::<Vec<_>>();
    assert_eq!(held(&s), Vec::<String>::new(), "puesto has something on its answer side");
    // Whatever is held, giving it a meaning releases it.
    save(&mut s, "puesto", 1, " \n");
    let mut both = held(&s);
    both.sort();
    assert_eq!(both, ["poner", "puesto"]);
    for h in held_words(s.read_conn()).unwrap() {
        concept::set_meaning(&mut s, &h.card_id, "a meaning").unwrap();
    }
    assert_eq!(held(&s), Vec::<String>::new());
}

#[test]
fn undoing_a_review_gives_each_form_the_status_it_had() {
    let mut s = new();
    let forms: Vec<String> = [("hablar", 1), ("hablaron", 4), ("hablé", 2), ("habló", 99)].map(|(w, st)| save(&mut s, w, st, "x")).to_vec();
    for f in &forms[1..] {
        parent(&mut s, f, &["hablar"], &NoDictionary);
    }
    let card = add(&mut s, &forms[0], &NoDictionary);
    let all = |s: &Store| forms.iter().map(|f| status(s, f)).collect::<Vec<_>>();
    review(&mut s, &card, Rating::Easy, 0);
    let first = all(&s);
    review(&mut s, &card, Rating::Easy, 30);
    assert_eq!(all(&s), [5, 5, 5, 99]);
    // One after the other, back to the start.
    assert!(concept::undo_answer(&mut s, &card).unwrap());
    assert_eq!(all(&s), first);
    assert!(concept::undo_answer(&mut s, &card).unwrap());
    assert_eq!(all(&s), [1, 4, 2, 99]);
    // What the user changed after the review stays, also when the review had changed it.
    review(&mut s, &card, Rating::Easy, 0);
    review(&mut s, &card, Rating::Easy, 30);
    save(&mut s, "hablar", 3, "x");
    save(&mut s, "hablaron", 99, "x");
    assert!(concept::undo_answer(&mut s, &card).unwrap());
    assert_eq!(all(&s), [3, 99, first[2], 99]);
}

#[test]
fn a_review_from_before_statuses_were_noted_still_undoes() {
    let mut s = new();
    let forms: Vec<String> = [("hablar", 1), ("hablaron", 5)].map(|(w, st)| save(&mut s, w, st, "x")).to_vec();
    parent(&mut s, &forms[1], &["hablar"], &NoDictionary);
    let card = add(&mut s, &forms[0], &NoDictionary);
    review(&mut s, &card, Rating::Good, 0);
    let level = status(&s, &forms[0]);
    replay::answer(&mut s, &card, Rating::Easy, 500, None, T0 + 30 * DAY, 0).unwrap(); // the event as it was
    save(&mut s, "hablar", 5, "x");
    assert!(concept::undo_answer(&mut s, &card).unwrap());
    assert_eq!((status(&s, &forms[0]), status(&s, &forms[1])), (level, level));
}

// ---- saving from the word editor (SPEC §7) -----------------------------------------------------

fn form(text: &str) -> Form {
    Form { text: text.into(), key: text.to_lowercase(), word_count: 1 }
}

fn edit(s: &mut Store, word: &str, patch: TermPatch, changes: link::ParentChanges) -> alst_core::Term {
    link::save_word(s, "es", &form(word), &patch, &changes, &Dict).unwrap()
}

fn to_status(n: i64) -> TermPatch {
    TermPatch { status: Some(n), ..Default::default() }
}

fn texts(t: &alst_core::Term) -> Vec<&str> {
    t.parents.iter().map(|p| p.text.as_str()).collect()
}

/// Clock of each column of a row, as other devices would see it.
fn stamps(s: &Store, tbl: &str) -> Vec<(String, String, i64)> {
    let mut stmt = s.read_conn().prepare("SELECT row_id, col, hlc FROM _changes WHERE tbl = ?1 ORDER BY 1, 2").unwrap();
    stmt.query_map([tbl], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(|r| r.unwrap()).collect()
}

#[test]
fn a_status_key_keeps_what_was_filled_in_meanwhile() {
    let mut s = new();
    edit(&mut s, "casa", to_status(1), Default::default());
    let id = s.find_term("es", "casa").unwrap().unwrap().id;
    add(&mut s, &id, &Dict); // the automatic card fills in the meaning
    let t = edit(&mut s, "casa", to_status(3), Default::default());
    assert_eq!((t.status, t.translation.as_deref()), (3, Some("house")));
}

#[test]
fn changing_one_parent_does_not_write_the_others() {
    let mut s = new();
    let id = save(&mut s, "fue", 1, "went");
    parent(&mut s, &id, &["ir", "ser"], &Dict);
    let before = stamps(&s, "term_parents");
    let t = edit(&mut s, "fue", to_status(2), Default::default());
    assert_eq!((texts(&t), stamps(&s, "term_parents")), (vec!["ir", "ser"], before.clone()));

    let t = edit(&mut s, "fue", Default::default(), link::ParentChanges { add: vec![form("irse")], ..Default::default() });
    assert_eq!(texts(&t), ["ir", "ser", "irse"]);
    let t = edit(&mut s, "fue", Default::default(), link::ParentChanges { remove: vec![form("ser")], ..Default::default() });
    assert_eq!(texts(&t), ["ir", "irse"]);
    let ir = link::ParentChanges { add: vec![form("ir")], ..Default::default() };
    edit(&mut s, "fue", Default::default(), ir); // already there
    let after = stamps(&s, "term_parents");
    let ser = s.find_term("es", "ser").unwrap().unwrap().id;
    let ser_link = alst_core::store::derive_id("term_parents", &[&id, &ser]);
    for old in &before {
        assert!(after.contains(old) || (old.0 == ser_link && old.1 == "deleted"), "{old:?} was written again");
    }
}

#[test]
fn a_proposed_parent_is_saved_once_and_never_on_top_of_newer_data() {
    let proposed = || link::ParentChanges { proposed: Some(form("hablar")), ..Default::default() };
    let mut s = new();
    assert_eq!(texts(&edit(&mut s, "hablaron", to_status(1), proposed())), ["hablar"]);
    // Another device chose a parent and a translation while the word was open here.
    let id = save(&mut s, "hablé", 0, "I spoke");
    parent(&mut s, &id, &["ir"], &Dict);
    let t = edit(&mut s, "hablé", to_status(3), proposed());
    assert_eq!((texts(&t), t.translation.as_deref()), (vec!["ir"], Some("I spoke")));
    // Or saved it without one.
    save(&mut s, "fue", 2, "went");
    assert!(edit(&mut s, "fue", to_status(3), proposed()).parents.is_empty());
}

#[test]
fn writing_a_term_can_be_noticed() {
    let mut s = new();
    let t = s.last_stamp();
    s.emit_event("term.lookup", Some("es"), None, &json!({})).unwrap();
    assert!(!s.terms_changed_since(t).unwrap());
    save(&mut s, "casa", 1, "house");
    assert!(s.terms_changed_since(t).unwrap());
    assert!(!s.terms_changed_since(s.last_stamp()).unwrap());
}
