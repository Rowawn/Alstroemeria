//! SPEC §11.6: devices that review the same cards offline keep every review and end with identical card state.
//! The card scheduling columns are a cache of replaying events, so they must agree after sync too.

use alst_core::{Store, TermPatch};
use alst_core::srs::classic_card_id;
use alst_srs::fsrs::Rating;
use alst_srs::link::{self, NoDictionary};
use alst_srs::{concept, replay};
use alst_sync::proto::mem;
use alst_sync::session::{Role, SessionConfig, run};
use proptest::prelude::*;
use rusqlite::types::{Value, ValueRef};
use std::sync::Mutex;

const TABLES: [&str; 8] = ["deck_configs", "decks", "note_types", "notes", "cards", "note_media", "concepts", "terms"];
const CACHE: [&str; 8] = ["queue", "due", "stability", "difficulty", "step", "reps", "lapses", "last_review"];
const T0: i64 = 1_709_294_400_000;
const MIN: i64 = 60_000;

fn dump(s: &Mutex<Store>) -> String {
    let s = s.lock().unwrap();
    let c = s.read_conn();
    let mut out = String::new();
    for t in TABLES.iter().chain(["_changes", "events"].iter()) {
        let order = if *t == "_changes" { "tbl, row_id, col" } else { "id" };
        let mut stmt = c.prepare(&format!("SELECT * FROM {t} ORDER BY {order}")).unwrap();
        let n = stmt.column_count();
        let names: Vec<String> = stmt.column_names().into_iter().map(String::from).collect();
        let mut rows = stmt.query([]).unwrap();
        while let Some(r) = rows.next().unwrap() {
            out.push_str(t);
            // The cache of a card that is gone is not kept up; it is replayed when the card comes back.
            let gone = *t == "cards" && r.get::<_, i64>("deleted").unwrap() == 1;
            for i in (0..n).filter(|i| !gone || !CACHE.contains(&names[*i].as_str())) {
                out.push_str(&match r.get_ref(i).unwrap() {
                    ValueRef::Text(t) => format!("|{}", String::from_utf8_lossy(t)),
                    v => format!("|{v:?}"),
                });
            }
            out.push('\n');
        }
    }
    out
}

fn session(stores: &[Mutex<Store>], a: usize, b: usize, cut: Option<usize>, batch_rows: usize) -> bool {
    if a == b {
        return true;
    }
    let (ta, tb) = mem::pair(cut, None);
    let mut cfg = SessionConfig::new("dev");
    cfg.batch_rows = batch_rows;
    let (ra, rb) = std::thread::scope(|sc| {
        let ha = sc.spawn(|| {
            let mut ta = ta;
            run(&stores[a], &mut ta, Role::Initiator, &cfg)
        });
        let hb = sc.spawn(|| {
            let mut tb = tb;
            run(&stores[b], &mut tb, Role::Responder, &cfg)
        });
        (ha.join().unwrap(), hb.join().unwrap())
    });
    ra.is_ok() && rb.is_ok()
}

fn full_round(stores: &[Mutex<Store>], batch_rows: usize) {
    for a in 0..stores.len() {
        for b in 0..stores.len() {
            if a != b {
                assert!(session(stores, a, b, None, batch_rows), "full session {a}->{b} failed");
            }
        }
    }
}

fn t(s: &str) -> Value {
    Value::Text(s.into())
}

