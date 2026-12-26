//! The DE1 connect sweep and the USB-charger minute check — the orchestrator
//! half of [`de1_domain::connect_sweep`], whose module docs carry the list,
//! the registers and the upstream sources.

use std::time::Duration;

use de1_domain::connect_sweep::{
    DEFAULT_ESPRESSO_WARMUP_TIMEOUT_S, DEFAULT_HOT_WATER_IDLE_TEMP_C, DEFAULT_PHASE_1_FLOW_ML_S,
    DEFAULT_PHASE_2_FLOW_ML_S, MAX_TANK_TEMP_C,
};
use de1_domain::{ConnectSweepSettings, UsbChargingMode, usb_charger_decision};
use de1_protocol::{MachineState, MmrRegister};

use crate::{CoreOutput, CremaCore, SteamHotWaterTargets, mmr_write_command, ms_to_duration};

/// Append `more` to `out`, events then commands, order kept.
fn append(out: &mut CoreOutput, more: CoreOutput) {
    out.events.extend(more.events);
    out.commands.extend(more.commands);
}

/// `value` rounded into `0..=max`, as an MMR byte value.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(crate) fn whole_degrees(value: f32, max: f32) -> u8 {
    if value.is_finite() {
        value.round().clamp(0.0, max) as u8
    } else {
        0
    }
}

/// Seconds as a whole-millisecond `Duration`: negative / non-finite read as
/// zero, and a huge persisted value (a restored backup is not range-checked)
/// clamps to the one-hour machine-timeout ceiling the FFI / wasm setters use
/// — `Duration::from_secs_f32(1e30)` used to panic here (cohort review
/// 2026-10-25, 01 P1-2).
fn secs(value: f32) -> Duration {
    de1_domain::duration::secs_clamped_whole_ms(value, de1_domain::duration::MAX_MACHINE_TIMEOUT_S)
}

