//! Local storage: one SQLite file, opened separately by the Bluetooth thread and the window.

use crate::body::Person;
use crate::protocol::Reading;
use rusqlite::{Connection, Result, params};
use std::path::Path;
use std::time::Duration;

/// The scale repeats its last result when it is reconnected to.
const REPEAT_WINDOW_SECS: i64 = 180;
const AUTO_ASSIGN_KG: f64 = 3.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub id: i64,
    pub name: String,
    pub person: Person,
    pub latest_kg: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Row {
    pub id: i64,
    pub unix: i64,
    pub reading: Reading,
    /// Came from the scale's own memory instead of being seen live.
    pub stored: bool,
    pub profile: Option<i64>,
}

#[derive(Debug, PartialEq)]
pub enum Saved {
    /// `change` is the difference in kg from that person's previous weigh-in.
    New { profile: Option<String>, change: Option<f64> },
    /// Already had it, though it may have filled in a missing resistance.
    Repeat,
}

pub struct Db(Connection);

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        Self::init(Connection::open(path)?)
    }

    pub fn in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(c: Connection) -> Result<Self> {
        c.busy_timeout(Duration::from_secs(5))?;
        c.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS profiles(
                id INTEGER PRIMARY KEY, name TEXT NOT NULL, male INTEGER NOT NULL,
                birth_year INTEGER NOT NULL, height_cm REAL NOT NULL);
             CREATE TABLE IF NOT EXISTS readings(
                id INTEGER PRIMARY KEY, unix INTEGER NOT NULL, kg REAL NOT NULL,
                r1 INTEGER, r2 INTEGER, stored INTEGER NOT NULL,
                profile_id INTEGER REFERENCES profiles(id) ON DELETE SET NULL);
             CREATE INDEX IF NOT EXISTS readings_unix ON readings(unix);
             CREATE TABLE IF NOT EXISTS stored_frames(
                id INTEGER PRIMARY KEY, unix INTEGER NOT NULL, bytes BLOB NOT NULL);
             CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY, value INTEGER NOT NULL);",
        )?;
        Ok(Self(c))
    }

    pub fn setting(&self, key: &str, default: bool) -> bool {
        self.0.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).unwrap_or(default)
    }

    pub fn set_setting(&self, key: &str, on: bool) -> Result<()> {
        self.0.execute("INSERT OR REPLACE INTO settings VALUES (?1, ?2)", params![key, on])?;
        Ok(())
    }

    /// Keep the scale's answer as received: asking for it may erase it from the scale.
    pub fn keep_stored_frame(&self, unix: i64, bytes: &[u8]) -> Result<()> {
        self.0.execute("INSERT INTO stored_frames(unix, bytes) VALUES (?1, ?2)", params![unix, bytes])?;
        Ok(())
    }

    pub fn save_reading(&self, unix: i64, r: Reading, stored: bool) -> Result<Saved> {
        let nearby: Vec<(i64, Option<u16>)> = self
            .0
            .prepare("SELECT id, r1 FROM readings WHERE abs(unix - ?1) <= ?2 AND abs(kg - ?3) < 0.051")?
            .query_map(params![unix, REPEAT_WINDOW_SECS, r.kg], |q| Ok((q.get(0)?, q.get(1)?)))?
            .collect::<Result<_>>()?;
        if !nearby.is_empty() && (r.r1.is_none() || nearby.iter().any(|n| n.1 == r.r1)) {
            return Ok(Saved::Repeat);
        }
        if let Some((id, _)) = nearby.iter().find(|n| n.1.is_none()) {
            self.0.execute("UPDATE readings SET r1 = ?1, r2 = ?2 WHERE id = ?3", params![r.r1, r.r2, id])?;
            return Ok(Saved::Repeat);
        }
        let owner = if self.setting("auto_assign", true) { self.likely_owner(r.kg)? } else { None };
        self.0.execute(
            "INSERT INTO readings(unix, kg, r1, r2, stored, profile_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![unix, r.kg, r.r1, r.r2, stored, owner.as_ref().map(|p| p.id)],
        )?;
        let change = owner.as_ref().and_then(|p| p.latest_kg).map(|k| r.kg - k);
        Ok(Saved::New { profile: owner.map(|p| p.name), change })
    }

    /// Only when exactly one person fits. A person without readings could be anyone, so then nobody.
    fn likely_owner(&self, kg: f64) -> Result<Option<Profile>> {
        let mut people = self.profiles()?;
        if people.iter().any(|p| p.latest_kg.is_none()) {
            return Ok(None);
        }
        people.retain(|p| p.latest_kg.is_some_and(|k| (k - kg).abs() <= AUTO_ASSIGN_KG));
        Ok(if people.len() == 1 { people.pop() } else { None })
    }

    pub fn profiles(&self) -> Result<Vec<Profile>> {
        self.0
            .prepare(
                "SELECT id, name, male, birth_year, height_cm,
                    (SELECT kg FROM readings WHERE profile_id = p.id ORDER BY unix DESC LIMIT 1)
                 FROM profiles p ORDER BY id",
            )?
            .query_map([], |q| {
                Ok(Profile {
                    id: q.get(0)?,
                    name: q.get(1)?,
                    person: Person { male: q.get(2)?, birth_year: q.get(3)?, height_cm: q.get(4)? },
                    latest_kg: q.get(5)?,
                })
            })?
            .collect()
    }

    /// Insert, or update when `id` is given. Returns the id.
    pub fn save_profile(&self, id: Option<i64>, name: &str, p: &Person) -> Result<i64> {
        self.0.query_row(
            "INSERT INTO profiles(id, name, male, birth_year, height_cm) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, male = excluded.male,
                birth_year = excluded.birth_year, height_cm = excluded.height_cm
             RETURNING id",
            params![id, name, p.male, p.birth_year, p.height_cm],
            |q| q.get(0),
        )
    }

    /// The person's readings go back to unassigned.
    pub fn delete_profile(&self, id: i64) -> Result<()> {
        self.0.execute("DELETE FROM profiles WHERE id = ?1", [id])?;
        Ok(())
    }

    /// All readings, newest first.
    pub fn rows(&self) -> Result<Vec<Row>> {
        self.0
            .prepare("SELECT id, unix, kg, r1, r2, stored, profile_id FROM readings ORDER BY unix DESC, id DESC")?
            .query_map([], |q| {
                Ok(Row {
                    id: q.get(0)?,
                    unix: q.get(1)?,
                    reading: Reading { kg: q.get(2)?, r1: q.get(3)?, r2: q.get(4)? },
                    stored: q.get(5)?,
                    profile: q.get(6)?,
                })
            })?
            .collect()
    }

    pub fn assign(&mut self, readings: &[i64], profile: Option<i64>) -> Result<()> {
        let t = self.0.transaction()?;
        for id in readings {
            t.execute("UPDATE readings SET profile_id = ?1 WHERE id = ?2", params![profile, id])?;
        }
        t.commit()
    }

    pub fn delete_readings(&mut self, readings: &[i64]) -> Result<()> {
        let t = self.0.transaction()?;
        for id in readings {
            t.execute("DELETE FROM readings WHERE id = ?1", [id])?;
        }
        t.commit()
    }

    #[cfg(test)]
    fn stored_frame_count(&self) -> i64 {
        self.0.query_row("SELECT count(*) FROM stored_frames", [], |q| q.get(0)).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANA: Person = Person { male: false, birth_year: 1992, height_cm: 165.0 };

    fn r(kg: f64, r1: Option<u16>) -> Reading {
        Reading { kg, r1, r2: r1 }
    }

    #[test]
    fn repeats_are_dropped_and_missing_resistance_is_filled_in() {
        let db = Db::in_memory().unwrap();
        assert_eq!(db.save_reading(1000, r(72.40, None), false).unwrap(), Saved::New { profile: None, change: None });
        assert_eq!(db.save_reading(1005, r(72.40, Some(540)), false).unwrap(), Saved::Repeat);
        assert_eq!(db.save_reading(1080, r(72.40, None), false).unwrap(), Saved::Repeat);
        assert_eq!(db.save_reading(1001, r(72.40, Some(540)), true).unwrap(), Saved::Repeat);
        let rows = db.rows().unwrap();
        assert_eq!((rows.len(), rows[0].reading.r1), (1, Some(540)));
        // A different body, or the same one later, is a new reading.
        db.save_reading(1090, r(72.40, Some(480)), false).unwrap();
        db.save_reading(9000, r(72.40, None), false).unwrap();
        assert_eq!(db.rows().unwrap().len(), 3);
    }

    #[test]
    fn assigns_automatically_only_when_one_person_fits() {
        let mut db = Db::in_memory().unwrap();
        let kim = db.save_profile(None, "Kim", &ANA).unwrap();
        // Nobody has a history yet, so it waits to be assigned.
        db.save_reading(0, r(69.0, None), false).unwrap();
        assert_eq!(db.rows().unwrap()[0].profile, None);
        let id = db.rows().unwrap()[0].id;
        db.assign(&[id], Some(kim)).unwrap();
        assert_eq!(
            db.save_reading(5000, r(69.5, None), false).unwrap(),
            Saved::New { profile: Some("Kim".into()), change: Some(0.5) }
        );
        assert_eq!(db.save_reading(6000, r(55.0, None), false).unwrap(), Saved::New { profile: None, change: None });
        // Two people of similar weight: ask.
        let ana = db.save_profile(None, "Ana", &ANA).unwrap();
        assert_eq!(db.save_reading(9000, r(70.0, None), false).unwrap(), Saved::New { profile: None, change: None });
        let id = db.rows().unwrap()[0].id;
        db.assign(&[id], Some(ana)).unwrap();
        assert_eq!(db.save_reading(12000, r(69.8, None), false).unwrap(), Saved::New { profile: None, change: None });
    }

    #[test]
    fn bulk_assign_edit_and_delete() {
        let mut db = Db::in_memory().unwrap();
        for t in 0..4 {
            db.save_reading(t * 1000, r(60.0 + t as f64, None), t > 1).unwrap();
        }
        let ids: Vec<i64> = db.rows().unwrap().iter().map(|x| x.id).collect();
        let ana = db.save_profile(None, "Ana", &ANA).unwrap();
        db.assign(&ids[..3], Some(ana)).unwrap();
        assert_eq!(db.rows().unwrap().iter().filter(|x| x.profile == Some(ana)).count(), 3);
        assert_eq!(db.save_profile(Some(ana), "Ana M", &ANA).unwrap(), ana);
        assert_eq!(db.profiles().unwrap()[0].name, "Ana M");
        assert_eq!(db.profiles().unwrap()[0].latest_kg, Some(63.0));
        db.delete_readings(&ids[..1]).unwrap();
        db.delete_profile(ana).unwrap();
        let rows = db.rows().unwrap();
        assert!(rows.len() == 3 && rows.iter().all(|x| x.profile.is_none()));
        db.keep_stored_frame(1, &[1, 2]).unwrap();
        assert_eq!(db.stored_frame_count(), 1);
    }
}
