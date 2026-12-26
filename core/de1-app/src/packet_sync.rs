//! Keeping the DE1's steam / hot-water packet (cuuid_0B) in step with what
//! Crema has loaded: F7's profile-sync model ([`crate::profile_sync`])
//! applied to the packet, on the link session the two syncs share.
//!
//! The machine's own hot-water button pours with whatever the packet holds,
//! so the core keeps the packet current with its inputs rather than writing
//! it only when Crema starts hot water: the steam and hot-water targets, the
//! hot-water dose (resolved by [`de1_domain::hot_water`]), the target yield a
//! ratio applies to, whether a scale is operational, the effective profile's
//! group temperature, eco and maintenance.
//!
//! - **One write path.** [`CremaCore::drive_shot_settings`] is the only code
//!   that emits a cuuid_0B write. It runs after an explicit edit, in the
//!   connect sweep, at the end of every notification, on every tick and
//!   before a hot-water request.
//! - **Settled links only.** Nothing is written or recorded on a read-only
//!   mirror or before the on-ready connect sweep of this link generation
//!   (`LinkSession`), so a scale event while the DE1 is down records nothing.
//! - **Dedupe on the bytes.** The encoded packet written in this generation
//!   is recorded; the same bytes are never written twice. The sweep clears
//!   the record, so every connect writes.
//! - **Busy.** Nothing is written while the machine is in a flow state or its
//!   state is unknown; the write goes out at the first non-flow state. The
//!   hot-water request flushes it after its Idle bounce, and an eco change
//!   (which restores the steam target as a steam session starts) is not held.
//! - **The steam timeout changes only on an idle DE1** (#847, I31). A packet
//!   built while the DE1 isn't `Idle` carries the timeout the DE1 holds
//!   (its read-back, or the last packet it took), so a flush mid-steam, a
//!   write in Sleep or a maintenance write never changes it. A packet built
//!   on an idle DE1 that does change it goes to
//!   [`WriteTarget::De1ShotSettingsWhenIdle`]: the shell writes it only if
//!   the DE1 is still idle when it leaves the queue, and reports the outcome
//!   ([`CremaCore::shot_settings_write_result`]); one not delivered is
//!   written again at the next drive. With the timeout unknown (the seed read
//!   failed), any packet for an idle DE1 may change it, so it goes there too,
//!   and a DE1 in any other state gets none until it is idle, but one that
//!   turns the heater off or a pour's.
//! - **Foreign changes.** A cuuid_0B notification that differs from the
//!   recorded write clears the record once per generation, so the next drive
//!   restores Crema's packet; a second one is reported and left alone. The
//!   reply to the shells' connect-time seed read ([`crate::de1_seed_reads`])
//!   is never foreign: both shells finish it before the link is ready, so it
//!   lands before the on-ready sweep, while nothing is recorded yet. It
//!   updates the baseline.
//! - **Telling the shells.** Whenever the resolved hot-water target changes,
//!   [`Event::HotWaterTarget`] carries it; a shell re-reads
//!   [`CremaCore::hot_water_target_json`] after its own input changes.
//! - **A recipe's Water step** (recipes-unified §3.6, M1). While the armed or
//!   running recipe has a Water step pending — the step a hot-water press
//!   would count for ([`de1_domain::RecipeRun::pending_water`]) — its grams
//!   and temperature stand in for the user's hot-water dose and temperature
//!   ([`CremaCore::recipe_overlay`]), so the packet, the projection and the
//!   weight stop all follow the step. Nothing is stored: the user's targets
//!   are untouched. The pour's `WaterSessionCompleted` counts it for the
//!   step ([`crate::recipe_session`]'s water flow), so the step is no longer
//!   pending and the drive at the end of that notification, at the first
//!   non-flow state, writes the user's packet back. A second press pours
//!   the user's dose.
//! - **A lower water limit** (#864, [`crate::water_limit`]) can stand in for
//!   the 250 ml backstop on one recipe Water step, and is sent for its
//!   outcome.
//! - **A recipe's Steam step** (§3.6, M1) works the same way, for the step a
//!   steam would count for ([`de1_domain::RecipeRun::pending_steam`]):
//!   - Its **time** stands in from the arm on, on the idle rule above, so
//!     the group head steams for it: by milk, the calibrated time for the
//!     milk weighed (else the step's grams); else the step's seconds, else
//!     the user's time ([`crate::steam_milk`]). A time the user types wins.
//!     The runner's Start is refused until an idle DE1 holds it
//!     ([`CremaCore::steam_time_refusal`]).
//!   - Its **heater temperature** stands in only once the run has started,
//!     and only over a heater the user has on: it never lights one set to 0.
//!     It goes back to the user's after the run's 20 minutes without
//!     progress, as eco's hold below ends.
//!   - **Eco** is off while it is pending in a started run (M2), so the
//!     steam is hot by the time the shot is done. Arming a recipe warms
//!     nothing: an armed recipe is often just the machine's resting state
//!     (Decenza #1782).
//! - **A top-up's 5 s and the calibration sheet's 120 s** (#848,
//!   [`crate::steam_timers`]) stand in for all of these, on the same idle
//!   rule, and give the time back after the steam or when they lapse.