impl CremaCore {
    /// Re-assert every machine setting Crema owns a preference for — run by
    /// both shells once the DE1 link is ready. One `CoreOutput` carrying, in
    /// order: USB charger (smart-charging decision), the user-presence
    /// feature flag, fan threshold, the heater tweaks (phase-1 / phase-2
    /// flow, hot-water idle temperature, espresso warm-up timeout, steam
    /// two-tap stop), the refill point, the tank-temperature threshold, the
    /// steam / hot-water packet, steam flow, flush timeout and temperature,
    /// and steam eco when on. See [`de1_domain::connect_sweep`].
    ///
    /// Also remembers the charging mode for
    /// [`usb_charger_tick`](Self::usb_charger_tick) and the tank threshold
    /// for the cold-maintenance restore.
    ///
    /// Refused while a firmware upload is in progress (one
    /// [`crate::Event::FirmwareLockoutHit`], no commands); empty on a
    /// read-only mirror.
    ///
    /// **The on-ready sweep only.** It also settles the link session the
    /// profile sync and the packet sync share (the first sweep of a link
    /// generation uploads the desired profile, see [`crate::profile_sync`],
    /// and lets the packet be written, see [`crate::packet_sync`]), so the
    /// shells call it only from the link's ready transition. Re-sending the settings at any other time
    /// (a restored backup) goes through
    /// [`reapply_machine_settings`](Self::reapply_machine_settings), which
    /// leaves the sync state alone: a re-sweep while the DE1 is down must not
    /// mark the link settled and skip the real reconnect's upload.
    pub fn connect_sweep(&mut self, settings: &ConnectSweepSettings, now_ms: u64) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("connect_sweep") {
            return out;
        }
        // Settle first, so the packet sync lets this sweep's packet through;
        // then the settings; the desired profile goes out after them, on
        // every connect (reaprime `initSettled`) — see `profile_sync`.
        let newly_settled = self.settle_link();
        let mut out = self.machine_settings_writes(settings, now_ms);
        self.profile_sync_settled(newly_settled, &mut out);
        self.gate_read_only(out)
    }

    /// The same writes as [`connect_sweep`](Self::connect_sweep) — every
    /// machine setting Crema owns a preference for — without settling the
    /// profile sync's connection: for re-sending the settings outside the
    /// link's ready transition (a restored backup). Safe while the DE1 is
    /// down: it never settles the link, so on a down link the packet is
    /// neither written nor recorded and the sync state is untouched. Refused during a firmware flash
    /// like the sweep.
    pub fn reapply_machine_settings(
        &mut self,
        settings: &ConnectSweepSettings,
        now_ms: u64,
    ) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("reapply_machine_settings") {
            return out;
        }
        let out = self.machine_settings_writes(settings, now_ms);
        self.gate_read_only(out)
    }

    /// [`reapply_machine_settings`](Self::reapply_machine_settings) from the
    /// shells' JSON snapshot, like [`connect_sweep_json`](Self::connect_sweep_json).
    pub fn reapply_machine_settings_json(
        &mut self,
        settings_json: &str,
        now_ms: u64,
    ) -> CoreOutput {
        match serde_json::from_str::<ConnectSweepSettings>(settings_json) {
            Ok(settings) => self.reapply_machine_settings(&settings, now_ms),
            Err(e) => {
                let mut out = CoreOutput::default();
                out.events.push(crate::Event::DecodeError {
                    message: format!("machine settings JSON parse failed: {e}"),
                });
                out
            }
        }
    }

    /// The sweep's writes, in order (see [`connect_sweep`](Self::connect_sweep)).
    fn machine_settings_writes(
        &mut self,
        settings: &ConnectSweepSettings,
        now_ms: u64,
    ) -> CoreOutput {
        // The steam and flush values inside the stepper ranges (F8).
        let settings = &settings.within_bounds();
        self.clock = self.clock.max(ms_to_duration(now_ms));
        let mut out = CoreOutput::default();

        self.usb_charging = settings.usb_charging;
        append(&mut out, self.usb_charger_write(settings.battery_percent));
        append(&mut out, self.set_feature_flags(1));
        append(
            &mut out,
            self.set_fan_threshold(whole_degrees(settings.fan_threshold_c, 60.0)),
        );
        // Heater tweaks, de1app `set_heater_tweaks` order.
        append(
            &mut out,
            self.set_phase_1_flow_rate(
                settings
                    .phase_1_flow_ml_s
                    .unwrap_or(DEFAULT_PHASE_1_FLOW_ML_S),
            ),
        );
        append(
            &mut out,
            self.set_phase_2_flow_rate(
                settings
                    .phase_2_flow_ml_s
                    .unwrap_or(DEFAULT_PHASE_2_FLOW_ML_S),
            ),
        );
        append(
            &mut out,
            self.set_hot_water_idle_temp(
                settings
                    .hot_water_idle_temp_c
                    .unwrap_or(DEFAULT_HOT_WATER_IDLE_TEMP_C),
            ),
        );
        append(
            &mut out,
            self.set_espresso_warmup_timeout(secs(
                settings
                    .espresso_warmup_timeout_s
                    .unwrap_or(DEFAULT_ESPRESSO_WARMUP_TIMEOUT_S),
            )),
        );
        append(
            &mut out,
            self.set_steam_two_tap_stop(u8::from(settings.steam_two_tap)),
        );
        append(
            &mut out,
            self.set_refill_threshold(settings.refill_point_mm),
        );
        let tank = whole_degrees(settings.tank_temp_c, MAX_TANK_TEMP_C);
        self.tank_temp_threshold_c = Some(tank);
        append(&mut out, self.set_tank_threshold(tank));
        // The steam / hot-water packet: every sweep writes it (the record is
        // cleared), on a settled link, once the machine leaves a flow state.
        self.store_steam_hotwater_targets(&SteamHotWaterTargets {
            steam_temp_c: settings.steam_temp_c,
            steam_timeout_s: settings.steam_timeout_s,
            hot_water_temp_c: settings.hot_water_temp_c,
            hot_water: settings.hot_water,
        });
        self.shot_settings_written = None;
        self.drive_shot_settings(&mut out, false);
        append(&mut out, self.set_steam_flow(settings.steam_flow_ml_s));
        append(
            &mut out,
            self.set_flush_timeout(secs(settings.flush_timeout_s)),
        );
        append(&mut out, self.set_flush_temp(settings.flush_temp_c));
        // Eco last: it rewrites the steam packet on top of the plain one.
        if settings.steam_eco {
            append(&mut out, self.enable_steam_eco_mode(true, now_ms));
        }
        out
    }

    /// [`connect_sweep`](Self::connect_sweep) from the shells' JSON
    /// snapshot (a camelCase [`ConnectSweepSettings`]; missing fields take
    /// its defaults). Unparseable JSON yields one
    /// [`crate::Event::DecodeError`] and no writes.
    pub fn connect_sweep_json(&mut self, settings_json: &str, now_ms: u64) -> CoreOutput {
        match serde_json::from_str::<ConnectSweepSettings>(settings_json) {
            Ok(settings) => self.connect_sweep(&settings, now_ms),
            Err(e) => {
                let mut out = CoreOutput::default();
                out.events.push(crate::Event::DecodeError {
                    message: format!("connect sweep settings JSON parse failed: {e}"),
                });
                out
            }
        }
    }

    /// The once-a-minute USB-charger check (Decenza `BatteryManager`'s 60 s
    /// `checkBattery`): re-decide from the tablet battery and re-send the
    /// result even when unchanged, because the DE1 re-enables its USB port
    /// on its own after 10 minutes, so an OFF must be reasserted every cycle
    /// (Decenza `batterymanager.cpp` `applySmartCharging`). Shells call it every
    /// [`USB_CHARGER_CHECK_INTERVAL_MS`](de1_domain::USB_CHARGER_CHECK_INTERVAL_MS)
    /// while the DE1 is connected.
    ///
    /// `mode` is the user's current setting, so a change applies at the next
    /// minute rather than the next connect.
    pub fn usb_charger_tick(
        &mut self,
        mode: UsbChargingMode,
        battery_percent: Option<u8>,
    ) -> CoreOutput {
        self.usb_charging = mode;
        let out = self.usb_charger_write(battery_percent);
        self.gate_read_only(out)
    }

    /// Decide and build the USB-charger write, updating the held latch.
    fn usb_charger_write(&mut self, battery_percent: Option<u8>) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("usb_charger_tick") {
            return out;
        }
        let asleep = self
            .last_state
            .is_some_and(|info| info.state == MachineState::Sleep);
        let (on, discharging) = usb_charger_decision(
            self.usb_charging,
            battery_percent,
            asleep,
            self.usb_discharging,
        );
        self.usb_discharging = discharging;
        mmr_write_command(MmrRegister::UsbChargerOn, u32::from(on), 4)
    }
}

