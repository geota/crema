//! Flow calibration writes (#674): the core's side of
//! [`de1_domain::flow_cal_control`].
//!
//! The register is `CalibrationFlowMultiplier`, MMR `0x80383C`, written as a
//! 4-byte little-endian word holding `int(1000 × multiplier)`:
//! - de1app `3f50a8bf` `de1_comms.tcl:1705-1707` (`mmr_write … "80383C" "04"
//!   … int(1000 * $m)`), read at `:1695-1697`;
//! - Decenza `f85c592` `de1characteristics.h:269` (`FLOW_CALIBRATION =
//!   0x80383C`), `de1device.cpp:2330-2334`;
//! - decaid `d86e830d` `de1.models.dart:307-316` (`calFlowEst`, 4 bytes,
//!   `writeScale: 1000.0`).
//!
//! All three truncate the scaled value; Crema keeps every value in
//! thousandths and sends it as is (see the domain module).
//!
//! **When.** de1app writes its setting on connect unless it is the default,
//! which it reads instead (`bluetooth.tcl:2447-2454`); Decenza writes on
//! connect after the other settings (`maincontroller.cpp:3363-3364`), right
//! after a profile load's upload (`profilemanager.cpp:2066-2072`) and on any
//! calibration change (`maincontroller.cpp:236-242`). Neither waits for the
//! machine to be idle. Crema writes at the same moments (the connect check,
//! a profile activation after its upload, a batch that changed the value, a
//! user action), but only through [`decide_write`]: a managed, checked link,
//! no change waiting for the user, and Idle or Sleep with no session,
//! settle, profile upload, shot start or firmware flash (de1app refuses an
//! MMR write while erasing firmware too, `de1_comms.tcl:1162-1165`). A write
//! that can't go now waits for the machine to go quiet.
//!
//! **Read-back.** Every write is followed by a read. The read-back is
//! compared, as raw integers, with the newest write only; an older write's
//! value while a newer one waits is stale. A shot that starts while a write
//! waits (or one is wanted) runs with `C_shot = null`.
//!
//! **No ledger, no writes.** Until the shell seeds the ledger with
//! [`load_flow_calibration_json`](CremaCore::load_flow_calibration_json),
//! or after a blob that didn't parse, nothing here writes or changes state.
//! A remote (read-only mirror) never writes either.

use de1_domain::BeverageType;
use de1_domain::flow_cal_control::{
    ActiveProfile, BatchOutcome, ConnectCheck, FlowCalAttention, FlowCalHistoryEntry, FlowCalMode,
    MachineControl, ReadbackOutcome, UNUSUALLY_HIGH_MILLI, WriteGate, decide_write,
    default_range_milli, fixed_range_milli, fw_cap_milli, to_milli, write_raw,
};
use de1_domain::flow_calibration::{BatchUpdate, FlowCalRejection, ShotNote};
use de1_protocol::{MachineState, MmrRegister};
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::flow_cal_copy::{
    FlowCalCopy, FlowCalProfileCopy, FlowCalShotLine, machine_copy, profile_copy, shot_line_suffix,
};
use crate::{CoreOutput, CremaCore, Event, mmr_write_command};

/// Read-backs remembered as owed (a run of rapid switches).
const OWED_MAX: usize = 8;

/// A write Crema sent and hasn't seen read back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Intent {
    /// The profile it was for (`None`: the machine default, or a hands-off
    /// write).
    pub(crate) profile_id: Option<String>,
    /// The raw value sent.
    pub(crate) raw: u32,
    /// Its generation: a newer write supersedes it.
    pub(crate) generation: u64,
    /// It is the one retry of a write that didn't land.
    pub(crate) retry: bool,
}

/// A write and its one retry both didn't land: the DE1 holds `reads`, not
/// `wanted`.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotApplied {
    /// The profile it was for (`None`: the machine default, or a hands-off
    /// write).
    pub profile_id: Option<String>,
    /// What Crema wrote, thousandths.
    pub wanted: u32,
    /// What the DE1 reads, thousandths.
    pub reads: u32,
}

/// A read-back Crema owes itself: the DE1 answers reads in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Owed {
    /// The write's generation.
    pub(crate) generation: u64,
    /// Its raw value.
    pub(crate) raw: u32,
    /// A second read of the newest write, after its read-back went missing
    /// or didn't match.
    pub(crate) recheck: bool,
}

/// How long a state request Crema wrote holds the writes while the machine
/// still reports Idle or Sleep (a request it ignores lapses), on a machine
/// known to take the app's start; see `CremaCore::request_hold`.
pub(crate) const REQUEST_HOLD: std::time::Duration = std::time::Duration::from_secs(10);

/// Why the machine can't be calibrated.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FlowCalMachine {
    /// It can be: see the rest of the view.
    Ready,
    /// No DE1 identified yet on this link.
    NotConnected,
    /// The DE1 reports no serial: "Crema can't identify this machine, so it
    /// won't calibrate it."
    NoSerial,
    /// A Bengle: "Not available for this machine yet."
    Bengle,
    /// The ledger isn't loaded, or didn't parse: nothing is written.
    NoLedger,
    /// A remote: its own core's state isn't the hub's, so the shells hide
    /// flow calibration ("Change on ‹hub›") until the hub sends its view.
    Remote,
}

