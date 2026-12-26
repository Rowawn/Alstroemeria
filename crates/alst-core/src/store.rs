//! The write layer for synced tables (SPEC §4.1, §4.4). Every write records
//! per-column clocks in `_changes`; nothing else may write synced tables.

use crate::{Error, Result, bulk, hlc};
use rusqlite::{Connection, OptionalExtension, Transaction, params, types::Value};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;

pub struct Store {
    pub(crate) conn: Connection,
    pub(crate) clock: hlc::Hlc,
    site_id: String,
    pub(crate) tables: crate::sync::Tables,
    pub(crate) replay_hook: Option<crate::srs::ReplayHook>,
    /// Changes to transcript times that can be undone until the app closes (SPEC §8.6).
    pub(crate) timing_undo: Vec<crate::timing::TimingUndo>,
}

#[derive(Debug, Clone)]
pub struct NewPart {
    pub title: Option<String>,
    pub text: String,
    pub word_count: i64,
    /// Media file (a `media.id`) this part plays, and its cue list as `parts.timing` JSON (SPEC §4.2, §8).
    pub media_hash: Option<String>,
    pub timing: Option<String>,
}

/// A part of a transcript made by an extension (SPEC §18.3); `timing` is `parts.timing` JSON.
#[derive(Debug, Clone)]
pub struct TranscriptPart {
    pub title: String,
    pub text: String,
    pub word_count: i64,
    pub timing: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryWork {
    pub id: String,
    pub language: String,
    pub title: String,
    pub kind: String,
    pub created_at: i64,
    pub part_count: i64,
    /// Parts with audio and cue timing.
    pub timed_parts: i64,
    /// First part (the first timed one when asked for timed works).
    pub first_part_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryPartInfo {
    pub id: String,
    pub idx: i64,
    pub title: Option<String>,
    pub word_count: i64,
    pub timed: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryPart {
    pub id: String,
    pub work_id: String,
    pub idx: i64,
    pub part_title: Option<String>,
    pub text: String,
    pub media_hash: Option<String>,
    pub timing: Option<serde_json::Value>,
    pub language: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingRow {
    pub id: String,
    pub created_at: i64,
    pub duration_ms: i64,
    pub source: serde_json::Value,
    pub bytes: i64,
}

#[derive(Debug, Clone)]
pub struct NewWork {
    pub language: String,
    pub title: String,
    pub kind: String,
    pub author: Option<String>,
    pub source_url: Option<String>,
    pub parts: Vec<NewPart>,
}

impl NewWork {
    /// A single-part plain-text work.
    pub fn text(language: &str, title: &str, text: &str) -> Self {
        NewWork {
            language: language.into(),
            title: title.into(),
            kind: "text".into(),
            author: None,
            source_url: None,
            parts: vec![NewPart { title: None, text: text.into(), word_count: text.split_whitespace().count() as i64, media_hash: None, timing: None }],
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Work {
    pub id: String,
    pub language: String,
    pub title: String,
    pub kind: String,
    pub author: Option<String>,
    pub source_url: Option<String>,
    pub created_at: i64,
    pub part_count: i64,
    /// Set for works imported from a content pack (SPEC §10.3, §10.4).
    pub pack_id: Option<String>,
    pub pack_item: Option<String>,
    pub source_license: Option<String>,
    pub attribution: Option<String>,
}

/// Where a pack work came from; written with the work by [`Store::create_work_in_pack`].
#[derive(Debug, Clone)]
pub struct WorkPack {
    pub pack_id: String,
    pub pack_item: String,
    pub license: Option<String>,
    pub attribution: Option<String>,
}

/// A row of `packs`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackRow {
    pub id: String,
    pub title: String,
    pub language: String,
    pub topic: Option<String>,
    pub level: Option<String>,
    pub description: Option<String>,
    pub created_by: Option<String>,
    pub version_at: Option<String>,
    /// The manifest json.
    pub manifest: String,
}

/// One seed vocabulary entry with the keys the language computed for it (SPEC §10.3).
#[derive(Debug, Clone)]
pub struct SeedTerm {
    pub text: String,
    pub text_lc: String,
    pub word_count: i64,
    pub translation: String,
    pub reading: String,
    pub notes: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeedCounts {
    /// No term yet: would be created at status 0.
    pub new: usize,
    /// A term exists and has an empty translation, reading or notes this entry would fill.
    pub fill: usize,
    /// A term exists with nothing to fill.
    pub existing: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Part {
    pub id: String,
    pub work_id: String,
    pub idx: i64,
    pub title: Option<String>,
    pub text: String,
    pub word_count: i64,
    pub media_hash: Option<String>,
    pub timing: Option<String>,
}

/// A place in a part, as the reader saves it (SPEC §4.6).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    pub part_id: String,
    /// UTF-16 offset in the part's text, as for tokens and cues.
    pub offset: i64,
    pub media_ms: Option<i64>,
    pub finished: bool,
}

/// Where the learner is in a work.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadingPosition {
    pub work_id: String,
    pub part_id: String,
    pub part_title: Option<String>,
    /// The part's place among the work's parts, from 0.
    pub part_index: usize,
    pub part_count: usize,
    pub offset: i64,
    pub media_ms: Option<i64>,
    pub finished: bool,
    /// When the learner was last there (ms).
    pub read_at: i64,
    /// How much of the work's words lie before it, 0 to 1.
    pub progress: f64,
}

/// What deleting a work removes, for the confirmation (SPEC §4.5).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkDeletion {
    pub title: String,
    pub parts: usize,
    /// Media files that nothing else uses.
    pub media: Vec<MediaRow>,
    /// How many of its media files stay, because a card or another work uses them.
    pub media_kept: usize,
}

/// A row of the `media` table (SPEC §8).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaRow {
    pub id: String,
    pub mime: String,
    pub size: i64,
    pub original_name: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PartInfo {
    pub id: String,
    pub idx: i64,
    pub title: Option<String>,
    pub word_count: i64,
}

/// Valid term statuses (SPEC §4.2).
pub const STATUSES: [i64; 8] = [0, 1, 2, 3, 4, 5, 98, 99];

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TermRef {
    pub id: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Term {
    pub id: String,
    pub language: String,
    pub text: String,
    pub text_lc: String,
    pub lemma: Option<String>,
    pub status: i64,
    pub translation: Option<String>,
    pub reading: Option<String>,
    pub notes: Option<String>,
    pub word_count: i64,
    pub parents: Vec<TermRef>,
}

/// Fields to change on a term; `None` leaves the column alone.
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct TermPatch {
    pub status: Option<i64>,
    pub translation: Option<String>,
    pub reading: Option<String>,
    pub notes: Option<String>,
    pub lemma: Option<String>,
}

/// Minimal term info the reader needs to color tokens.
#[derive(Debug, Clone)]
pub struct TermStateRow {
    pub id: String,
    pub text_lc: String,
    pub status: i64,
    pub word_count: i64,
}

/// A synced dictionary: its archive is the media file `media_hash` (SPEC §9.6).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DictionaryRow {
    pub id: String,
    pub title: String,
    pub revision: Option<String>,
    pub language: String,
    pub media_hash: String,
    pub enabled: bool,
}

/// A synced installed extension package (`.alext`).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtPackageRow {
    pub id: String,
    pub version: String,
    pub media_hash: String,
}

/// Row of `extension_state`.
#[derive(Debug, Clone, Serialize)]
pub struct ExtStateRow {
    pub id: String,
    pub enabled: bool,
    pub settings: serde_json::Value,
    pub languages: Vec<String>,
}

/// An event-log entry as handed to the UI and extensions.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventRow {
    pub id: String,
    /// Unix ms (the physical part of the HLC).
    pub ts: i64,
    #[serde(rename = "type")]
    pub ty: String,
    pub language: Option<String>,
    pub subject_type: Option<String>,
    pub subject_id: Option<String>,
    pub payload: serde_json::Value,
    /// Written on this device (not received by sync): side effects of an event run only where it happened (SPEC §11.5).
    pub own: bool,
}

fn event_row(r: &rusqlite::Row, o: usize, me: &str) -> rusqlite::Result<EventRow> {
    let hlc: i64 = r.get(o + 1)?;
    let payload: String = r.get(o + 6)?;
    Ok(EventRow {
        id: r.get(o)?,
        ts: hlc::physical_ms(hlc as u64) as i64,
        ty: r.get(o + 2)?,
        language: r.get(o + 3)?,
        subject_type: r.get(o + 4)?,
        subject_id: r.get(o + 5)?,
        payload: serde_json::from_str(&payload).unwrap_or(serde_json::Value::Null),
        own: r.get::<_, String>(o + 7)? == me,
    })
}

pub fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

/// Id of a natural-key row (SPEC §9.1): a UUIDv8 from `sha256(table 0x00 k1 0x00 k2 …)`, so devices that
/// create "the same" row offline agree on its id.
pub fn derive_id(table: &str, keys: &[&str]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(table.as_bytes());
    for k in keys {
        h.update([0u8]);
        h.update(k.as_bytes());
    }
    let digest = h.finalize();
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    uuid::Builder::from_custom_bytes(bytes).into_uuid().to_string()
}

pub fn term_id(language: &str, text_lc: &str) -> String {
    derive_id("terms", &[language, text_lc])
}

/// A word to give a status: `(text, text_lc, word_count)`.
pub type NewWord = (String, String, i64);

/// How `mark_new_terms` records what it did in the event log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkLog<'a> {
    /// A `term.status` for each word.
    EachWord,
    /// One `terms.marked` for the batch, naming its source; besides, a `term.status` only for words that had a term or a
    /// card before. For thousands of words at once.
    Batch(&'a str),
}

/// A batch marked with `MarkLog::Batch` on this device that has not been undone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkedBatch {
    /// For `undo_mark_new`. A string: it doesn't fit a JavaScript number.
    pub undo: String,
    pub count: i64,
    pub source: String,
    /// Unix ms.
    pub at: i64,
}

/// How many words of a batch share a time stamp. Sync sends everything with one stamp in one message, so a stamp for thousands
/// of words would make one huge message.
const BATCH_WORDS: usize = 250;

/// `terms.marked` events of this device (?1) without a `terms.unmarked`.
const LIVE_BATCHES: &str = "FROM events e WHERE e.type = 'terms.marked' AND e.site_id = ?1 AND NOT EXISTS
    (SELECT 1 FROM events u WHERE u.type = 'terms.unmarked' AND u.site_id = ?1 AND json_extract(u.payload, '$.batch') = CAST(e.hlc AS TEXT))";

/// What `mark_new_terms` did. `stamp` identifies the batch for `undo_mark_new`.
#[derive(Debug, Clone, Copy)]
pub struct MarkedTerms {
    pub count: usize,
    pub stamp: u64,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        Self::from_conn(crate::db::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::from_conn(crate::db::open_in_memory()?)
    }

    fn from_conn(mut conn: Connection) -> Result<Self> {
        let site_id = match conn
            .query_row("SELECT value FROM local_settings WHERE key = 'site_id'", [], |r| {
                r.get::<_, String>(0)
            })
            .ok()
        {
            Some(s) => s,
            None => {
                let s = uuid::Uuid::new_v4().simple().to_string();
                conn.execute("INSERT INTO local_settings(key, value) VALUES ('site_id', ?1)", [&s])?;
                s
            }
        };
        crate::rekey::rekey_v1(&mut conn)?;
        let last: i64 = conn.query_row(
            "SELECT MAX((SELECT COALESCE(MAX(hlc), 0) FROM _changes), (SELECT COALESCE(MAX(hlc), 0) FROM events),
                        (SELECT COALESCE(MAX(hlc), 0) FROM local_sync_clock))",
            [],
            |r| r.get(0),
        )?;
        let tables = crate::sync::discover(&conn)?;
        Ok(Self { conn, clock: hlc::Hlc::new(last as u64), site_id, tables, replay_hook: None, timing_undo: Vec::new() })
    }

    pub fn site_id(&self) -> &str {
        &self.site_id
    }

    /// The database schema version (`PRAGMA user_version`); peers must match to sync (SPEC §9.4).
    pub fn schema_version(&self) -> i64 {
        self.conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap_or(0)
    }

    /// Insert a work and its parts, recording every column in `_changes`.
    pub fn create_work(&mut self, new: NewWork) -> Result<Work> {
        self.create_work_in_pack(new, None)
    }

    /// [`Self::create_work`] for a pack item: also writes `pack_id`, `pack_item`, `source_license` and
    /// `settings.attribution`.
    pub fn create_work_in_pack(&mut self, new: NewWork, pack: Option<&WorkPack>) -> Result<Work> {
        if new.title.trim().is_empty() {
            return Err(Error::Invalid("title is required".into()));
        }
        if new.parts.is_empty() {
            return Err(Error::Invalid("nothing to import: no text".into()));
        }
        let now = hlc::wall_ms();
        let stamp = self.clock.tick(now);
        let work_id = new_id();
        let created = now as i64;
        let site = self.site_id.clone();
        let tx = self.conn.transaction()?;

        let mut work_cols: Vec<(&str, Value)> = vec![
            ("created_at", created.into()),
            ("deleted", 0.into()),
            ("language", new.language.clone().into()),
            ("title", new.title.clone().into()),
            ("kind", new.kind.clone().into()),
            ("tags", "[]".to_string().into()),
            ("archived", 0.into()),
            ("settings", "{}".to_string().into()),
        ];
        if let Some(a) = &new.author {
            work_cols.push(("author", a.clone().into()));
        }
        if let Some(u) = &new.source_url {
            work_cols.push(("source_url", u.clone().into()));
        }
        if let Some(p) = pack {
            work_cols.push(("pack_id", p.pack_id.clone().into()));
            work_cols.push(("pack_item", p.pack_item.clone().into()));
            if let Some(l) = &p.license {
                work_cols.push(("source_license", l.clone().into()));
            }
            if let Some(a) = &p.attribution {
                let settings = serde_json::json!({ "attribution": a }).to_string();
                work_cols.iter_mut().find(|(n, _)| *n == "settings").expect("settings column").1 = settings.into();
            }
        }
        insert_row(&tx, "works", &work_id, &work_cols, stamp, &site)?;

        for (idx, part) in new.parts.iter().enumerate() {
            let mut cols: Vec<(&str, Value)> = vec![
                ("created_at", created.into()),
                ("deleted", 0.into()),
                ("work_id", work_id.clone().into()),
                ("idx", (idx as i64).into()),
                ("text", part.text.clone().into()),
                ("word_count", part.word_count.into()),
            ];
            if let Some(t) = &part.title {
                cols.push(("title", t.clone().into()));
            }
            if let Some(h) = &part.media_hash {
                cols.push(("media_hash", h.clone().into()));
            }
            if let Some(t) = &part.timing {
                cols.push(("timing", t.clone().into()));
            }
            insert_row(&tx, "parts", &new_id(), &cols, stamp, &site)?;
        }
        tx.commit()?;

        Ok(Work {
            id: work_id,
            language: new.language,
            title: new.title,
            kind: new.kind,
            author: new.author,
            source_url: new.source_url,
            created_at: created,
            part_count: new.parts.len() as i64,
            pack_id: pack.map(|p| p.pack_id.clone()),
            pack_item: pack.map(|p| p.pack_item.clone()),
            source_license: pack.and_then(|p| p.license.clone()),
            attribution: pack.and_then(|p| p.attribution.clone()),
        })
    }

    /// Replace the parts a work has for `media_hash` with `parts` (SPEC §18.3). Part ids derive from
    /// `(work_id, media_hash, index)` (§9.1), so two devices that transcribe the same file write the same rows and converge
    /// part by part; every column of a part is written with one clock, so text and timing never come from different devices.
    /// Parts of that file that are not in the new set (the audio-only part, a longer earlier transcript) are tombstoned.
    /// The new parts take the place of the old ones in the work's order. Returns the new part ids.
    pub fn set_transcript(&mut self, work_id: &str, media_hash: &str, parts: &[TranscriptPart]) -> Result<Vec<String>> {
        if parts.is_empty() {
            return Err(Error::Invalid("a transcript needs at least one part".into()));
        }
        let stamp = self.clock.tick(hlc::wall_ms());
        let site = self.site_id.clone();
        let tx = self.conn.transaction()?;
        let work_live: bool = tx.query_row("SELECT count(*) FROM works WHERE id = ?1 AND deleted = 0", [work_id], |r| Ok(r.get::<_, i64>(0)? > 0))?;
        if !work_live {
            return Err(Error::Invalid(format!("no work {work_id}")));
        }
        let old: Vec<(String, i64)> = {
            let mut stmt = tx.prepare("SELECT id, idx FROM parts WHERE work_id = ?1 AND media_hash = ?2 AND deleted = 0 ORDER BY idx")?;
            let rows = stmt.query_map(params![work_id, media_hash], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<std::result::Result<_, _>>()?
        };
        let base: i64 = match old.first() {
            Some((_, idx)) => *idx,
            None => tx.query_row("SELECT coalesce(max(idx) + 1, 0) FROM parts WHERE work_id = ?1 AND deleted = 0", [work_id], |r| r.get(0))?,
        };
        let created = hlc::wall_ms() as i64;
        let ids: Vec<String> = (0..parts.len()).map(|i| derive_id("parts", &[work_id, media_hash, &i.to_string()])).collect();
        for (i, (id, part)) in ids.iter().zip(parts).enumerate() {
            let cols: Vec<(&str, Value)> = vec![
                ("created_at", created.into()),
                ("deleted", 0.into()),
                ("work_id", work_id.to_string().into()),
                ("idx", (base + i as i64).into()),
                ("title", part.title.clone().into()),
                ("text", part.text.clone().into()),
                ("word_count", part.word_count.into()),
                ("media_hash", media_hash.to_string().into()),
                ("timing", part.timing.clone().into()),
            ];
            put_row(&tx, "parts", id, &cols, stamp, &site)?;
        }
        for (id, _) in old.iter().filter(|(id, _)| !ids.contains(id)) {
            update_cols(&tx, "parts", id, &[("deleted", 1.into())], stamp, &site)?;
        }
        tx.commit()?;
        Ok(ids)
    }

    /// Update one column of a work; the change is recorded with a fresh clock.
    pub fn update_work(&mut self, id: &str, col: WorkCol, value: Value) -> Result<()> {
        let stamp = self.clock.tick(hlc::wall_ms());
        let site = self.site_id.clone();
        let tx = self.conn.transaction()?;
        let n = tx.execute(&format!("UPDATE works SET {} = ?1 WHERE id = ?2", col.name()), params![value, id])?;
        if n == 0 {
            return Err(Error::Invalid(format!("no work {id}")));
        }
        record_change(&tx, "works", id, col.name(), &value, stamp, &site)?;
        tx.commit()?;
        Ok(())
    }

    /// Give a work another title. Nothing is written when it already has it.
    pub fn rename_work(&mut self, id: &str, title: &str) -> Result<()> {
        let title = title.trim();
        if title.is_empty() {
            return Err(Error::Invalid("title is required".into()));
        }
        if self.live_title(id)? == title {
            return Ok(());
        }
        self.update_work(id, WorkCol::Title, title.to_string().into())
    }

    /// Delete a work (SPEC §4.5): only its own row is tombstoned, and a part counts as gone when its work is. So the delete
    /// is one change that wins or loses as a whole against another device, and parts written there meanwhile go with it.
    /// Terms, cards, reviews and events are left alone. Returns false when the work was already gone.
    pub fn delete_work(&mut self, id: &str) -> Result<bool> {
        self.tombstone("works", id)
    }

    fn live_title(&self, id: &str) -> Result<String> {
        self.conn
            .query_row("SELECT title FROM works WHERE id = ?1 AND deleted = 0", [id], |r| r.get(0))
            .optional()?
            .ok_or_else(|| Error::Invalid(format!("no work {id}")))
    }

    /// Media files that belonged to deleted works or replaced parts and that nothing uses any more (SPEC §8.1): this device
    /// may delete them, and must not fetch them. `also` is a work to treat as deleted, to say beforehand what would go.
    /// A file that no part ever had is never in here, because this can't know what it is for.
    pub fn released_media(&self, also: Option<&str>) -> Result<HashSet<String>> {
        let mut gone: HashSet<String> = HashSet::new();
        let mut used: HashSet<String> = HashSet::new();
        let mut stmt = self.conn.prepare(
            "SELECT DISTINCT p.media_hash, p.deleted = 1 OR COALESCE(w.deleted, 0) = 1 OR p.work_id IS ?1
             FROM parts p LEFT JOIN works w ON w.id = p.work_id WHERE p.media_hash IS NOT NULL",
        )?;
        for row in stmt.query_map([also], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)))? {
            let (hash, dead) = row?;
            if dead { &mut gone } else { &mut used }.insert(hash);
        }
        gone.retain(|h| !used.contains(h));
        if gone.is_empty() {
            return Ok(gone);
        }
        // Whatever else names a file keeps it: a mined card plays its clip from the work's audio (`notes.source`).
        for sql in [
            "SELECT media_hash FROM dictionaries WHERE deleted = 0",
            "SELECT media_hash FROM extension_packages WHERE deleted = 0",
            "SELECT media_hash FROM note_media WHERE deleted = 0",
            "SELECT source FROM notes WHERE deleted = 0 AND source IS NOT NULL",
            "SELECT fields FROM notes WHERE deleted = 0",
            "SELECT value FROM ext_data WHERE deleted = 0",
            "SELECT settings FROM works WHERE deleted = 0",
        ] {
            let mut stmt = self.conn.prepare(sql)?;
            let mut rows = stmt.query([])?;
            while let Some(r) = rows.next()? {
                for h in hashes_in(r.get_ref(0)?.as_str().unwrap_or_default()) {
                    gone.remove(h);
                }
            }
        }
        Ok(gone)
    }

