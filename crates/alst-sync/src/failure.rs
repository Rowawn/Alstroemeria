//! Why a sync did not happen, what to tell the user, and when to try again (SPEC §9.8). All wording is here.

use crate::Error;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::ErrorKind;
use std::time::{Duration, Instant};

/// Why a sync with a device failed, as seen from this device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// Nobody answers: the device is asleep, away, on another network, or the app is closed there.
    Unreachable,
    /// This device has no network.
    NoNetwork,
    /// The system doesn't let the app use the local network.
    Blocked,
    /// Another device answered at its address.
    WrongDevice,
    /// The two are syncing already.
    Busy,
    /// The connection broke or fell silent.
    Interrupted,
    /// It hangs up before saying anything. Versions up to 0.2.0 do that when busy, and when they don't know this device.
    HungUp,
    /// It answered something that makes no sense.
    Garbled,
    /// The other device was removed from this one's list, or this one from the other's.
    NotPaired,
    UpdateThis,
    UpdateOther,
    ClockOff,
    /// Both have the same identity: the data folder was copied.
    SameDevice,
    DiskFull,
    OtherDiskFull,
    /// The data could not be read or written here.
    Storage,
    OtherFailed,
}

use Failure::*;

/// Why a device refuses a session, sent to the other one, which is "you".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    YouAreOlder,
    IAmOlder,
    ClockOff,
    SameDevice,
    NotPaired,
    Busy,
    DiskFull,
    /// Also any reason a newer version may add.
    #[serde(other)]
    Failed,
}

impl From<Refusal> for Failure {
    fn from(r: Refusal) -> Failure {
        match r {
            Refusal::YouAreOlder => UpdateThis,
            Refusal::IAmOlder => UpdateOther,
            Refusal::ClockOff => ClockOff,
            Refusal::SameDevice => SameDevice,
            Refusal::NotPaired => NotPaired,
            Refusal::Busy => Busy,
            Refusal::DiskFull => OtherDiskFull,
            Refusal::Failed => OtherFailed,
        }
    }
}

impl Refusal {
    /// Versions up to 0.2.0 send only a sentence, written from their own point of view.
    pub(crate) fn from_text(reason: &str) -> Refusal {
        match reason {
            r if r.starts_with("This device needs to be updated") => Refusal::IAmOlder,
            r if r.contains("needs to be updated to sync with this device") => Refusal::YouAreOlder,
            r if r.starts_with("The clock on") => Refusal::ClockOff,
            "That is this same device." => Refusal::SameDevice,
            _ => Refusal::Failed,
        }
    }
}

impl From<&Error> for Failure {
    fn from(e: &Error) -> Failure {
        let full = |e: &std::io::Error| matches!(e.kind(), ErrorKind::StorageFull | ErrorKind::QuotaExceeded);
        match e {
            Error::Failed(f) => *f,
            Error::Closed | Error::Io(_) => Interrupted,
            Error::Store(alst_core::Error::Io(e)) if full(e) => DiskFull,
            Error::Store(alst_core::Error::Db(e)) if e.sqlite_error_code() == Some(rusqlite::ErrorCode::DiskFull) => DiskFull,
            Error::Store(_) => Storage,
            Error::Protocol(_) | Error::Refused(_) => Garbled,
        }
    }
}

