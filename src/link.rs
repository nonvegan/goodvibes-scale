//! What happens to a frame once it arrives, shared by the Bluetooth thread and the tests.

use crate::db::{Db, Saved};
use crate::notify::Notice;
use crate::protocol::{Event, Session};
use eframe::egui;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    Searching,
    Connecting,
    Connected,
    NoBluetooth,
    Unsupported,
    Demo,
}

#[derive(Debug, Clone)]
pub struct Status {
    pub phase: Phase,
    pub live_kg: Option<f64>,
    /// Last thing worth telling the user, with when it happened.
    pub news: Option<(String, i64)>,
    /// Goes up whenever the database changed behind the window's back.
    pub version: u64,
}

/// Status shared with the window, and a way to make it redraw.
#[derive(Clone)]
pub struct Shared {
    status: Arc<Mutex<Status>>,
    ctx: egui::Context,
}

impl Shared {
    pub fn new(ctx: egui::Context, phase: Phase) -> Self {
        let status = Status { phase, live_kg: None, news: None, version: 0 };
        Self { status: Arc::new(Mutex::new(status)), ctx }
    }

    pub fn get(&self) -> Status {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn update(&self, f: impl FnOnce(&mut Status)) {
        f(&mut self.status.lock().unwrap_or_else(|e| e.into_inner()));
        self.ctx.request_repaint();
    }
}

/// One connection's worth of frames.
pub struct Recorder<'a> {
    session: Session,
    db: &'a Db,
    shared: &'a Shared,
    log: &'a Log,
    last: Vec<u8>,
    pub proto: Option<u8>,
    pub got_final: bool,
    /// For the caller to show and empty.
    pub notices: Vec<Notice>,
    collected: usize,
}

impl<'a> Recorder<'a> {
    pub fn new(db: &'a Db, shared: &'a Shared, log: &'a Log) -> Self {
        Self {
            session: Session::new(),
            db,
            shared,
            log,
            last: Vec::new(),
            proto: None,
            got_final: false,
            notices: Vec::new(),
            collected: 0,
        }
    }

    /// Returns what to write back to the scale.
    pub fn on_frame(&mut self, d: &[u8], now: i64) -> Vec<Vec<u8>> {
        // The scale repeats itself several times a second. Only its hello needs answering again.
        let repeat = d == self.last;
        if repeat && d.first() != Some(&0x12) {
            return Vec::new();
        }
        if !repeat {
            self.log.line(&format!("<- {}", hex(d)));
            self.last = d.to_vec();
        }
        if d.first() == Some(&0x23)
            && let Err(e) = self.db.keep_stored_frame(now, d)
        {
            self.log.line(&format!("could not keep stored frame: {e}"));
        }
        let step = self.session.on_frame(d, now);
        if !step.writes.is_empty() {
            self.proto = Some(d[2]);
        }
        match step.event {
            Some(Event::Live(kg)) => self.shared.update(|s| s.live_kg = Some(kg)),
            Some(Event::Final(r)) => {
                self.got_final = true;
                self.shared.update(|s| s.live_kg = Some(r.kg));
                self.save(now, now, r, false);
            }
            Some(Event::Stored { unix, reading, .. }) => {
                // A clock that was never set gives nonsense; better today than the year 2000.
                let sane = (now - 5 * 365 * 86_400..=now + 60).contains(&unix);
                if !sane {
                    self.log.line(&format!("stored reading has an impossible time ({unix}), using now"));
                }
                self.save(now, if sane { unix } else { now }, reading, true);
            }
            None => {}
        }
        step.writes
    }

    fn save(&mut self, now: i64, unix: i64, r: crate::protocol::Reading, stored: bool) {
        let news = match self.db.save_reading(unix, r, stored) {
            Ok(Saved::New { profile, change }) => {
                if stored {
                    self.collected += 1;
                } else {
                    let body = match (&profile, change) {
                        (None, _) => "Saved to Unassigned. Click to choose whose it is.".into(),
                        (Some(p), Some(c)) if c.abs() >= 0.01 => {
                            let word = if c < 0.0 { "less" } else { "more" };
                            format!("Saved to {p}, {:.2} kg {word} than last time.", c.abs())
                        }
                        (Some(p), Some(_)) => format!("Saved to {p}, same as last time."),
                        (Some(p), None) => format!("Saved to {p}."),
                    };
                    self.notice(format!("{:.2} kg", r.kg), body, true);
                }
                let to = profile.unwrap_or_else(|| "Unassigned".into());
                let from = if stored { " from the scale's memory" } else { "" };
                Some(format!("Saved {:.2} kg{from} to {to}", r.kg))
            }
            Ok(Saved::Repeat) => None,
            Err(e) => {
                let text = format!("Could not save {:.2} kg: {e}", r.kg);
                self.notice("Weigh-in not saved".into(), text.clone(), false);
                Some(text)
            }
        };
        if let Some(n) = &news {
            self.log.line(n);
        }
        self.shared.update(|s| {
            s.version += 1;
            if let Some(n) = news {
                s.news = Some((n, now));
            }
        });
    }
}

impl Recorder<'_> {
    fn notice(&mut self, title: String, body: String, sound: bool) {
        let text = self.db.setting("notify", true).then_some((title, body));
        let sound = sound && self.db.setting("sound", true);
        if text.is_some() || sound {
            self.notices.push(Notice { text, sound });
        }
    }

    /// Once per session, however many readings the scale had kept.
    pub fn finish(&mut self) {
        let n = std::mem::take(&mut self.collected);
        if n > 0 {
            let what = if n == 1 { "1 earlier weigh-in".into() } else { format!("{n} earlier weigh-ins") };
            self.notice(format!("Collected {what}"), "They were in the scale's memory.".into(), false);
        }
    }
}