    /// Remember where the learner is in the work that has this part (SPEC §4.6). Returns false when nothing was written: the
    /// place is the stored one, or the part has been deleted meanwhile, which a reader that is closing can't do anything about.
    pub fn save_position(&mut self, place: &Place) -> Result<bool> {
        let Some(work) = self
            .conn
            .query_row("SELECT p.work_id FROM parts p JOIN works w ON w.id = p.work_id WHERE p.id = ?1 AND p.deleted = 0 AND w.deleted = 0", [&place.part_id], |r| r.get::<_, String>(0))
            .optional()?
        else {
            return Ok(false);
        };
        let (offset, media_ms) = (place.offset.max(0), place.media_ms.map(|m| m.max(0)));
        let same = |(part, pos, ms, fin): (String, i64, Option<i64>, bool)| (part, pos, ms, fin) == (place.part_id.clone(), offset, media_ms, place.finished);
        let stored = self
            .conn
            .query_row("SELECT part_id, pos, media_ms, finished FROM reading_positions WHERE id = ?1 AND deleted = 0", [&work], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .optional()?;
        if stored.is_some_and(same) {
            return Ok(false);
        }
        let now = hlc::wall_ms();
        let stamp = self.clock.tick(now);
        let site = self.site_id.clone();
        let tx = self.conn.transaction()?;
        let mut cols: Vec<(&str, Value)> = vec![
            ("deleted", 0.into()),
            ("part_id", place.part_id.clone().into()),
            ("pos", offset.into()),
            ("media_ms", media_ms.into()),
            ("finished", i64::from(place.finished).into()),
            ("read_at", (now as i64).into()),
        ];
        if tx.query_row("SELECT count(*) = 0 FROM reading_positions WHERE id = ?1", [&work], |r| r.get(0))? {
            cols.push(("created_at", (now as i64).into()));
        }
        put_row(&tx, "reading_positions", &work, &cols, stamp, &site)?;
        tx.commit()?;
        Ok(true)
    }

    /// Where the learner is in a work, or `None` when it was never read or is gone.
    pub fn reading_position(&self, work_id: &str) -> Result<Option<ReadingPosition>> {
        let row = self
            .conn
            .query_row(
                "SELECT part_id, pos, media_ms, finished, read_at FROM reading_positions WHERE id = ?1 AND deleted = 0",
                [work_id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<i64>>(2)?, r.get::<_, bool>(3)?, r.get::<_, i64>(4)?)),
            )
            .optional()?;
        let Some((mut part_id, mut offset, media_ms, finished, read_at)) = row else { return Ok(None) };
        let parts = self.list_parts(work_id)?;
        if !parts.iter().any(|p| p.id == part_id) {
            // A transcript has replaced the part, or the part has not arrived yet.
            let Some((id, at)) = self.replacement(work_id, &part_id, media_ms)? else { return Ok(None) };
            (part_id, offset) = (id, at);
        }
        let Some(part_index) = parts.iter().position(|p| p.id == part_id) else { return Ok(None) };
        let words = |p: &[PartInfo]| p.iter().map(|p| p.word_count).sum::<i64>() as f64;
        let progress = if finished {
            1.0
        } else {
            let length = self.get_part(&part_id)?.text.encode_utf16().count().max(1) as f64;
            let here = (offset as f64 / length).min(1.0) * parts[part_index].word_count as f64;
            (words(&parts[..part_index]) + here) / words(&parts).max(1.0)
        };
        let part_title = parts[part_index].title.clone();
        Ok(Some(ReadingPosition { work_id: work_id.into(), part_id, part_title, part_index, part_count: parts.len(), offset, media_ms, finished, read_at, progress }))
    }

