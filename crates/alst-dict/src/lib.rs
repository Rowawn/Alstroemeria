//! Yomitan-format dictionary import and lookup (SPEC §7). Data lives in the device-local
//! `local_dict_*` tables created by `alst-core` migration 0002. `entry` takes a term row apart; `lookup_word` answers for a
//! word in a text, with the dictionary forms it can be; `forms` words the description of a form.
//!
//! Written from the public format description; no Yomitan code is used (it is GPL-3.0).
//! Imports term banks (with `rules`) and `term_meta_bank` frequency/pitch data (SPEC §16.7);
//! `lookup_scan` (SPEC §16.6) finds dictionary forms of conjugated text via `alst-text::deinflect`.
//! Not handled: `kanji_bank`, media.

use alst_text::deinflect::Deinflector;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};
use std::sync::Mutex;
use std::time::{Duration, Instant};

mod entry;
mod forms;

pub use entry::{FormOf, Note, NoteKind};
pub use forms::FormTable;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("not a Yomitan dictionary: {0}")]
    Format(String),
    #[error("database: {0}")]
    Db(#[from] rusqlite::Error),
    #[error(transparent)]
    Core(#[from] alst_core::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DictInfo {
    pub id: i64,
    pub title: String,
    pub revision: Option<String>,
    pub language: String,
    pub enabled: bool,
    pub entry_count: i64,
    /// False for dictionaries imported before `rules` were stored: re-import to enable conjugation lookup.
    pub rules_imported: bool,
    pub meta_count: i64,
    /// The synced `dictionaries` row this index was built from; `None` if it can't be shared (imported before M6).
    pub source_id: Option<String>,
    /// Built by an older version of the importer, from an archive this device doesn't have: only importing it again
    /// separates its senses and finds its dictionary forms.
    pub needs_reimport: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LookupResult {
    pub dict_id: i64,
    pub dict_title: String,
    pub term: String,
    pub reading: String,
    pub tags: String,
    pub score: i64,
    /// One string per sense. For an entry that only points to a dictionary form: that form and the dictionary's label.
    pub glossary: Vec<String>,
    /// What each sense is marked with ("zoology", "obsolete"), as long as `glossary`; empty if no sense is.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sense_labels: Vec<String>,
    /// Grammar, etymology and the like.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,
    /// The dictionary forms this entry points to, for entries that say "form of".
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub form_of: Vec<FormOf>,
}

/// Version of what an import stores. Raise it when `entry::parse` changes; `reconcile` then builds older indexes again.
const FORMAT: i64 = 1;
/// How long one transaction of an import may take: whatever else writes (a word that is saved, or opened) waits for it.
const TURN: Duration = Duration::from_millis(50);
/// Page cache while writing, in KiB (negative, for SQLite): the index on the term is written all over.
const CACHE: i64 = -64 * 1024;
/// One import or rebuild at a time, in this process.
static BUILDING: Mutex<()> = Mutex::new(());

const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;

fn fmt(msg: impl std::fmt::Display) -> Error {
    Error::Format(msg.to_string())
}

/// Import a Yomitan dictionary zip for `language`. A failure leaves nothing behind.
pub fn import(conn: &mut Connection, zip_bytes: &[u8], language: &str, now_ms: i64) -> Result<DictInfo> {
    let _one = BUILDING.lock().unwrap_or_else(|e| e.into_inner());
    build(conn, zip_bytes, language, now_ms)
}

/// `import`, then keep the archive and record it as a synced row, so other devices can import it too (SPEC §9.6). Whoever
/// uses `store` waits only for that last, short step. Lock order: `BUILDING`, then the store; never ask for `BUILDING` with
/// the store in hand, because an import takes minutes.
pub fn import_archive(store: &Mutex<alst_core::Store>, conn: &mut Connection, media: &alst_core::media::MediaDir, zip_bytes: &[u8], language: &str, now_ms: i64) -> Result<DictInfo> {
    let _one = BUILDING.lock().unwrap_or_else(|e| e.into_inner());
    let mut info = build(conn, zip_bytes, language, now_ms)?;
    let (hash, size) = media.put_bytes(zip_bytes, 512 << 20).map_err(fmt)?;
    {
        let mut s = store.lock().map_err(fmt)?;
        s.register_media(&hash, "application/zip", size as i64, Some(&format!("{}.zip", info.title))).map_err(fmt)?;
        s.put_dictionary(&hash, &info.title, info.revision.as_deref(), language).map_err(fmt)?;
    }
    replace(conn, info.id, &hash)?;
    info.source_id = Some(hash);
    apply_order(conn)?; // a dictionary imported again takes its old place
    Ok(info)
}

/// How many rows to write per transaction, so that it takes about `TURN`. The same number takes longer as the index grows,
/// and on a slower device.
struct Pace {
    rows: usize,
}

impl Pace {
    fn new() -> Self {
        Self { rows: 1_000 }
    }

    /// The last transaction wrote `rows` rows and took this long.
    fn took(&mut self, time: Duration) {
        let fit = self.rows as f64 * TURN.as_secs_f64() / time.as_secs_f64().max(1e-6);
        self.rows = (fit as usize).clamp(self.rows / 4, self.rows * 2).clamp(200, 20_000);
    }
}

/// Entries are written in batches under a dictionary marked as `building`, which nothing uses until it is complete.
fn build(conn: &mut Connection, zip_bytes: &[u8], language: &str, now_ms: i64) -> Result<DictInfo> {
    let mut zip = zip::ZipArchive::new(Cursor::new(zip_bytes)).map_err(fmt)?;
    let index: Value = serde_json::from_slice(&read_file(&mut zip, "index.json")?).map_err(fmt)?;
    let title = index["title"].as_str().filter(|t| !t.is_empty()).ok_or_else(|| fmt("index.json has no title"))?.to_string();
    let revision = index["revision"].as_str().map(String::from);
    let target = index["targetLanguage"].as_str().unwrap_or("");
    if banks(&zip, "term_bank_").is_empty() {
        return Err(fmt("no term_bank_*.json files (only term dictionaries are supported)"));
    }
    conn.execute(
        "INSERT INTO local_dict_dicts (title, revision, language, imported_at, rules_imported, format, target_language, building)
         VALUES (?1, ?2, ?3, ?4, 1, ?5, ?6, 1)",
        params![title, revision, language, now_ms, FORMAT, target],
    )?;
    let id = conn.last_insert_rowid();
    let version = index["format"].as_i64().or_else(|| index["version"].as_i64()).unwrap_or(3);
    conn.pragma_update(None, "cache_size", CACHE)?;
    let written = write_terms(conn, &mut zip, id, version).and_then(|count| Ok((count, import_meta(conn, &mut zip, id)?)));
    let (count, meta_count) = match written {
        Ok(n) => n,
        Err(e) => {
            purge(conn, id)?;
            return Err(e);
        }
    };
    conn.execute("UPDATE local_dict_dicts SET entry_count = ?1, building = 0 WHERE id = ?2", params![count, id])?;
    Ok(DictInfo {
        id,
        title,
        revision,
        language: language.to_string(),
        enabled: true,
        entry_count: count,
        rules_imported: true,
        meta_count,
        source_id: None,
        needs_reimport: false,
    })
}

fn banks<R: Read + std::io::Seek>(zip: &zip::ZipArchive<R>, prefix: &str) -> Vec<String> {
    let of = |n: &&str| n.rsplit('/').next().is_some_and(|f| f.starts_with(prefix) && f.ends_with(".json"));
    let mut names: Vec<String> = zip.file_names().filter(of).map(String::from).collect();
    names.sort_by_key(|n| bank_number(n));
    names
}

/// A term row, ready to store.
struct TermRow {
    term: String,
    reading: String,
    tags: String,
    rules: String,
    score: i64,
    glossary: String,
    data: String,
}

fn term_row(row: &[Value], version: i64) -> Option<TermRow> {
    let text = |i: usize| row.get(i).and_then(Value::as_str).unwrap_or("");
    let term = Some(text(0)).filter(|t| !t.is_empty())?;
    let items: &[Value] =
        if version == 1 { row.get(5..).unwrap_or(&[]) } else { row.get(5).and_then(Value::as_array).map_or(&[], Vec::as_slice) };
    let parsed = entry::parse(items);
    if parsed.senses.is_empty() && parsed.data.form_of.is_empty() {
        return None;
    }
    Some(TermRow {
        term: term.to_string(),
        reading: text(1).to_string(),
        tags: text(2).to_string(),
        rules: normalize_rules(text(3)),
        score: row.get(4).and_then(Value::as_i64).unwrap_or(0),
        glossary: if parsed.senses.is_empty() { String::new() } else { Value::from(parsed.senses).to_string() },
        data: parsed.data.to_text(),
    })
}

fn write_terms<R: Read + std::io::Seek>(conn: &mut Connection, zip: &mut zip::ZipArchive<R>, id: i64, version: i64) -> Result<i64> {
    let mut count = 0;
    let mut pace = Pace::new();
    let mut write = |rows: &mut Vec<TermRow>, pace: &mut Pace| -> Result<()> {
        let started = Instant::now();
        let tx = conn.transaction()?;
        {
            let mut insert = tx.prepare_cached(
                "INSERT INTO local_dict_entries (dict_id, term, term_lc, reading, tags, score, glossary, rules, data)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?;
            for r in rows.iter() {
                insert.execute(params![id, r.term, r.term.to_lowercase(), r.reading, r.tags, r.score, r.glossary, r.rules, r.data])?;
            }
        }
        tx.commit()?;
        pace.took(started.elapsed());
        count += rows.len() as i64;
        rows.clear();
        Ok(())
    };
    let mut rows = Vec::new();
    for bank in banks(zip, "term_bank_") {
        each_row(&read_file(zip, &bank)?, |row| {
            rows.extend(term_row(&row, version));
            if rows.len() < pace.rows { Ok(()) } else { write(&mut rows, &mut pace) }
        })?;
    }
    write(&mut rows, &mut pace)?;
    Ok(count)
}

/// Read a bank (an array of rows) one row at a time: a whole one as JSON values takes many times its size in memory.
fn each_row(json: &[u8], f: impl FnMut(Vec<Value>) -> Result<()>) -> Result<()> {
    struct Rows<'a, F>(F, &'a mut Option<Error>);
    impl<'de, F: FnMut(Vec<Value>) -> Result<()>> serde::de::Visitor<'de> for Rows<'_, F> {
        type Value = ();
        fn expecting(&self, out: &mut std::fmt::Formatter) -> std::fmt::Result {
            out.write_str("an array of rows")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(mut self, mut seq: A) -> std::result::Result<(), A::Error> {
            while let Some(row) = seq.next_element()? {
                if let Err(e) = (self.0)(row) {
                    let msg = e.to_string();
                    *self.1 = Some(e);
                    return Err(serde::de::Error::custom(msg));
                }
            }
            Ok(())
        }
    }
    let mut failed = None;
    let mut de = serde_json::Deserializer::from_slice(json);
    let read = serde::Deserializer::deserialize_seq(&mut de, Rows(f, &mut failed)).and_then(|()| de.end());
    match (failed, read) {
        (Some(e), _) => Err(e),
        (None, r) => r.map_err(fmt),
    }
}

/// Remove the entries of dictionaries that were replaced or deleted. Takes as long as an import, so run it in the background.
pub fn clear_replaced(conn: &Connection) -> Result<()> {
    let ids: Vec<i64> = {
        let mut stmt = conn.prepare("SELECT id FROM local_dict_dicts WHERE building = 2")?;
        stmt.query_map([], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?
    };
    ids.into_iter().try_for_each(|id| purge(conn, id))
}

/// Remove a dictionary a batch at a time, like `build` writes one.
fn purge(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("UPDATE local_dict_dicts SET building = 2 WHERE id = ?1", [id])?;
    conn.pragma_update(None, "cache_size", CACHE)?;
    for table in ["local_dict_entries", "local_dict_meta"] {
        let sql = format!("DELETE FROM {table} WHERE id IN (SELECT id FROM {table} WHERE dict_id = ?1 LIMIT ?2)");
        let mut stmt = conn.prepare(&sql)?;
        let mut pace = Pace::new();
        loop {
            let started = Instant::now();
            if stmt.execute(params![id, pace.rows as i64])? < pace.rows {
                break;
            }
            pace.took(started.elapsed());
            std::thread::sleep(started.elapsed() / 2); // a turn for whoever waits to write
        }
    }
    conn.execute("DELETE FROM local_dict_dicts WHERE id = ?1", [id])?;
    Ok(())
}

/// Remember which synced `dictionaries` row (the archive's media hash) a local index was built from (SPEC §9.6). It then
/// takes the place of the earlier index of that archive, or of the same dictionary imported before archives were kept;
/// `clear_replaced` removes those.
fn replace(conn: &mut Connection, id: i64, source: &str) -> Result<()> {
    let old: Vec<(i64, i64, i64)> = {
        let mut stmt = conn.prepare(
            "SELECT o.id, o.enabled, o.imported_at FROM local_dict_dicts o JOIN local_dict_dicts n ON n.id = ?1
             WHERE o.id <> n.id AND o.building = 0 AND o.language = n.language
               AND (o.source_id = ?2 OR (o.source_id IS NULL AND o.title = n.title))
             ORDER BY o.position, o.imported_at, o.id",
        )?;
        let rows = stmt.query_map(params![id, source], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect::<std::result::Result<_, _>>()?
    };
    let tx = conn.transaction()?;
    tx.execute("UPDATE local_dict_dicts SET source_id = ?1 WHERE id = ?2", params![source, id])?;
    if let Some((old_id, enabled, imported_at)) = old.first() {
        // `imported_at` is the order of dictionaries the user hasn't ordered.
        tx.execute(
            "UPDATE local_dict_dicts SET enabled = ?1, imported_at = ?2, position = (SELECT position FROM local_dict_dicts WHERE id = ?3)
             WHERE id = ?4",
            params![enabled, imported_at, old_id, id],
        )?;
    }
    for (o, ..) in &old {
        tx.execute("UPDATE local_dict_dicts SET building = 2 WHERE id = ?1", [o])?;
    }
    tx.commit()?;
    Ok(())
}

/// What `reconcile` did.
#[derive(Debug, Default)]
pub struct Reconciled {
    /// The user's dictionary order changed on another device.
    pub reordered: bool,
    /// Titles imported from an archive that arrived by sync.
    pub imported: Vec<String>,
    /// Local indexes removed because the dictionary was deleted on another device.
    pub removed: usize,
    pub errors: Vec<String>,
}

/// Bring local dictionary indexes in line with the synced `dictionaries` rows (SPEC §9.6): import the ones whose archive is
/// on this device but which have no index yet, or one from an older importer, and drop indexes whose row is a tombstone.
pub fn reconcile(conn: &mut Connection, live: &[alst_core::DictionaryRow], deleted: &[String], media: &alst_core::media::MediaDir) -> Result<Reconciled> {
    let one = BUILDING.lock().unwrap_or_else(|e| e.into_inner());
    let mut out = Reconciled::default();
    // Left by an import that was interrupted: no other is running.
    conn.execute("UPDATE local_dict_dicts SET building = 2 WHERE building = 1", [])?;
    for id in deleted {
        // The caller's lists are from before the wait for another import, which may have added this one again.
        let sql = "UPDATE local_dict_dicts SET building = 2 WHERE source_id = ?1 AND building = 0 AND NOT EXISTS (SELECT 1 FROM dictionaries WHERE id = ?1 AND deleted = 0)";
        out.removed += conn.execute(sql, [id])?;
    }
    let have: HashSet<String> = {
        let mut stmt = conn.prepare("SELECT source_id FROM local_dict_dicts WHERE source_id IS NOT NULL AND building = 0 AND format >= ?1")?;
        stmt.query_map([FORMAT], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?
    };
    let now = alst_core::hlc::wall_ms() as i64;
    for d in live.iter().filter(|d| !have.contains(&d.id)) {
        if conn.query_row("SELECT count(*) FROM dictionaries WHERE id = ?1 AND deleted = 1", [&d.id], |r| r.get::<_, i64>(0))? > 0 {
            continue;
        }
        let Some(path) = media.path(&d.media_hash).filter(|p| p.is_file()) else { continue };
        let result = std::fs::read(&path).map_err(|e| fmt(e)).and_then(|bytes| build(conn, &bytes, &d.language, now));
        match result {
            Ok(info) => {
                replace(conn, info.id, &d.id)?;
                out.imported.push(info.title);
            }
            Err(e) => out.errors.push(format!("{}: {e}", d.title)),
        }
    }
    out.reordered = apply_order(conn)?;
    drop(one);
    clear_replaced(conn)?;
    Ok(out)
}

/// Collapse JMdict-style rule tags to the condition names the deinflector uses (`v5k` → `v5`, …).
fn normalize_rules(rules: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for t in rules.split_whitespace() {
        let n = match t {
            t if t.starts_with("v5") => "v5",
            "v1-s" => "v1",
            t if t.starts_with("vs-") => "vs",
            "adj-ix" => "adj-i",
            t => t,
        };
        if !out.contains(&n) {
            out.push(n);
        }
    }
    out.join(" ")
}

/// Import `term_meta_bank_*.json` rows: `[term, mode, data]` with mode `freq` or `pitch` (others ignored).
/// Stored data: freq → `{value, display?}`, pitch → `{pitches: [{position, nasal?, devoice?}]}`; the reading
/// (when the bank gives one) goes in its own column.
fn import_meta<R: Read + std::io::Seek>(conn: &mut Connection, zip: &mut zip::ZipArchive<R>, dict_id: i64) -> Result<i64> {
    let mut count = 0;
    let mut pace = Pace::new();
    let mut write = |rows: &mut Vec<(String, String, String, Value)>, pace: &mut Pace| -> Result<()> {
        let started = Instant::now();
        let tx = conn.transaction()?;
        {
            let mut insert = tx.prepare_cached("INSERT INTO local_dict_meta (dict_id, term, reading, mode, data) VALUES (?1, ?2, ?3, ?4, ?5)")?;
            for (term, reading, mode, data) in rows.iter() {
                insert.execute(params![dict_id, term, reading, mode, data.to_string()])?;
            }
        }
        tx.commit()?;
        pace.took(started.elapsed());
        count += rows.len() as i64;
        rows.clear();
        Ok(())
    };
    let mut rows = Vec::new();
    for bank in banks(zip, "term_meta_bank_") {
        each_row(&read_file(zip, &bank)?, |row| {
            let (Some(term), Some(mode), Some(data)) = (row.first().and_then(Value::as_str), row.get(1).and_then(Value::as_str), row.get(2)) else {
                return Ok(());
            };
            let parsed = match mode {
                "freq" => parse_freq(data),
                "pitch" => parse_pitch(data),
                _ => None,
            };
            rows.extend(parsed.filter(|_| !term.is_empty()).map(|(reading, data)| (term.to_string(), reading, mode.to_string(), data)));
            if rows.len() < pace.rows { Ok(()) } else { write(&mut rows, &mut pace) }
        })?;
    }
    write(&mut rows, &mut pace)?;
    Ok(count)
}

fn freq_value(v: &Value) -> Option<(i64, Option<String>)> {
    match v {
        Value::Number(n) => Some((n.as_f64()? as i64, None)),
        Value::Object(o) => Some((o.get("value")?.as_f64()? as i64, o.get("displayValue").and_then(Value::as_str).map(String::from))),
        _ => None,
    }
}

fn parse_freq(data: &Value) -> Option<(String, Value)> {
    let (reading, inner) = match data {
        Value::Object(o) if o.contains_key("frequency") => (o.get("reading").and_then(Value::as_str).unwrap_or("").to_string(), o.get("frequency")?),
        other => (String::new(), other),
    };
    let (value, display) = freq_value(inner)?;
    let mut d = serde_json::json!({ "value": value });
    if let Some(display) = display {
        d["display"] = display.into();
    }
    Some((reading, d))
}

fn parse_pitch(data: &Value) -> Option<(String, Value)> {
    let reading = data.get("reading")?.as_str()?.to_string();
    let pitches: Vec<Value> = data
        .get("pitches")?
        .as_array()?
        .iter()
        .filter_map(|p| {
            let mut o = serde_json::Map::new();
            o.insert("position".into(), p.get("position")?.clone());
            for k in ["nasal", "devoice"] {
                if let Some(v) = p.get(k).filter(|v| !v.is_null()) {
                    o.insert(k.into(), v.clone());
                }
            }
            Some(Value::Object(o))
        })
        .collect();
    if pitches.is_empty() {
        return None;
    }
    Some((reading.clone(), serde_json::json!({ "reading": reading, "pitches": pitches })))
}

fn bank_number(name: &str) -> u64 {
    name.chars().filter(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0)
}

fn read_file<R: Read + std::io::Seek>(zip: &mut zip::ZipArchive<R>, name: &str) -> Result<Vec<u8>> {
    let f = zip.by_name(name).map_err(|_| fmt(format!("missing {name}")))?;
    let mut buf = Vec::new();
    f.take(MAX_FILE_BYTES).read_to_end(&mut buf).map_err(fmt)?;
    Ok(buf)
}

pub fn list(conn: &Connection) -> Result<Vec<DictInfo>> {
    let mut stmt =
        conn.prepare("SELECT id, title, revision, language, enabled, entry_count, rules_imported, (SELECT count(*) FROM local_dict_meta m WHERE m.dict_id = local_dict_dicts.id), source_id,
             -- Looks at the first entries only: it asks for the parts that older imports ran together.
             format < ?1 AND source_id IS NULL AND EXISTS (SELECT 1 FROM (SELECT tags, glossary FROM local_dict_entries e
                WHERE e.dict_id = local_dict_dicts.id LIMIT 2000) WHERE tags LIKE '%non-lemma%' OR glossary LIKE '%Wiktionary | Kaikki%')
         FROM local_dict_dicts WHERE building = 0 ORDER BY position, imported_at, id")?;
    let rows = stmt.query_map([FORMAT], |r| {
        Ok(DictInfo {
            id: r.get(0)?,
            title: r.get(1)?,
            revision: r.get(2)?,
            language: r.get(3)?,
            enabled: r.get::<_, i64>(4)? != 0,
            entry_count: r.get(5)?,
            rules_imported: r.get::<_, i64>(6)? != 0,
            meta_count: r.get(7)?,
            source_id: r.get(8)?,
            needs_reimport: r.get(9)?,
        })
    })?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

/// Synced setting with the user's dictionary order, one list for all languages (SPEC §7).
const ORDER_SETTING: &str = "dictionaries.order";
/// `position` of a dictionary the order doesn't mention: the column's default (migration 0009).
const UNORDERED: i64 = 1_000_000;

/// How the order names a dictionary: by its synced row where it has one, and by title, so the entry also fits the same
/// dictionary imported separately on another device, or imported again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct OrderEntry {
    source: Option<String>,
    title: String,
}

/// Local dictionaries in their current order: `(id, entry)`.
fn ordered(conn: &Connection) -> Result<Vec<(i64, OrderEntry)>> {
    let mut stmt = conn.prepare("SELECT id, source_id, title FROM local_dict_dicts WHERE building = 0 ORDER BY position, imported_at, id")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, OrderEntry { source: r.get(1)?, title: r.get(2)? })))?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

fn saved_order(conn: &Connection) -> Result<Vec<OrderEntry>> {
    let text: Option<String> =
        conn.query_row("SELECT value FROM settings WHERE id = ?1 AND deleted = 0", [ORDER_SETTING], |r| r.get(0)).optional()?;
    Ok(text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default())
}

/// Save a new order: `ids` first, then any local dictionary it leaves out. Entries for dictionaries that only other
/// devices have are kept, at the end.
pub fn set_order(store: &mut alst_core::Store, ids: &[i64]) -> Result<()> {
    let conn = store.local_conn();
    let mut local = ordered(conn)?;
    local.sort_by_key(|(id, _)| ids.iter().position(|x| x == id).unwrap_or(usize::MAX)); // stable: the rest keep their order
    let mut order: Vec<OrderEntry> = local.into_iter().map(|(_, e)| e).collect();
    for e in saved_order(conn)? {
        if !order.iter().any(|o| o.title == e.title) {
            order.push(e);
        }
    }
    let value = serde_json::to_value(order).map_err(fmt)?;
    store.set_setting(ORDER_SETTING, &value)?;
    apply_order(store.local_conn())?;
    Ok(())
}

/// Bring local positions in line with the synced order: after an import, and after sync. Returns whether any changed.
pub fn apply_order(conn: &Connection) -> Result<bool> {
    let saved = saved_order(conn)?;
    let mut changed = 0;
    for (id, e) in ordered(conn)? {
        let at = saved.iter().position(|s| *s == e).or_else(|| saved.iter().position(|s| s.title == e.title));
        // One the order doesn't mention goes last, also if an earlier order did mention it.
        let at = at.map_or(UNORDERED, |i| i as i64);
        changed += conn.execute("UPDATE local_dict_dicts SET position = ?1 WHERE id = ?2 AND position <> ?1", params![at, id])?;
    }
    Ok(changed > 0)
}

/// The synced row id of a local dictionary, if it has one.
pub fn source_of(conn: &Connection, id: i64) -> Result<Option<String>> {
    Ok(conn.query_row("SELECT source_id FROM local_dict_dicts WHERE id = ?1", [id], |r| r.get(0)).unwrap_or(None))
}

/// Take a dictionary out of use at once. `clear_replaced` removes its entries, which takes long; if that is interrupted, the
/// next start finishes it.
pub fn delete(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("UPDATE local_dict_dicts SET building = 2 WHERE id = ?1", [id])?;
    Ok(())
}

pub fn set_enabled(conn: &Connection, id: i64, enabled: bool) -> Result<()> {
    conn.execute("UPDATE local_dict_dicts SET enabled = ?1 WHERE id = ?2", params![enabled as i64, id])?;
    Ok(())
}

// `reading <> ''` repeats the condition of the partial index on `reading`. Without it SQLite can't use that index and
// walks every entry of every enabled dictionary (half a second for two large ones).
const LOOKUP_SQL: &str = "SELECT d.id, d.title, e.term, e.reading, e.tags, e.score, e.glossary, e.data, e.rules, d.target_language
     FROM local_dict_entries e JOIN local_dict_dicts d ON d.id = e.dict_id
     WHERE d.enabled = 1 AND d.building = 0 AND d.language = ?1 AND (e.term_lc = ?2 OR (e.reading <> '' AND e.reading = ?3))
     ORDER BY d.position, d.imported_at, d.id, e.score DESC, e.id LIMIT ?4";
const FORM_SQL: &str = "SELECT d.id, d.title, e.term, e.reading, e.tags, e.score, e.glossary, e.data, e.rules
     FROM local_dict_entries e JOIN local_dict_dicts d ON d.id = e.dict_id
     WHERE d.enabled = 1 AND d.building = 0 AND d.language = ?1 AND (e.term_lc = ?2 OR (e.reading <> '' AND e.reading IN (?2, ?3, ?4)))
     ORDER BY d.position, d.imported_at, d.id, e.score DESC, e.id LIMIT 60";

/// The first eight columns of `LOOKUP_SQL` and `FORM_SQL`.
fn result(r: &rusqlite::Row) -> rusqlite::Result<LookupResult> {
    let data = entry::Data::from_text(r.get_ref(7)?.as_str()?);
    let mut glossary: Vec<String> = serde_json::from_str(r.get_ref(6)?.as_str()?).unwrap_or_default();
    if glossary.is_empty() {
        let say = |f: &FormOf| if f.labels.is_empty() { f.term.clone() } else { format!("{}: {}", f.term, f.labels.join("; ")) };
        glossary = data.form_of.iter().map(say).collect();
    }
    Ok(LookupResult {
        dict_id: r.get(0)?,
        dict_title: r.get(1)?,
        term: r.get(2)?,
        reading: r.get(3)?,
        tags: r.get(4)?,
        score: r.get(5)?,
        glossary,
        sense_labels: data.sense_labels,
        notes: data.notes,
        form_of: data.form_of,
    })
}

/// Exact headword (case-insensitive) or reading matches in the enabled dictionaries of `language`,
/// in dictionary order, then by score.
pub fn lookup(conn: &Connection, language: &str, query: &str, limit: usize) -> Result<Vec<LookupResult>> {
    Ok(find(conn, language, query, limit)?.into_iter().map(|f| f.result).collect())
}

/// Whether the enabled dictionaries of a language have a word, by its lower-case form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Has {
    No,
    /// Only with capitals: María, ONU.
    Name,
    Word,
}

/// Asks for one word at a time; keep it for many.
pub struct WordCheck<'a>(rusqlite::Statement<'a>, &'a str);

impl<'a> WordCheck<'a> {
    pub fn new(conn: &'a Connection, language: &'a str) -> Result<Self> {
        let sql = "SELECT max(e.term = e.term_lc) FROM local_dict_entries e JOIN local_dict_dicts d ON d.id = e.dict_id
                   WHERE e.term_lc = ?1 AND d.language = ?2 AND d.enabled = 1 AND d.building = 0";
        Ok(WordCheck(conn.prepare(sql)?, language))
    }

    pub fn has(&mut self, word: &str) -> Result<Has> {
        let plain: Option<bool> = self.0.query_row([word, self.1], |r| r.get(0))?;
        Ok(match plain {
            None => Has::No,
            Some(false) => Has::Name,
            Some(true) => Has::Word,
        })
    }
}

/// Whether a word is fit for a question about vocabulary (SPEC §3.4): no name in any enabled dictionary of the language, however
/// rare its other senses (*juan* is also slang for a policeman), and neither a vulgar word nor a form of one. A word counts as
/// vulgar if that is what a dictionary's first entry for it says, of the word or of its first two senses: common words have
/// vulgar senses too, further down.
pub fn fit_to_ask(conn: &Connection, language: &str, word: &str) -> Result<bool> {
    fn vulgar(labels: &str) -> bool {
        labels.split(|c: char| !c.is_alphabetic()).any(|l| l == "vulg" || l == "vulgar")
    }
    let mut stmt = conn.prepare_cached(
        "SELECT e.dict_id, e.term = e.term_lc, e.tags, e.data FROM local_dict_entries e JOIN local_dict_dicts d ON d.id = e.dict_id
         WHERE e.term_lc = ?1 AND d.language = ?2 AND d.enabled = 1 AND d.building = 0 ORDER BY e.dict_id, e.score DESC, e.id",
    )?;
    // (no name, not vulgar, the dictionary forms it is a form of)
    let mut look = |word: &str| -> Result<(bool, bool, Vec<String>)> {
        let mut found = (true, true, vec![]);
        let mut seen = None;
        let mut rows = stmt.query([word, language])?;
        while let Some(r) = rows.next()? {
            let dict: i64 = r.get(0)?;
            if !r.get::<_, bool>(1)? {
                found.0 = false;
            } else if seen.replace(dict) != Some(dict) {
                let data = entry::Data::from_text(&r.get::<_, String>(3)?);
                found.1 &= !vulgar(&r.get::<_, String>(2)?) && !data.sense_labels.iter().take(2).any(|l| vulgar(l));
                found.2.extend(data.form_of.into_iter().map(|f| f.term));
            }
        }
        Ok(found)
    };
    let (no_name, decent, forms) = look(word)?;
    if !(no_name && decent) {
        return Ok(false);
    }
    for f in forms {
        if !look(&f)?.1 {
            return Ok(false);
        }
    }
    Ok(true)
}

struct Found {
    result: LookupResult,
    rules: String,
    /// The definitions are in the language itself.
    monolingual: bool,
}

fn find(conn: &Connection, language: &str, query: &str, limit: usize) -> Result<Vec<Found>> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(vec![]);
    }
    let mut stmt = conn.prepare_cached(LOOKUP_SQL)?;
    let rows = stmt.query_map(params![language, q.to_lowercase(), q, limit as i64], |r| {
        Ok(Found { result: result(r)?, rules: r.get(8)?, monolingual: r.get_ref(9)?.as_str()? == language })
    })?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

/// What the dictionaries say about a word as it stands in a text.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WordLookup {
    /// Entries for the word itself.
    pub entries: Vec<LookupResult>,
    /// The dictionary forms it can be a form of, most likely first.
    pub forms: Vec<DictionaryForm>,
    /// The word is also a dictionary form itself, such as *puesto* (a noun, and a form of *poner*).
    pub headword: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DictionaryForm {
    pub term: String,
    /// "third-person plural preterite of hablar"
    pub description: String,
    /// "third-person plural preterite", for beside the term. Empty if there is nothing to say but that it is a form.
    pub relation: String,
    /// The dictionary form's own entries, in dictionary order. Empty if no enabled dictionary has it.
    pub entries: Vec<LookupResult>,
}

impl WordLookup {
    /// The one dictionary form this word must belong to, or `None` if it has several or is one itself.
    pub fn only_form(&self) -> Option<&str> {
        match self.forms.as_slice() {
            [f] if !self.headword => Some(&f.term),
            _ => None,
        }
    }

    /// The entries that say what the word means, best first: its own, or else its only dictionary form's.
    pub fn meaning(&self) -> &[LookupResult] {
        match self.forms.as_slice() {
            [f] if !self.headword => &f.entries,
            _ => &self.entries,
        }
    }
}

/// Look up a word with the dictionary forms it can be (SPEC §7). One dictionary decides about those, because dictionaries
/// disagree: the first in the user's order, but one that explains in another language goes before one in the word's own.
/// The labels are English grammar terms, and those of a monolingual dictionary have been through a translation.
pub fn lookup_word(conn: &Connection, language: &str, query: &str, table: &FormTable, wording: &str) -> Result<WordLookup> {
    let word = query.trim();
    let lower = word.to_lowercase();
    let same = |a: &str| a.to_lowercase() == lower;
    let mut found = find(conn, language, word, 60)?;
    // Names share the spelling of common words (the surname Casas): they come last and don't count, unless there is no other.
    let is_name = |f: &Found| same(&f.result.term) && f.result.term != lower;
    let names = if found.iter().all(is_name) { 0 } else { found.iter().filter(|f| is_name(f)).count() };
    if names > 0 {
        found.sort_by_key(is_name);
    }
    let counts = found.len() - names;
    let name_entries = found.split_off(counts).into_iter().filter(|f| f.result.form_of.is_empty());
    let (links, own): (Vec<Found>, Vec<Found>) = found.into_iter().partition(|f| !f.result.form_of.is_empty());
    let links: Vec<Found> = links.into_iter().filter(|f| same(&f.result.term)).collect();
    // A word isn't a form of itself, nor of an idiom it stands in: "vino" is listed under "llamar al pan, pan, y al vino, vino".
    let useful = |f: &&FormOf| !same(&f.term) && !mentions(&f.term, &lower);
    let first = |only_useful: bool| {
        let says = links.iter().filter(|l| !only_useful || l.result.form_of.iter().any(|f| useful(&f)));
        says.min_by_key(|f| f.monolingual).map(|f| f.result.dict_id) // the first of the equal ones
    };
    // A dictionary with none but such links names no form, so the next one does; it can still say the word is one itself.
    let (preferred, decides) = (first(false), first(true));
    let mut terms: Vec<(&str, Vec<String>)> = Vec::new();
    for f in links.iter().filter(|f| Some(f.result.dict_id) == decides).flat_map(|f| &f.result.form_of).filter(useful) {
        match terms.iter_mut().find(|(t, _)| *t == f.term) {
            Some((_, labels)) => labels.extend(f.labels.iter().cloned()),
            None => terms.push((&f.term, f.labels.clone())),
        }
    }
    let mut out = WordLookup::default();
    for (term, labels) in &terms {
        out.forms.push(DictionaryForm { term: term.to_string(), description: table.describe(wording, word, term, labels), relation: table.describe_briefly(wording, word, labels), entries: definitions(conn, language, term)? });
    }
    // Some dictionaries also spell the link out as an entry: "Participio irregular de poner."
    let restates = |f: &Found| {
        links.iter().any(|l| {
            !f.rules.is_empty() && l.rules == f.rules && l.result.form_of.iter().any(|form| f.result.glossary.iter().all(|g| mentions(g, &form.term)))
        })
    };
    let own: Vec<Found> = own.into_iter().filter(|f| !restates(f)).collect();
    out.headword = own.iter().any(|f| decides.is_none() || [preferred, decides].contains(&Some(f.result.dict_id)));
    out.entries = own.into_iter().chain(name_entries).map(|f| f.result).collect();
    Ok(out)
}

/// `text` has `word` among other words.
fn mentions(text: &str, word: &str) -> bool {
    text != word && text.split(|c: char| !c.is_alphanumeric()).any(|w| w == word)
}

/// The entries that define a dictionary form. One that is only a variant itself has those of the word it is a variant of.
fn definitions(conn: &Connection, language: &str, term: &str) -> Result<Vec<LookupResult>> {
    let (links, own): (Vec<LookupResult>, Vec<LookupResult>) =
        lookup(conn, language, term, 60)?.into_iter().partition(|r| !r.form_of.is_empty());
    match links.iter().flat_map(|r| &r.form_of).find(|f| f.term != term) {
        Some(f) if own.is_empty() => Ok(lookup(conn, language, &f.term, 60)?.into_iter().filter(|r| r.form_of.is_empty()).collect()),
        _ => Ok(own),
    }
}

/// A meta row for a term (`mode` = `freq` or `pitch`) from the enabled dictionaries of `language`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetaResult {
    pub dict_id: i64,
    pub dict_title: String,
    pub term: String,
    pub reading: String,
    pub mode: String,
    pub data: Value,
}

/// Meta rows for `term` (SPEC §16.7). With `reading`, rows for that reading or for no particular reading.
pub fn meta(conn: &Connection, language: &str, term: &str, reading: Option<&str>, mode: &str) -> Result<Vec<MetaResult>> {
    let mut stmt = conn.prepare(
        "SELECT d.id, d.title, m.term, m.reading, m.mode, m.data
         FROM local_dict_meta m JOIN local_dict_dicts d ON d.id = m.dict_id
         WHERE d.enabled = 1 AND d.building = 0 AND d.language = ?1 AND m.term = ?2 AND m.mode = ?3
           AND (?4 IS NULL OR m.reading = '' OR m.reading = ?4)
         ORDER BY d.position, d.imported_at, d.id, m.id",
    )?;
    let rows = stmt.query_map(params![language, term, mode, reading], |r| {
        let data: String = r.get(5)?;
        Ok(MetaResult {
            dict_id: r.get(0)?,
            dict_title: r.get(1)?,
            term: r.get(2)?,
            reading: r.get(3)?,
            mode: r.get(4)?,
            data: serde_json::from_str(&data).unwrap_or(Value::Null),
        })
    })?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

/// One matched span of the scanned text (SPEC §16.6).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanResult {
    /// The text that matched (a prefix of the scanned text).
    pub matched: String,
    /// Dictionary headword.
    pub lemma: String,
    pub reading: String,
    /// How `matched` inflects from the headword, in conjugation order.
    pub reasons: Vec<String>,
    pub entries: Vec<LookupResult>,
    /// Best (lowest) frequency rank over the enabled dictionaries, if any dictionary has one.
    pub frequency: Option<i64>,
}

fn kana_shift(s: &str, to_hiragana: bool) -> String {
    s.chars()
        .map(|c| match (c, to_hiragana) {
            ('\u{30A1}'..='\u{30F6}', true) => char::from_u32(c as u32 - 0x60).unwrap_or(c),
            ('\u{3041}'..='\u{3096}', false) => char::from_u32(c as u32 + 0x60).unwrap_or(c),
            _ => c,
        })
        .collect()
}

struct Row {
    result: LookupResult,
    rules: HashSet<String>,
}

fn query_form(conn: &Connection, language: &str, form: &str) -> Result<Vec<Row>> {
    let mut stmt = conn.prepare_cached(FORM_SQL)?;
    let lc = form.to_lowercase();
    let rows = stmt.query_map(params![language, lc, kana_shift(form, true), kana_shift(form, false)], |r| {
        let rules: String = r.get(8)?;
        Ok(Row {
            result: result(r)?,
            rules: rules.split_whitespace().map(String::from).collect(),
        })
    })?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

fn frequency(conn: &Connection, language: &str, term: &str, reading: &str) -> Result<Option<i64>> {
    let mut stmt = conn.prepare_cached(
        "SELECT min(json_extract(m.data, '$.value'))
         FROM local_dict_meta m JOIN local_dict_dicts d ON d.id = m.dict_id
         WHERE d.enabled = 1 AND d.building = 0 AND d.language = ?1 AND m.term = ?2 AND m.mode = 'freq' AND (m.reading = '' OR m.reading = ?3)",
    )?;
    Ok(stmt.query_row(params![language, term, reading], |r| r.get::<_, Option<i64>>(0))?)
}

/// Find dictionary entries for the start of `text` (SPEC §16.6): every prefix from the longest
/// (at most `max_len` characters) down, tried as written, kana-normalised and deinflected, and
/// validated against the entries' `rules`. Stops after the longest prefix with results plus two
/// shorter ones. Sorted by match length, then frequency, then dictionary order.
pub fn lookup_scan(conn: &Connection, language: &str, deinflector: Option<&Deinflector>, text: &str, max_len: usize) -> Result<Vec<ScanResult>> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let rank: HashMap<i64, usize> = ordered(conn)?.into_iter().enumerate().map(|(i, (id, _))| (id, i)).collect();
    let rank = |id: i64| rank.get(&id).copied().unwrap_or(usize::MAX);
    let mut out: Vec<(ScanResult, usize)> = Vec::new(); // (result, rank of its first dictionary)
    let mut cache: HashMap<String, Vec<Row>> = HashMap::new();
    let mut hits = 0;
    for len in (1..=chars.len().min(max_len)).rev() {
        let end = chars.get(len).map_or(text.len(), |c| c.0);
        let prefix = &text[..end];
        if prefix.chars().all(char::is_whitespace) {
            continue;
        }
        let mut forms: Vec<(String, Vec<String>, HashSet<String>, bool)> = Vec::new(); // text, reasons, conditions, deinflected
        let hira = kana_shift(prefix, true);
        for base in [prefix.to_string(), hira].iter().collect::<Vec<_>>() {
            match deinflector {
                Some(d) => {
                    for c in d.deinflect(base) {
                        let deinflected = !c.reasons.is_empty();
                        forms.push((c.text, c.reasons, c.conditions.into_iter().collect(), deinflected));
                    }
                }
                None => forms.push((base.clone(), vec![], HashSet::new(), false)),
            }
        }
        // (headword, reading) → result for this prefix
        let mut found: Vec<ScanResult> = Vec::new();
        let mut seen_forms: HashSet<(String, Vec<String>, Vec<String>)> = HashSet::new();
        for (form, reasons, conds, deinflected) in forms {
            let mut cond_key: Vec<String> = conds.iter().cloned().collect();
            cond_key.sort();
            if !seen_forms.insert((form.clone(), reasons.clone(), cond_key)) {
                continue;
            }
            if !cache.contains_key(&form) {
                cache.insert(form.clone(), query_form(conn, language, &form)?);
            }
            for row in &cache[&form] {
                if deinflected && !row.rules.iter().any(|r| conds.contains(r)) {
                    continue;
                }
                let key = (row.result.term.as_str(), row.result.reading.as_str());
                match found.iter_mut().find(|f| (f.lemma.as_str(), f.reading.as_str()) == key) {
                    Some(f) => {
                        if !f.entries.iter().any(|e| e.dict_id == row.result.dict_id && e.glossary == row.result.glossary) {
                            f.entries.push(row.result.clone());
                        }
                    }
                    None => found.push(ScanResult {
                        matched: prefix.to_string(),
                        lemma: row.result.term.clone(),
                        reading: row.result.reading.clone(),
                        reasons: reasons.clone(),
                        entries: vec![row.result.clone()],
                        frequency: None,
                    }),
                }
            }
        }
        if found.is_empty() {
            continue;
        }
        for mut f in found {
            f.frequency = frequency(conn, language, &f.lemma, &f.reading)?;
            // Entries were collected form by form; within a dictionary they keep that order.
            f.entries.sort_by_key(|e| rank(e.dict_id));
            let first_dict = f.entries.first().map_or(usize::MAX, |e| rank(e.dict_id));
            out.push((f, first_dict));
        }
        hits += 1;
        if hits >= 3 {
            break;
        }
    }
    out.sort_by(|(a, da), (b, db)| {
        b.matched
            .chars()
            .count()
            .cmp(&a.matched.chars().count())
            .then(a.frequency.unwrap_or(i64::MAX).cmp(&b.frequency.unwrap_or(i64::MAX)))
            .then(da.cmp(db))
    });
    Ok(out.into_iter().map(|(r, _)| r).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::{ZipWriter, write::SimpleFileOptions};

    fn make_zip(files: &[(&str, &str)]) -> Vec<u8> {
        let mut z = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, body) in files {
            z.start_file(*name, SimpleFileOptions::default()).unwrap();
            z.write_all(body.as_bytes()).unwrap();
        }
        z.finish().unwrap().into_inner()
    }

    fn v3() -> Vec<u8> {
        make_zip(&[
            ("index.json", r#"{"title":"Mini ES-EN","format":3,"revision":"r1"}"#),
            (
                "term_bank_1.json",
                r#"[["Gato","","n m",[],5,["cat","male cat"],1,""],
                    ["gato","","n m",[],9,[{"type":"structured-content","content":[{"tag":"ul","content":[{"tag":"li","content":"jack (tool)"},{"tag":"li","content":["car ","jack"]}]}]}],2,""],
                    ["vacío","","",[],0,[],3,""]]"#,
            ),
            ("term_bank_2.json", r#"[["perro","","n",[],1,[{"type":"text","text":"dog"},{"type":"image","path":"x.png"}],4,""]]"#),
            ("term_meta_bank_1.json", "[]"),
        ])
    }

    #[test]
    fn imports_and_looks_up() {
        let mut conn = alst_core::db::open_in_memory().unwrap();
        let info = import(&mut conn, &v3(), "es", 1).unwrap();
        assert_eq!((info.title.as_str(), info.entry_count), ("Mini ES-EN", 3)); // empty glossary skipped
        let r = lookup(&conn, "es", "  GATO ", 10).unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].glossary, vec!["jack (tool)\ncar jack"], "higher score first, structured content flattened");
        assert_eq!(r[1].glossary, vec!["cat", "male cat"]);
        assert_eq!(lookup(&conn, "es", "perro", 10).unwrap()[0].glossary, vec!["dog"]);
        assert!(lookup(&conn, "es", "nada", 10).unwrap().is_empty());
        assert!(lookup(&conn, "fr", "gato", 10).unwrap().is_empty(), "language filter");
    }

    #[test]
    fn format_1_rows_and_reading_lookup() {
        let mut conn = alst_core::db::open_in_memory().unwrap();
        let z = make_zip(&[
            ("index.json", r#"{"title":"Old","format":1}"#),
            ("term_bank_1.json", r#"[["漢字","かんじ","n","",0,"kanji","Chinese characters"]]"#),
        ]);
        import(&mut conn, &z, "ja", 1).unwrap();
        let r = lookup(&conn, "ja", "かんじ", 5).unwrap();
        assert_eq!((r[0].term.as_str(), r[0].glossary.clone()), ("漢字", vec!["kanji".to_string(), "Chinese characters".into()]));
    }

    // ---- Japanese: a hand-made fixture dictionary (own wording, no JMdict data) --------------------------

    fn ja_dict() -> Vec<u8> {
        make_zip(&[
            ("index.json", r#"{"title":"Fixture JA","format":3,"revision":"t"}"#),
            (
                "term_bank_1.json",
                r#"[
                ["食べる","たべる","v1",   "v1",    10,["to eat"],1,""],
                ["書く","かく","v5",       "v5k",   10,["to write"],2,""],
                ["帰る","かえる","v5",     "v5r",   10,["to return home"],3,""],
                ["見る","みる","v1",       "v1",    10,["to see"],4,""],
                ["勉強","べんきょう","n",  "vs",    10,["study"],5,""],
                ["高い","たかい","adj",    "adj-i", 10,["tall","expensive"],6,""],
                ["良い","よい","adj",      "adj-i", 10,["good"],7,""],
                ["いい","いい","adj",      "adj-i", 9,["good (colloquial)"],8,""],
                ["行く","いく","v5",       "v5k-s", 10,["to go"],9,""],
                ["来る","くる","vk",       "vk",    10,["to come"],10,""],
                ["読む","よむ","v5",       "v5m",   10,["to read"],11,""],
                ["する","する","vs",       "vs-i",  10,["to do"],12,""],
                ["猫","ねこ","n",         "",      10,["cat"],13,""],
                ["ビール","びーる","n",    "",      10,["beer"],14,""],
                ["橋","はし","n",          "",      10,["bridge"],15,""],
                ["箸","はし","n",          "",      10,["chopsticks"],16,""],
                ["食","しょく","n",       "",      10,["food; eating"],17,""]
                ]"#,
            ),
            (
                "term_meta_bank_1.json",
                r#"[["橋","freq",{"reading":"はし","frequency":{"value":900,"displayValue":"900"}}],
                    ["箸","freq",{"reading":"はし","frequency":4000}],
                    ["猫","freq",1200],
                    ["橋","pitch",{"reading":"はし","pitches":[{"position":2}]}],
                    ["箸","pitch",{"reading":"はし","pitches":[{"position":1,"nasal":[1],"devoice":2}]}],
                    ["猫","ipa",{"reading":"ねこ","transcriptions":[]}]]"#,
            ),
        ])
    }

    fn rules() -> Deinflector {
        Deinflector::from_json(include_str!("../../../extensions/lang-ja/deinflect.json")).unwrap()
    }

    fn scan(conn: &Connection, text: &str) -> Vec<ScanResult> {
        lookup_scan(conn, "ja", Some(&rules()), text, 20).unwrap()
    }

    fn ja_conn() -> Connection {
        let mut conn = alst_core::db::open_in_memory().unwrap();
        let info = import(&mut conn, &ja_dict(), "ja", 1).unwrap();
        assert!(info.rules_imported);
        assert_eq!((info.entry_count, info.meta_count), (17, 5), "ipa rows are skipped");
        conn
    }

    #[test]
    fn rules_are_normalised_and_meta_imported() {
        let conn = ja_conn();
        let rules: String = conn.query_row("SELECT rules FROM local_dict_entries WHERE term = '行く'", [], |r| r.get(0)).unwrap();
        assert_eq!(rules, "v5");
        let rules: String = conn.query_row("SELECT rules FROM local_dict_entries WHERE term = 'する'", [], |r| r.get(0)).unwrap();
        assert_eq!(rules, "vs");
        let f = meta(&conn, "ja", "橋", Some("はし"), "freq").unwrap();
        assert_eq!(f[0].data["value"], 900);
        assert_eq!(f[0].data["display"], "900");
        assert_eq!(meta(&conn, "ja", "猫", None, "freq").unwrap()[0].data["value"], 1200);
        let p = meta(&conn, "ja", "箸", None, "pitch").unwrap();
        assert_eq!(p[0].data["pitches"][0]["position"], 1);
        assert_eq!(p[0].data["pitches"][0]["devoice"], 2);
        assert!(meta(&conn, "ja", "橋", Some("きょう"), "pitch").unwrap().is_empty(), "reading filter");
        assert!(meta(&conn, "es", "橋", None, "pitch").unwrap().is_empty(), "language filter");
        assert_eq!(list(&conn).unwrap()[0].meta_count, 5);
    }

    #[test]
    fn scan_finds_conjugated_forms_with_reasons() {
        let conn = ja_conn();
        let r = scan(&conn, "食べさせられたので");
        assert_eq!(r[0].matched, "食べさせられた");
        assert_eq!(r[0].lemma, "食べる");
        assert_eq!(r[0].reading, "たべる");
        assert_eq!(r[0].reasons, ["causative", "passive", "past"]);
        assert_eq!(r[0].entries[0].glossary, ["to eat"]);
        // a shorter prefix with its own result follows the longest
        assert!(r.iter().any(|x| x.matched == "食" && x.lemma == "食" && x.reasons.is_empty()));
        let r = scan(&conn, "読まされていた。");
        assert_eq!((r[0].lemma.as_str(), r[0].reasons.join(", ")), ("読む", "causative (short), passive, te, progressive, past".to_string()));
        let r = scan(&conn, "高くなかった");
        assert_eq!(r[0].lemma, "高い");
        let r = scan(&conn, "よかった");
        assert!(r.iter().any(|x| x.lemma == "良い") && r.iter().any(|x| x.lemma == "いい"));
        let r = scan(&conn, "来なかった");
        assert_eq!((r[0].lemma.as_str(), r[0].reasons.join(", ")), ("来る", "negative, past".to_string()));
        let r = scan(&conn, "行って");
        assert_eq!((r[0].lemma.as_str(), r[0].reasons.join(", ")), ("行く", "te".to_string()));
    }

    #[test]
    fn scan_validates_against_entry_rules() {
        let conn = ja_conn();
        // 帰れば: the ichidan reading (帰る v1) is rejected because the entry is godan only
        let r = scan(&conn, "帰れば");
        assert_eq!(r[0].lemma, "帰る");
        assert_eq!(r[0].reasons, ["ba-conditional"]);
        assert_eq!(r.iter().filter(|x| x.matched == "帰れば").count(), 1, "one result for the span: only the v5 reading validates");
        // 見る is ichidan: 見た finds it, and nothing finds a bare 見 headword that doesn't exist
        let r = scan(&conn, "見た");
        assert_eq!((r[0].lemma.as_str(), r[0].reasons.join(", ")), ("見る", "past".to_string()));
        assert!(r.iter().all(|x| x.lemma != "見"));
        // godan 書く does not answer to an ichidan-style rewrite (書きる) and 書いた finds it
        assert_eq!(scan(&conn, "書いた")[0].lemma, "書く");
        // a noun matches する-compounds only when tagged vs
        let r = scan(&conn, "勉強した");
        assert_eq!((r[0].matched.as_str(), r[0].lemma.as_str(), r[0].reasons.join(", ")), ("勉強した", "勉強", "past".to_string()));
        assert!(scan(&conn, "猫した").iter().all(|x| x.matched != "猫した"), "猫 is not tagged vs");
        // する itself
        assert_eq!(scan(&conn, "しなかった")[0].lemma, "する");
    }

    #[test]
    fn scan_normalises_kana_and_orders_by_length_then_frequency() {
        let conn = ja_conn();
        assert_eq!(scan(&conn, "ビール")[0].lemma, "ビール");
        assert_eq!(scan(&conn, "びーる")[0].lemma, "ビール", "hiragana query finds a katakana headword by reading");
        assert_eq!(scan(&conn, "ネコ")[0].lemma, "猫", "katakana query finds by hiragana reading");
        let r = scan(&conn, "はし");
        assert_eq!(r.iter().map(|x| x.lemma.as_str()).collect::<Vec<_>>(), ["橋", "箸"], "more frequent first");
        assert_eq!(r[0].frequency, Some(900));
    }

    #[test]
    fn scan_stops_after_longest_plus_two_shorter_and_respects_max_len() {
        let conn = ja_conn();
        let r = scan(&conn, "食べる");
        let lens: HashSet<usize> = r.iter().map(|x| x.matched.chars().count()).collect();
        assert_eq!(lens, HashSet::from([3, 1]), "食べる, then 食");
        assert!(lookup_scan(&conn, "ja", Some(&rules()), "食べさせられた", 2).unwrap().iter().all(|x| x.matched.chars().count() <= 2));
        assert!(scan(&conn, "   ").is_empty());
    }

    #[test]
    fn scan_without_deinflector_is_a_plain_lookup_and_old_dictionaries_lack_rules() {
        let conn = ja_conn();
        let r = lookup_scan(&conn, "ja", None, "食べた", 20).unwrap();
        assert!(r.iter().all(|x| x.matched != "食べた"));
        assert_eq!(r[0].matched, "食");
        // a dictionary imported before migration 0003: no rules, flagged for re-import
        conn.execute("UPDATE local_dict_entries SET rules = ''", []).unwrap();
        conn.execute("UPDATE local_dict_dicts SET rules_imported = 0", []).unwrap();
        assert!(!list(&conn).unwrap()[0].rules_imported);
        assert!(scan(&conn, "食べた").iter().all(|x| x.matched != "食べた"));
        assert_eq!(scan(&conn, "食べる")[0].lemma, "食べる", "undeflected forms still match");
    }

    #[test]
    fn lookups_never_walk_a_whole_dictionary() {
        let conn = ja_conn();
        for sql in [LOOKUP_SQL, FORM_SQL] {
            let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
            let args: Vec<&str> = (0..stmt.parameter_count()).map(|_| "1").collect();
            let plan: Vec<String> =
                stmt.query_map(rusqlite::params_from_iter(args), |r| r.get(3)).unwrap().collect::<std::result::Result<_, _>>().unwrap();
            let plan = plan.join("\n");
            assert!(!plan.contains("local_dict_entries_dict") && !plan.contains("SCAN e"), "{plan}");
            assert!(plan.contains("local_dict_entries_term") && plan.contains("local_dict_entries_reading"), "{plan}");
        }
    }

    fn small(title: &str, rows: &str) -> Vec<u8> {
        make_zip(&[
            ("index.json", &format!(r#"{{"title":"{title}","format":3}}"#)),
            ("term_bank_1.json", rows),
            ("term_meta_bank_1.json", r#"[["食べる","freq",{"reading":"たべる","frequency":5}]]"#),
        ])
    }

    #[test]
    fn results_follow_the_users_dictionary_order() {
        let path = std::env::temp_dir().join(format!("alst-dict-order-{}.db", alst_core::store::new_id()));
        let mut store = alst_core::Store::open(&path).unwrap();
        let mut conn = alst_core::db::open(&path).unwrap();
        let add = |title: &str, rows: &str| import(&mut alst_core::db::open(&path).unwrap(), &small(title, rows), "ja", 1).unwrap().id;
        let a = add("A", r#"[["食べる","たべる","","v1",1,["a: eat"],1,""],["橋","はし","","",1,["a: bridge"],2,""]]"#);
        let b = add("B", r#"[["食べる","たべる","","v1",1,["b: eat"],1,""],["箸","はし","","",1,["b: chopsticks"],2,""]]"#);
        let c = add("C", r#"[["食べる","たべる","","v1",1,["c: eat"],1,""]]"#);
        let titles = |r: &[LookupResult]| r.iter().map(|x| x.dict_title.clone()).collect::<String>();
        let all = |conn: &Connection| {
            [
                titles(&lookup(conn, "ja", "食べる", 10).unwrap()),
                titles(&scan(conn, "食べました")[0].entries),
                meta(conn, "ja", "食べる", None, "freq").unwrap().iter().map(|m| m.dict_title.clone()).collect::<String>(),
                list(conn).unwrap().iter().map(|d| d.title.clone()).collect::<String>(),
            ]
        };
        let hashi = |conn: &Connection| scan(conn, "はし").iter().map(|r| r.lemma.clone()).collect::<String>();
        assert_eq!(all(&conn), ["ABC"; 4], "import order until the user changes it");
        assert_eq!(hashi(&conn), "橋箸");

        set_order(&mut store, &[c, b, a]).unwrap();
        assert_eq!(all(&conn), ["CBA"; 4]);
        assert_eq!(hashi(&conn), "箸橋", "equal matches: the higher dictionary first");
        assert_eq!(titles(&lookup(&conn, "ja", "食べる", 1).unwrap()), "C", "the limit keeps the top dictionary");

        set_order(&mut store, &[b]).unwrap();
        assert_eq!(all(&conn), ["BCA"; 4], "dictionaries left out keep their order");
        // New dictionaries go last; importing one again (now with a stored archive) takes its old place.
        delete(&conn, b).unwrap();
        add("D", r#"[["食べる","たべる","","v1",1,["d: eat"],1,""]]"#);
        let again = add("B", r#"[["食べる","たべる","","v1",1,["b: eat"],1,""]]"#);
        replace(&mut conn, again, "hash-b").unwrap();
        assert_eq!(all(&conn), ["CADB"; 4]);
        // `reconcile` applies the order, as after a sync that brought a new one.
        let media = alst_core::media::MediaDir::new(path.with_extension("media"));
        assert!(reconcile(&mut conn, &[], &[], &media).unwrap().reordered);
        assert_eq!(all(&conn), ["BCAD"; 4]);
        assert!(!apply_order(&conn).unwrap(), "nothing left to do");
        // An order from another device that doesn't know B: it leaves its old place and goes last.
        let others: Vec<_> = saved_order(&conn).unwrap().into_iter().filter(|e| e.title != "B").collect();
        store.set_setting(ORDER_SETTING, &serde_json::to_value(others).unwrap()).unwrap();
        assert!(apply_order(&conn).unwrap());
        assert_eq!(all(&conn), ["CADB"; 4]);
        drop((store, conn));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn disable_and_delete() {
        let mut conn = alst_core::db::open_in_memory().unwrap();
        let info = import(&mut conn, &v3(), "es", 1).unwrap();
        set_enabled(&conn, info.id, false).unwrap();
        assert!(lookup(&conn, "es", "gato", 5).unwrap().is_empty());
        assert!(!list(&conn).unwrap()[0].enabled);
        set_enabled(&conn, info.id, true).unwrap();
        let rows = |conn: &Connection| -> i64 { conn.query_row("SELECT (SELECT count(*) FROM local_dict_entries) + (SELECT count(*) FROM local_dict_dicts)", [], |r| r.get(0)).unwrap() };
        let all = rows(&conn);
        delete(&conn, info.id).unwrap();
        assert!(lookup(&conn, "es", "gato", 5).unwrap().is_empty() && list(&conn).unwrap().is_empty(), "gone for the user at once");
        assert_eq!(rows(&conn), all, "the long part is left to the background");
        // The app stopped partway through that: the next start goes on.
        conn.execute("DELETE FROM local_dict_entries WHERE id = (SELECT min(id) FROM local_dict_entries)", []).unwrap();
        let media = alst_core::media::MediaDir::new(std::env::temp_dir().join("alst-dict-none"));
        reconcile(&mut conn, &[], &[], &media).unwrap();
        assert_eq!(rows(&conn), 0);
    }

    #[test]
    fn a_deleted_dictionary_can_come_back_before_its_entries_are_cleared() {
        let dir = std::env::temp_dir().join(format!("alst-dict-back-{}", alst_core::store::new_id()));
        let media = alst_core::media::MediaDir::new(dir.join("media"));
        let store = Mutex::new(alst_core::Store::open(&dir.join("a.db")).unwrap());
        let mut conn = alst_core::db::open(&dir.join("a.db")).unwrap();
        let info = import_archive(&store, &mut conn, &media, &v3(), "es", 1).unwrap();
        let hash = info.source_id.clone().unwrap();
        assert_eq!(list(&conn).unwrap()[0].source_id, Some(hash.clone()));
        delete(&conn, info.id).unwrap();
        // Added again on another device.
        let live = store.lock().unwrap().dictionaries().unwrap();
        assert_eq!(reconcile(&mut conn, &live, &[], &media).unwrap().imported.len(), 1);
        // A list of deleted dictionaries from before that doesn't take it away.
        assert_eq!(reconcile(&mut conn, &[], std::slice::from_ref(&hash), &media).unwrap().removed, 0);
        assert_eq!(lookup(&conn, "es", "perro", 5).unwrap().len(), 1);
        // Nor does an older list of live ones bring back one that was deleted since.
        delete(&conn, list(&conn).unwrap()[0].id).unwrap();
        store.lock().unwrap().delete_dictionary(&hash).unwrap();
        assert!(reconcile(&mut conn, &live, &[], &media).unwrap().imported.is_empty());
        drop((store, conn));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_transaction_of_an_import_stays_short() {
        // 100,000 rows a second on an empty index, then 10,000 when it is large, then fast again.
        let mut pace = Pace::new();
        let mut write = |per_second: usize| {
            let time = Duration::from_secs_f64(pace.rows as f64 / per_second as f64);
            pace.took(time);
            time
        };
        (0..10).for_each(|_| drop(write(100_000)));
        assert_eq!(write(100_000), TURN);
        write(10_000); // one is too long, the next ones aren't
        (0..3).for_each(|_| drop(write(10_000)));
        assert_eq!(write(10_000), TURN);
        (0..10).for_each(|_| drop(write(100_000)));
        assert_eq!(write(100_000), TURN);
        // A stall doesn't bring it to a halt, and a clock that says nothing doesn't bring back long ones.
        pace.took(Duration::from_secs(3600));
        assert!(pace.rows >= 200);
        (0..50).for_each(|_| pace.took(Duration::ZERO));
        assert!(pace.rows <= 20_000);
    }

    /// An import never waits for another one with the store in its hands: that would freeze the app for minutes.
    #[test]
    fn the_store_stays_free_while_imports_wait_for_each_other() {
        use std::sync::{Arc, mpsc};
        const LONG: Duration = Duration::from_secs(60);
        let dir = std::env::temp_dir().join(format!("alst-dict-wait-{}", alst_core::store::new_id()));
        let db = dir.join("a.db");
        let store = Arc::new(Mutex::new(alst_core::Store::open(&db).unwrap()));
        let conn = alst_core::db::open(&db).unwrap();
        let import = |zip: Vec<u8>| {
            let (store, db, media) = (store.clone(), db.clone(), alst_core::media::MediaDir::new(dir.join("media")));
            std::thread::spawn(move || import_archive(&store, &mut alst_core::db::open(&db).unwrap(), &media, &zip, "es", 1).unwrap())
        };
        // The first import has written its entries and needs the store, which is in use.
        let in_use = store.lock().unwrap();
        let first = import(v3());
        let start = Instant::now();
        while list(&conn).unwrap().is_empty() {
            assert!(start.elapsed() < LONG);
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(100));
        // Another starts if it can, and takes long.
        let second = BUILDING.try_lock();
        drop(in_use);
        std::thread::sleep(Duration::from_millis(200));
        let (tx, rx) = mpsc::channel();
        let s = store.clone();
        std::thread::spawn(move || {
            drop(s.lock());
            tx.send(()).ok();
        });
        rx.recv_timeout(LONG).expect("the store is locked for as long as the second import takes");
        drop(second);
        first.join().unwrap();
        import(es_en()).join().unwrap();
        assert_eq!(list(&conn).unwrap().len(), 2);
        assert_eq!(store.lock().unwrap().dictionaries().unwrap().len(), 2);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn bad_archives_leave_nothing_behind() {
        let mut conn = alst_core::db::open_in_memory().unwrap();
        assert!(import(&mut conn, b"nope", "es", 1).is_err());
        assert!(import(&mut conn, &make_zip(&[("index.json", r#"{"title":"x"}"#)]), "es", 1).is_err());
        let broken = make_zip(&[("index.json", r#"{"title":"x"}"#), ("term_bank_1.json", "not json")]);
        assert!(import(&mut conn, &broken, "es", 1).is_err());
        assert!(list(&conn).unwrap().is_empty());
    }

    #[test]
    fn reconcile_imports_archives_that_arrived_and_drops_tombstoned_ones() {
        use alst_core::media::MediaDir;
        let dir = std::env::temp_dir().join(format!("alst-dict-rec-{}", alst_core::store::new_id()));
        let media = MediaDir::new(&dir);
        let (hash, _) = media.put_bytes(&v3(), 1 << 28).unwrap();
        let mut conn = alst_core::db::open_in_memory().unwrap();
        let row = alst_core::DictionaryRow { id: hash.clone(), title: "Mini".into(), revision: None, language: "es".into(), media_hash: hash.clone(), enabled: true };
        let r = reconcile(&mut conn, std::slice::from_ref(&row), &[], &media).unwrap();
        assert_eq!((r.imported.len(), r.errors.len()), (1, 0));
        assert_eq!(lookup(&conn, "es", "perro", 5).unwrap().len(), 1);
        // Already indexed: nothing to do. Archive not on this device yet: skipped, not an error.
        let again = reconcile(&mut conn, std::slice::from_ref(&row), &[], &media).unwrap();
        assert!(again.imported.is_empty() && again.errors.is_empty());
        let absent = alst_core::DictionaryRow { id: "f".repeat(64), media_hash: "f".repeat(64), ..row.clone() };
        assert!(reconcile(&mut conn, &[absent], &[], &media).unwrap().imported.is_empty());
        let gone = reconcile(&mut conn, &[], std::slice::from_ref(&hash), &media).unwrap();
        assert_eq!(gone.removed, 1);
        assert!(lookup(&conn, "es", "perro", 5).unwrap().is_empty());
    }

    /// The shape of the large Wiktionary dictionaries: a marked list of senses, with the rest around it.
    fn marked(term: &str, tags: &str, rules: &str, glosses: &str) -> String {
        format!(
            r##"["{term}","","{tags}","{rules}",0,[{{"type":"structured-content","content":[
                {{"tag":"div","content":[{{"tag":"div","data":{{"content":"preamble"}},"content":[
                    {{"tag":"details","data":{{"content":"details-entry-Grammar"}},"content":[
                        {{"tag":"summary","data":{{"content":"summary-entry"}},"content":"Grammar"}},
                        {{"tag":"div","data":{{"content":"Grammar-content"}},"content":"{term} (grammar)"}}]}},
                    {{"tag":"details","data":{{"content":"details-entry-Etymology"}},"content":[
                        {{"tag":"summary","data":{{"content":"summary-entry"}},"content":"Etymology"}},
                        {{"tag":"div","data":{{"content":"Etymology-content"}},"content":"From Latin."}}]}}]}}]}},
                {{"tag":"ol","lang":"en","data":{{"content":"glosses"}},"content":{glosses}}},
                {{"tag":"div","data":{{"content":"backlink"}},"content":[{{"tag":"a","href":"https://example.org","content":"Wiktionary"}}]}}]}}],0,""]"##
        )
    }

    fn li(text: &str) -> String {
        format!(r#"{{"tag":"li","content":[{{"tag":"div","content":["{text}"]}}]}}"#)
    }

    fn form(term: &str, rules: &str, of: &str, labels: &[&str]) -> String {
        let items: Vec<Value> = labels.iter().map(|l| serde_json::json!([of, [l]])).collect();
        serde_json::json!([term, "", "non-lemma", rules, 0, items, 0, ""]).to_string()
    }

    fn dict(title: &str, target: &str, rows: &[String]) -> Vec<u8> {
        make_zip(&[
            ("index.json", &format!(r#"{{"title":"{title}","format":3,"sourceLanguage":"es","targetLanguage":"{target}"}}"#)),
            ("term_bank_1.json", &format!("[{}]", rows.join(","))),
        ])
    }

    fn es_en() -> Vec<u8> {
        dict("es-en", "en", &[
            marked("hablar", "v", "v", &format!("[{},{}]", li("to talk"), li("to speak"))),
            marked("casa", "n fem", "n", &li("house")),
            marked("casar", "v", "v", &li("to marry")),
            marked("poner", "v", "v", &li("to put")),
            marked("puesto", "n masc", "n", &li("position")),
            marked("Casas", "name", "name", &li("a surname")),
            marked("dar", "v", "v", &li("to give")),
            marked("dándote", "v", "v", &li("gerund of dar combined with te")),
            form("hablaron", "v", "hablar", &["third-person plural indicative preterite"]),
            form("casas", "np", "casa", &["plural"]),
            form("casas", "v", "casar", &["informal second-person singular present indicative"]),
            form("puesto", "v", "poner", &["singular masculine past participle"]),
            form("dándote", "v", "dar", &["dative/accusative gerund object-second-person object-singular"]),
            form("dándotela", "v", "dar combined with indirect object te and direct object la", &["gerund"]),
            form("casar", "n", "xasar", &["obsolete"]),
            form("casas", "v", "tirar las casas", &["gerund"]),
            form("oblar", "v", "hablar", &["alt-of", "misspelling"]),
            form("oblamos", "v", "oblar", &["first-person plural present indicative"]),
        ])
    }

    fn es_es() -> Vec<u8> {
        dict("es-es", "es", &[
            marked("hablar", "v", "v", &li("Expresar algo con palabras.")),
            marked("hablaron", "v", "v", &li("Tercera persona del plural del pretérito perfecto simple de indicativo de hablar.")),
            form("hablaron", "v", "hablar", &["redirected from hablaron", "third-person plural present perfect indicative"]),
            form("puesto", "v", "ponerla", &["participle impersonal"]),
        ])
    }

    fn word(conn: &Connection, w: &str) -> WordLookup {
        let table = FormTable::from_json(include_str!("../../../extensions/lang-es/form-descriptions.json")).unwrap();
        lookup_word(conn, "es", w, &table, "en").unwrap()
    }

    #[test]
    fn senses_come_apart_from_grammar_etymology_labels_and_examples() {
        let mut conn = alst_core::db::open_in_memory().unwrap();
        let glosses = r#"[
            {"tag":"li","content":[{"tag":"div","content":[
                {"tag":"div","data":{"content":"tags"},"content":[
                    {"tag":"span","title":"zoology","data":{"content":"tag","category":"topic"},"content":"zoo"},
                    {"tag":"span","title":"Chile","data":{"content":"tag"},"content":"CL"}]},
                "cat; ",{"tag":"span","content":"tomcat"},
                {"tag":"details","data":{"content":"details-entry-examples"},"content":[
                    {"tag":"summary","data":{"content":"summary-entry"},"content":"1 example"},
                    {"tag":"div","data":{"content":"extra-info"},"content":{"tag":"div","data":{"content":"example-sentence"},"content":[
                        {"tag":"div","data":{"content":"example-sentence-a"},"content":["el ",{"tag":"span","data":{"content":"bold-text"},"content":"gato"}]},
                        {"tag":"div","data":{"content":"example-sentence-b"},"content":"the cat"}]}}]}]}]},
            {"tag":"li","content":[{"tag":"div","content":["jack"]},{"tag":"ul","content":[{"tag":"li","content":["car jack"]}]}]},
            {"tag":"li","content":[{"tag":"div","content":["a kind of plant:"]},{"tag":"ul","content":{"tag":"li","content":["catmint"]}}]}]"#;
        import(&mut conn, &dict("d", "en", &[marked("gato", "n", "n", glosses)]), "es", 1).unwrap();
        let r = lookup(&conn, "es", "gato", 5).unwrap().remove(0);
        assert_eq!(r.glossary, ["cat; tomcat", "jack", "car jack", "catmint"]);
        assert_eq!(r.sense_labels, ["zoology, Chile", "", "", "a kind of plant"]);
        let notes: Vec<_> = r.notes.iter().map(|n| (n.kind, n.text.as_str())).collect();
        assert_eq!(notes, [(NoteKind::Grammar, "gato (grammar)"), (NoteKind::Etymology, "From Latin."), (NoteKind::Examples, "el gato — the cat")]);
    }

    #[test]
    fn a_conjugated_word_leads_to_its_dictionary_form() {
        let mut conn = alst_core::db::open_in_memory().unwrap();
        // The monolingual one comes first in the user's order, but the bilingual one decides about forms.
        import(&mut conn, &es_es(), "es", 1).unwrap();
        import(&mut conn, &es_en(), "es", 2).unwrap();
        let w = word(&conn, "hablaron");
        assert_eq!((w.only_form(), w.entries.len()), (Some("hablar"), 0), "the entry that spells the link out is left out");
        assert_eq!((w.forms[0].description.as_str(), w.forms[0].relation.as_str()), ("third-person plural preterite of hablar", "third-person plural preterite"));
        assert_eq!(w.meaning().iter().map(|e| e.glossary[0].as_str()).collect::<Vec<_>>(), ["Expresar algo con palabras.", "to talk"], "the user's order");

        let w = word(&conn, "casas");
        assert_eq!(w.only_form(), None, "casa or casar");
        assert_eq!(w.forms.iter().map(|f| f.description.as_str()).collect::<Vec<_>>(), ["plural of casa", "second-person singular present of casar"]);
        assert!(!w.headword && w.entries.len() == 1, "the surname is shown, but doesn't count");

        let w = word(&conn, "puesto");
        assert_eq!((w.only_form(), w.headword, w.forms.len()), (None, true, 1), "a noun, and a form of poner; not of ponerla");
        assert_eq!(w.meaning()[0].glossary, ["position"]);

        assert_eq!(word(&conn, "dándote").forms[0].description, "gerund of dar, with te attached");
        assert_eq!(word(&conn, "dándote").forms[0].relation, "gerund, with te attached");
        assert_eq!(word(&conn, "dándote").only_form(), Some("dar"));
        assert_eq!(word(&conn, "dándotela").forms[0].description, "gerund of dar, with te and la attached");
        let w = word(&conn, "oblamos");
        assert_eq!((w.only_form(), w.meaning()[0].term.as_str()), (Some("oblar"), "hablar"), "a variant is explained by the usual spelling");
        let w = word(&conn, "hablar");
        assert!(w.headword && w.forms.is_empty() && w.entries.len() == 2);
        // Extensions get a readable line for an entry that only links.
        let raw = lookup(&conn, "es", "casas", 5).unwrap();
        assert!(raw.iter().any(|r| r.glossary == ["casa: plural"]));
    }

    #[test]
    fn a_dictionary_with_only_useless_links_does_not_decide_the_form() {
        let mut conn = alst_core::db::open_in_memory().unwrap();
        // The first dictionary lists vino only under an idiom and hablara only as itself.
        let first = [
            form("vino", "v", "llamar al pan, pan, y al vino, vino", &["gerund"]),
            form("hablara", "v", "hablara", &["alternative"]),
            marked("vino", "n masc", "n", &li("wine")),
        ];
        let second = [form("vino", "v", "venir", &["third-person singular preterite"]), form("hablara", "v", "hablar", &["first-person singular imperfect subjunctive"])];
        import(&mut conn, &dict("one", "en", &first), "es", 1).unwrap();
        import(&mut conn, &dict("two", "en", &second), "es", 2).unwrap();
        let forms = |w: &str| word(&conn, w).forms.into_iter().map(|f| f.term).collect::<Vec<_>>();
        assert_eq!(forms("hablara"), ["hablar"]);
        assert_eq!(forms("vino"), ["venir"]);
        assert_eq!(word(&conn, "hablara").only_form(), Some("hablar"));
        let vino = word(&conn, "vino");
        assert!(vino.headword && vino.only_form().is_none(), "a noun too, says the first dictionary");
    }

    #[test]
    fn telling_words_from_names() {
        let mut conn = alst_core::db::open_in_memory().unwrap();
        import(&mut conn, &es_en(), "es", 1).unwrap();
        let id = import(&mut conn, &es_es(), "es", 2).unwrap().id;
        conn.execute("INSERT INTO local_dict_entries (dict_id, term, term_lc, glossary) VALUES (?1, 'María', 'maría', '[]')", [id]).unwrap();
        let has = |language: &str, w: &str| WordCheck::new(&conn, language).unwrap().has(w).unwrap();
        assert_eq!((has("es", "casa"), has("es", "maría"), has("es", "zzz"), has("ja", "casa")), (Has::Word, Has::Name, Has::No, Has::No));
        set_enabled(&conn, id, false).unwrap();
        assert_eq!(WordCheck::new(&conn, "es").unwrap().has("maría").unwrap(), Has::No);
    }

    #[test]
    fn names_and_vulgar_words_are_not_asked() {
        let mut conn = alst_core::db::open_in_memory().unwrap();
        let id = import(&mut conn, &es_en(), "es", 1).unwrap().id;
        for (term, tags, data) in [
            ("Juan", "name masc", ""),
            ("juan", "n masc col", ""),
            ("culo", "n masc vulg", ""),
            ("coño", "n masc", r#"{"l":["anatomy, vulgar"]}"#),
            ("madre", "n fem", ""),
            ("madre", "adj vulg", ""),
            ("comer", "v", r#"{"l":["","","Spain, vulgar"]}"#),
            ("follar", "v vulg", ""),
            ("follando", "non-lemma", "follar\tgerund"),
            ("comiendo", "non-lemma", "comer\tgerund"),
        ] {
            conn.execute("INSERT INTO local_dict_entries (dict_id, term, term_lc, tags, glossary, data) VALUES (?1, ?2, lower(?2), ?3, '[]', ?4)", params![id, term, tags, data]).unwrap();
        }
        let fit = |w: &str| fit_to_ask(&conn, "es", w).unwrap();
        for w in ["juan", "culo", "coño", "follar", "follando"] {
            assert!(!fit(w), "{w}");
        }
        for w in ["madre", "comer", "comiendo", "in no dictionary"] {
            assert!(fit(w), "{w}");
        }
    }

    #[test]
    fn old_indexes_are_built_again_in_place_or_ask_to_be_imported_again() {
        use alst_core::media::MediaDir;
        let media = MediaDir::new(std::env::temp_dir().join(format!("alst-dict-old-{}", alst_core::store::new_id())));
        let (hash, _) = media.put_bytes(&es_en(), 1 << 28).unwrap();
        let mut conn = alst_core::db::open_in_memory().unwrap();
        let kept = import(&mut conn, &es_en(), "es", 1).unwrap().id;
        replace(&mut conn, kept, &hash).unwrap();
        set_enabled(&conn, kept, false).unwrap();
        import(&mut conn, &es_es(), "es", 2).unwrap();
        // As an older version left them; and one interrupted half-way.
        conn.execute_batch(
            "UPDATE local_dict_dicts SET format = 0;
             UPDATE local_dict_entries SET data = '', glossary = '[\"Grammar\"]';
             INSERT INTO local_dict_dicts (title, language, imported_at, building) VALUES ('half', 'es', 3, 1);
             INSERT INTO local_dict_entries (dict_id, term, term_lc, glossary) VALUES (last_insert_rowid(), 'gato', 'gato', '[\"half\"]');",
        )
        .unwrap();
        assert!(lookup(&conn, "es", "gato", 5).unwrap().is_empty(), "an unfinished dictionary is not used");
        let row = alst_core::DictionaryRow { id: hash.clone(), title: "es-en".into(), revision: None, language: "es".into(), media_hash: hash, enabled: true };
        let r = reconcile(&mut conn, std::slice::from_ref(&row), &[], &media).unwrap();
        assert_eq!((r.imported, r.errors), (vec!["es-en".to_string()], vec![]));
        let all = list(&conn).unwrap();
        assert_eq!(all.iter().map(|d| (d.title.as_str(), d.enabled, d.needs_reimport)).collect::<Vec<_>>(), [("es-en", false, false), ("es-es", true, true)]);
        assert!(reconcile(&mut conn, std::slice::from_ref(&row), &[], &media).unwrap().imported.is_empty());
        assert_eq!(conn.query_row("SELECT count(*) FROM local_dict_entries WHERE dict_id NOT IN (SELECT id FROM local_dict_dicts WHERE building = 0)", [], |r| r.get::<_, i64>(0)).unwrap(), 0);

        // The user imports the other one again: it replaces the old index.
        let again = import(&mut conn, &es_es(), "es", 9).unwrap().id;
        replace(&mut conn, again, "archive").unwrap();
        let all = list(&conn).unwrap();
        assert_eq!(all.iter().map(|d| (d.title.as_str(), d.needs_reimport)).collect::<Vec<_>>(), [("es-en", false), ("es-es", false)]);
    }
}