/// Device 0 builds a deck of two notes (a concept deck and a classic deck, 4 cards) and everyone syncs it.
fn stores_with_cards(n: usize, batch_rows: usize) -> (Vec<Mutex<Store>>, Vec<String>) {
    let st: Vec<Mutex<Store>> = (0..n).map(|_| Mutex::new(alst_srs::open_in_memory().unwrap())).collect();
    let mut ids = vec![];
    {
        let mut s = st[0].lock().unwrap();
        s.srs_put("deck_configs", "cfg", &[("name", t("c")), ("fsrs_params", Value::Null)]).unwrap();
        s.srs_put("decks", "dk", &[("name", t("D")), ("kind", t("classic")), ("language", t("es")), ("config_id", t("cfg"))]).unwrap();
        s.srs_put("decks", "dk2", &[("name", t("D::C")), ("kind", t("concept")), ("language", t("es")), ("config_id", t("cfg"))]).unwrap();
        s.srs_put("note_types", "nt", &[("name", t("Basic")), ("fields", t(r#"["a","b"]"#))]).unwrap();
        for (n, deck) in [("n1", "dk"), ("n2", "dk2")] {
            s.srs_put("notes", n, &[("note_type_id", t("nt")), ("deck_id", t(deck)), ("fields", t(r#"["x","y"]"#))]).unwrap();
            for ord in 0..2 {
                let id = classic_card_id(n, ord);
                s.srs_put("cards", &id, &[("note_id", t(n)), ("deck_id", t(deck)), ("ord", Value::Integer(ord))]).unwrap();
                ids.push(id);
            }
        }
    }
    full_round(&st, batch_rows);
    (st, ids)
}

#[derive(Debug, Clone)]
enum Op {
    Review { d: usize, card: usize, rating: i64, at_min: i64, tz: i64 },
    Undo { d: usize, card: usize },
    Suspend { d: usize, card: usize, on: bool },
    Session { a: usize, b: usize, cut: Option<u8> },
}

fn op_strategy(n: usize) -> impl Strategy<Value = Op> {
    prop_oneof![
        8 => (0..n, 0..4usize, 1..5i64, 0..60_000i64, prop::sample::select(vec![0i64, -480, 330])).prop_map(|(d, card, rating, at_min, tz)| Op::Review { d, card, rating, at_min, tz }),
        2 => (0..n, 0..4usize).prop_map(|(d, card)| Op::Undo { d, card }),
        1 => (0..n, 0..4usize, any::<bool>()).prop_map(|(d, card, on)| Op::Suspend { d, card, on }),
        4 => (0..n, 0..n, proptest::option::of(0..12u8)).prop_map(|(a, b, cut)| Op::Session { a, b, cut }),
    ]
}

fn apply(st: &[Mutex<Store>], ids: &[String], op: &Op, batch_rows: usize) {
    match op {
        Op::Review { d, card, rating, at_min, tz } => {
            let mut s = st[*d].lock().unwrap();
            replay::answer(&mut s, &ids[*card], Rating::from_i64(*rating).unwrap(), 1000, None, T0 + at_min * MIN, *tz).unwrap();
        }
        Op::Undo { d, card } => {
            let mut s = st[*d].lock().unwrap();
            replay::undo(&mut s, &ids[*card]).unwrap();
        }
        Op::Suspend { d, card, on } => {
            st[*d].lock().unwrap().srs_update("cards", &ids[*card], &[("suspended", Value::Integer(*on as i64))]).unwrap();
        }
        Op::Session { a, b, cut } => {
            session(st, *a, *b, cut.map(|c| c as usize), batch_rows);
        }
    }
}

fn assert_converged(st: &[Mutex<Store>]) -> String {
    let d0 = dump(&st[0]);
    for (i, s) in st.iter().enumerate().skip(1) {
        let d = dump(s);
        if d != d0 {
            let only = |a: &str, b: &str| a.lines().filter(|l| !b.lines().any(|m| m == *l)).collect::<Vec<_>>().join("\n");
            panic!("device {i} differs from device 0; only there:\n{}\nonly on 0:\n{}", only(&d, &d0), only(&d0, &d));
        }
    }
    d0
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 40, max_shrink_iters: 200, ..ProptestConfig::default() })]

    #[test]
    fn offline_reviews_on_several_devices_converge_to_identical_card_state(
        n in 2..4usize, batch_rows in 1..9usize, ops in prop::collection::vec(op_strategy(4), 1..50),
    ) {
        let (st, ids) = stores_with_cards(n, batch_rows);
        for op in &ops {
            let op = match op {
                Op::Review { d, card, rating, at_min, tz } => Op::Review { d: d % n, card: *card, rating: *rating, at_min: *at_min, tz: *tz },
                Op::Undo { d, card } => Op::Undo { d: d % n, card: *card },
                Op::Suspend { d, card, on } => Op::Suspend { d: d % n, card: *card, on: *on },
                Op::Session { a, b, cut } => Op::Session { a: a % n, b: b % n, cut: *cut },
            };
            apply(&st, &ids, &op, batch_rows);
        }
        full_round(&st, batch_rows);
        full_round(&st, batch_rows);
        let before = assert_converged(&st);
        // The cache really is the replay of the events: replaying changes nothing anywhere.
        for s in &st {
            let mut s = s.lock().unwrap();
            for id in &ids { replay::replay_card(&mut s, id).unwrap(); }
        }
        let after = assert_converged(&st);
        prop_assert_eq!(&before, &after);
        // No review was lost: every device holds every review event.
        let reviews = st.iter().map(|s| s.lock().unwrap().events_query(Some("review"), None, 10_000).unwrap().len()).collect::<Vec<_>>();
        prop_assert!(reviews.iter().all(|r| *r == reviews[0]));
        full_round(&st, batch_rows);
        prop_assert_eq!(before, assert_converged(&st));
    }
}

#[test]
fn two_devices_review_the_same_card_offline_and_both_reviews_count() {
    let (st, ids) = stores_with_cards(2, 500);
    let id = &ids[0];
    {
        let mut a = st[0].lock().unwrap();
        replay::answer(&mut a, id, Rating::Good, 1000, None, T0, 0).unwrap();
        replay::answer(&mut a, id, Rating::Good, 1000, None, T0 + 11 * MIN, 0).unwrap();
    }
    {
        let mut b = st[1].lock().unwrap();
        replay::answer(&mut b, id, Rating::Again, 1000, None, T0 + 5 * MIN, 0).unwrap();
    }
    full_round(&st, 500);
    assert_converged(&st);
    for s in &st {
        let s = s.lock().unwrap();
        let state = replay::card_state(&s, id).unwrap().unwrap();
        assert_eq!(state.reps, 3, "all three reviews replayed in time order");
    }
}

const WORDS: [&str; 5] = ["hablar", "hablaron", "hablé", "decir", "hablo"];

#[derive(Debug, Clone)]
enum WordOp {
    Add { d: usize, word: usize },
    /// `None`: the parent is taken away.
    Parent { d: usize, word: usize, parent: Option<usize> },
    Status { d: usize, word: usize, status: i64 },
    Review { d: usize, card: usize, at_min: i64 },
    /// `settle`: whether each side gets to bring its cards in line, or stops before that.
    Session { a: usize, b: usize, cut: Option<u8>, settle: (bool, bool) },
}

fn word_op(n: usize) -> impl Strategy<Value = WordOp> {
    prop_oneof![
        4 => (0..n, 0..5usize).prop_map(|(d, word)| WordOp::Add { d, word }),
        4 => (0..n, 0..5usize, proptest::option::weighted(0.8, 0..5usize)).prop_map(|(d, word, parent)| WordOp::Parent { d, word, parent }),
        1 => (0..n, 0..5usize, prop::sample::select(vec![1i64, 3, 98, 99])).prop_map(|(d, word, status)| WordOp::Status { d, word, status }),
        6 => (0..n, 0..8usize, 0..60_000i64).prop_map(|(d, card, at_min)| WordOp::Review { d, card, at_min }),
        4 => (0..n, 0..n, proptest::option::of(0..12u8), any::<(bool, bool)>()).prop_map(|(a, b, cut, settle)| WordOp::Session { a, b, cut, settle }),
    ]
}

fn word(s: &mut Store, i: usize, status: Option<i64>) -> String {
    let p = TermPatch { status, ..Default::default() };
    s.save_term("es", WORDS[i], WORDS[i], 1, &p).unwrap().id
}

fn strings(s: &Store, sql: &str) -> Vec<String> {
    let mut stmt = s.read_conn().prepare(sql).unwrap();
    stmt.query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect()
}

fn apply_word_op(st: &[Mutex<Store>], op: &WordOp, batch_rows: usize) {
    match *op {
        WordOp::Add { d, word: w } => {
            let s = &mut st[d].lock().unwrap();
            let id = word(s, w, None);
            concept::add_term(s, &id, false, &NoDictionary).unwrap();
        }
        WordOp::Parent { d, word: w, parent } => {
            let s = &mut st[d].lock().unwrap();
            let id = word(s, w, None);
            let parents: Vec<String> = parent.filter(|p| *p != w).map(|p| word(s, p, None)).into_iter().collect();
            s.set_term_parents(&id, &parents).unwrap();
            link::parents_changed(s, &id, &NoDictionary).unwrap();
        }
        WordOp::Status { d, word: w, status } => {
            let s = &mut st[d].lock().unwrap();
            let id = word(s, w, Some(status));
            concept::handle_status_change(s, &id, status, &NoDictionary).unwrap();
        }
        WordOp::Review { d, card, at_min } => {
            let s = &mut st[d].lock().unwrap();
            let cards = strings(s, "SELECT id FROM cards WHERE deleted = 0 ORDER BY id");
            if !cards.is_empty() {
                concept::answer_card(s, &cards[card % cards.len()], Rating::Good, 500, None, T0 + at_min * MIN, 0).unwrap();
            }
        }
        WordOp::Session { a, b, cut, settle } => {
            session(st, a, b, cut.map(|c| c as usize), batch_rows);
            for (d, run) in [(a, settle.0), (b, settle.1)] {
                if run {
                    link::follow_parents(&mut st[d].lock().unwrap()).unwrap();
                }
            }
        }
    }
}

/// Every pair syncs and settles, both sides on their own.
fn settle_round(st: &[Mutex<Store>], batch_rows: usize) -> usize {
    let mut moved = 0;
    for a in 0..st.len() {
        for b in 0..st.len() {
            if a != b {
                assert!(session(st, a, b, None, batch_rows));
                for d in [a, b] {
                    moved += link::follow_parents(&mut st[d].lock().unwrap()).unwrap();
                }
            }
        }
    }
    moved
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 60, max_shrink_iters: 400, ..ProptestConfig::default() })]

    /// SPEC §11.4: words get cards and dictionary forms on several devices that don't know of each other's changes. They
    /// end with the same cards, no answer is lost, no card is left behind by its word, and settling comes to rest.
    #[test]
    fn cards_follow_their_words_on_every_device_and_come_to_rest(
        n in 2..4usize, batch_rows in 1..9usize, ops in prop::collection::vec(word_op(3), 1..40),
    ) {
        let st: Vec<Mutex<Store>> = (0..n).map(|_| Mutex::new(alst_srs::open_in_memory().unwrap())).collect();
        for op in &ops {
            let op = match op.clone() {
                WordOp::Add { d, word } => WordOp::Add { d: d % n, word },
                WordOp::Parent { d, word, parent } => WordOp::Parent { d: d % n, word, parent },
                WordOp::Status { d, word, status } => WordOp::Status { d: d % n, word, status },
                WordOp::Review { d, card, at_min } => WordOp::Review { d: d % n, card, at_min },
                WordOp::Session { a, b, cut, settle } => WordOp::Session { a: a % n, b: b % n, cut, settle },
            };
            apply_word_op(&st, &op, batch_rows);
        }
        let mut rounds = 0;
        while settle_round(&st, batch_rows) > 0 {
            rounds += 1;
            prop_assert!(rounds < 6, "the devices keep moving cards");
        }
        full_round(&st, batch_rows);
        let end = assert_converged(&st);
        prop_assert_eq!(settle_round(&st, batch_rows), 0);
        prop_assert_eq!(&end, &assert_converged(&st), "more syncs change nothing");

        let s = st[0].lock().unwrap();
        // Every answer counts for a card that is still in use.
        let cards = strings(&s, "SELECT id FROM cards WHERE deleted = 0");
        let mut counted = std::collections::HashSet::new();
        for c in &cards {
            counted.extend(replay::history(&s, c).unwrap().into_iter().map(|e| e.id));
        }
        let lost: Vec<String> = strings(&s, "SELECT id FROM events WHERE type = 'review'").into_iter().filter(|e| !counted.contains(e)).collect();
        prop_assert!(lost.is_empty(), "answers no card counts: {:?}", lost);
        let left = strings(&s, "SELECT k.key FROM cards c JOIN concepts k ON k.id = c.concept_id JOIN terms t ON t.text_lc = k.key AND t.concept_id != k.id
            WHERE c.deleted = 0 AND NOT EXISTS (SELECT 1 FROM terms l WHERE l.concept_id = k.id AND l.status != 0)");
        prop_assert!(left.is_empty(), "cards without their word: {:?}", left);
    }
}

/// SPEC §9.10: one device marks a word known, which suspends its card; the other was learning it meanwhile. The word is being
/// learned on both, so its card is in review on both.
#[test]
fn a_card_comes_back_when_its_word_turns_out_to_be_learned_elsewhere() {
    let st: Vec<Mutex<Store>> = (0..2).map(|_| Mutex::new(Store::open_in_memory().unwrap())).collect();
    let rounds = || {
        for _ in 0..2 {
            assert!(session(&st, 0, 1, None, 500) && session(&st, 1, 0, None, 500));
            for s in &st {
                concept::release_learned(&mut s.lock().unwrap()).unwrap();
            }
        }
    };
    let status = |d: usize, to: i64| {
        let mut s = st[d].lock().unwrap();
        let id = s.save_term("es", "casa", "casa", 1, &TermPatch { status: Some(to), translation: Some("house".into()), ..Default::default() }).unwrap().id;
        concept::handle_status_change(&mut s, &id, to, &NoDictionary).unwrap();
        id
    };
    let id = status(0, 1);
    let card = concept::add_term(&mut st[0].lock().unwrap(), &id, false, &NoDictionary).unwrap().remove(0);
    status(0, 0);
    rounds();
    status(0, 2); // the phone, on its own
    {
        let mut mac = st[1].lock().unwrap();
        let made = mac.mark_new_terms("es", &[("casa".into(), "casa".into(), 1)], 99, alst_core::MarkLog::Batch("sweep")).unwrap();
        assert_eq!(made.count, 1);
        concept::handle_status_change(&mut mac, &id, 99, &NoDictionary).unwrap();
    }
    let suspended = |d: usize| -> i64 { st[d].lock().unwrap().read_conn().query_row("SELECT suspended FROM cards WHERE id = ?1", [&card], |r| r.get(0)).unwrap() };
    assert_eq!(suspended(1), 2);
    rounds();
    let now = |d: usize| st[d].lock().unwrap().get_term(&id).unwrap().status;
    assert_eq!([0, 1].map(|d| (now(d), suspended(d))), [(2, 0); 2]);
    rounds();
    let still = dump(&st[0]);
    assert_eq!(dump(&st[1]), still);
    rounds();
    assert_eq!((dump(&st[0]), dump(&st[1])), (still.clone(), still));
    // By hand: known means suspended, here too.
    status(0, 99);
    rounds();
    assert_eq!([suspended(0), suspended(1)], [2, 2]);
}
