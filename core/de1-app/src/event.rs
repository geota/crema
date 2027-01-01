//! FFI value types: the input discriminator [`Source`], the observed [`Event`]s
//! and [`Command`]s the core emits, and the [`CoreOutput`] envelope.

use de1_domain::idle_sleep::IdleSleepBlock;
use de1_domain::{
    DescaleBoiler, MaintenanceFailure, MaintenancePhase, ShotDisposition, ShotPhase,
    SteamClogReason, StopReason, WaterSessionKind,
};
use de1_protocol::{CalCommand, CalTarget, MachineState, MmrRegister, SubState};
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use de1_scale::AutoStopSetting;

use de1_grinder::{
    GrindSession, GrinderInfo, GrinderLinkDeadReason, GrinderPreset, GrinderReading, GrinderWrite,
    GrinderWriteError,
};

use crate::error::AppError;

/// Which BLE characteristic an incoming notification came from.
///
/// The shell maps each subscribed characteristic UUID to a `Source` before
/// calling [`CremaCore::on_notification`](crate::CremaCore::on_notification).
/// `#[non_exhaustive]`: more sources (water level, …) arrive in later increments.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Source {
    /// The DE1 machine state / substate characteristic (`cuuid_0E`).
    De1State,
    /// The DE1 shot-telemetry characteristic (`cuuid_0D`).
    De1ShotSample,
    /// The connected scale's weight notification.
    ScaleWeight,
    /// The connected scale's *command* characteristic notification — the
    /// channel commands are written to, which on the Bookoo (`ff12`) also
    /// notifies: the scale pushes its serial / settings responses back on it.
    ScaleCommand,
    /// The DE1 water-tank level characteristic (`cuuid_11`).
    De1WaterLevels,
    /// The DE1 version characteristic (`cuuid_01`) — BLE + firmware versions.
    De1Version,
    /// The DE1 `ReadFromMMR` characteristic (`cuuid_05`) — the memory-mapped
    /// register window answers a read request with a notification here.
    De1MmrRead,
    /// The DE1 `Calibration` characteristic (`cuuid_12`) — sensor calibration
    /// reads (current vs. factory) answer here.
    De1Calibration,
    /// The DE1 `ShotSettings` characteristic (`cuuid_0B`) — steam, hot-water,
    /// and group-temp settings. The firmware notifies on this characteristic
    /// whenever the settings change (either from the on-machine UI or from a
    /// host Write), and a connect-time Read seeds the initial snapshot.
    /// Matches reaprime's `transport.shotSettings` notify stream + the
    /// legacy de1app's `de1_read_hotwater` (`bluetooth.tcl:1707`).
    De1ShotSettings,
    /// **DORMANT (snoop-verified 2026-05-21).** The DE1 `HeaderWrite`
    /// characteristic (`cuuid_0F`) is nominally R/W per the BLE
    /// protocol, but the legacy de1app never Reads it and the
    /// firmware returns all-zero bytes when asked. The Crema BLE shell
    /// no longer triggers a Read of this characteristic (dropped in commit
    /// `49f0803`), so this `Source` arm is never dispatched and
    /// [`Event::ProfileHeaderRead`] is never emitted.
    ///
    /// Kept in the enum for forward-compat: if a future firmware exposes
    /// the loaded-profile buffer on the Read side, the wiring is one
    /// `device.readCharacteristic` call away. `#[non_exhaustive]` makes the
    /// variant additive; removing it later would be a breaking ABI change
    /// for any out-of-workspace consumer.
    De1ProfileHeader,
    /// The DE1 `FrameWrite` characteristic (`cuuid_10`) echo — during a
    /// profile upload the DE1 echoes each frame write back as a
    /// write-response / notification, carrying the same 8-byte payload it
    /// received. The orchestrator's ack matcher reads byte 0 (`FrameToWrite`)
    /// to confirm each frame applied.
    De1FrameAck,
    /// The shell's confirmation that a profile `HeaderWrite` (`cuuid_0F`)
    /// write succeeded. Like [`De1FrameAck`](Self::De1FrameAck) this is
    /// synthesised by the shell from the bytes it just wrote (the DE1 sends
    /// only an ATT write response); the core requires it before any frame
    /// ack, so a header write that failed fails the upload instead of
    /// leaving the DE1 with the previous profile's frame count under the new
    /// frames (reaprime awaits the header write the same way,
    /// `unified_de1.profile.dart`).
    De1HeaderAck,
    /// The connected scale's on-scale button characteristic — today only the
    /// Skale II's `EF82` (`ScaleUuids::button_notify`). The shell subscribes
    /// when the core reports the characteristic and forwards presses here;
    /// the core decodes them via `Scale::parse_button` into
    /// [`Event::ScaleButtonPressed`] and maps them to an action
    /// ([`Event::ScaleButtonAction`]). A Decent Scale's presses arrive on
    /// [`Source::ScaleWeight`] instead.
    ScaleButton,
    /// The connected grinder's notify characteristic
    /// (`de1_grinder::GrinderUuids::notify`; the Motto 80's TX).
    GrinderNotify,
    /// The dose scale's weight notification (#664): the second scale, which
    /// weighs the beans and has no say in the shot.
    DoseScaleWeight,
    /// The dose scale's command characteristic notification (as
    /// [`ScaleCommand`](Self::ScaleCommand), for the dose slot).
    DoseScaleCommand,
    /// The dose scale's button characteristic (as
    /// [`ScaleButton`](Self::ScaleButton), for the dose slot).
    DoseScaleButton,
    /// The Bengle's high-resolution sample (`0xA013`): only its wired milk
    /// probe is used (#852).
    De1BengleSample,
    /// The connected milk thermometer's notify characteristic
    /// (`de1_thermometer::ThermometerUuids::notify`).
    ThermometerNotify,
    /// Its battery characteristic, read or notified
    /// (`de1_thermometer::ThermometerUuids::battery`, MEATER).
    ThermometerBattery,
    /// The connected scale's battery level, as the shell read it
    /// (`ScaleUuids::battery_read`; the Skale II and the Eureka Precisa).
    ScaleBattery,
    /// The dose scale's (as [`ScaleBattery`](Self::ScaleBattery)).
    DoseScaleBattery,
}

impl Source {
    /// Whether the DE1 sent it. An ack isn't: a shell makes it from its own
    /// write's result.
    pub(crate) fn is_from_de1(self) -> bool {
        matches!(
            self,
            Self::De1State
                | Self::De1ShotSample
                | Self::De1WaterLevels
                | Self::De1Version
                | Self::De1MmrRead
                | Self::De1Calibration
                | Self::De1ShotSettings
                | Self::De1ProfileHeader
                | Self::De1BengleSample
        )
    }
}