#[cfg(test)]
mod tests {
    use de1_domain::{ConnectSweepSettings, UsbChargingMode};
    use de1_protocol::{MmrRegister, ShotSettings};

    use crate::{Command, CoreOutput, CremaCore, Source, WriteTarget};

    /// `(register, value)` of every MMR write, in order.
    fn mmr_writes(out: &CoreOutput) -> Vec<(MmrRegister, u32)> {
        out.commands
            .iter()
            .filter_map(|c| match c {
                Command::WriteCharacteristic {
                    target: WriteTarget::De1MmrWrite,
                    data,
                    ..
                } => {
                    let addr = u32::from_be_bytes([0, data[1], data[2], data[3]]);
                    let value = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
                    MmrRegister::from_address(addr).map(|r| (r, value))
                }
                _ => None,
            })
            .collect()
    }

    fn targets(out: &CoreOutput) -> Vec<WriteTarget> {
        out.commands
            .iter()
            .filter_map(|c| match c {
                Command::WriteCharacteristic { target, .. } => Some(*target),
                _ => None,
            })
            .collect()
    }

    fn snapshot() -> ConnectSweepSettings {
        ConnectSweepSettings {
            fan_threshold_c: 50.0,
            steam_two_tap: true,
            refill_point_mm: 7.0,
            steam_temp_c: 150.0,
            steam_timeout_s: 90.0,
            hot_water_temp_c: 80.0,
            hot_water: de1_domain::HotWaterDose {
                mode: de1_domain::HotWaterMode::Volume,
                volume_ml: 150.0,
                ..de1_domain::HotWaterDose::default()
            },
            steam_flow_ml_s: 1.2,
            flush_timeout_s: 4.0,
            flush_temp_c: 90.0,
            steam_eco: false,
            tank_temp_c: 30.0,
            phase_1_flow_ml_s: None,
            phase_2_flow_ml_s: Some(3.5),
            hot_water_idle_temp_c: None,
            espresso_warmup_timeout_s: None,
            usb_charging: UsbChargingMode::Smart,
            battery_percent: Some(40),
        }
    }