/// A profile's row in Settings ▸ Calibration ▸ Flow calibration (§9.3).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content", rename_all = "camelCase")]
pub enum FlowCalStatus {
    /// "Machine default".
    MachineDefault,
    /// "Suggests ×1.12 (+12 %)".
    Suggests {
        /// The suggested value, thousandths.
        value: u32,
    },
    /// "Learning · 3 of 5 shots".
    Learning {
        /// Qualifying shots in the batch so far.
        shots: u32,
    },
    /// "Auto · settled".
    Settled,
    /// "Auto · ↑ 6 % on 21 Nov".
    Changed {
        /// The value before, thousandths.
        old: Option<u32>,
        /// The value after, thousandths.
        new: u32,
        /// When, unix ms.
        #[typeshare(serialized_as = "Option<I64>")]
        at_ms: Option<u64>,
    },
    /// "Applies ×1.12 when the machine is idle".
    Applying {
        /// What the DE1 reads now, thousandths.
        from: Option<u32>,
        /// What Crema writes, thousandths.
        to: u32,
    },
    /// "Fixed".
    Fixed,
    /// "Can't learn yet · ‹reason›".
    CantLearn {
        /// The most frequent reason.
        reason: FlowCalRejection,
    },
    /// "Paused · no scale".
    PausedNoScale,
    /// "Measuring again · profile changed".
    MeasuringAgain,
    /// "Didn't take: the DE1 still reads ×1.00" with Try again.
    NotApplied {
        /// What Crema wrote, thousandths.
        wanted: u32,
        /// What the DE1 reads, thousandths.
        reads: u32,
    },
    /// "Check: changed outside Crema".
    Attention {
        /// What the DE1 reads, thousandths.
        reads: u32,
        /// What Crema expected, thousandths.
        expects: Option<u32>,
    },
    /// A cleaning or calibration profile: no value.
    Unavailable,
}

/// One profile in the flow-calibration view.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowCalProfileView {
    /// Its library id.
    pub profile_id: String,
    /// Its mode.
    pub mode: FlowCalMode,
    /// The value it pours at, thousandths (before the cap).
    pub value: Option<u32>,
    /// What Crema writes for it: `value`, capped.
    pub write: Option<u32>,
    /// Its row.
    pub status: FlowCalStatus,
    /// Qualifying shots in its batch so far.
    pub pending_shots: u32,
    /// A waiting batch's value (switch off, or not yet applied).
    pub suggestion: Option<u32>,
    /// The shot whose detail shows its suggestion card.
    pub card_shot_id: Option<String>,
    /// Its Fixed value, remembered while in Auto (the sheet pre-fills it).
    pub fixed: Option<u32>,
    /// `value` is above 1.8: amber, "Unusually high, check your scale".
    pub unusually_high: bool,
    /// `value` is above the firmware's cap: "Machine limit ×2.00".
    pub above_cap: bool,
    /// Newest last, at most 10.
    pub history: Vec<FlowCalHistoryEntry>,
    /// Its words (the core fills it).
    pub copy: Option<FlowCalProfileCopy>,
}

/// What a shell shows for flow calibration on the connected DE1.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowCalView {
    /// Whether the machine can be calibrated.
    pub machine: FlowCalMachine,
    /// A remote: everything visible, no control works ("Change on ‹hub›").
    pub remote: bool,
    /// Auto flow calibration is on.
    pub switch_on: bool,
    /// Crema manages the register (switch on or a Fixed value).
    pub managed: bool,
    /// The machine default, thousandths.
    pub machine_default: Option<u32>,
    /// The machine default's history, newest last.
    pub machine_history: Vec<FlowCalHistoryEntry>,
    /// The firmware's cap, thousandths.
    pub cap: u32,
    /// The lowest Fixed value, thousandths.
    pub fixed_min: u32,
    /// The highest Fixed value on this firmware, thousandths.
    pub fixed_max: u32,
    /// The lowest machine default, thousandths.
    pub default_min: u32,
    /// The register as last confirmed on this link (`× —` when `None`).
    pub read_back: Option<u32>,
    /// A write sent or waiting and not yet confirmed, thousandths.
    pub applying: Option<u32>,
    /// A change made outside Crema, waiting for the user.
    pub attention: Option<FlowCalAttention>,
    /// A write and its retry didn't land (Try again).
    pub not_applied: Option<NotApplied>,
    /// The running shot's multiplier, when a shot runs and it is known.
    pub shot_multiplier: Option<u32>,
    /// A shot runs: the controls are read-only ("Can't change during a
    /// shot").
    pub in_shot: bool,
    /// The active profile.
    pub active_profile_id: Option<String>,
    /// Every profile Crema has seen on this machine, and the active one.
    pub profiles: Vec<FlowCalProfileView>,
    /// The machine's words (the core fills it).
    pub copy: Option<FlowCalCopy>,
}

impl CremaCore {
    /// The serial of the connected DE1 when flow calibration may act on it:
    /// a known, non-zero serial and a known machine model that isn't a
    /// Bengle.
    pub(crate) fn flow_cal_machine(&self) -> Result<u32, FlowCalMachine> {
        let meta = self.capture.meta_snapshot();
        // Only a serial read on this link: a drop may bring back another DE1.
        let serial = meta
            .de1_serial_number
            .filter(|_| self.flow_cal.link_serial)
            .ok_or(FlowCalMachine::NotConnected)?;
        if serial == 0 {
            return Err(FlowCalMachine::NoSerial);
        }
        let model = self
            .de1_machine_model
            .or(meta.de1_machine_model)
            .ok_or(FlowCalMachine::NotConnected)?;
        if de1_protocol::is_bengle_model(model) {
            return Err(FlowCalMachine::Bengle);
        }
        Ok(serial)
    }

    /// The machine Crema may change flow-calibration state for: as
    /// [`flow_cal_machine`](Self::flow_cal_machine), on the hub, with the
    /// ledger loaded.
    pub(crate) fn flow_cal_serial(&self) -> Option<u32> {
        if self.read_only || !self.flow_cal.ledger_ok {
            return None;
        }
        self.flow_cal_machine().ok()
    }

    /// The firmware build read on this link (the cap follows it; `None`
    /// takes the narrow cap).
    pub(crate) fn flow_cal_build(&self) -> Option<u32> {
        self.flow_cal.link_build
    }

    /// The machine's quiet check.
    fn flow_cal_gate(&self) -> WriteGate {
        WriteGate {
            mirror: self.read_only,
            flashing: self.firmware_locks_writes(),
            // Unknown until this link's first report: after a drop the last
            // state is the old link's.
            state: self
                .last_state
                .filter(|_| self.link.state_seen)
                .map(|s| s.state),
            session_open: self.session.is_some() || self.monitor.is_shot_in_progress(),
            settling: self.post_shot_settle.is_some(),
            // A profile activation's write follows its upload (Decenza
            // `profilemanager.cpp:2066-2072`).
            uploading: self.profile_upload.is_some()
                || self.parked_upload.is_some()
                || self.profile_sync_upload_owed(),
            starting: self.start_running() || self.maintenance.is_some(),
            // The one helper the calibration guard reads too: a request
            // ignored for `request_hold` lapses.
            requesting: self.state_request_outstanding() || self.follow_on_its_way(),
        }
    }

