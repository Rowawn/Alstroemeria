//! Many words marked or unmarked at once, and what other devices had done to those words meanwhile (SPEC §9.10).
//!
//! A bulk write only means the words that were New where it was made. By the column clocks alone it would beat a status that
//! another device had given earlier and not yet synced. So each bulk write records what its device had seen, and here the
//! status and `deleted` of a term follow from `_changes` and the events alone. Nothing new is written, so every device that
//! has the same data shows the same, whatever the order it came in.

use crate::Result;
use crate::sync::Vector;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::rc::Rc;

/// One per time stamp of a bulk write: `Header` as payload.
pub(crate) const BULK: &str = "terms.bulk";
/// A word of a batch that has no `term.status`: marked `{to}`, or taken back.
pub(crate) const MARKED: &str = "term.marked";
pub(crate) const UNMARKED: &str = "term.unmarked";
pub(crate) const DELETED: &str = "term.deleted";

/// SQL: an event for this module only; nobody else hears of it.
pub(crate) const INTERNAL: &str = "type IN ('terms.bulk', 'term.marked', 'term.unmarked', 'term.deleted')";

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Header {
    /// Takes marks back, rather than marking.
    pub undo: bool,
    /// The marking device's vector.
    pub seen: Vector,
}

impl Header {
    /// Whether the write at `at`, by the device `site`, was made without knowing of the one at `(hlc, by)`.
    fn unseen(&self, at: i64, site: &str, hlc: i64, by: &str) -> bool {
        hlc > if by == site { at } else { self.seen.get(by).copied().unwrap_or(0) }
    }
}

/// Something that happened to a word. `bulk` is `None` for what the user (or a review) did to this word alone.
struct Entry {
    hlc: i64,
    site: String,
    to: i64,
    bulk: Option<Rc<Header>>,
}

/// What a word has besides one batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Left {
    /// A status.
    Status,
    /// A term without a status, as with a translation or a parent link.
    New,
    Nothing,
}

/// The status a word should have, given everything done to it, oldest first: the newest bulk mark that stands, else the newest
/// status given to the word itself, else New. A mark stands unless it was taken back, the word was changed by hand after it, or
/// it was made without knowing that the word had a status.
fn meaning(entries: &[Entry]) -> i64 {
    let hand = entries.iter().rev().find(|e| e.bulk.is_none());
    let mark = entries.iter().enumerate().rev().find(|(i, m)| {
        let Some(b) = m.bulk.as_ref().filter(|b| !b.undo) else { return false };
        // The next bulk write to this word by the same device is the undo of this one, if it is an undo.
        let undone = entries[i + 1..].iter().filter(|e| e.site == m.site).find_map(|e| e.bulk.as_ref()).is_some_and(|b| b.undo);
        let beaten = hand.is_some_and(|h| (h.hlc, &h.site) > (m.hlc, &m.site) || (h.to != 0 && b.unseen(m.hlc, &m.site, h.hlc, &h.site)));
        !undone && !beaten
    });
    mark.map(|(_, m)| m.to).or(hand.map(|h| h.to)).unwrap_or(0)
}

pub(crate) struct Settler<'c> {
    conn: &'c Connection,
    headers: HashMap<(i64, String), Option<Rc<Header>>>,
    links: Option<HashMap<String, Vec<(i64, String)>>>,
}

impl<'c> Settler<'c> {
    pub fn new(conn: &'c Connection) -> Self {
        Settler { conn, headers: HashMap::new(), links: None }
    }

    fn header(&mut self, hlc: i64, site: &str) -> Result<Option<Rc<Header>>> {
        let key = (hlc, site.to_string());
        if let Some(h) = self.headers.get(&key) {
            return Ok(h.clone());
        }
        let payload: Option<String> = self
            .conn
            .prepare_cached("SELECT payload FROM events WHERE type = ?1 AND hlc = ?2 AND site_id = ?3")?
            .query_row(params![BULK, hlc, site], |r| r.get(0))
            .optional()?;
        let h = payload.and_then(|p| serde_json::from_str(&p).ok()).map(Rc::new);
        self.headers.insert(key, h.clone());
        Ok(h)
    }