    /// A core whose DE1 reported Idle: the packet sync waits out an unknown
    /// state.
    fn idle_core() -> CremaCore {
        let mut core = CremaCore::new();
        let _ = core.on_notification(Source::De1State, &[2, 0], 0);
        // The shells' seed read: the DE1 holds `snapshot`'s steam time.
        core.steam_timeout_on_de1 = Some(90);
        core
    }

    #[test]
    fn the_sweep_asserts_every_owned_setting_in_order() {
        let mut core = idle_core();
        let out = core.connect_sweep(&snapshot(), 1_000);
        assert_eq!(
            mmr_writes(&out),
            vec![
                (MmrRegister::UsbChargerOn, 1), // 40 % <= 55 → charge
                (MmrRegister::FeatureFlags, 1),
                (MmrRegister::FanThreshold, 50),
                (MmrRegister::Phase1FlowRate, 20), // de1app default 2.0 ml/s
                (MmrRegister::Phase2FlowRate, 35),
                (MmrRegister::HotWaterIdleTemp, 990), // de1app default 99.0 °C
                (MmrRegister::HeaterUp2Timeout, 10),  // de1app default 1.0 s
                (MmrRegister::SteamTwoTapStop, 1),
                (MmrRegister::TankTempThreshold, 30),
                (MmrRegister::SteamFlow, 120),
                (MmrRegister::FlushTimeout, 40),
                (MmrRegister::FlushTemp, 900),
            ]
        );
        // The two characteristic writes sit in their de1app places.
        let t = targets(&out);
        let water = t
            .iter()
            .position(|t| *t == WriteTarget::De1WaterLevels)
            .unwrap();
        let steam = t
            .iter()
            .position(|t| *t == WriteTarget::De1ShotSettings)
            .unwrap();
        assert!(water < steam);
        assert_eq!(t.len(), 14);
        // The steam packet carries the user's dials.
        let packet = out
            .commands
            .iter()
            .find_map(|c| match c {
                Command::WriteCharacteristic {
                    target: WriteTarget::De1ShotSettings,
                    data,
                    ..
                } => ShotSettings::decode(data).ok(),
                _ => None,
            })
            .unwrap();
        assert!((packet.steam_temp_c - 150.0).abs() < 0.5);
        assert!((packet.hot_water_volume_ml - 150.0).abs() < 0.5);
        // The tank threshold is remembered for the cold-maintenance restore.
        assert_eq!(core.tank_temp_threshold_c, Some(30));
    }

