//! What Home knows about a language (SPEC §3.2): its works and where the learner is in them, what they did today and in the
//! last seven days, and how fast they are. The plan itself is made from this in the UI (`plan.ts`). Reads only, and never
//! looks inside a text: word counts are stored with the parts.

use crate::Result;
use crate::sched::Clock;
use alst_core::Store;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// Days in the chart, today included.
const DAYS: i64 = 7;
/// Reading speed needs this many finished parts, and review time this many answers, before the learner's own replace a default.
const MIN_READS: usize = 3;
const MIN_REVIEWS: usize = 20;
/// An answer that took longer was left open; Anki counts the same way.
const MAX_REVIEW_MS: f64 = 60_000.0;
const MAX_PRACTICE_MS: f64 = 300_000.0;
/// A text open for longer than this speed needs was left open.
const SLOWEST_WPM: f64 = 15.0;
const FASTEST_WPM: f64 = 400.0;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeWork {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub created_at: i64,
    pub words: i64,
    pub part_count: usize,
    /// The part to go on in: where the learner is, else the first one.
    pub part_id: String,
    pub part_title: Option<String>,
    pub part_index: usize,
    /// UTF-16 offset in that part.
    pub offset: i64,
    /// Words of the work before that place.
    pub words_before: i64,
    /// The part has a sound or video file.
    pub media: bool,
    /// Its text is timed to the file, so lines of it can be shadowed.
    pub timed: bool,
    /// Where playing starts in the file, and how much of the part is left from there, when that is known.
    pub media_ms: Option<i64>,
    pub media_left_ms: Option<i64>,
    pub finished: bool,
    /// When the learner was last in it; `None` if never.
    pub read_at: Option<i64>,
}

/// How long something takes, and whether that comes from the learner's own history or is a default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Pace {
    pub value: f64,
    pub own: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    /// The learning day, which starts when the SRS's day does (SPEC §11.3).
    pub day: i64,
    pub works: Vec<HomeWork>,
    /// Seconds spent on each of the last seven days, today last.
    pub week: Vec<f64>,
    pub words_per_minute: Pace,
    pub seconds_per_card: Pace,
    /// Today: answers in Review, lines shadowed, seconds listened per work.
    pub reviews: i64,
    pub shadowed: i64,
    pub listened: HashMap<String, f64>,
    /// Cards Review would ask right now. Counted here too, so that it goes with `reviews`.
    pub due: usize,
    /// Words that need a meaning before Review can ask them.
    pub held: usize,
}

pub fn overview(store: &Store, language: &str, now: i64, tz_offset_min: i64) -> Result<Overview> {
    let conn = store.read_conn();
    let clock = Clock { tz_offset_min, day_starts_hour: day_starts_hour(conn, language)? };
    let held = crate::concept::held_words(conn)?;
    let mut out = Overview {
        day: clock.day_index(now),
        works: works(store, language)?,
        words_per_minute: reading_pace(conn, language)?,
        seconds_per_card: review_pace(conn, language)?,
        due: crate::sched::due_without(conn, language, now, tz_offset_min, &held)?,
        held: held.iter().filter(|w| w.language.as_deref().is_none_or(|l| l == language)).count(),
        ..Default::default()
    };
    activity(conn, language, &clock, &mut out)?;
    Ok(out)
}

fn day_starts_hour(conn: &Connection, language: &str) -> Result<i64> {
    let hour: Option<i64> = conn.query_row(
        "SELECT min(COALESCE(c.day_starts_hour, 4)) FROM decks d LEFT JOIN deck_configs c ON c.id = d.config_id AND c.deleted = 0
         WHERE d.deleted = 0 AND (d.language IS NULL OR d.language = ?1)",
        [language],
        |r| r.get(0),
    )?;
    Ok(hour.unwrap_or(4).clamp(0, 23))
}

struct Outline {
    id: String,
    title: Option<String>,
    words: i64,
    media: bool,
    timed: bool,
}