/// Something the core observed that the UI may want to react to.
///
/// Serialized adjacently tagged — a JSON event reads `{"type":"ShotStarted"}`
/// or `{"type":"Telemetry","content":{"elapsed":…}}`.
///
/// Numeric fields stay as flat scalars (`u32`, `f32`) so they cross the FFI
/// boundary as plain numbers — `Duration` does not transmit through typeshare
/// to TS / Kotlin. The unit each scalar carries is documented in its
/// doc-comment.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content")]
#[non_exhaustive]
pub enum Event {
    /// The DE1's machine state or substate changed.
    MachineStateChanged {
        /// New top-level machine state.
        state: MachineState,
        /// New substate within `state`.
        substate: SubState,
    },
    /// The machine fault the shells should surface changed — entering an
    /// `Error*` substate (`message` = the readable copy from
    /// [`SubState::error_message`]) or leaving it (`message: None`).
    ///
    /// The core decides this rather than each shell mapping the substate,
    /// because one fault is not trustworthy on sight: `ErrorNoAc` (217, "the
    /// front power switch is off") is reported spuriously for a few seconds
    /// while a DE1 wakes or heats. It is surfaced only on firmware ≥ 1337 and
    /// only once the episode has persisted for 6 s, latched until the
    /// substate leaves it (Decenza `98215217`, `b8d625ba`). Every other fault
    /// is surfaced immediately. Edge-triggered: one event per change, never
    /// one per notification — so a webhook keyed on it fires once per episode.
    MachineErrorChanged {
        /// Top-level machine state at the change.
        state: MachineState,
        /// Substate at the change (the fault itself while `message` is set).
        substate: SubState,
        /// Readable fault text, or `None` once the fault has cleared.
        message: Option<String>,
    },
    /// A maintenance cycle (Descale / Clean / AirPurge) the core is
    /// following moved on — see [`MaintenancePhase`]. Edge-triggered: one
    /// event per change of phase, step, cycle, or whole second remaining.
    ///
    /// The descale fields come from the DE1's fixed 720 s step schedule
    /// (Decenza `b1ceab8c`, [`de1_domain::DESCALE_SCHEDULE`]); they are `0`
    /// for Clean / AirPurge and outside a descale step.
    ///
    /// `cold_workaround` is `true` when the core loaded the 1 °C maintenance
    /// profile because old firmware (< 1356, or unknown) drops a cold
    /// request. The DE1 then holds that profile, not the user's: the shell
    /// must forget any "already loaded" profile cache, and once the cycle is
    /// over re-upload its active profile.
    MaintenanceProgress {
        /// The maintenance state being run.
        state: MachineState,
        /// Where the cycle stands.
        phase: MaintenancePhase,
        /// Descale step, 1-based (`1..=step_count`); `0` when not in a step.
        step_index: u8,
        /// Number of descale steps (5); `0` for Clean / AirPurge.
        step_count: u8,
        /// Descale fraction done, `0.0..=0.999` (`1.0` only on `Finished`).
        progress: f32,
        /// Whole seconds left in the descale cycle.
        seconds_remaining: u32,
        /// Descale pass, from 1 (`0` when not descaling).
        cycle: u8,
        /// The 1 °C cold-maintenance profile was loaded for this cycle.
        cold_workaround: bool,
        /// Why the cycle never started; set only on
        /// [`MaintenancePhase::Failed`].
        failure: Option<MaintenanceFailure>,
    },
    /// Whether the steam boiler is cool enough to descale changed, or the
    /// minutes until it is. The descale confirm shows it
    /// ([`de1_domain::ConfirmQuestion::StartDescale`]); unknown until the
    /// first one on a link.
    DescaleBoilerChanged {
        /// Where the boiler stands.
        boiler: DescaleBoiler,
    },
    /// A scheduled wake or sleep came due ([`CremaCore::schedule_tick`](crate::CremaCore::schedule_tick)).
    /// For the shells' logs; the write, if any, follows.
    ScheduleDue {
        /// Which.
        action: de1_domain::wake_schedule::ScheduleAction,
    },
    /// A scheduled wake woke the sleeping machine (an Idle write).
    ScheduleWoke,
    /// A scheduled sleep put the idle machine to sleep (a Sleep write).
    ScheduleSlept,
    /// A wake nobody watches went out (a schedule occurrence or a headless
    /// window's unattended wake): it sleeps after `cap_min` minutes unused
    /// when "Sleep after" is Never (X36). A shell that can lose its process
    /// while the machine heats keeps that promise outside it (B1-4: an
    /// alarm that starts a sleep window).
    UnattendedWake {
        /// The cap, minutes ([`de1_domain::idle_sleep::UNATTENDED_SLEEP_CAP_MIN`]).
        cap_min: u32,
    },
    /// A Wake someone tapped ([`CremaCore::request_wake`](crate::CremaCore::request_wake))
    /// ran out with the DE1 still not awake. Show `message`; a hub tells its
    /// remotes too, one of which may have asked.
    WakeExpired {
        /// The sentence to show.
        message: String,
    },
    /// Whether a Wake someone tapped is under way changed: from the tap,
    /// also while it waits for the link or a profile upload, until the DE1
    /// is awake, it runs out ([`WakeExpired`](Self::WakeExpired)) or
    /// something replaces it. The Wake button says "Waking…" meanwhile, and
    /// still takes a tap.
    WakePending {
        /// One is.
        pending: bool,
    },
    /// The idle-sleep timer ("Sleep after") sent Sleep — see
    /// [`de1_domain::idle_sleep`]. Once per countdown: a Sleep is never
    /// retried. The shells log it; the Sleep report that follows raises the
    /// screensaver like any sleep the user didn't ask for.
    IdleSleepRequested,
    /// The idle-sleep timer has expired but can't send Sleep yet; it retries
    /// on every tick. Edge-triggered: once per reason, not once per tick.
    IdleSleepBlocked {
        /// Why it can't send.
        reason: IdleSleepBlock,
        /// The machine state at the time, when known.
        state: Option<MachineState>,
    },
    /// An espresso shot began.
    ShotStarted,
    /// The shot moved to a new phase.
    ShotPhaseChanged {
        /// The phase now in effect.
        phase: ShotPhase,
    },
    /// The DE1 advanced to a new profile frame.
    ShotFrameChanged {
        /// Zero-based frame index.
        frame: u8,
    },
    /// A telemetry sample arrived from the DE1.
    Telemetry {
        /// Milliseconds since the shot began; `0` if no shot is in progress.
        elapsed: u32,
        /// Group pressure, bar.
        group_pressure: f32,
        /// Group flow, ml/s.
        group_flow: f32,
        /// Group-head temperature, °C.
        head_temp: f32,
        /// Mix temperature, °C — the DE1's blended "group" water temperature.
        mix_temp: f32,
        /// Steam-heater temperature, °C.
        steam_temp: f32,
        /// Running shot volume dispensed so far, ml — integrated from the
        /// telemetry flow stream against the DE1's `sample_time` ticks
        /// (BLE-jitter-immune when the line-frequency is known, host-clock
        /// fallback otherwise). Resets to 0 on every `ShotStarted` and
        /// `WaterSessionStarted`.
        dispensed_volume: f32,
        /// Target group-head temperature, °C — the heater setpoint for the
        /// active frame. Legacy "Goal temperature" curve on the live shot
        /// chart (`de1_de1.tcl:540` maps `goal_temperature ← SetHeadTemp`).
        set_head_temp: f32,
        /// Target group pressure, bar — the pump pressure setpoint for the
        /// active frame. Legacy "Goal pressure" curve.
        set_group_pressure: f32,
        /// Target group flow, ml/s — the pump flow setpoint for the active
        /// frame. Legacy "Goal flow" curve.
        set_group_flow: f32,
        /// Puck resistance — `group_pressure / group_flow²`, the
        /// de1app/DSx derived "resistance" metric (the R4 read-path).
        /// `None` when group flow is too low to divide by meaningfully —
        /// the near-zero-flow region produces noisy spikes that have no
        /// useful interpretation. Units are `bar / (ml/s)²`. Surfaced on
        /// the event itself so every shell consumes the same value
        /// (previously each shell duplicated the formula + threshold).
        resistance: Option<f32>,
        /// Scale-derived puck resistance — `group_pressure /
        /// weight_flow²` where `weight_flow` is the scale's mass-flow
        /// rate (g/s). The truer extraction signal during the pour
        /// because it measures what exits the puck into the cup, not
        /// what the pump pushes in. `None` when no scale is paired (no
        /// estimate yet), when the scale's flow is below the resistance
        /// floor, or when any input is non-finite. Units: `bar / (g/s)²`.
        /// The chart prefers this over [`Self::resistance`] per-sample
        /// (with the DE1-flow value as fallback when this is `None`)
        /// so shots with and without a scale render coherently. The
        /// legacy de1app TCL computes the same metric — see
        /// `de1plus/gui.tcl:3414-3416`.
        resistance_weight: Option<f32>,
        /// The cup weight estimated from the DE1's flow, grams
        /// ([`de1_domain::flow_weight`]): the water that reached the puck less
        /// what the puck and group keep. Only during a shot no scale speaks
        /// for (none connected, or none has reported), seen from its start
        /// and with a dose; `None` otherwise. **An estimate, never a scale
        /// weight**: shells show it marked as one ("36 g est.").
        estimated_weight: Option<f32>,
        /// The water this sample adds to the filter / descale counters, ml —
        /// the volume integrator's increment (gap-capped at
        /// `MAX_COUNTED_GAP_S`), only in the states that count
        /// (`counts_toward_water`: espresso and hot water). `None` otherwise.
        /// The shells add it to their persisted litre total; the counting
        /// rule lives here.
        counted_ml: Option<f32>,
    },
    /// A weight reading arrived from the scale, smoothed by the flow estimator.
    ScaleReading {
        /// Robust current weight, grams.
        weight: f32,
        /// Robust mass-flow rate, grams per second — the core's own estimate
        /// from the weight series, available for every supported scale.
        flow: f32,
        /// The scale's own native mass-flow rate, grams per second, when the
        /// scale reports one (the Bookoo does); `None` otherwise. Distinct
        /// from the core-computed `flow` — surfaced as raw data.
        device_flow: Option<f32>,
        /// The scale's own built-in-timer reading, milliseconds, when the
        /// scale reports one (the Bookoo does); `None` otherwise.
        device_timer: Option<u32>,
        /// The scale's live beeper-volume setting `0..=5`, when the scale
        /// echoes its settings in the weight notification (the Bookoo does);
        /// `None` otherwise. Lets a settings control display the real value.
        device_volume: Option<u8>,
        /// The scale's live auto-standby timeout, minutes, when the scale
        /// echoes its settings (the Bookoo does); `None` otherwise.
        device_standby: Option<u8>,
        /// The scale's live battery charge percentage, when the scale reports
        /// it (the Bookoo does); `None` otherwise.
        device_battery: Option<u8>,
        /// Whether the scale's flow smoothing is on, when the scale echoes its
        /// settings in the weight notification (the Bookoo does); `None`
        /// otherwise. Lets a settings toggle reflect the real on/off state.
        device_flow_smoothing: Option<bool>,
        /// The scale's live auto-stop mode id (`0` = Flow-Stop, `1` =
        /// Cup-Removal), when the scale echoes its settings in the weight
        /// notification (the Bookoo does); `None` otherwise. Lets a settings
        /// selector reflect the real current mode.
        device_auto_stop: Option<u8>,
        /// The reading less the active vessel's zero (#669), grams: what's in
        /// the vessel. `None` with no vessel on, or with it off the scale.
        /// `weight` stays as it was.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        net: Option<f32>,
    },
    /// The DE1 reported its water-tank level.
    WaterLevel {
        /// Current tank water DEPTH, mm: the raw sensor reading plus the
        /// +5 mm sensor offset (`de1_domain::water_tank_depth_mm`, applied
        /// once, in core), slosh-smoothed. Pass it to `water_tank_ml` /
        /// `water_tank_percent` as-is; never add the offset again.
        level: f32,
        /// The machine's refill threshold in RAW sensor mm, as on the wire; a
        /// refill is wanted when the raw level is at or below it. Convert it
        /// with `water_tank_depth_mm` before comparing it with `level`.
        refill_threshold: f32,
    },
    /// The tank dropped to the user's low-water threshold (default 110 ml,
    /// `0` = off; `CremaCore::set_water_warn_ml`). Once per dip: re-armed by
    /// a refill 55 ml above the threshold, a threshold change, or a new link.
    /// The shell shows the warning in the user's tank unit.
    WaterLow {
        /// The tank DEPTH, mm, as in [`Event::WaterLevel`].
        level: f32,
        /// The tank volume, ml.
        ml: f32,
    },
    /// Auto-stop decided the shot should end. The accompanying [`Command`]
    /// carries the actual stop write.
    StopTriggered {
        /// Why the shot was stopped.
        reason: StopReason,
    },
    /// The auto-stop watcher (re)composed its targets — what will end this
    /// shot automatically. Emitted when arming and again whenever a mid-shot
    /// refresh changes the picture (a scale registering late, a toggle), so
    /// the shells' event logs show exactly what stop-at-weight is armed
    /// with. Issue #15's failures were silent precisely because arming state
    /// was invisible.
    /// What will end the next (or current) shot — the core's own projection,
    /// emitted whenever it changes.
    ///
    /// Between shots this is the *prospective* picture: what would arm if a
    /// shot started right now. From flow start it is the live armed picture.
    /// [`armed`](Self::StopTargetsArmed::armed) says which.
    ///
    /// Shells must render THIS rather than re-deriving the answer from their
    /// own copy of the inputs. The demotion rule is shared
    /// ([`de1_domain::volume_stop_arms`]), but the inputs were not: a shell
    /// evaluating it over its own active-profile yield can disagree with the
    /// core evaluating it over its own target, and did — the Brew
    /// card showed a confident 36 g target while the core had armed nothing
    /// at all (geota/crema#56).
    ///
    /// All three fields `None` is a meaningful, deliberately-emitted state:
    /// *nothing* will stop this shot.
    ///
    /// The variant keeps its historical name for wire compatibility with
    /// mirrored peers; it reports projections as well as armings.
    StopTargetsArmed {
        /// SAW target, grams; `None` = the weight leg is not armed.
        weight: Option<f32>,
        /// SAV target, ml; `None` = the volume leg is not armed
        /// (demoted behind a scale, or unset).
        volume: Option<f32>,
        /// Max shot time, seconds; `None` = no time cap.
        max_time: Option<f32>,
        /// `true` while an espresso flows with at least one leg live (its
        /// `AutoStop` exists from first flow, legs or not); `false` before
        /// first flow, between shots, and while no leg is live.
        armed: bool,
        /// The weight target that WOULD apply, regardless of whether it can
        /// fire. Lets a shell keep showing the row the user configured, greyed
        /// with a reason, rather than silently dropping it.
        weight_configured: Option<f32>,
        /// Why [`weight`] is not armed despite [`weight_configured`] being set
        /// — `"no-scale"`, `"scale-silent"`, `"began-unseen"`, `"untared-cup"`,
        /// `"scale-lost"`, `"scale-rezeroed"`, `"scale-disturbed"` or
        /// `"scale-not-tared"`. `None` when the leg is armed, nothing is
        /// configured, or the user turned the stop off (a choice, not an
        /// impediment).
        weight_blocked: Option<String>,
        /// The note to show for [`weight_blocked`], the same on both shells.
        weight_blocked_note: Option<String>,
    },
    /// A commanded stop has not been honoured — the machine is still in the
    /// shot — so the stop write is being re-commanded (issue #15: one lost
    /// or stalled BLE write must not let the shot pour past its target).
    StopRetried {
        /// The leg's reason, or `None` for the user's Stop.
        reason: Option<StopReason>,
        /// 1-based retry attempt.
        attempt: u32,
    },
    /// The machine hasn't honoured a stop after five retries, or an outage
    /// left the core unsure the flow is the one it owed a stop to. The shell
    /// alerts the user with `message`. Once per episode.
    StopNotHonoured {
        /// What to tell the user.
        message: String,
    },
    /// The espresso shot finished.
    ShotCompleted {
        /// Total shot duration, milliseconds.
        duration: u32,
        /// Number of telemetry samples recorded.
        sample_count: u32,
        /// Peak group pressure observed across every Telemetry sample of the
        /// shot, bar. `None` when no telemetry arrived. Computed once at the
        /// core boundary — previously each shell re-iterated the buffered
        /// series for it.
        peak_pressure: Option<f32>,
        /// Peak group-head temperature observed across every Telemetry
        /// sample of the shot, °C. `None` when no telemetry arrived.
        peak_temp: Option<f32>,
        /// Peak scale weight observed across every ScaleReading of the shot,
        /// grams. `None` when no scale was paired (no readings arrived), or
        /// the shot began before the app saw it (its readings include the cup).
        peak_weight: Option<f32>,
        /// The final scale weight observed before the shot ended, grams —
        /// the "shot yield". `None` when no scale was paired (no readings
        /// arrived), or the shot began before the app saw it.
        final_weight: Option<f32>,
        /// The flow-estimated cup weight at the shot's end, grams, when no
        /// scale weighed it (`final_weight` is `None`): an estimate, never the
        /// yield. `serde(default)` so an older core's stream still decodes.
        #[serde(default)]
        estimated_weight: Option<f32>,
        /// What the shell should do with this shot — record it, discard it
        /// as an aborted pull (behind an undo), or skip it entirely as a
        /// cleaning run. Classified at the core boundary
        /// ([`de1_domain::shot_disposition`]) from the duration, the final
        /// weight, the live stop-at-weight target at completion, and the
        /// active profile's beverage type (latched from
        /// profile uploads / [`set_active_profile`]
        /// (crate::CremaCore::set_active_profile)). `serde(default)`
        /// (= `Record`) so a version-skewed consumer parsing an older
        /// core's event stream still decodes.
        #[serde(default)]
        disposition: ShotDisposition,
        /// True when a weight/volume/max-time stop target was armed for
        /// this shot, yet the app never triggered its own auto-stop — the
        /// DE1's own profile frame timing ended the pour on its own instead
        /// (e.g. a Quick Controls yield bump past what the profile's frames
        /// can physically produce in their configured duration). `false`
        /// for an ordinary on-target stop AND for a shot with no target
        /// armed at all (nothing was expected to fire). `serde(default)` (=
        /// `false`) so a version-skewed consumer parsing an older core's
        /// event stream still decodes.
        #[serde(default)]
        ended_without_triggering_stop: bool,
        /// The native identity of the ordered recipe-capture handoff this
        /// completion queued — an attributed shot, or an unowned one queued
        /// behind earlier handoffs — which the shell must name to take it.
        /// `None` when it queued none: the ordinary `take_stored_shot` path
        /// applies and no recipe context may be kept for it.
        /// `serde(default)` so an older core's stream still decodes.
        #[serde(default)]
        recipe_capture: Option<u32>,
    },
    /// A hot-water or flush session began (the DE1 entered the `HotWater` or
    /// `HotWaterRinse` state).
    WaterSessionStarted {
        /// Whether this is a hot-water pour or a flush.
        kind: WaterSessionKind,
    },
    /// A hot-water or flush session finished.
    WaterSessionCompleted {
        /// Whether this was a hot-water pour or a flush.
        kind: WaterSessionKind,
        /// Total session duration, milliseconds.
        duration: u32,
    },
    /// A steam session began (the DE1 entered the `Steam` state).
    SteamSessionStarted,
    /// A steam session finished.
    SteamSessionCompleted {
        /// Total session duration, milliseconds: the whole `Steam` state.
        duration: u32,
        /// Time steam flowed, milliseconds: only the `Steaming` and `Pouring`
        /// substates count (`de1_domain::steam_is_flowing`).
        steaming_duration: u32,
        /// Number of steam telemetry samples recorded.
        sample_count: u32,
    },
    /// The just-finished steam session's telemetry suggests a clogged steam
    /// wand. Accompanies the [`Event::SteamSessionCompleted`] for the session.
    SteamClogSuspected {
        /// Which threshold the steam telemetry tripped.
        reason: SteamClogReason,
    },
    /// Steam time from milk weight (#847): the Steam card's "from milk
    /// weight" state changed (a weigh, a computed or set time, a status).
    /// A remote shows the hub's from its snapshot.
    SteamFromMilk {
        view: crate::steam_milk::SteamMilkView,
    },
    /// The steam calibration or its stop records changed: the shell saves
    /// [`CremaCore::steam_calibration_json`](crate::CremaCore::steam_calibration_json)
    /// (device-local, never in a backup).
    SteamCalibrationChanged,
    /// A steam session ended (A11, #847): its stop, for the Done card's
    /// "Use 24 s for 128 g as a calibration point?".
    SteamStopRecorded { record: de1_domain::SteamStopRecord },
    /// The milk probe changed: its reading, the target, or where its steam
    /// stop stands (milk-probes spec §3.5, #852).
    MilkProbe {
        view: crate::milk_probe::MilkProbeView,
    },
    /// What the milk probe measured for the steam that ended at `at_ms`
    /// ([`SteamStopRecord::at_ms`](de1_domain::SteamStopRecord::at_ms)), ten
    /// seconds after it stopped. Already filed on that stop.
    MilkProbeRecorded {
        #[typeshare(serialized_as = "I64")]
        at_ms: i64,
        record: de1_domain::MilkProbeRecord,
    },
    /// A thermometer's learned lead changed: the shell replaces its saved
    /// [`CremaCore::milk_lead_json`](crate::CremaCore::milk_lead_json) as one
    /// document (device-local, never in a backup).
    MilkLeadChanged,
    /// The connected milk thermometer answered: its first valid reading.
    ThermometerReady {
        info: de1_thermometer::ThermometerInfo,
    },
    /// The thermometer link looks dead. The shell drops the link and
    /// reconnects (a fresh driver); steam stops on its timer.
    ThermometerLinkDead {
        /// The shell's id for it, as it connected it: one queued from a
        /// thermometer since replaced is not the new one's (#1095).
        device_id: String,
        reason: de1_thermometer::ThermometerLinkDeadReason,
    },
    /// Steam eco mode engaged or disengaged. When it changes, an accompanying
    /// [`Command`] rewrites the DE1's steam target temperature.
    SteamEcoModeChanged {
        /// `true` when the steam target dropped to the lower eco temperature.
        eco: bool,
    },
    /// The connected scale stopped reporting weight — no reading has arrived
    /// for roughly a second. Emitted once per stale episode; a fresh reading
    /// re-arms it.
    ScaleStale,
    /// The scale link looks dead: no sign of life 6 s after the last frame,
    /// or after connect for a scale that never reported, or three scale
    /// writes in a row failed with no reading in between. Emitted once until
    /// a reading arrives, even across a reconnect, so a scale that never
    /// reports isn't torn down every 6 s. The shell drops the link at the transport (not a user disconnect)
    /// so its reconnect loop recovers it, but only while its link still
    /// claims ready.
    ScaleLinkDead {
        /// Which rule tripped.
        reason: ScaleLinkDeadReason,
    },
    /// The dose scale's weight (#664), at most 5 Hz for the UI: the live
    /// grams and whether they are steady. Never in shot telemetry.
    DoseScaleReading {
        /// Grams.
        weight: f32,
        /// Steady for a second (`dose_follow::DOSE_STEADY_MS`).
        steady: bool,
        /// The dose scale's last reported battery charge, percent, when it
        /// reports one; `None` otherwise (the Devices card's level).
        battery: Option<u8>,
        /// The reading less the active vessel's zero (#669), grams. `None`
        /// with no vessel on.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        net: Option<f32>,
        /// Grams per second, while a recipe run under way weighs on this
        /// scale (#877); `None` otherwise. The runner's flow, as
        /// `ScaleReading`'s is on the cup scale.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        flow: Option<f32>,
        /// The scale's live beeper volume, as `ScaleReading`'s.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device_volume: Option<u8>,
        /// The scale's live auto-standby, minutes, as `ScaleReading`'s.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device_standby: Option<u8>,
    },
    /// The vessel on a scale changed (#669): recognised, picked, put back,
    /// gone, or one that matches nothing went on.
    VesselChanged {
        scale: de1_domain::ScaleRole,
        /// The active container; `None` when cleared or unrecognised.
        container_id: Option<String>,
        source: crate::vessel::VesselSource,
        /// Other containers the reading also matched, for the chip.
        others: Vec<String>,
    },
    /// What a scale's net weight means changed, or its value moved (#669).
    MeasureChanged { measure: crate::vessel::MeasureView },
    /// The dose scale captured a dose for this cup (#664): it is already
    /// the cup's dose reading in the core, so the shell redraws from
    /// `ResolvedCup` and writes nothing.
    FollowDose {
        /// The captured dose, grams.
        dose_g: f32,
    },
    /// The dose follow's view changed (#664).
    DoseFollowChanged {
        /// Where it is now.
        follow: crate::dose_follow::DoseFollowView,
    },
    /// The dose scale stopped reporting (as [`ScaleStale`](Self::ScaleStale),
    /// for the dose slot).
    DoseScaleStale,
    /// The dose scale's link looks dead (as
    /// [`ScaleLinkDead`](Self::ScaleLinkDead), for the dose slot): the shell
    /// drops it at the transport and its reconnect loop recovers it.
    DoseScaleLinkDead {
        /// Which rule tripped.
        reason: ScaleLinkDeadReason,
    },
    /// A button on the dose scale was pressed (the activity log); what it
    /// did follows as [`ScaleButtonAction`](Self::ScaleButtonAction) with
    /// role `Dose`.
    DoseScaleButtonPressed {
        /// The raw button byte the scale reported.
        button: u8,
    },
    /// The connected grinder answered: its first valid reading after the
    /// handshake (a [`GrinderReading`](Self::GrinderReading) follows).
    GrinderReady {
        /// What the grinder has said about itself so far.
        info: GrinderInfo,
    },
    /// A reading from the connected grinder (the Motto 80 sends five a
    /// second).
    GrinderReading {
        /// The decoded reading.
        reading: GrinderReading,
    },
    /// The grinder reported its firmware or serial after it was ready.
    GrinderInfoChanged {
        /// Everything it has said about itself.
        info: GrinderInfo,
    },
    /// The grinder link looks dead. The shell drops the link and reconnects
    /// (a reconnect builds a new driver and handshakes again).
    GrinderLinkDead {
        /// Which rule tripped.
        reason: GrinderLinkDeadReason,
    },
    /// Crema can't use this grinder: its firmware is too old. The shell drops
    /// the link and does not retry; the user updates it in the vendor's app.
    GrinderUnsupported {
        /// The firmware it reported, for display.
        firmware: String,
        /// The oldest firmware that works, for display.
        minimum: String,
    },
    /// The grinder accepted a setting write (its reply echoed the value).
    /// Readings show the change; this event changes none.
    GrinderWriteDone {
        /// What was written.
        write: GrinderWrite,
    },
    /// The grinder rejected a setting write. The link stays up.
    GrinderWriteFailed {
        /// What was sent.
        write: GrinderWrite,
        /// Why the grinder said no.
        error: GrinderWriteError,
        /// Both as a person reads them, for a log line or a notice:
        /// "The grinder refused the grinding speed (900 rpm): it can't take
        /// a change right now".
        message: String,
    },
    /// What the connected grinder accepts changed: its firmware was
    /// confirmed (at `GrinderReady` or `GrinderInfoChanged`), which fills
    /// `commands`; its session stopped (`GrinderUnsupported`,
    /// `GrinderLinkDead`), or this core became a read-only mirror, which
    /// empties them. Replaces what `grinder_capabilities` said at identify.
    GrinderCapabilitiesChanged {
        /// What it reports and accepts now.
        capabilities: de1_grinder::GrinderCapabilities,
    },
    /// The grinder's stored presets, read once per connection.
    GrinderPresets {
        /// The presets that decoded, in the grinder's order.
        presets: Vec<GrinderPreset>,
    },
    /// Grinder settings sync (grind-by-weight GW2, A16): a bag pick's
    /// settings are on their way to the grinder, were applied, failed, or
    /// were dropped. Brew's grind chip shows `message` verbatim, with Undo
    /// (`grinder_apply_undo`) when `can_undo`.
    GrinderApply {
        /// The apply's state.
        apply: crate::grinder::GrinderApplyView,
    },
    /// Follow mode changed (SPEC grinder-ble §5): what Brew's Grind cell
    /// shows — following, paused, stale, the "Use ‹grinder›" chip.
    GrinderFollowChanged {
        /// Follow mode now.
        follow: crate::grinder::GrinderFollowView,
    },
    /// Following: set Brew's grind to `grind`, the grinder's steady dial
    /// value (§5.2). Sent when it differs from Brew's grind; again if Brew's
    /// grind drifts from it (the collar wins over a typed value, §5.4).
    FollowGrind {
        /// The grind as text ("480").
        grind: String,
        /// Say so: a reconnect changed Brew's grind ("Grind 500 μm from your
        /// Motto 80").
        announce: bool,
    },
    /// A grind or purge on the connected grinder finished (or was cut off by
    /// a drop). The core also keeps the last 20 (`CremaCore::recent_grinds`).
    GrindCompleted {
        /// The completed run.
        session: GrindSession,
    },
    /// The untared-cup guard latched a virtual zero: a heavy reading right
    /// after first flow held still, so it was a cup landing after the tare —
    /// every later reading this shot is netted against it and stop-at-weight
    /// keeps working, exactly as if the tare had caught it. The shell should
    /// surface an informational notice.
    SawAutoZeroed {
        /// The latched cup baseline, grams.
        offset_g: f32,
    },
    /// Stop-at-weight was suppressed for the rest of this shot: within the
    /// first seconds of flow the scale showed an implausibly heavy reading —
    /// the cup was placed after the tare (or never tared), so every reading
    /// carries the cup's mass and the weight stop would fire nonsensically
    /// (Decenza `weightprocessor.cpp:242-253`) — and the reading never held
    /// still long enough to latch a virtual zero ([`Event::SawAutoZeroed`]).
    /// Volume / max-time stops still bound the shot. The shell should
    /// surface this as a warning.
    SawSuppressedUntaredCup {
        /// The offending reading, grams.
        weight_g: f32,
    },
    /// A manual tare arrived while a shot was pouring and was refused.
    ///
    /// Zeroing the scale mid-extraction destroys the weight curve and, far
    /// worse, leaves stop-at-weight chasing a target it can no longer reach —
    /// the shot runs away. The request is dropped rather than obeyed, and this
    /// event tells the user why their tap did nothing (geota/crema#50).
    ///
    /// Only the MANUAL entry point is guarded. The automatic tare at shot
    /// start goes through the shared command helper and is unaffected.
    TareRefusedMidShot,
    /// A manual tare arrived while hot water was pouring and was refused
    /// (#1120): it would reset the weight the pour is measured by, and the
    /// DE1 could pour more than was asked for. The automatic tare at the
    /// pour's start is unaffected.
    TareRefusedHotWater,
    /// The scale's timer did not follow Crema's timer commands this shot
    /// (#654): a Bookoo ignores a reset while its timer runs, and a Mini
    /// outside Timer mode ignores them all. Diagnostic only; the shells log
    /// it. Emitted at most once per stage per shot, never on a read-only
    /// mirror or for a shot first seen mid-pour.
    ScaleTimerUnresponsive {
        /// Which check failed.
        stage: ScaleTimerStage,
    },
    /// What became of a tare on the cup scale, or that the scale's reading
    /// stopped moving where a live one would move, or moves again.
    /// Diagnostic only; the shells log `line` as it is.
    ScaleTrail {
        /// The line ("Tare landed after 480 ms (scale 0.0 g)").
        line: String,
    },
    /// The user pressed a button on the scale itself (today only the
    /// Skale II's button characteristic). Surfaced for the shells to log or
    /// map to an action; de1app likewise subscribes and logs the press
    /// (`bluetooth.tcl:2825-2828`) without hard-wiring a behaviour.
    ScaleButtonPressed {
        /// The raw button byte the scale reported.
        button: u8,
    },
    /// What a press of the scale's own button did (`scale-buttons.md`): the
    /// mapped action and its outcome, after the debounce. Never on a
    /// read-only mirror; a hub relays `message` to its remotes as an `event`
    /// frame for their pill.
    ScaleButtonAction {
        /// The pressed scale's role.
        role: de1_domain::ScaleRole,
        /// `1` = circle / O, `2` = square / [].
        button: u8,
        /// A long press (only when the scale's layout verifies them).
        long: bool,
        /// The action the map gave the press.
        action: de1_domain::ButtonAction,
        /// What happened.
        outcome: crate::scale_buttons::ButtonOutcome,
        /// The pill's sentence ("Tared", "The DE1 is asleep", "Square does
        /// nothing yet"); `None` when the press shows nothing (a stored
        /// Nothing).
        message: Option<String>,
    },
    /// The connected scale reported its dynamic configuration on its command
    /// characteristic (the Bookoo's `ff12` channel).
    ///
    /// The scale answers a serial query (`0x0a`, also echoed after every
    /// anti-mistouch write) with the `anti_mistouch` state plus its `serial`
    /// and `firmware_version`; it answers a settings query (`0x0f`) with the
    /// `active_mode` index and `enabled_modes` bitmask. Any one notification
    /// carries only one response type, so the fields the other response would
    /// fill are `None` — the shell folds in whichever fields are present and
    /// keeps its last value for the rest, the two-way pattern the Bookoo's
    /// weight-stream settings already use.
    ScaleConfig {
        /// Which scale said it. One scale's reply never says anything about
        /// the other.
        role: de1_domain::ScaleRole,
        /// The scale's live anti-mistouch state — `Some` only for a `03 0c`
        /// serial response, `None` for a `03 0e` settings response.
        anti_mistouch: Option<bool>,
        /// The scale's active display-mode index (`0` = Flow-Rate, `1` =
        /// Timer, `2` = Auto, `5` = single weight on a Bookoo Mini; an id of
        /// `ScaleCapabilities::modes`) — `Some` only for a `03 0e` settings
        /// response.
        active_mode: Option<u8>,
        /// The scale's enabled-modes bitmask, as it sends it (a Bookoo Mini's
        /// single weight, id `5`, is bit 3) — `Some` only for a `03 0e` settings response.
        enabled_modes: Option<u8>,
        /// The scale's serial number — `Some` only for a `03 0c` serial
        /// response.
        serial: Option<String>,
        /// The scale's firmware version, formatted for display (e.g.
        /// `"1.4.1"`) — `Some` only for a `03 0c` serial response. The scale's
        /// codec formats it, so no scale-specific encoding reaches the shells.
        firmware: Option<String>,
        /// How the scale powers on, an id of `ScaleCapabilities::power_on` —
        /// `Some` only for a reply that says it (a Bookoo Mini's `03 27`).
        #[serde(default)]
        power_on: Option<u8>,
        /// The ids of the `ScaleCapabilities::offered_modes` that are on —
        /// `Some` only for a `03 0e` settings response of a scale with that
        /// setting (a Bookoo Ultra from 4.0.5).
        #[serde(default)]
        offered_modes: Option<Vec<u8>>,
        /// The auto-stop condition of each of `ScaleCapabilities::auto_stop_targets`
        /// — `Some` only for a reply that says them (a Bookoo Ultra's
        /// `03 10`, from 4.0.5).
        #[serde(default)]
        auto_stop_for: Option<Vec<AutoStopSetting>>,
    },
    /// The DE1 reported its firmware version (the `Version` characteristic).
    /// Carries the **BLE-block** identity — the primary firmware identity per
    /// the legacy `de1_version_string` (`vars.tcl:3867`). The CPU/FW block is
    /// often all-zero on real DE1s and is not surfaced here; `firmware_string`
    /// appends its values only when the FW block carries a distinct, non-zero
    /// `Sha`.
    Firmware {
        /// The BLE-firmware release number.
        release: f32,
        /// The BLE-firmware commits-since-release count.
        commits: u16,
        /// The BLE-firmware API version.
        api_version: u8,
        /// A human-readable firmware label, e.g. `"v1.0.142 (API 4)"`.
        firmware_string: String,
    },
    /// A DE1 memory-mapped register was read back. Emitted when a
    /// `ReadFromMMR` reply decodes to a register Crema models; one event per
    /// register the reply carries.
    MmrValue {
        /// Which register this value is for.
        register: MmrRegister,
        /// The register's raw 32-bit value, little-endian. Some registers are
        /// scaled (e.g. `CalibrationFlowMultiplier` is `int(1000 ×
        /// multiplier)`); the raw word is surfaced and the reader scales it.
        value: u32,
    },
    /// A DE1 sensor calibration value was read back from the `Calibration`
    /// characteristic — only a reply with `WriteKey == 0`, never an echo of
    /// our own read / write request (Decenza `7fed369d`).
    Calibration {
        /// Which sensor the calibration applies to.
        target: CalTarget,
        /// The command the reply answers: [`CalCommand::ReadFactory`] is the
        /// factory slot, anything else the current (in-use) one (de1app
        /// `calibration_ble_received`).
        command: CalCommand,
        /// The `DE1ReportedVal` field — carries nothing on a value reply
        /// (de1app, decaid and Decenza all ignore it); kept for diagnostics.
        de1_reported: f32,
        /// The machine's stored calibration value (`MeasuredVal`) — the one
        /// every reference app reads.
        measured: f32,
    },
    /// A calibration write or factory reset was refused — by the core's
    /// guards before anything reached the wire, or by the DE1's own error
    /// reply ([`CalibrationRefusal::FirmwareRejected`](crate::CalibrationRefusal::FirmwareRejected)).
    /// See [`calibration_guard`](crate::calibration_guard).
    CalibrationRefused {
        /// The sensor the refused request targeted; `None` for the
        /// firmware's error reply, which does not say.
        target: Option<CalTarget>,
        /// Why it was refused.
        reason: crate::CalibrationRefusal,
    },
    /// An accepted shot start moved on (see [`shot_start`](crate::shot_start));
    /// a shell shows "starting" until [`Event::ShotStartEnded`].
    ShotStartProgress {
        /// Where it stands.
        phase: crate::StartPhase,
    },
    /// The shot start is over: started, failed, cancelled or stood down for a
    /// group-head start.
    ShotStartEnded {
        /// How.
        end: crate::StartEnd,
        /// The sentence to tell the user, when there is one.
        message: Option<String>,
    },
    /// The app's steam, hot water or flush request went out, and the machine
    /// didn't report that flow within [`FLOW_ENTRY_TIMEOUT`](crate::FLOW_ENTRY_TIMEOUT)
    /// (it may only start flows from its group head, or the request was
    /// lost). A shell shows `message`, with a Try again when `retry`.
    /// Espresso reports this as
    /// [`StartEnd::NotEntered`](crate::StartEnd::NotEntered) instead.
    FlowNotEntered {
        /// The flow that was requested.
        state: MachineState,
        /// The sentence to show.
        message: String,
        /// Whether a Try again may send the same request again. False for a
        /// recipe's machine Start (§3.7): its retry is the runner's Start,
        /// through the core's admission, never a bare machine request.
        retry: bool,
    },
    /// On a machine that may be waiting for its group-head press (anything
    /// but a known `AppStart`), the user's flow request (Espresso included)
    /// hasn't begun after [`FLOW_ENTRY_TIMEOUT`](crate::FLOW_ENTRY_TIMEOUT):
    /// a quiet, optional hint to show once (`de1_domain::start_hint`), with no
    /// Try again (#808, #811). The wait goes on.
    StartHint {
        /// The flow that was requested.
        state: MachineState,
        /// The sentence to show.
        message: String,
    },
    /// On a machine that may be waiting for its group-head press, the user's
    /// steam, hot water or flush request didn't begin within
    /// [`GROUP_HEAD_PRESS_WAIT`](crate::GROUP_HEAD_PRESS_WAIT) (#808): the
    /// wait ends quietly, and its machine-write hold with it. Nothing failed,
    /// so nothing to show or try again. Espresso reports this as
    /// [`StartEnd::NotPressed`](crate::StartEnd::NotPressed).
    GroupHeadNotPressed {
        /// The flow that was requested.
        state: MachineState,
    },
    /// The hot water after a shot (#864) shows differently now, in the run's
    /// view, a ready recipe's or the setting's row: read them again.
    WaterFollowChanged,
    /// Whether the app may start a flow changed: the DE1's `GhcInfo` read
    /// landed, or a reset forgot it ([`StartPolicy::Unknown`](de1_domain::StartPolicy::Unknown)).
    /// The shells draw the press prompt in place of Start unless it is
    /// [`StartPolicy::AppStart`](de1_domain::StartPolicy::AppStart). Never
    /// emitted by a read-only mirror.
    StartPolicyChanged {
        /// The policy now.
        policy: de1_domain::StartPolicy,
    },
    /// A non-blocking notice for an accepted start (no scale for a shot that
    /// stops on weight: the weight stop is off).
    StartNotice {
        /// The notice.
        notice: crate::StartNoticeLine,
    },
    /// A shot started at the group head skipped steps only an app start runs:
    /// the ones that applied (no scale for a weight stop, the pre-shot flush, a
    /// profile upload still pending). A non-blocking banner; it never stops the
    /// shot.
    GroupHeadStartUnchecked {
        /// One line per skipped check.
        notices: Vec<crate::StartNoticeLine>,
    },
    /// A machine state request the user made is waiting out the firmware's
    /// profile-download guard (a profile upload in flight, or the 500 ms after
    /// it — see [`machine_requests`](crate::machine_requests)); it goes out on
    /// its own, or is dropped ([`Event::MachineRequestDropped`]). A shell
    /// shows a small non-blocking "waiting" note.
    MachineRequestHeld {
        /// The requested state.
        state: MachineState,
    },
    /// A request the user made, held through the profile-download guard,
    /// was dropped instead of sent: the machine left the state it was in (a
    /// shot started at the group head), a maintenance cycle is no longer
    /// allowed, or the profile took too long to load. Tell the user; nothing
    /// was written.
    MachineRequestDropped {
        /// The requested state.
        state: MachineState,
        /// Why.
        reason: crate::MachineRequestDrop,
    },
    /// The DE1 started the hot water after a shot late, after the user had
    /// ended it, and Crema stopped it (#864).
    CancelledWaterStopped {
        /// What to tell the user.
        message: String,
    },
    /// How far ahead of the DE1's first report of the shot's end it
    /// acknowledged Crema's own stop, in milliseconds; zero or less, it
    /// didn't come first (#864). Once a shot, for the log.
    ShotStopTimed {
        /// The stop's lead over the report.
        ahead_ms: i32,
    },
    /// A machine state request was refused before anything was written: a
    /// maintenance cycle needs the machine in Idle or Sleep.
    MachineRequestRefused {
        /// The requested state.
        state: MachineState,
        /// Why.
        reason: crate::MachineRequestRefusal,
    },
    /// Tick the core (`on_tick`) at this time — the shell's clock, the one it
    /// passes to `on_tick`, in ms. The earliest deadline the core is waiting
    /// for changed; the shell keeps one one-shot timer, replaced by each
    /// hint. It isn't cancelled on a DE1 disconnect or in the background: a
    /// deadline such as a silent scale's dead timeout outlives both (#706),
    /// and a stray wake is one extra tick.
    WakeAt {
        /// When to tick, ms.
        at_ms: f64,
    },
    /// A write was refused because a firmware upload is locking out other
    /// writes. v1 carries the lockout guard as a stub
    /// ([`firmware_locks_writes`](crate::CremaCore::firmware_locks_writes))
    /// that always returns `false`; v2 will return `true` for the
    /// `Erase..Verifying` phases of a firmware upload. The event names the
    /// refused method so the shell can show a transient toast.
    FirmwareLockoutHit {
        /// Name of the [`CremaCore`](crate::CremaCore) method that was
        /// refused — e.g. `"set_refill_threshold"`.
        method: String,
    },
    /// **DORMANT — see [`Source::De1ProfileHeader`].** This
    /// event would carry the DE1's reported `ShotHeader` if the firmware
    /// supported reading the loaded-profile buffer on `cuuid_0F`. It does
    /// not (snoop-verified 2026-05-21), so the BLE shell no longer triggers
    /// the Read and this variant is never emitted in the current code path.
    ///
    /// Kept for forward-compat — the decode path
    /// ([`CremaCore::handle_profile_header_read`](crate::CremaCore)) and
    /// every consumer (UI, tests) remain in place; flipping the BLE shell
    /// back to issuing a Read is one line in `web/src/lib/ble/de1.ts`.
    ProfileHeaderRead {
        /// Total number of frames in the loaded profile.
        frame_count: u8,
        /// How many leading frames count as preinfusion.
        preinfuse_frame_count: u8,
        /// Minimum pressure allowed in flow-priority frames, bar.
        minimum_pressure: f32,
        /// Maximum flow allowed in pressure-priority frames, ml/s.
        maximum_flow: f32,
    },
    /// The DE1's steam + hot-water + group-temp `ShotSettings` were read,
    /// either at connect-time or in response to a setting change. Mirrors
    /// the legacy de1app's `de1_read_hotwater` flow (`bluetooth.tcl:1707`)
    /// and reaprime's `shotSettings` notify stream.
    ShotSettingsRead {
        /// Target steam temperature, °C.
        steam_temp: f32,
        /// Steam timeout, seconds.
        steam_timeout: f32,
        /// Target hot-water temperature, °C.
        hot_water_temp: f32,
        /// Hot-water volume, ml.
        hot_water_volume: f32,
        /// Hot-water timeout, seconds.
        hot_water_timeout: f32,
        /// Espresso target volume, ml.
        espresso_volume: f32,
        /// Espresso group target temperature, °C.
        group_temp: f32,
    },
    /// The time to ready changed (#671): while the DE1 heats after a wake,
    /// when it should be ready. Emitted when its coarse words, its status or
    /// its countdown's rate change, never per sample. A remote ignores its own read-only core's (which
    /// never runs the tracker) and shows the hub's from its snapshot.
    TimeToReady {
        /// The view; [`de1_domain::time_to_ready_copy`] gives its words.
        view: de1_domain::TimeToReadyView,
    },
    /// A warm-up was learned: the shell saves
    /// [`CremaCore::warmup_model_json`](crate::CremaCore::warmup_model_json)
    /// (device-local, never in a backup).
    WarmupModelChanged,
    /// This cup changed (#659): a value was set or cleared, a reading came,
    /// the cup ended or an Undo restored it. The shell saves
    /// [`CremaCore::cup_json`](crate::CremaCore::cup_json) (persisted until
    /// the cup ends) and reads the next cup again.
    CupChanged,
    /// This cup's one-off changes ended (#659, settings-layering §2.4): a
    /// kept shot, Save, Reset or a profile change. `ended` is what cleared,
    /// for the reset line, Save and
    /// [`CremaCore::undo_cup_end`](crate::CremaCore::undo_cup_end).
    CupEnded {
        /// Why it ended.
        reason: de1_domain::CupEndReason,
        /// The changes it cleared.
        ended: de1_domain::CupChanges,
        /// The hand brew's typed dose it cleared, grams (#1215).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        brew_g: Option<f32>,
        /// The recipe's Steam steps it cleared, for a pick's line
        /// (`CupClearedInput::steam`).
        #[typeshare(serialized_as = "Option<Json>")]
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        steam: Vec<de1_domain::SavedSteam>,
    },
    /// The resolved hot-water target changed (the dose, the target yield a
    /// ratio applies to, or whether a scale is operational). The shells
    /// render the hot-water readout, chips and mode card from it; its wire
    /// fields equal the packet the core writes. A remote ignores its own
    /// read-only core's and shows the hub's.
    HotWaterTarget {
        /// The target.
        target: de1_domain::HotWaterTarget,
    },
    /// A cuuid_0B notification differed from the packet Crema wrote this link
    /// generation (another client, or the firmware). The first one is
    /// restored on the next write; a second is left alone, so Crema can't
    /// loop against firmware that normalises a field.
    ShotSettingsForeignChange {
        /// Crema will restore its packet.
        restored: bool,
    },
    /// A profile upload has begun. Carries the frame counts the orchestrator
    /// expects acks for (the header ack, then frames + extensions + tail).
    ProfileUploadStarted {
        /// Title of the profile being uploaded — propagated for the
        /// shell's UI ("Uploading <title>…") and for the active-profile
        /// tracking that pairs with this event.
        title: String,
        /// Number of normal frames the profile has.
        frame_count: u8,
        /// Number of extension frames (one per step that has a limiter).
        extension_frame_count: u8,
        /// This upload's number, unique for the core's lifetime (kept across
        /// [`reset`](crate::CremaCore::reset)). The shell records it with
        /// the upload's writes and passes it back to
        /// [`profile_write_failed`](crate::CremaCore::profile_write_failed)
        /// and `on_profile_write_ack`, so a late report or ack cannot reach a
        /// newer upload. A wasm bridge that rebuilds its core after a panic
        /// starts again at 1: the web shell then supersedes every open batch.
        upload_id: u32,
    },
    /// An upload is waiting for the DE1's machine model before it writes
    /// anything: the model picks the frame encoding (classic DE1 or Bengle
    /// BLE v2), so no upload goes out on a guess. The core has asked for the
    /// MachineModel register; the upload starts when the reply lands
    /// ([`ProfileUploadStarted`](Self::ProfileUploadStarted)) or fails with
    /// [`ProfileUploadFailure::MachineModelUnknown`] after
    /// [`MACHINE_MODEL_WAIT`](crate::MACHINE_MODEL_WAIT).
    ProfileUploadWaitingForModel {
        /// Title of the profile waiting to upload.
        title: String,
    },
    /// One profile frame was acknowledged by the DE1.
    ProfileUploadProgress {
        /// The step index just acknowledged. For an extension-frame ack
        /// this is the step the extension extends (raw `FrameToWrite` byte
        /// minus 32); for the tail it equals `frame_count`.
        frame: u8,
        /// Whether the just-acked write was an extension frame.
        extension: bool,
        /// Total number of acks the upload expects
        /// (`frame_count + extension_count + 1`).
        total_acks: u16,
        /// Number of acks received so far, including this one.
        acks_received: u16,
    },
    /// The whole profile uploaded successfully — every expected ack
    /// arrived in order. Carries the title for the shell's
    /// active-profile bookkeeping.
    ProfileUploadCompleted {
        /// Title of the profile that finished uploading.
        title: String,
    },
    /// The profile upload failed. The core has discarded its in-progress
    /// state.
    ///
    /// Once the header was dispatched, what the DE1 holds is **unknown**:
    /// frames are indexed slot writes with no commit step, so an interrupted
    /// upload can leave the new header's frame count over a mix of new and
    /// old frames (Decenza `aa8232e6`). The core's profile sync retries a
    /// failed sync upload on its backoff and puts the desired profile back
    /// after any other failed upload, once the machine is idle (see
    /// [`ProfileSyncWarning`](Self::ProfileSyncWarning)).
    ProfileUploadFailed {
        /// Why the upload failed.
        reason: ProfileUploadFailure,
    },
    /// The flow-calibration state changed (#674): a write sent or confirmed,
    /// a batch applied, a change found outside Crema, a user action. Persist
    /// [`flow_calibration_json`](crate::CremaCore::flow_calibration_json)
    /// and refresh [`flow_cal_view`](crate::CremaCore::flow_cal_view).
    FlowCalibrationChanged,
    /// The core prepared a recipe's Shot step (`recipes-unified.md` §3.6):
    /// the step's profile is now the desired one. The shell writes `stored`
    /// to its selection store verbatim: it stays the one writer of the
    /// profile key, and the core decides the value.
    StoreSelection {
        /// The profile key (the step's profile) and the recipe key (the
        /// run's recipe).
        stored: de1_domain::StoredBrewSelection,
    },
    /// A profile-sync upload landed: the DE1 now holds the effective profile
    /// with this fingerprint (the shell's desired one, unless it changed
    /// meanwhile — the newer one follows). A shot start waits for its own.
    ProfileSyncHolds {
        /// The fingerprint of the profile the DE1 now holds.
        fingerprint: String,
    },
    /// The profile sync's one non-blocking warning: `active` when a sync
    /// upload failed and retries are running (3 s, 10 s, then every 30 s);
    /// cleared (`active: false`) by the next success or a disconnect.
    /// Raised once per streak of failures (reaprime `onUploadError`).
    ProfileSyncWarning {
        /// Whether the warning is raised.
        active: bool,
    },
    /// An incoming notification could not be decoded.
    DecodeError {
        /// Human-readable description of the failure.
        message: String,
    },
    /// The DE1 reported a substate byte this build doesn't know. The report
    /// was still applied, with [`SubState::Unknown`]; this is a diagnostic,
    /// once per byte value.
    UnknownMachineByte {
        /// The raw byte.
        byte: u8,
    },
}

