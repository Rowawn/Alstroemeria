//! Reading positions (SPEC §4.6), alone and between two devices in either order.

use alst_core::store::{NewPart, NewWork, TranscriptPart};
use alst_core::{Place, Store};
use std::time::Duration;

fn store() -> Store {
    Store::open_in_memory().unwrap()
}

/// Three parts of 10 words and 50 UTF-16 units each.
fn book(s: &mut Store) -> (String, Vec<String>) {
    let part = |n: usize| NewPart { title: Some(format!("Chapter {n}")), text: "año 😀".repeat(8) + "xx", word_count: 10, media_hash: None, timing: None };
    let w = s.create_work(NewWork { parts: vec![part(1), part(2), part(3)], ..NewWork::text("es", "Uno", "x") }).unwrap();
    let parts = s.list_parts(&w.id).unwrap().into_iter().map(|p| p.id).collect();
    (w.id, parts)
}

fn at(part: &str, offset: i64) -> Place {
    Place { part_id: part.into(), offset, ..Default::default() }
}

fn send(from: &Store, to: &mut Store) {
    let mut cursor = alst_core::sync::Cursor::new(to.vector().unwrap());
    loop {
        let batch = from.next_batch(&mut cursor, 500).unwrap();
        if batch.is_empty() {
            return;
        }
        to.apply(&batch).unwrap();
    }
}

fn changes(s: &Store) -> i64 {
    s.read_conn().query_row("SELECT count(*) FROM _changes WHERE tbl = 'reading_positions'", [], |r| r.get(0)).unwrap()
}

#[test]
fn a_place_is_kept_and_tells_how_far_the_work_is_read() {
    let mut s = store();
    let (w, p) = book(&mut s);
    assert!(s.reading_position(&w).unwrap().is_none());
    assert!(s.save_position(&at(&p[1], 25)).unwrap());
    let r = s.reading_position(&w).unwrap().unwrap();
    assert_eq!((r.part_id.as_str(), r.part_index, r.part_count, r.offset, r.finished), (p[1].as_str(), 1, 3, 25, false));
    assert_eq!(r.part_title.as_deref(), Some("Chapter 2"));
    assert!((r.progress - 0.5).abs() < 0.01, "{}", r.progress);
    // The same place again is no change to sync, and moving on replaces the old entries.
    let (before, n) = (s.vector().unwrap(), changes(&s));
    assert!(!s.save_position(&at(&p[1], 25)).unwrap());
    assert_eq!(s.vector().unwrap(), before);
    for offset in 26..46 {
        s.save_position(&at(&p[1], offset)).unwrap();
    }
    assert_eq!(changes(&s), n);
}

#[test]
fn finishing_a_part_moves_to_the_next_and_the_last_finishes_the_work() {
    let mut s = store();
    let (w, p) = book(&mut s);
    s.finish_position(&p[0]).unwrap();
    let r = s.reading_position(&w).unwrap().unwrap();
    assert_eq!((r.part_id.as_str(), r.offset, r.finished), (p[1].as_str(), 0, false));
    s.finish_position(&p[2]).unwrap();
    let r = s.reading_position(&w).unwrap().unwrap();
    assert_eq!((r.finished, r.progress), (true, 1.0));
    s.save_position(&at(&p[0], 5)).unwrap();
    assert!(!s.reading_position(&w).unwrap().unwrap().finished, "reading it again");
}

#[test]
fn the_latest_reading_wins_as_a_whole_in_either_order() {
    for a_first in [true, false] {
        let (mut a, mut b) = (store(), store());
        let (w, p) = book(&mut a);
        send(&a, &mut b);
        // Both offline: each has a first position of its own, and the later one was read on b.
        a.save_position(&Place { media_ms: Some(9000), finished: true, ..at(&p[2], 40) }).unwrap();
        std::thread::sleep(Duration::from_millis(3));
        b.save_position(&at(&p[0], 7)).unwrap();
        if a_first {
            send(&a, &mut b);
            send(&b, &mut a);
        } else {
            send(&b, &mut a);
            send(&a, &mut b);
        }
        let (ra, rb) = (a.reading_position(&w).unwrap().unwrap(), b.reading_position(&w).unwrap().unwrap());
        assert_eq!(ra, rb);
        assert_eq!((ra.part_id.as_str(), ra.offset, ra.media_ms, ra.finished), (p[0].as_str(), 7, None, false));
    }
}

#[test]
fn a_deleted_work_has_no_position_whichever_change_arrives_last() {
    for a_first in [true, false] {
        let (mut a, mut b) = (store(), store());
        let (w, p) = book(&mut a);
        a.save_position(&at(&p[0], 5)).unwrap();
        send(&a, &mut b);
        a.delete_work(&w).unwrap();
        assert!(!a.save_position(&at(&p[1], 5)).unwrap());
        b.save_position(&at(&p[1], 5)).unwrap();
        if a_first {
            send(&a, &mut b);
            send(&b, &mut a);
        } else {
            send(&b, &mut a);
            send(&a, &mut b);
        }
        for s in [&a, &b] {
            assert!(s.reading_positions().unwrap().is_empty() && s.reading_position(&w).unwrap().is_none());
        }
    }
}

#[test]
fn listening_goes_on_in_the_transcript_that_replaced_the_audio() {
    let mut s = store();
    let hash = "a".repeat(64);
    let audio = NewPart { title: None, text: String::new(), word_count: 0, media_hash: Some(hash.clone()), timing: None };
    let w = s.create_work(NewWork { parts: vec![audio], ..NewWork::text("es", "Uno", "x") }).unwrap();
    let part = s.list_parts(&w.id).unwrap()[0].id.clone();
    s.save_position(&Place { media_ms: Some(5500), ..at(&part, 0) }).unwrap();
    let chunk = |a: i64, b: i64| TranscriptPart {
        title: "T".into(),
        text: "uno dos".into(),
        word_count: 2,
        timing: serde_json::json!({ "cues": [{ "start": a, "end": a + 1000, "a": 0, "b": 3 }, { "start": a + 1000, "end": b, "a": 4, "b": 7 }] }).to_string(),
    };
    let ids = s.set_transcript(&w.id, &hash, &[chunk(0, 4000), chunk(4000, 9000)]).unwrap();
    let r = s.reading_position(&w.id).unwrap().unwrap();
    assert_eq!((r.part_id, r.offset, r.media_ms), (ids[1].clone(), 4, Some(5500)));
}

#[test]
fn the_list_is_latest_first() {
    let mut s = store();
    let (one, p) = book(&mut s);
    let (two, q) = book(&mut s);
    s.save_position(&at(&p[0], 1)).unwrap();
    std::thread::sleep(Duration::from_millis(3));
    s.save_position(&at(&q[0], 1)).unwrap();
    let ids = |s: &Store| s.reading_positions().unwrap().into_iter().map(|r| r.work_id).collect::<Vec<_>>();
    assert_eq!(ids(&s), [two.clone(), one.clone()]);
    std::thread::sleep(Duration::from_millis(3));
    s.save_position(&at(&p[0], 2)).unwrap();
    assert_eq!(ids(&s), [one, two]);
}
