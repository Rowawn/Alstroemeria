//! Renaming and deleting works (SPEC §4.5), alone and between two devices in either order.

use alst_core::media::MediaDir;
use alst_core::store::{NewPart, NewWork, TranscriptPart};
use alst_core::{Store, TermPatch, WorkPack};
use std::time::Duration;

const SONG: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"; // sha256 of "hello"

fn store() -> Store {
    Store::open_in_memory().unwrap()
}

fn book(title: &str, media: Option<&str>) -> NewWork {
    let part = |n: usize| NewPart { title: Some(format!("Chapter {n}")), text: "Hola mundo.".into(), word_count: 2, media_hash: media.map(Into::into), timing: None };
    NewWork { parts: vec![part(1), part(2)], ..NewWork::text("es", title, "x") }
}

/// Everything `from` has that `to` lacks.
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

fn titles(s: &Store) -> Vec<String> {
    s.list_works().unwrap().into_iter().map(|w| w.title).collect()
}

#[test]
fn renaming_trims_and_refuses_an_empty_title() {
    let mut s = store();
    let w = s.create_work(book("Uno", None)).unwrap();
    s.rename_work(&w.id, "  Dos ").unwrap();
    assert_eq!(titles(&s), ["Dos"]);
    let before = s.vector().unwrap();
    s.rename_work(&w.id, "Dos").unwrap();
    assert_eq!(s.vector().unwrap(), before, "the same title is not a change to sync");
    assert!(s.rename_work(&w.id, " ").is_err());
    s.delete_work(&w.id).unwrap();
    assert!(s.rename_work(&w.id, "Tres").is_err());
}

#[test]
fn deleting_takes_the_parts_and_leaves_words_and_history() {
    let mut s = store();
    let w = s.create_work(book("Uno", None)).unwrap();
    let part = s.list_parts(&w.id).unwrap()[0].id.clone();
    s.save_term("es", "mundo", "mundo", 1, &TermPatch { status: Some(2), translation: Some("world".into()), ..Default::default() }).unwrap();
    s.emit_event("part.read", Some("es"), Some(("part", &part)), &serde_json::json!({ "words_read": 2 })).unwrap();

    assert!(s.delete_work(&w.id).unwrap());
    assert!(!s.delete_work(&w.id).unwrap());

    assert!(s.list_works().unwrap().is_empty() && s.library_works(None, false).unwrap().is_empty());
    assert!(s.list_parts(&w.id).unwrap().is_empty() && s.library_parts(&w.id).unwrap().is_empty());
    assert!(s.get_part(&part).is_err() && s.library_part(&part).is_err());
    assert!(s.part_texts("es").unwrap().is_empty());
    assert_eq!(s.find_term("es", "mundo").unwrap().unwrap().translation.as_deref(), Some("world"));
    assert_eq!(s.events_query(Some("part.read"), None, 10).unwrap().len(), 1);
}

#[test]
fn a_delete_beats_what_another_device_did_meanwhile_in_either_order() {
    for a_first in [true, false] {
        let (mut a, mut b) = (store(), store());
        let w = a.create_work(book("Uno", Some(SONG))).unwrap();
        send(&a, &mut b);
        a.delete_work(&w.id).unwrap();
        // The other device, offline, renames it and transcribes its audio, which writes new parts.
        b.rename_work(&w.id, "Dos").unwrap();
        let new = b.set_transcript(&w.id, SONG, &[TranscriptPart { title: "1".into(), text: "Hola".into(), word_count: 1, timing: "{}".into() }]).unwrap();
        if a_first {
            send(&a, &mut b);
            send(&b, &mut a);
        } else {
            send(&b, &mut a);
            send(&a, &mut b);
        }
        for s in [&a, &b] {
            assert!(s.list_works().unwrap().is_empty());
            assert!(s.get_part(&new[0]).is_err(), "a part of a deleted work can't be opened");
            assert!(s.released_media(None).unwrap().contains(SONG));
        }
    }
}