/// Which check [`Event::ScaleTimerUnresponsive`] reports.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ScaleTimerStage {
    /// The first reading at least 1 s after the shot-start reset, before
    /// the timer was started, still showed a non-zero timer. Nothing more
    /// was sent.
    AfterReset,
    /// The first reading at least 1 s after the shot's timer start showed
    /// the timer not running (at 0, or not past its value at the start).
    /// Crema sent stop, reset and start once more.
    AfterStart,
}

/// Why [`Event::ScaleLinkDead`] fired.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ScaleLinkDeadReason {
    /// No sign of life for 6 s: the stale timeout plus the 5 s grace.
    Silent,
    /// Three scale writes in a row failed with no reading in between.
    WritesFailing,
}

/// Why a profile upload failed.
///
/// `#[non_exhaustive]` so additional categories (e.g. a firmware-side
/// "shot in progress" rejection signalled through some future cuuid_10
/// packet) can be added without breaking the FFI surface.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "details")]
#[non_exhaustive]
pub enum ProfileUploadFailure {
    /// The profile had no steps.
    Empty,
    /// The profile had more than 20 steps (the DE1 frame limit).
    TooManySteps {
        /// How many steps the rejected profile had.
        count: u32,
    },
    /// A frame ack arrived for a frame number the orchestrator did not
    /// expect — either out-of-order or for a step the profile does not have.
    UnexpectedAck {
        /// The `FrameToWrite` byte the core expected next, raw (`≥ 32` for
        /// an expected extension ack, `== frame_count` for the tail).
        expected: u8,
        /// The `FrameToWrite` byte the ack actually carried.
        got: u8,
    },
    /// A frame ack arrived before the shell confirmed the header write, or
    /// the header confirmation never arrived within
    /// [`PROFILE_UPLOAD_ACK_TIMEOUT`](crate::PROFILE_UPLOAD_ACK_TIMEOUT).
    /// The header write failed, so the DE1 may hold the previous profile's
    /// frame count.
    HeaderNotAcked,
    /// No ack arrived within
    /// [`PROFILE_UPLOAD_ACK_TIMEOUT`](crate::PROFILE_UPLOAD_ACK_TIMEOUT) of
    /// the most recent ack (or upload start, for the first ack).
    AckTimeout {
        /// The `FrameToWrite` byte the core was waiting for when the
        /// timeout fired.
        awaiting: u8,
    },
    /// The shell called
    /// [`cancel_profile_upload`](crate::CremaCore::cancel_profile_upload)
    /// mid-upload, or a new upload superseded this one.
    Aborted,
    /// A profile write of this upload did not reach the DE1 (the shell
    /// reported it through
    /// [`profile_write_failed`](crate::CremaCore::profile_write_failed)).
    /// The shell stops the upload's remaining writes.
    WriteFailed,
    /// The machine model never arrived within
    /// [`MACHINE_MODEL_WAIT`](crate::MACHINE_MODEL_WAIT), so the frame
    /// encoding (classic DE1 or Bengle) is unknown and nothing was written.
    MachineModelUnknown,
    /// An unexpected [`AppError`] variant — the bridge couldn't classify it.
    /// The `message` carries the `AppError`'s `Display` output so the shell
    /// can surface it in a toast / log without losing the underlying cause.
    ///
    /// Previously such variants were silently coerced to
    /// [`ProfileUploadFailure::Empty`], misclassifying real failures.
    Internal {
        /// Human-readable `Display` of the underlying error.
        message: String,
    },
}

