//! The sync session state machine (SPEC §9.4). One connection syncs both directions, one direction at a
//! time (the initiator sends first, then the responder), so neither side can block on a full pipe.

use crate::failure::{Failure, Refusal};
use crate::proto::{Msg, PROTOCOL, Transport, refuse, unexpected};
use crate::{Error, Result};
use alst_core::Store;
use alst_core::sync::{Cursor, Vector, skew_ms};
use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Initiator,
    Responder,
}

#[derive(Debug, Clone)]
pub struct SessionConfig {
    /// This device's name, shown to the peer.
    pub name: String,
    /// Rows per batch (about; a batch finishes its last `(site, hlc)` group).
    pub batch_rows: usize,
    /// Largest accepted difference between the two clocks.
    pub max_skew_ms: i64,
}

impl SessionConfig {
    pub fn new(name: impl Into<String>) -> Self {
        SessionConfig { name: name.into(), batch_rows: 500, max_skew_ms: 3_600_000 }
    }
}

#[derive(Debug, Clone)]
pub struct PeerInfo {
    pub site_id: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct Outcome {
    pub peer: PeerInfo,
    /// Tables that changed here; the UI refreshes what it shows (`sync://applied`).
    pub applied: BTreeSet<String>,
    pub sent_rows: usize,
    pub received_rows: usize,
    pub peer_vector: Vector,
    /// Wall time of the whole session including assets (set by the service).
    pub elapsed_ms: u64,
}

fn lock(store: &Mutex<Store>) -> Result<std::sync::MutexGuard<'_, Store>> {
    store.lock().map_err(|_| Error::Protocol("store lock poisoned".into()))
}

/// Run the data part of a session (hello, changes, events). Assets are exchanged afterwards by the caller.
pub fn run(store: &Mutex<Store>, t: &mut dyn Transport, role: Role, cfg: &SessionConfig) -> Result<Outcome> {
    let (peer, peer_vector) = hello(store, t, role, cfg)?;
    let mut out = Outcome { peer, applied: BTreeSet::new(), sent_rows: 0, received_rows: 0, peer_vector: peer_vector.clone(), elapsed_ms: 0 };
    let result = match role {
        Role::Initiator => send_phase(store, t, cfg, peer_vector, &mut out).and_then(|()| recv_phase(store, t, &mut out)),
        Role::Responder => recv_phase(store, t, &mut out).and_then(|()| send_phase(store, t, cfg, peer_vector, &mut out)),
    };
    if let Err(e @ Error::Store(_)) = &result {
        // The other device waits for an answer: say that the trouble is here.
        refuse(t, if Failure::from(e) == Failure::DiskFull { Refusal::DiskFull } else { Refusal::Failed }, &cfg.name);
    }
    result.map(|()| out)
}

fn my_hello(store: &Mutex<Store>, cfg: &SessionConfig) -> Result<Msg> {
    let s = lock(store)?;
    Ok(Msg::Hello {
        protocol: PROTOCOL,
        site_id: s.site_id().to_string(),
        name: cfg.name.clone(),
        schema_version: s.schema_version(),
        hlc_now: s.hlc_now(),
        vector: s.vector()?,
    })
}

/// Exchange hellos and validate the peer's. Returns who it is and its vector.
fn hello(store: &Mutex<Store>, t: &mut dyn Transport, role: Role, cfg: &SessionConfig) -> Result<(PeerInfo, Vector)> {
    let mine = my_hello(store, cfg)?;
    let theirs = match role {
        Role::Initiator => {
            t.send(&mine)?;
            t.recv().map_err(|e| if matches!(e, Error::Closed) { Error::Failed(Failure::HungUp) } else { e })?
        }
        Role::Responder => t.recv()?,
    };
    let Msg::Hello { protocol, site_id, name, schema_version, hlc_now, vector } = theirs else {
        return unexpected(&theirs, "hello");
    };
    let (ours, now_apart) = {
        let s = lock(store)?;
        ((PROTOCOL, s.schema_version()), skew_ms(hlc_now).abs())
    };
    let verdict = match (protocol, schema_version).cmp(&ours) {
        Ordering::Greater => Some((Failure::UpdateThis, Refusal::IAmOlder)),
        Ordering::Less => Some((Failure::UpdateOther, Refusal::YouAreOlder)),
        Ordering::Equal if site_id == lock(store)?.site_id() => Some((Failure::SameDevice, Refusal::SameDevice)),
        Ordering::Equal if now_apart > cfg.max_skew_ms => Some((Failure::ClockOff, Refusal::ClockOff)),
        Ordering::Equal => None,
    };
    if let Some((failure, refusal)) = verdict {
        refuse(t, refusal, &cfg.name);
        return Err(Error::Failed(failure));
    }
    if role == Role::Responder {
        t.send(&mine)?;
    }
    Ok((PeerInfo { site_id, name }, vector))
}