/// The works of a language, newest first, with the learner's place in each. The Library shows them too (SPEC §3.3).
pub fn works(store: &Store, language: &str) -> Result<Vec<HomeWork>> {
    let conn = store.read_conn();
    let mut parts: HashMap<String, Vec<Outline>> = HashMap::new();
    let mut stmt = conn.prepare(
        "SELECT p.work_id, p.id, p.title, p.word_count, p.media_hash IS NOT NULL, p.timing IS NOT NULL
         FROM works w JOIN parts p ON p.work_id = w.id AND p.deleted = 0
         WHERE w.deleted = 0 AND w.archived = 0 AND w.language = ?1 ORDER BY p.work_id, p.idx",
    )?;
    let mut rows = stmt.query([language])?;
    while let Some(r) = rows.next()? {
        let media = r.get(4)?;
        let part = Outline { id: r.get(1)?, title: r.get(2)?, words: r.get(3)?, media, timed: media && r.get(5)? };
        parts.entry(r.get(0)?).or_default().push(part);
    }

    let mut length = conn.prepare("SELECT length(text) FROM parts WHERE id = ?1")?;
    let mut times = conn.prepare("SELECT json_extract(timing, '$.cues[0].start'), json_extract(timing, '$.cues[#-1].end') FROM parts WHERE id = ?1")?;
    let mut stmt = conn.prepare(
        "SELECT w.id, w.title, w.kind, w.created_at, r.part_id, r.pos, r.media_ms, COALESCE(r.finished, 0), r.read_at
         FROM works w LEFT JOIN reading_positions r ON r.id = w.id AND r.deleted = 0
         WHERE w.deleted = 0 AND w.archived = 0 AND w.language = ?1 ORDER BY w.created_at DESC, w.id DESC",
    )?;
    let mut rows = stmt.query([language])?;
    let mut out = vec![];
    while let Some(r) = rows.next()? {
        let id: String = r.get(0)?;
        // A work whose parts have not arrived yet (sync) can't be opened.
        let Some(list) = parts.get(&id) else { continue };
        let (mut at, mut offset, mut media_ms): (Option<String>, i64, Option<i64>) = (r.get(4)?, r.get::<_, Option<i64>>(5)?.unwrap_or(0), r.get(6)?);
        if at.as_ref().is_some_and(|p| !list.iter().any(|x| x.id == *p)) {
            // A transcript replaced the part (SPEC §4.6).
            let place = store.reading_position(&id)?;
            (at, offset, media_ms) = place.map_or((None, 0, None), |p| (Some(p.part_id), p.offset, p.media_ms));
        }
        let index = at.and_then(|p| list.iter().position(|x| x.id == p)).unwrap_or(0);
        let part = &list[index];
        let here = if offset > 0 && part.words > 0 {
            let chars: i64 = length.query_row([&part.id], |r| r.get(0))?;
            (part.words as f64 * (offset as f64 / chars.max(1) as f64).min(1.0)).round() as i64
        } else {
            0
        };
        let mut left = None;
        if part.timed {
            let (start, end): (Option<i64>, Option<i64>) = times.query_row([&part.id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            media_ms = media_ms.or(start);
            left = end.map(|end| (end - media_ms.unwrap_or(0)).max(0));
        }
        out.push(HomeWork {
            id,
            title: r.get(1)?,
            kind: r.get(2)?,
            created_at: r.get(3)?,
            words: list.iter().map(|p| p.words).sum(),
            part_count: list.len(),
            part_id: part.id.clone(),
            part_title: part.title.clone(),
            part_index: index,
            offset,
            words_before: list[..index].iter().map(|p| p.words).sum::<i64>() + here,
            media: part.media,
            timed: part.timed,
            media_ms: media_ms.filter(|_| part.media),
            media_left_ms: left,
            finished: r.get(7)?,
            read_at: r.get(8)?,
        });
    }
    Ok(out)
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// Words a minute over the last parts read to the end. Parts with sound are left out: there the recording sets the speed.
fn reading_pace(conn: &Connection, language: &str) -> Result<Pace> {
    let mut stmt = conn.prepare(
        "SELECT json_extract(e.payload, '$.words_read'), json_extract(e.payload, '$.duration_ms') FROM events e
         WHERE e.type = 'part.read' AND e.language = ?1 AND NOT EXISTS (SELECT 1 FROM parts p WHERE p.id = e.subject_id AND p.media_hash IS NOT NULL)
         ORDER BY e.hlc DESC LIMIT 30",
    )?;
    let rows = stmt.query_map([language], |r| Ok((r.get::<_, Option<f64>>(0)?.unwrap_or(0.0), r.get::<_, Option<f64>>(1)?.unwrap_or(0.0))))?;
    let mut speeds = vec![];
    for row in rows {
        let (words, ms) = row?;
        let wpm = words / (ms / 60_000.0);
        // A few words, a text only paged through, or one left open say nothing about reading.
        if words >= 50.0 && (SLOWEST_WPM..=FASTEST_WPM).contains(&wpm) {
            speeds.push(wpm);
        }
    }
    Ok(if speeds.len() >= MIN_READS { Pace { value: median(speeds), own: true } } else { Pace { value: 80.0, own: false } })
}

fn review_pace(conn: &Connection, language: &str) -> Result<Pace> {
    let mut stmt = conn.prepare(
        "SELECT json_extract(payload, '$.duration_ms') FROM events WHERE type = 'review' AND (language IS NULL OR language = ?1) ORDER BY hlc DESC LIMIT 200",
    )?;
    let times: Vec<f64> = stmt.query_map([language], |r| r.get::<_, Option<f64>>(0))?.collect::<std::result::Result<Vec<_>, _>>()?.into_iter().flatten().filter(|ms| *ms > 0.0).collect();
    if times.len() < MIN_REVIEWS {
        return Ok(Pace { value: 12.0, own: false });
    }
    // The mean, not the median: a session takes the sum of its answers.
    let mean = times.iter().map(|ms| ms.min(MAX_REVIEW_MS)).sum::<f64>() / times.len() as f64;
    Ok(Pace { value: mean / 1000.0, own: true })
}

/// Time spent per day and what was done today, from the event log.
fn activity(conn: &Connection, language: &str, clock: &Clock, out: &mut Overview) -> Result<()> {
    let first = clock.day_start(out.day - DAYS + 1);
    let slot = |at: i64| (clock.day_index(at) - out.day + DAYS - 1).clamp(0, DAYS - 1) as usize;
    let mut week = vec![0.0; DAYS as usize];
    let undone: HashSet<String> = conn
        .prepare("SELECT json_extract(payload, '$.review_id') FROM events WHERE type = 'review.undo' AND hlc >= ?1 << 16")?
        .query_map([first], |r| r.get::<_, Option<String>>(0))?
        .filter_map(std::result::Result::transpose)
        .collect::<std::result::Result<_, _>>()?;

    // Reading along with a recording is both read and listened to: such a part counts once a day, with the longer time.
    let mut read: HashMap<(usize, String), (f64, f64)> = HashMap::new();
    let mut stmt = conn.prepare(
        "SELECT id, type, hlc >> 16, COALESCE(subject_id, ''), payload FROM events INDEXED BY events_type
         WHERE type IN ('part.read', 'media.listen', 'review') AND hlc >= ?1 << 16 AND (language = ?2 OR (language IS NULL AND type = 'review'))",
    )?;
    let mut rows = stmt.query(params![first, language])?;
    while let Some(r) = rows.next()? {
        let payload: serde_json::Value = serde_json::from_str(r.get_ref(4)?.as_str().unwrap_or("")).unwrap_or_default();
        let num = |key: &str| payload[key].as_f64().unwrap_or(0.0).max(0.0);
        let mut at: i64 = r.get(2)?;
        match r.get_ref(1)?.as_str().unwrap_or("") {
            "review" => {
                at = payload["at"].as_i64().unwrap_or(at); // imported history
                if at < first || undone.contains(&r.get::<_, String>(0)?) {
                    continue;
                }
                week[slot(at)] += num("duration_ms").min(MAX_REVIEW_MS) / 1000.0;
                out.reviews += i64::from(slot(at) as i64 == DAYS - 1);
            }
            "part.read" => {
                let longest = num("words_read") / SLOWEST_WPM * 60.0;
                read.entry((slot(at), r.get(3)?)).or_default().0 += (num("duration_ms") / 1000.0).min(longest);
            }
            _ => read.entry((slot(at), r.get(3)?)).or_default().1 += num("seconds"),
        }
    }
    let mut work_of = conn.prepare("SELECT work_id FROM parts WHERE id = ?1")?;
    for ((day, part), (reading, listening)) in read {
        week[day] += reading.max(listening);
        if day as i64 == DAYS - 1
            && listening > 0.0
            && let Some(work) = work_of.query_row([&part], |r| r.get::<_, String>(0)).optional()?
        {
            *out.listened.entry(work).or_default() += listening;
        }
    }

    // Tools report the time an exercise took as `ms` (SPEC §4.3).
    let mut stmt = conn.prepare(
        "SELECT type, hlc >> 16, json_extract(payload, '$.ms') FROM events
         WHERE rowid IN (SELECT rowid FROM events INDEXED BY events_type WHERE instr(type, '/') > 0 AND hlc >= ?1 << 16) AND language = ?2",
    )?;
    let mut rows = stmt.query(params![first, language])?;
    while let Some(r) = rows.next()? {
        let day = slot(r.get(1)?);
        week[day] += r.get::<_, Option<f64>>(2).ok().flatten().unwrap_or(0.0).clamp(0.0, MAX_PRACTICE_MS) / 1000.0;
        out.shadowed += i64::from(day as i64 == DAYS - 1 && r.get_ref(0)?.as_str().is_ok_and(|t| t.ends_with("/shadow")));
    }
    out.week = week;
    Ok(())
}