impl From<AppError> for ProfileUploadFailure {
    /// Classify an upload [`AppError`] into the shell-facing failure reason.
    /// Shared by both bridges (wasm + uniffi) so their mappings can't drift
    /// (issue 15 / F27).
    fn from(err: AppError) -> ProfileUploadFailure {
        match err {
            AppError::ProfileUpload(de1_domain::DomainError::NoSteps) => {
                ProfileUploadFailure::Empty
            }
            AppError::ProfileUpload(de1_domain::DomainError::TooManySteps { count }) => {
                ProfileUploadFailure::TooManySteps {
                    count: u32::try_from(count).unwrap_or(u32::MAX),
                }
            }
            // Any other `DomainError` or `AppError` shouldn't reach this path;
            // surface its `Display` rather than silently coercing to `Empty`.
            e => ProfileUploadFailure::Internal {
                message: e.to_string(),
            },
        }
    }
}

/// A writable DE1 GATT characteristic. The shell maps this to a UUID.
///
/// `#[non_exhaustive]`: profile-upload targets arrive later.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum WriteTarget {
    /// The DE1 `RequestedState` characteristic (`cuuid_02`).
    De1RequestedState,
    /// The DE1 steam / hot-water `ShotSettings` characteristic (`cuuid_0B`).
    De1ShotSettings,
    /// The same characteristic (`cuuid_0B`), for a packet that changes the
    /// steam timeout (#847). The core builds one only while the DE1 is
    /// `Idle`; the shell writes it only if, when it reaches the head of the
    /// queue, its last `MachineStateChanged` is still `Idle` on the same
    /// connection (the profile writes' guard, for this packet), and reports
    /// the outcome to `shot_settings_write_result`. A queued timeout change
    /// never reaches a DE1 that started steaming.
    De1ShotSettingsWhenIdle,
    /// The DE1 `ReadFromMMR` characteristic (`cuuid_05`) — an MMR read request
    /// is *written* here; the DE1 answers on the same characteristic's notify.
    De1MmrRequest,
    /// The DE1 `WriteToMMR` characteristic (`cuuid_06`) — an MMR write packet
    /// is sent here. Sibling of [`De1MmrRequest`] on the read side; the two
    /// use distinct UUIDs even though they share a packet layout.
    De1MmrWrite,
    /// The DE1 `Calibration` characteristic (`cuuid_12`) — a calibration read
    /// request is *written* here; the DE1 answers on the same characteristic.
    De1Calibration,
    /// The DE1 `WaterLevels` characteristic (`cuuid_11`) — the same
    /// characteristic the DE1 notifies tank level on; a 4-byte
    /// `WaterLevels` packet is *written* here to set the refill threshold.
    De1WaterLevels,
    /// The DE1 `HeaderWrite` characteristic (`cuuid_0F`) — the 5-byte
    /// `ShotHeader` packet is *written* here at the start of a profile
    /// upload.
    De1ProfileHeader,
    /// The DE1 `FrameWrite` characteristic (`cuuid_10`) — each 8-byte
    /// frame packet (normal frames, extension frames, and the tail) is
    /// *written* here in upload order during a profile upload. The DE1
    /// echoes each write back as a `Source::De1FrameAck` notification.
    De1ProfileFrame,
    /// The DE1 `FWMapRequest` characteristic (`cuuid_09` / `A009`) — erase
    /// and verify requests during a firmware flash
    /// ([`FlashAction::Write`](crate::firmware_flash::FlashAction::Write));
    /// the DE1 answers on the same characteristic's notify / read. Never
    /// emitted in a [`CoreOutput`].
    De1FwMapRequest,
}

