//! The sans-IO thermometer driver contract: what the core calls, what it
//! gets back.

use std::time::Duration;

use de1_device::{DeviceKind, LinkVerdict, LinkWatch, RegistryRow};
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::{decent_temp, meater};

/// Every thermometer Crema can identify, in match order. The app core joins
/// these into the one scan after scales and grinders (milk-probes spec §3.1).
pub const THERMOMETERS: &[RegistryRow] = &[
    RegistryRow {
        kind: DeviceKind::Thermometer,
        model: decent_temp::MODEL,
        name_prefixes: &[decent_temp::NAME_PREFIX],
        services: &[decent_temp::SERVICE],
    },
    RegistryRow {
        kind: DeviceKind::Thermometer,
        model: meater::MODEL,
        name_prefixes: &[meater::NAME_PREFIX],
        services: &[meater::SERVICE],
    },
];

/// The first valid reading must arrive within this long of
/// [`ThermometerDriver::start`]: the grinder's rule (`de1-grinder`
/// `GrinderLinkDeadReason::NoFirstReading`, milk-probes spec §3.1).
pub const LINK_FIRST_READING_MS: u64 = 5_000;

/// No valid reading for this long ends the link: the grinder's rule
/// (`GrinderLinkDeadReason::Silent`).
pub const LINK_SILENT_MS: u64 = 5_000;

/// This many malformed notifications in a row end the link: the grinder's
/// `MALFORMED_LIMIT`.
pub const MALFORMED_LIMIT: u32 = 20;

/// The lowest reading the driver passes on, °C. Anything colder is dropped
/// and counted (milk-probes spec §3.1).
pub const MIN_VALID_C: f32 = -10.0;

/// The highest reading the driver passes on, °C. Anything hotter is dropped
/// and counted (milk-probes spec §3.1).
pub const MAX_VALID_C: f32 = 110.0;

/// The GATT UUIDs a shell needs for a connected thermometer.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ThermometerUuids {
    /// The thermometer's service.
    pub service: &'static str,
    /// Subscribe to this one; its notifications go to
    /// [`ThermometerDriver::on_notify`].
    pub notify: &'static str,
    /// Read this once on connect and subscribe to it; both go to
    /// [`ThermometerDriver::on_battery`]. `None` when the model has no
    /// battery characteristic.
    pub battery: Option<&'static str>,
}

/// Why a thermometer link counts as dead. The shell drops the link and
/// reconnects; the core disarms the probe stop and the steam timer stays
/// the backstop (milk-probes spec §3.4).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ThermometerLinkDeadReason {
    /// Nothing well-formed arrived within 5 s of [`ThermometerDriver::start`].
    NoFirstReading,
    /// Nothing well-formed for 5 s.
    Silent,
    /// [`MALFORMED_LIMIT`] malformed notifications in a row.
    Malformed,
}

/// What a thermometer has said about itself.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThermometerInfo {
    /// The model id ([`THERMOMETERS`]).
    pub model: String,
    /// What the Devices page calls it ("Decent Temp", "MEATER").
    pub name: String,
    /// Battery, percent, once the thermometer has reported it (MEATER only).
    pub battery_pct: Option<u8>,
}

/// One temperature reading, in range.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ThermometerReading {
    /// When it arrived (the core's clock, ms). The core alone decides
    /// whether a reading is still fresh (milk-probes spec §3.1 (c)).
    #[typeshare(serialized_as = "U64")]
    pub at_ms: u64,
    /// The probe's temperature, °C, within [`MIN_VALID_C`]..=[`MAX_VALID_C`].
    pub celsius: f32,
}

/// What a driver reports.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum ThermometerEvent {
    /// The first well-formed notification after connect arrived. A
    /// [`Reading`](Self::Reading) follows when its value is in range.
    Ready {
        /// What the thermometer has said about itself so far.
        info: ThermometerInfo,
    },
    /// A decoded reading in range.
    Reading(ThermometerReading),
    /// Battery, percent (MEATER).
    Battery(u8),
    /// The link looks dead. The driver says nothing more.
    LinkDead {
        /// Why.
        reason: ThermometerLinkDeadReason,
    },
}

