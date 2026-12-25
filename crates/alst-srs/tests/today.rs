//! What Home is told about a language (SPEC §3.2).
mod common;

use alst_core::{NewPart, NewWork, Place, Store};
use alst_srs::today::{Overview, overview};
use common::{DAY, HOUR};
use serde_json::{Value, json};
use std::time::Instant;

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64
}

fn part(words: i64, cues: Option<&str>) -> NewPart {
    NewPart {
        title: None,
        text: "palabra ".repeat(words as usize),
        word_count: words,
        media_hash: cues.map(|_| "f".repeat(64)),
        timing: cues.map(Into::into),
    }
}

fn work(s: &mut Store, title: &str, parts: Vec<NewPart>) -> (String, Vec<String>) {
    let w = s.create_work(NewWork { parts, ..NewWork::text("es", title, "") }).unwrap();
    let ids = s.list_parts(&w.id).unwrap().into_iter().map(|p| p.id).collect();
    (w.id, ids)
}

/// An event `days` days ago at the same time of day.
fn event(s: &Store, ty: &str, days: i64, language: Option<&str>, subject: &str, payload: Value) -> String {
    let id = alst_core::store::new_id();
    let hlc = (now() - days * DAY) << 16;
    s.local_conn()
        .execute(
            "INSERT INTO events (id, hlc, site_id, type, language, subject_id, payload) VALUES (?1, ?2, 'x', ?3, ?4, ?5, ?6)",
            rusqlite::params![id, hlc, ty, language, subject, payload.to_string()],
        )
        .unwrap();
    id
}

fn look(s: &Store) -> Overview {
    overview(s, "es", now(), 0).unwrap()
}

#[test]
fn an_empty_library_has_an_empty_overview() {
    let o = look(&alst_srs::open_in_memory().unwrap());
    assert!(o.works.is_empty());
    assert_eq!(o.week, vec![0.0; 7]);
    assert!(!o.words_per_minute.own && !o.seconds_per_card.own);
}

#[test]
fn a_work_is_where_the_learner_left_it() {
    let mut s = alst_srs::open_in_memory().unwrap();
    let (id, parts) = work(&mut s, "Libro", vec![part(100, None), part(200, None), part(50, None)]);
    let w = look(&s).works.remove(0);
    assert_eq!((w.part_id, w.words, w.words_before, w.read_at), (parts[0].clone(), 350, 0, None));

    s.save_position(&Place { part_id: parts[1].clone(), offset: 800, ..Default::default() }).unwrap();
    let w = look(&s).works.remove(0);
    assert_eq!((w.part_id.clone(), w.part_index, w.words_before, w.finished), (parts[1].clone(), 1, 200, false));
    assert!(w.read_at.is_some());

    s.save_position(&Place { part_id: parts[2].clone(), finished: true, ..Default::default() }).unwrap();
    assert!(look(&s).works[0].finished);

    s.delete_work(&id).unwrap();
    assert!(look(&s).works.is_empty(), "a deleted work, whose parts are not marked, is gone");
}

#[test]
fn recordings_say_where_they_go_on_and_how_much_is_left() {
    let mut s = alst_srs::open_in_memory().unwrap();
    let cues = r#"{"v":1,"cues":[{"start":60000,"end":65000,"a":0,"b":5},{"start":65000,"end":180000,"a":6,"b":9}]}"#;
    let (_, parts) = work(&mut s, "Podcast", vec![part(40, Some(cues))]);
    let w = look(&s).works.remove(0);
    assert_eq!((w.media, w.timed, w.media_ms, w.media_left_ms), (true, true, Some(60_000), Some(120_000)));
    s.save_position(&Place { part_id: parts[0].clone(), offset: 10, media_ms: Some(170_000), ..Default::default() }).unwrap();
    let w = look(&s).works.remove(0);
    assert_eq!((w.media_ms, w.media_left_ms), (Some(170_000), Some(10_000)));

    // Sound without a text: its length isn't known.
    let bare = NewPart { timing: None, ..part(0, Some("")) };
    work(&mut s, "Solo audio", vec![bare]);
    let w = look(&s).works.into_iter().find(|w| w.title == "Solo audio").unwrap();
    assert_eq!((w.media, w.timed, w.words, w.media_left_ms), (true, false, 0, None));
}

#[test]
fn the_week_adds_up_what_was_recorded() {
    let mut s = alst_srs::open_in_memory().unwrap();
    let cues = r#"{"v":1,"cues":[{"start":0,"end":5000,"a":0,"b":5}]}"#;
    let (id, parts) = work(&mut s, "Podcast", vec![part(300, Some(cues))]);
    // Read along with the recording: the time counts once.
    event(&s, "media.listen", 0, Some("es"), &parts[0], json!({"seconds": 200}));
    event(&s, "media.listen", 0, Some("es"), &parts[0], json!({"seconds": 100}));
    event(&s, "part.read", 0, Some("es"), &parts[0], json!({"words_read": 300, "duration_ms": 240_000}));
    // Left open for hours: no more than slow reading takes.
    event(&s, "part.read", 2, Some("es"), "book", json!({"words_read": 150, "duration_ms": 9 * HOUR}));
    // Reviews: a card left open, one undone, one of a deck without a language, one of another language.
    event(&s, "review", 0, Some("es"), "c1", json!({"duration_ms": 10_000}));
    event(&s, "review", 0, Some("es"), "c2", json!({"duration_ms": HOUR}));
    let undone = event(&s, "review", 0, Some("es"), "c3", json!({"duration_ms": 10_000}));
    event(&s, "review.undo", 0, None, "c3", json!({"review_id": undone}));
    event(&s, "review", 0, None, "c4", json!({"duration_ms": 5_000}));
    event(&s, "review", 0, Some("ja"), "c5", json!({"duration_ms": 5_000}));
    // Imported history keeps its own time.
    event(&s, "review", 0, Some("es"), "c6", json!({"duration_ms": 7_000, "at": now() - 3 * DAY}));
    event(&s, "review", 0, Some("es"), "c6", json!({"duration_ms": 7_000, "at": now() - 300 * DAY}));
    // A tool's exercise.
    event(&s, "module.practice/shadow", 0, Some("es"), "", json!({"ms": 6_000}));
    event(&s, "module.practice/pairs", 6, Some("es"), "", json!({"ms": 4_000}));
    event(&s, "media.listen", 7, Some("es"), &parts[0], json!({"seconds": 999}));

    let o = look(&s);
    assert_eq!(o.week, vec![4.0, 0.0, 0.0, 7.0, 600.0, 0.0, 300.0 + 10.0 + 60.0 + 5.0 + 6.0]);
    assert_eq!((o.reviews, o.shadowed), (3, 1));
    assert_eq!(o.listened.get(&id), Some(&300.0));
}