impl Failure {
    /// For logs, which must not hold device names or addresses.
    pub fn code(self) -> &'static str {
        match self {
            Unreachable => "unreachable",
            NoNetwork => "no network",
            Blocked => "local network blocked",
            WrongDevice => "wrong device",
            Busy => "busy",
            Interrupted => "interrupted",
            HungUp => "hung up",
            Garbled => "garbled",
            NotPaired => "not paired",
            UpdateThis => "this device is older",
            UpdateOther => "other device is older",
            ClockOff => "clock off",
            SameDevice => "same identity",
            DiskFull => "disk full",
            OtherDiskFull => "other disk full",
            Storage => "storage",
            OtherFailed => "other device failed",
        }
    }

    /// Trying again soon can help.
    pub fn transient(self) -> bool {
        matches!(self, Busy | Interrupted | HungUp | Garbled | Storage | OtherFailed)
    }

    /// Part of normal life with devices that sleep and move: said only to someone who asked for a sync.
    pub fn quiet(self) -> bool {
        matches!(self, Unreachable | NoNetwork | WrongDevice | Busy)
    }

    /// One sentence: what happened and what to do. `name` is the other device.
    pub fn message(self, name: &str) -> String {
        const OTHER: &str = "the other device";
        let n = if name.trim().is_empty() { OTHER } else { name.trim() };
        let s = match self {
            Unreachable => format!("{n} could not be reached: open Alstroemeria there, and check that both devices are on the same Wi-Fi."),
            NoNetwork => "This device has no network connection: connect it to the same Wi-Fi as your other devices.".into(),
            Blocked if cfg!(target_os = "macos") => {
                "macOS keeps Alstroemeria off your local network: allow it in System Settings, under Privacy & Security, Local Network.".into()
            }
            Blocked if cfg!(target_os = "android") => {
                "Android keeps Alstroemeria off your local network: allow “Nearby devices” or “Local network” in the app's settings.".into()
            }
            Blocked => "The system keeps Alstroemeria off your local network: allow the app in your firewall or privacy settings.".into(),
            WrongDevice => format!("Another device now has the address of {n}: open Alstroemeria on {n}, so that it can be found again."),
            Busy => format!("{n} is still busy with another sync: try again in a minute."),
            Interrupted => format!("The connection to {n} keeps breaking off: keep Alstroemeria open on both devices, near your Wi-Fi, and press “Sync now”."),
            HungUp => format!("{n} hangs up on this device: check that it still lists this one under Devices, and pair the two again if not."),
            Garbled => format!("This device and {n} did not understand each other: restart Alstroemeria on both, and press “Sync now”."),
            NotPaired => format!("{n} no longer has this device in its list: remove {n} here, then pair the two again."),
            UpdateThis => format!("This device has an older version of Alstroemeria than {n}: update this device to sync again."),
            UpdateOther => format!("{n} has an older version of Alstroemeria than this device: update {n} to sync again."),
            ClockOff => format!("The clocks of this device and {n} are more than an hour apart: set both to automatic time."),
            SameDevice => format!("{n} runs on a copy of this device's data, so the two can't sync: start with an empty app on one of them."),
            DiskFull => format!("This device has no space left for what {n} sends: free some space, and press “Sync now”."),
            OtherDiskFull => format!("{n} has no space left for what this device sends: free some space there, and press “Sync now”."),
            Storage => format!("This device could not store what {n} sent: restart Alstroemeria here, and press “Sync now”."),
            OtherFailed => format!("{n} could not store what this device sent: restart Alstroemeria there, and press “Sync now”."),
        };
        if n != OTHER {
            return s;
        }
        let mut c = s.chars();
        c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
    }
}

/// How long to wait before each new try. After the last one it is up to the user, or the usual occasions (SPEC §9.4).
pub const WAITS: [Duration; 3] = [Duration::from_secs(5), Duration::from_secs(20), Duration::from_secs(60)];

/// What to show about a device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub message: String,
    /// Another try is coming; nothing to do yet.
    pub retrying: bool,
    /// Shown with the device only, not as a sync error of the app.
    pub quiet: bool,
}

#[derive(Default)]
struct Course {
    /// The user asked, and is owed an answer.
    asked: bool,
    tries: usize,
    due: Option<Instant>,
    failure: Option<Failure>,
}

/// Keeps count of failed syncs per device. It has no clock and starts nothing: the app passes the time and asks what is due.
pub struct Tracker {
    own: String,
    devices: HashMap<String, Course>,
}

impl Tracker {
    /// `own` is this device's site id.
    pub fn new(own: impl Into<String>) -> Tracker {
        Tracker { own: own.into(), devices: HashMap::new() }
    }

    /// The user pressed "Sync now": they get an answer, and a full set of tries.
    pub fn asked(&mut self, site: &str) {
        self.devices.insert(site.into(), Course { asked: true, ..Default::default() });
    }

    /// A session ended. `incoming`: the other device started it, so trying again is up to that one.
    pub fn finished(&mut self, site: &str, incoming: bool, failed: Option<Failure>, now: Instant) {
        let Some(f) = failed else {
            self.devices.remove(site);
            return;
        };
        if incoming && (f.transient() || f.quiet()) {
            return;
        }
        let c = self.devices.entry(site.into()).or_default();
        c.due = None;
        if f.transient() && c.tries < WAITS.len() {
            // Two devices that call each other at the same moment refuse each other: one of them waits longer next time.
            let polite = if f == Busy && self.own.as_str() > site { WAITS[0] } else { Duration::ZERO };
            c.due = Some(now + WAITS[c.tries] + polite);
            c.tries += 1;
            if c.asked {
                c.failure = Some(f);
            }
            return;
        }
        if !f.quiet() || c.asked {
            c.failure = Some(f);
        } else if c.failure.is_some_and(Failure::quiet) {
            c.failure = None; // an old answer to the user; the device is simply away
        }
        c.asked = false;
        if !f.transient() {
            c.tries = 0;
        }
    }

