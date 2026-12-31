//! One scale link's state in the core (#657): the codec, the link watch, the
//! Half Decent Scale negotiation, the Decent tare counter, the connect-time
//! config latch, the last raw reading and the unit-recovery throttle.
//!
//! [`CremaCore`](crate::CremaCore) holds one for the cup scale. A second
//! (dose) scale gets a second slot (#664) without touching the shot path, so
//! nothing here knows about shots: the cup-path state (the flow estimator,
//! the weight gate, auto-tare, SAW, the untared-cup latches) stays on the
//! core. The name `ScaleLink` is the link-state enum
//! ([`de1_domain::scale_trust::ScaleLink`]), so this is a slot.
//!
//! A slot is a device link the shell owns: a DE1
//! [`reset`](crate::CremaCore::reset) keeps it ([`across_de1_reset`](ScaleSlot::across_de1_reset)),
//! and only the scale's own drop path ([`disconnect`](ScaleSlot::disconnect))
//! clears it.

use std::time::Duration;

use de1_domain::scale_trust::{ScaleLink, ScaleWatch};
use de1_scale::Scale;
use de1_scale::decent_hds::HdsNegotiation;

/// The Decent Scale's first tare counter, like de1app's app-lifetime counter
/// (scales appendix F-14).
const DECENT_TARE_COUNTER_SEED: u8 = 253;

/// How long readings may still arrive from a scale told to turn off.
pub(crate) const TURN_OFF_GRACE: Duration = Duration::from_secs(5);

/// One scale link's state (see the module docs).
#[derive(Debug)]
pub(crate) struct ScaleSlot {
    /// The connected scale's codec, once identified.
    pub(crate) codec: Option<Scale>,
    /// Half Decent Scale SoftSleep negotiation for a connected Decent Scale
    /// (decaid `46e8c224`); `None` for every other scale.
    pub(crate) hds: Option<HdsNegotiation>,
    /// The link's facts: when it connected, its last reading and its failed
    /// writes ([`ScaleWatch`]).
    pub(crate) watch: ScaleWatch,
    /// The Decent Scale's next tare counter, carried across reconnects of
    /// this slot (the [`Scale`] is rebuilt on every connect) and seeded at
    /// 253 like de1app's app-lifetime counter — scales appendix F-14.
    pub(crate) decent_tare_counter: u8,
    /// Whether the one-shot connect-time config queries (`0x0a` serial /
    /// `0x0f` settings) have been issued for the connected scale. There is no
    /// scale-connected notification, so they go out on the first weight
    /// notification from a capability-bearing scale; this keeps that a single
    /// emission. Cleared by [`connect`](Self::connect) and
    /// [`disconnect`](Self::disconnect); kept across a DE1 reset.
    pub(crate) config_queried: bool,
    /// Whether the settings only newer firmware has were asked for on this
    /// link ([`Scale::query_extra_settings_command`]). They follow
    /// [`config_queried`](Self::config_queried)'s queries, whose reply tells
    /// the firmware. Cleared like it, and when the link drops with the codec
    /// kept, since a setting may change on the scale meanwhile.
    pub(crate) extras_queried: bool,
    /// The scale's latest raw reading, grams, for the auto-tare-off check
    /// when a session opens.
    pub(crate) last_reading_g: Option<f32>,
    /// The last unit-recovery nudge write, for the throttle.
    pub(crate) last_unit_recovery_write: Option<Duration>,
    /// The scale's last reported battery charge, percent: some scales send
    /// it on some frames only (the Eclair's rides the next weight). Cleared
    /// on connect and disconnect.
    pub(crate) battery_percent: Option<u8>,
    /// Which link this is: a new number on every [`connect`](Self::connect),
    /// so what was learned on one isn't read into the next.
    pub(crate) link: u32,
    /// The link dropped and the shell, getting it back with the same codec,
    /// can't write to it yet (web,
    /// [`CremaCore::scale_link_lost`](crate::CremaCore::scale_link_lost)).
    /// What is sent meanwhile goes nowhere, so its silence is no reason to
    /// send anything more (X82).
    pub(crate) link_down: bool,
    /// The DE1 went to sleep with "Turn the scale off when the DE1 sleeps"
    /// on, and the power-off still has to go out: it waits for a shot to be
    /// recorded.
    pub(crate) off_due: bool,
    /// When Crema turned this scale off for the DE1's sleep: its silence, its
    /// failed writes and its dropped link are what was asked for. Cleared by
    /// a new link, the DE1 waking, or a reading after [`TURN_OFF_GRACE`].
    pub(crate) turned_off: Option<Duration>,
}