/// Counters for the Devices page and bug reports.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ThermometerDiagnostics {
    /// Temperature notifications too short to decode.
    pub malformed_frames: u32,
    /// Well-formed readings outside [`MIN_VALID_C`]..=[`MAX_VALID_C`],
    /// dropped. They still show the link is alive.
    pub out_of_range_readings: u32,
    /// Battery values too short to decode, or above 100 %, dropped.
    pub unreadable_battery: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Model {
    DecentTemp,
    Meater,
}

impl Model {
    fn from_id(model: &str) -> Option<Model> {
        match model {
            decent_temp::MODEL => Some(Model::DecentTemp),
            meater::MODEL => Some(Model::Meater),
            _ => None,
        }
    }

    fn id(self) -> &'static str {
        match self {
            Model::DecentTemp => decent_temp::MODEL,
            Model::Meater => meater::MODEL,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Model::DecentTemp => decent_temp::NAME,
            Model::Meater => meater::NAME,
        }
    }

    fn decode(self, bytes: &[u8]) -> Option<f32> {
        match self {
            Model::DecentTemp => decent_temp::decode(bytes),
            Model::Meater => meater::decode_tip(bytes),
        }
    }
}

/// One connection to one thermometer. The core builds one per connect and
/// drops it on disconnect; nothing carries over.
#[derive(Debug, Clone)]
pub struct ThermometerDriver {
    model: Model,
    link: LinkWatch,
    malformed_in_row: u32,
    battery_pct: Option<u8>,
    stopped: bool,
    diagnostics: ThermometerDiagnostics,
}

impl ThermometerDriver {
    /// A driver for a model id from [`THERMOMETERS`].
    #[must_use]
    pub fn from_model(model: &str) -> Option<Self> {
        Model::from_id(model).map(|model| ThermometerDriver {
            model,
            link: LinkWatch::new(LINK_FIRST_READING_MS, LINK_SILENT_MS),
            malformed_in_row: 0,
            battery_pct: None,
            stopped: false,
            diagnostics: ThermometerDiagnostics::default(),
        })
    }

    /// The thermometer a connected device is, from the services it
    /// discovered. The model's service must be among them, or there is no
    /// driver and the connect fails, as decaid's `DecentTemp.onConnect`
    /// does (`temperature.dart:91-97`, milk-probes spec §1.2). The scan
    /// already matched the name ([`THERMOMETERS`]).
    #[must_use]
    pub fn identify(discovered_services: &[String]) -> Option<Self> {
        THERMOMETERS
            .iter()
            .find(|row| {
                row.services.iter().any(|s| {
                    discovered_services
                        .iter()
                        .any(|d| d.eq_ignore_ascii_case(s))
                })
            })
            .and_then(|row| Self::from_model(row.model))
    }

