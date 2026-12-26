//! SPEC §9.10: many words marked at once on a device that didn't know what another had done to them.

use alst_core::{MarkLog, NewWord, Store, TermPatch, store::term_id};
use alst_sync::proto::mem;
use alst_sync::session::{Role, SessionConfig, run};
use proptest::prelude::*;
use std::sync::Mutex;

type Dev = Mutex<Store>;

fn devices(n: usize) -> Vec<Dev> {
    (0..n).map(|_| Mutex::new(Store::open_in_memory().unwrap())).collect()
}

fn sync(a: &Dev, b: &Dev, batch_rows: usize, cut: Option<usize>) {
    let (mut ta, mut tb) = mem::pair(cut, None);
    let mut cfg = SessionConfig::new("dev");
    cfg.batch_rows = batch_rows;
    std::thread::scope(|sc| {
        // Each end drops its transport when it is done, so that a cut-off session ends on both sides.
        let ha = sc.spawn(|| { let r = run(a, &mut ta, Role::Initiator, &cfg).is_ok(); drop(ta); r });
        let hb = sc.spawn(|| { let r = run(b, &mut tb, Role::Responder, &cfg).is_ok(); drop(tb); r });
        assert!((ha.join().unwrap() & hb.join().unwrap()) || cut.is_some());
    });
}

fn all(st: &[Dev], batch_rows: usize) {
    for _ in 0..2 {
        for a in 0..st.len() {
            for b in 0..st.len() {
                if a != b {
                    sync(&st[a], &st[b], batch_rows, None);
                }
            }
        }
    }
}

fn dump(s: &Dev) -> String {
    let s = s.lock().unwrap();
    let mut out = String::new();
    for (t, order) in [("terms", "id"), ("term_parents", "id"), ("_changes", "tbl, row_id, col"), ("events", "id")] {
        let mut stmt = s.local_conn().prepare(&format!("SELECT * FROM {t} ORDER BY {order}")).unwrap();
        let n = stmt.column_count();
        let mut rows = stmt.query([]).unwrap();
        while let Some(r) = rows.next().unwrap() {
            out.push_str(t);
            (0..n).for_each(|i| out.push_str(&format!("|{:?}", r.get_ref(i).unwrap())));
            out.push('\n');
        }
    }
    out
}

/// Sync everything, check that all devices agree and that syncing again changes nothing.
fn settle(st: &[Dev]) {
    all(st, 7);
    let first = dump(&st[0]);
    st.iter().enumerate().skip(1).for_each(|(i, s)| assert_eq!(dump(s), first, "device {i}"));
    all(st, 500);
    st.iter().for_each(|s| assert_eq!(dump(s), first, "synced again"));
}

fn hand(s: &Dev, w: &str, status: i64) {
    s.lock().unwrap().save_term("es", w, w, 1, &TermPatch { status: Some(status), ..Default::default() }).unwrap();
}

fn translate(s: &Dev, w: &str, tr: &str) {
    s.lock().unwrap().save_term("es", w, w, 1, &TermPatch { translation: Some(tr.into()), ..Default::default() }).unwrap();
}

fn mark(s: &Dev, words: &[&str], log: MarkLog) -> u64 {
    let words: Vec<NewWord> = words.iter().map(|w| (w.to_string(), w.to_string(), 1)).collect();
    s.lock().unwrap().mark_new_terms("es", &words, 99, log).unwrap().stamp
}

fn sweep(s: &Dev, words: &[&str]) -> u64 {
    mark(s, words, MarkLog::Batch("sweep"))
}

fn undo(s: &Dev, stamp: u64) -> usize {
    s.lock().unwrap().undo_mark_new(stamp).unwrap()
}

/// The status of a word on every device, which must be the same; `None`: no such word.
fn status(st: &[Dev], w: &str) -> Option<i64> {
    let on = |s: &Dev| s.lock().unwrap().find_term("es", w).unwrap().map(|t| t.status);
    let first = on(&st[0]);
    st.iter().for_each(|s| assert_eq!(on(s), first, "{w}"));
    first
}

#[test]
fn a_sweep_keeps_what_an_unsynced_device_had_marked_and_undo_too() {
    for log in [MarkLog::Batch("sweep"), MarkLog::EachWord] {
        for undo_first in [false, true] {
            for n in [2, 3] {
                let st = devices(n);
                let (phone, mac) = (&st[0], &st[1]);
                hand(phone, "casa", 2);
                hand(phone, "perro", 1);
                translate(phone, "perro", "dog");
                hand(phone, "ser", 98);
                hand(phone, "saber", 99);
                translate(phone, "gato", "cat"); // New, with a translation
                std::thread::sleep(std::time::Duration::from_millis(2)); // or the phone's clock may be ahead
                let batch = mark(mac, &["casa", "perro", "ser", "saber", "gato", "nuevo"], log);
                if !undo_first {
                    settle(&st);
                    assert_eq!(["casa", "perro", "ser", "saber", "gato", "nuevo"].map(|w| status(&st, w)), [2, 1, 98, 99, 99, 99].map(Some));
                }
                assert_eq!(undo(mac, batch), if undo_first { 6 } else { 2 });
                settle(&st);
                assert_eq!(["casa", "perro", "ser", "saber", "gato", "nuevo"].map(|w| status(&st, w)), [Some(2), Some(1), Some(98), Some(99), Some(0), None]);
                for (w, tr) in [("perro", "dog"), ("gato", "cat")] {
                    assert!(st.iter().all(|s| s.lock().unwrap().find_term("es", w).unwrap().unwrap().translation.as_deref() == Some(tr)));
                }
            }
        }
    }
}

