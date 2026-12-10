//! # de1-thermometer
//!
//! Sans-IO Bluetooth LE drivers for milk thermometers, for the steam stop
//! (milk-probes spec §3.1 (a); owner decision A15: what prior art already
//! supports, marked **alpha**).
//!
//! Shaped like `de1-grinder`: a driver turns notification bytes into
//! readings; the shells own the radio, the app core owns the state and the
//! stop. Time is always passed in. A driver lives for one connection.
//!
//! - [`THERMOMETERS`]: the scan registry rows.
//! - [`ThermometerDriver`]: identify a thermometer, get its UUIDs, feed it
//!   notifications and ticks.
//! - [`ThermometerEvent`] / [`ThermometerReading`]: what a driver reports.
//!
//! Drivers, each byte for byte from the app that ships it:
//! - [`decent_temp`]: Decent Temp, from decaid (ReaPrime);
//! - [`meater`]: MEATER, from despresso.
//!
//! The Bengle's wired milk probe is not here: it is DE1 telemetry
//! (`de1_protocol::BengleShotSample`).

pub mod decent_temp;
mod driver;
pub mod fuzzing;
pub mod meater;

pub use driver::{
    LINK_FIRST_READING_MS, LINK_SILENT_MS, MALFORMED_LIMIT, MAX_VALID_C, MIN_VALID_C, THERMOMETERS,
    ThermometerDiagnostics, ThermometerDriver, ThermometerEvent, ThermometerInfo,
    ThermometerLinkDeadReason, ThermometerReading, ThermometerUuids,
};