impl Default for ScaleSlot {
    fn default() -> Self {
        Self {
            codec: None,
            hds: None,
            watch: ScaleWatch::new(),
            decent_tare_counter: DECENT_TARE_COUNTER_SEED,
            config_queried: false,
            extras_queried: false,
            last_reading_g: None,
            last_unit_recovery_write: None,
            battery_percent: None,
            link: 0,
            link_down: false,
            off_due: false,
            turned_off: None,
        }
    }
}

impl ScaleSlot {
    /// The link dropped and the shell is getting it back with this codec.
    pub(crate) fn link_lost(&mut self) {
        if let Some(scale) = &mut self.codec {
            scale.link_lost();
            self.link_down = true;
            self.off_due = false;
            self.extras_queried = false;
        }
    }

    /// Identify the scale from its advertisement and services and start a
    /// new link at `now`: the codec takes this slot's Decent tare counter, a
    /// Decent Scale gets an HDS negotiation, the connect-time queries re-arm,
    /// and the dead timeout starts (#316). An unidentified scale leaves the
    /// slot disconnected. The last reading and the recovery throttle are
    /// left as they are, as before the slot existed.
    pub(crate) fn connect(&mut self, advertised_name: &str, services: &[String], now: Duration) {
        self.link = self.link.wrapping_add(1);
        self.link_down = false;
        self.off_due = false;
        self.turned_off = None;
        self.codec = Scale::identify(advertised_name, services);
        if let Some(scale) = &mut self.codec {
            scale.seed_decent_tare_counter(self.decent_tare_counter);
        }
        self.hds = self
            .codec
            .as_ref()
            .filter(|scale| scale.label() == "Decent Scale")
            .map(|_| HdsNegotiation::new());
        // A newly connected scale has not yet been asked for its serial /
        // settings; re-arm the one-shot connect-time queries.
        self.config_queried = false;
        self.extras_queried = false;
        self.battery_percent = None;
        // The dead timeout starts at connect, so a scale that never reports
        // is caught too (#316).
        if self.codec.is_some() {
            self.watch.connect(now);
        } else {
            self.watch.disconnect();
        }
    }

    /// The scale's link dropped: clear the codec, the HDS negotiation, the
    /// last reading and the config latch. The Decent tare counter stays for
    /// the next connect, and the watch keeps a dead report reported
    /// ([`ScaleWatch::disconnect`]).
    pub(crate) fn disconnect(&mut self) {
        self.codec = None;
        self.last_reading_g = None;
        self.battery_percent = None;
        self.hds = None;
        self.link_down = false;
        self.off_due = false;
        self.turned_off = None;
        self.watch.disconnect();
        self.config_queried = false;
        self.extras_queried = false;
    }

    /// What a DE1 reset keeps of this slot: the codec, the HDS negotiation,
    /// the config latch and the watch, which needs a fresh reading at `now`
    /// before the link counts again. The last reading, the recovery throttle
    /// and the Decent tare counter start over, as before the slot existed.
    pub(crate) fn across_de1_reset(&mut self, now: Duration) -> ScaleSlot {
        let mut watch = self.watch;
        watch.woken(now);
        ScaleSlot {
            codec: self.codec.take(),
            hds: self.hds.take(),
            watch,
            config_queried: self.config_queried,
            extras_queried: self.extras_queried,
            link: self.link,
            link_down: self.link_down,
            turned_off: self.turned_off,
            ..ScaleSlot::default()
        }
    }

