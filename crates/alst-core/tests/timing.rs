//! "This line starts now" (SPEC §8.6): moving a line and every later one, alone and between two devices in either order.

use alst_core::store::{NewPart, NewWork, TranscriptPart};
use alst_core::{Store, TimingChange};
use serde_json::{Value, json};
use std::time::Duration;

const FILE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OTHER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn timing(cues: &[(i64, i64)]) -> String {
    // "uno" and a line break: 4 UTF-16 units a line.
    let cues: Vec<Value> = cues.iter().enumerate().map(|(i, (s, e))| json!({ "start": s, "end": e, "a": i * 4, "b": i * 4 + 3 })).collect();
    json!({ "v": 1, "cues": cues }).to_string()
}

fn part(title: &str, media: Option<&str>, cues: &[(i64, i64)]) -> NewPart {
    NewPart { title: Some(title.into()), text: vec!["uno"; cues.len()].join("\n"), word_count: cues.len() as i64, media_hash: media.map(Into::into), timing: Some(timing(cues)) }
}

/// Two parts of one file, then one of another file.
fn episode(s: &mut Store) -> Vec<String> {
    let parts = vec![
        part("0:01 – 0:09", Some(FILE), &[(1000, 3000), (4000, 6000), (6000, 9000)]),
        part("My title", Some(FILE), &[(10_000, 12_000), (13_000, 15_000)]),
        part("0:01 – 0:02", Some(OTHER), &[(1000, 2000)]),
    ];
    let w = s.create_work(NewWork { parts, ..NewWork::text("es", "Uno", "x") }).unwrap();
    s.list_parts(&w.id).unwrap().into_iter().map(|p| p.id).collect()
}

fn times(s: &Store, id: &str) -> Vec<(i64, i64)> {
    let t: Value = serde_json::from_str(&s.get_part(id).unwrap().timing.unwrap()).unwrap();
    t["cues"].as_array().unwrap().iter().map(|c| (c["start"].as_i64().unwrap(), c["end"].as_i64().unwrap())).collect()
}

fn all(s: &Store, parts: &[String]) -> Vec<Vec<(i64, i64)>> {
    parts.iter().map(|p| times(s, p)).collect()
}

/// Move the line, as a reader that shows the current times would.
fn starts(s: &mut Store, part: &str, cue: usize, now: i64) -> TimingChange {
    std::thread::sleep(Duration::from_millis(2));
    let seen = times(s, part)[cue].0;
    s.start_cue_at(part, cue, seen, now).unwrap()
}

fn send(from: &Store, to: &mut Store) {
    let mut cursor = alst_core::sync::Cursor::new(to.vector().unwrap());
    loop {
        let batch = from.next_batch(&mut cursor, 3).unwrap();
        if batch.is_empty() {
            return;
        }
        to.apply(&batch).unwrap();
    }
}

fn devices() -> (Store, Store, Vec<String>) {
    let (mut a, mut b) = (Store::open_in_memory().unwrap(), Store::open_in_memory().unwrap());
    let parts = episode(&mut a);
    send(&a, &mut b);
    (a, b, parts)
}

/// Lines never overlap, run backwards or start before the file.
fn sane(s: &Store, parts: &[String]) {
    let mut last = 0;
    for (start, end) in parts.iter().flat_map(|p| times(s, p)) {
        assert!(start >= last && end >= start, "{:?}", all(s, parts));
        last = end;
    }
}

#[test]
fn a_later_start_moves_this_line_and_all_later_ones_of_the_file() {
    let mut s = Store::open_in_memory().unwrap();
    let p = episode(&mut s);
    let twin = episode(&mut s); // another work with the same file
    let change = starts(&mut s, &p[0], 1, 6500);
    assert_eq!((change.by_ms, change.moved, change.squeezed), (2500, 4, 0));
    assert_eq!(times(&s, &p[0]), [(1000, 3000), (6500, 8500), (8500, 11_500)], "the first line stays");
    assert_eq!(times(&s, &p[1]), [(12_500, 14_500), (15_500, 17_500)]);
    assert_eq!(times(&s, &p[2]), [(1000, 2000)], "another file in the same work");
    assert_eq!(all(&s, &twin)[..2], [vec![(1000, 3000), (4000, 6000), (6000, 9000)], vec![(10_000, 12_000), (13_000, 15_000)]]);
    let titles: Vec<_> = p.iter().map(|p| s.get_part(p).unwrap().title.unwrap()).collect();
    assert_eq!(titles, ["0:01 – 0:11", "My title", "0:01 – 0:02"], "a title that is the time range follows");
    let raw: Value = serde_json::from_str(&s.get_part(&p[0]).unwrap().timing.unwrap()).unwrap();
    assert_eq!((&raw["v"], &raw["cues"][1]["a"], &raw["cues"][1]["b"]), (&json!(1), &json!(4), &json!(7)));
}