fn send_phase(store: &Mutex<Store>, t: &mut dyn Transport, cfg: &SessionConfig, peer_vector: Vector, out: &mut Outcome) -> Result<()> {
    let mut cursor = Cursor::new(peer_vector);
    loop {
        let batch = lock(store)?.next_batch(&mut cursor, cfg.batch_rows)?;
        if batch.is_empty() {
            break;
        }
        out.sent_rows += batch.changes.len() + batch.events.len();
        t.send(&Msg::Delta(batch))?;
        match t.recv()? {
            Msg::Ack => {}
            other => return unexpected(&other, "ack"),
        }
    }
    t.send(&Msg::Done)
}

fn recv_phase(store: &Mutex<Store>, t: &mut dyn Transport, out: &mut Outcome) -> Result<()> {
    loop {
        match t.recv()? {
            Msg::Delta(batch) => {
                out.received_rows += batch.changes.len() + batch.events.len();
                let touched = lock(store)?.apply(&batch)?;
                out.applied.extend(touched);
                t.send(&Msg::Ack)?;
            }
            Msg::Done => return Ok(()),
            other => return unexpected(&other, "delta or done"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::mem;
    use alst_core::TermPatch;

    fn store() -> Mutex<Store> {
        Mutex::new(Store::open_in_memory().unwrap())
    }

    /// Run both ends; `cut` makes the caller's connection fail after that many messages.
    fn both(a: &Mutex<Store>, b: &Mutex<Store>, cut: Option<usize>, skew: i64) -> (Result<Outcome>, Result<Outcome>) {
        let (mut ta, mut tb) = mem::pair(cut, None);
        let cfg = SessionConfig { max_skew_ms: skew, ..SessionConfig::new("Dev") };
        std::thread::scope(|sc| {
            let other = sc.spawn(|| run(b, &mut tb, Role::Responder, &cfg));
            let r = run(a, &mut ta, Role::Initiator, &cfg);
            drop(ta);
            (r, other.join().unwrap())
        })
    }

    fn why(r: Result<Outcome>) -> Failure {
        Failure::from(&r.unwrap_err())
    }

    fn word(s: &Mutex<Store>, w: &str) {
        s.lock().unwrap().save_term("es", w, w, 1, &TermPatch { status: Some(1), ..Default::default() }).unwrap();
    }

    #[test]
    fn a_connection_that_breaks_is_an_interruption_and_a_retry_completes_it() {
        let (a, b) = (store(), store());
        word(&a, "gato");
        assert_eq!(why(both(&a, &b, Some(1), 3_600_000).0), Failure::Interrupted);
        both(&a, &b, None, 3_600_000).0.unwrap();
        assert!(b.lock().unwrap().find_term("es", "gato").unwrap().is_some());
    }

    #[test]
    fn a_clock_that_is_off_is_named_on_both_sides() {
        let (a, b) = both(&store(), &store(), None, -1);
        assert_eq!((why(a), why(b)), (Failure::ClockOff, Failure::ClockOff));
    }

    #[test]
    fn a_full_disk_is_told_to_the_other_device_too() {
        for full_side in [0, 1] {
            let s = [store(), store()];
            for i in 0..400 {
                word(&s[1 - full_side], &format!("{i}{}", "x".repeat(200)));
            }
            {
                let f = s[full_side].lock().unwrap();
                let pages: i64 = f.local_conn().query_row("PRAGMA page_count", [], |r| r.get(0)).unwrap();
                f.local_conn().query_row(&format!("PRAGMA max_page_count = {}", pages + 2), [], |_| Ok(())).unwrap();
            }
            let (a, b) = both(&s[0], &s[1], None, 3_600_000);
            let seen = [why(a), why(b)];
            assert_eq!((seen[full_side], seen[1 - full_side]), (Failure::DiskFull, Failure::OtherDiskFull));
        }
    }

    /// The other end is version 0.2.0, which sends a sentence and no code, or just hangs up.
    #[test]
    fn a_released_version_is_understood() {
        let a = store();
        for (answer, expected) in [
            (Some("This device needs to be updated to sync with Dev."), Failure::UpdateOther),
            (Some("Dev needs to be updated to sync with this device."), Failure::UpdateThis),
            (None, Failure::HungUp),
        ] {
            let (mut ta, mut tb) = mem::pair(None, None);
            let r = std::thread::scope(|sc| {
                sc.spawn(move || {
                    tb.recv().unwrap();
                    if let Some(reason) = answer {
                        let old = format!(r#"{{"t":"refuse","reason":"{reason}"}}"#);
                        tb.send(&serde_json::from_str(&old).unwrap()).unwrap();
                    }
                });
                run(&a, &mut ta, Role::Initiator, &SessionConfig::new("Dev"))
            });
            assert_eq!(why(r), expected);
        }
    }
}