    /// A state request Crema wrote that the machine hasn't answered (within
    /// [`request_hold`](Self::request_hold) of it: 10 s on a known `AppStart`,
    /// else the 60 s group-head wait), a shot start running, or a maintenance cycle: a
    /// machine write now would land as that flow starts. The flow-calibration
    /// gate ([`Self::flow_cal_gate`]'s `starting` and `requesting`) and the
    /// calibration guard both read it.
    pub(crate) fn state_request_outstanding(&self) -> bool {
        self.start_running()
            || self.maintenance.is_some()
            || self
                .flow_cal
                .requested
                .is_some_and(|(_, _, until)| self.clock < until)
    }

    /// The profile the DE1 is meant to hold: the shell's desired profile.
    fn flow_cal_desired_profile(&self) -> Option<(String, BeverageType)> {
        self.profile_sync
            .desired_profile()
            .map(|(p, _)| (p.id.clone(), p.beverage_type))
            .filter(|(id, _)| !id.trim().is_empty())
    }

    fn flow_cal_active(&self) -> Option<ActiveProfile<'_>> {
        self.flow_cal
            .active
            .as_ref()
            .map(|(id, beverage)| ActiveProfile {
                id,
                beverage: *beverage,
            })
    }

    /// What Crema writes for the active profile on machine `serial`.
    pub(crate) fn flow_cal_desired_raw(&self, serial: u32) -> Option<u32> {
        let control = self.flow_cal.state.control(serial)?;
        let active = self.flow_cal_active();
        let has_rows = active.is_some_and(|a| self.flow_cal.state.has_accepted_rows(serial, a.id));
        control.desired_raw(active, self.flow_cal_build(), has_rows)
    }

    /// A write is sent or wanted and not yet confirmed: a shot starting now
    /// doesn't know its multiplier.
    pub(crate) fn flow_cal_unconfirmed(&self) -> bool {
        self.flow_cal.issued.is_some() || self.flow_cal.want || self.flow_cal.manual.is_some()
    }

    /// The recipe run changed: a suggestion its shots make waits for its
    /// end, so none asks for an answer between two steps (#865).
    pub(crate) fn flow_cal_follow_run(&mut self) {
        if !self.brew_session_live() {
            // The next output tells the shells to read the view again.
            self.flow_cal.dirty |= self.flow_cal.held_from.take().is_some();
        } else if self.flow_cal.held_from.is_none() {
            let serial = self.flow_cal_machine().ok();
            self.flow_cal.held_from = Some(serial.map_or(0, |s| self.flow_cal.state.next_seq(s)));
        }
    }

    fn flow_cal_changed(out: &mut CoreOutput) {
        if !out
            .events
            .iter()
            .any(|e| matches!(e, Event::FlowCalibrationChanged))
        {
            out.events.push(Event::FlowCalibrationChanged);
        }
    }

    /// Send `raw` with its read-back.
    fn flow_cal_issue(&mut self, raw: u32, profile_id: Option<String>, out: &mut CoreOutput) {
        self.flow_cal.generation += 1;
        let generation = self.flow_cal.generation;
        self.flow_cal.issued = Some(Intent {
            profile_id,
            raw,
            generation,
            retry: std::mem::take(&mut self.flow_cal.retrying),
        });
        self.flow_cal.owed.push_back(Owed {
            generation,
            raw,
            recheck: false,
        });
        self.flow_cal.recheck = false;
        self.flow_cal.not_applied = None;
        while self.flow_cal.owed.len() > OWED_MAX {
            self.flow_cal.owed.pop_front();
        }
        // The read-back no longer says what the DE1 holds; a running shot's
        // multiplier is unknown (none runs: the gate is closed then).
        self.flow_cal_written();
        out.commands
            .extend(mmr_write_command(MmrRegister::CalibrationFlowMultiplier, raw, 4).commands);
        out.commands.extend(
            self.read_mmr(MmrRegister::CalibrationFlowMultiplier)
                .commands,
        );
    }

    /// The reads flow calibration owes itself: the register for a connect
    /// check that has no read on this link yet (a ledger seeded mid-link, a
    /// first arming), and a second read of the newest write whose read-back
    /// went missing. Reads need this link's state (a flash refuses them in
    /// `read_mmr`, and a remote has no machine to check).
    fn flow_cal_reads(&mut self, gate: &WriteGate, out: &mut CoreOutput) {
        if !self.link.state_seen {
            return;
        }
        let check_read = !self.flow_cal.checked
            && self.flow_cal.last_read.is_none()
            && !self.flow_cal.check_read_sent
            && self.flow_cal_serial().is_some();
        if check_read {
            self.flow_cal.check_read_sent = true;
            out.commands.extend(
                self.read_mmr(MmrRegister::CalibrationFlowMultiplier)
                    .commands,
            );
        }
        if self.flow_cal.recheck && gate.hold().is_none() {
            if let Some(issued) = self.flow_cal.issued.as_ref() {
                let owed = Owed {
                    generation: issued.generation,
                    raw: issued.raw,
                    recheck: true,
                };
                self.flow_cal.recheck = false;
                self.flow_cal.owed.push_back(owed);
                out.commands.extend(
                    self.read_mmr(MmrRegister::CalibrationFlowMultiplier)
                        .commands,
                );
            } else {
                self.flow_cal.recheck = false;
            }
        }
    }

    /// Send what is due, if the machine allows. Runs after every input:
    /// notifications, ticks, a desired-profile change and every action.
    pub(crate) fn flow_cal_pump(&mut self, out: &mut CoreOutput) {
        if std::mem::take(&mut self.flow_cal.dirty) {
            Self::flow_cal_changed(out);
        }
        // A profile activation is a write trigger (§5.1).
        let desired = self.flow_cal_desired_profile();
        if desired.as_ref().map(|d| &d.0) != self.flow_cal.active.as_ref().map(|a| &a.0) {
            self.flow_cal.active = desired;
            // Another profile's write that didn't take no longer describes
            // what Crema wants.
            if self.flow_cal.not_applied.take().is_some() {
                Self::flow_cal_changed(out);
            }
            if let Some(serial) = self.flow_cal_serial() {
                if let Some(active) = self.flow_cal.active.clone() {
                    self.flow_cal
                        .state
                        .control_mut(serial)
                        .note_profile(ActiveProfile {
                            id: &active.0,
                            beverage: active.1,
                        });
                }
                self.flow_cal.want = true;
            }
        } else if let Some((_, beverage)) = desired {
            // An edit can change the active profile's beverage type.
            if let Some(active) = self.flow_cal.active.as_mut() {
                active.1 = beverage;
            }
        }
        // A state request ignored too long no longer holds the writes.
        if self
            .flow_cal
            .requested
            .is_some_and(|(_, _, until)| self.clock >= until)
        {
            self.flow_cal.requested = None;
        }
        // A connect check still owed (a ledger seeded after the read, or the
        // serial landing late).
        self.flow_cal_connect_check(out);
        let gate = self.flow_cal_gate();
        self.flow_cal_reads(&gate, out);
        // A user's write on a hands-off (or unidentified) machine.
        if let Some(raw) = self.flow_cal.manual {
            match gate.hold() {
                None => {
                    self.flow_cal.manual = None;
                    self.flow_cal_issue(raw, None, out);
                }
                Some(hold) if !hold.waits() => self.flow_cal.manual = None,
                Some(_) => {}
            }
        }
        if !self.flow_cal.want {
            return;
        }
        let Some(serial) = self.flow_cal_serial() else {
            self.flow_cal.want = false;
            self.flow_cal.retrying = false;
            return;
        };
        if let Some(active) = self.flow_cal.active.clone() {
            let has_rows = self.flow_cal.state.has_accepted_rows(serial, &active.0);
            let control = self.flow_cal.state.control_mut(serial);
            if control.managed()
                && control.freeze_auto_start(
                    ActiveProfile {
                        id: &active.0,
                        beverage: active.1,
                    },
                    has_rows,
                )
            {
                Self::flow_cal_changed(out);
            }
        }
        let desired = self.flow_cal_desired_raw(serial);
        let current = self
            .flow_cal
            .issued
            .as_ref()
            .map(|i| i.raw)
            .or_else(|| self.flow_cal.state.control(serial)?.last_verified_raw);
        let empty = MachineControl::default();
        let control = self.flow_cal.state.control(serial).unwrap_or(&empty);
        match decide_write(control, desired, current, &gate, self.flow_cal.checked) {
            Ok(raw) => {
                self.flow_cal.want = false;
                let profile_id = self.flow_cal.active.as_ref().map(|a| a.0.clone());
                self.flow_cal.state.control_mut(serial).sent(raw);
                self.flow_cal_issue(raw, profile_id, out);
                Self::flow_cal_changed(out);
            }
            Err(hold) if hold.waits() => {}
            // Nothing to write after all (the DE1 holds it, hands-off, no
            // value, a change waiting for the user): no retry is owed, and a
            // write that didn't take is no longer what Crema wants.
            Err(_) => {
                self.flow_cal.want = false;
                self.flow_cal.retrying = false;
                if self.flow_cal.not_applied.take().is_some() {
                    Self::flow_cal_changed(out);
                }
            }
        }
    }

    /// A state report: a state request Crema wrote is answered once the
    /// machine reports the state asked for, or a flow other than the one it
    /// was in (an Idle on the way, as when a flow is bounced, is not).
    pub(crate) fn flow_cal_state_report(&mut self, state: MachineState) {
        if let Some((asked, from, _)) = self.flow_cal.requested {
            let quiet = matches!(state, MachineState::Idle | MachineState::Sleep);
            if state == asked || (!quiet && Some(state) != from) {
                self.flow_cal.requested = None;
            }
        }
    }

    /// A `CalibrationFlowMultiplier` read (raw thousandths): the link's
    /// read-back, the connect check on the link's first read, and the
    /// comparison with the newest write.
    pub(crate) fn flow_cal_on_read(&mut self, raw: u32, out: &mut CoreOutput) {
        self.flow_cal.last_read = Some(raw);
        // The DE1 reads something else now: the write that didn't take no
        // longer describes it.
        if self
            .flow_cal
            .not_applied
            .as_ref()
            .is_some_and(|n| n.reads != raw)
        {
            self.flow_cal.not_applied = None;
            Self::flow_cal_changed(out);
        }
        // The DE1 answers reads in order: this is the front write's
        // read-back when it holds that write's value. An older write's
        // read-back never confirms a newer one, even with the same value.
        let newest = self.flow_cal.issued.as_ref().map(|i| i.generation);
        let mut failed = false;
        let confirms = newest.map(|newest| match self.flow_cal.owed.pop_front() {
            Some(owed) if owed.raw == raw => owed.generation == newest,
            Some(owed) => {
                // A lost or failed write (or a read sent before it). A
                // second read of the newest write that still disagrees
                // means it didn't land.
                failed = owed.recheck;
                // (After a failed recheck the write is dropped below, and
                // a recheck with no write waiting reads nothing.)
                if self.flow_cal.owed.is_empty() {
                    self.flow_cal.recheck = true;
                }
                false
            }
            None => false,
        });
        match confirms {
            Some(true) => {
                self.flow_cal.issued = None;
                self.flow_cal.owed.clear();
                self.flow_cal.recheck = false;
                self.flow_cal.not_applied = None;
                self.flow_cal.readback = Some(raw);
            }
            // A write waits: not what the DE1 will hold.
            Some(false) if !failed => {}
            // The newest write didn't land: the DE1 holds `raw`, read with
            // nothing else owed. Write once more on the next trigger.
            _ => {
                if failed {
                    let dropped = self.flow_cal.issued.take();
                    let retry = dropped.as_ref().is_some_and(|i| !i.retry);
                    self.flow_cal.owed.clear();
                    self.flow_cal.want |= retry;
                    self.flow_cal.retrying = retry;
                    // The retry didn't land either: tell the user, and wait
                    // for them (or the next trigger).
                    if let Some(intent) = dropped.filter(|i| i.retry) {
                        self.flow_cal.not_applied = Some(NotApplied {
                            profile_id: intent.profile_id,
                            wanted: intent.raw,
                            reads: raw,
                        });
                        Self::flow_cal_changed(out);
                    }
                }
                self.flow_cal.readback = Some(raw).filter(|r| *r > 0);
            }
        }
        let confirms = confirms.filter(|_| !failed);
        if !self.flow_cal.checked {
            self.flow_cal_connect_check(out);
            return;
        }
        let Some(serial) = self.flow_cal_serial() else {
            return;
        };
        let desired = self.flow_cal_desired_raw(serial);
        let active = self.flow_cal.active.as_ref().map(|a| a.0.clone());
        if !self
            .flow_cal
            .state
            .control(serial)
            .is_some_and(MachineControl::managed)
        {
            return;
        }
        let control = self.flow_cal.state.control_mut(serial);
        match control.readback(raw, confirms, active.as_deref(), desired) {
            ReadbackOutcome::Verified | ReadbackOutcome::OutsideChange => {
                Self::flow_cal_changed(out);
            }
            ReadbackOutcome::HandsOff | ReadbackOutcome::Unchanged | ReadbackOutcome::Stale => {}
        }
    }

    /// The connect check (§5.3), once per link: on the register's first read
    /// once the machine is identified. Run again when the serial or model
    /// lands after the read.
    pub(crate) fn flow_cal_connect_check(&mut self, out: &mut CoreOutput) {
        if self.flow_cal.checked {
            return;
        }
        let Some(read) = self.flow_cal.last_read else {
            return;
        };
        match self.flow_cal_machine() {
            Ok(_) => {}
            // Not identified yet: the serial or model read runs it.
            Err(FlowCalMachine::NotConnected) => return,
            // Never calibrated: nothing to check on this link.
            Err(_) => {
                self.flow_cal.checked = true;
                return;
            }
        }
        let Some(serial) = self.flow_cal_serial() else {
            return;
        };
        self.flow_cal.checked = true;
        if let Some(active) = self.flow_cal.active.clone() {
            self.flow_cal
                .state
                .control_mut(serial)
                .note_profile(ActiveProfile {
                    id: &active.0,
                    beverage: active.1,
                });
        }
        if !self
            .flow_cal
            .state
            .control(serial)
            .is_some_and(MachineControl::managed)
        {
            return;
        }
        let desired = self.flow_cal_desired_raw(serial);
        let active = self.flow_cal.active.as_ref().map(|a| a.0.clone());
        let control = self.flow_cal.state.control_mut(serial);
        let outcome = control.connect_check(read, None, active.as_deref(), desired);
        // Only Crema's own value on the DE1 lets it write (§5.3).
        self.flow_cal.want = outcome == ConnectCheck::Own;
        if outcome != ConnectCheck::HandsOff {
            Self::flow_cal_changed(out);
        }
    }

    /// The serial or the model landed: a read that arrived first can be
    /// checked now.
    pub(crate) fn flow_cal_identity_read(&mut self, out: &mut CoreOutput) {
        self.flow_cal_connect_check(out);
    }

    /// A user's write of `raw` from the manual setters. On a managed machine
    /// it is the machine default (clamped to its range) and goes out when it
    /// applies to the active profile; on a hands-off or unidentified machine
    /// it goes out as it is, once the machine is quiet.
    pub(crate) fn flow_cal_user_write(&mut self, raw: u32, at_ms: Option<u64>) -> CoreOutput {
        let mut out = CoreOutput::default();
        if self.read_only {
            return out;
        }
        if let Some(serial) = self.flow_cal_serial().filter(|s| {
            self.flow_cal
                .state
                .control(*s)
                .is_some_and(MachineControl::managed)
        }) {
            let build = self.flow_cal_build();
            self.flow_cal
                .state
                .control_mut(serial)
                .set_default(raw, at_ms, build);
            self.flow_cal.want = true;
            Self::flow_cal_changed(&mut out);
        } else {
            self.flow_cal.manual = Some(raw);
        }
        self.flow_cal_pump(&mut out);
        out
    }

    /// A completed batch for `profile_id` (of `beverage`) on machine
    /// `serial`, from `shot` (its id and completion time, unix ms).
    pub(crate) fn flow_cal_batch(
        &mut self,
        serial: u32,
        profile_id: &str,
        beverage: BeverageType,
        update: &BatchUpdate,
        shot: (&str, u64),
        out: &mut CoreOutput,
    ) {
        if self.flow_cal_serial() != Some(serial) {
            return;
        }
        let Some(check) = self.flow_cal.state.last_check(serial, profile_id) else {
            return;
        };
        let build = self.flow_cal_build();
        let profile = ActiveProfile {
            id: profile_id,
            beverage,
        };
        let control = self.flow_cal.state.control_mut(serial);
        control.note_profile(profile);
        let outcome = control.batch(
            profile,
            update,
            check.through_seq,
            shot.0,
            Some(shot.1),
            build,
        );
        if outcome != BatchOutcome::Ignored {
            Self::flow_cal_changed(out);
        }
        // A new value is a write trigger; it writes only when it is the
        // active profile's (the write is always the active profile's).
        if matches!(outcome, BatchOutcome::Applied { .. }) {
            self.flow_cal.want = true;
        }
    }

    /// After a user action on machine `serial`: arm a newly managed machine,
    /// and write what is due. A machine the action left hands-off gets its
    /// machine default once, and its next arming adopts again.
    fn flow_cal_after_action(&mut self, serial: u32, at_ms: u64, out: &mut CoreOutput) {
        Self::flow_cal_changed(out);
        // The action changed what Crema wants: a write that didn't take
        // describes the old wish.
        self.flow_cal.not_applied = None;
        let build = self.flow_cal_build();
        let readback = self
            .flow_cal
            .readback
            .filter(|_| self.flow_cal.issued.is_none());
        let control = self.flow_cal.state.control_mut(serial);
        if control.managed() {
            if control.last_verified_raw.is_none() {
                // First arming (§3.2): adopt the register as confirmed on
                // this link, else read it.
                match readback {
                    Some(r) => {
                        control.adopt(r, Some(at_ms));
                    }
                    None => {
                        // The next read is the connect check's.
                        self.flow_cal.checked = false;
                        self.flow_cal.last_read = None;
                        self.flow_cal.check_read_sent = false;
                        self.flow_cal_pump(out);
                        return;
                    }
                }
            }
            self.flow_cal.want = true;
        } else {
            let had = control.last_verified_raw.take();
            control.in_flight.clear();
            control.attention = None;
            let raw = control.machine_default.map(|d| write_raw(d, build));
            if raw.is_some() && raw != had {
                self.flow_cal.manual = raw;
            }
            self.flow_cal.want = false;
        }
        self.flow_cal_pump(out);
    }

    /// The beverage type Crema knows for `profile_id` on machine `serial`.
    pub(crate) fn flow_cal_beverage(&self, serial: u32, profile_id: &str) -> Option<BeverageType> {
        if let Some((id, beverage)) = &self.flow_cal.active
            && id == profile_id
        {
            return Some(*beverage);
        }
        let p = self.flow_cal.state.control(serial)?.profile(profile_id)?;
        Some(if p.espresso {
            BeverageType::Espresso
        } else {
            BeverageType::Pourover
        })
    }

    /// Turn Auto flow calibration on or off (§3.1). On applies each waiting
    /// batch; off, profiles without a Fixed value go back to the machine
    /// default. `now_ms` is the wall clock, unix ms. Nothing on a remote, an
    /// unidentified machine or with no ledger.
    pub fn flow_cal_set_switch(&mut self, on: bool, now_ms: u64) -> CoreOutput {
        let mut out = CoreOutput::default();
        let Some(serial) = self.flow_cal_serial() else {
            return out;
        };
        let build = self.flow_cal_build();
        let ids: Vec<String> = self
            .flow_cal
            .state
            .control(serial)
            .map(|c| c.profiles.keys().cloned().collect())
            .unwrap_or_default();
        let waiting: std::collections::BTreeMap<String, (u64, BatchUpdate)> = ids
            .into_iter()
            .filter_map(|id| {
                let w = self.flow_cal.state.waiting_check(serial, &id)?;
                Some((id, w))
            })
            .collect();
        self.flow_cal
            .state
            .control_mut(serial)
            .set_switch(on, Some(now_ms), build, |id| waiting.get(id).copied());
        self.flow_cal_after_action(serial, now_ms, &mut out);
        out
    }

    /// Set `profile_id`'s Fixed value (`Some`, clamped to 0.5 to
    /// `min(2.7, cap)`), or turn it off (`None`: Auto with the switch on, the
    /// machine default with it off). Applies whether the switch is on or off.
    pub fn flow_cal_set_fixed(
        &mut self,
        profile_id: &str,
        multiplier: Option<f32>,
        now_ms: u64,
    ) -> CoreOutput {
        let mut out = CoreOutput::default();
        let Some(serial) = self.flow_cal_serial() else {
            return out;
        };
        let milli = match multiplier {
            Some(m) => match to_milli(m) {
                Some(v) => Some(v),
                None => return out,
            },
            None => None,
        };
        let build = self.flow_cal_build();
        self.flow_cal
            .state
            .control_mut(serial)
            .set_fixed(profile_id, milli, Some(now_ms), build);
        self.flow_cal_after_action(serial, now_ms, &mut out);
        out
    }

    /// Set the machine default (clamped to 0.35 to the cap), recorded in its
    /// history. On a hands-off machine it is written as it is.
    pub fn flow_cal_set_machine_default(&mut self, multiplier: f32, now_ms: u64) -> CoreOutput {
        let Some(raw) = to_milli(multiplier) else {
            return CoreOutput::default();
        };
        let (lo, hi) = default_range_milli(self.flow_cal_build());
        self.flow_cal_user_write(raw.clamp(lo, hi), Some(now_ms))
    }

    /// Relearn `profile_id` (Auto only): its value goes back to its start
    /// value and its batches start over.
    pub fn flow_cal_relearn(&mut self, profile_id: &str, now_ms: u64) -> CoreOutput {
        let mut out = CoreOutput::default();
        let Some(serial) = self.flow_cal_serial() else {
            return out;
        };
        let Some(beverage) = self.flow_cal_beverage(serial, profile_id) else {
            return out;
        };
        let profile = ActiveProfile {
            id: profile_id,
            beverage,
        };
        if self
            .flow_cal
            .state
            .control_mut(serial)
            .relearn(profile, Some(now_ms))
            .is_none()
        {
            return out;
        }
        self.flow_cal.state.restart_batches(serial, profile_id);
        self.flow_cal_after_action(serial, now_ms, &mut out);
        out
    }

    /// Undo the newest change of `profile_id` (`None`: the machine
    /// default).
    pub fn flow_cal_undo(&mut self, profile_id: Option<&str>, now_ms: u64) -> CoreOutput {
        let mut out = CoreOutput::default();
        let Some(serial) = self.flow_cal_serial() else {
            return out;
        };
        if self
            .flow_cal
            .state
            .control_mut(serial)
            .undo(profile_id, Some(now_ms))
            .is_none()
        {
            return out;
        }
        self.flow_cal_after_action(serial, now_ms, &mut out);
        out
    }

    /// Settle a change made outside Crema: `keep` takes the DE1's value as
    /// the profile's own (or the machine default's); otherwise Crema's value
    /// goes back.
    pub fn flow_cal_resolve_attention(&mut self, keep: bool, now_ms: u64) -> CoreOutput {
        let mut out = CoreOutput::default();
        let Some(serial) = self.flow_cal_serial() else {
            return out;
        };
        let profile_id = self
            .flow_cal
            .state
            .control(serial)
            .and_then(|c| c.attention.as_ref())
            .and_then(|a| a.profile_id.clone());
        let beverage = profile_id
            .as_deref()
            .and_then(|id| self.flow_cal_beverage(serial, id));
        if !self
            .flow_cal
            .state
            .control_mut(serial)
            .resolve_attention(keep, beverage, Some(now_ms))
        {
            return out;
        }
        self.flow_cal_after_action(serial, now_ms, &mut out);
        out
    }

    /// Try again after a write and its retry didn't land: a write trigger
    /// like any other. The write goes through the same decision and gate
    /// (a managed, checked link with its state heard, Idle or Sleep, nothing
    /// running, no request outstanding), so it may wait for the machine to go
    /// quiet, and it is retried once more if it fails. Nothing on a remote,
    /// with no ledger, or with nothing to try again.
    pub fn flow_cal_try_again(&mut self) -> CoreOutput {
        let mut out = CoreOutput::default();
        if self.flow_cal_serial().is_none() || self.flow_cal.not_applied.take().is_none() {
            return out;
        }
        Self::flow_cal_changed(&mut out);
        self.flow_cal.retrying = false;
        self.flow_cal.want = true;
        self.flow_cal_pump(&mut out);
        out
    }

    /// Hide `profile_id`'s suggestion card ("Not now"). After two, it gets
    /// no more cards.
    pub fn flow_cal_dismiss_suggestion(&mut self, profile_id: &str) -> CoreOutput {
        let mut out = CoreOutput::default();
        let Some(serial) = self.flow_cal_serial() else {
            return out;
        };
        if self
            .flow_cal
            .state
            .control_mut(serial)
            .dismiss_suggestion(profile_id)
        {
            Self::flow_cal_changed(&mut out);
        }
        out
    }

    /// The flow-calibration view of the connected DE1.
    #[must_use]
    pub fn flow_cal_view(&self) -> FlowCalView {
        let build = self.flow_cal_build();
        let cap = fw_cap_milli(build);
        let (fixed_min, fixed_max) = fixed_range_milli(build);
        let (default_min, _) = default_range_milli(build);
        let machine = match self.flow_cal_machine() {
            // A remote's own state isn't the hub's: shells hide it.
            _ if self.read_only => FlowCalMachine::Remote,
            Ok(_) if !self.flow_cal.ledger_ok => FlowCalMachine::NoLedger,
            Ok(_) => FlowCalMachine::Ready,
            Err(m) => m,
        };
        let serial = self.flow_cal_machine().ok();
        let empty = MachineControl::default();
        let control = serial
            .and_then(|s| self.flow_cal.state.control(s))
            .unwrap_or(&empty);
        let applying = self
            .flow_cal
            .issued
            .as_ref()
            .map(|i| i.raw)
            .or(self.flow_cal.manual)
            .or_else(|| {
                let s = serial?;
                self.flow_cal
                    .want
                    .then(|| self.flow_cal_desired_raw(s))
                    .flatten()
                    .filter(|r| Some(*r) != control.last_verified_raw)
            });
        let shot = self.flow_cal_shot_multiplier();
        let in_shot = self.monitor.is_shot_in_progress() || self.post_shot_settle.is_some();
        let mut ids: Vec<String> = control.profiles.keys().cloned().collect();
        if let Some((id, _)) = &self.flow_cal.active
            && !ids.contains(id)
        {
            ids.push(id.clone());
        }
        let profiles = ids
            .iter()
            .filter_map(|id| {
                let beverage = serial.and_then(|s| self.flow_cal_beverage(s, id))?;
                Some(self.flow_cal_profile_view(
                    serial?,
                    control,
                    ActiveProfile { id, beverage },
                    applying,
                ))
            })
            .collect();
        let mut view = FlowCalView {
            machine,
            remote: self.read_only,
            switch_on: control.switch_on,
            managed: control.managed(),
            machine_default: control.machine_default,
            machine_history: control.history.clone(),
            cap,
            fixed_min,
            fixed_max,
            default_min,
            read_back: self.flow_cal.readback,
            applying,
            attention: control.attention.clone(),
            // Only the active profile's (or the machine default's).
            not_applied: self.flow_cal.not_applied.clone().filter(|n| {
                n.profile_id.is_none()
                    || n.profile_id == self.flow_cal.active.as_ref().map(|a| a.0.clone())
            }),
            shot_multiplier: in_shot.then_some(shot).flatten(),
            in_shot,
            active_profile_id: self.flow_cal.active.as_ref().map(|a| a.0.clone()),
            profiles,
            copy: None,
        };
        // The words, from the finished view.
        let copies: Vec<FlowCalProfileCopy> = view
            .profiles
            .iter()
            .map(|p| profile_copy(p, &view))
            .collect();
        for (p, c) in view.profiles.iter_mut().zip(copies) {
            p.copy = Some(c);
        }
        // A scale that's ready: connected and identified, its link not gone.
        let scale_ready = self.scale.codec.is_some() && !self.scale_link().is_gone();
        view.copy = Some(machine_copy(&view, scale_ready));
        view
    }

    fn flow_cal_profile_view(
        &self,
        serial: u32,
        control: &MachineControl,
        profile: ActiveProfile<'_>,
        applying: Option<u32>,
    ) -> FlowCalProfileView {
        let state = &self.flow_cal.state;
        let build = self.flow_cal_build();
        let own = control.profile(profile.id);
        let mode = control.mode(profile);
        let has_rows = state.has_accepted_rows(serial, profile.id);
        let value = control.value_for(Some(profile), has_rows);
        let pending = state.pending_batch(serial, profile.id);
        let pending_shots = u32::try_from(pending.rows).unwrap_or(u32::MAX);
        let applied = own.and_then(|p| p.applied_seq);
        let suggestion = state
            .waiting_check(serial, profile.id)
            .filter(|(seq, _)| applied.is_none_or(|a| a < *seq))
            .filter(|(seq, _)| self.flow_cal.held_from.is_none_or(|from| *seq < from))
            .and_then(|(_, u)| to_milli(u.value))
            .filter(|_| mode == FlowCalMode::Default);
        let active = self
            .flow_cal
            .active
            .as_ref()
            .is_some_and(|a| a.0 == profile.id);
        let attention = control.attention.as_ref().filter(|a| {
            a.profile_id.as_deref() == Some(profile.id) || (active && a.profile_id.is_none())
        });
        let status = if mode == FlowCalMode::Ineligible {
            FlowCalStatus::Unavailable
        } else if let Some(a) = attention {
            FlowCalStatus::Attention {
                reads: a.reads,
                expects: a.expects,
            }
        } else if let Some(n) = self.flow_cal.not_applied.as_ref().filter(|n| {
            active && control.managed() && n.profile_id.as_deref().is_none_or(|id| id == profile.id)
        }) {
            FlowCalStatus::NotApplied {
                wanted: n.wanted,
                reads: n.reads,
            }
        } else if let Some(to) = applying.filter(|_| active && control.managed()) {
            FlowCalStatus::Applying {
                from: self.flow_cal.readback,
                to,
            }
        } else {
            match mode {
                FlowCalMode::Fixed => FlowCalStatus::Fixed,
                FlowCalMode::Default => suggestion.map_or(FlowCalStatus::MachineDefault, |value| {
                    FlowCalStatus::Suggests { value }
                }),
                FlowCalMode::Ineligible => FlowCalStatus::Unavailable,
                FlowCalMode::Auto => self.flow_cal_auto_status(serial, profile.id, pending_shots),
            }
        };
        FlowCalProfileView {
            profile_id: profile.id.to_owned(),
            mode,
            value,
            write: value.map(|v| write_raw(v, build)),
            status,
            pending_shots,
            suggestion,
            card_shot_id: own.and_then(|p| p.card.clone()),
            fixed: own.and_then(|p| p.fixed),
            unusually_high: value.is_some_and(|v| v > UNUSUALLY_HIGH_MILLI),
            above_cap: value.is_some_and(|v| v > fw_cap_milli(build)),
            history: own.map(|p| p.history.clone()).unwrap_or_default(),
            copy: None,
        }
    }

    /// An Auto profile's row.
    fn flow_cal_auto_status(&self, serial: u32, profile_id: &str, pending: u32) -> FlowCalStatus {
        let state = &self.flow_cal.state;
        if let Some(reason) = state.cant_learn(serial, profile_id) {
            return FlowCalStatus::CantLearn { reason };
        }
        if state
            .last_row(serial, profile_id)
            .and_then(|r| r.rejection())
            == Some(FlowCalRejection::NoScale)
        {
            return FlowCalStatus::PausedNoScale;
        }
        let own = state.control(serial).and_then(|c| c.profile(profile_id));
        // Accepted rows after the last check that the batch doesn't take: a
        // profile edit, firmware or rule change started it over.
        let after = state.last_check(serial, profile_id).map(|c| c.through_seq);
        let accepted_after = state
            .rows(serial)
            .iter()
            .filter(|r| r.profile_id.as_deref() == Some(profile_id) && r.ideal().is_some())
            .filter(|r| after.is_none_or(|s| r.seq > s))
            .count();
        if u32::try_from(accepted_after).unwrap_or(u32::MAX) > pending {
            return FlowCalStatus::MeasuringAgain;
        }
        if !own.is_some_and(|p| p.learned) {
            return FlowCalStatus::Learning { shots: pending };
        }
        match own.and_then(|p| p.history.last()) {
            Some(h) if h.source == de1_domain::flow_cal_control::FlowCalSource::Auto => {
                FlowCalStatus::Changed {
                    old: h.old,
                    new: h.new.unwrap_or_default(),
                    at_ms: h.at_ms,
                }
            }
            _ => FlowCalStatus::Settled,
        }
    }

    /// What the ledger says about stored shot `shot_id` (§9.6.6): counted
    /// or why not, and its place in its batch. Read-only; `None` when the
    /// ledger has no row for it.
    #[must_use]
    pub fn flow_cal_shot_note(&self, shot_id: &str) -> Option<ShotNote> {
        self.flow_cal.state.shot_note(shot_id)
    }

    /// [`flow_cal_shot_note`](Self::flow_cal_shot_note) as JSON (`null`
    /// when there is none).
    #[must_use]
    pub fn flow_cal_shot_note_json(&self, shot_id: &str) -> String {
        serde_json::to_string(&self.flow_cal_shot_note(shot_id))
            .unwrap_or_else(|_| "null".to_owned())
    }

    /// What the shot line adds after "Flow ×v" for stored shot `shot_id` of
    /// profile `profile_id` (§9.6.6): its note, read in the profile's mode
    /// now. Read-only.
    #[must_use]
    pub fn flow_cal_shot_line(&self, shot_id: &str, profile_id: Option<&str>) -> FlowCalShotLine {
        let mode = profile_id.and_then(|id| {
            let serial = self.flow_cal_machine().ok()?;
            let control = self.flow_cal.state.control(serial)?;
            let beverage = self.flow_cal_beverage(serial, id)?;
            Some(control.mode(ActiveProfile { id, beverage }))
        });
        FlowCalShotLine {
            suffix: shot_line_suffix(
                self.flow_cal_shot_note(shot_id).as_ref(),
                mode,
                profile_id.unwrap_or_default(),
            ),
        }
    }

    /// [`flow_cal_shot_line`](Self::flow_cal_shot_line) as JSON.
    #[must_use]
    pub fn flow_cal_shot_line_json(&self, shot_id: &str, profile_id: Option<&str>) -> String {
        serde_json::to_string(&self.flow_cal_shot_line(shot_id, profile_id))
            .unwrap_or_else(|_| r#"{"suffix":""}"#.to_owned())
    }

    /// [`flow_cal_view`](Self::flow_cal_view) as JSON.
    #[must_use]
    pub fn flow_cal_view_json(&self) -> String {
        serde_json::to_string(&self.flow_cal_view()).unwrap_or_else(|_| "{}".to_owned())
    }
}