#[test]
fn renames_on_two_devices_agree_on_the_later_one() {
    for a_first in [true, false] {
        let (mut a, mut b) = (store(), store());
        let w = a.create_work(book("Uno", None)).unwrap();
        send(&a, &mut b);
        a.rename_work(&w.id, "Dos").unwrap();
        std::thread::sleep(Duration::from_millis(3));
        b.rename_work(&w.id, "Tres").unwrap();
        if a_first {
            send(&a, &mut b);
            send(&b, &mut a);
        } else {
            send(&b, &mut a);
            send(&a, &mut b);
        }
        assert_eq!((titles(&a), titles(&b)), (vec!["Tres".to_string()], vec!["Tres".to_string()]));
    }
}

#[test]
fn a_file_is_released_only_when_nothing_uses_it() {
    let mut s = store();
    s.register_media(SONG, "audio/mpeg", 5, Some("song.mp3")).unwrap();
    assert!(s.released_media(None).unwrap().is_empty(), "a file no part has had is not ours to judge");
    let one = s.create_work(book("Uno", Some(SONG))).unwrap();
    let two = s.create_work(book("Dos", Some(SONG))).unwrap();
    let d = s.work_deletion(&one.id).unwrap();
    assert_eq!((d.parts, d.media.len(), d.media_kept), (2, 0, 1), "the other work has it too");
    s.delete_work(&one.id).unwrap();
    assert!(s.released_media(None).unwrap().is_empty());
    let d = s.work_deletion(&two.id).unwrap();
    assert_eq!((d.media.len(), d.media[0].size, d.media_kept), (1, 5, 0));
    // A sentence card made from it plays its clip from the same file.
    let source = serde_json::json!({ "cue": { "mediaHash": SONG, "start": 0, "end": 900 } }).to_string();
    let cols = vec![("created_at", 1.into()), ("deleted", 0.into()), ("note_type_id", "t".to_string().into()), ("deck_id", "d".to_string().into()), ("source", source.into())];
    s.srs_put("notes", "n1", &cols).unwrap();
    assert_eq!(s.work_deletion(&two.id).unwrap().media_kept, 1);
    s.delete_work(&two.id).unwrap();
    assert!(s.released_media(None).unwrap().is_empty());
    s.srs_delete("notes", "n1").unwrap();
    assert_eq!(s.released_media(None).unwrap().len(), 1);
    // Imported again: in use again.
    s.create_work(book("Dos", Some(SONG))).unwrap();
    assert!(s.released_media(None).unwrap().is_empty());
}

#[test]
fn freeing_removes_the_file_unless_it_was_just_written() {
    let root = std::env::temp_dir().join(format!("alst-free-{}", alst_core::store::new_id()));
    let media = MediaDir::new(&root);
    let (hash, _) = media.put_bytes(b"hello", 100).unwrap();
    let released = [hash.clone(), "f".repeat(64)].into();
    assert_eq!(media.free(&released, Duration::from_secs(600)), 0);
    assert!(media.exists(&hash));
    std::thread::sleep(Duration::from_millis(5));
    assert_eq!(media.free(&released, Duration::ZERO), 5);
    assert!(!media.exists(&hash));
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn a_deleted_pack_item_is_known_as_such_until_it_is_imported_again() {
    let mut s = store();
    let origin = WorkPack { pack_id: "p".into(), pack_item: "one".into(), license: None, attribution: None };
    let w = s.create_work_in_pack(book("Uno", None), Some(&origin)).unwrap();
    assert!(s.deleted_pack_items("p").unwrap().is_empty());
    s.delete_work(&w.id).unwrap();
    assert!(s.deleted_pack_items("p").unwrap().contains("one"));
    s.create_work_in_pack(book("Uno", None), Some(&origin)).unwrap();
    assert!(s.deleted_pack_items("p").unwrap().is_empty());
}