    #[test]
    fn the_sweep_keeps_the_machines_steam_packet_fields() {
        // AC-F5.1: the sweep goes through `set_steam_hotwater_targets`, so
        // the flag byte and the fields Crema doesn't own survive it; the
        // hot-water timeout is Crema's.
        let mut core = idle_core();
        let machine = ShotSettings {
            steam_flags: 0x80,
            hot_water_timeout_s: 45.0,
            espresso_volume_ml: 220.0,
            group_temp_c: 88.0,
            ..ShotSettings::default()
        };
        let _ = core.on_notification(Source::De1ShotSettings, &machine.encode(), 0);
        let out = core.connect_sweep(&snapshot(), 1_000);
        let packet = out
            .commands
            .iter()
            .find_map(|c| match c {
                Command::WriteCharacteristic {
                    target: WriteTarget::De1ShotSettings | WriteTarget::De1ShotSettingsWhenIdle,
                    data,
                    ..
                } => ShotSettings::decode(data).ok(),
                _ => None,
            })
            .unwrap();
        assert_eq!(packet.steam_flags, 0x80);
        assert_eq!(packet.hot_water_timeout_s, 60.0);
        assert_eq!(packet.espresso_volume_ml, 220.0);
        assert_eq!(packet.group_temp_c, 88.0);
        assert_eq!(packet.steam_temp_c, 150.0);
        assert_eq!(packet.hot_water_volume_ml, 150.0);
    }

    /// The packets in an output, decoded.
    fn packets(out: &CoreOutput) -> Vec<ShotSettings> {
        out.commands
            .iter()
            .filter_map(|c| match c {
                Command::WriteCharacteristic {
                    target: WriteTarget::De1ShotSettings | WriteTarget::De1ShotSettingsWhenIdle,
                    data,
                    ..
                } => ShotSettings::decode(data).ok(),
                _ => None,
            })
            .collect()
    }

    fn with_dose(dose: de1_domain::HotWaterDose) -> ConnectSweepSettings {
        ConnectSweepSettings {
            hot_water: dose,
            ..snapshot()
        }
    }

    /// AC-HW9: after a drop the scale left; the reconnect's sweep writes the
    /// packet without the backstop.
    #[test]
    fn sweep_after_drop_writes_current_packet() {
        let mut core = idle_core();
        core.connect_scale("BOOKOO_SC", &[]);
        // It has reported a weight.
        core.on_notification(
            crate::Source::ScaleWeight,
            &crate::tests::bookoo_packet(1_000),
            100,
        );
        let first = core.connect_sweep(&snapshot(), 100);
        assert_eq!(packets(&first)[0].hot_water_volume_ml, 250.0);
        let _ = core.de1_link_lost();
        core.disconnect_scale();
        let _ = core.on_notification(Source::De1State, &[2, 0], 200);
        let again = core.connect_sweep(&snapshot(), 300);
        assert_eq!(packets(&again)[0].hot_water_volume_ml, 150.0);
    }

    /// AC-HW10: every connect writes, even bytes the previous generation
    /// wrote; a second sweep on the same link writes too; F5's kept fields
    /// survive.
    #[test]
    fn sweep_always_writes() {
        let mut core = idle_core();
        let machine = ShotSettings {
            steam_flags: 0x40,
            espresso_volume_ml: 220.0,
            group_temp_c: 88.0,
            ..ShotSettings::default()
        };
        let _ = core.on_notification(Source::De1ShotSettings, &machine.encode(), 50);
        let first = packets(&core.connect_sweep(&snapshot(), 100));
        assert_eq!(first.len(), 1);
        assert_eq!(
            (
                first[0].steam_flags,
                first[0].espresso_volume_ml,
                first[0].group_temp_c
            ),
            (0x40, 220.0, 88.0)
        );
        assert_eq!(
            packets(&core.connect_sweep(&snapshot(), 150)),
            first,
            "same link"
        );
        let _ = core.de1_link_lost();
        let _ = core.on_notification(Source::De1State, &[2, 0], 200);
        assert_eq!(
            packets(&core.connect_sweep(&snapshot(), 300)),
            first,
            "next link"
        );
    }