    /// The model id.
    #[must_use]
    pub fn model(&self) -> &'static str {
        self.model.id()
    }

    /// The GATT UUIDs.
    #[must_use]
    pub fn uuids(&self) -> ThermometerUuids {
        match self.model {
            Model::DecentTemp => ThermometerUuids {
                service: decent_temp::SERVICE,
                notify: decent_temp::NOTIFY,
                battery: None,
            },
            Model::Meater => ThermometerUuids {
                service: meater::SERVICE,
                notify: meater::NOTIFY,
                battery: Some(meater::BATTERY),
            },
        }
    }

    /// How much earlier than the target the app-side stop fires, as a time
    /// lead on the measured rate of rise: pyDE1's `STOP_LAG = 1.0 s`
    /// (`config.py:243`; milk-probes spec §3.2, owner decision P5) for every
    /// BLE thermometer. The per-device learned lead (P5) starts here.
    #[must_use]
    pub fn stop_lead(&self) -> Duration {
        match self.model {
            Model::DecentTemp | Model::Meater => Duration::from_millis(1_000),
        }
    }

    /// What it has said about itself.
    #[must_use]
    pub fn info(&self) -> ThermometerInfo {
        ThermometerInfo {
            model: self.model.id().to_owned(),
            name: self.model.name().to_owned(),
            battery_pct: self.battery_pct,
        }
    }

    /// Counters for diagnostics.
    #[must_use]
    pub fn diagnostics(&self) -> ThermometerDiagnostics {
        self.diagnostics
    }

    /// The shell has subscribed to [`ThermometerUuids::notify`]: the
    /// first-reading deadline runs from here. A second call does not move it.
    pub fn start(&mut self, now_ms: u64) {
        self.link.start(now_ms);
    }

    /// Feed one temperature notification. Never panics.
    pub fn on_notify(&mut self, bytes: &[u8], now_ms: u64) -> Vec<ThermometerEvent> {
        let mut events = Vec::new();
        self.poll_link(now_ms, &mut events);
        if self.stopped {
            return events;
        }
        let Some(celsius) = self.model.decode(bytes) else {
            self.diagnostics.malformed_frames = self.diagnostics.malformed_frames.saturating_add(1);
            self.malformed_in_row = self.malformed_in_row.saturating_add(1);
            if self.malformed_in_row >= MALFORMED_LIMIT {
                self.stop(ThermometerLinkDeadReason::Malformed, &mut events);
            }
            return events;
        };
        self.malformed_in_row = 0;
        if self.link.seen(now_ms) {
            events.push(ThermometerEvent::Ready { info: self.info() });
        }
        if (MIN_VALID_C..=MAX_VALID_C).contains(&celsius) {
            events.push(ThermometerEvent::Reading(ThermometerReading {
                at_ms: now_ms,
                celsius,
            }));
        } else {
            self.diagnostics.out_of_range_readings =
                self.diagnostics.out_of_range_readings.saturating_add(1);
        }
        events
    }

    /// Feed one battery read or notification ([`ThermometerUuids::battery`]).
    /// A model without a battery ignores it. Never panics, and never ends
    /// the link: a battery value says nothing about the temperature stream.
    pub fn on_battery(&mut self, bytes: &[u8]) -> Vec<ThermometerEvent> {
        if self.stopped || self.model != Model::Meater {
            return Vec::new();
        }
        match meater::decode_battery(bytes).and_then(|pct| u8::try_from(pct).ok()) {
            Some(pct) if pct <= 100 => {
                self.battery_pct = Some(pct);
                vec![ThermometerEvent::Battery(pct)]
            }
            _ => {
                self.diagnostics.unreadable_battery =
                    self.diagnostics.unreadable_battery.saturating_add(1);
                Vec::new()
            }
        }
    }

    /// Advance the link timers (first reading, silence).
    pub fn on_tick(&mut self, now_ms: u64) -> Vec<ThermometerEvent> {
        let mut events = Vec::new();
        self.poll_link(now_ms, &mut events);
        events
    }

    fn poll_link(&mut self, now_ms: u64, events: &mut Vec<ThermometerEvent>) {
        if self.stopped {
            return;
        }
        if let Some(verdict) = self.link.poll(now_ms) {
            let reason = match verdict {
                LinkVerdict::NoFirstReading => ThermometerLinkDeadReason::NoFirstReading,
                LinkVerdict::Silent => ThermometerLinkDeadReason::Silent,
            };
            self.stop(reason, events);
        }
    }

    fn stop(&mut self, reason: ThermometerLinkDeadReason, events: &mut Vec<ThermometerEvent>) {
        self.stopped = true;
        self.link.finish();
        events.push(ThermometerEvent::LinkDead { reason });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decent() -> ThermometerDriver {
        ThermometerDriver::from_model(decent_temp::MODEL).unwrap()
    }

    fn meater() -> ThermometerDriver {
        ThermometerDriver::from_model(meater::MODEL).unwrap()
    }

    /// A Decent Temp frame for `hundredths` °C.
    fn dt(hundredths: i16) -> [u8; 2] {
        hundredths.to_le_bytes()
    }

    /// A MEATER frame whose tip decodes to `(raw + 8) / 16` °C.
    fn mt(raw: u16) -> [u8; 8] {
        let [lo, hi] = raw.to_le_bytes();
        [lo, hi, 0x10, 0x00, 0x20, 0x00, 0x00, 0x00]
    }

    fn reading(at_ms: u64, celsius: f32) -> ThermometerEvent {
        ThermometerEvent::Reading(ThermometerReading { at_ms, celsius })
    }

    mod registry {
        use super::*;

        #[test]
        fn two_rows_in_match_order() {
            let models: Vec<_> = THERMOMETERS.iter().map(|r| r.model).collect();
            assert_eq!(models, ["decent-temp", "meater"]);
            assert!(
                THERMOMETERS
                    .iter()
                    .all(|r| r.kind == DeviceKind::Thermometer)
            );
        }

        #[test]
        fn names_match_by_prefix_ignoring_case() {
            let find = |name| RegistryRow::find(THERMOMETERS, name).map(|r| r.model);
            assert_eq!(find("Decent Temp"), Some("decent-temp"));
            assert_eq!(find("decent temp 1A2B"), Some("decent-temp"));
            // decaid matches *contains*; Crema's registry matches prefixes.
            assert_eq!(find("My Decent Temp"), None);
            // despresso: `device.name.startsWith('MEATER')`.
            assert_eq!(find("MEATER"), Some("meater"));
            assert_eq!(find("MEATER+ 1234"), Some("meater"));
            assert_eq!(find("meater"), Some("meater"));
            assert_eq!(find("MEATE"), None);
            assert_eq!(find("Decent Scale"), None);
            assert_eq!(find(""), None);
        }

        #[test]
        fn rows_list_the_service_each_driver_opens() {
            for row in THERMOMETERS {
                let driver = ThermometerDriver::from_model(row.model).unwrap();
                assert_eq!(row.services, [driver.uuids().service]);
            }
        }
    }

    mod identify {
        use super::*;

        #[test]
        fn by_the_discovered_service() {
            let found = |services: &[&str]| {
                let owned: Vec<String> = services.iter().map(|s| (*s).to_owned()).collect();
                ThermometerDriver::identify(&owned).map(|d| d.model())
            };
            assert_eq!(found(&[decent_temp::SERVICE]), Some("decent-temp"));
            assert_eq!(
                found(&["0000180f-0000-1000-8000-00805f9b34fb", meater::SERVICE]),
                Some("meater")
            );
            assert_eq!(
                found(&["0001C155-5F7C-CE0B-3342-A58CF0DEF2D9"]),
                Some("decent-temp")
            );
        }

        #[test]
        fn without_the_service_there_is_no_driver() {
            // decaid `temperature.dart:91-97`: the connect fails.
            assert!(ThermometerDriver::identify(&[]).is_none());
            assert!(
                ThermometerDriver::identify(&["0000180f-0000-1000-8000-00805f9b34fb".to_owned()])
                    .is_none()
            );
        }

        #[test]
        fn an_unknown_model_id_has_no_driver() {
            assert!(ThermometerDriver::from_model("combustion").is_none());
            assert!(ThermometerDriver::from_model("").is_none());
        }
    }

    mod uuids {
        use super::*;

        #[test]
        fn decent_temp_has_no_battery() {
            assert_eq!(
                decent().uuids(),
                ThermometerUuids {
                    service: "0001c155-5f7c-ce0b-3342-a58cf0def2d9",
                    notify: "0002c155-5f7c-ce0b-3342-a58cf0def2d9",
                    battery: None,
                }
            );
        }

        #[test]
        fn meater_has_a_battery_on_the_same_service() {
            assert_eq!(
                meater().uuids(),
                ThermometerUuids {
                    service: "a75cc7fc-c956-488f-ac2a-2dbc08b63a04",
                    notify: "7edda774-045e-4bbf-909b-45d1991a2876",
                    battery: Some("2adb4877-68d8-4884-bd3c-d83853bf27b8"),
                }
            );
        }

        #[test]
        fn every_ble_thermometer_leads_by_one_second() {
            // pyDE1 `STOP_LAG = 1.0` (`config.py:243`), owner decision P5.
            assert_eq!(decent().stop_lead(), Duration::from_secs(1));
            assert_eq!(meater().stop_lead(), Duration::from_secs(1));
        }
    }

    mod readings {
        use super::*;

        #[test]
        fn the_first_frame_is_ready_then_a_reading() {
            let mut d = decent();
            d.start(0);
            assert_eq!(
                d.on_notify(&dt(4250), 100),
                vec![
                    ThermometerEvent::Ready {
                        info: ThermometerInfo {
                            model: "decent-temp".to_owned(),
                            name: "Decent Temp".to_owned(),
                            battery_pct: None,
                        }
                    },
                    reading(100, 42.5),
                ]
            );
            assert_eq!(d.on_notify(&dt(4300), 600), vec![reading(600, 43.0)]);
        }

        #[test]
        fn meater_reports_the_tip() {
            let mut m = meater();
            m.start(0);
            let events = m.on_notify(&mt(952), 50);
            assert_eq!(events.last(), Some(&reading(50, 60.0)));
            assert!(matches!(events[0], ThermometerEvent::Ready { .. }));
        }

        #[test]
        fn readings_outside_minus_ten_to_110_are_dropped_and_counted() {
            let mut d = decent();
            d.start(0);
            // The first frame is out of range: Ready, but no Reading.
            assert!(matches!(
                d.on_notify(&dt(-1001), 10).as_slice(),
                [ThermometerEvent::Ready { .. }]
            ));
            assert_eq!(d.on_notify(&dt(11_001), 20), vec![]);
            assert_eq!(d.on_notify(&dt(i16::MIN), 30), vec![]);
            assert_eq!(d.on_notify(&dt(i16::MAX), 40), vec![]);
            // The bounds themselves pass.
            assert_eq!(d.on_notify(&dt(-1000), 50), vec![reading(50, -10.0)]);
            assert_eq!(d.on_notify(&dt(11_000), 60), vec![reading(60, 110.0)]);
            assert_eq!(d.diagnostics().out_of_range_readings, 4);
            assert_eq!(d.diagnostics().malformed_frames, 0);
        }

        #[test]
        fn a_meater_tip_above_110_is_dropped() {
            let mut m = meater();
            // (1760 + 8) / 16 = 110.5 °C.
            assert!(
                !m.on_notify(&mt(1_760), 0)
                    .iter()
                    .any(|e| matches!(e, ThermometerEvent::Reading(_)))
            );
            assert_eq!(m.diagnostics().out_of_range_readings, 1);
        }

        #[test]
        fn an_out_of_range_reading_keeps_the_link_alive() {
            let mut d = decent();
            d.start(0);
            for t in (0..20_000).step_by(1_000) {
                d.on_notify(&dt(20_000), t);
                assert_eq!(d.on_tick(t + 500), vec![]);
            }
        }
    }

    mod link_dead {
        use super::*;

        #[test]
        fn no_first_reading_within_five_seconds() {
            let mut d = decent();
            d.start(1_000);
            assert_eq!(d.on_tick(5_999), vec![]);
            assert_eq!(
                d.on_tick(6_000),
                vec![ThermometerEvent::LinkDead {
                    reason: ThermometerLinkDeadReason::NoFirstReading
                }]
            );
            // One verdict, then silence, even with good frames.
            assert_eq!(d.on_tick(9_000), vec![]);
            assert_eq!(d.on_notify(&dt(4000), 9_100), vec![]);
        }

        #[test]
        fn a_malformed_frame_is_not_a_first_reading() {
            let mut m = meater();
            m.start(0);
            m.on_notify(&[0x10, 0x20], 1_000);
            assert_eq!(
                m.on_tick(5_000),
                vec![ThermometerEvent::LinkDead {
                    reason: ThermometerLinkDeadReason::NoFirstReading
                }]
            );
        }

        #[test]
        fn five_seconds_silent_after_readings() {
            let mut d = decent();
            d.start(0);
            d.on_notify(&dt(3000), 1_000);
            assert_eq!(d.on_tick(5_999), vec![]);
            assert_eq!(
                d.on_tick(6_000),
                vec![ThermometerEvent::LinkDead {
                    reason: ThermometerLinkDeadReason::Silent
                }]
            );
        }

        #[test]
        fn a_late_frame_reports_the_silence_and_is_not_taken() {
            let mut d = decent();
            d.start(0);
            d.on_notify(&dt(3000), 1_000);
            assert_eq!(
                d.on_notify(&dt(3100), 7_000),
                vec![ThermometerEvent::LinkDead {
                    reason: ThermometerLinkDeadReason::Silent
                }]
            );
        }

        #[test]
        fn twenty_malformed_frames_in_a_row() {
            let mut d = decent();
            d.start(0);
            d.on_notify(&dt(3000), 0);
            for i in 1..MALFORMED_LIMIT {
                assert_eq!(d.on_notify(&[0x01], u64::from(i)), vec![]);
            }
            assert_eq!(
                d.on_notify(&[], 100),
                vec![ThermometerEvent::LinkDead {
                    reason: ThermometerLinkDeadReason::Malformed
                }]
            );
            assert_eq!(d.diagnostics().malformed_frames, MALFORMED_LIMIT);
            assert_eq!(d.on_notify(&dt(3000), 101), vec![]);
        }

        #[test]
        fn a_good_frame_resets_the_malformed_run() {
            let mut m = meater();
            m.start(0);
            for round in 0..3_u64 {
                for i in 0..MALFORMED_LIMIT - 1 {
                    let t = round * 100 + u64::from(i);
                    assert_eq!(m.on_notify(&[0; 5], t), vec![]);
                }
                let events = m.on_notify(&mt(800), round * 100 + 50);
                assert!(
                    events
                        .iter()
                        .any(|e| matches!(e, ThermometerEvent::Reading(_)))
                );
            }
            assert_eq!(m.diagnostics().malformed_frames, 3 * (MALFORMED_LIMIT - 1));
        }
    }

    mod battery {
        use super::*;

        #[test]
        fn meater_battery_is_times_ten_percent() {
            let mut m = meater();
            assert_eq!(
                m.on_battery(&[0x08, 0x00]),
                vec![ThermometerEvent::Battery(80)]
            );
            assert_eq!(m.info().battery_pct, Some(80));
            assert_eq!(
                m.on_battery(&[0x0A, 0x00]),
                vec![ThermometerEvent::Battery(100)]
            );
            // Ready carries the battery once known.
            let events = m.on_notify(&mt(800), 0);
            assert!(matches!(
                &events[0],
                ThermometerEvent::Ready { info } if info.battery_pct == Some(100)
            ));
        }

        #[test]
        fn an_unreadable_battery_is_dropped_and_counted() {
            let mut m = meater();
            assert_eq!(m.on_battery(&[0x08]), vec![]);
            assert_eq!(m.on_battery(&[0x0B, 0x00]), vec![]); // 110 %
            assert_eq!(m.on_battery(&[0xFF, 0xFF]), vec![]);
            assert_eq!(m.diagnostics().unreadable_battery, 3);
            assert_eq!(m.info().battery_pct, None);
        }

        #[test]
        fn battery_never_keeps_or_ends_the_link() {
            let mut m = meater();
            m.start(0);
            for t in (0..5_000).step_by(500) {
                m.on_battery(&[0x05, 0x00]);
                m.on_battery(&[]);
                assert_eq!(m.on_tick(t), vec![]);
            }
            assert_eq!(
                m.on_tick(5_000),
                vec![ThermometerEvent::LinkDead {
                    reason: ThermometerLinkDeadReason::NoFirstReading
                }]
            );
        }

        #[test]
        fn decent_temp_has_none() {
            let mut d = decent();
            assert_eq!(d.on_battery(&[0x08, 0x00]), vec![]);
            assert_eq!(d.diagnostics(), ThermometerDiagnostics::default());
        }
    }
}