/// A BLE write the shell should perform on the core's behalf.
///
/// The core owns the protocol, so a command carries the exact bytes; the shell
/// only needs a characteristic-UUID map, no protocol logic.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content")]
#[non_exhaustive]
pub enum Command {
    /// Write `data` to a DE1 GATT characteristic.
    WriteCharacteristic {
        /// Which characteristic to write.
        target: WriteTarget,
        /// The bytes to write.
        data: Vec<u8>,
        /// The core's name for this one write, where it matters which one it
        /// was; the shell hands it back.
        ///
        /// - On a requested-state write: the core only prepared it (a wake, a
        ///   sleep, the water after a shot). This write, and no other of its
        ///   output, goes out only if
        ///   [`CremaCore::accept_request`](crate::CremaCore::accept_request)
        ///   accepts the token just before it, and is never sent twice (only
        ///   for a shell that turned on
        ///   [`CremaCore::set_transport_admission`](crate::CremaCore::set_transport_admission)).
        /// - On a [`WriteTarget::De1ShotSettingsWhenIdle`] write: its outcome
        ///   is reported with it. It is `packet-N`, and N grows with each: the
        ///   packet with the higher N is the newer one, whatever order the
        ///   outputs are applied in. Never let an older one land last.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        token: Option<String>,
    },
    /// Write `data` to the connected scale's command characteristic.
    WriteScale {
        /// The bytes to write.
        data: Vec<u8>,
    },
    /// Write `data` to the dose scale's command characteristic (#664), as
    /// [`WriteScale`](Self::WriteScale) for the cup scale. Held on a
    /// read-only mirror and during a firmware flash.
    WriteDoseScale {
        /// The bytes to write.
        data: Vec<u8>,
    },
    /// Write `data` to the connected grinder's write characteristic
    /// (`GrinderUuids::write`), with or without response as
    /// `GrinderUuids::write_with_response` says, in the order given: the
    /// connect handshake, then the once-per-connection preset export.
    WriteGrinder {
        /// The bytes to write.
        data: Vec<u8>,
        /// A frame of a bag pick's settings write (or its Undo's). A shell
        /// whose writes wait in a queue checks, when the message's first
        /// frame reaches the head, that the apply switch is still on and
        /// Brew still has the pick's bag; if not, it sends none of the
        /// message's frames and calls `grinder_write_withheld` (#1099
        /// review).
        #[serde(default)]
        apply: bool,
    },
    /// Stop the machine: write Idle to the requested-state characteristic
    /// (`0x02`) now, on the urgent lane, ahead of anything queued. Only the
    /// core emits it: while a flow session is open, and for the user's Stop
    /// to a machine that isn't asleep (X60). A shell keeps at
    /// most one outstanding: a second is dropped while one is queued or in
    /// flight.
    Stop,
    /// Drop any [`Stop`](Self::Stop) not yet on the air. One already in
    /// flight can't be recalled. Sent when the machine winds down, a session
    /// closes, the link drops, or the core resets, so a late Idle can't wake
    /// a sleeping machine or stop the next flow.
    CancelStop,
    /// Read the DE1's `StateInfo` characteristic and feed the reply back as a
    /// [`Source::De1State`] notification: a stop not honoured may only have
    /// lost its state report.
    ReadState,
}

