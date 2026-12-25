//! Entry points for the cargo-fuzz targets in `fuzz/`, also replayed over the
//! checked-in corpus by `tests/fuzz_corpus.rs` on stable.

use crate::{THERMOMETERS, ThermometerDriver, ThermometerEvent};

/// Arbitrary bytes as a stream to a connected thermometer. The first byte
/// picks the model from [`THERMOMETERS`]. Then each chunk is a length byte, a
/// time step byte and the chunk; an odd step sends the chunk to the battery
/// characteristic instead. Ticks run after every chunk. Checks that nothing
/// comes after a `LinkDead` and that every reading is in range. Panics only
/// on a bug.
pub fn thermometer_notifications(data: &[u8]) {
    let [pick, rest @ ..] = data else {
        return;
    };
    let row = &THERMOMETERS[usize::from(*pick) % THERMOMETERS.len()];
    let Some(mut driver) = ThermometerDriver::from_model(row.model) else {
        return;
    };
    let mut now = 0_u64;
    driver.start(now);
    let mut dead = false;
    let mut rest = rest;
    while let [len, step, tail @ ..] = rest {
        let len = usize::from(*len).min(tail.len());
        let (chunk, next) = tail.split_at(len);
        now += u64::from(*step) * 20;
        let mut events = if step & 1 == 1 {
            driver.on_battery(chunk)
        } else {
            driver.on_notify(chunk, now)
        };
        events.extend(driver.on_tick(now));
        for event in events {
            assert!(!dead, "an event after LinkDead: {event:?}");
            match event {
                ThermometerEvent::Reading(r) => {
                    assert!((crate::MIN_VALID_C..=crate::MAX_VALID_C).contains(&r.celsius));
                    assert_eq!(r.at_ms, now);
                }
                ThermometerEvent::Battery(pct) => assert!(pct <= 100),
                ThermometerEvent::LinkDead { .. } => dead = true,
                ThermometerEvent::Ready { .. } => {}
            }
        }
        rest = next;
    }
}
