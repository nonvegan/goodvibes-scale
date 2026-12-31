//! `--demo`: made-up people and readings in memory, to look around without a scale.

use crate::body::Person;
use crate::db::Db;
use crate::protocol::Reading;
use chrono::{Days, Local, TimeZone, Timelike};

const DAYS: u64 = 120;

pub fn database() -> rusqlite::Result<Db> {
    let mut db = Db::in_memory()?;
    let alex = db.save_profile(None, "Alex", &Person { male: true, birth_year: 1988, height_cm: 183.0 })?;
    let sam = db.save_profile(None, "Sam", &Person { male: false, birth_year: 1991, height_cm: 168.0 })?;
    // Always the same numbers, between -1 and 1.
    let mut seed = 20_u32;
    let mut random = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 16) as f64 / 32_767.5 - 1.0
    };
    // Everyone weighs in the morning, so today only counts once that has passed.
    let now = Local::now();
    let last = now.date_naive() - Days::new(if now.hour() < 9 { 1 } else { 0 });

    // Alex loses about 300 g a week, slower towards the end. Sam stays the same. Both skip days.
    for (who, start, lost, ohm, ohm_change, skips, minute) in
        [(alex, 84.1, 4.6, 514.0, -13.0, -0.45, 415.0), (sam, 61.8, 0.0, 588.0, 0.0, 0.1, 465.0)]
    {
        let mut water = 0.0;
        for day in 0..=DAYS {
            // Water comes and goes over a few days, so neighbouring days are alike.
            water = 0.6 * water + 0.3 * random();
            let (skip, time, resistance, odd) = (random(), random(), random(), random());
            if skip < skips && day != DAYS {
                continue;
            }
            let done = day as f64 / DAYS as f64;
            let kg = start - lost * (1.4 * done - 0.4 * done * done) + water;
            // Now and then with socks on, which gives a weight only.
            let r1 = (odd > -0.93 || day == DAYS).then_some((ohm + ohm_change * done + 3.0 * resistance) as u16);
            add(&mut db, Some(who), last - Days::new(DAYS - day), minute + 25.0 * time, kg, r1, odd > 0.8)?;
        }
    }
    // Someone staying over.
    add(&mut db, None, last - Days::new(3), 561.0, 73.4, Some(531), false)?;
    add(&mut db, None, last - Days::new(2), 548.0, 73.75, Some(528), true)?;
    Ok(db)
}

fn add(
    db: &mut Db,
    who: Option<i64>,
    day: chrono::NaiveDate,
    minute: f64,
    kg: f64,
    r1: Option<u16>,
    stored: bool,
) -> rusqlite::Result<()> {
    let time = day.and_hms_opt(0, 0, 0).and_then(|t| Local.from_local_datetime(&t).earliest());
    let unix = time.map_or(0, |t| t.timestamp()) + (minute * 60.0) as i64;
    let kg = (kg * 20.0).round() / 20.0;
    db.save_reading(unix, Reading { kg, r1, r2: r1.map(|r| r - 40) }, stored)?;
    let ids: Vec<i64> = db.rows()?.iter().filter(|r| r.unix == unix).map(|r| r.id).collect();
    db.assign(&ids, who)
}
