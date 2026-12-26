//! What the app asks again and again (the due badge, Home, saving a word, after a sync) must not read all words once per card. The steps
//! SQLite takes are counted, which doesn't depend on the machine, on databases that never ran ANALYZE, like the app's.
mod common;

use alst_core::store::{MarkLog, NewWord, TermPatch, term_id};
use alst_core::Store;
use alst_srs::concept::{self, held_words};
use alst_srs::link::{self, NoDictionary};
use alst_srs::pool::{self, SimpleSegmenter};
use alst_srs::{sched, today};
use rusqlite::trace::{TraceEvent, TraceEventCodes};
use rusqlite::{StatementStatus, params};
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

type Stat = (i64, i32, i64, Duration); // steps, last value of the statement's counter, runs, time
thread_local!(static COST: RefCell<HashMap<String, Stat>> = RefCell::default());

fn note_cost(e: TraceEvent<'_>) {
    let TraceEvent::Profile(stmt, time) = e else { return };
    let now = stmt.get_status(StatementStatus::VmStep);
    COST.with_borrow_mut(|m| {
        let s = m.entry(stmt.sql().into_owned()).or_default();
        s.0 += i64::from(if now >= s.1 { now - s.1 } else { now }); // the counter goes on when a statement is used again
        (s.1, s.2, s.3) = (now, s.2 + 1, s.3 + time);
    });
}

/// The steps `f` takes, and its statements by steps.
fn cost(s: &mut Store, f: impl FnOnce(&mut Store)) -> (i64, Vec<(String, Stat)>) {
    s.local_conn().flush_prepared_statement_cache(); // their counters go on from before
    COST.take();
    s.local_conn().trace_v2(TraceEventCodes::SQLITE_TRACE_PROFILE, Some(note_cost));
    f(s);
    s.local_conn().trace_v2(TraceEventCodes::empty(), None);
    let mut all: Vec<_> = COST.take().into_iter().collect();
    all.sort_by_key(|(_, s)| -s.0);
    (all.iter().map(|(_, s)| s.0).sum(), all)
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64
}

/// Words with a card: `learned` have a meaning, `held` have none, `strays` lost their word. `log` answers were given, over two years, and a
/// tenth as many cards moved to another word's, a tenth as many words are recorded as a form of another.
#[derive(Clone, Copy)]
struct Size {
    known: usize,
    learned: usize,
    held: usize,
    strays: usize,
    log: usize,
}

fn fill(s: &mut Store, size: Size) {
    alst_srs::attach(s);
    let known: Vec<NewWord> = (0..size.known).map(|i| (format!("palabra{i}"), format!("palabra{i}"), 1)).collect();
    s.mark_new_terms("es", &known, 99, MarkLog::Batch("test")).unwrap();
    let carded = size.learned + size.held + size.strays;
    let words: Vec<NewWord> = (0..carded).flat_map(|i| [format!("carta{i}"), format!("cartas{i}")]).map(|w| (w.clone(), w, 1)).collect();
    s.mark_new_terms("es", &words, 3, MarkLog::EachWord).unwrap();
    let deck = concept::ensure_deck(s, "es", concept::DeckKind::Concept).unwrap();
    for i in 0..carded {
        let cid = s.ensure_concept("es", "lexeme", &format!("carta{i}")).unwrap();
        s.srs_put("cards", &format!("card{i}"), &[("concept_id", common::t(&cid)), ("deck_id", common::t(&deck)), ("direction", common::t("recognition"))]).unwrap();
        for w in [format!("carta{i}"), format!("cartas{i}")] {
            let (meaning, lost) = (i < size.learned, i >= size.learned + size.held);
            // Written straight to the row: only the reading is of interest here.
            s.local_conn()
                .execute(
                    "UPDATE terms SET concept_id = ?2, translation = ?3, deleted = ?4 WHERE id = ?1",
                    params![term_id("es", &w), cid, meaning.then_some("card"), lost],
                )
                .unwrap();
        }
    }
    let event = |id: String, days: usize, ty: &str, card: usize, payload: serde_json::Value| {
        s.local_conn()
            .execute(
                "INSERT INTO events (id, hlc, site_id, type, language, subject_type, subject_id, payload) VALUES (?1, ?2, 'x', ?3, 'es', 'card', ?4, ?5)",
                params![id, (now() - days as i64 * common::DAY) << 16, ty, format!("card{card}"), payload.to_string()],
            )
            .unwrap();
    };
    s.local_conn().execute_batch("BEGIN").unwrap();
    for i in 0..size.log {
        event(format!("r{i}"), i * 730 / size.log, "review", i % carded, serde_json::json!({"rating": 3, "at": now() - (i * 730 / size.log) as i64 * common::DAY, "duration_ms": 9000, "before": {"queue": "review"}}));
        if i % 10 == 0 {
            event(format!("m{i}"), 100, "review.merge", i / 10 % carded, serde_json::json!({"from": format!("card{}", (i / 10 + 1) % carded)}));
        }
    }
    s.local_conn().execute_batch("COMMIT").unwrap();
    for i in 0..(size.log / 10).min(size.learned) {
        s.set_term_parents(&term_id("es", &format!("cartas{i}")), &[term_id("es", &format!("carta{i}"))]).unwrap();
    }
}

