//! SEB-Scale (Rowenta type 1019) protocol: QN/Yolanda "classic" frames.
//! `[0]` opcode, `[2]` protocol type, last byte = sum of the rest. `[1]` is not a reliable length.

/// Seconds between the Unix epoch and the scale's epoch, 2000-01-01 UTC.
pub const EPOCH_2000: i64 = 946_684_800;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    pub kg: f64,
    /// Ohms. None when the scale measured weight only (0 on the wire).
    pub r1: Option<u16>,
    pub r2: Option<u16>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Weight still settling, or resistance still being measured.
    Live(f64),
    Final(Reading),
    /// Weighed while no app was connected. `unix` is when, by the scale's clock.
    Stored {
        unix: i64,
        index: u8,
        count: u8,
        reading: Reading,
    },
}

#[derive(Debug, Default, PartialEq)]
pub struct Step {
    pub writes: Vec<Vec<u8>>,
    pub event: Option<Event>,
}

fn frame(body: &[u8]) -> Vec<u8> {
    let mut f = body.to_vec();
    f.push(sum(body));
    f
}

fn sum(b: &[u8]) -> u8 {
    b.iter().fold(0, |a, x| a.wrapping_add(*x))
}

/// Asks for readings kept in the scale. Not yet tried on the real scale, and it may
/// clear them from its memory, so save every raw answer before decoding it.
pub fn stored_query(proto: u8) -> Vec<u8> {
    frame(&[0x22, 0x06, proto, 0x00, 0x03])
}

pub struct Session {
    divisor: f64,
}

impl Session {
    pub fn new() -> Self {
        Self { divisor: 100.0 }
    }

    /// Feed one notification; send `writes` back in order.
    pub fn on_frame(&mut self, d: &[u8], unix_now: i64) -> Step {
        let mut step = Step::default();
        let Some((last, body)) = d.split_last() else {
            return step;
        };
        if d.len() < 4 || sum(body) != *last {
            return step;
        }
        let u16be = |i: usize| u16::from_be_bytes([d[i], d[i + 1]]);
        let ohm = |i: usize| Some(u16be(i)).filter(|r| *r > 0);
        let t = ((unix_now - EPOCH_2000) as u32).to_le_bytes();
        let proto = d[2];
        match d[0] {
            0x12 if d.len() > 11 => {
                self.divisor = if d[10] & 1 == 1 { 100.0 } else { 10.0 };
                step.writes.push(frame(&[0x13, 0x09, proto, 0x01, 0x10, 0, 0, 0])); // kg
                step.writes.push(vec![0x02, t[0], t[1], t[2], t[3]]); // clock, no checksum
            }
            0x14 => step.writes.push(frame(&[0x20, 0x08, proto, t[0], t[1], t[2], t[3]])),
            0x10 if d.len() >= 11 => {
                let kg = u16be(3) as f64 / self.divisor;
                if (5.0..250.0).contains(&kg) {
                    step.event = Some(if d[5] == 1 {
                        Event::Final(Reading { kg, r1: ohm(6), r2: ohm(8) })
                    } else {
                        Event::Live(kg)
                    });
                }
            }
            0x23 if d.len() >= 16 && d[3] > 0 => {
                let secs = u32::from_le_bytes([d[5], d[6], d[7], d[8]]) as i64;
                let kg = u16be(9) as f64 / 100.0;
                if (5.0..250.0).contains(&kg) {
                    step.event = Some(Event::Stored {
                        unix: secs + EPOCH_2000,
                        count: d[3],
                        index: d[4],
                        reading: Reading { kg, r1: ohm(11), r2: ohm(13) },
                    });
                }
            }
            _ => {}
        }
        step
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        s.split(' ').map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    // The frames are laid out like recorded ones, with made-up address, time and values.
    // Clock value sent (10 20 30 32).
    const NOW: i64 = EPOCH_2000 + 0x3230_2010;

    #[test]
    fn follows_a_whole_weigh_in() {
        let mut s = Session::new();
        let hello = s.on_frame(&hex("12 0f 15 66 55 44 33 22 11 35 03 35 00 00 02 00 00 0a"), NOW);
        assert_eq!(hello.writes, [hex("13 09 15 01 10 00 00 00 42"), hex("02 10 20 30 32")]);
        let ack = s.on_frame(&hex("14 0b 15 00 00 01 00 00 00 00 35"), NOW);
        assert_eq!(ack.writes, [hex("20 08 15 10 20 30 32 cf")]);
        assert_eq!(s.on_frame(&hex("21 05 15 01 3c"), NOW), Step::default());
        let live = s.on_frame(&hex("10 0b 15 1c 48 11 02 08 01 de 00 8e"), NOW);
        assert_eq!(live.event, Some(Event::Live(72.40)));
        let done = s.on_frame(&hex("10 0b 15 1c 48 01 02 1c 01 f0 00 a4"), NOW);
        assert_eq!(done.event, Some(Event::Final(Reading { kg: 72.40, r1: Some(540), r2: Some(496) })));
    }

    #[test]
    fn weight_only_empty_and_corrupt_frames() {
        let mut s = Session::new();
        let w = s.on_frame(&hex("10 0b 15 1c 48 01 00 00 00 00 00 95"), NOW);
        assert_eq!(w.event, Some(Event::Final(Reading { kg: 72.40, r1: None, r2: None })));
        assert_eq!(s.on_frame(&hex("10 0b 15 00 00 00 00 00 00 00 00 30"), NOW).event, None);
        assert_eq!(s.on_frame(&hex("10 0b 15 1c 48 01 02 1c 01 f0 00 00"), NOW), Step::default());
        assert_eq!(s.on_frame(&[], NOW), Step::default());
    }

    /// Layout known from other classic QN scales, not yet seen from this one.
    #[test]
    fn decodes_a_stored_reading() {
        let r = Session::new().on_frame(&hex("23 13 ff 04 01 10 20 30 31 18 6a 02 00 01 f4 00 00 00 44"), NOW);
        assert_eq!(
            r.event,
            Some(Event::Stored {
                unix: EPOCH_2000 + 0x3130_2010,
                count: 4,
                index: 1,
                reading: Reading { kg: 62.5, r1: Some(512), r2: Some(500) },
            })
        );
    }
}