pub fn hex(d: &[u8]) -> String {
    d.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
}

pub struct Log(Option<Mutex<std::fs::File>>);

impl Log {
    /// Starts over once the file passes 1 MB.
    pub fn open(path: PathBuf) -> Self {
        let big = std::fs::metadata(&path).is_ok_and(|m| m.len() > 1_000_000);
        let file = std::fs::OpenOptions::new().create(true).write(true).append(!big).truncate(big).open(path);
        Self(file.ok().map(Mutex::new))
    }

    #[cfg(test)]
    pub fn none() -> Self {
        Self(None)
    }

    pub fn line(&self, text: &str) {
        if let Some(f) = &self.0 {
            let mut f = f.lock().unwrap_or_else(|e| e.into_inner());
            let _ = writeln!(f, "{} {text}", chrono::Local::now().format("%F %T%.3f"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::EPOCH_2000;

    fn bytes(s: &str) -> Vec<u8> {
        s.split(' ').map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    /// Two sessions as the scale sends them, with made-up values: a weigh-in, then a reconnect that repeats the weight.
    #[test]
    fn weigh_in_and_reconnect_give_one_reading() {
        let (db, log) = (Db::in_memory().unwrap(), Log::none());
        let shared = Shared::new(egui::Context::default(), Phase::Connected);
        let now = EPOCH_2000 + 0x3230_2010;

        let mut rec = Recorder::new(&db, &shared, &log);
        let hello = bytes("12 0f 15 66 55 44 33 22 11 35 03 35 00 00 02 00 00 0a");
        assert_eq!(rec.on_frame(&hello, now).len(), 2);
        assert_eq!(rec.on_frame(&hello, now).len(), 2, "an unanswered hello is answered again");
        assert_eq!(rec.proto, Some(0x15));
        assert_eq!(rec.on_frame(&bytes("14 0b 15 00 00 01 00 00 00 00 35"), now).len(), 1);
        for f in ["21 05 15 01 3c", "10 0b 15 1c 48 11 02 08 01 de 00 8e", "10 0b 15 1c 48 11 02 30 01 de 00 b6"] {
            assert!(rec.on_frame(&bytes(f), now).is_empty());
        }
        assert!(!rec.got_final && shared.get().live_kg == Some(72.40));
        for _ in 0..3 {
            rec.on_frame(&bytes("10 0b 15 1c 48 01 02 1c 01 f0 00 a4"), now);
        }
        assert!(rec.got_final);
        let text = ("72.40 kg".to_string(), "Saved to Unassigned. Click to choose whose it is.".to_string());
        assert_eq!(rec.notices, [Notice { text: Some(text), sound: true }], "one chime, however often it repeats");

        let mut rec = Recorder::new(&db, &shared, &log);
        rec.on_frame(&bytes("12 0f 15 66 55 44 33 22 11 35 03 35 00 02 02 00 00 0c"), now + 80);
        rec.on_frame(&bytes("10 0b 15 1c 48 01 00 00 00 00 00 95"), now + 81);
        rec.finish();
        assert!(rec.notices.is_empty(), "nothing new, so no chime");

        let rows = db.rows().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].reading.kg, rows[0].reading.r1, rows[0].unix), (72.40, Some(540), now));
        assert_eq!(shared.get().news.unwrap().0, "Saved 72.40 kg to Unassigned");
    }

    #[test]
    fn notices_follow_the_settings_and_the_owner() {
        let (mut db, log) = (Db::in_memory().unwrap(), Log::none());
        let shared = Shared::new(egui::Context::default(), Phase::Connected);
        let person = crate::body::Person { male: true, birth_year: 1990, height_cm: 178.0 };
        let id = db.save_profile(None, "Kim", &person).unwrap();
        db.save_reading(0, crate::protocol::Reading { kg: 72.75, r1: None, r2: None }, false).unwrap();
        db.assign(&[db.rows().unwrap()[0].id], Some(id)).unwrap();
        let weigh = |now| {
            let mut rec = Recorder::new(&db, &shared, &log);
            rec.on_frame(&bytes("10 0b 15 1c 48 01 02 1c 01 f0 00 a4"), now);
            rec.on_frame(&bytes("23 13 ff 04 01 10 20 30 31 18 6a 02 00 01 f4 00 00 00 44"), now);
            rec.finish();
            rec.notices
        };
        let first = weigh(1_798_000_000);
        assert_eq!(first.len(), 2);
        assert_eq!(first[0].text.as_ref().unwrap().1, "Saved to Kim, 0.35 kg less than last time.");
        assert_eq!(first[1].text.as_ref().unwrap().0, "Collected 1 earlier weigh-in");
        assert!(first[0].sound && !first[1].sound);
        db.set_setting("notify", false).unwrap();
        assert_eq!(weigh(1_798_100_000), [Notice { text: None, sound: true }]);
        db.set_setting("sound", false).unwrap();
        assert!(weigh(1_798_200_000).is_empty());
    }

    #[test]
    fn stored_reading_keeps_its_own_time_unless_impossible() {
        let (db, log) = (Db::in_memory().unwrap(), Log::none());
        let shared = Shared::new(egui::Context::default(), Phase::Connected);
        let f = bytes("23 13 ff 04 01 10 20 30 31 18 6a 02 00 01 f4 00 00 00 44");
        let taken = EPOCH_2000 + 0x3130_2010;
        Recorder::new(&db, &shared, &log).on_frame(&f, taken + 86_400);
        assert_eq!((db.rows().unwrap()[0].unix, db.rows().unwrap()[0].stored), (taken, true));
        Recorder::new(&db, &shared, &log).on_frame(&f, taken - 86_400);
        assert_eq!(db.rows().unwrap()[1].unix, taken - 86_400);
    }
}