    fn entries(&mut self, term: &str) -> Result<Vec<Entry>> {
        let rows: Vec<(i64, String, i64)> = self
            .conn
            .prepare_cached(
                "SELECT hlc, site_id, COALESCE(json_extract(payload, '$.to'), 0) FROM events
                 WHERE subject_type = 'term' AND subject_id = ?1 AND type IN ('term.status', 'term.marked', 'term.unmarked', 'term.deleted')
                 ORDER BY hlc, site_id, id",
            )?
            .query_map([term], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<std::result::Result<_, _>>()?;
        let mut out = vec![];
        for (hlc, site, to) in rows {
            let bulk = self.header(hlc, &site)?;
            out.push(Entry { hlc, site, to, bulk });
        }
        Ok(out)
    }

    /// The clocks of the parent links from or to a term.
    fn links(&mut self, term: &str) -> Result<&[(i64, String)]> {
        if self.links.is_none() {
            let mut map: HashMap<String, Vec<(i64, String)>> = HashMap::new();
            let mut stmt = self.conn.prepare_cached(
                "SELECT p.term_id, p.parent_id, c.hlc, c.site_id FROM _changes c JOIN term_parents p ON p.id = c.row_id WHERE c.tbl = 'term_parents'",
            )?;
            let mut rows = stmt.query([])?;
            while let Some(r) = rows.next()? {
                for end in 0..2 {
                    map.entry(r.get(end)?).or_default().push((r.get(2)?, r.get(3)?));
                }
            }
            self.links = Some(map);
        }
        Ok(self.links.as_ref().and_then(|m| m.get(term)).map_or(&[], Vec::as_slice))
    }

    /// Clocks of what anyone wrote to a term or its parent links, other than in bulk.
    fn own_writes(&mut self, term: &str) -> Result<Vec<(i64, String)>> {
        let cols: Vec<(i64, String)> = self
            .conn
            .prepare_cached("SELECT DISTINCT hlc, site_id FROM _changes WHERE tbl = 'terms' AND row_id = ?1")?
            .query_map([term], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<std::result::Result<_, _>>()?;
        let mut out = vec![];
        for (hlc, site) in cols {
            if self.header(hlc, &site)?.is_none() {
                out.push((hlc, site));
            }
        }
        out.extend_from_slice(self.links(term)?);
        Ok(out)
    }

    /// What is left of a word when the mark it got at `at`, in `batch`, is taken back. `None`: it was changed since, or marked
    /// again, so the mark is no longer to be undone.
    pub fn without(&mut self, term: &str, at: i64, batch: (&str, i64, i64)) -> Result<Option<Left>> {
        let within = |h: i64, s: &str| s == batch.0 && (batch.1..=batch.2).contains(&h);
        let own: Vec<(i64, String)> = self.own_writes(term)?.into_iter().filter(|(h, s)| !within(*h, s)).collect();
        if own.iter().any(|(h, _)| *h > at) {
            return Ok(None);
        }
        let mut entries = self.entries(term)?;
        if entries.iter().any(|e| e.hlc > at && e.site == batch.0) {
            return Ok(None);
        }
        entries.retain(|e| !within(e.hlc, &e.site));
        Ok(Some(match (meaning(&entries), own.is_empty()) {
            (0, true) => Left::Nothing,
            (0, false) => Left::New,
            _ => Left::Status,
        }))
    }

    /// Bring the row of a term in line. Its clocks stay as they are. Returns whether the row changed.
    pub fn settle(&mut self, term: &str) -> Result<bool> {
        let (mut status, mut deleted, mut created) = (None, None, None);
        {
            let mut stmt = self
                .conn
                .prepare_cached("SELECT col, CAST(value AS INTEGER), hlc, site_id FROM _changes WHERE tbl = 'terms' AND row_id = ?1 AND col IN ('status', 'deleted', 'created_at')")?;
            let mut rows = stmt.query([term])?;
            while let Some(r) = rows.next()? {
                let clock: (i64, i64, String) = (r.get::<_, Option<i64>>(1)?.unwrap_or(0), r.get(2)?, r.get(3)?);
                match r.get_ref(0)?.as_str() {
                    Ok("status") => status = Some(clock),
                    Ok("deleted") => deleted = Some(clock),
                    _ => created = Some((clock.1, clock.2)),
                }
            }
        }
        let (Some((status, sh, ss)), Some((deleted, dh, ds))) = (status, deleted) else { return Ok(false) };
        // Status 0 written because a row needs one (a translation saved, a parent, a word from a pack) is nobody's choice, so it
        // doesn't take away a status given elsewhere.
        let given = !(status == 0 && created.is_some_and(|(h, s)| h == sh && s == ss)) && self.header(sh, &ss)?.is_none();
        let undo = if deleted == 1 { self.header(dh, &ds)?.filter(|h| h.undo) } else { None };
        if given && undo.is_none() {
            return Ok(false); // the clocks decide, as for any other row
        }
        let meant = meaning(&self.entries(term)?);
        let lives = match undo {
            None => deleted == 0,
            Some(u) => meant != 0 || self.own_writes(term)?.iter().any(|(h, s)| u.unseen(dh, &ds, *h, s)),
        };
        let (status, deleted) = if lives { (if given { status } else { meant }, 0) } else { (status, deleted) };
        let n = self
            .conn
            .prepare_cached("UPDATE terms SET status = ?2, deleted = ?3 WHERE id = ?1 AND (status <> ?2 OR deleted <> ?3)")?
            .execute(params![term, status, deleted])?;
        Ok(n > 0)
    }
}