/// The result of feeding the core one input: what it observed (`events`) and
/// what it wants the shell to do (`commands`).
///
/// `#[non_exhaustive]` so further fields can be added without breaking the
/// bridge crates.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct CoreOutput {
    /// The events observed, in order.
    pub events: Vec<Event>,
    /// BLE writes the shell should perform, in order.
    pub commands: Vec<Command>,
}

#[cfg(test)]
impl CoreOutput {
    /// The machine-state requests this output makes, as requested-state
    /// bytes, with a [`Command::Stop`] as the Idle byte it writes (tests
    /// only; a test about the lane matches `Command::Stop` itself).
    pub(crate) fn state_requests(&self) -> Vec<u8> {
        self.commands
            .iter()
            .filter_map(|c| match c {
                Command::WriteCharacteristic {
                    target: WriteTarget::De1RequestedState,
                    data,
                    ..
                } => data.first().copied(),
                Command::Stop => Some(de1_protocol::requested_state(
                    de1_protocol::MachineState::Idle,
                )),
                _ => None,
            })
            .collect()
    }

    /// The token this output's prepared write names (tests only).
    pub(crate) fn admission(&self) -> Option<String> {
        self.commands.iter().find_map(|c| match c {
            Command::WriteCharacteristic {
                target: WriteTarget::De1RequestedState,
                token,
                ..
            } => token.clone(),
            _ => None,
        })
    }

    /// The `upload_id` of the upload this output started (tests only).
    ///
    /// # Panics
    ///
    /// When the output starts no upload.
    pub(crate) fn started_upload_id(&self) -> u32 {
        self.events
            .iter()
            .find_map(|e| match e {
                Event::ProfileUploadStarted { upload_id, .. } => Some(*upload_id),
                _ => None,
            })
            .expect("the output starts an upload")
    }
}

impl CoreOutput {
    /// Serialize to JSON — the form the FFI bridges hand to the native shells.
    ///
    /// # Errors
    ///
    /// [`AppError::Serialization`] if serialization fails; it should not for a
    /// well-formed `CoreOutput`.
    pub fn to_json(&self) -> Result<String, AppError> {
        serde_json::to_string(self).map_err(|e| AppError::Serialization(e.to_string()))
    }
}