    /// AC-HW10: the sweep writes the resolved hot-water target.
    #[test]
    fn sweep_writes_hot_water_target() {
        let mut core = idle_core();
        core.set_test_profile_yield(Some(50.0));
        let ratio = de1_domain::HotWaterDose::default();
        let w = packets(&core.connect_sweep(&with_dose(ratio), 100));
        assert_eq!(
            (w[0].hot_water_volume_ml, w[0].hot_water_timeout_s),
            (150.0, 60.0)
        );
        let time = de1_domain::HotWaterDose {
            mode: de1_domain::HotWaterMode::Time,
            time_s: 45.0,
            ..ratio
        };
        let w = packets(&core.connect_sweep(&with_dose(time), 200));
        assert_eq!(
            (w[0].hot_water_volume_ml, w[0].hot_water_timeout_s),
            (0.0, 45.0)
        );
    }

    /// AC-HW10 (R1): an on-ready sweep settles first (its packet goes out),
    /// and F7's profile upload comes after every settings write.
    #[test]
    fn on_ready_order_settle_writes_then_f7() {
        let mut core = CremaCore::new_with_model(1);
        let _ = core.on_notification(Source::De1State, &[2, 0], 0);
        core.steam_timeout_on_de1 = Some(90);
        let profile = de1_domain::blank_profile(&de1_domain::BrewDefaults::default());
        let _ = core.set_desired_profile_settled(
            Some(&profile),
            &de1_domain::CupChanges::default(),
            std::time::Duration::ZERO,
        );
        let out = core.connect_sweep(&snapshot(), 100);
        let t = targets(&out);
        let packet = t
            .iter()
            .position(|t| *t == WriteTarget::De1ShotSettings)
            .expect("the sweep's packet");
        let header = t
            .iter()
            .position(|t| *t == WriteTarget::De1ProfileHeader)
            .expect("F7 uploads on the connect");
        assert!(packet < header);
        let last_setting = t
            .iter()
            .rposition(|t| {
                !matches!(
                    t,
                    WriteTarget::De1ProfileHeader | WriteTarget::De1ProfileFrame
                )
            })
            .unwrap();
        assert!(
            last_setting < header,
            "every setting before the upload: {t:?}"
        );
    }

    /// AC-HW10c (R6): a re-sweep (a restore) never settles: before the
    /// on-ready sweep it writes no packet and records nothing, and the
    /// on-ready sweep then settles, writes the packet and F7 uploads.
    #[test]
    fn resweep_never_settles() {
        let mut core = CremaCore::new_with_model(1);
        let _ = core.on_notification(Source::De1State, &[2, 0], 0);
        let profile = de1_domain::blank_profile(&de1_domain::BrewDefaults::default());
        let _ = core.set_desired_profile_settled(
            Some(&profile),
            &de1_domain::CupChanges::default(),
            std::time::Duration::ZERO,
        );
        let out = core.reapply_machine_settings(&snapshot(), 100);
        assert!(packets(&out).is_empty());
        assert!(!targets(&out).contains(&WriteTarget::De1ProfileHeader));
        assert!(!core.link.settled);
        assert!(core.shot_settings_written.is_none());
        let out = core.connect_sweep(&snapshot(), 200);
        assert!(core.link.settled);
        assert_eq!(packets(&out).len(), 1);
        assert!(targets(&out).contains(&WriteTarget::De1ProfileHeader));
        // Once settled, a re-sweep rewrites the packet.
        assert_eq!(
            packets(&core.reapply_machine_settings(&snapshot(), 300)).len(),
            1
        );
    }

    #[test]
    fn tank_threshold_is_clamped_to_45() {
        let mut core = CremaCore::new();
        let mut s = snapshot();
        s.tank_temp_c = 92.0;
        let out = core.connect_sweep(&s, 0);
        assert!(mmr_writes(&out).contains(&(MmrRegister::TankTempThreshold, 45)));
    }