    /// Devices to try again now. Each is returned once.
    pub fn due(&mut self, now: Instant) -> Vec<String> {
        let ready = self.devices.iter_mut().filter(|(_, c)| c.due.is_some_and(|d| d <= now));
        ready.map(|(site, c)| (c.due = None, site.clone()).1).collect()
    }

    /// The device was removed or paired again.
    pub fn forget(&mut self, site: &str) {
        self.devices.remove(site);
    }

    pub fn problem(&self, site: &str, name: &str) -> Option<Problem> {
        let c = self.devices.get(site)?;
        let f = c.failure?;
        // While it is still trying there is nothing for the user to do yet.
        let retrying = c.asked && f.transient();
        let message = if retrying { "The sync did not go through. Trying again…".into() } else { f.message(name) };
        Some(Problem { message, retrying, quiet: f.quiet() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Failure; 17] = [
        Unreachable, NoNetwork, Blocked, WrongDevice, Busy, Interrupted, HungUp, Garbled, NotPaired, UpdateThis, UpdateOther, ClockOff, SameDevice,
        DiskFull, OtherDiskFull, Storage, OtherFailed,
    ];

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    /// Fail whenever a retry is due, for a day of 5-second looks. Returns when each retry ran.
    fn run(t: &mut Tracker, f: Failure, from: Instant) -> Vec<u64> {
        let mut at = vec![];
        for s in (0..86_400).step_by(5) {
            for site in t.due(from + secs(s)) {
                at.push(s);
                t.finished(&site, false, Some(f), from + secs(s));
            }
        }
        at
    }

    #[test]
    fn every_failure_is_one_sentence_that_names_no_code() {
        for f in ALL {
            let m = f.message("Phone");
            assert!(m.ends_with('.') && m.matches(". ").count() == 0 && m.contains(": "), "{m}");
            assert!(!m.contains("os error") && !m.contains("the other device"), "{m}");
            assert!(f.message("").chars().next().unwrap().is_uppercase(), "{}", f.message(""));
            assert!(!f.code().contains("Phone"));
        }
        assert!(UpdateThis.message("Phone").contains("update this device"));
        assert!(UpdateOther.message("Phone").contains("update Phone"));
        assert_eq!(Interrupted.message("iPhone"), Interrupted.message(" iPhone "));
        assert!(Unreachable.message("iPhone").starts_with("iPhone could"), "a name keeps its case");
    }

    #[test]
    fn a_broken_connection_is_tried_three_more_times_and_then_explained() {
        let (mut t, now) = (Tracker::new("a"), Instant::now());
        t.finished("p", false, Some(Interrupted), now);
        assert_eq!(t.problem("p", "Phone"), None, "nobody asked: nothing to say yet");
        assert_eq!(run(&mut t, Interrupted, now), [5, 25, 85]);
        let p = t.problem("p", "Phone").unwrap();
        assert_eq!((p.message, p.retrying, p.quiet), (Interrupted.message("Phone"), false, false));
        // The usual occasions go on, but add no tries of their own until something changes.
        t.finished("p", false, Some(Interrupted), now + secs(600));
        assert!(run(&mut t, Interrupted, now + secs(600)).is_empty());
        // A later success, from either side, clears it.
        t.finished("p", true, None, now);
        assert_eq!(t.problem("p", "Phone"), None);
        t.finished("p", false, Some(Interrupted), now);
        assert_eq!(run(&mut t, Interrupted, now).len(), 3);
    }

    #[test]
    fn a_retry_that_works_leaves_no_trace() {
        let (mut t, now) = (Tracker::new("a"), Instant::now());
        t.asked("p");
        t.finished("p", false, Some(Interrupted), now);
        assert!(t.problem("p", "Phone").unwrap().retrying);
        assert_eq!(t.due(now + secs(4)), Vec::<String>::new());
        assert_eq!(t.due(now + secs(5)), ["p"]);
        assert_eq!(t.due(now + secs(5)), Vec::<String>::new(), "once");
        t.finished("p", false, None, now + secs(6));
        assert_eq!((t.problem("p", "Phone"), t.due(now + secs(900)).len()), (None, 0));
    }

    #[test]
    fn what_retrying_cannot_help_is_said_at_once() {
        for f in [Blocked, NotPaired, UpdateThis, UpdateOther, ClockOff, SameDevice, DiskFull, OtherDiskFull] {
            let (mut t, now) = (Tracker::new("a"), Instant::now());
            t.finished("p", false, Some(f), now);
            assert!(run(&mut t, f, now).is_empty(), "{f:?}");
            let p = t.problem("p", "Phone").unwrap();
            assert_eq!((p.message, p.retrying, p.quiet), (f.message("Phone"), false, false));
            // Later the device is away: what it said still holds.
            t.finished("p", false, Some(Unreachable), now);
            assert_eq!(t.problem("p", "Phone").unwrap().message, f.message("Phone"));
        }
    }

    #[test]
    fn a_device_that_is_away_is_mentioned_only_to_who_asks() {
        for f in [Unreachable, NoNetwork, WrongDevice] {
            let (mut t, now) = (Tracker::new("a"), Instant::now());
            t.finished("p", false, Some(f), now);
            assert_eq!(t.problem("p", "Phone"), None);
            t.asked("p");
            t.finished("p", false, Some(f), now);
            let p = t.problem("p", "Phone").unwrap();
            assert_eq!((p.message, p.retrying, p.quiet), (f.message("Phone"), false, true));
            assert!(run(&mut t, f, now).is_empty(), "no retries: it comes back by itself");
            t.finished("p", false, Some(f), now + secs(600));
            assert_eq!(t.problem("p", "Phone"), None, "the answer doesn't stay for ever");
        }
        // It fell asleep during a sync.
        let (mut t, now) = (Tracker::new("a"), Instant::now());
        t.finished("p", false, Some(Interrupted), now);
        assert_eq!(run(&mut t, Unreachable, now), [5]);
        assert_eq!(t.problem("p", "Phone"), None);
    }

    #[test]
    fn asking_again_tries_again_and_answers_again() {
        let (mut t, now) = (Tracker::new("a"), Instant::now());
        t.finished("p", false, Some(Interrupted), now);
        run(&mut t, Interrupted, now);
        t.asked("p");
        assert_eq!(t.problem("p", "Phone"), None);
        t.finished("p", false, Some(Interrupted), now);
        assert!(t.problem("p", "Phone").unwrap().retrying);
        assert_eq!(run(&mut t, Interrupted, now).len(), 3);
        assert!(!t.problem("p", "Phone").unwrap().retrying);
    }

    #[test]
    fn only_the_device_that_called_tries_again() {
        let (mut t, now) = (Tracker::new("a"), Instant::now());
        t.finished("p", true, Some(Interrupted), now);
        assert!(run(&mut t, Interrupted, now).is_empty() && t.problem("p", "Phone").is_none());
        t.finished("p", true, Some(UpdateOther), now);
        assert!(t.problem("p", "Phone").is_some(), "both sides say which one to update");
        t.forget("p");
        assert!(t.problem("p", "Phone").is_none());
    }

    #[test]
    fn two_devices_that_called_each_other_do_not_meet_again() {
        let now = Instant::now();
        let first = |own: &str, other: &str| {
            let mut t = Tracker::new(own);
            t.finished(other, false, Some(Busy), now);
            run(&mut t, Busy, now)[0]
        };
        assert_eq!((first("a", "b"), first("b", "a")), (5, 10));
    }

    #[test]
    fn errors_get_the_right_reason() {
        let io = |k: ErrorKind| Error::from(std::io::Error::from(k));
        assert_eq!(Failure::from(&io(ErrorKind::ConnectionReset)), Interrupted);
        assert_eq!(Failure::from(&io(ErrorKind::TimedOut)), Interrupted);
        let full = alst_core::Error::Io(ErrorKind::StorageFull.into());
        assert_eq!(Failure::from(&Error::Store(full)), DiskFull);
        let sqlite = rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_FULL), None);
        assert_eq!(Failure::from(&Error::Store(sqlite.into())), DiskFull);
        assert_eq!(Failure::from(&Error::Store(alst_core::Error::Invalid("x".into()))), Storage);
    }

    #[test]
    fn refusals_of_released_versions_are_read_from_their_point_of_view() {
        let f = |s| Failure::from(Refusal::from_text(s));
        assert_eq!(f("This device needs to be updated to sync with Mac."), UpdateOther);
        assert_eq!(f("Mac needs to be updated to sync with this device."), UpdateThis);
        assert_eq!(f("The clock on Mac is off. Set both devices to automatic time."), ClockOff);
        assert_eq!(serde_json::from_str::<Refusal>("\"from_the_future\"").unwrap(), Refusal::Failed);
    }
}
