//! "Add to review" with real dictionary rows (SPEC §7, §11.5): the dictionary form, its first sense, and held-back words.
use alst_core::{Store, TermPatch};
use alst_ext::srs_api::{DictWords, call};
use alst_ext::manifest::Manifest;
use alst_text::LanguageDef;
use serde_json::{Value, json};
use std::io::Write;

fn entry(term: &str, senses: &[&str]) -> Value {
    json!([term, "", "", "", 0, senses, 0, ""])
}

fn form(term: &str, of: &[&str]) -> Value {
    json!([term, "", "non-lemma", "", 0, of.iter().map(|o| json!([o, ["a form"]])).collect::<Vec<_>>(), 0, ""])
}

fn import(db: &std::path::Path, title: &str, rows: &[Value]) -> i64 {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    let o: zip::write::FileOptions<()> = Default::default();
    let index = json!({"title": title, "format": 3, "sourceLanguage": "es", "targetLanguage": "en"});
    for (name, body) in [("index.json", index), ("term_bank_1.json", json!(rows))] {
        zip.start_file(name, o).unwrap();
        zip.write_all(body.to_string().as_bytes()).unwrap();
    }
    let mut conn = alst_core::db::open(db).unwrap();
    alst_dict::import(&mut conn, &zip.finish().unwrap().into_inner(), "es", 1).unwrap().id
}

struct App {
    store: Store,
    languages: Vec<LanguageDef>,
    module: Manifest,
    db: std::path::PathBuf,
}

impl App {
    fn new() -> App {
        let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("cards");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("t.db");
        let mut store = Store::open(&db).unwrap();
        alst_srs::attach(&mut store);
        let read = |p: &str| std::fs::read_to_string(format!("{}/../../extensions/{p}/extension.json", env!("CARGO_MANIFEST_DIR"))).unwrap();
        App { store, languages: vec![LanguageDef::from_manifest(&read("lang-es")).unwrap()], module: Manifest::parse(&read("module-srs")).unwrap(), db }
    }
    fn srs(&mut self, name: &str, p: Value) -> Value {
        call(&mut self.store, &self.languages, None, &self.module, name, &p).unwrap()
    }
    fn add(&mut self, text: &str) -> (Value, Value) {
        let r = self.srs("addTerm", json!({"language": "es", "text": text}));
        (r["word"].clone(), r["meaning"].clone())
    }
    fn due(&mut self) -> i64 {
        self.srs("decks", json!({})).as_array().unwrap().iter().map(|d| d["new"].as_i64().unwrap()).sum()
    }
}

#[test]
fn add_to_review_uses_the_dictionary_form_and_its_first_sense() {
    let mut a = App::new();
    let rows = [
        entry("hablar", &["to talk", "to speak"]), entry("casa", &["house"]), entry("casar", &["to marry"]), entry("vino", &["wine"]),
        form("hablaron", &["hablar"]), form("hablé", &["hablar"]), form("casas", &["casa", "casar"]), form("vino", &["venir"]), entry("Casas", &["a surname"]),
    ];
    let db = a.db.clone();
    import(&db, "es-en", &rows);
    // A dictionary from an older importer comes first in the order, but its text isn't a sense.
    let old = import(&db, "old", &[entry("hablar", &["Grammar"]), form("xx", &["x"])]);
    a.store.local_conn().execute("UPDATE local_dict_dicts SET format = 0, position = -1 WHERE id = ?1", [old]).unwrap();
    assert!(alst_dict::list(a.store.local_conn()).unwrap().iter().any(|d| d.id == old && d.needs_reimport));

    assert_eq!(a.add("Hablaron"), (json!("hablar"), json!("to talk")));
    assert_eq!(a.add("hablé"), (json!("hablar"), json!("to talk")));
    assert_eq!(a.due(), 1);
    assert_eq!(a.add("vino"), (json!("vino"), json!("wine")), "a word in its own right");
    assert_eq!(a.add("casas"), (json!("casas"), Value::Null), "house or marry: not guessed");
    assert_eq!(a.due(), 2, "casas is held back");
    let held = a.srs("heldBack", json!({}));
    assert_eq!((held.as_array().unwrap().len(), &held[0]["word"], &held[0]["suggestion"]), (1, &json!("casas"), &Value::Null));
    assert_eq!(a.srs("stats", json!({}))["cards"], json!({"new": 2, "learning": 0, "review": 0, "suspended": 0, "held": 1}));

    // The user picks a parent in the reader: the card follows, and its dictionary form's sense is offered, not used.
    let casas = a.store.find_term("es", "casas").unwrap().unwrap().id;
    let casa = a.store.save_term("es", "casa", "casa", 1, &TermPatch::default()).unwrap().id;
    a.store.set_term_parents(&casas, &[casa]).unwrap();
    alst_srs::link::parents_changed(&mut a.store, &casas, &DictWords::new(&a.languages)).unwrap();
    let held = a.srs("heldBack", json!({}));
    assert_eq!((&held[0]["word"], &held[0]["forms"], &held[0]["suggestion"]), (&json!("casa"), &json!(["casas"]), &json!("house")));
    let brief = a.srs("heldBack", json!({"language": "es", "details": 0}));
    assert_eq!((&brief[0]["word"], &brief[0]["forms"], &brief[0]["suggestion"]), (&json!("casa"), &json!([]), &Value::Null));
    assert_eq!(a.srs("heldBack", json!({"language": "ja"})), json!([]));
    assert_eq!(a.due(), 2);
    a.srs("setMeaning", json!({"cardId": held[0]["cardId"], "meaning": "home"}));
    assert_eq!((a.srs("heldBack", json!({})), a.due()), (json!([]), 3));
}
