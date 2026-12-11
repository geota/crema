//! Arbitrary notification streams through a connected thermometer driver.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| de1_thermometer::fuzzing::thermometer_notifications(data));
