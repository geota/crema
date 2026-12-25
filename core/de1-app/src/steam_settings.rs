//! What Settings shows of the connected DE1's steam calibration (#848): each
//! calibrated flow with its time for an amount of milk, and how many stops
//! are recorded.

use de1_domain::{CalibrationPoint, DEFAULT_FINISH_C, steam_time};
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::CremaCore;

/// One calibrated flow: "1.2 ml/s", "2 points · 142 g steams for 34 s".
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamCalibrationFlow {
    pub flow_ml_s: f32,
    /// The whole seconds the milk asked about steams for at this flow. None
    /// without an amount, or with too little milk to steam.
    pub seconds: Option<f32>,
    /// Its points, oldest first.
    pub points: Vec<CalibrationPoint>,
}

/// The connected DE1's steam calibration as Settings shows it.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamCalibrationSummary {
    /// The calibrated flows, highest first.
    pub flows: Vec<SteamCalibrationFlow>,
    /// The stops recorded, at most 500.
    pub stops: u32,
}

impl CremaCore {
    /// The connected DE1's calibrated flows, with the time `milk_g` grams
    /// steam for at each, and how many stops are recorded. Empty before its
    /// serial is read. One whose serial can't be read counts too, though its
    /// calibration and stops are never saved.
    #[must_use]
    pub fn steam_calibration_summary(&self, milk_g: Option<f32>) -> SteamCalibrationSummary {
        let Some(machine) = self.steam_milk.machine() else {
            return SteamCalibrationSummary::default();
        };
        let set = &machine.calibration;
        let seconds = |flow_ml_s| {
            let time = steam_time(milk_g?, flow_ml_s, DEFAULT_FINISH_C, set).ok()?;
            Some(time.seconds.round())
        };
        SteamCalibrationSummary {
            flows: set
                .points_by_flow()
                .into_iter()
                .rev()
                .map(|(flow_ml_s, points)| SteamCalibrationFlow {
                    flow_ml_s,
                    seconds: seconds(flow_ml_s),
                    points,
                })
                .collect(),
            stops: u32::try_from(machine.stops.len()).unwrap_or(u32::MAX),
        }
    }

    /// [`steam_calibration_summary`](Self::steam_calibration_summary) as JSON.
    #[must_use]
    pub fn steam_calibration_summary_json(&self, milk_g: Option<f32>) -> String {
        serde_json::to_string(&self.steam_calibration_summary(milk_g))
            .unwrap_or_else(|_| "{}".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use de1_domain::CalibrationSource;
    use de1_protocol::MmrRegister;

    use super::*;
    use crate::Source;

    fn state(core: &mut CremaCore, s: u8, sub: u8, at: u64) {
        let _ = core.on_notification(Source::De1State, &[s, sub], at);
    }

    /// A DE1, Idle, whose serial reads `serial`.
    fn connect(core: &mut CremaCore, serial: u32) {
        state(core, 2, 0, 0);
        let addr = MmrRegister::SerialNumber.address().to_be_bytes();
        let mut data = vec![4, addr[1], addr[2], addr[3]];
        data.extend_from_slice(&serial.to_le_bytes());
        data.resize(20, 0);
        let _ = core.on_notification(Source::De1MmrRead, &data, 0);
    }

    fn add(core: &mut CremaCore, flow_ml_s: f32, milk_g: f32, seconds: f32, at_ms: i64) {
        let source = CalibrationSource::Guided;
        core.add_steam_calibration_point(CalibrationPoint {
            flow_ml_s,
            milk_g,
            seconds,
            finish_c: 60.0,
            at_ms,
            source,
        })
        .unwrap();
    }

    #[test]
    fn each_flow_has_its_points_and_its_time() {
        let mut core = CremaCore::new();
        assert_eq!(
            core.steam_calibration_summary(Some(142.0)),
            SteamCalibrationSummary::default(),
            "nothing before the serial"
        );
        connect(&mut core, 4242);
        add(&mut core, 1.2, 150.0, 36.0, 1);
        add(&mut core, 0.8, 200.0, 68.0, 2);
        // The same flow to 0.1 ml/s.
        add(&mut core, 1.21, 200.0, 48.0, 3);

        let shown = core.steam_calibration_summary(Some(142.0));
        let rows: Vec<_> = shown
            .flows
            .iter()
            .map(|f| {
                let points: Vec<_> = f.points.iter().map(|p| p.at_ms).collect();
                (f.flow_ml_s, f.seconds, points)
            })
            .collect();
        assert_eq!(
            rows,
            [(1.2, Some(34.0), vec![1, 3]), (0.8, Some(48.0), vec![2])]
        );
        // No amount, or too little to steam: no time, the same rows.
        for milk_g in [None, Some(20.0), Some(f32::NAN)] {
            let shown = core.steam_calibration_summary(milk_g);
            assert_eq!(shown.flows.len(), 2);
            assert!(
                shown.flows.iter().all(|f| f.seconds.is_none()),
                "{milk_g:?}"
            );
        }
        // Another DE1 has its own.
        connect(&mut core, 777);
        assert_eq!(
            core.steam_calibration_summary(None),
            SteamCalibrationSummary::default()
        );
    }

    #[test]
    fn the_stops_are_the_connected_de1s_and_a_serial_of_0_counts() {
        for serial in [4242, 0] {
            let mut core = CremaCore::new();
            connect(&mut core, serial);
            add(&mut core, 1.2, 150.0, 36.0, 1);
            for i in 0..3 {
                state(&mut core, 5, 7, 1_000 + i * 60_000);
                state(&mut core, 5, 20, 21_000 + i * 60_000);
                state(&mut core, 2, 0, 25_000 + i * 60_000);
            }
            let shown = core.steam_calibration_summary(None);
            assert_eq!((shown.stops, shown.flows.len()), (3, 1), "serial {serial}");
            let json: serde_json::Value =
                serde_json::from_str(&core.steam_calibration_summary_json(Some(142.0))).unwrap();
            assert_eq!(json["stops"], 3);
            assert_eq!(json["flows"][0]["seconds"], 34.0);
        }
    }
}
