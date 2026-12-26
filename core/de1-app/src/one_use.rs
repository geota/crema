//! The one-use permission to send a machine-state request nobody is tapping
//! for at that moment: a wake, a sleep, or the water after a shot (#864).
//!
//! A shell's writes queue before they reach the DE1. So the core only
//! *prepares* such a request: the write carries a token
//! ([`Command::WriteCharacteristic`]'s `token`), and the shell asks
//! [`CremaCore::accept_request`] as the write leaves the queue. The core
//! checks everything again there and answers yes at most once. A write that
//! then fails, or may have, is not sent again by the shell.
//!
//! One slot holds the preparation, whoever it is for ([`PreparedFor`]).
//! Any request, start or state change, a lost link, a mirror and a reset
//! empty it. Each kind has its own rules at both ends:
//!
//! - **Power** ([`crate::power`]): a wake or sleep belongs to the standing
//!   intent and dies with it. A refused one is prepared again while its
//!   intent stands.
//! - **Water** ([`CremaCore::prepare_follow_water`]): one HotWater write to
//!   a DE1 reported Idle, inside its deadline. It is never held for later,
//!   never goes by way of Idle and never brings a settings packet along. It
//!   never takes a slot in use, and any wake or sleep ask drops it. Refused,
//!   it is gone. This is its only way out: `request_state` has no initiator
//!   for it. Whether this shot may have it is [`crate::water_follow`]'s
//!   rule, read at both ends.

use std::time::Duration;

use de1_protocol::MachineState;

use crate::machine_requests::push_requested_state;
use crate::{CoreOutput, CremaCore};

/// Whom a request was prepared for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PreparedFor {
    /// The power intent with this id.
    Power(u32),
    /// The water after a shot, to be let out by this time.
    Water { until: Duration },
}

/// A request in the shell's queue: it has no write accounting until its
/// token is accepted.
#[derive(Debug)]
pub(crate) struct Prepared {
    pub(crate) state: MachineState,
    pub(crate) token: String,
    pub(crate) whom: PreparedFor,
}

impl CremaCore {
    /// The shell asks for every prepared request's admission
    /// ([`accept_request`](Self::accept_request)) as its write leaves the
    /// queue. Off by default; a shell turns it on once. Without it a wake or
    /// sleep goes out at once, and the water after a shot never does.
    pub fn set_transport_admission(&mut self, on: bool) {
        self.power_auth.transport_admission = on;
        if !on {
            self.invalidate_prepared_state();
        }
    }

    /// The core is set aside (a replay): nothing prepared before it may go
    /// out after.
    pub fn drop_prepared_request(&mut self) {
        self.invalidate_prepared_state();
    }

    /// The shell's final admission, at transport entry, for the request whose
    /// write named `token` ([`Command::WriteCharacteristic`]'s `token`). `latest`: the
    /// state byte the link last reported, which it can know before the core
    /// does. False: the write is dropped. A token another preparation
    /// replaced changes nothing. `behind`: a state report or a cup-scale
    /// reading has reached the shell and not this core yet. It may be the
    /// cup coming off, so no water goes ahead of it.
    pub fn accept_request(
        &mut self,
        token: &str,
        now: Duration,
        latest: Option<u8>,
        behind: bool,
    ) -> bool {
        match self.prepared_for(token) {
            Some(PreparedFor::Power(_)) => self.accept_power_at(token, now, latest),
            Some(PreparedFor::Water { until }) => {
                self.clock = self.clock.max(now);
                let yes = !behind && self.accept_follow_water(until, latest);
                self.invalidate_prepared_state();
                self.follow_answered(yes);
                yes
            }
            None => false,
        }
    }

    /// Prepare the water after a shot, to be let out by `until`. False, with
    /// nothing written, unless [`follow_water_may_go`](Self::follow_water_may_go).
    pub(crate) fn prepare_follow_water(&mut self, until: Duration, out: &mut CoreOutput) -> bool {
        if !self.power_auth.transport_admission
            || self.state_prepared()
            || !self.follow_water_may_go(until)
        {
            return false;
        }
        // The time as well as the number: a core built anew counts from
        // zero, and the old one's write may still be queued.
        let token = format!(
            "water-{}-{}",
            self.clock.as_millis(),
            self.next_token_number()
        );
        push_requested_state(MachineState::HotWater, Some(token.clone()), out);
        self.set_prepared(Prepared {
            state: MachineState::HotWater,
            token,
            whom: PreparedFor::Water { until },
        });
        true
    }

    /// The water's own rules, at both ends: after a shot that allows it,
    /// inside its deadline, to a DE1 reported Idle on this link, with no
    /// other request, start, upload, firmware flash, wake or sleep pending,
    /// nor a withdrawn wake or sleep that may still take effect.
    fn follow_water_may_go(&self, until: Duration) -> bool {
        self.follow_shot_allows()
            && self.clock <= until
            && self
                .last_state
                .is_some_and(|i| i.state == MachineState::Idle)
            && self.power_intent().is_none()
            && !self.power_in_flight()
            && self.quiet_dispatch_ready()
    }

    /// The preparation is used up whatever the answer.
    fn accept_follow_water(&mut self, until: Duration, latest: Option<u8>) -> bool {
        self.invalidate_prepared_state();
        if latest != Some(MachineState::Idle as u8) || !self.follow_water_may_go(until) {
            return false;
        }
        self.note_state_written(MachineState::HotWater);
        true
    }

    /// A wake or sleep was asked for: the water must not go ahead of it.
    pub(crate) fn drop_prepared_water(&mut self) {
        self.withdraw_water_follow(Some(de1_domain::water_follow::FollowWait::Missed));
        if self.prepared_water_until().is_some() {
            self.invalidate_prepared_state();
        }
    }

    /// A water nobody asked for in time (its write never left the queue)
    /// stops holding the slot.
    pub(crate) fn expire_prepared_water(&mut self) {
        if self
            .prepared_water_until()
            .is_some_and(|until| self.clock > until)
        {
            self.invalidate_prepared_state();
        }
    }
}
