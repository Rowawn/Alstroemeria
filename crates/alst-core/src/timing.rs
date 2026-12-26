//! Correcting the times of a transcript (SPEC §8.6): one line starts now, and every later line of the file moves with it.

use crate::store::{Store, record_part};
use crate::{Error, Result, hlc};
use rusqlite::params;
use serde::{Deserialize, Serialize};

/// `parts.timing` (SPEC §8.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Timing {
    v: i64,
    cues: Vec<Cue>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Cue {
    start: i64,
    end: i64,
    a: i64,
    b: i64,
}

/// What [`Store::start_cue_at`] did.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TimingChange {
    /// How far the lines moved; 0 when the line started then already, and nothing was written.
    pub by_ms: i64,
    /// Lines that moved, in this part and later ones.
    pub moved: usize,
    /// Earlier lines that would have started later than this one: they have no time of their own any more.
    pub squeezed: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TimedPart {
    id: String,
    title: Option<String>,
    timing: String,
}

/// The parts of one file in one work, before and after a change made here since the app started.
pub(crate) struct TimingUndo {
    work_id: String,
    media_hash: String,
    before: Vec<TimedPart>,
    after: Vec<TimedPart>,
}

const UNDO_STEPS: usize = 20;

/// The title an import gives a part: its time range (`alst-text::cues::into_parts`).
pub fn range_title(start: i64, end: i64) -> String {
    let clock = |ms: i64| {
        let s = ms.max(0) / 1000;
        if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
    };
    format!("{} – {}", clock(start), clock(end))
}

fn title_of(t: &Timing) -> Option<String> {
    Some(range_title(t.cues.first()?.start, t.cues.last()?.end))
}

/// `line` (counted over all parts) starts at `now`, later ones move with it, and earlier ones end by then.
fn shift(parts: &mut [Timing], line: usize, now: i64) -> Option<TimingChange> {
    let by = now - parts.iter().flat_map(|p| &p.cues).nth(line)?.start;
    let mut change = TimingChange { by_ms: by, moved: 0, squeezed: 0 };
    if by == 0 {
        return Some(change);
    }
    for (i, cue) in parts.iter_mut().flat_map(|p| &mut p.cues).enumerate() {
        if i >= line {
            cue.start = (cue.start + by).max(now);
            cue.end = (cue.end + by).max(cue.start);
            change.moved += 1;
        } else {
            change.squeezed += usize::from(cue.start >= now && cue.end > cue.start);
            cue.start = cue.start.min(now);
            cue.end = cue.end.min(now);
        }
    }
    Some(change)
}

impl Store {
    /// The work and file of a live part.
    fn file_of(&self, part_id: &str) -> Result<Option<(String, String)>> {
        let part = self.get_part(part_id)?;
        Ok(part.media_hash.map(|h| (part.work_id, h)))
    }

    /// The parts of a file in a work that have times, in order.
    fn timed_parts(&self, work_id: &str, media_hash: &str) -> Result<Vec<TimedPart>> {
        let mut stmt = self.conn.prepare("SELECT id, title, timing FROM parts WHERE work_id = ?1 AND media_hash = ?2 AND deleted = 0 AND timing IS NOT NULL ORDER BY idx, id")?;
        let rows = stmt.query_map(params![work_id, media_hash], |r| Ok(TimedPart { id: r.get(0)?, title: r.get(1)?, timing: r.get(2)? }))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// Line `cue` of a part starts at `now` ms of its file: it and every later line of that file in this work move by the same
    /// amount (SPEC §8.6). `seen_start` is where the reader showed the line, so that a change synced meanwhile isn't built upon.
    pub fn start_cue_at(&mut self, part_id: &str, cue: usize, seen_start: i64, now: i64) -> Result<TimingChange> {
        let no_times = || Error::Invalid("this text has no times to change".into());
        let (work_id, media_hash) = self.file_of(part_id)?.ok_or_else(no_times)?;
        let before = self.timed_parts(&work_id, &media_hash)?;
        let mut timings = before.iter().map(|p| serde_json::from_str::<Timing>(&p.timing).ok().filter(|t| t.v == 1)).collect::<Option<Vec<_>>>().ok_or_else(no_times)?;
        let at = before.iter().position(|p| p.id == part_id).ok_or_else(no_times)?;
        if timings[at].cues.get(cue).is_none_or(|c| c.start != seen_start) {
            return Err(Error::Invalid("The times of this text have changed meanwhile. Try again.".into()));
        }
        let titles: Vec<_> = timings.iter().map(title_of).collect();
        let line = timings[..at].iter().map(|t| t.cues.len()).sum::<usize>() + cue;
        let change = shift(&mut timings, line, now.max(0)).ok_or_else(no_times)?;
        if change.by_ms == 0 {
            return Ok(change);
        }
        let after: Vec<TimedPart> = before
            .iter()
            .zip(titles)
            .zip(&timings)
            .map(|((p, old), t)| TimedPart {
                id: p.id.clone(),
                title: if p.title.is_some() && p.title == old { title_of(t) } else { p.title.clone() },
                timing: serde_json::to_string(t).expect("timing serialises"),
            })
            .collect();
        self.write_timing(&after)?;
        self.timing_undo.push(TimingUndo { work_id, media_hash, before, after });
        if self.timing_undo.len() > UNDO_STEPS {
            self.timing_undo.remove(0);
        }
        Ok(change)
    }

    /// The last change made here to the times of this part's file, if the times are still as it left them.
    fn last_timing_change(&self, part_id: &str) -> Result<Option<usize>> {
        let Some((work_id, media_hash)) = self.file_of(part_id)? else { return Ok(None) };
        let Some(i) = self.timing_undo.iter().rposition(|u| u.work_id == work_id && u.media_hash == media_hash) else { return Ok(None) };
        Ok((self.timed_parts(&work_id, &media_hash)? == self.timing_undo[i].after).then_some(i))
    }

    pub fn can_undo_timing(&self, part_id: &str) -> Result<bool> {
        Ok(self.last_timing_change(part_id)?.is_some())
    }

    /// Take back the last change made here to the times of this part's file. Refused when they have changed since in another way
    /// (another device, a new transcript): then the change to undo is no longer what the learner sees.
    pub fn undo_timing(&mut self, part_id: &str) -> Result<()> {
        let i = self.last_timing_change(part_id)?.ok_or_else(|| Error::Invalid("The times of this text have changed since, so this can't be undone.".into()))?;
        self.write_timing(&self.timing_undo[i].before.clone())?;
        self.timing_undo.remove(i);
        Ok(())
    }

    /// Every part of the file is written, also those that stay the same, and with its text, all with one clock. So of two
    /// changes made apart the later one wins in all parts, and times never meet a text from another transcript.
    fn write_timing(&mut self, parts: &[TimedPart]) -> Result<()> {
        let stamp = self.clock.tick(hlc::wall_ms());
        let site = self.site_id().to_string();
        let tx = self.conn.transaction()?;
        for p in parts {
            record_part(&tx, &p.id, &p.title, &p.timing, stamp, &site)?;
        }
        tx.commit()?;
        Ok(())
    }
}