#[test]
fn a_status_given_after_the_batch_without_knowing_of_it_stays_whether_or_not_it_is_undone() {
    for undone in [false, true] {
        let st = devices(2);
        let batch = sweep(&st[1], &["casa", "perro"]);
        if undone {
            hand(&st[0], "perro", 4);
            assert_eq!(undo(&st[1], batch), 2);
        }
        hand(&st[0], "casa", 3);
        settle(&st);
        assert_eq!(status(&st, "casa"), Some(3));
        assert_eq!(status(&st, "perro"), if undone { Some(4) } else { Some(99) });
    }
}

#[test]
fn the_hand_wins_after_the_batch_also_on_a_third_device() {
    let st = devices(3);
    hand(&st[0], "casa", 2);
    let batch = sweep(&st[1], &["casa", "perro"]);
    sync(&st[1], &st[2], 500, None);
    hand(&st[2], "casa", 5); // sees 99, and says 5
    hand(&st[2], "perro", 0); // sees 99, and says New
    settle(&st);
    assert_eq!((status(&st, "casa"), status(&st, "perro")), (Some(5), Some(0)));
    hand(&st[0], "casa", 99);
    settle(&st);
    assert_eq!(undo(&st[1], batch), 0);
    settle(&st);
    assert_eq!((status(&st, "casa"), status(&st, "perro")), (Some(99), Some(0)));
}

#[test]
fn a_word_put_back_to_new_can_be_swept_again() {
    let st = devices(2);
    hand(&st[0], "casa", 2);
    settle(&st);
    hand(&st[1], "casa", 0);
    settle(&st);
    let batch = sweep(&st[0], &["casa"]);
    settle(&st);
    assert_eq!(status(&st, "casa"), Some(99));
    assert_eq!(undo(&st[0], batch), 1);
    settle(&st);
    assert_eq!(status(&st, "casa"), Some(0));
}

#[test]
fn undoing_one_of_two_sweeps_leaves_the_other() {
    for (first, second) in [(0, 1), (1, 0)] {
        for synced in [false, true] {
            let st = devices(3);
            let batches = [first, second].map(|d| (d, sweep(&st[d], &["casa", if d == 0 { "uno" } else { "dos" }])));
            if synced {
                settle(&st);
            }
            let (d, batch) = batches[1]; // the one whose clocks win
            undo(&st[d], batch);
            settle(&st);
            assert_eq!(status(&st, "casa"), Some(99));
            assert_eq!([status(&st, "uno"), status(&st, "dos")], if d == 0 { [None, Some(99)] } else { [Some(99), None] });
            let (d, batch) = batches[0];
            undo(&st[d], batch);
            settle(&st);
            assert_eq!(["casa", "uno", "dos"].map(|w| status(&st, w).unwrap_or(0)), [0, 0, 0]);
        }
    }
}

#[test]
fn undo_keeps_a_dictionary_form_that_another_device_linked_to() {
    let st = devices(2);
    hand(&st[0], "casas", 2);
    translate(&st[0], "casa", "");
    {
        let mut s = st[0].lock().unwrap();
        s.set_term_parents(&term_id("es", "casas"), &[term_id("es", "casa")]).unwrap();
    }
    let batch = sweep(&st[1], &["casa", "casas"]);
    undo(&st[1], batch);
    settle(&st);
    assert_eq!((status(&st, "casas"), status(&st, "casa")), (Some(2), Some(0)));
    assert!(st.iter().all(|s| s.lock().unwrap().find_term("es", "casas").unwrap().unwrap().parents.len() == 1));
}

#[test]
fn saving_a_word_without_a_status_does_not_take_one_away() {
    let st = devices(2);
    hand(&st[0], "casa", 2);
    std::thread::sleep(std::time::Duration::from_millis(2));
    translate(&st[1], "casa", "house");
    settle(&st);
    assert_eq!(status(&st, "casa"), Some(2));
}

#[derive(Debug, Clone)]
enum Op {
    Hand { d: usize, w: usize, to: usize },
    Translate { d: usize, w: usize },
    Link { d: usize, w: usize },
    Mark { d: usize, from: usize, n: usize, finish: bool },
    Undo { d: usize, nth: usize },
    Sync { a: usize, b: usize, cut: Option<usize> },
}

