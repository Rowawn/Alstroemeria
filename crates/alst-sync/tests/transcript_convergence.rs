//! SPEC §18.3: two devices that transcribe the same audio file differently, then sync, end with identical parts.

use alst_core::{NewPart, NewWork, Store, TranscriptPart};
use alst_sync::proto::mem;
use alst_sync::session::{Role, SessionConfig, run};
use proptest::prelude::*;
use std::sync::Mutex;

const HASH: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn session(stores: &[Mutex<Store>], a: usize, b: usize) {
    let (ta, tb) = mem::pair(None, None);
    let cfg = SessionConfig::new("dev");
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
    ra.unwrap();
    rb.unwrap();
}

fn parts_dump(s: &Mutex<Store>) -> Vec<(String, i64, String, String, String, i64)> {
    let s = s.lock().unwrap();
    let c = s.read_conn();
    let mut stmt = c.prepare("SELECT id, idx, text, timing, coalesce(media_hash, ''), deleted FROM parts ORDER BY id").unwrap();
    stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3).unwrap_or_default(), r.get(4)?, r.get(5)?))).unwrap().map(Result::unwrap).collect()
}

fn transcript(n: usize, tag: &str) -> Vec<TranscriptPart> {
    (0..n)
        .map(|i| TranscriptPart {
            title: format!("{tag} {i}"),
            text: format!("{tag} texto {i}"),
            word_count: 3,
            timing: format!(r#"{{"v":1,"cues":[{{"start":{},"end":{},"a":0,"b":{}}}]}}"#, i * 1000, i * 1000 + 900, format!("{tag} texto {i}").encode_utf16().count()),
        })
        .collect()
}

fn audio_only_work() -> NewWork {
    NewWork {
        language: "es".into(),
        title: "Episodio".into(),
        kind: "audio".into(),
        author: None,
        source_url: None,
        parts: vec![NewPart { title: None, text: String::new(), word_count: 0, media_hash: Some(HASH.into()), timing: None }],
    }
}

#[test]
fn set_transcript_replaces_the_audio_only_part_and_keeps_ids_stable() {
    let mut s = Store::open_in_memory().unwrap();
    let w = s.create_work(audio_only_work()).unwrap();
    let audio_part = s.list_parts(&w.id).unwrap()[0].id.clone();
    let ids = s.set_transcript(&w.id, HASH, &transcript(3, "uno")).unwrap();
    let parts = s.list_parts(&w.id).unwrap();
    assert_eq!(parts.iter().map(|p| p.id.clone()).collect::<Vec<_>>(), ids);
    assert_eq!(parts.iter().map(|p| p.idx).collect::<Vec<_>>(), vec![0, 1, 2], "same place in the work's order");
    assert!(!ids.contains(&audio_part) && s.get_part(&audio_part).is_err(), "the audio-only part is gone");
    let p = s.get_part(&ids[1]).unwrap();
    assert_eq!((p.text.as_str(), p.media_hash.as_deref()), ("uno texto 1", Some(HASH)));
    // Again with a shorter transcript: same ids for the same indexes, the leftover is deleted.
    let again = s.set_transcript(&w.id, HASH, &transcript(2, "dos")).unwrap();
    assert_eq!(again, ids[..2].to_vec());
    assert_eq!(s.list_parts(&w.id).unwrap().len(), 2);
    assert!(s.get_part(&ids[2]).is_err());
    assert_eq!(s.get_part(&ids[0]).unwrap().text, "dos texto 0");
    assert!(s.set_transcript(&w.id, HASH, &[]).is_err());
    assert!(s.set_transcript("no-such-work", HASH, &transcript(1, "x")).is_err());
}

#[test]
fn parts_of_other_media_in_the_work_are_untouched() {
    let mut s = Store::open_in_memory().unwrap();
    let mut nw = audio_only_work();
    nw.parts.push(NewPart { title: None, text: "otro".into(), word_count: 1, media_hash: Some("bb".repeat(32)), timing: None });
    nw.parts.push(NewPart { title: None, text: "texto".into(), word_count: 1, media_hash: None, timing: None });
    let w = s.create_work(nw).unwrap();
    s.set_transcript(&w.id, HASH, &transcript(2, "t")).unwrap();
    let texts: Vec<String> = s.list_parts(&w.id).unwrap().iter().map(|p| s.get_part(&p.id).unwrap().text).collect();
    assert!(texts.contains(&"otro".to_string()) && texts.contains(&"texto".to_string()) && texts.contains(&"t texto 0".to_string()), "{texts:?}");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]
    /// Both devices import the same audio (same work id through sync), transcribe it differently (any lengths, any
    /// order, maybe several times), then sync: identical rows everywhere, and every live part is whole (its text and
    /// timing come from one device).
    #[test]
    fn two_devices_transcribing_the_same_file_converge(
        a_runs in proptest::collection::vec(1usize..5, 1..3),
        b_runs in proptest::collection::vec(1usize..5, 1..3),
        a_first in any::<bool>(),
    ) {
        let st: Vec<Mutex<Store>> = (0..2).map(|_| Mutex::new(Store::open_in_memory().unwrap())).collect();
        let work_id = st[0].lock().unwrap().create_work(audio_only_work()).unwrap().id;
        session(&st, 0, 1);
        session(&st, 1, 0);
        let order: [(usize, &Vec<usize>, &str); 2] = if a_first { [(0, &a_runs, "A"), (1, &b_runs, "B")] } else { [(1, &b_runs, "B"), (0, &a_runs, "A")] };
        for (dev, runs, tag) in order {
            for n in runs {
                st[dev].lock().unwrap().set_transcript(&work_id, HASH, &transcript(*n, tag)).unwrap();
            }
        }
        for _ in 0..2 {
            session(&st, 0, 1);
            session(&st, 1, 0);
        }
        let (d0, d1) = (parts_dump(&st[0]), parts_dump(&st[1]));
        prop_assert_eq!(&d0, &d1);
        for (_, _, text, timing, _, deleted) in d0.iter().filter(|p| p.5 == 0 && !p.2.is_empty()) {
            let _ = deleted;
            let tag = text.split(' ').next().unwrap();
            prop_assert!(timing.contains(&format!("{}", text.encode_utf16().count())), "{tag}: timing belongs to the text: {text} / {timing}");
        }
        let live = d0.iter().filter(|p| p.5 == 0 && p.4 == HASH).count();
        prop_assert!(live >= 1, "a transcript survives");
    }
}
