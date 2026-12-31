//! The first-step guard on the machine: the 2 s step
//! [`de1_domain::with_first_step_guard`] puts in front of 16 built-in
//! profiles on DE1 firmware that can skip a profile's first step (X102).
//!
//! The guard exists only in what the DE1 is sent. Everything a person sees or
//! keeps (steps, history, exports, step weights) goes by the profile's own
//! steps. Three facts are kept apart:
//!
//! - **the upload in flight**: on its [`ProfileWrites`], which go nowhere
//!   unless it completes;
//! - **the program the DE1 holds** ([`FirstStep::installed`]): set by every
//!   completed upload, kept across a drop and a reset;
//! - **the running shot** ([`FirstStep::shot`]): the program's as it started.
//!
//! While a guarded shot runs, the DE1's frame 0 is the guard and its frame 1
//! the profile's first step. [`CremaCore::handle_sample`] compares the
//! machine's own frame numbers for a shot boundary (1 to 0 is a new shot) and
//! translates only what goes on to the shot monitor.
//!
//! [`ProfileWrites`]: crate::profile_sync::ProfileWrites

use de1_domain::{AssembledProfile, DomainError, Profile};
use de1_protocol::FrameEncoding;

use crate::{CoreOutput, CremaCore, assemble, frame_encoding_for};

/// A profile assembled for one machine.
#[derive(Debug)]
pub(crate) struct MachineProgram {
    pub(crate) assembled: AssembledProfile,
    pub(crate) encoding: FrameEncoding,
    /// Whether the guard is in it; `None` for a profile that takes none.
    pub(crate) guard: Option<bool>,
}

/// See the module docs.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct FirstStep {
    /// The program the DE1 holds has the guard, by the last completed upload.
    pub(crate) installed: bool,
    /// The running shot, or the last one, runs behind the guard.
    pub(crate) shot: bool,
    /// What a replay's capture or a remote's hub says instead: neither core
    /// uploaded the program its samples come from.
    told: Option<bool>,
}

impl FirstStep {
    /// A shot started: it runs the program the DE1 holds now.
    pub(crate) fn shot_started(&mut self) {
        self.shot = self.told.unwrap_or(self.installed);
    }

    /// The shot is the old core's; the rest outlives a reset.
    pub(crate) fn across_reset(self) -> Self {
        Self {
            shot: false,
            ..self
        }
    }

    /// The profile's step for the DE1's `frame` in this shot. The guard is a
    /// copy of the first step and reads as it.
    pub(crate) fn profile_step(self, frame: u8) -> u8 {
        if self.shot {
            frame.saturating_sub(1)
        } else {
            frame
        }
    }
}

impl CremaCore {
    /// Assemble `profile` as this machine must get it. Every upload and the
    /// check of what one would write come through here.
    pub(crate) fn assemble_program(
        &self,
        profile: &Profile,
        model: u32,
        default_flow_limit: bool,
    ) -> Result<MachineProgram, DomainError> {
        let encoding = frame_encoding_for(model);
        let guarded = de1_domain::with_first_step_guard(profile);
        let guard = guarded.as_ref().map(|_| !self.machine_runs_first_step());
        let sent = guarded.as_ref().filter(|_| guard == Some(true));
        Ok(MachineProgram {
            assembled: assemble(sent.unwrap_or(profile), encoding, default_flow_limit)?,
            encoding,
            guard,
        })
    }

    /// The connected machine needs no guard, by its model and the build read
    /// on this link, never one from before a drop.
    fn machine_runs_first_step(&self) -> bool {
        de1_domain::runs_first_step(
            self.de1_machine_model
                .is_some_and(de1_protocol::is_bengle_model),
            self.flow_cal.link_build,
        )
    }

    /// Tell the profile sync what this machine needs. Returns whether that
    /// changed.
    pub(crate) fn refresh_first_step(&mut self) -> bool {
        let runs = self.machine_runs_first_step();
        std::mem::replace(&mut self.profile_sync.runs_first_step, runs) != runs
    }

    /// The build or the model was read: a profile sent the other way goes
    /// out again, ahead of a start that still waits out the guard window
    /// after it.
    pub(crate) fn first_step_machine_read(&mut self, out: &mut CoreOutput) {
        if self.refresh_first_step() {
            self.start_back_to_sync(out);
            self.drive_profile_sync(out);
            self.emit_wake(out);
        }
    }

    /// A guarded shot's frame for the per-step weight exits: none on the
    /// guard, and the first step's own from the DE1's frame 1, which moves no
    /// step the shells see.
    pub(crate) fn guarded_step_weight(&mut self, machine_frame: u8) {
        if !self.first_step.shot || !self.monitor.is_shot_in_progress() {
            return;
        }
        if machine_frame == 0 {
            self.step_weight.off_profile();
        } else {
            self.step_weight
                .on_frame(self.first_step.profile_step(machine_frame));
        }
    }

    /// Whether the shot running now, or else the next one, runs behind the
    /// first-step guard: what a hub tells its remotes.
    pub fn first_step_guard(&self) -> bool {
        if self.monitor.is_shot_in_progress() {
            self.first_step.shot
        } else {
            self.first_step.told.unwrap_or(self.first_step.installed)
        }
    }

    /// The samples to come are from a program this core didn't upload: a
    /// replay's (its capture's `firstStepGuard`, false when it has none) or
    /// a remote's hub's. A shot already running follows it too, for a remote
    /// that joined in the middle. `None` goes back to this core's own uploads.
    pub fn set_first_step_guard(&mut self, told: Option<bool>) {
        self.first_step.told = told;
        if let Some(on) = told
            && self.monitor.is_shot_in_progress()
        {
            self.first_step.shot = on;
        }
    }
}