use std::time::Duration;

use de1_domain::{
    HOT_WATER_FIRMWARE, HotWaterContext, HotWaterDose, HotWaterMode, HotWaterTarget, PendingSteam,
    PendingWater, RecipeRun, STEAM_TEMP_MIN_C, resolve_hot_water, sanitize_hot_water_dose,
};
use de1_protocol::{MachineState, ShotSettings};

use crate::{
    Command, CoreOutput, CremaCore, Event, STEAM_TIMEOUT_MAX_S, SteamHotWaterTargets, WriteTarget,
};

/// The steam timeout's byte in the `ShotSettings` packet.
const TIMEOUT_BYTE: usize = 2;
/// Idle-only packets awaiting their outcome, at most: a shell that never
/// reports keeps no more.
const IDLE_PENDING_MAX: usize = 8;
/// How long an idle-only packet's outcome may take before the DE1's
/// timeout is in doubt: a shell that lost it no longer holds ordinary
/// packets for the rest of the link (#1095).
const IDLE_RESULT_DEADLINE: Duration = Duration::from_secs(30);

/// How long an idle DE1 may take to hold a new steam time before a recipe's
/// Start steam says it didn't. A write is confirmed well within a second.
const STEAM_TIME_WAIT: Duration = Duration::from_secs(10);

/// The token of the idle-only packet with this number.
fn packet_token(id: u32) -> String {
    format!("{PACKET_TOKEN}{id}")
}

fn packet_number(token: &str) -> Option<u32> {
    token.strip_prefix(PACKET_TOKEN)?.parse().ok()
}

const PACKET_TOKEN: &str = "packet-";

/// An idle-only packet waiting for its outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct IdlePending {
    /// Its write's token number.
    id: u32,
    bytes: [u8; 9],
    /// When it was written.
    at: Duration,
    /// An ordinary packet was written after it, before its outcome: which
    /// of the two the DE1 took last is unknown.
    raced: bool,
}

/// The DE1 connection the profile sync, the packet sync and the session share:
/// the link generation (bumped by every drop and teardown, kept across
/// [`CremaCore::reset`]), whether this generation's on-ready connect sweep has
/// run, whether a `StateInfo` has arrived on it, and when the last drop was.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LinkSession {
    pub(crate) generation: u32,
    pub(crate) settled: bool,
    /// Anything came from the DE1 on this link: it's back, though what the
    /// machine does may not be known yet.
    pub(crate) heard: bool,
    /// A `StateInfo` arrived on this generation's link: the core's last state
    /// is this connection's, not one from before the drop. "Link up" means
    /// this; it comes before the on-ready sweep.
    pub(crate) state_seen: bool,
    /// A headless wake or sleep went out on this link and no state report
    /// has followed it yet: a second call waits for the report, so two
    /// triggers inside the report's round trip write once (#933 review).
    pub(crate) headless_written: bool,
    /// When the last drop happened, for an outage's length. A teardown has no
    /// outage to measure: no session survives it.
    pub(crate) lost_at: Option<Duration>,
}

/// A finite value above 0: a recipe value the packet may carry.
fn positive(v: Option<f32>) -> Option<f32> {
    v.filter(|x| x.is_finite() && *x > 0.0)
}

/// A steam target the heater runs at: the packet's clamp snaps anything
/// lower to 0, off.
fn steam_heats(temp_c: f32) -> bool {
    temp_c >= STEAM_TEMP_MIN_C
}

/// The states a packet write waits out: water is flowing.
fn in_flow(state: MachineState) -> bool {
    matches!(
        state,
        MachineState::Espresso
            | MachineState::Steam
            | MachineState::HotWater
            | MachineState::HotWaterRinse
            | MachineState::SteamRinse
    )
}