    #[test]
    fn steam_eco_is_armed_by_the_sweep() {
        // Idle: in an unknown state the packet waits, eco's included.
        let mut core = idle_core();
        let mut s = snapshot();
        s.steam_eco = true;
        let _ = core.connect_sweep(&s, 0);
        // Eco engages after the idle delay and rewrites the steam packet.
        let delay = u64::try_from(de1_domain::STEAM_ECO_DELAY.as_millis()).unwrap();
        let out = core.on_tick(delay + 1_000);
        assert!(targets(&out).contains(&WriteTarget::De1ShotSettings));
        // Without it, nothing happens at that point.
        let mut core = CremaCore::new();
        let _ = core.connect_sweep(&snapshot(), 0);
        assert!(core.on_tick(delay + 1_000).commands.is_empty());
    }

    #[test]
    fn default_settings_keep_the_charger_on() {
        let mut core = CremaCore::new();
        let s = ConnectSweepSettings {
            battery_percent: Some(100),
            ..ConnectSweepSettings::default()
        };
        let out = core.connect_sweep(&s, 0);
        assert_eq!(mmr_writes(&out)[0], (MmrRegister::UsbChargerOn, 1));
        let out = core.usb_charger_tick(UsbChargingMode::default(), Some(100));
        assert_eq!(mmr_writes(&out), vec![(MmrRegister::UsbChargerOn, 1)]);
    }

    #[test]
    fn usb_charger_follows_the_smart_band_every_minute() {
        let mut core = CremaCore::new();
        let mut s = snapshot();
        s.battery_percent = Some(70);
        let out = core.connect_sweep(&s, 0);
        assert_eq!(mmr_writes(&out)[0], (MmrRegister::UsbChargerOn, 0));
        // Inside the band the "discharging" decision holds…
        let out = core.usb_charger_tick(UsbChargingMode::Smart, Some(60));
        assert_eq!(mmr_writes(&out), vec![(MmrRegister::UsbChargerOn, 0)]);
        // …until the bottom, then it charges and holds that.
        let out = core.usb_charger_tick(UsbChargingMode::Smart, Some(55));
        assert_eq!(mmr_writes(&out), vec![(MmrRegister::UsbChargerOn, 1)]);
        let out = core.usb_charger_tick(UsbChargingMode::Smart, Some(60));
        assert_eq!(mmr_writes(&out), vec![(MmrRegister::UsbChargerOn, 1)]);
        // A mode change applies at the next minute: always-on ignores the
        // battery.
        let out = core.usb_charger_tick(UsbChargingMode::AlwaysOn, Some(100));
        assert_eq!(mmr_writes(&out), vec![(MmrRegister::UsbChargerOn, 1)]);
    }

    #[test]
    fn smart_high_uses_the_sleep_floor_while_the_de1_sleeps() {
        let mut core = CremaCore::new();
        let mut s = snapshot();
        s.usb_charging = UsbChargingMode::SmartHigh;
        s.battery_percent = Some(85);
        let out = core.connect_sweep(&s, 0);
        assert_eq!(mmr_writes(&out)[0], (MmrRegister::UsbChargerOn, 1));
        let _ = core.on_notification(Source::De1State, &[0, 0], 10);
        let out = core.usb_charger_tick(UsbChargingMode::SmartHigh, Some(96));
        assert_eq!(mmr_writes(&out), vec![(MmrRegister::UsbChargerOn, 0)]);
        let out = core.usb_charger_tick(UsbChargingMode::SmartHigh, Some(85));
        assert_eq!(
            mmr_writes(&out),
            vec![(MmrRegister::UsbChargerOn, 0)],
            "asleep: the floor is 15 %"
        );
    }