#[test]
fn an_earlier_start_cuts_the_line_before_short() {
    let mut s = Store::open_in_memory().unwrap();
    let p = episode(&mut s);
    let change = starts(&mut s, &p[0], 2, 5500);
    assert_eq!((change.by_ms, change.moved, change.squeezed), (-500, 3, 0));
    assert_eq!(times(&s, &p[0]), [(1000, 3000), (4000, 5500), (5500, 8500)]);
    // The first line of a later part cuts the last one of the part before.
    starts(&mut s, &p[1], 0, 8000);
    assert_eq!(all(&s, &p[..2]), [vec![(1000, 3000), (4000, 5500), (5500, 8000)], vec![(8000, 10_000), (11_000, 13_000)]]);
    sane(&s, &p[..2]);
}

#[test]
fn a_moment_before_earlier_lines_leaves_them_no_time_and_can_be_undone() {
    let mut s = Store::open_in_memory().unwrap();
    let p = episode(&mut s);
    let before = all(&s, &p);
    let change = starts(&mut s, &p[1], 1, 2000);
    assert_eq!((change.by_ms, change.moved, change.squeezed), (-11_000, 1, 3));
    assert_eq!(all(&s, &p[..2]), [vec![(1000, 2000), (2000, 2000), (2000, 2000)], vec![(2000, 2000), (2000, 4000)]]);
    sane(&s, &p[..2]);
    s.undo_timing(&p[0]).unwrap();
    assert_eq!(all(&s, &p), before);
    // The very start of the file, and a time that can't be.
    starts(&mut s, &p[0], 0, 0);
    assert_eq!(times(&s, &p[1])[1], (12_000, 14_000));
    let seen = times(&s, &p[0])[1].0;
    s.start_cue_at(&p[0], 1, seen, -50).unwrap();
    assert_eq!(times(&s, &p[0])[1].0, 0);
    sane(&s, &p[..2]);
}

#[test]
fn moving_again_adds_up_and_undo_goes_back_step_by_step() {
    let mut s = Store::open_in_memory().unwrap();
    let p = episode(&mut s);
    let titles = |s: &Store| p.iter().map(|p| s.get_part(p).unwrap().title).collect::<Vec<_>>();
    let mut seen = vec![(all(&s, &p), titles(&s))];
    assert!(!s.can_undo_timing(&p[0]).unwrap());
    for (part, cue, now) in [(1, 0, 11_000), (0, 0, 1500), (1, 1, 9000)] {
        starts(&mut s, &p[part], cue, now);
        sane(&s, &p[..2]);
        seen.push((all(&s, &p), titles(&s)));
    }
    assert_eq!(times(&s, &p[1])[0].0, 9000, "had moved to 11,500, now cut off by the line after it");
    assert!(!s.can_undo_timing(&p[2]).unwrap(), "another file");
    while let Some(now) = seen.pop() {
        assert_eq!((all(&s, &p), titles(&s)), now);
        assert_eq!(s.can_undo_timing(&p[1]).unwrap(), !seen.is_empty());
        if !seen.is_empty() {
            s.undo_timing(&p[1]).unwrap();
        }
    }
    assert!(s.undo_timing(&p[0]).is_err());
}