impl CremaCore {
    /// Set the steam / hot-water targets the shells own: the steam
    /// temperature and timeout, the hot-water temperature and the hot-water
    /// dose. The packet carries eight fields; the core writes it
    /// read-modify-write ([`drive_shot_settings`](Self::drive_shot_settings)):
    /// the hot-water volume and timeout come from the resolved dose, the
    /// group target is the effective desired profile's temperature (de1app
    /// and Decenza send the profile's temperature; see
    /// [`set_desired_profile`](Self::set_desired_profile)), and every other
    /// field (the flag byte, the espresso volume, and the group target with
    /// no desired profile) is kept from the last packet the machine reported
    /// or Crema wrote — reaprime re-reads the characteristic before every
    /// write and keeps all fields, flags included (`de1_controller.dart`
    /// `_writeSteamSettings`). Before any read, the legacy defaults stand in
    /// ([`ShotSettings::default`]: flags 0, 200 ml espresso, 92 °C, as
    /// de1app and Decenza send).
    ///
    /// The only way the shells set this packet, and what the connect sweep
    /// uses. The dose is clamped on the way in
    /// ([`sanitize_hot_water_dose`]). The write waits for a settled link and
    /// a non-flow state; until then the targets are kept, and the core's
    /// read-back projection ([`Event::ShotSettingsRead`]) shows them.
    pub fn set_steam_hotwater_targets(&mut self, targets: &SteamHotWaterTargets) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("set_steam_hotwater_targets") {
            return out;
        }
        self.store_steam_hotwater_targets(targets);
        self.steam_hotwater_targets_changed()
    }

    /// The user typed a steam time (the Steam card's Time stepper): it wins
    /// over a time set from milk, even an equal one, and the card is manual
    /// until the next milk weigh (#847). It goes out on the idle rule. No
    /// targets yet: nothing to change.
    pub fn set_steam_time(&mut self, seconds: f32) -> CoreOutput {
        if let Some(out) = self.refuse_if_firmware_locked("set_steam_time") {
            return out;
        }
        let Some(targets) = self.user_session.steam_hotwater_targets.as_mut() else {
            return CoreOutput::default();
        };
        if !seconds.is_finite() {
            return CoreOutput::default();
        }
        targets.steam_timeout_s = seconds;
        self.steam_milk_typed_over();
        self.steam_hotwater_targets_changed()
    }

    /// The targets changed: the Steam card, the write, the projection.
    pub(crate) fn steam_hotwater_targets_changed(&mut self) -> CoreOutput {
        let mut out = CoreOutput::default();
        // Steam off or on, or a typed-over time, changes the Steam card; a
        // time it sets goes out in the one write below (#847).
        self.steam_milk_update(&mut out);
        // The shells' machine snapshot (which outranks the QC dial in
        // `resolve_mode_targets`) follows the core's projection (issue 43):
        // whether the DE1 echoes a host cuuid_0B write is unconfirmed (the
        // hot-water modes hardware run, step 9). A write projects itself; a
        // held one is projected here.
        if !self.drive_shot_settings(&mut out, false)
            && let Some(event) = self.shot_settings_projection()
        {
            out.events.push(event);
        }
        out
    }

    /// [`set_steam_hotwater_targets`](Self::set_steam_hotwater_targets) from
    /// the shells' camelCase `SteamHotWaterTargets` JSON, the face both
    /// bridges export. Unparseable JSON yields one [`Event::DecodeError`]
    /// and changes nothing.
    pub fn set_steam_hotwater_targets_json(&mut self, targets_json: &str) -> CoreOutput {
        match serde_json::from_str::<SteamHotWaterTargets>(targets_json) {
            Ok(targets) => self.set_steam_hotwater_targets(&targets),
            Err(e) => {
                let mut out = CoreOutput::default();
                out.events.push(Event::DecodeError {
                    message: format!("steam / hot-water targets JSON parse failed: {e}"),
                });
                out
            }
        }
    }

    /// Keep `targets`, the dose clamped. While a time from milk or a
    /// recipe's Steam step is set, the user's own steam time is kept: the
    /// targets carry an echo of the read-back, and the user's edit comes through
    /// [`set_steam_time`](Self::set_steam_time) (#847).
    /// A time that is neither the user's nor the one set is the user's
    /// new time, though (#1095): a shell still on the bulk setter.
    pub(crate) fn store_steam_hotwater_targets(&mut self, targets: &SteamHotWaterTargets) {
        let prev = self
            .user_session
            .steam_hotwater_targets
            .as_ref()
            .map(|t| t.steam_timeout_s);
        let same = |a: f32, b: f32| (a - b).abs() < 0.5;
        // What the read-back shows in the user's place: such a time, or the
        // backstop behind a milk probe (#852).
        // Behind a top-up or the calibration timer (#848) the shells may still
        // hold the time from before it, so that one is an echo too.
        let standing = prev.and_then(|p| {
            let (shown, under) = (self.effective_steam_timeout(p), self.own_steam_timeout(p));
            (self.steam_time_override().is_some() || !same(shown, p)).then_some([shown, under])
        });
        let steam_timeout_s = match (prev, standing) {
            (Some(prev), Some(shown))
                if same(targets.steam_timeout_s, prev)
                    || shown.iter().any(|&s| same(targets.steam_timeout_s, s)) =>
            {
                prev
            }
            (Some(_), Some(_)) => {
                self.steam_milk_typed_over();
                targets.steam_timeout_s
            }
            _ => targets.steam_timeout_s,
        };
        self.user_session.steam_hotwater_targets = Some(SteamHotWaterTargets {
            hot_water: sanitize_hot_water_dose(&targets.hot_water, &HOT_WATER_FIRMWARE),
            steam_timeout_s,
            ..targets.clone()
        });
    }

    /// The scale's link is fresh (de1app `is_operational`): the packet
    /// carries the 250 ml backstop and the core stops by weight.
    pub(crate) fn scale_operational(&self) -> bool {
        self.scale_link().is_fresh()
    }

    /// The resolved hot-water target: the dose (a pending recipe Water
    /// step's, else the user's) over the next shot's target yield and
    /// whether a scale is operational. `None` until a dose is set.
    #[must_use]
    pub fn hot_water_target(&self) -> Option<HotWaterTarget> {
        let targets = self.user_session.steam_hotwater_targets.as_ref()?;
        Some(self.with_water_limit(resolve_hot_water(
            &self.overlaid_dose(targets.hot_water),
            &HotWaterContext {
                target_yield_g: self.desired_target_yield(),
                scale_operational: self.scale_operational(),
            },
            &HOT_WATER_FIRMWARE,
        )))
    }

    /// [`hot_water_target`](Self::hot_water_target) as JSON (`null` until a
    /// dose is set). Shells read it at start-up and after an input change of
    /// their own (a profile select, a yield or dose edit, a scale event);
    /// other changes arrive as [`Event::HotWaterTarget`].
    #[must_use]
    pub fn hot_water_target_json(&self) -> String {
        serde_json::to_string(&self.hot_water_target()).unwrap_or_else(|_| "null".to_owned())
    }

    /// `recipe_overlay` (recipes-unified §3.6): the attributed run, whose
    /// pending Water and Steam steps' values stand in for the user's in the
    /// packet until a flow counted for them (or Skip, End, parking) moves
    /// the run on (see the module docs). A run that doesn't count flows (the
    /// legacy guided-brew facade) has none.
    fn recipe_overlay(&self) -> Option<&RecipeRun> {
        if !self.user_session.recipe_attribution {
            return None;
        }
        // A flow whose close waits for Mark done has run: the step is not
        // pending any more.
        if self.recipe_close_waits() {
            return None;
        }
        self.user_session.recipe_run.as_ref()
    }

    /// The pending Water step, if any.
    fn overlay_water(&self) -> Option<PendingWater> {
        self.recipe_overlay()?
            .pending_water(|| self.recipe_shot_previews())
    }

    /// Whether the step a hot-water press would count for is this run's
    /// `step_id`, with an amount of its own to pour.
    pub(crate) fn water_pending_for(&self, run_id: &str, step_id: &str) -> bool {
        self.recipe_overlay().is_some_and(|r| r.run_id() == run_id)
            && self
                .overlay_water()
                .is_some_and(|w| w.step_id == step_id && positive(w.water_g).is_some())
    }

    /// The pending Steam step, if any.
    pub(crate) fn overlay_steam(&self) -> Option<PendingSteam> {
        self.recipe_overlay()?.pending_steam()
    }

    /// The pending Steam step the heater may warm for: its run has started
    /// and moved within its 20 minutes. Only the runner's tick closes a run
    /// left alone, and the runner may not be open, so the step's temperature
    /// and the eco hold both end here.
    fn warming_steam(&self) -> Option<PendingSteam> {
        let run = self.recipe_overlay()?;
        if run.timeout_due(self.recipe_now(self.clock)) {
            return None;
        }
        run.pending_steam().filter(|s| s.in_progress)
    }

    /// The user's steam temperature, or the step's the heater may warm for
    /// ([`warming_steam`](Self::warming_steam)). A heater the user has off
    /// stays off, and a step never turns one off.
    fn overlaid_steam_temp(&self, user_c: f32) -> f32 {
        if !steam_heats(user_c) {
            return user_c;
        }
        self.warming_steam()
            .and_then(|s| s.steam_temp_c)
            .filter(|&c| steam_heats(c))
            .unwrap_or(user_c)
    }

    /// Hold steam eco off while the heater may warm for a Steam step (M2;
    /// [`warming_steam`](Self::warming_steam)): each call counts as activity,
    /// so eco's delay runs from the step's end. Never for a run only armed,
    /// and never with the user's steam off.
    pub(crate) fn lift_eco_for_recipe(&mut self, out: &mut CoreOutput) {
        let steam_on = self
            .user_session
            .steam_hotwater_targets
            .as_ref()
            .is_some_and(|t| steam_heats(t.steam_temp_c));
        if self.read_only
            || self.firmware_locks_writes()
            || !steam_on
            || self.warming_steam().is_none()
        {
            return;
        }
        for event in self.steam.on_activity(self.clock) {
            self.map_steam_event(event, out);
        }
    }

    /// The user's hot-water dose, or a pending Water step's grams poured as
    /// a volume (1 g = 1 ml): the DE1 stops at the volume, or the core at
    /// the weight with a scale, as for the user's own volume dose (Decenza
    /// pushes a recipe's water amount as its live volume the same way). The
    /// amount resolves in [`de1_domain::RecipeRun::pending_water`]; it is missing only
    /// with no profile at all to take a yield from, and then the user's
    /// volume stands.
    fn overlaid_dose(&self, user: HotWaterDose) -> HotWaterDose {
        match self.overlay_water().and_then(|o| positive(o.water_g)) {
            Some(g) => HotWaterDose {
                mode: HotWaterMode::Volume,
                volume_ml: g,
                ..user
            },
            None => user,
        }
    }

    /// The machine is busy for a packet write: water is flowing, or its
    /// state is not known yet.
    fn packet_busy(&self) -> bool {
        self.last_state.is_none_or(|s| in_flow(s.state))
    }

    /// The packet Crema wants on the machine, before the eco and
    /// maintenance steam overrides, or `None` with no targets. A pending
    /// recipe Water or Steam step's values stand in for the user's
    /// ([`recipe_overlay`](Self::recipe_overlay)).
    pub(crate) fn shot_settings_intent(&self) -> Option<(ShotSettings, HotWaterTarget)> {
        let targets = self.user_session.steam_hotwater_targets.as_ref()?;
        let hot_water = self.hot_water_target()?;
        let baseline = self.steam_hotwater_settings.clone().unwrap_or_default();
        let hot_water_temp_c = self
            .overlay_water()
            .and_then(|o| positive(o.temp_c))
            .unwrap_or(targets.hot_water_temp_c);
        let packet = Self::clamp_shot_settings(ShotSettings {
            steam_temp_c: self.overlaid_steam_temp(targets.steam_temp_c),
            // A Steam step's time, one set from milk weight (#847), a top-up
            // or the calibration timer (#848) stands in for the user's.
            steam_timeout_s: self.effective_steam_timeout(targets.steam_timeout_s),
            hot_water_temp_c,
            hot_water_volume_ml: hot_water.wire_volume_ml,
            hot_water_timeout_s: hot_water.wire_timeout_s,
            group_temp_c: self.profile_group_temp_c().unwrap_or(baseline.group_temp_c),
            ..baseline
        });
        Some((packet, hot_water))
    }

    /// The packet to write: the intent with the steam target set for eco and
    /// held off during a maintenance cycle (de1app `dd5ebda4`; wins over
    /// eco), and a steam timeout of 0 sent as 255 s — de1app: "a setting of
    /// zero would mean, turn off steam immediately, so we set it instead to
    /// the maximum allowed" (`binary.tcl`).
    pub(crate) fn desired_shot_settings(&self) -> Option<ShotSettings> {
        let (mut packet, _) = self.shot_settings_intent()?;
        if self.steam.is_eco_mode() {
            // An override may lower a heater, never raise one: 0 °C is the
            // user's "off", and eco must not light it.
            packet.steam_temp_c = packet.steam_temp_c.min(self.steam_eco_temp);
        }
        if self.maintenance_steam_off {
            packet.steam_temp_c = 0.0;
        }
        if packet.steam_timeout_s.is_nan() || packet.steam_timeout_s.round() < 1.0 {
            packet.steam_timeout_s = STEAM_TIMEOUT_MAX_S;
        }
        Some(packet)
    }

    /// The core's read-back of what the packet holds for the user: the
    /// targets, not the wire-only eco, maintenance and steam-timeout
    /// rewrites; the hot-water volume is the amount poured, not the scale
    /// backstop.
    fn shot_settings_projection(&self) -> Option<Event> {
        let (packet, hot_water) = self.shot_settings_intent()?;
        Some(Event::ShotSettingsRead {
            steam_temp: packet.steam_temp_c,
            steam_timeout: packet.steam_timeout_s,
            hot_water_temp: packet.hot_water_temp_c,
            hot_water_volume: hot_water.volume_ml.unwrap_or(packet.hot_water_volume_ml),
            hot_water_timeout: packet.hot_water_timeout_s,
            espresso_volume: packet.espresso_volume_ml,
            group_temp: packet.group_temp_c,
        })
    }

    /// Emit [`Event::HotWaterTarget`] when the resolved target changed since
    /// the last one this generation.
    fn emit_hot_water_target(&mut self, out: &mut CoreOutput) {
        let target = self.hot_water_target();
        if target.is_some() && target != self.last_hot_water_target {
            self.last_hot_water_target = target;
            if let Some(target) = target {
                out.events.push(Event::HotWaterTarget { target });
            }
        }
    }

    /// Write the packet if it changed — the only code that emits a cuuid_0B
    /// write (see the module docs). `flush` writes through a busy state: the
    /// hot-water request's Idle bounce has just ended the flow, and an eco
    /// change restores the steam target as a steam session starts. Returns
    /// whether it wrote.
    pub(crate) fn drive_shot_settings(&mut self, out: &mut CoreOutput, flush: bool) -> bool {
        self.drive_packet(out, flush, false)
    }

    /// The hot-water request's packet, between its Idle bounce and the pour:
    /// it goes even while an idle-only packet is unreported, so the pour
    /// gets its dose (#1095). Its timeout is the one Crema believes the DE1
    /// holds, or the wanted one while that is in doubt: the steam has ended by
    /// then, and the old one could undo a write that landed. If it raced a new
    /// one, the next idle DE1 is sent the packet again.
    pub(crate) fn drive_shot_settings_for_pour(&mut self, out: &mut CoreOutput) -> bool {
        self.drive_packet(out, true, true)
    }

    fn drive_packet(&mut self, out: &mut CoreOutput, flush: bool, pour: bool) -> bool {
        self.expire_water_limit();
        self.emit_hot_water_target(out);
        if self.read_only || !self.link.settled || self.firmware_locks_writes() {
            return false;
        }
        // The DE1 may still start the water it was asked for (#864).
        if self.follow_on_its_way() {
            return false;
        }
        let Some(mut packet) = self.desired_shot_settings() else {
            return false;
        };
        // The steam timeout changes only on an idle DE1 (see the module
        // docs): otherwise the packet keeps the one the DE1 holds.
        let idle = self
            .last_state
            .is_some_and(|s| s.state == MachineState::Idle);
        if !idle {
            if pour && self.timeout_in_doubt {
                // The wanted one stands.
            } else if let Some(held) = self.steam_timeout_on_de1 {
                packet.steam_timeout_s = f32::from(held);
            } else if !pour && steam_heats(packet.steam_temp_c) {
                // Not known (the seed read failed): no packet can keep it.
                // None goes mid-steam, nor to a sleeping DE1, where it could
                // land on a steam started right after the wake; one that
                // turns the heater off may. The next idle DE1 gets it (#1095).
                return false;
            }
        }
        let bytes = packet.encode();
        // An idle DE1 whose timeout is in doubt is sent the wanted packet
        // idle-only, once: its outcome settles the doubt.
        let settle = self.timeout_in_doubt
            && idle
            && !self.idle_settings_pending.iter().any(|p| p.bytes == bytes);
        // The lower water limit, and the user's packet back after it, are
        // sent idle-only too, once, for their outcome (#864).
        let proves = idle && !pour && self.water_limit.proves();
        let ask = proves && self.water_limit.unproved(bytes);
        if (self.shot_settings_written == Some(bytes) && !settle && !ask)
            || (!flush && self.packet_busy())
        {
            return false;
        }
        let unsure = self.timeout_in_doubt || !self.idle_settings_pending.is_empty();
        // On an idle DE1 a packet whose timeout may race another goes
        // idle-only too: the DE1 takes it as it is, in order (#1095).
        let idle_only = idle
            && (proves
                || unsure && (pour || self.timeout_in_doubt)
                // Unknown, the seed read failed (#1095): the packet may change it.
                || self.steam_timeout_on_de1 != Some(bytes[TIMEOUT_BYTE]));
        if !idle_only && unsure && !pour {
            // The DE1 holds the old timeout or the new one: this packet goes
            // once Crema knows which (#1095).
            self.settings_deferred = Some(self.settings_deferred.unwrap_or(false) || flush);
            return false;
        }
        let id = idle_only.then(|| self.next_token_number());
        let target = if let Some(id) = id {
            self.idle_settings_pending.push_back(IdlePending {
                id,
                bytes,
                at: self.clock,
                raced: false,
            });
            if self.idle_settings_pending.len() > IDLE_PENDING_MAX {
                self.idle_settings_pending.pop_front();
            }
            WriteTarget::De1ShotSettingsWhenIdle
        } else {
            // A pour's packet behind an unreported idle-only one: the DE1
            // takes the two in an order the shell doesn't promise.
            for p in &mut self.idle_settings_pending {
                p.raced = true;
            }
            self.steam_timeout_on_de1 = Some(bytes[TIMEOUT_BYTE]);
            self.settings_landed = Some(bytes);
            WriteTarget::De1ShotSettings
        };
        // The packet holds everything wanted: nothing waits behind it.
        self.settings_deferred = None;
        out.commands.push(Command::WriteCharacteristic {
            target,
            data: bytes.to_vec(),
            token: id.map(packet_token),
        });
        if let Some(event) = self.shot_settings_projection() {
            out.events.push(event);
        }
        let lower = self
            .hot_water_target()
            .is_some_and(|t| self.is_lower_limit(&t));
        self.water_limit.wrote(bytes, lower, id);
        self.shot_settings_written = Some(bytes);
        self.steam_hotwater_settings = Some(packet);
        true
    }

    /// The steam timeout the DE1 is known to hold, seconds: none while it is
    /// in doubt, or a write of it is still on its way.
    pub(crate) fn known_steam_timeout(&self) -> Option<f32> {
        self.steam_timeout_on_de1
            .filter(|_| !self.timeout_in_doubt && self.idle_settings_pending.is_empty())
            .map(f32::from)
    }

    /// The DE1 is known to hold the steam time Crema wants on it now.
    pub(crate) fn wanted_steam_time_held(&self) -> bool {
        self.desired_shot_settings().is_some_and(|wanted| {
            self.known_steam_timeout() == Some(f32::from(wanted.encode()[TIMEOUT_BYTE]))
        })
    }

    /// Per-tick: how long an idle DE1 has gone without the wanted steam time,
    /// whatever stops it (a refused, failed or unreported write).
    pub(crate) fn watch_steam_time(&mut self) {
        let idle = self
            .last_state
            .is_some_and(|s| s.state == MachineState::Idle);
        self.steam_time_waits = (idle && self.link.settled && !self.wanted_steam_time_held())
            .then(|| self.steam_time_waits.unwrap_or(self.clock));
    }

    /// Why a recipe's Steam step can't start now, if so: the DE1 takes a new
    /// steam time only while idle, and Start would run the one it holds. If
    /// it never takes the step's, the message names the ways on: a new link
    /// writes it afresh, and the step can be skipped.
    pub(crate) fn steam_time_refusal(&self) -> Option<&'static str> {
        if !self.link.state_seen {
            return Some("The DE1 isn’t connected");
        }
        match self.last_state.map(|s| s.state) {
            Some(MachineState::Idle) => {}
            Some(MachineState::Sleep | MachineState::GoingToSleep | MachineState::SchedIdle) => {
                return Some("Wake the DE1 first");
            }
            _ => return Some("Wait until the DE1 is idle"),
        }
        if self.wanted_steam_time_held() {
            return None;
        }
        let stuck = self
            .steam_time_waits
            .is_some_and(|since| self.clock.saturating_sub(since) >= STEAM_TIME_WAIT);
        Some(if stuck {
            "The DE1 didn’t take the steam time · Reconnect it, or skip this step"
        } else {
            "Setting the steam time · try again in a moment"
        })
    }

    /// A new link generation began (a drop or a teardown): what was written
    /// is forgotten (so the seed read's reply isn't foreign), the
    /// foreign-restore budget is back, and the target is told afresh.
    pub(crate) fn packet_sync_new_generation(&mut self) {
        self.shot_settings_written = None;
        let known = self.known_steam_timeout().is_some();
        let held = self.steam_timeout_on_de1.take().map(f32::from);
        self.idle_settings_pending.clear();
        self.settings_deferred = None;
        self.settings_landed = None;
        self.water_limit.new_link();
        self.timeout_in_doubt = false;
        self.steam_time_waits = None;
        // The steam time set from milk was the old link's machine's (#847).
        self.steam_milk.new_link(held, known);
        self.foreign_restore_used = false;
        self.last_hot_water_target = None;
    }

    /// Decode and process a `ShotSettings` notification — the reply to the
    /// connect-time seed read of `cuuid_0B`, a change from the machine's own
    /// UI or another client, or (unconfirmed, the hardware run's step 9) an
    /// echo of Crema's own write. It becomes the baseline whose fields Crema
    /// doesn't own are kept, and emits one [`Event::ShotSettingsRead`]. Bytes
    /// that differ from what Crema wrote this generation are a foreign
    /// change, restored once (see the module docs); an exact echo matches
    /// the record and is not.
    pub(crate) fn handle_shot_settings_read(&mut self, data: &[u8], out: &mut CoreOutput) {
        let mut settings = match ShotSettings::decode(data) {
            Ok(s) => s,
            Err(e) => {
                out.events.push(Event::DecodeError {
                    message: e.to_string(),
                });
                return;
            }
        };
        if let Some(written) = self.shot_settings_written
            && written != settings.encode()
        {
            let restore = !std::mem::replace(&mut self.foreign_restore_used, true);
            if restore {
                self.shot_settings_written = None;
            }
            out.events
                .push(Event::ShotSettingsForeignChange { restored: restore });
        }
        // A 0 °C steam target read back during a maintenance cycle is our own
        // temporary override, not the user's setting — show the real one, so
        // the shells' snapshot doesn't adopt it.
        let shown_steam = match &self.user_session.steam_hotwater_targets {
            Some(t) if self.maintenance_steam_off && settings.steam_temp_c == 0.0 => t.steam_temp_c,
            _ => settings.steam_temp_c,
        };
        out.events.push(Event::ShotSettingsRead {
            steam_temp: shown_steam,
            steam_timeout: settings.steam_timeout_s,
            hot_water_temp: settings.hot_water_temp_c,
            hot_water_volume: settings.hot_water_volume_ml,
            hot_water_timeout: settings.hot_water_timeout_s,
            espresso_volume: settings.espresso_volume_ml,
            group_temp: settings.group_temp_c,
        });
        // The time to ready heats to the machine's group target (#671).
        if !self.read_only && settings.group_temp_c > 0.0 {
            self.warmup.on_target(
                settings.group_temp_c,
                crate::duration_to_ms(self.clock),
                &mut out.events,
            );
        }
        // What the DE1 holds: a timeout change from here is idle-only.
        if let Some(&held) = data.get(TIMEOUT_BYTE) {
            self.steam_timeout_on_de1 = Some(held);
            self.timeout_in_doubt = false;
        }
        self.settings_landed = <[u8; 9]>::try_from(data).ok();
        // An idle-only packet the DE1 shows it holds has landed, whatever
        // its result says later (#1095).
        if let Ok(bytes) = <[u8; 9]>::try_from(data) {
            self.idle_settings_pending.retain(|p| p.bytes != bytes);
            self.water_limit.read_back(bytes);
        }
        settings.steam_temp_c = shown_steam;
        self.steam_hotwater_settings = Some(settings);
        self.drive_deferred(out);
        // The Steam card shows the timer the DE1 holds (#848).
        self.steam_milk_update(out);
    }

    /// A packet held for idle-only outcomes goes once none is unreported.
    fn drive_deferred(&mut self, out: &mut CoreOutput) {
        if self.idle_settings_pending.is_empty()
            && let Some(flush) = self.settings_deferred.take()
        {
            self.drive_shot_settings(out, flush);
        }
    }

    /// An idle-only packet's outcome is overdue: the shell lost it, or a
    /// queue held it that long. The DE1's timeout is in doubt, and nothing
    /// waits on the outcome any more (#1095).
    pub(crate) fn expire_idle_settings(&mut self, out: &mut CoreOutput) {
        let now = self.clock;
        if self
            .idle_settings_pending
            .front()
            .is_some_and(|p| now.saturating_sub(p.at) >= IDLE_RESULT_DEADLINE)
        {
            self.idle_settings_pending.clear();
            self.timeout_in_doubt = true;
            self.steam_milk_update(out);
            self.drive_deferred(out);
        }
    }

    /// The shell's outcome for the [`WriteTarget::De1ShotSettingsWhenIdle`]
    /// write that carried `token`: `delivered` when it reached the DE1, false
    /// when it surely didn't (its guard held it: the DE1 wasn't idle, or the
    /// connection changed). A write that failed or timed out is
    /// [`shot_settings_write_unknown`](Self::shot_settings_write_unknown).
    /// Delivered, the DE1 holds its steam timeout; not, the next drive on
    /// an idle DE1 writes it again. Another token is ignored.
    pub fn shot_settings_write_result(&mut self, token: &str, delivered: bool) -> CoreOutput {
        self.idle_settings_outcome(token, Some(delivered))
    }

    /// The shell's outcome for a [`WriteTarget::De1ShotSettingsWhenIdle`]
    /// write that failed or timed out: the DE1 may hold it or not, so its
    /// timeout is in doubt until an idle DE1 is sent the wanted packet
    /// again, or a read-back shows it (#1095).
    pub fn shot_settings_write_unknown(&mut self, token: &str) -> CoreOutput {
        self.idle_settings_outcome(token, None)
    }

    /// The token of the oldest packet with these bytes still on its way
    /// (tests only: they name a packet by its bytes).
    #[cfg(test)]
    pub(crate) fn packet_token_of(&self, bytes: &[u8]) -> String {
        let pending = self.idle_settings_pending.iter();
        self.water_limit
            .oldest_with(bytes)
            .or_else(|| pending.filter(|p| p.bytes == bytes).map(|p| p.id).next())
            .map_or_else(String::new, packet_token)
    }

    /// [`shot_settings_write_result`](Self::shot_settings_write_result) for
    /// [`packet_token_of`](Self::packet_token_of) these bytes.
    #[cfg(test)]
    pub(crate) fn packet_result(&mut self, bytes: &[u8], delivered: bool) -> CoreOutput {
        let token = self.packet_token_of(bytes);
        self.shot_settings_write_result(&token, delivered)
    }

    /// The same for a write that may have landed.
    #[cfg(test)]
    pub(crate) fn packet_unknown(&mut self, bytes: &[u8]) -> CoreOutput {
        let token = self.packet_token_of(bytes);
        self.shot_settings_write_unknown(&token)
    }

    fn idle_settings_outcome(&mut self, token: &str, delivered: Option<bool>) -> CoreOutput {
        let mut out = CoreOutput::default();
        let Some(id) = packet_number(token) else {
            return out;
        };
        self.water_limit.outcome(id, delivered);
        // Each outcome is its own packet's: the shell may report them out
        // of order (#1095).
        let Some(i) = self.idle_settings_pending.iter().position(|p| p.id == id) else {
            return out;
        };
        // Writes land in order, so a delivered packet replaced every older
        // one: their outcomes say nothing any more, as in
        // [`WaterLimit::outcome`](crate::water_limit).
        let first = if delivered == Some(true) { 0 } else { i };
        let Some(pending) = self.idle_settings_pending.drain(first..=i).next_back() else {
            return out;
        };
        let bytes = pending.bytes;
        if pending.raced && delivered != Some(false) {
            // A pour's packet went after it: which the DE1 took last is
            // unknown.
            self.timeout_in_doubt = true;
        }
        if delivered == Some(true) {
            self.steam_timeout_on_de1 = Some(bytes[TIMEOUT_BYTE]);
            self.settings_landed = Some(bytes);
            // The DE1 confirmed what it holds, unless a pour's packet raced it
            // (#1098 review 2: a retry that landed was sent again on every
            // Idle).
            if !pending.raced {
                self.timeout_in_doubt = false;
            }
            // An older packet landed after a newer one: the DE1 holds it,
            // and the wanted one goes again.
            if self.idle_settings_pending.is_empty()
                && self.shot_settings_written.is_some_and(|w| w != bytes)
            {
                self.shot_settings_written = Some(bytes);
                self.settings_deferred.get_or_insert(false);
            }
        } else if delivered.is_none() {
            self.timeout_in_doubt = true;
            self.shot_settings_written = None;
        } else {
            // What the DE1 holds is what it took last: a packet that differs
            // from it goes out again.
            self.shot_settings_written = self.settings_landed;
            // A time from milk the DE1 never took is gone: only a weigh on an
            // idle DE1 sets one again, not a retry once the jug is gone
            // (#1095).
            self.steam_milk_write_refused();
            if let (Some(settings), Some(held)) = (
                self.steam_hotwater_settings.as_mut(),
                self.steam_timeout_on_de1,
            ) {
                settings.steam_timeout_s = f32::from(held);
            }
        }
        // "Set" once the DE1 holds the time from milk (#847).
        self.steam_milk_update(&mut out);
        // A packet held for this outcome goes now, on what the DE1 holds.
        // Refused in Steam, the packet's other fields go too: an eco lift's
        // steam target must reach a DE1 that is steaming (#1095). Refused in
        // Hot Water, the pour still needs its dose.
        if delivered == Some(false) {
            match self.last_state.map(|s| s.state) {
                Some(MachineState::Steam) => self.settings_deferred = Some(true),
                Some(MachineState::HotWater) => {
                    self.drive_shot_settings_for_pour(&mut out);
                }
                _ => {}
            }
        }
        self.drive_deferred(&mut out);
        out
    }
}