    /// The settings queries to send on this weight reading: the serial and
    /// settings queries on a link's first, then once the ones only newer
    /// firmware has, when the serial reply has told it. Those wait while
    /// `busy` (a shot or a water pour). Recorded as sent.
    pub(crate) fn connect_queries(&mut self, busy: bool) -> Vec<Vec<u8>> {
        if !self.config_queried {
            // Marked even for a weight-only scale, so the capability check is
            // not repeated on every weight notification.
            self.config_queried = true;
            return self.codec.as_ref().map_or_else(Vec::new, |scale| {
                [scale.query_serial_command(), scale.query_settings_command()]
                    .into_iter()
                    .flatten()
                    .collect()
            });
        }
        if self.extras_queried || self.link_down || busy {
            return Vec::new();
        }
        let extra = self
            .codec
            .as_ref()
            .and_then(Scale::query_extra_settings_command);
        self.extras_queried = extra.is_some();
        extra.into_iter().collect()
    }

    /// The link's state at `now`; `dormant` is a silent-by-design scale
    /// (see [`dormant`](Self::dormant)).
    pub(crate) fn link(&self, now: Duration, dormant: bool) -> ScaleLink {
        self.watch.link(now, dormant)
    }

    /// A Half Decent Scale in SoftSleep, or a scale Crema turned off with the
    /// DE1: silent by design. The caller adds whether water flows (a wake is
    /// due then).
    pub(crate) fn dormant(&self) -> bool {
        self.turned_off.is_some()
            || self
                .hds
                .as_ref()
                .is_some_and(HdsNegotiation::is_soft_sleeping)
    }

    /// The bytes that turn the scale off, when they are due and it has a
    /// power-off command. Recorded as sent.
    pub(crate) fn take_power_off(&mut self, now: Duration) -> Vec<Vec<u8>> {
        if !std::mem::take(&mut self.off_due) {
            return Vec::new();
        }
        let writes = self.codec.as_ref().and_then(Scale::power_off_command);
        if writes.is_some() {
            self.turned_off = Some(now);
        }
        writes.into_iter().flatten().map(<[u8]>::to_vec).collect()
    }

    /// A reading at `now`. One well after the power-off is from a scale that
    /// is on: turned on again, or it never took the command.
    pub(crate) fn heard(&mut self, now: Duration) {
        if self
            .turned_off
            .is_some_and(|at| now.saturating_sub(at) >= TURN_OFF_GRACE)
        {
            self.turned_off = None;
        }
    }

    /// The DE1 is awake: a power-off not sent yet is off, and a scale that
    /// was turned off is waited for like any other from `now`.
    pub(crate) fn de1_awake(&mut self, now: Duration) {
        self.off_due = false;
        if self.turned_off.take().is_some() {
            self.watch.woken(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decent() -> ScaleSlot {
        let mut slot = ScaleSlot::default();
        slot.connect("Decent Scale", &[], Duration::from_secs(1));
        assert!(slot.codec.is_some(), "the Decent Scale identifies");
        slot
    }

    #[test]
    fn scale_slot_disconnect_clears_link_state() {
        let mut slot = decent();
        slot.decent_tare_counter = 7;
        slot.last_reading_g = Some(12.0);
        slot.config_queried = true;
        assert!(slot.hds.is_some());
        slot.disconnect();
        assert!(slot.codec.is_none());
        assert!(slot.hds.is_none());
        assert_eq!(slot.last_reading_g, None);
        assert!(!slot.config_queried);
        assert_eq!(slot.decent_tare_counter, 7, "the tare counter carries");
    }

    #[test]
    fn scale_slot_survives_de1_reset() {
        let mut slot = decent();
        slot.config_queried = true;
        slot.last_reading_g = Some(12.0);
        let kept = slot.across_de1_reset(Duration::from_secs(5));
        assert!(kept.codec.is_some());
        assert!(kept.hds.is_some());
        assert!(kept.config_queried);
        // As before the slot existed: the reading starts over.
        assert_eq!(kept.last_reading_g, None);
    }

    #[test]
    fn scale_slot_reconnect_keeps_dead_reported() {
        let mut slot = decent();
        let dead_at = slot
            .watch
            .dead_at(false)
            .expect("a connected, silent scale has a dead deadline");
        // The watch reports the link dead once …
        assert!(slot.watch.poll(dead_at, false).dead);
        // … and a drop and reconnect keep it reported: no second report at
        // the reconnected link's own deadline.
        slot.disconnect();
        slot.connect("Decent Scale", &[], dead_at + Duration::from_secs(1));
        let again = slot.watch.dead_at(false).expect("a new deadline");
        assert!(!slot.watch.poll(again, false).dead);
    }
}