fn used<T>(_: T) {}

/// What the app does all the time, by name.
type Act = fn(&mut Store);
const ACTS: [(&str, Act); 9] = [
    ("due count", |s| used(sched::due_count(s.read_conn(), "es", now(), 0).unwrap())),
    ("overview", |s| used(today::overview(s, "es", now(), 0).unwrap())),
    ("open Review", |s| used(pool::refresh_language(s, "es", &SimpleSegmenter).unwrap())),
    ("words without a meaning", |s| used(held_words(s.read_conn()).unwrap())),
    ("after a sync: parents", |s| used(link::follow_parents(s).unwrap())),
    ("after a sync: release", |s| used(concept::release_learned(s).unwrap())),
    ("words that could get cards", |s| used(concept::learning_terms_without_cards(s, "es").unwrap())),
    ("open and save a word", |s| {
        let t = s.find_term("es", "carta0").unwrap().unwrap();
        let to = if t.status == 3 { 4 } else { 3 };
        let form = link::Form { text: t.text, key: t.text_lc, word_count: 1 };
        link::save_word(s, "es", &form, &TermPatch { status: Some(to), ..Default::default() }, &Default::default(), &NoDictionary).unwrap();
        concept::handle_status_change(s, &t.id, to, &NoDictionary).unwrap();
    }),
    ("add to review", |s| used(link::concept_for_term(s, &term_id("es", "carta1"), &NoDictionary).unwrap())),
];

/// `ALST_LARGE="held" cargo test --release -p alst-srs --test large -- --ignored --nocapture`; `ALST_PLANS=1` shows the costly statements.
#[test]
#[ignore = "measures"]
fn sixty_thousand_words() {
    for held in std::env::var("ALST_LARGE").unwrap_or("300,5000".into()).split(',').map(|n| n.parse().unwrap()) {
        let mut s = Store::open_in_memory().unwrap();
        fill(&mut s, Size { known: 60_000 - 2 * (held + 1100), learned: 1000, held, strays: 100, log: 30_000 });
        println!("{held} words without a meaning:");
        for (name, act) in ACTS {
            let t = Instant::now();
            act(&mut s);
            let first = t.elapsed();
            let (steps, by) = cost(&mut s, act);
            println!("  {name}: {first:.1?}, {steps} steps");
            if std::env::var_os("ALST_PLANS").is_some() {
                for (sql, st) in by.iter().take(3).filter(|x| x.1.0 > 20_000) {
                    println!("      {} steps, {} times, {:.1?}: {}", st.0, st.2, st.3, sql.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect::<String>());
                }
            }
        }
    }
}

/// Each word without a meaning, each card and each answer may add some steps, but not one for every word there is.
#[test]
fn nothing_the_app_does_often_reads_all_words_for_each_card() {
    let mut costs = [2_000, 8_000].map(|known| {
        let mut s = Store::open_in_memory().unwrap();
        fill(&mut s, Size { known, learned: 60, held: 60, strays: 30, log: 600 });
        ACTS.map(|(_, act)| cost(&mut s, act))
    });
    for (i, (name, _)) in ACTS.iter().enumerate() {
        let [small, large] = [0, 1].map(|n| std::mem::take(&mut costs[n][i]));
        // Going through the words once is fine: about 20 steps each.
        assert!(large.0 - small.0 < 6_000 * 25, "{name}: {} steps with 2,000 words, {} with 8,000; most in {:?}", small.0, large.0, large.1.first());
    }
}

#[test]
fn nor_all_cards_or_answers_for_each_of_them() {
    let mut costs = [1, 4].map(|n| {
        let mut s = Store::open_in_memory().unwrap();
        fill(&mut s, Size { known: 0, learned: 100 * n, held: 100 * n, strays: 25 * n, log: 1_000 * n });
        ACTS.map(|(_, act)| cost(&mut s, act))
    });
    for (i, (name, _)) in ACTS.iter().enumerate() {
        let [small, large] = [0, 1].map(|n| std::mem::take(&mut costs[n][i]));
        assert!(large.0 < small.0 * 6 + 20_000, "{name}: {} steps, and {} with four times as much; most in {:?}", small.0, large.0, large.1.first());
    }
}