const WORDS: [&str; 6] = ["uno", "dos", "tres", "cuatro", "cinco", "seis"];

fn op() -> impl Strategy<Value = Op> {
    let (d, w) = (0..3usize, 0..6usize);
    prop_oneof![
        4 => (d.clone(), w.clone(), 0..5usize).prop_map(|(d, w, to)| Op::Hand { d, w, to }),
        1 => (d.clone(), w.clone()).prop_map(|(d, w)| Op::Translate { d, w }),
        1 => (d.clone(), w.clone()).prop_map(|(d, w)| Op::Link { d, w }),
        4 => (d.clone(), w, 1..6usize, any::<bool>()).prop_map(|(d, from, n, finish)| Op::Mark { d, from, n, finish }),
        3 => (d.clone(), 0..4usize).prop_map(|(d, nth)| Op::Undo { d, nth }),
        4 => (d.clone(), d, proptest::option::of(0..12usize)).prop_map(|(a, b, cut)| Op::Sync { a, b, cut }),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 80, max_shrink_iters: 400, ..ProptestConfig::default() })]

    /// Whatever two or three devices do and in whatever order they sync: they agree, and a word whose newest status given by
    /// hand isn't New has that status.
    #[test]
    fn bulk_writes_converge_and_never_beat_a_status_given_by_hand(n in 2..4usize, rows in 1..9usize, ops in prop::collection::vec(op(), 1..50)) {
        let st = devices(n);
        let mut batches: Vec<Vec<u64>> = vec![vec![]; n];
        for op in &ops {
            match *op {
                Op::Hand { d, w, to } => hand(&st[d % n], WORDS[w], [0, 1, 3, 98, 99][to]),
                Op::Translate { d, w } => translate(&st[d % n], WORDS[w], &format!("t{d}")),
                Op::Link { d, w } => {
                    let mut s = st[d % n].lock().unwrap();
                    let ids = [WORDS[w], WORDS[(w + 1) % 6]].map(|w| s.find_term("es", w).unwrap().map(|t| t.id));
                    if let [Some(a), Some(b)] = ids {
                        let had = !s.get_term(&a).unwrap().parents.is_empty();
                        s.set_term_parents(&a, if had { &[] } else { std::slice::from_ref(&b) }).unwrap();
                    }
                }
                Op::Mark { d, from, n: many, finish } => {
                    let words: Vec<&str> = (from..from + many).map(|i| WORDS[i % 6]).collect();
                    let stamp = mark(&st[d % n], &words, if finish { MarkLog::EachWord } else { MarkLog::Batch("list") });
                    batches[d % n].push(stamp);
                }
                Op::Undo { d, nth } => {
                    if let Some(b) = batches[d % n].iter().rev().nth(nth) {
                        undo(&st[d % n], *b);
                    }
                }
                Op::Sync { a, b, cut } => if a % n != b % n { sync(&st[a % n], &st[b % n], rows, cut) },
            }
        }
        // Two copies can't be made of a memory store, so the last round alone shows that the order doesn't matter: it is
        // checked against the events, which say nothing of the order.
        settle(&st);
        let s = st[0].lock().unwrap();
        for w in WORDS {
            let hand: Option<i64> = s.local_conn().query_row(
                "SELECT json_extract(e.payload, '$.to') FROM events e WHERE e.type = 'term.status' AND e.subject_id = ?1
                 AND NOT EXISTS (SELECT 1 FROM events b WHERE b.type = 'terms.bulk' AND b.hlc = e.hlc AND b.site_id = e.site_id)
                 ORDER BY hlc DESC, site_id DESC LIMIT 1", [term_id("es", w)], |r| r.get(0)).ok();
            let now = s.find_term("es", w).unwrap().map(|t| t.status);
            // The newest write, if it was to this word alone. (A word saved as New has no event.)
            let last: Option<i64> = s.local_conn().query_row(
                "SELECT CAST(c.value AS INTEGER) FROM _changes c WHERE c.tbl = 'terms' AND c.row_id = ?1 AND c.col = 'status'
                 AND NOT EXISTS (SELECT 1 FROM _changes m WHERE m.tbl = 'terms' AND m.row_id = c.row_id AND m.col = 'created_at' AND m.hlc = c.hlc AND m.site_id = c.site_id AND c.value = '0')
                 AND NOT EXISTS (SELECT 1 FROM events b WHERE b.type = 'terms.bulk' AND b.hlc = c.hlc AND b.site_id = c.site_id)", [term_id("es", w)], |r| r.get(0)).ok();
            match last.or(hand.filter(|to| *to != 0)) {
                Some(to) => prop_assert_eq!(now, Some(to), "{}", w),
                _ => prop_assert!(matches!(now, None | Some(0 | 99)), "{} {:?}", w, now),
            }
        }
    }
}