    /// Cohort review 2026-10-25, 01 P1-2: a huge persisted timeout (a
    /// restored backup is not range-checked) panicked the sweep in
    /// `Duration::from_secs_f32`, and on web every connect then trapped. The
    /// reviewer's JSON triggers now clamp: the warmup timeout to the setters'
    /// one-hour ceiling (3600 s = 36000 deciseconds), the flush timeout to the
    /// Quick-Controls range (F8: 20 s = 200 deciseconds).
    #[test]
    fn huge_persisted_timeouts_clamp_like_the_setters() {
        for json in [
            r#"{"flushTimeoutS":1e30}"#,
            r#"{"espressoWarmupTimeoutS":1e30}"#,
        ] {
            let mut core = CremaCore::new();
            let out = core.connect_sweep_json(json, 1_000);
            let writes = mmr_writes(&out);
            let expected = if json.contains("flush") {
                (MmrRegister::FlushTimeout, 200)
            } else {
                (MmrRegister::HeaterUp2Timeout, 36_000)
            };
            assert!(writes.contains(&expected), "{json}: {writes:?}");
        }
        // Whole-ms rounding matches the setter: 5.1 s is 51 deciseconds, not 50.
        let mut core = CremaCore::new();
        let mut s = snapshot();
        s.flush_timeout_s = 5.1;
        s.espresso_warmup_timeout_s = Some(5.1);
        let writes = mmr_writes(&core.connect_sweep(&s, 0));
        assert!(
            writes.contains(&(MmrRegister::FlushTimeout, 51)),
            "{writes:?}"
        );
        assert!(
            writes.contains(&(MmrRegister::HeaterUp2Timeout, 51)),
            "{writes:?}"
        );
        // A non-finite flush timeout takes the default (4 s); a negative
        // warmup still reads as zero.
        s.flush_timeout_s = f32::NAN;
        s.espresso_warmup_timeout_s = Some(-4.0);
        let writes = mmr_writes(&core.connect_sweep(&s, 0));
        assert!(
            writes.contains(&(MmrRegister::FlushTimeout, 40)),
            "{writes:?}"
        );
        assert!(
            writes.contains(&(MmrRegister::HeaterUp2Timeout, 0)),
            "{writes:?}"
        );
    }

    /// F8: the sweep writes the user's steam and flush settings inside the
    /// Quick-Controls stepper ranges.
    #[test]
    fn steam_and_flush_writes_are_clamped_to_the_table() {
        let mut core = CremaCore::new();
        let mut s = snapshot();
        s.steam_flow_ml_s = 9.0;
        s.flush_timeout_s = 600.0;
        s.flush_temp_c = 20.0;
        let writes = mmr_writes(&core.connect_sweep(&s, 0));
        assert!(
            writes.contains(&(MmrRegister::SteamFlow, 300)),
            "{writes:?}"
        );
        assert!(
            writes.contains(&(MmrRegister::FlushTimeout, 200)),
            "{writes:?}"
        );
        assert!(
            writes.contains(&(MmrRegister::FlushTemp, 600)),
            "{writes:?}"
        );
        let clamped = s.within_bounds();
        assert_eq!(
            (
                clamped.steam_flow_ml_s,
                clamped.flush_timeout_s,
                clamped.flush_temp_c
            ),
            (3.0, 20.0, 60.0)
        );
        let mut low = snapshot();
        low.steam_temp_c = 120.0;
        assert_eq!(
            low.within_bounds().steam_temp_c,
            0.0,
            "1–134 °C goes out as off"
        );
    }

    #[test]
    fn a_read_only_mirror_sweeps_nothing() {
        let mut core = CremaCore::new();
        core.set_read_only(true);
        assert!(core.connect_sweep(&snapshot(), 0).commands.is_empty());
        assert!(
            core.usb_charger_tick(UsbChargingMode::Smart, Some(10))
                .commands
                .is_empty()
        );
    }

    #[test]
    fn a_restored_out_of_range_refill_point_is_clamped_on_the_connect_sweep() {
        let mut core = CremaCore::new();
        let settings = ConnectSweepSettings {
            refill_point_mm: 200.0,
            ..snapshot()
        };
        let out = core.connect_sweep(&settings, 1_000);
        let refill = out
            .commands
            .iter()
            .find_map(|c| match c {
                Command::WriteCharacteristic {
                    target: WriteTarget::De1WaterLevels,
                    data,
                    ..
                } => de1_protocol::WaterLevels::decode(data).ok(),
                _ => None,
            })
            .expect("a WaterLevels write")
            .refill_threshold_mm;
        assert!((refill - 70.0).abs() < 0.01, "{refill}");
    }
}