#[test]
fn a_day_starts_when_the_decks_day_does() {
    let mut s = alst_srs::open_in_memory().unwrap();
    let at = now();
    s.emit_event("module.practice/shadow", Some("es"), None, &json!({"ms": 1000})).unwrap();
    let day = overview(&s, "es", at, 0).unwrap().day;
    // The offset that makes it 3:30 now: still the day before for a day that starts at 4, today for one that starts at 3.
    let minutes = at.rem_euclid(DAY) / 60_000;
    let tz = 210 - minutes;
    let four = overview(&s, "es", at, tz).unwrap().day;
    s.srs_put("deck_configs", "early", &[("name", common::t("early")), ("day_starts_hour", common::i(3))]).unwrap();
    common::deck(&mut s, "d", "D", "classic", "early");
    assert_eq!(overview(&s, "es", at, tz).unwrap().day, four + 1);
    assert!((four - day).abs() <= 1);
}

#[test]
fn estimates_are_the_learners_own_once_there_are_enough() {
    let s = alst_srs::open_in_memory().unwrap();
    let read = |words: i64, minutes: i64| event(&s, "part.read", 1, Some("es"), "p", json!({"words_read": words, "duration_ms": minutes * 60_000}));
    read(1000, 10);
    read(1200, 10);
    read(1000, 600); // left open
    read(1000, 1); // paged through
    read(10, 1);
    assert!(!look(&s).words_per_minute.own);
    read(900, 10);
    let pace = look(&s).words_per_minute;
    assert!(pace.own);
    assert_eq!(pace.value, 100.0);

    for _ in 0..19 {
        event(&s, "review", 1, Some("es"), "c", json!({"duration_ms": 8_000}));
    }
    assert!(!look(&s).seconds_per_card.own);
    event(&s, "review", 1, Some("es"), "c", json!({"duration_ms": 8_000}));
    assert_eq!(look(&s).seconds_per_card.value, 8.0);
}

/// `ALST_HOME_DB=<new file> cargo test --release -p alst-srs --test today -- --ignored --nocapture`: 300 works, 5,000 parts.
#[test]
#[ignore = "measures"]
fn large_library() {
    let path = std::path::PathBuf::from(std::env::var("ALST_HOME_DB").expect("ALST_HOME_DB"));
    let time = |what: &str, s: &Store| {
        let t = Instant::now();
        let n = overview(s, "es", now(), 0).unwrap().works.len();
        let all = t.elapsed();
        let t = Instant::now();
        alst_srs::sched::due_count(s.read_conn(), "es", now(), 0).unwrap();
        let due = t.elapsed();
        let t = Instant::now();
        alst_srs::today::works(s, "es").unwrap();
        println!("{what}: overview of {n} works {all:.1?}, due count {due:.1?}, works for the Library {:.1?}", t.elapsed());
    };
    if !path.exists() {
        let mut s = Store::open(&path).unwrap();
        for w in 0..300 {
            let audio = w % 3 == 0;
            let parts = (0..if w % 10 == 0 { 122 } else { 5 })
                .map(|i| {
                    let cues: Vec<_> = (0..150).map(|c| json!({"start": c * 4000, "end": c * 4000 + 3900, "a": c * 40, "b": c * 40 + 39})).collect();
                    let timing = json!({"v": 1, "cues": cues}).to_string();
                    NewPart { title: Some(format!("Capítulo {}", i + 1)), ..part(1000, audio.then_some(timing.as_str())) }
                })
                .collect();
            let kind = if audio { "audio" } else { "epub" };
            let w = s.create_work(NewWork { kind: kind.into(), parts, ..NewWork::text("es", &format!("Obra número {w}"), "") }).unwrap();
            let first = s.list_parts(&w.id).unwrap().remove(1).id;
            if w.title.ends_with(['1', '2', '3', '4', '5']) {
                s.save_position(&Place { part_id: first, offset: 3000, ..Default::default() }).unwrap();
            }
        }
        common::config(&mut s, "cfg", 20, 200, true);
        common::deck(&mut s, "deck", "Deck", "classic", "cfg");
        common::note_type(&mut s);
        for i in 0..5000 {
            common::note(&mut s, &format!("n{i}"), "deck", 1);
        }
        for i in 0..30_000 {
            event(&s, if i % 3 == 0 { "review" } else { "term.status" }, i / 100, Some("es"), "c", json!({"duration_ms": 9000, "before": {"queue": "review"}}));
        }
    }
    let s = Store::open(&path).unwrap();
    time("first", &s);
    time("again", &s);
}