    /// Where reading goes on when the part it was in has been replaced: at the same moment of the same file, else at the part
    /// now in its place.
    fn replacement(&self, work_id: &str, old: &str, media_ms: Option<i64>) -> Result<Option<(String, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT n.id, n.timing, n.media_hash IS o.media_hash FROM parts o JOIN parts n ON n.work_id = o.work_id AND n.deleted = 0 AND n.idx >= o.idx
             WHERE o.id = ?1 AND o.work_id = ?2 ORDER BY n.idx",
        )?;
        let after: Vec<(String, Option<String>, bool)> = stmt.query_map([old, work_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<std::result::Result<_, _>>()?;
        let ms = media_ms.unwrap_or(0);
        for (id, timing, _) in after.iter().filter(|(_, _, same_file)| *same_file) {
            let timing: serde_json::Value = timing.as_deref().and_then(|t| serde_json::from_str(t).ok()).unwrap_or_default();
            let cue = timing["cues"].as_array().and_then(|cues| cues.iter().find(|c| c["end"].as_i64().is_some_and(|end| end > ms)));
            if let Some(cue) = cue {
                return Ok(Some((id.clone(), cue["a"].as_i64().unwrap_or(0))));
            }
        }
        Ok(after.into_iter().next().map(|(id, ..)| (id, 0)))
    }

    /// Where the learner is in every work in the library, latest first.
    pub fn reading_positions(&self) -> Result<Vec<ReadingPosition>> {
        let ids: Vec<String> = {
            let mut stmt = self.conn.prepare(
                "SELECT r.id FROM reading_positions r JOIN works w ON w.id = r.id
                 WHERE r.deleted = 0 AND w.deleted = 0 AND w.archived = 0 ORDER BY r.read_at DESC, r.id",
            )?;
            stmt.query_map([], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?
        };
        ids.iter().filter_map(|id| self.reading_position(id).transpose()).collect()
    }

    /// Reading a part to its end moves on to the next one, or finishes the work.
    pub fn finish_position(&mut self, part_id: &str) -> Result<()> {
        let part = self.get_part(part_id)?;
        let parts = self.list_parts(&part.work_id)?;
        let next = parts.iter().position(|p| p.id == part_id).and_then(|i| parts.get(i + 1));
        let place = match next {
            Some(p) => Place { part_id: p.id.clone(), ..Default::default() },
            None => Place { part_id: part_id.into(), finished: true, ..Default::default() },
        };
        self.save_position(&place).map(|_| ())
    }

    /// What deleting a work would remove, for the confirmation.
    pub fn work_deletion(&self, id: &str) -> Result<WorkDeletion> {
        let title = self.live_title(id)?;
        let mine: HashSet<String> = {
            let mut stmt = self.conn.prepare("SELECT DISTINCT media_hash FROM parts WHERE work_id = ?1 AND deleted = 0 AND media_hash IS NOT NULL")?;
            stmt.query_map([id], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?
        };
        let released = self.released_media(Some(id))?;
        let (go, keep): (Vec<&String>, Vec<&String>) = mine.iter().partition(|h| released.contains(*h));
        let mut media = Vec::new();
        for h in go {
            media.extend(self.media_info(h)?);
        }
        Ok(WorkDeletion { title, parts: self.list_parts(id)?.len(), media, media_kept: keep.len() })
    }

    pub fn list_works(&self) -> Result<Vec<Work>> {
        let mut stmt = self.conn.prepare(
            "SELECT w.id, w.language, w.title, w.kind, w.author, w.source_url, w.created_at,
                    (SELECT count(*) FROM parts p WHERE p.work_id = w.id AND p.deleted = 0),
                    w.pack_id, w.pack_item, w.source_license, json_extract(w.settings, '$.attribution')
             FROM works w WHERE w.deleted = 0 AND w.archived = 0 ORDER BY w.created_at DESC, w.id DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(Work {
                id: r.get(0)?,
                language: r.get(1)?,
                title: r.get(2)?,
                kind: r.get(3)?,
                author: r.get(4)?,
                source_url: r.get(5)?,
                created_at: r.get(6)?,
                part_count: r.get(7)?,
                pack_id: r.get(8)?,
                pack_item: r.get(9)?,
                source_license: r.get(10)?,
                attribution: r.get(11)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn get_work(&self, id: &str) -> Result<Work> {
        self.list_works()?
            .into_iter()
            .find(|w| w.id == id)
            .ok_or_else(|| Error::Invalid(format!("no work {id}")))
    }

    pub fn list_parts(&self, work_id: &str) -> Result<Vec<PartInfo>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, idx, title, word_count FROM parts WHERE work_id = ?1 AND deleted = 0 AND work_id IN (SELECT id FROM works WHERE deleted = 0) ORDER BY idx",
        )?;
        let rows = stmt.query_map([work_id], |r| {
            Ok(PartInfo { id: r.get(0)?, idx: r.get(1)?, title: r.get(2)?, word_count: r.get(3)? })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn get_part(&self, id: &str) -> Result<Part> {
        self.conn
            .query_row(
                "SELECT id, work_id, idx, title, text, word_count, media_hash, timing FROM parts
                 WHERE id = ?1 AND deleted = 0 AND work_id IN (SELECT id FROM works WHERE deleted = 0)",
                [id],
                |r| {
                    Ok(Part {
                        id: r.get(0)?,
                        work_id: r.get(1)?,
                        idx: r.get(2)?,
                        title: r.get(3)?,
                        text: r.get(4)?,
                        word_count: r.get(5)?,
                        media_hash: r.get(6)?,
                        timing: r.get(7)?,
                    })
                },
            )
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Error::Invalid(format!("no part {id}")),
                e => e.into(),
            })
    }

    /// Record a media file that is already in the media directory (SPEC §8). The id is the content hash,
    /// so registering the same file twice is a no-op.
    pub fn register_media(&mut self, hash: &str, mime: &str, size: i64, original_name: Option<&str>) -> Result<MediaRow> {
        if let Some(row) = self.media_info(hash)? {
            return Ok(row);
        }
        let now = hlc::wall_ms();
        let stamp = self.clock.tick(now);
        let site = self.site_id.clone();
        let tx = self.conn.transaction()?;
        // A tombstoned row for the same hash is revived (put_row overwrites it) rather than duplicated.
        let mut cols: Vec<(&str, Value)> =
            vec![("created_at", (now as i64).into()), ("deleted", 0.into()), ("mime", mime.to_string().into()), ("size", size.into())];
        if let Some(n) = original_name {
            cols.push(("original_name", n.to_string().into()));
        }
        put_row(&tx, "media", hash, &cols, stamp, &site)?;
        tx.commit()?;
        Ok(MediaRow { id: hash.into(), mime: mime.into(), size, original_name: original_name.map(Into::into) })
    }

    /// The site that first wrote the media row: the device the file was imported on, so the one most likely
    /// to have it (SPEC §9.6). `None` for an unknown row.
    pub fn media_origin(&self, hash: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT site_id FROM _changes WHERE tbl = 'media' AND row_id = ?1 ORDER BY hlc, site_id LIMIT 1", [hash], |r| r.get(0))
            .optional()?)
    }

    pub fn media_info(&self, hash: &str) -> Result<Option<MediaRow>> {
        match self.conn.query_row(
            "SELECT id, mime, size, original_name FROM media WHERE id = ?1 AND deleted = 0",
            [hash],
            |r| Ok(MediaRow { id: r.get(0)?, mime: r.get(1)?, size: r.get(2)?, original_name: r.get(3)? }),
        ) {
            Ok(row) => Ok(Some(row)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Texts of all parts of works in `language`, for example-sentence search.
    pub fn part_texts(&self, language: &str) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT p.text FROM parts p JOIN works w ON w.id = p.work_id
             WHERE w.language = ?1 AND w.deleted = 0 AND p.deleted = 0 ORDER BY w.created_at, p.idx",
        )?;
        let rows = stmt.query_map([language], |r| r.get(0))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    // ---- terms ---------------------------------------------------------------------------------

    /// Create the term if `(language, text_lc)` has no live row, otherwise change the patched columns
    /// that differ. A status change emits a `term.status` event in the same transaction.
    pub fn save_term(&mut self, language: &str, text: &str, text_lc: &str, word_count: i64, patch: &TermPatch) -> Result<Term> {
        validate_patch(patch)?;
        let stamp = self.clock.tick(hlc::wall_ms());
        let site = self.site_id.clone();
        let tx = self.conn.transaction()?;
        let id = upsert_term(&tx, &site, stamp, language, text, text_lc, word_count, patch)?;
        tx.commit()?;
        self.term_by_id(&id)
    }

    /// Give `status` to every one of these words that is New: one without a term gets one, and one whose term has status 0 (a
    /// dictionary form saved as a parent, say) is changed. Others are left alone. What this device has seen is recorded, so that
    /// a status another device had given meanwhile wins once they sync (`bulk`).
    pub fn mark_new_terms(&mut self, language: &str, items: &[NewWord], status: i64, log: MarkLog) -> Result<MarkedTerms> {
        let patch = TermPatch { status: Some(status), ..Default::default() };
        validate_patch(&patch)?;
        let mut stamp = self.clock.tick(hlc::wall_ms());
        let first = stamp;
        let site = self.site_id.clone();
        let header = self.bulk_header(false)?;
        let tx = self.conn.transaction()?;
        let mut count = 0;
        let mut headed = 0;
        for (text, text_lc, wc) in items {
            let now: Option<i64> = tx
                .prepare_cached("SELECT status FROM terms WHERE language = ?1 AND text_lc = ?2 AND deleted = 0")?
                .query_row(params![language, text_lc], |r| r.get(0))
                .optional()?;
            if now.unwrap_or(0) == 0 {
                if log != MarkLog::EachWord && count > 0 && count % BATCH_WORDS == 0 {
                    stamp = self.clock.tick(hlc::wall_ms());
                }
                let alone = log == MarkLog::EachWord
                    || tx.prepare_cached("SELECT 1 FROM terms WHERE id = ?1 AND (deleted = 0 OR concept_id IS NOT NULL)")?.exists([term_id(language, text_lc)])?;
                if headed != stamp {
                    insert_event(&tx, &site, stamp, bulk::BULK, None, None, &header)?;
                    headed = stamp;
                }
                let id = upsert_term_logged(&tx, &site, stamp, language, text, text_lc, *wc, &patch, alone)?;
                if !alone {
                    insert_event(&tx, &site, stamp, bulk::MARKED, Some(language), Some(("term", &id)), &serde_json::json!({ "to": status }))?;
                }
                count += 1;
            }
        }
        if let (MarkLog::Batch(source), true) = (log, count > 0) {
            let payload = serde_json::json!({ "count": count, "to": status, "source": source, "first": first.to_string() });
            insert_event(&tx, &site, stamp, "terms.marked", Some(language), None, &payload)?;
        }
        tx.commit()?;
        Ok(MarkedTerms { count, stamp })
    }

    /// What a bulk write notes with each of its time stamps.
    fn bulk_header(&self, undo: bool) -> Result<serde_json::Value> {
        let mut seen = self.vector()?;
        seen.remove(&self.site_id);
        Ok(serde_json::json!(bulk::Header { undo, seen }))
    }

    /// Take back a `mark_new_terms`, given its `stamp`: its words are New again. A term that has nothing but what the batch gave
    /// it is tombstoned. Left alone are terms changed since (any column, or a parent link from or to the term) and those that
    /// have a status from another device too. Returns how many; a second call undoes none.
    pub fn undo_mark_new(&mut self, marked_stamp: u64) -> Result<usize> {
        let mut stamp = self.clock.tick(hlc::wall_ms());
        let site = self.site_id.clone();
        let header = self.bulk_header(true)?;
        let tx = self.conn.transaction()?;
        let batch: Option<(String, Option<String>)> = tx
            .query_row(
                &format!("SELECT e.language, json_extract(e.payload, '$.first') {LIVE_BATCHES} AND e.hlc = ?2"),
                params![site, marked_stamp as i64],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let first = batch.as_ref().and_then(|(_, first)| first.as_ref()?.parse().ok()).unwrap_or(marked_stamp);
        // The words of the batch, by the event of each; and by the clocks, for a batch from before every word had one. Every
        // write has its own stamp (a batch has several, with none of anything else between them).
        let terms: Vec<(String, String, i64, i64, bool)> = tx
            .prepare(
                "SELECT t.id, t.language, t.status, w.hlc,
                        EXISTS (SELECT 1 FROM events e WHERE e.subject_type = 'term' AND e.subject_id = t.id AND e.type = 'term.status' AND e.hlc = w.hlc AND e.site_id = ?2)
                 FROM (SELECT subject_id id, hlc FROM events WHERE hlc BETWEEN ?3 AND ?1 AND site_id = ?2 AND subject_type = 'term' AND type IN ('term.status', 'term.marked')
                       UNION SELECT row_id, hlc FROM _changes WHERE hlc BETWEEN ?3 AND ?1 AND site_id = ?2 AND tbl = 'terms' AND col = 'status') w
                 JOIN terms t ON t.id = w.id WHERE t.deleted = 0 ORDER BY w.hlc, w.id",
            )?
            .query_map(params![marked_stamp as i64, site, first as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
            .collect::<std::result::Result<_, _>>()?;
        let mut back = vec![];
        {
            let mut words = bulk::Settler::new(&tx);
            let batch = (site.as_str(), first as i64, marked_stamp as i64);
            for (id, language, status, at, logged) in terms {
                if let Some(left) = words.without(&id, at, batch)? {
                    back.push((id, language, status, left, logged));
                }
            }
        }
        let mut count = 0;
        for (i, (id, language, status, left, logged)) in back.iter().enumerate() {
            let new_stamp = batch.is_some() && i > 0 && i % (4 * BATCH_WORDS) == 0;
            if new_stamp {
                stamp = self.clock.tick(hlc::wall_ms());
            }
            if new_stamp || i == 0 {
                insert_event(&tx, &site, stamp, bulk::BULK, None, None, &header)?;
            }
            // A word that has a status from elsewhere keeps it; only the mark is taken back.
            let write = match left {
                bulk::Left::Status => None,
                bulk::Left::New => Some(("status", 0.into())),
                bulk::Left::Nothing => Some(("deleted", 1.into())),
            };
            count += usize::from(write.is_some());
            let logged = *logged && write.is_some();
            if let Some(write) = write {
                update_cols(&tx, "terms", id, &[write], stamp, &site)?;
            }
            let (ty, payload) = if logged { ("term.status", serde_json::json!({ "from": status, "to": 0 })) } else { (bulk::UNMARKED, serde_json::json!({})) };
            insert_event(&tx, &site, stamp, ty, Some(language), Some(("term", id)), &payload)?;
        }
        if let Some((language, _)) = batch {
            let payload = serde_json::json!({ "count": count, "batch": marked_stamp.to_string() });
            insert_event(&tx, &site, stamp, "terms.unmarked", Some(&language), None, &payload)?;
        }
        tx.commit()?;
        Ok(count)
    }

    /// The keys of every word of a language that isn't New.
    pub fn marked_keys(&self, language: &str) -> Result<HashSet<String>> {
        let mut stmt = self.conn.prepare("SELECT text_lc FROM terms WHERE language = ?1 AND deleted = 0 AND status <> 0")?;
        Ok(stmt.query_map([language], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?)
    }

    /// The batches of a language that `undo_mark_new` can still take back, newest first.
    pub fn marked_batches(&self, language: &str) -> Result<Vec<MarkedBatch>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT e.hlc, json_extract(e.payload, '$.count'), COALESCE(json_extract(e.payload, '$.source'), '') {LIVE_BATCHES}
             AND e.language = ?2 ORDER BY e.hlc DESC"
        ))?;
        let rows = stmt.query_map(params![self.site_id, language], |r| {
            let stamp: i64 = r.get(0)?;
            Ok(MarkedBatch { undo: stamp.to_string(), count: r.get(1)?, source: r.get(2)?, at: stamp >> 16 })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn find_term(&self, language: &str, text_lc: &str) -> Result<Option<Term>> {
        match find_term(&self.conn, language, text_lc)? {
            Some(id) => Ok(Some(self.term_by_id(&id)?)),
            None => Ok(None),
        }
    }

    fn term_by_id(&self, id: &str) -> Result<Term> {
        let mut term = self.conn.query_row(
            "SELECT id, language, text, text_lc, lemma, status, translation, reading, notes, word_count
             FROM terms WHERE id = ?1",
            [id],
            |r| {
                Ok(Term {
                    id: r.get(0)?,
                    language: r.get(1)?,
                    text: r.get(2)?,
                    text_lc: r.get(3)?,
                    lemma: r.get(4)?,
                    status: r.get(5)?,
                    translation: r.get(6)?,
                    reading: r.get(7)?,
                    notes: r.get(8)?,
                    word_count: r.get(9)?,
                    parents: vec![],
                })
            },
        )?;
        let mut stmt = self.conn.prepare(
            "SELECT t.id, t.text FROM term_parents tp JOIN terms t ON t.id = tp.parent_id
             WHERE tp.term_id = ?1 AND tp.deleted = 0 AND t.deleted = 0 ORDER BY tp.created_at, tp.id",
        )?;
        term.parents = stmt
            .query_map([id], |r| Ok(TermRef { id: r.get(0)?, text: r.get(1)? }))?
            .collect::<std::result::Result<_, _>>()?;
        Ok(term)
    }

    /// Replace the parent set of a term.
    pub fn set_term_parents(&mut self, term_id: &str, parent_ids: &[String]) -> Result<()> {
        let gone: Vec<String> = {
            let mut stmt = self.conn.prepare("SELECT parent_id FROM term_parents WHERE term_id = ?1 AND deleted = 0")?;
            stmt.query_map([term_id], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?
        };
        let gone: Vec<String> = gone.into_iter().filter(|p| !parent_ids.contains(p)).collect();
        self.change_term_parents(term_id, parent_ids, &gone)
    }

    /// Add and remove parents of a term; links not named are not written, so a newer change to them on another device stays.
    /// Removed links are tombstoned, re-added ones revived.
    pub fn change_term_parents(&mut self, term_id: &str, add: &[String], remove: &[String]) -> Result<()> {
        if add.iter().any(|p| p == term_id) {
            return Err(Error::Invalid("a term cannot be its own parent".into()));
        }
        let stamp = self.clock.tick(hlc::wall_ms());
        let site = self.site_id.clone();
        let tx = self.conn.transaction()?;
        for (parents, deleted) in [(remove, 1i64), (add, 0)] {
            for parent in parents {
                let link: Option<(String, i64)> = tx
                    .query_row("SELECT id, deleted FROM term_parents WHERE term_id = ?1 AND parent_id = ?2", [term_id, parent], |r| {
                        Ok((r.get(0)?, r.get(1)?))
                    })
                    .optional()?;
                match link {
                    Some((id, now)) if now != deleted => update_cols(&tx, "term_parents", &id, &[("deleted", deleted.into())], stamp, &site)?,
                    None if deleted == 0 => {
                        let cols: Vec<(&str, Value)> = vec![
                            ("created_at", (hlc::wall_ms() as i64).into()),
                            ("deleted", 0.into()),
                            ("term_id", term_id.to_string().into()),
                            ("parent_id", parent.clone().into()),
                        ];
                        put_row(&tx, "term_parents", &derive_id("term_parents", &[term_id, parent]), &cols, stamp, &site)?;
                    }
                    _ => {}
                }
            }
        }
        let mut words = bulk::Settler::new(&tx);
        for end in add.iter().chain(remove).map(String::as_str).chain([term_id]) {
            words.settle(end)?;
        }
        drop(words);
        tx.commit()?;
        Ok(())
    }

    /// The newest time stamp this store has seen or given out; pass it to `terms_changed_since` later.
    pub fn last_stamp(&self) -> u64 {
        self.clock.last()
    }

    /// Whether a term or a parent link was written after `stamp`.
    pub fn terms_changed_since(&self, stamp: u64) -> Result<bool> {
        let sql = "SELECT EXISTS(SELECT 1 FROM _changes WHERE hlc > ?1 AND tbl IN ('terms', 'term_parents'))";
        Ok(self.conn.query_row(sql, [stamp as i64], |r| r.get(0))?)
    }

    /// Every live term of a language, for coloring tokens (`text_lc` → state).
    pub fn term_states(&self, language: &str) -> Result<Vec<TermStateRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, text_lc, status, word_count FROM terms WHERE language = ?1 AND deleted = 0 ORDER BY created_at, rowid",
        )?;
        let rows = stmt.query_map([language], |r| {
            Ok(TermStateRow { id: r.get(0)?, text_lc: r.get(1)?, status: r.get(2)?, word_count: r.get(3)? })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Terms with `min <= status <= max`, oldest first, with parents.
    pub fn list_terms(&self, language: &str, min: i64, max: i64) -> Result<Vec<Term>> {
        let ids: Vec<String> = {
            let mut stmt = self.conn.prepare(
                "SELECT id FROM terms WHERE language = ?1 AND deleted = 0 AND status BETWEEN ?2 AND ?3
                 ORDER BY created_at, rowid",
            )?;
            stmt.query_map(params![language, min, max], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?
        };
        ids.iter().map(|id| self.term_by_id(id)).collect()
    }

    // ---- events --------------------------------------------------------------------------------

    /// Append to the event log (SPEC §4.3).
    pub fn emit_event(
        &mut self,
        ty: &str,
        language: Option<&str>,
        subject: Option<(&str, &str)>,
        payload: &serde_json::Value,
    ) -> Result<()> {
        let stamp = self.clock.tick(hlc::wall_ms());
        insert_event(&self.conn, &self.site_id, stamp, ty, language, subject, payload)
    }

    // ---- extensions: state, settings, storage, events ------------------------------------------

    /// Per-extension user choices (SPEC §4.2 `extension_state`).
    pub fn ext_states(&self) -> Result<Vec<ExtStateRow>> {
        let mut stmt =
            self.conn.prepare("SELECT id, enabled, settings, languages FROM extension_state WHERE deleted = 0 ORDER BY id")?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?))
        })?;
        rows.map(|r| {
            let (id, enabled, settings, languages) = r?;
            Ok(ExtStateRow {
                id,
                enabled: enabled != 0,
                settings: serde_json::from_str(&settings).unwrap_or_else(|_| serde_json::json!({})),
                languages: serde_json::from_str(&languages).unwrap_or_default(),
            })
        })
        .collect()
    }

    /// Create the row if missing, then change the given columns that differ.
    pub fn set_ext_state(
        &mut self,
        id: &str,
        enabled: Option<bool>,
        settings: Option<&serde_json::Value>,
        languages: Option<&[String]>,
    ) -> Result<()> {
        let stamp = self.clock.tick(hlc::wall_ms());
        let site = self.site_id.clone();
        let tx = self.conn.transaction()?;
        let exists: bool = tx.query_row("SELECT count(*) FROM extension_state WHERE id = ?1", [id], |r| Ok(r.get::<_, i64>(0)? > 0))?;
        let mut cols: Vec<(&str, Value)> = Vec::new();
        if let Some(e) = enabled {
            cols.push(("enabled", i64::from(e).into()));
        }
        if let Some(s) = settings {
            cols.push(("settings", s.to_string().into()));
        }
        if let Some(l) = languages {
            cols.push(("languages", serde_json::to_string(l).unwrap_or_else(|_| "[]".into()).into()));
        }
        if exists {
            let mut cur = tx.query_row("SELECT enabled, settings, languages FROM extension_state WHERE id = ?1", [id], |r| {
                Ok((Value::Integer(r.get(0)?), Value::Text(r.get(1)?), Value::Text(r.get(2)?)))
            })?;
            cols.retain(|(name, v)| match *name {
                "enabled" => *v != cur.0,
                "settings" => *v != std::mem::replace(&mut cur.1, Value::Null),
                _ => *v != std::mem::replace(&mut cur.2, Value::Null),
            });
            update_cols(&tx, "extension_state", id, &cols, stamp, &site)?;
        } else {
            let mut all: Vec<(&str, Value)> = vec![
                ("created_at", (hlc::wall_ms() as i64).into()),
                ("deleted", 0.into()),
                ("enabled", 1.into()),
                ("settings", "{}".to_string().into()),
                ("languages", "[]".to_string().into()),
            ];
            for (name, v) in cols {
                if let Some(slot) = all.iter_mut().find(|(n, _)| *n == name) {
                    slot.1 = v;
                }
            }
            insert_row(&tx, "extension_state", id, &all, stamp, &site)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Synced user setting (`settings` table; the row id is the key).
    pub fn get_setting(&self, key: &str) -> Result<Option<serde_json::Value>> {
        let v: Option<String> = self
            .conn
            .query_row("SELECT value FROM settings WHERE id = ?1 AND deleted = 0", [key], |r| r.get(0))
            .ok();
        Ok(v.and_then(|s| serde_json::from_str(&s).ok()))
    }

    pub fn set_setting(&mut self, key: &str, value: &serde_json::Value) -> Result<()> {
        let stamp = self.clock.tick(hlc::wall_ms());
        let site = self.site_id.clone();
        let tx = self.conn.transaction()?;
        let text = value.to_string();
        let row: Option<(String, i64)> =
            tx.query_row("SELECT value, deleted FROM settings WHERE id = ?1", [key], |r| Ok((r.get(0)?, r.get(1)?))).ok();
        match row {
            None => insert_row(
                &tx,
                "settings",
                key,
                &[("created_at", (hlc::wall_ms() as i64).into()), ("deleted", 0.into()), ("value", text.into())],
                stamp,
                &site,
            )?,
            Some((old, deleted)) => {
                let mut cols: Vec<(&str, Value)> = Vec::new();
                if old != text {
                    cols.push(("value", text.into()));
                }
                if deleted != 0 {
                    cols.push(("deleted", 0.into()));
                }
                update_cols(&tx, "settings", key, &cols, stamp, &site)?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Per-extension key/value store (`ext_data`).
    pub fn ext_data_get(&self, ext: &str, key: &str) -> Result<Option<serde_json::Value>> {
        let v: Option<String> = self
            .conn
            .query_row("SELECT value FROM ext_data WHERE extension_id = ?1 AND key = ?2 AND deleted = 0", params![ext, key], |r| r.get(0))
            .ok();
        Ok(v.and_then(|s| serde_json::from_str(&s).ok()))
    }

    pub fn ext_data_keys(&self, ext: &str) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare("SELECT key FROM ext_data WHERE extension_id = ?1 AND deleted = 0 ORDER BY key")?;
        Ok(stmt.query_map([ext], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?)
    }

    pub fn ext_data_set(&mut self, ext: &str, key: &str, value: &serde_json::Value) -> Result<()> {
        let stamp = self.clock.tick(hlc::wall_ms());
        let site = self.site_id.clone();
        let tx = self.conn.transaction()?;
        let text = value.to_string();
        let row: Option<(String, String, i64)> = tx
            .query_row("SELECT id, value, deleted FROM ext_data WHERE extension_id = ?1 AND key = ?2", params![ext, key], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .ok();
        match row {
            None => insert_row(
                &tx,
                "ext_data",
                &derive_id("ext_data", &[ext, key]),
                &[
                    ("created_at", (hlc::wall_ms() as i64).into()),
                    ("deleted", 0.into()),
                    ("extension_id", ext.to_string().into()),
                    ("key", key.to_string().into()),
                    ("value", text.into()),
                ],
                stamp,
                &site,
            )?,
            Some((id, old, deleted)) => {
                let mut cols: Vec<(&str, Value)> = Vec::new();
                if old != text {
                    cols.push(("value", text.into()));
                }
                if deleted != 0 {
                    cols.push(("deleted", 0.into()));
                }
                update_cols(&tx, "ext_data", &id, &cols, stamp, &site)?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Tombstone a key. Returns whether it existed.
    pub fn ext_data_delete(&mut self, ext: &str, key: &str) -> Result<bool> {
        let stamp = self.clock.tick(hlc::wall_ms());
        let site = self.site_id.clone();
        let tx = self.conn.transaction()?;
        let id: Option<String> = tx
            .query_row("SELECT id FROM ext_data WHERE extension_id = ?1 AND key = ?2 AND deleted = 0", params![ext, key], |r| r.get(0))
            .ok();
        if let Some(id) = &id {
            update_cols(&tx, "ext_data", id, &[("deleted", 1.into())], stamp, &site)?;
        }
        tx.commit()?;
        Ok(id.is_some())
    }

    /// Per-extension key/value pairs that stay on this device (`local_settings`, never synced).
    pub fn ext_local_get(&self, ext: &str, key: &str) -> Result<Option<serde_json::Value>> {
        let v: Option<String> = self
            .conn
            .query_row("SELECT value FROM local_settings WHERE key = ?1", [ext_local_key(ext, key)], |r| r.get(0))
            .optional()?;
        Ok(v.and_then(|s| serde_json::from_str(&s).ok()))
    }

    pub fn ext_local_keys(&self, ext: &str) -> Result<Vec<String>> {
        let prefix = ext_local_key(ext, "");
        let mut stmt = self.conn.prepare("SELECT substr(key, length(?1) + 1) FROM local_settings WHERE substr(key, 1, length(?1)) = ?1 ORDER BY key")?;
        Ok(stmt.query_map([prefix], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?)
    }

    pub fn ext_local_set(&self, ext: &str, key: &str, value: &serde_json::Value) -> Result<()> {
        self.conn.execute(
            "INSERT INTO local_settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![ext_local_key(ext, key), value.to_string()],
        )?;
        Ok(())
    }

    /// Returns whether the key existed.
    pub fn ext_local_delete(&self, ext: &str, key: &str) -> Result<bool> {
        Ok(self.conn.execute("DELETE FROM local_settings WHERE key = ?1", [ext_local_key(ext, key)])? > 0)
    }

    /// One term by id, with parents.
    pub fn get_term(&self, id: &str) -> Result<Term> {
        self.term_by_id(id)
    }

    /// Live terms of a language whose text, lemma-free form or translation contains `query`.
    pub fn search_terms(&self, language: &str, query: &str, status: Option<i64>, limit: usize) -> Result<Vec<Term>> {
        let ids: Vec<String> = {
            let mut stmt = self.conn.prepare(
                "SELECT id FROM terms WHERE language = ?1 AND deleted = 0
                   AND (?2 = '' OR instr(text_lc, lower(?2)) > 0 OR instr(lower(coalesce(translation, '')), lower(?2)) > 0)
                   AND (?3 IS NULL OR status = ?3)
                 ORDER BY created_at, rowid LIMIT ?4",
            )?;
            stmt.query_map(params![language, query, status, limit as i64], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?
        };
        ids.iter().map(|id| self.term_by_id(id)).collect()
    }

    /// Events inserted after SQLite rowid `after` (for forwarding to the UI), oldest first.
    pub fn events_after(&self, after: i64, limit: usize) -> Result<Vec<(i64, EventRow)>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT rowid, id, hlc, type, language, subject_type, subject_id, payload, site_id FROM events
             WHERE rowid > ?1 AND NOT {} ORDER BY rowid LIMIT ?2",
            bulk::INTERNAL
        ))?;
        let rows = stmt.query_map(params![after, limit as i64], |r| Ok((r.get::<_, i64>(0)?, event_row(r, 1, &self.site_id)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Every event after `after` that a listener needs to hear of when a batch was marked or unmarked: not the `term.status` of
    /// each word, unless the word has a card. The batch has an event of its own.
    pub fn batch_events_after(&self, after: i64) -> Result<Vec<EventRow>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT id, hlc, type, language, subject_type, subject_id, payload, site_id FROM events e WHERE rowid > ?1 AND NOT {}
             AND (type <> 'term.status' OR EXISTS (SELECT 1 FROM terms t WHERE t.id = e.subject_id AND t.concept_id IS NOT NULL))
             ORDER BY rowid",
            bulk::INTERNAL
        ))?;
        let rows = stmt.query_map([after], |r| event_row(r, 0, &self.site_id))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Highest event rowid (0 if none).
    pub fn last_event_rowid(&self) -> Result<i64> {
        Ok(self.conn.query_row("SELECT COALESCE(MAX(rowid), 0) FROM events", [], |r| r.get(0))?)
    }

    /// Newest-first query. `ty` matches exactly, or as a prefix when it ends in `*`.
    pub fn events_query(&self, ty: Option<&str>, since_ms: Option<i64>, limit: usize) -> Result<Vec<EventRow>> {
        let (exact, prefix) = match ty {
            Some(t) if t.ends_with('*') => (None, Some(t.trim_end_matches('*').to_string())),
            Some(t) => (Some(t.to_string()), None),
            None => (None, None),
        };
        let mut stmt = self.conn.prepare(&format!(
            "SELECT id, hlc, type, language, subject_type, subject_id, payload, site_id FROM events
             WHERE (type = ?1 OR (?1 IS NULL AND NOT {}))
               AND (?2 IS NULL OR substr(type, 1, length(?2)) = ?2)
               AND (?3 IS NULL OR hlc >= ?3)
             ORDER BY hlc DESC, id DESC LIMIT ?4",
            bulk::INTERNAL
        ))?;
        let since_hlc = since_ms.map(|ms| hlc::pack(ms.max(0) as u64, 0) as i64);
        let rows = stmt.query_map(params![exact, prefix, since_hlc, limit as i64], |r| event_row(r, 0, &self.site_id))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Cached tokenizer output for a part if its fingerprint still matches (SPEC §5.3).
    pub fn token_cache_get(&self, part_id: &str, fingerprint: &str) -> Option<String> {
        let tokens: Option<String> = self
            .conn
            .query_row("SELECT tokens FROM local_token_cache WHERE part_id = ?1 AND fingerprint = ?2", params![part_id, fingerprint], |r| r.get(0))
            .ok();
        if tokens.is_some() {
            let _ = self.conn.execute("UPDATE local_token_cache SET used_at = ?1 WHERE part_id = ?2", params![crate::hlc::wall_ms() as i64, part_id]);
        }
        tokens
    }

    /// Store tokenizer output for a part, keeping the `keep` most recently used rows. Failures are ignored:
    /// the cache is an optimisation.
    pub fn token_cache_put(&self, part_id: &str, fingerprint: &str, tokens: &str, keep: i64) {
        let _ = self.conn.execute(
            "INSERT INTO local_token_cache (part_id, fingerprint, tokens, used_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(part_id) DO UPDATE SET fingerprint = ?2, tokens = ?3, used_at = ?4",
            params![part_id, fingerprint, tokens, crate::hlc::wall_ms() as i64],
        );
        let _ = self.conn.execute(
            "DELETE FROM local_token_cache WHERE part_id NOT IN (SELECT part_id FROM local_token_cache ORDER BY used_at DESC LIMIT ?1)",
            params![keep],
        );
    }

    /// Tombstone a term (its parent links are left; they hide with it). Returns whether it existed.
    pub fn delete_term(&mut self, language: &str, text_lc: &str) -> Result<bool> {
        let stamp = self.clock.tick(hlc::wall_ms());
        let site = self.site_id.clone();
        let tx = self.conn.transaction()?;
        let id = find_term(&tx, language, text_lc)?;
        if let Some(id) = &id {
            update_cols(&tx, "terms", id, &[("deleted", 1.into())], stamp, &site)?;
            insert_event(&tx, &site, stamp, bulk::DELETED, Some(language), Some(("term", id)), &serde_json::json!({}))?;
            bulk::Settler::new(&tx).settle(id)?;
        }
        tx.commit()?;
        Ok(id.is_some())
    }

    /// All live media rows (SPEC §9.6 uses them to decide which files to fetch).
    pub fn media_list(&self) -> Result<Vec<MediaRow>> {
        let mut stmt = self.conn.prepare("SELECT id, mime, size, original_name FROM media WHERE deleted = 0 ORDER BY id")?;
        let rows = stmt.query_map([], |r| Ok(MediaRow { id: r.get(0)?, mime: r.get(1)?, size: r.get(2)?, original_name: r.get(3)? }))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    // ---- dictionaries and extension packages (SPEC §9.6) -----------------------------------------

    /// Record that a dictionary archive (already in the media store as `media_hash`) was imported.
    pub fn put_dictionary(&mut self, media_hash: &str, title: &str, revision: Option<&str>, language: &str) -> Result<()> {
        let stamp = self.clock.tick(hlc::wall_ms());
        let site = self.site_id.clone();
        let tx = self.conn.transaction()?;
        let mut cols: Vec<(&str, Value)> = vec![
            ("created_at", (hlc::wall_ms() as i64).into()),
            ("deleted", 0.into()),
            ("title", title.to_string().into()),
            ("language", language.to_string().into()),
            ("media_hash", media_hash.to_string().into()),
            ("enabled", 1.into()),
        ];
        if let Some(r) = revision {
            cols.push(("revision", r.to_string().into()));
        }
        put_row(&tx, "dictionaries", media_hash, &cols, stamp, &site)?;
        tx.commit()?;
        Ok(())
    }

    pub fn dictionaries(&self) -> Result<Vec<DictionaryRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, title, revision, language, media_hash, enabled FROM dictionaries WHERE deleted = 0 ORDER BY created_at, id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(DictionaryRow {
                id: r.get(0)?,
                title: r.get(1)?,
                revision: r.get(2)?,
                language: r.get(3)?,
                media_hash: r.get(4)?,
                enabled: r.get::<_, i64>(5)? != 0,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Ids of tombstoned dictionaries (peers remove their local index for them).
    pub fn deleted_dictionary_ids(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare("SELECT id FROM dictionaries WHERE deleted = 1")?;
        Ok(stmt.query_map([], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?)
    }

    pub fn delete_dictionary(&mut self, id: &str) -> Result<bool> {
        self.tombstone("dictionaries", id)
    }

    // ---- library read access for extensions (SPEC §18.2) --------------------------------------

    /// Works for `alst.library.works`: optionally one language and only those with at least one timed part.
    pub fn library_works(&self, language: Option<&str>, timed_only: bool) -> Result<Vec<LibraryWork>> {
        let mut stmt = self.conn.prepare(
            "SELECT w.id, w.language, w.title, w.kind, w.created_at,
                    (SELECT count(*) FROM parts p WHERE p.work_id = w.id AND p.deleted = 0),
                    (SELECT count(*) FROM parts p WHERE p.work_id = w.id AND p.deleted = 0 AND p.timing IS NOT NULL AND p.media_hash IS NOT NULL),
                    (SELECT p.id FROM parts p WHERE p.work_id = w.id AND p.deleted = 0 AND (?3 = 0 OR (p.timing IS NOT NULL AND p.media_hash IS NOT NULL)) ORDER BY p.idx LIMIT 1)
             FROM works w WHERE w.deleted = 0 AND w.archived = 0 AND (?1 IS NULL OR w.language = ?1)
             ORDER BY w.created_at DESC, w.id DESC",
        )?;
        let rows = stmt.query_map(params![language, 0, timed_only as i64], |r| {
            Ok(LibraryWork {
                id: r.get(0)?,
                language: r.get(1)?,
                title: r.get(2)?,
                kind: r.get(3)?,
                created_at: r.get(4)?,
                part_count: r.get(5)?,
                timed_parts: r.get(6)?,
                first_part_id: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<Vec<_>, _>>()?.into_iter().filter(|w| !timed_only || w.timed_parts > 0).collect())
    }

    /// The parts of a work in order, for `alst.library.parts`: `timed` = has audio and cue timing.
    pub fn library_parts(&self, work_id: &str) -> Result<Vec<LibraryPartInfo>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, idx, title, word_count, (media_hash IS NOT NULL AND timing IS NOT NULL) FROM parts
             WHERE work_id = ?1 AND deleted = 0 AND work_id IN (SELECT id FROM works WHERE deleted = 0) ORDER BY idx",
        )?;
        let rows = stmt.query_map([work_id], |r| Ok(LibraryPartInfo { id: r.get(0)?, idx: r.get(1)?, title: r.get(2)?, word_count: r.get(3)?, timed: r.get::<_, i64>(4)? != 0 }))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// A part with its work's language and title, for `alst.library.part`.
    pub fn library_part(&self, id: &str) -> Result<LibraryPart> {
        self.conn
            .query_row(
                "SELECT p.id, p.work_id, p.idx, p.title, p.text, p.media_hash, p.timing, w.language, w.title
                 FROM parts p JOIN works w ON w.id = p.work_id WHERE p.id = ?1 AND p.deleted = 0 AND w.deleted = 0",
                [id],
                |r| {
                    Ok(LibraryPart {
                        id: r.get(0)?,
                        work_id: r.get(1)?,
                        idx: r.get(2)?,
                        part_title: r.get(3)?,
                        text: r.get(4)?,
                        media_hash: r.get(5)?,
                        timing: r.get::<_, Option<String>>(6)?.and_then(|t| serde_json::from_str(&t).ok()),
                        language: r.get(7)?,
                        title: r.get(8)?,
                    })
                },
            )
            .map_err(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Error::Invalid(format!("no part {id}")),
                e => e.into(),
            })
    }

    // ---- recordings (device-local, SPEC §18.4) ------------------------------------------------

    pub fn recording_add(&mut self, id: &str, ext_id: &str, duration_ms: i64, source: &serde_json::Value, bytes: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO local_recordings (id, extension_id, created_at, duration_ms, source, bytes) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![id, ext_id, hlc::wall_ms() as i64, duration_ms, source.to_string(), bytes],
        )?;
        Ok(())
    }

    /// Newest first; `rowid` (insertion order) settles recordings made in the same millisecond.
    pub fn recordings_of(&self, ext_id: &str) -> Result<Vec<RecordingRow>> {
        let mut stmt = self.conn.prepare("SELECT id, created_at, duration_ms, source, bytes FROM local_recordings WHERE extension_id = ?1 ORDER BY created_at DESC, rowid DESC")?;
        let rows = stmt.query_map([ext_id], |r| {
            Ok(RecordingRow {
                id: r.get(0)?,
                created_at: r.get(1)?,
                duration_ms: r.get(2)?,
                source: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or(serde_json::Value::Null),
                bytes: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Delete one recording row (returns whether it belonged to `ext_id`).
    pub fn recording_delete(&mut self, ext_id: &str, id: &str) -> Result<bool> {
        Ok(self.conn.execute("DELETE FROM local_recordings WHERE id = ?1 AND extension_id = ?2", params![id, ext_id])? > 0)
    }

    pub fn recordings_delete_all(&mut self, ext_id: &str) -> Result<usize> {
        Ok(self.conn.execute("DELETE FROM local_recordings WHERE extension_id = ?1", [ext_id])?)
    }

    // ---- native extension approvals (device-local, SPEC §18.1) ---------------------------------

    /// Ids of native extensions the user confirmed on this device.
    pub fn native_approved(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare("SELECT id FROM local_native_approvals ORDER BY id")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn approve_native(&mut self, id: &str, version: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO local_native_approvals (id, version, approved_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET version = excluded.version, approved_at = excluded.approved_at",
            rusqlite::params![id, version, hlc::wall_ms() as i64],
        )?;
        Ok(())
    }

    pub fn revoke_native(&mut self, id: &str) -> Result<()> {
        self.conn.execute("DELETE FROM local_native_approvals WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Record an installed `.alext` (already in the media store as `media_hash`).
    pub fn put_extension_package(&mut self, ext_id: &str, version: &str, media_hash: &str) -> Result<()> {
        let stamp = self.clock.tick(hlc::wall_ms());
        let site = self.site_id.clone();
        let tx = self.conn.transaction()?;
        let cols: Vec<(&str, Value)> = vec![
            ("created_at", (hlc::wall_ms() as i64).into()),
            ("deleted", 0.into()),
            ("version", version.to_string().into()),
            ("media_hash", media_hash.to_string().into()),
        ];
        put_row(&tx, "extension_packages", ext_id, &cols, stamp, &site)?;
        tx.commit()?;
        Ok(())
    }

    pub fn extension_packages(&self) -> Result<Vec<ExtPackageRow>> {
        let mut stmt = self.conn.prepare("SELECT id, version, media_hash FROM extension_packages WHERE deleted = 0 ORDER BY id")?;
        let rows = stmt.query_map([], |r| Ok(ExtPackageRow { id: r.get(0)?, version: r.get(1)?, media_hash: r.get(2)? }))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn deleted_extension_package_ids(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare("SELECT id FROM extension_packages WHERE deleted = 1")?;
        Ok(stmt.query_map([], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?)
    }

    pub fn delete_extension_package(&mut self, ext_id: &str) -> Result<bool> {
        self.tombstone("extension_packages", ext_id)
    }

    // ---- content packs (SPEC §10.3) --------------------------------------------------------------

    /// Record (or update, for a newer version of the same pack) an imported pack.
    pub fn put_pack(&mut self, row: &PackRow) -> Result<()> {
        let stamp = self.clock.tick(hlc::wall_ms());
        let site = self.site_id.clone();
        let tx = self.conn.transaction()?;
        let opt = |v: &Option<String>| -> Value { v.clone().map_or(Value::Null, Value::Text) };
        let cols: Vec<(&str, Value)> = vec![
            ("created_at", (hlc::wall_ms() as i64).into()),
            ("deleted", 0.into()),
            ("title", row.title.clone().into()),
            ("language", row.language.clone().into()),
            ("topic", opt(&row.topic)),
            ("level", opt(&row.level)),
            ("description", opt(&row.description)),
            ("created_by", opt(&row.created_by)),
            ("version_at", opt(&row.version_at)),
            ("manifest", row.manifest.clone().into()),
        ];
        put_row(&tx, "packs", &row.id, &cols, stamp, &site)?;
        tx.commit()?;
        Ok(())
    }

    pub fn packs(&self) -> Result<Vec<PackRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, title, language, topic, level, description, created_by, version_at, manifest
             FROM packs WHERE deleted = 0 ORDER BY created_at, id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(PackRow {
                id: r.get(0)?,
                title: r.get(1)?,
                language: r.get(2)?,
                topic: r.get(3)?,
                level: r.get(4)?,
                description: r.get(5)?,
                created_by: r.get(6)?,
                version_at: r.get(7)?,
                manifest: r.get(8)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Item ids of `pack_id` that already have a work on this device (including works that arrived by sync).
    pub fn imported_pack_items(&self, pack_id: &str) -> Result<HashSet<String>> {
        let mut stmt = self.conn.prepare("SELECT pack_item FROM works WHERE pack_id = ?1 AND pack_item IS NOT NULL AND deleted = 0")?;
        Ok(stmt.query_map([pack_id], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?)
    }

    /// Item ids of `pack_id` whose work was deleted and not imported again.
    pub fn deleted_pack_items(&self, pack_id: &str) -> Result<HashSet<String>> {
        let live = self.imported_pack_items(pack_id)?;
        let mut stmt = self.conn.prepare("SELECT pack_item FROM works WHERE pack_id = ?1 AND pack_item IS NOT NULL AND deleted = 1")?;
        let mut gone: HashSet<String> = stmt.query_map([pack_id], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?;
        gone.retain(|i| !live.contains(i));
        Ok(gone)
    }

    /// What [`Self::seed_terms`] would do, without writing.
    pub fn seed_counts(&self, language: &str, items: &[SeedTerm]) -> Result<SeedCounts> {
        let mut c = SeedCounts::default();
        for it in items {
            match find_term(&self.conn, language, &it.text_lc)? {
                None => c.new += 1,
                Some(id) => {
                    if !seed_fills(&self.conn, &id, it)?.is_empty() {
                        c.fill += 1;
                    } else {
                        c.existing += 1;
                    }
                }
            }
        }
        Ok(c)
    }

    /// Seed vocabulary: create missing terms at status 0 and fill only empty `translation`, `reading` and
    /// `notes` of existing ones. Never changes a status.
    pub fn seed_terms(&mut self, language: &str, items: &[SeedTerm]) -> Result<SeedCounts> {
        let stamp = self.clock.tick(hlc::wall_ms());
        let site = self.site_id.clone();
        let tx = self.conn.transaction()?;
        let mut c = SeedCounts::default();
        let some = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_string());
        for it in items {
            match find_term(&tx, language, &it.text_lc)? {
                None => {
                    let patch = TermPatch { status: Some(0), translation: some(&it.translation), reading: some(&it.reading), notes: some(&it.notes), lemma: None };
                    upsert_term(&tx, &site, stamp, language, &it.text, &it.text_lc, it.word_count, &patch)?;
                    c.new += 1;
                }
                Some(id) => {
                    let changes = seed_fills(&tx, &id, it)?;
                    if changes.is_empty() {
                        c.existing += 1;
                    } else {
                        update_cols(&tx, "terms", &id, &changes, stamp, &site)?;
                        c.fill += 1;
                    }
                }
            }
        }
        tx.commit()?;
        Ok(c)
    }

    fn tombstone(&mut self, tbl: &str, id: &str) -> Result<bool> {
        let stamp = self.clock.tick(hlc::wall_ms());
        let site = self.site_id.clone();
        let tx = self.conn.transaction()?;
        let live: bool = tx.query_row(&format!("SELECT count(*) FROM {tbl} WHERE id = ?1 AND deleted = 0"), [id], |r| Ok(r.get::<_, i64>(0)? > 0))?;
        if live {
            update_cols(&tx, tbl, id, &[("deleted", 1.into())], stamp, &site)?;
        }
        tx.commit()?;
        Ok(live)
    }

    /// Connection for device-local `local_*` tables (dictionaries). Never use it for synced tables.
    pub fn local_conn(&self) -> &Connection {
        &self.conn
    }

    #[cfg(test)]
    fn conn(&self) -> &Connection {
        &self.conn
    }
}

/// Columns of `works` that may be updated through the store.
#[derive(Debug, Clone, Copy)]
pub enum WorkCol {
    Title,
    Author,
    Archived,
    Deleted,
}

impl WorkCol {
    fn name(self) -> &'static str {
        match self {
            WorkCol::Title => "title",
            WorkCol::Author => "author",
            WorkCol::Archived => "archived",
            WorkCol::Deleted => "deleted",
        }
    }
}

/// Columns of an existing term that a seed entry would fill (only where the term has nothing).
fn seed_fills(conn: &Connection, id: &str, it: &SeedTerm) -> Result<Vec<(&'static str, Value)>> {
    let (tr, rd, nt): (Option<String>, Option<String>, Option<String>) =
        conn.query_row("SELECT translation, reading, notes FROM terms WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let mut out = Vec::new();
    for (name, new, old) in [("translation", &it.translation, tr), ("reading", &it.reading, rd), ("notes", &it.notes, nt)] {
        if !new.trim().is_empty() && old.as_deref().is_none_or(|o| o.trim().is_empty()) {
            out.push((name, Value::Text(new.trim().to_string())));
        }
    }
    Ok(out)
}

/// Extension ids have no `:`, so extensions can't reach each other's keys or the app's own.
/// The sha256 digests written in a text (JSON, a card field).
fn hashes_in(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| crate::media::is_hash(w))
}

fn ext_local_key(ext: &str, key: &str) -> String {
    format!("ext:{ext}:{key}")
}

fn validate_patch(p: &TermPatch) -> Result<()> {
    match p.status {
        Some(s) if !STATUSES.contains(&s) => Err(Error::Invalid(format!("invalid status {s}"))),
        _ => Ok(()),
    }
}

fn find_term(conn: &Connection, language: &str, text_lc: &str) -> Result<Option<String>> {
    // The id is derived from the natural key (SPEC §9.1), so there is at most one row.
    Ok(conn.query_row("SELECT id FROM terms WHERE id = ?1 AND deleted = 0", [term_id(language, text_lc)], |r| r.get(0)).ok())
}

/// Whether there is a row, deleted or not.
fn row_exists(conn: &Connection, tbl: &str, id: &str) -> Result<bool> {
    Ok(conn.prepare_cached(&format!("SELECT 1 FROM {tbl} WHERE id = ?1"))?.exists([id])?)
}

#[allow(clippy::too_many_arguments)]
fn upsert_term(tx: &Transaction, site: &str, stamp: u64, language: &str, text: &str, text_lc: &str, word_count: i64, patch: &TermPatch) -> Result<String> {
    upsert_term_logged(tx, site, stamp, language, text, text_lc, word_count, patch, true)
}

/// `log`: write a `term.status` if the status changes.
#[allow(clippy::too_many_arguments)]
fn upsert_term_logged(
    tx: &Transaction,
    site: &str,
    stamp: u64,
    language: &str,
    text: &str,
    text_lc: &str,
    word_count: i64,
    patch: &TermPatch,
    log: bool,
) -> Result<String> {
    let opt = |v: &Option<String>| -> Value { v.clone().map_or(Value::Null, Value::Text) };
    match find_term(tx, language, text_lc)? {
        None => {
            let id = term_id(language, text_lc);
            let status = patch.status.unwrap_or(0);
            let mut cols: Vec<(&str, Value)> = vec![
                ("created_at", (hlc::wall_ms() as i64).into()),
                ("deleted", 0.into()),
                ("language", language.to_string().into()),
                ("text", text.to_string().into()),
                ("text_lc", text_lc.to_string().into()),
                ("status", status.into()),
                ("tags", "[]".to_string().into()),
                ("word_count", word_count.into()),
            ];
            // A tombstone of the same term is revived: every column is written again with a fresh clock, so
            // nothing of the deleted row comes back (SPEC §9.1).
            let revive = row_exists(tx, "terms", &id)?;
            for (name, v) in [
                ("translation", &patch.translation),
                ("reading", &patch.reading),
                ("notes", &patch.notes),
                ("lemma", &patch.lemma),
            ] {
                if v.is_some() || revive {
                    cols.push((name, opt(v)));
                }
            }
            put_row(tx, "terms", &id, &cols, stamp, site)?;
            if status == 0 {
                bulk::Settler::new(tx).settle(&id)?;
            }
            if log && status != 0 {
                let payload = serde_json::json!({ "from": 0, "to": status });
                insert_event(tx, site, stamp, "term.status", Some(language), Some(("term", &id)), &payload)?;
            }
            Ok(id)
        }
        Some(id) => {
            let (status, translation, reading, notes, lemma): (i64, Option<String>, Option<String>, Option<String>, Option<String>) =
                tx.query_row("SELECT status, translation, reading, notes, lemma FROM terms WHERE id = ?1", [&id], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                })?;
            let mut changes: Vec<(&str, Value)> = Vec::new();
            if let Some(s) = patch.status.filter(|s| *s != status) {
                changes.push(("status", s.into()));
            }
            for (name, new, old) in [
                ("translation", &patch.translation, &translation),
                ("reading", &patch.reading, &reading),
                ("notes", &patch.notes, &notes),
                ("lemma", &patch.lemma, &lemma),
            ] {
                if new.is_some() && new != old {
                    changes.push((name, opt(new)));
                }
            }
            if !changes.is_empty() {
                update_cols(tx, "terms", &id, &changes, stamp, site)?;
            }
            if let Some(to) = patch.status.filter(|s| log && *s != status) {
                let payload = serde_json::json!({ "from": status, "to": to });
                insert_event(tx, site, stamp, "term.status", Some(language), Some(("term", &id)), &payload)?;
            }
            Ok(id)
        }
    }
}

fn insert_event(
    conn: &Connection,
    site: &str,
    stamp: u64,
    ty: &str,
    language: Option<&str>,
    subject: Option<(&str, &str)>,
    payload: &serde_json::Value,
) -> Result<()> {
    crate::sync::bump_clock(conn, site, stamp)?;
    conn.execute(
        "INSERT INTO events (id, hlc, site_id, type, language, subject_type, subject_id, payload)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![new_id(), stamp as i64, site, ty, language, subject.map(|s| s.0), subject.map(|s| s.1), payload.to_string()],
    )?;
    Ok(())
}

/// Update several columns of one row and record each in `_changes`.
pub(crate) fn update_cols(tx: &Transaction, tbl: &str, id: &str, cols: &[(&str, Value)], stamp: u64, site: &str) -> Result<()> {
    for (col, v) in cols {
        let n = tx.prepare_cached(&format!("UPDATE {tbl} SET {col} = ?1 WHERE id = ?2"))?.execute(params![v, id])?;
        if n == 0 {
            return Err(Error::Invalid(format!("no {tbl} row {id}")));
        }
        record_change(tx, tbl, id, col, v, stamp, site)?;
    }
    Ok(())
}

pub(crate) fn insert_row(tx: &Transaction, tbl: &str, id: &str, cols: &[(&str, Value)], stamp: u64, site: &str) -> Result<()> {
    let names: Vec<&str> = cols.iter().map(|(n, _)| *n).collect();
    let marks: Vec<String> = (2..cols.len() + 2).map(|i| format!("?{i}")).collect();
    let sql = format!("INSERT INTO {tbl} (id, {}) VALUES (?1, {})", names.join(", "), marks.join(", "));
    let mut args: Vec<Value> = vec![id.to_string().into()];
    args.extend(cols.iter().map(|(_, v)| v.clone()));
    tx.prepare_cached(&sql)?.execute(rusqlite::params_from_iter(args))?;
    for (col, v) in cols {
        record_change(tx, tbl, id, col, v, stamp, site)?;
    }
    Ok(())
}

/// Give a part other times and write its other content columns again, all with one clock (SPEC §8.6). Not `deleted`: a part
/// that another device has replaced meanwhile must stay gone.
pub(crate) fn record_part(tx: &Transaction, id: &str, title: &Option<String>, timing: &str, stamp: u64, site: &str) -> Result<()> {
    let (idx, text, words, media): (i64, String, i64, Option<String>) =
        tx.query_row("SELECT idx, text, word_count, media_hash FROM parts WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
    let cols = [
        ("idx", idx.into()),
        ("title", title.clone().into()),
        ("text", text.into()),
        ("word_count", words.into()),
        ("media_hash", media.into()),
        ("timing", timing.to_string().into()),
    ];
    update_cols(tx, "parts", id, &cols, stamp, site)
}

/// Insert the row, or if it exists (a tombstone being revived) write every given column again.
fn put_row(tx: &Transaction, tbl: &str, id: &str, cols: &[(&str, Value)], stamp: u64, site: &str) -> Result<()> {
    if row_exists(tx, tbl, id)? { update_cols(tx, tbl, id, cols, stamp, site) } else { insert_row(tx, tbl, id, cols, stamp, site) }
}

/// Upsert the column clock; the write wins only if `(hlc, site_id)` is newer. Also advances this site's
/// entry in the sync vector (SPEC §9.2).
fn record_change(tx: &Transaction, tbl: &str, row: &str, col: &str, v: &Value, stamp: u64, site: &str) -> Result<()> {
    crate::sync::bump_clock(tx, site, stamp)?;
    tx.prepare_cached(
        "INSERT INTO _changes (tbl, row_id, col, value, hlc, site_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(tbl, row_id, col) DO UPDATE SET value = excluded.value, hlc = excluded.hlc, site_id = excluded.site_id
         WHERE (excluded.hlc, excluded.site_id) > (_changes.hlc, _changes.site_id)",
    )?
    .execute(params![tbl, row, col, v, stamp as i64, site])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> NewWork {
        NewWork::text("es", "Hola", "uno dos tres")
    }

    #[test]
    fn site_id_is_stable_across_opens() {
        let dir = std::env::temp_dir().join(format!("alst-test-{}", new_id()));
        let path = dir.join("a.db");
        let a = Store::open(&path).unwrap().site_id().to_string();
        let b = Store::open(&path).unwrap().site_id().to_string();
        assert_eq!(a, b);
        assert_eq!(a.len(), 32);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn media_and_timing_round_trip_and_register_is_idempotent() {
        let mut s = Store::open_in_memory().unwrap();
        let h = "a".repeat(64);
        let m = s.register_media(&h, "audio/mpeg", 10, Some("x.mp3")).unwrap();
        assert_eq!(m.mime, "audio/mpeg");
        s.register_media(&h, "audio/other", 99, None).unwrap();
        assert_eq!(s.media_origin(&h).unwrap().as_deref(), Some(s.site_id()));
        assert_eq!(s.media_origin("nope").unwrap(), None);
        assert_eq!(s.media_info(&h).unwrap().unwrap().size, 10);
        let n: i64 = s.conn().query_row("SELECT count(*) FROM _changes WHERE tbl = 'media' AND row_id = ?1", [&h], |r| r.get(0)).unwrap();
        assert_eq!(n, 5);
        let mut w = sample();
        w.parts[0].media_hash = Some(h.clone());
        w.parts[0].timing = Some(r#"{"v":1,"cues":[]}"#.into());
        let w = s.create_work(w).unwrap();
        let p = s.get_part(&s.list_parts(&w.id).unwrap()[0].id).unwrap();
        assert_eq!(p.media_hash.as_deref(), Some(h.as_str()));
        assert_eq!(p.timing.as_deref(), Some(r#"{"v":1,"cues":[]}"#));
    }

    #[test]
    fn create_and_list_work() {
        let mut s = Store::open_in_memory().unwrap();
        let w = s.create_work(sample()).unwrap();
        let list = s.list_works().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, w.id);
        let wc: i64 = s.conn().query_row("SELECT word_count FROM parts WHERE work_id = ?1", [&w.id], |r| r.get(0)).unwrap();
        assert_eq!(wc, 3);
    }

    #[test]
    fn create_records_changes_for_every_column() {
        let mut s = Store::open_in_memory().unwrap();
        let w = s.create_work(sample()).unwrap();
        let (n, title): (i64, String) = s
            .conn()
            .query_row(
                "SELECT count(*), max(CASE WHEN col='title' THEN value END) FROM _changes WHERE tbl='works' AND row_id=?1",
                [&w.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(n, 8);
        assert_eq!(title, "Hola");
        let parts: i64 = s.conn().query_row("SELECT count(*) FROM _changes WHERE tbl='parts'", [], |r| r.get(0)).unwrap();
        assert_eq!(parts, 6);
    }

    #[test]
    fn update_advances_the_column_clock() {
        let mut s = Store::open_in_memory().unwrap();
        let w = s.create_work(sample()).unwrap();
        let clock = |s: &Store| -> i64 {
            s.conn()
                .query_row("SELECT hlc FROM _changes WHERE tbl='works' AND row_id=?1 AND col='title'", [&w.id], |r| r.get(0))
                .unwrap()
        };
        let before = clock(&s);
        s.update_work(&w.id, WorkCol::Title, "Adiós".to_string().into()).unwrap();
        assert!(clock(&s) > before);
        assert_eq!(s.list_works().unwrap()[0].title, "Adiós");
    }

    #[test]
    fn older_remote_change_does_not_overwrite_newer() {
        let mut s = Store::open_in_memory().unwrap();
        let w = s.create_work(sample()).unwrap();
        let tx = s.conn.transaction().unwrap();
        record_change(&tx, "works", &w.id, "title", &"stale".to_string().into(), 1, "zzz").unwrap();
        tx.commit().unwrap();
        let v: String = s
            .conn()
            .query_row("SELECT value FROM _changes WHERE row_id=?1 AND col='title'", [&w.id], |r| r.get(0))
            .unwrap();
        assert_eq!(v, "Hola");
    }

    #[test]
    fn empty_title_rejected() {
        let mut s = Store::open_in_memory().unwrap();
        let mut n = sample();
        n.title = "  ".into();
        assert!(s.create_work(n).is_err());
    }

    #[test]
    fn work_with_several_parts() {
        let mut s = Store::open_in_memory().unwrap();
        let mut n = sample();
        n.kind = "epub".into();
        n.author = Some("Ana".into());
        n.parts = (0..3)
            .map(|i| NewPart { title: Some(format!("Cap {i}")), text: format!("texto {i}"), word_count: 2, media_hash: None, timing: None })
            .collect();
        let w = s.create_work(n).unwrap();
        assert_eq!(w.part_count, 3);
        let parts = s.list_parts(&w.id).unwrap();
        assert_eq!(parts.iter().map(|p| p.idx).collect::<Vec<_>>(), vec![0, 1, 2]);
        let p = s.get_part(&parts[1].id).unwrap();
        assert_eq!((p.title.as_deref(), p.text.as_str()), (Some("Cap 1"), "texto 1"));
        assert_eq!(s.get_work(&w.id).unwrap().author.as_deref(), Some("Ana"));
        let mut empty = sample();
        empty.parts.clear();
        assert!(s.create_work(empty).is_err());
    }

    fn event_count(s: &Store, ty: &str) -> i64 {
        s.conn().query_row("SELECT count(*) FROM events WHERE type = ?1", [ty], |r| r.get(0)).unwrap()
    }

    #[test]
    fn save_term_creates_then_updates_per_column() {
        let mut s = Store::open_in_memory().unwrap();
        let patch = TermPatch { status: Some(2), translation: Some("hello".into()), ..Default::default() };
        let t = s.save_term("es", "Hola", "hola", 1, &patch).unwrap();
        assert_eq!((t.status, t.translation.as_deref(), t.text.as_str()), (2, Some("hello"), "Hola"));

        let clock = |s: &Store, col: &str| -> i64 {
            s.conn()
                .query_row("SELECT hlc FROM _changes WHERE tbl='terms' AND row_id=?1 AND col=?2", params![t.id, col], |r| r.get(0))
                .unwrap()
        };
        let (status_clock, tr_clock) = (clock(&s, "status"), clock(&s, "translation"));
        // Editing only notes leaves the other columns' clocks alone, and doesn't create a second row.
        let t2 = s.save_term("es", "HOLA", "hola", 1, &TermPatch { notes: Some("greeting".into()), ..Default::default() }).unwrap();
        assert_eq!(t2.id, t.id);
        assert_eq!(t2.text, "Hola");
        assert_eq!((t2.status, t2.notes.as_deref()), (2, Some("greeting")));
        assert_eq!((clock(&s, "status"), clock(&s, "translation")), (status_clock, tr_clock));
        assert_eq!(s.term_states("es").unwrap().len(), 1);
    }

    #[test]
    fn status_changes_emit_events_with_from_and_to() {
        let mut s = Store::open_in_memory().unwrap();
        let st = |n| TermPatch { status: Some(n), ..Default::default() };
        s.save_term("es", "gato", "gato", 1, &st(1)).unwrap();
        s.save_term("es", "gato", "gato", 1, &st(1)).unwrap(); // unchanged: no event
        s.save_term("es", "gato", "gato", 1, &st(99)).unwrap();
        assert_eq!(event_count(&s, "term.status"), 2);
        let payloads: Vec<String> = {
            let mut q = s.conn().prepare("SELECT payload FROM events WHERE type='term.status' ORDER BY hlc, id").unwrap();
            q.query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect()
        };
        assert_eq!(payloads, vec![r#"{"from":0,"to":1}"#, r#"{"from":1,"to":99}"#]);
        // Saving only a translation on a brand-new term creates status 0 without an event.
        s.save_term("es", "perro", "perro", 1, &TermPatch { translation: Some("dog".into()), ..Default::default() }).unwrap();
        assert_eq!(event_count(&s, "term.status"), 2);
    }

    #[test]
    fn invalid_status_rejected() {
        let mut s = Store::open_in_memory().unwrap();
        for bad in [6, 50, -1, 100] {
            let p = TermPatch { status: Some(bad), ..Default::default() };
            assert!(s.save_term("es", "x", "x", 1, &p).is_err());
        }
        assert!(s.term_states("es").unwrap().is_empty());
    }

    #[test]
    fn parents_are_replaced_with_tombstones_and_revived() {
        let mut s = Store::open_in_memory().unwrap();
        let mk = |s: &mut Store, w: &str| s.save_term("es", w, w, 1, &TermPatch::default()).unwrap().id;
        let (child, a, b) = (mk(&mut s, "corriendo"), mk(&mut s, "correr"), mk(&mut s, "corrida"));
        s.set_term_parents(&child, &[a.clone(), b.clone()]).unwrap();
        assert_eq!(s.find_term("es", "corriendo").unwrap().unwrap().parents.len(), 2);
        s.set_term_parents(&child, &[a.clone()]).unwrap();
        let t = s.find_term("es", "corriendo").unwrap().unwrap();
        assert_eq!(t.parents.iter().map(|p| p.text.as_str()).collect::<Vec<_>>(), vec!["correr"]);
        s.set_term_parents(&child, &[a.clone(), b]).unwrap();
        assert_eq!(s.find_term("es", "corriendo").unwrap().unwrap().parents.len(), 2);
        let rows: i64 = s.conn().query_row("SELECT count(*) FROM term_parents", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 2, "revived rather than duplicated");
        assert!(s.set_term_parents(&child, &[child.clone()]).is_err());
    }

    #[test]
    fn marking_new_words_skips_those_with_a_status_and_logs_events() {
        let mut s = Store::open_in_memory().unwrap();
        s.save_term("es", "uno", "uno", 1, &TermPatch { status: Some(3), ..Default::default() }).unwrap();
        let items: Vec<(String, String, i64)> =
            ["uno", "dos", "tres"].iter().map(|w| (w.to_string(), w.to_string(), 1)).collect();
        assert_eq!(s.mark_new_terms("es", &items, 99, MarkLog::EachWord).unwrap().count, 2);
        let by: std::collections::HashMap<_, _> = s.term_states("es").unwrap().into_iter().map(|t| (t.text_lc, t.status)).collect();
        assert_eq!((by["uno"], by["dos"], by["tres"]), (3, 99, 99));
        assert_eq!(s.list_terms("es", 99, 99).unwrap().len(), 2);
    }

    #[test]
    fn undoing_the_mark_removes_only_terms_untouched_since() {
        let mut s = Store::open_in_memory().unwrap();
        let word = |w: &str| (w.to_string(), w.to_string(), 1);
        s.save_term("es", "old", "old", 1, &TermPatch { status: Some(3), ..Default::default() }).unwrap();
        s.mark_new_terms("es", &[word("earlier")], 99, MarkLog::EachWord).unwrap();
        // "gone" was deleted once, with a translation; finishing brings it back blank.
        s.save_term("es", "gone", "gone", 1, &TermPatch { translation: Some("x".into()), ..Default::default() }).unwrap();
        s.delete_term("es", "gone").unwrap();
        let made = s.mark_new_terms("es", &["old", "gone", "plain", "edited", "parent", "child", "again"].map(word), 99, MarkLog::EachWord).unwrap();
        assert_eq!(made.count, 6);

        s.save_term("es", "edited", "edited", 1, &TermPatch { translation: Some("t".into()), ..Default::default() }).unwrap();
        let parent = s.find_term("es", "parent").unwrap().unwrap().id;
        let child = s.find_term("es", "child").unwrap().unwrap().id;
        s.set_term_parents(&child, &[parent]).unwrap();
        // changed and changed back: still the user's decision
        s.save_term("es", "again", "again", 1, &TermPatch { status: Some(2), ..Default::default() }).unwrap();
        s.save_term("es", "again", "again", 1, &TermPatch { status: Some(99), ..Default::default() }).unwrap();

        let events = event_count(&s, "term.status");
        assert_eq!(s.undo_mark_new(made.stamp).unwrap(), 2, "plain and gone");
        assert_eq!(event_count(&s, "term.status"), events + 2);
        let mut left: Vec<String> = s.term_states("es").unwrap().into_iter().map(|t| t.text_lc).collect();
        left.sort();
        assert_eq!(left, ["again", "child", "earlier", "edited", "old", "parent"]);
        assert_eq!(s.undo_mark_new(made.stamp).unwrap(), 0, "only once");
    }

    #[test]
    fn marking_new_words_and_undoing_it_restores_words_that_had_a_row() {
        let mut s = Store::open_in_memory().unwrap();
        let mut new = |w: &str, tr: Option<&str>| s.save_term("es", w, w, 1, &TermPatch { translation: tr.map(Into::into), ..Default::default() }).unwrap().id;
        // A dictionary form saved as a parent, a word from a pack, one opened and saved while New, and one not in the part.
        let (hablar, pack, _edited, _elsewhere) = (new("hablar", None), new("pack", Some("x")), new("edited", None), new("elsewhere", None));
        let form = s.save_term("es", "hablaron", "hablaron", 1, &TermPatch { status: Some(2), ..Default::default() }).unwrap().id;
        s.set_term_parents(&form, &[hablar.clone()]).unwrap();
        let before: Vec<Term> = [&hablar, &pack].map(|id| s.get_term(id).unwrap()).to_vec();

        let words = ["hablar", "pack", "edited", "hablaron", "fresh"].map(|w| (w.to_string(), w.to_string(), 1));
        let made = s.mark_new_terms("es", &words, 99, MarkLog::EachWord).unwrap();
        assert_eq!(made.count, 4);
        let status = |s: &Store, w: &str| s.find_term("es", w).unwrap().map(|t| t.status);
        assert_eq!(["hablar", "pack", "edited", "hablaron", "fresh", "elsewhere"].map(|w| status(&s, w)), [99, 99, 99, 2, 99, 0].map(Some));
        assert_eq!(event_count(&s, "term.status"), 5);

        s.save_term("es", "edited", "edited", 1, &TermPatch { status: Some(4), ..Default::default() }).unwrap();
        assert_eq!(s.undo_mark_new(made.stamp).unwrap(), 3);
        assert_eq!(["hablar", "pack", "edited", "hablaron", "fresh"].map(|w| status(&s, w)), [Some(0), Some(0), Some(4), Some(2), None]);
        let after: Vec<Term> = [&hablar, &pack].map(|id| s.get_term(id).unwrap()).to_vec();
        assert_eq!(after, before);
        assert_eq!(s.get_term(&form).unwrap().parents[0].id, hablar);
        assert_eq!(s.undo_mark_new(made.stamp).unwrap(), 0, "only once");
    }

    #[test]
    fn a_batch_is_logged_once_listed_and_undone_as_a_whole() {
        let word = |w: &str| (w.to_string(), w.to_lowercase(), 1);
        let status = |v| TermPatch { status: Some(v), ..Default::default() };
        let mut s = Store::open_in_memory().unwrap();
        s.save_term("es", "Learning", "learning", 1, &status(2)).unwrap();
        s.save_term("es", "Ignored", "ignored", 1, &status(98)).unwrap();
        s.save_term("es", "Seeded", "seeded", 1, &TermPatch { translation: Some("t".into()), ..status(0) }).unwrap();
        s.save_term("es", "Gone", "gone", 1, &status(3)).unwrap();
        s.delete_term("es", "gone").unwrap();
        let before = s.term_states("es").unwrap();
        let each = event_count(&s, "term.status");
        let cursor = s.last_event_rowid().unwrap();

        let words = ["Learning", "Ignored", "Seeded", "Gone", "Casa", "Perro", "Gato", "Casa"].map(word);
        let made = s.mark_new_terms("es", &words, 99, MarkLog::Batch("sweep")).unwrap();
        assert_eq!(made.count, 5, "a word twice in the list counts once");
        assert_eq!(event_count(&s, "terms.marked"), 1);
        assert_eq!(event_count(&s, "term.status") - each, 1, "only the word that had a term");
        assert_eq!(s.find_term("es", "learning").unwrap().unwrap().status, 2);
        assert_eq!(s.find_term("es", "ignored").unwrap().unwrap().status, 98);
        assert_eq!(s.find_term("es", "gone").unwrap().unwrap().translation, None);
        let sent: Vec<String> = s.batch_events_after(cursor).unwrap().into_iter().map(|e| e.ty).collect();
        assert_eq!(sent, ["terms.marked"], "listeners hear of the batch, not of each word");

        let batches = s.marked_batches("es").unwrap();
        assert_eq!((batches.len(), batches[0].count, batches[0].source.as_str()), (1, 5, "sweep"));
        assert_eq!(batches[0].undo, made.stamp.to_string());
        assert!(s.marked_batches("ko").unwrap().is_empty());

        s.save_term("es", "Perro", "perro", 1, &status(1)).unwrap();
        assert_eq!(s.undo_mark_new(made.stamp).unwrap(), 4);
        assert_eq!(event_count(&s, "terms.unmarked"), 1);
        assert!(s.marked_batches("es").unwrap().is_empty());
        let perro = s.find_term("es", "perro").unwrap().unwrap();
        assert_eq!(perro.status, 1);
        s.delete_term("es", "perro").unwrap();
        let after = s.term_states("es").unwrap();
        let brief = |v: &[TermStateRow]| v.iter().map(|t| (t.id.clone(), t.status)).collect::<Vec<_>>();
        assert_eq!(brief(&after), brief(&before));
        // And again.
        assert_eq!(s.mark_new_terms("es", &words, 99, MarkLog::Batch("sweep")).unwrap().count, 5);
        assert_eq!(s.undo_mark_new(made.stamp).unwrap(), 0, "the first batch is done with");
        assert_eq!(event_count(&s, "terms.unmarked"), 1);
        // Nothing new: nothing to undo.
        s.mark_new_terms("es", &words, 99, MarkLog::Batch("sweep")).unwrap();
        assert_eq!(s.marked_batches("es").unwrap().len(), 1);
    }

    #[test]
    fn a_word_with_a_card_marked_in_a_batch_is_still_announced() {
        let mut s = Store::open_in_memory().unwrap();
        s.save_term("es", "hablar", "hablar", 1, &TermPatch::default()).unwrap();
        s.conn.execute("INSERT INTO concepts (id, created_at, language, key) VALUES ('k', 1, 'es', 'hablar')", []).unwrap();
        s.conn.execute("UPDATE terms SET concept_id = 'k'", []).unwrap();
        let cursor = s.last_event_rowid().unwrap();
        s.mark_new_terms("es", &["hablar", "casa"].map(|w| (w.to_string(), w.to_string(), 1)), 99, MarkLog::Batch("list")).unwrap();
        let sent: Vec<String> = s.batch_events_after(cursor).unwrap().into_iter().map(|e| e.ty).collect();
        assert_eq!(sent, ["term.status", "terms.marked"]);
    }

    /// Measures; run with `cargo test --release -p alst-core ten_thousand -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn ten_thousand_words() {
        let dir = std::env::temp_dir().join(format!("alst-10k-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = Store::open(&dir.join("a.db")).unwrap();
        let mut b = Store::open(&dir.join("b.db")).unwrap();
        let words: Vec<NewWord> = (0..10_000).map(|i| (format!("palabra{i}"), format!("palabra{i}"), 1)).collect();
        // The other device has given 100 of them a status, and has a long history.
        for (d, n) in [(&mut s, 5_000), (&mut b, 200_000)] {
            let site = d.site_id.clone();
            let stamps: Vec<u64> = (0..n).map(|_| d.clock.tick(hlc::wall_ms())).collect();
            let tx = d.conn.transaction().unwrap();
            for (i, stamp) in stamps.into_iter().enumerate() {
                let to = serde_json::json!({ "from": i % 5, "to": (i + 1) % 5 });
                insert_event(&tx, &site, stamp, "term.status", Some("es"), Some(("term", &format!("{site}-{}", i % 3000))), &to).unwrap();
            }
            tx.commit().unwrap();
        }
        for (text, lc, _) in words.iter().step_by(100) {
            b.save_term("es", text, lc, 1, &TermPatch { status: Some(2), ..Default::default() }).unwrap();
        }
        let t = std::time::Instant::now();
        let made = s.mark_new_terms("es", &words, 99, MarkLog::Batch("sweep")).unwrap();
        println!("save {:?}", t.elapsed());
        let send = |s: &Store, b: &mut Store, what: &str| {
            let (mut n, mut bytes, mut longest, mut batches) = (0, 0, std::time::Duration::ZERO, 0);
            let t = std::time::Instant::now();
            let mut cursor = crate::sync::Cursor::new(b.vector().unwrap());
            loop {
                let batch = s.next_batch(&mut cursor, 500).unwrap();
                if batch.is_empty() {
                    break;
                }
                (n, batches) = (n + batch.changes.len() + batch.events.len(), batches + 1);
                bytes += serde_json::to_vec(&batch).unwrap().len();
                let one = std::time::Instant::now();
                b.apply(&batch).unwrap();
                longest = longest.max(one.elapsed());
            }
            println!("sync of {what}: {n} rows, {batches} batches, {} kB as JSON, {:?}, longest apply {longest:?}", bytes / 1000, t.elapsed());
        };
        send(&s, &mut b, "save");
        assert_eq!(b.list_terms("es", 99, 99).unwrap().len(), 9_900);
        send(&s, &mut b, "nothing");
        s.save_term("es", "otra", "otra", 1, &TermPatch { status: Some(1), ..Default::default() }).unwrap();
        send(&s, &mut b, "one word");
        let t = std::time::Instant::now();
        assert_eq!(s.undo_mark_new(made.stamp).unwrap(), 10_000);
        println!("undo {:?}", t.elapsed());
        send(&s, &mut b, "undo");
        assert_eq!(b.term_states("es").unwrap().len(), 101);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn emit_event_appends() {
        let mut s = Store::open_in_memory().unwrap();
        s.emit_event("part.read", Some("es"), Some(("part", "p1")), &serde_json::json!({"words_read": 10})).unwrap();
        assert_eq!(event_count(&s, "part.read"), 1);
    }
    #[test]
    fn ext_state_creates_then_changes_only_differing_columns() {
        let mut s = Store::open_in_memory().unwrap();
        s.set_ext_state("addon.x", Some(false), None, None).unwrap();
        let st = &s.ext_states().unwrap()[0];
        assert_eq!((st.id.as_str(), st.enabled, st.languages.len()), ("addon.x", false, 0));
        let clock = |s: &Store, col: &str| -> i64 {
            s.conn().query_row("SELECT hlc FROM _changes WHERE tbl='extension_state' AND col=?1", [col], |r| r.get(0)).unwrap()
        };
        let enabled_clock = clock(&s, "enabled");
        s.set_ext_state("addon.x", Some(false), Some(&serde_json::json!({"a": 1})), Some(&["es".to_string()])).unwrap();
        let st = &s.ext_states().unwrap()[0];
        assert_eq!((st.settings.clone(), st.languages.clone()), (serde_json::json!({"a": 1}), vec!["es".to_string()]));
        assert_eq!(clock(&s, "enabled"), enabled_clock, "unchanged column keeps its clock");
        s.set_ext_state("addon.x", Some(true), None, None).unwrap();
        assert!(s.ext_states().unwrap()[0].enabled);
        assert_eq!(s.ext_states().unwrap().len(), 1);
    }

    #[test]
    fn settings_and_ext_data_roundtrip_with_tombstones() {
        let mut s = Store::open_in_memory().unwrap();
        assert_eq!(s.get_setting("ext.providers.es").unwrap(), None);
        s.set_setting("ext.providers.es", &serde_json::json!({"es.pos": "a"})).unwrap();
        s.set_setting("ext.providers.es", &serde_json::json!({"es.pos": "b"})).unwrap();
        assert_eq!(s.get_setting("ext.providers.es").unwrap(), Some(serde_json::json!({"es.pos": "b"})));

        s.ext_data_set("e1", "k", &serde_json::json!([1, 2])).unwrap();
        s.ext_data_set("e2", "k", &serde_json::json!("other")).unwrap();
        assert_eq!(s.ext_data_get("e1", "k").unwrap(), Some(serde_json::json!([1, 2])));
        assert_eq!(s.ext_data_keys("e1").unwrap(), vec!["k"]);
        assert!(s.ext_data_delete("e1", "k").unwrap());
        assert!(!s.ext_data_delete("e1", "k").unwrap());
        assert_eq!(s.ext_data_get("e1", "k").unwrap(), None);
        assert_eq!(s.ext_data_get("e2", "k").unwrap(), Some(serde_json::json!("other")), "namespaced per extension");
        s.ext_data_set("e1", "k", &serde_json::json!(3)).unwrap();
        assert_eq!(s.ext_data_get("e1", "k").unwrap(), Some(serde_json::json!(3)), "revived");
        let rows: i64 = s.conn().query_row("SELECT count(*) FROM ext_data WHERE extension_id='e1'", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 1);
    }

    #[test]
    fn event_queries_and_forwarding_cursor() {
        let mut s = Store::open_in_memory().unwrap();
        let cursor = s.last_event_rowid().unwrap();
        s.emit_event("part.read", Some("es"), Some(("part", "p1")), &serde_json::json!({"unknown_count": 3})).unwrap();
        s.emit_event("addon.x/seen", None, None, &serde_json::json!({})).unwrap();
        s.emit_event("part.read", Some("es"), None, &serde_json::json!({"unknown_count": 5})).unwrap();
        let fresh = s.events_after(cursor, 100).unwrap();
        assert_eq!(fresh.len(), 3);
        assert_eq!(s.events_after(fresh[2].0, 100).unwrap().len(), 0);
        let reads = s.events_query(Some("part.read"), None, 10).unwrap();
        assert_eq!(reads.len(), 2);
        assert_eq!(reads[0].payload["unknown_count"], 5, "newest first");
        assert_eq!(s.events_query(Some("addon.x/*"), None, 10).unwrap().len(), 1);
        assert_eq!(s.events_query(None, None, 2).unwrap().len(), 2);
        assert_eq!(s.events_query(None, Some(i64::MAX / 100000), 10).unwrap().len(), 0);
        assert!(fresh[0].1.ts > 1_600_000_000_000);
    }

    #[test]
    fn token_cache_matches_on_fingerprint_and_keeps_the_most_recent() {
        let s = Store::open_in_memory().unwrap();
        assert_eq!(s.token_cache_get("p1", "f1"), None);
        s.token_cache_put("p1", "f1", "[1]", 2);
        assert_eq!(s.token_cache_get("p1", "f1").as_deref(), Some("[1]"));
        assert_eq!(s.token_cache_get("p1", "other"), None, "a different fingerprint is a miss");
        s.token_cache_put("p1", "f2", "[2]", 2);
        assert_eq!(s.token_cache_get("p1", "f1"), None, "replaced in place");
        assert_eq!(s.token_cache_get("p1", "f2").as_deref(), Some("[2]"));
        s.conn().execute("UPDATE local_token_cache SET used_at = 1", []).unwrap();
        s.token_cache_put("p2", "f", "[a]", 2);
        s.token_cache_put("p3", "f", "[b]", 2);
        let n: i64 = s.conn().query_row("SELECT count(*) FROM local_token_cache", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 2, "bounded");
        assert_eq!(s.token_cache_get("p1", "f2"), None, "the oldest went");
    }

    #[test]
    fn term_search_by_text_translation_and_status() {
        let mut s = Store::open_in_memory().unwrap();
        let p = |status, tr: &str| TermPatch { status: Some(status), translation: Some(tr.into()), ..Default::default() };
        s.save_term("es", "gato", "gato", 1, &p(1, "cat")).unwrap();
        s.save_term("es", "gatito", "gatito", 1, &p(2, "kitten")).unwrap();
        s.save_term("es", "perro", "perro", 1, &p(1, "dog")).unwrap();
        s.save_term("fr", "chat", "chat", 1, &p(1, "cat")).unwrap();
        let q = |q: &str, st| s.search_terms("es", q, st, 50).unwrap().into_iter().map(|t| t.text_lc).collect::<Vec<_>>();
        assert_eq!(q("gat", None), vec!["gato", "gatito"]);
        assert_eq!(q("cat", None), vec!["gato"]);
        assert_eq!(q("", Some(1)), vec!["gato", "perro"]);
        assert_eq!(q("gat", Some(2)), vec!["gatito"]);
        let id = s.find_term("es", "gato").unwrap().unwrap().id;
        assert_eq!(s.get_term(&id).unwrap().translation.as_deref(), Some("cat"));
    }

    #[test]
    fn pack_work_records_origin_and_attribution() {
        let mut s = Store::open_in_memory().unwrap();
        let pack = WorkPack { pack_id: "p".into(), pack_item: "a1".into(), license: Some("CC-BY-4.0".into()), attribution: Some("El País".into()) };
        let w = s.create_work_in_pack(sample(), Some(&pack)).unwrap();
        let got = s.get_work(&w.id).unwrap();
        assert_eq!((got.pack_id.as_deref(), got.pack_item.as_deref(), got.source_license.as_deref(), got.attribution.as_deref()), (Some("p"), Some("a1"), Some("CC-BY-4.0"), Some("El País")));
        assert!(s.imported_pack_items("p").unwrap().contains("a1"));
        assert!(s.imported_pack_items("other").unwrap().is_empty());
        // A plain work has none of it.
        let plain = s.create_work(sample()).unwrap();
        assert_eq!(s.get_work(&plain.id).unwrap().pack_id, None);
    }

    fn seed(text: &str, tr: &str, nt: &str) -> SeedTerm {
        SeedTerm { text: text.into(), text_lc: text.to_lowercase(), word_count: 1, translation: tr.into(), reading: String::new(), notes: nt.into() }
    }

    #[test]
    fn seed_creates_at_status_zero_fills_only_empty_fields_and_never_changes_status() {
        let mut s = Store::open_in_memory().unwrap();
        s.save_term("es", "gato", "gato", 1, &TermPatch { status: Some(3), ..Default::default() }).unwrap();
        s.save_term("es", "perro", "perro", 1, &TermPatch { status: Some(2), translation: Some("dog".into()), ..Default::default() }).unwrap();
        let items = [seed("bujía", "spark plug", ""), seed("gato", "cat", "n1"), seed("perro", "hound", "n2")];
        assert_eq!(s.seed_counts("es", &items).unwrap(), SeedCounts { new: 1, fill: 2, existing: 0 });
        assert_eq!(s.seed_terms("es", &items).unwrap(), SeedCounts { new: 1, fill: 2, existing: 0 });
        let t = |k: &str| s.find_term("es", k).unwrap().unwrap();
        assert_eq!((t("bujía").status, t("bujía").translation.as_deref()), (0, Some("spark plug")));
        assert_eq!((t("gato").status, t("gato").translation.as_deref(), t("gato").notes.as_deref()), (3, Some("cat"), Some("n1")));
        // An existing translation is kept; only the empty notes were filled.
        assert_eq!((t("perro").status, t("perro").translation.as_deref(), t("perro").notes.as_deref()), (2, Some("dog"), Some("n2")));
        // Seeding again changes nothing.
        assert_eq!(s.seed_terms("es", &items).unwrap(), SeedCounts { new: 0, fill: 0, existing: 3 });
    }
}