#[test]
fn nothing_is_written_when_nothing_moves_or_the_reader_shows_old_times() {
    let mut s = Store::open_in_memory().unwrap();
    let p = episode(&mut s);
    let stamp = s.last_stamp();
    assert_eq!(starts(&mut s, &p[0], 1, 4000).by_ms, 0);
    assert!(s.start_cue_at(&p[0], 1, 3999, 5000).unwrap_err().to_string().contains("changed"), "the line was elsewhere on screen");
    assert!(s.start_cue_at(&p[0], 9, 0, 5000).is_err());
    assert_eq!(s.last_stamp(), stamp);
    assert!(!s.can_undo_timing(&p[0]).unwrap());
    let text = s.create_work(NewWork::text("es", "Dos", "hola")).unwrap();
    let text = s.list_parts(&text.id).unwrap()[0].id.clone();
    assert!(s.start_cue_at(&text, 0, 0, 5000).is_err());
    assert!(!s.can_undo_timing(&text).unwrap());
    let work = s.get_part(&p[0]).unwrap().work_id;
    s.delete_work(&work).unwrap();
    assert!(s.start_cue_at(&p[0], 1, 4000, 5000).is_err());
}

#[test]
fn a_change_reaches_the_other_device_and_so_does_its_undo() {
    let (mut a, mut b, p) = devices();
    let before = all(&a, &p);
    starts(&mut a, &p[0], 1, 9000);
    send(&a, &mut b);
    assert_eq!(all(&a, &p), all(&b, &p));
    assert_ne!(all(&b, &p), before);
    assert!(!b.can_undo_timing(&p[0]).unwrap(), "undone where it was made");
    std::thread::sleep(Duration::from_millis(2));
    a.undo_timing(&p[0]).unwrap();
    send(&a, &mut b);
    assert_eq!(all(&b, &p), before);
}

#[test]
fn of_two_changes_made_offline_the_later_wins_in_every_part() {
    // The earlier change starts in the first part, then in the second one.
    for (first, second) in [((0, 1, 9000), (1, 1, 20_000)), ((1, 0, 20_000), (0, 2, 7000))] {
        let (mut a, mut b, p) = devices();
        starts(&mut a, &p[first.0], first.1, first.2);
        starts(&mut b, &p[second.0], second.1, second.2);
        let later = all(&b, &p);
        send(&a, &mut b);
        send(&b, &mut a);
        assert_eq!(all(&a, &p), later, "no part keeps the earlier change");
        assert_eq!(all(&b, &p), later);
        sane(&a, &p[..2]);
        // The one that lost can't undo what is no longer there; the winner still can.
        assert!(!a.can_undo_timing(&p[0]).unwrap());
        assert!(a.undo_timing(&p[0]).is_err());
        assert_eq!(all(&a, &p), later);
        b.undo_timing(&p[0]).unwrap();
        assert_eq!(times(&b, &p[0])[0], (1000, 3000));
    }
}

#[test]
fn a_new_transcript_replaces_changed_times_and_is_never_mixed_with_them() {
    let line = |text: &str, at: i64| TranscriptPart {
        title: "t".into(),
        text: text.into(),
        word_count: 1,
        timing: json!({ "v": 1, "cues": [{ "start": at, "end": at + 500, "a": 0, "b": text.encode_utf16().count() }] }).to_string(),
    };
    let (mut a, mut b, p) = devices();
    let work = a.get_part(&p[0]).unwrap().work_id;
    let ids = a.set_transcript(&work, FILE, &[line("uno", 100), line("dos", 900)]).unwrap();
    send(&a, &mut b);
    // Here again, longer words; there the old lines are moved, later.
    starts(&mut b, &ids[0], 0, 300);
    assert!(b.can_undo_timing(&ids[0]).unwrap());
    std::thread::sleep(Duration::from_millis(2));
    a.set_transcript(&work, FILE, &[line("cuarenta", 100), line("cincuenta", 900)]).unwrap();
    std::thread::sleep(Duration::from_millis(2));
    starts(&mut b, &ids[0], 0, 400);
    send(&a, &mut b);
    send(&b, &mut a);
    for s in [&a, &b] {
        for id in &ids {
            let part = s.get_part(id).unwrap();
            let t: Value = serde_json::from_str(&part.timing.unwrap()).unwrap();
            assert_eq!(t["cues"][0]["b"], part.text.len(), "text and times come from one device");
        }
    }
    b.set_transcript(&work, FILE, &[line("seis", 100)]).unwrap();
    assert!(!b.can_undo_timing(&ids[0]).unwrap(), "the times that were changed are gone");
}
