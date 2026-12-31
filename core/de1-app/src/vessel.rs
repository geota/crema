//! The vessel on each scale (#669, `container-weights.md`): which container
//! Crema believes is on the cup and the dose scale, what its net weight
//! means right now (the measure), and a ledger of what went into it.
//!
//! Display, dose follow and history read it. The shot path never does,
//! except one number: with auto-tare off, the zero an espresso takes at its
//! open ([`VesselSlot::zero_at_open`]). Containers never send a tare, but for
//! one the user can turn on: "Tare a dosing cup" (#1526) sends the dose
//! scale's own when it recognises an empty dosing cup.
//!
//! - **Net** is the reading plus what the scale's zero stands at, less the
//!   vessel's empty weight. The zero is the scale's (`zero_g`), not the
//!   vessel's: tares seen landing move it, with a vessel active or not. A tare
//!   therefore carries what was in the vessel, and the net stays continuous.
//! - **Recognition** needs a steady zero, a jump of at least 20 g, and a
//!   steady reading after it that [`match_container`] finds. Never while a
//!   shot or hot water runs on the cup scale.
//! - **Lift-off** keeps the vessel for two minutes; a steady reading back
//!   within its tolerance of its last steady gross is the same vessel.
//!   Another vessel on meanwhile doesn't end it: the lifted one waits out its
//!   two minutes with its ledger ([`Parked`], the cortado's two vessels).
//! - **Attributed weight:** what's carried by tares, the ledger's committed
//!   entries, and the open measure's grams. Weight on the vessel that isn't
//!   attributed (nothing measured it) makes the vessel zero refuse.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use de1_domain::{
    Container, ContainerMatch, Contents, ScaleRole, Target, TargetMode, container_tolerance_g,
    match_container, scale_trust::SLOW_INTERVAL, weight_gate::DISTURB_STEP_G,
};
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// A steady reading: this long of readings at least.
pub(crate) const STEADY_SPAN: Duration = Duration::from_secs(1);
/// A steady reading: at least this many readings in the span.
pub(crate) const STEADY_MIN_READINGS: usize = 5;
/// A steady reading: all within this band, grams.
pub(crate) const STEADY_BAND_G: f32 = 0.2;
/// Readings kept for the steady window: five at 1 Hz.
const RECENT_KEEP: Duration = Duration::from_secs(5);
/// And at most this many (5 s at 10 Hz).
const RECENT_MAX: usize = 64;
/// Before a placement, a steady reading within this of zero, grams.
pub(crate) const ZERO_BAND_G: f32 = 1.0;
/// A placement: a jump of at least this, grams.
pub(crate) const PLACEMENT_JUMP_G: f32 = 20.0;
/// A lifted vessel stays this long.
pub(crate) const LIFT_HOLD: Duration = Duration::from_secs(120);
/// A reading this near 0 is "at zero" for an unexplained re-zero, grams.
const AT_ZERO_G: f32 = 0.3;
/// Two readings this near each other are the same load, grams: what a tare
/// zeroed, or what an unseen re-zero started from.
const SAME_LOAD_G: f32 = 0.5;
/// A load read for more readings than this wasn't a knock.
const KNOCK_READINGS: usize = 2;
/// A measure under this many grams is nothing to commit.
const COMMIT_MIN_G: f32 = 0.5;

/// How the active vessel came to be (or stopped being) active.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VesselSource {
    /// Recognised from its empty weight on placement.
    Recognised,
    /// Picked by hand.
    Picked,
    /// Lifted and put back.
    Returned,
    /// Gone: two minutes off the scale, a pick of none, deleted, or its
    /// scale disconnected or swapped. Its measure and ledger end with it (no
    /// `MeasureChanged` follows). A disconnect or swap reports nothing, as
    /// those calls return no output: the shell reads
    /// [`active_vessel`](crate::CremaCore::active_vessel) after one.
    Cleared,
    /// A vessel went on that matches nothing: the "Which container?" chip.
    Unrecognised,
}

/// One entry of a vessel's ledger.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LedgerEntry {
    pub contents: Contents,
    /// Grams it added.
    pub grams: f32,
    /// Core time it was committed, ms (monotonic, this launch only).
    #[typeshare(serialized_as = "I64")]
    pub at_ms: u64,
}

/// What a scale's net weight means now, for the shells.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeasureView {
    pub scale: ScaleRole,
    /// `None`: plain net grams, no meaning attached.
    pub contents: Option<Contents>,
    pub target: Option<Target>,
    /// What the measure has read: the increment (`Add`) or the running total
    /// (`Total`), grams.
    pub step_g: f32,
    /// What's in the vessel, grams; `None` when unknown (an unexplained drop).
    pub vessel_total_g: Option<f32>,
    /// What a tare zeroed with this vessel on, grams of gross; 0 untared. The
    /// scale then reads what went in since. A tare with another vessel on
    /// doesn't count: the scale's own number means nothing for this one.
    #[serde(default)]
    pub scale_zero_g: f32,
    pub ledger: Vec<LedgerEntry>,
}

/// The milk a vessel holds for steam ([`VesselSlot::milk_weigh`]).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MilkWeigh {
    /// The scale it's on.
    pub scale: ScaleRole,
    /// The vessel.
    pub container_id: String,
    /// Grams of milk.
    pub milk_g: f32,
    /// The scale's readings are steady (the 1 s rule).
    pub steady: bool,
    /// The vessel's capacity, grams, when it has one.
    pub capacity_g: Option<f32>,
}

/// A measure the core set for a step (`set_step_measure`).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StepMeasure {
    pub contents: Contents,
    pub target: Option<Target>,
    /// The vessel the step names: the preferred match.
    pub vessel: Option<String>,
}

/// The measure in force, with its baseline.
#[derive(Debug, Clone, PartialEq)]
struct OpenMeasure {
    contents: Option<Contents>,
    target: Option<Target>,
    /// The net when it became current (an `Add`'s zero).
    baseline_g: f32,
    /// The last value it read.
    step_g: f32,
    /// The most it read, excluding unsupported upward steps: a shot's
    /// `Beverage` commits it, as coffee in a cup only grows (a cup lifted
    /// before the idle reads low after).
    peak_g: f32,
    /// When it opened.
    opened_at: Duration,
}

#[derive(Debug, Clone, PartialEq)]
struct Active {
    id: String,
    empty_g: f32,
    tolerance_g: f32,
    usual_contents: Option<Contents>,
    /// The last tare that moved the scale's zero landed with this vessel on.
    tared: bool,
    /// What's in it is known (no unexplained drop since it went on).
    total_known: bool,
    /// The last steady gross, grams: what a return must match.
    last_steady_gross: f32,
    /// When `last_steady_gross` was taken.
    steady_gross_at: Duration,
    /// Grams committed to the ledger or carried, attributed to what went in.
    attributed_g: f32,
    /// Lifted at, if it's off the scale now.
    lifted_at: Option<Duration>,
    /// An unexplained zero read once, and what it zeroed: a second in a row
    /// makes it a re-zero (#925).
    zero_from: Option<Rezeroed>,
}

/// What a re-zero nobody saw took off the reading.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Rezeroed {
    /// The settled load it started from, raw grams.
    Settled(f32),
    /// A load that hadn't settled: nobody knows.
    Unknown,
}

/// A vessel lifted off when another one went on: it keeps its ledger until
/// its two minutes are up, and is the same vessel when the gross it left with
/// is back (the spec's cortado flow, #925).
#[derive(Debug, Clone, PartialEq)]
struct Parked {
    vessel: Active,
    ledger: Vec<LedgerEntry>,
    /// What the scale's zero stood at when it gave way.
    zero_g: f32,
}

/// What a slot's measure is decided from, besides itself.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct MeasureCtx {
    /// A shot (`Some(Beverage)`) or hot water (`Some(Water)`) runs on this
    /// scale: the machine path owns it.
    pub machine: Option<MachineMeasure>,
    /// The dose scale with dose follow on.
    pub dose_follow: bool,
    /// A shot or hot water is open on this scale: no recognition or return
    /// detection runs, so a vessel marked off the scale may be back on it,
    /// and its measure reads on (review-cw2, #925 item 0).
    pub session: bool,
}

/// What the machine path measures on the cup scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MachineMeasure {
    Beverage,
    Water,
}

/// One scale's vessel (see the module docs).
#[derive(Debug)]
pub(crate) struct VesselSlot {
    role: ScaleRole,
    /// Recent readings, `(at, raw grams)`, for steadiness.
    recent: VecDeque<(Duration, f32)>,
    /// Readings before this don't count towards a steady window: the last
    /// recognition change, tare or placement.
    floor: Duration,
    /// A steady zero was seen with no vessel on: a placement may follow.
    zero_ready: bool,
    /// A placement jump was seen: waiting for it to settle.
    placing: bool,
    /// "Which container?" already asked for this load.
    unrecognised_sent: bool,
    active: Option<Active>,
    /// Lifted vessels that others replaced on the scale.
    parked: Vec<Parked>,
    step: Option<StepMeasure>,
    open: Option<OpenMeasure>,
    /// The net when the machine path's measure began.
    ledger: Vec<LedgerEntry>,
    last_view: Option<MeasureView>,
    last_raw: Option<f32>,
    /// What the scale's zero stands at, grams of gross: a reading plus this is
    /// what is on the pan. Tares seen landing move it, and it outlives the
    /// vessel (#925). With none active it is trusted only while no re-zero the
    /// core didn't see could explain the readings; in any doubt it goes back to
    /// 0 ([`fresh_zero`](Self::fresh_zero)), and the scale reads as it stands.
    zero_g: f32,
    /// With no vessel: the last tare zeroed something that is still on.
    zeroed_load_on: bool,
    /// The last steady reading since the last tare, raw grams.
    last_steady_raw: Option<f32>,
    /// The scale link the zero belongs to (`ScaleSlot::link`).
    link: u32,
    /// The net when the step was set: the next measure change's baseline, so
    /// an `Add` counts from the moment its step became current.
    step_set_net: Option<f32>,
    /// A step was set since its measure last opened: the measure opens
    /// afresh even when it names the same contents and target (#925).
    step_fresh: bool,
}

impl VesselSlot {
    pub(crate) fn new(role: ScaleRole) -> Self {
        Self {
            role,
            recent: VecDeque::new(),
            floor: Duration::ZERO,
            zero_ready: false,
            placing: false,
            unrecognised_sent: false,
            active: None,
            parked: Vec::new(),
            step: None,
            open: None,
            ledger: Vec::new(),
            last_view: None,
            last_raw: None,
            zero_g: 0.0,
            zeroed_load_on: false,
            last_steady_raw: None,
            link: 0,
            step_set_net: None,
            step_fresh: false,
        }
    }

    /// The active container's id.
    pub(crate) fn active_id(&self) -> Option<&str> {
        self.active.as_ref().map(|a| a.id.as_str())
    }

    /// The net weight of `raw` with the vessel's zero taken off, while one is
    /// active.
    pub(crate) fn net(&self, raw: f32) -> Option<f32> {
        self.active.as_ref().map(|a| raw + self.zero_g - a.empty_g)
    }

    /// The steady window, `(min, max, mean)`: the newest readings since the
    /// floor, back to the last one at or before `now` − [`STEADY_SPAN`] and
    /// to at least [`STEADY_MIN_READINGS`] of them, when they span that and
    /// are inside the band. A slow scale's window stretches: 2 Hz takes 2 s
    /// for its five readings (#925 item c). The newest reading must be
    /// current, at most [`SLOW_INTERVAL`] before `now`: asked between
    /// readings (the vessel zero at an open), a window from before a gap in
    /// the readings says nothing about what went on in it (review-943).
    fn steady(&self, now: Duration) -> Option<(f32, f32, f32)> {
        let &(newest, _) = self.recent.back()?;
        if now.saturating_sub(newest) > SLOW_INTERVAL {
            return None;
        }
        let span_from = now.checked_sub(STEADY_SPAN)?;
        let mut window = Vec::new();
        for &(at, g) in self.recent.iter().rev() {
            if at < self.floor {
                break;
            }
            window.push(g);
            if at <= span_from && window.len() >= STEADY_MIN_READINGS {
                let min = window.iter().copied().fold(f32::INFINITY, f32::min);
                let max = window.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                if max - min > STEADY_BAND_G {
                    return None;
                }
                #[allow(clippy::cast_precision_loss)]
                let mean = window.iter().sum::<f32>() / window.len() as f32;
                return Some((min, max, mean));
            }
        }
        None
    }

    fn reset_window(&mut self, now: Duration) {
        self.floor = now;
    }

    /// Nothing is known of the scale's zero: what it reads is what's on it, as
    /// on a new link.
    fn fresh_zero(&mut self) {
        self.zero_g = 0.0;
        self.zeroed_load_on = false;
    }

    /// The scale's tares may have gone unseen: with no vessel, the zero goes.
    pub(crate) fn zero_unwatched(&mut self) {
        if self.active.is_none() {
            self.fresh_zero();
        }
    }

    /// With no vessel, and what the tare zeroed off the scale: a scale back at
    /// 0 was zeroed by its own button, or the tared thing is back. Nothing
    /// tells them apart, so the zero is given up (review-1360).
    fn doubt_zero(&mut self, raw: f32) {
        if self.zero_g != 0.0 && !self.zeroed_load_on && raw.abs() <= ZERO_BAND_G {
            self.fresh_zero();
            self.zero_ready = false;
            self.placing = false;
        }
    }

    /// The readings are from `link`: a zero from another one says nothing
    /// about this scale, whether or not the old link's end was reported.
    fn on_link(&mut self, link: u32) {
        if self.link != link {
            self.link = link;
            self.last_steady_raw = None;
            self.fresh_zero();
        }
    }

    /// One reading of `raw` grams at `now`. `tare_landed`: the core saw a
    /// tare land on this reading. `session`: a shot or hot water runs on
    /// this scale (no recognition then). Returns the events it raised.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn push(
        &mut self,
        raw: f32,
        now: Duration,
        tare_landed: bool,
        session: bool,
        library: &[Container],
        last_used: &HashMap<String, Duration>,
        ctx: MeasureCtx,
        out: &mut Vec<crate::Event>,
    ) {
        if !raw.is_finite() {
            return;
        }
        self.recent.push_back((now, raw));
        while self
            .recent
            .front()
            .is_some_and(|(at, _)| now.saturating_sub(*at) > RECENT_KEEP)
            || self.recent.len() > RECENT_MAX
        {
            self.recent.pop_front();
        }
        let mut prev_raw = self.last_raw.replace(raw);
        if tare_landed {
            self.on_tare_landed(now);
            // The drop to zero is this tare's, not an unexplained one.
            prev_raw = None;
        }
        // Before the tracking below: a recognition starts the window afresh.
        if let Some((_, _, mean)) = self.steady(now) {
            self.last_steady_raw = Some(mean);
        }
        if self.active.is_some() {
            let gross = raw + self.zero_g;
            if session {
                self.return_in_session(now, out);
            } else {
                self.track_active(gross, prev_raw, raw, now, library, last_used, out);
            }
            let zero = self.zero_g;
            if let Some((_, _, mean)) = self.steady(now)
                && let Some(a) = self.active.as_mut()
                && a.lifted_at.is_none()
            {
                a.last_steady_gross = mean + zero;
                a.steady_gross_at = now;
            }
        } else {
            if raw + self.zero_g < ZERO_BAND_G {
                self.zeroed_load_on = false;
            }
            self.doubt_zero(raw);
            if !session {
                self.track_empty(raw, now, library, last_used, out);
            }
        }
        self.update_measure(raw, now, ctx, out);
    }

    /// A tare seen landing: the gross on the scale just before is zeroed. A
    /// vessel carries it, and with none active the scale's zero still moves,
    /// so a container picked or put on later reads right (#925).
    fn on_tare_landed(&mut self, now: Duration) {
        let (zeroed, sure) = self.zeroed_by_tare(now);
        if let Some(a) = self.active.as_mut() {
            a.zero_from = None;
            if a.lifted_at.is_none() {
                self.zero_g = a.last_steady_gross;
                a.tared = true;
            } else if let Some(g) = zeroed {
                // Marked off the scale (back on unseen, in a session): the
                // tare zeroed what stood there just before, the vessel or
                // nothing (#925 item 0).
                self.zero_g += g;
                a.tared = (self.zero_g - a.last_steady_gross).abs() <= a.tolerance_g;
            }
            self.zero_ready = true;
        } else if let Some(zero) = zeroed
            .map(|g| self.zero_g + g)
            // A lighter one can't be a container; under an empty pan's, the
            // zero before it was wrong.
            .filter(|zero| sure && *zero >= PLACEMENT_JUMP_G)
        {
            self.zero_g = zero;
            self.zeroed_load_on = true;
            self.zero_ready = false;
        } else {
            self.fresh_zero();
            self.zero_ready = true;
        }
        self.last_steady_raw = None;
        self.reset_window(now);
        self.placing = false;
    }

    /// What a tare landing on the reading at `now` zeroed, raw grams, and
    /// whether that is sure: the reading before it was at zero already, or
    /// stood at the last steady one, and is current.
    fn zeroed_by_tare(&self, now: Duration) -> (Option<f32>, bool) {
        let mut before = self.recent.iter().rev().filter(|(at, _)| *at < now);
        let Some(&(at, prev)) = before.next() else {
            return (None, false);
        };
        let current = now.saturating_sub(at) <= SLOW_INTERVAL;
        let nothing = prev.abs() <= AT_ZERO_G;
        let steady = self
            .last_steady_raw
            .is_some_and(|g| (g - prev).abs() <= SAME_LOAD_G);
        if nothing || steady {
            (Some(prev), current)
        } else {
            (self.peak_before(now), false)
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn track_active(
        &mut self,
        gross: f32,
        prev_raw: Option<f32>,
        raw: f32,
        now: Duration,
        library: &[Container],
        last_used: &HashMap<String, Duration>,
        out: &mut Vec<crate::Event>,
    ) {
        let steady = self.steady(now);
        let peak = self.filtered_peak_before(now);
        let zero = self.zero_g;
        let at_zero = raw.abs() <= AT_ZERO_G;
        let rezeroed = prev_raw
            .filter(|p| zero > 0.0 && at_zero && p.abs() > AT_ZERO_G)
            .and_then(|_| self.unseen_rezero(now));
        let Some(a) = self.active.as_mut() else {
            return;
        };
        if let Some(lifted) = a.lifted_at {
            if now.saturating_sub(lifted) >= LIFT_HOLD {
                self.clear(now, out);
                return;
            }
            let Some((_, _, mean)) = steady else {
                return;
            };
            let gross_now = mean + zero;
            if (gross_now - a.last_steady_gross).abs() <= a.tolerance_g {
                self.mark_returned(now, out);
            } else if self.unpark(gross_now, now, out) {
                // The vessel before this one is back.
            } else if gross_now.abs() <= ZERO_BAND_G {
                self.zero_ready = true;
            } else if self.zero_ready && gross_now >= PLACEMENT_JUMP_G {
                // Off, back to zero, and something else went on: switch. It
                // matches on the gross (#925).
                self.zero_ready = false;
                self.recognise(gross_now, now, library, last_used, out);
            } else if gross_now >= PLACEMENT_JUMP_G && !self.unrecognised_sent {
                self.unrecognised_sent = true;
                out.push(crate::Event::VesselChanged {
                    scale: self.role,
                    container_id: None,
                    source: VesselSource::Unrecognised,
                    others: Vec::new(),
                });
            }
            return;
        }
        if gross < ZERO_BAND_G {
            // Off the scale (an untared vessel reads about 0; a tared one
            // reads its own weight below 0).
            a.lifted_at = Some(now);
            a.zero_from = None;
            // A return matches what stood there just before, even if it
            // wasn't steady (a drip still landing, review-cw2).
            if let Some(g) = peak.map(|g| g + zero)
                && g >= ZERO_BAND_G
            {
                a.last_steady_gross = g;
                a.steady_gross_at = now;
            }
            self.zero_ready = false;
            self.unrecognised_sent = false;
            return;
        }
        // A tared vessel back at the scale's zero with no tare seen: the
        // scale zeroed by itself. Carried, so the step measures stay right;
        // the total is unknown from now. From below zero too: a vessel
        // lighter than the one tared reads under it. One reading at zero is
        // a knock or a dropped value: it takes two in a row (#925).
        match a.zero_from.take().filter(|_| at_zero) {
            Some(Rezeroed::Settled(from)) => {
                a.tared = true;
                a.total_known = false;
                self.zero_g += from;
                self.last_steady_raw = None;
                self.floor = now;
            }
            // No number is better than a plausible wrong one: the net goes,
            // and the vessel is picked again (review-1360).
            Some(Rezeroed::Unknown) => self.clear(now, out),
            None => a.zero_from = rezeroed,
        }
    }

    /// The reading at `now` is at zero, the one before it wasn't, and no tare
    /// was seen: what was zeroed, or `None` for a knock on a load already at
    /// zero. A button's zero may pass through values on its way, so what it
    /// started from is the last steady reading, and only if nothing but a
    /// straight way down from it came since (review-1360).
    fn unseen_rezero(&self, now: Duration) -> Option<Rezeroed> {
        let mut between = self
            .recent
            .iter()
            .rev()
            .filter(|(at, _)| *at < now)
            .map(|(_, g)| *g)
            .take_while(|g| g.abs() > ZERO_BAND_G);
        let Some(from) = self.last_steady_raw.filter(|g| g.abs() > ZERO_BAND_G) else {
            return (between.count() > KNOCK_READINGS).then_some(Rezeroed::Unknown);
        };
        // Back in time from zero: each value further from it, up to `from`.
        let mut last = 0.0_f32;
        let settled = from + self.zero_g >= ZERO_BAND_G
            && loop {
                match between.next() {
                    Some(g) if (g - from).abs() <= SAME_LOAD_G => break true,
                    Some(g)
                        if g.signum() == from.signum()
                            && g.abs() < from.abs()
                            && g.abs() > last.abs() + SAME_LOAD_G =>
                    {
                        last = g;
                    }
                    _ => break false,
                }
            };
        Some(if settled {
            Rezeroed::Settled(from)
        } else {
            Rezeroed::Unknown
        })
    }

    /// In a session nothing is recognised, but a vessel marked off the
    /// scale that is steady again at the gross it left with is back: put
    /// back in preheat, or just before the open (review-943).
    fn return_in_session(&mut self, now: Duration, out: &mut Vec<crate::Event>) {
        let Some((_, _, mean)) = self.steady(now) else {
            return;
        };
        if self.active.as_ref().is_some_and(|a| {
            a.lifted_at.is_some()
                && (mean + self.zero_g - a.last_steady_gross).abs() <= a.tolerance_g
        }) {
            self.mark_returned(now, out);
        }
    }

    fn mark_returned(&mut self, now: Duration, out: &mut Vec<crate::Event>) {
        let Some(a) = self.active.as_mut() else {
            return;
        };
        a.lifted_at = None;
        let id = a.id.clone();
        self.reset_window(now);
        out.push(crate::Event::VesselChanged {
            scale: self.role,
            container_id: Some(id),
            source: VesselSource::Returned,
            others: Vec::new(),
        });
    }

    fn track_empty(
        &mut self,
        raw: f32,
        now: Duration,
        library: &[Container],
        last_used: &HashMap<String, Duration>,
        out: &mut Vec<crate::Event>,
    ) {
        let steady = self.steady(now);
        if let Some((_, _, mean)) = steady
            && mean + self.zero_g < -ZERO_BAND_G
        {
            // Lighter than an empty pan: the zero is wrong.
            self.fresh_zero();
        }
        if let Some((_, _, mean)) = steady
            && (mean + self.zero_g).abs() <= ZERO_BAND_G
        {
            // The empty pan: small errors from the tares before end here.
            if self.zero_g != 0.0 {
                self.zero_g = -mean;
            }
            self.zero_ready = true;
            self.placing = false;
            self.unrecognised_sent = false;
            return;
        }
        if self.zero_ready && raw + self.zero_g >= PLACEMENT_JUMP_G {
            self.zero_ready = false;
            self.placing = true;
            self.reset_window(now);
            return;
        }
        if self.placing
            && let Some((_, _, mean)) = steady
        {
            self.placing = false;
            self.recognise(mean + self.zero_g, now, library, last_used, out);
        }
    }

    /// Match `gross` against the library: activate the match, or ask.
    fn recognise(
        &mut self,
        gross: f32,
        now: Duration,
        library: &[Container],
        last_used: &HashMap<String, Duration>,
        out: &mut Vec<crate::Event>,
    ) {
        let mut candidates: Vec<Container> = library.to_vec();
        // Most recently used first.
        candidates.sort_by_key(|c| std::cmp::Reverse(last_used.get(&c.id).copied()));
        let preferred = self.step.as_ref().and_then(|s| s.vessel.clone());
        match match_container(gross, &candidates, self.role, preferred.as_deref()) {
            ContainerMatch::None => {
                if !self.unrecognised_sent {
                    self.unrecognised_sent = true;
                    out.push(crate::Event::VesselChanged {
                        scale: self.role,
                        container_id: None,
                        source: VesselSource::Unrecognised,
                        others: Vec::new(),
                    });
                }
            }
            ContainerMatch::One(id) => {
                self.activate(&id, library, VesselSource::Recognised, Vec::new(), now, out);
            }
            ContainerMatch::Many(mut ids) => {
                let first = ids.remove(0);
                self.activate(&first, library, VesselSource::Recognised, ids, now, out);
            }
        }
    }

    /// Make `id` the active vessel, with nothing measured in it yet. The
    /// scale's zero stays where the vessel before it left it: a tare with that
    /// one on still stands. A lifted one is parked with its ledger; one still
    /// on the scale was the wrong name for this vessel, and is dropped.
    ///
    /// A pick of one waiting off the scale is that vessel, ledger and all:
    /// picked as it goes back on, before its return was seen. Not at its
    /// empty weight: what was in it is gone, as when it's recognised.
    pub(crate) fn activate(
        &mut self,
        id: &str,
        library: &[Container],
        source: VesselSource,
        others: Vec<String>,
        now: Duration,
        out: &mut Vec<crate::Event>,
    ) {
        let Some(c) = library.iter().find(|c| c.id == id && c.is_live()) else {
            return;
        };
        let before = self.park(now);
        self.drop_expired(now);
        let waiting = self
            .parked
            .iter()
            .rposition(|p| p.vessel.id == c.id)
            .map(|i| self.parked.remove(i));
        self.parked.retain(|p| p.vessel.id != c.id);
        let zero = self.zero_g;
        let zero_known = before.as_ref().is_none_or(|b| b.total_known);
        // Picked before it's put on: the empty pan isn't what it weighs.
        let gross = self
            .last_raw
            .map(|raw| raw + zero)
            .filter(|g| *g >= ZERO_BAND_G);
        let tolerance_g = container_tolerance_g(c.empty_g);
        let emptied = gross.is_some_and(|g| (g - c.empty_g).abs() <= tolerance_g);
        if let Some(p) = waiting.filter(|_| source == VesselSource::Picked && !emptied) {
            let mut vessel = self.resume(p);
            vessel.lifted_at = None;
            vessel.total_known &= zero_known;
            vessel.last_steady_gross = gross.unwrap_or(vessel.last_steady_gross);
            vessel.steady_gross_at = now;
            self.active = Some(vessel);
        } else {
            self.active = Some(Active {
                id: c.id.clone(),
                empty_g: c.empty_g,
                tolerance_g,
                usual_contents: c.usual_contents.clone(),
                // A wrong name corrected: the tare landed with this vessel on.
                tared: before
                    .as_ref()
                    .map_or(self.zeroed_load_on, |b| b.tared && b.lifted_at.is_none()),
                // A match proves the scale's zero; a pick takes it as it was.
                total_known: source == VesselSource::Recognised || zero_known,
                last_steady_gross: gross.unwrap_or(c.empty_g),
                steady_gross_at: now,
                attributed_g: 0.0,
                lifted_at: None,
                zero_from: None,
            });
        }
        self.zeroed_load_on = false;
        self.unrecognised_sent = false;
        self.reset_window(now);
        out.push(crate::Event::VesselChanged {
            scale: self.role,
            container_id: Some(c.id.clone()),
            source,
            others,
        });
    }

    /// The active vessel gives way to another: its open measure commits, and
    /// if it's off the scale it's kept, with its ledger. Returns it.
    fn park(&mut self, now: Duration) -> Option<Active> {
        self.commit_open(now);
        // The next vessel's first view is always reported, and its step
        // counts from its own net.
        self.last_view = None;
        self.step_set_net = None;
        let vessel = self.active.take()?;
        let ledger = std::mem::take(&mut self.ledger);
        if vessel.lifted_at.is_some() {
            self.parked.push(Parked {
                vessel: vessel.clone(),
                ledger,
                zero_g: self.zero_g,
            });
        }
        Some(vessel)
    }

    /// A parked vessel is back: a steady `gross` within its tolerance of what
    /// it left with, inside its two minutes. The last one lifted wins.
    fn unpark(&mut self, gross: f32, now: Duration, out: &mut Vec<crate::Event>) -> bool {
        self.drop_expired(now);
        let Some(i) = self
            .parked
            .iter()
            .rposition(|p| (gross - p.vessel.last_steady_gross).abs() <= p.vessel.tolerance_g)
        else {
            return false;
        };
        let waiting = self.parked.remove(i);
        self.park(now);
        self.active = Some(self.resume(waiting));
        self.unrecognised_sent = false;
        self.mark_returned(now, out);
        true
    }

    /// Forget the parked vessels whose two minutes are up.
    fn drop_expired(&mut self, now: Duration) {
        self.parked.retain(|p| {
            p.vessel
                .lifted_at
                .is_some_and(|at| now.saturating_sub(at) < LIFT_HOLD)
        });
    }

    /// A parked vessel is the slot's again, with its ledger. Its tare still
    /// stands if none landed since it gave way.
    fn resume(&mut self, waiting: Parked) -> Active {
        let Parked {
            mut vessel,
            ledger,
            zero_g,
        } = waiting;
        #[allow(clippy::float_cmp)]
        let untouched = zero_g == self.zero_g;
        vessel.tared &= untouched;
        self.ledger = ledger;
        vessel
    }

    /// No vessel any more. The scale's zero stays only if the pan reads empty
    /// on it now, which proves it: the next thing on the pan then reads right
    /// without a tare (#925).
    pub(crate) fn clear(&mut self, now: Duration, out: &mut Vec<crate::Event>) {
        self.parked.clear();
        self.recent.clear();
        if self.active.take().is_none() {
            return;
        }
        self.open = None;
        self.ledger.clear();
        // The next vessel's first view is always reported.
        self.last_view = None;
        self.reset_window(now);
        self.zero_ready = false;
        self.last_steady_raw = None;
        self.zeroed_load_on = false;
        let empty_pan = self
            .last_raw
            .is_some_and(|raw| (raw + self.zero_g).abs() <= ZERO_BAND_G);
        if !empty_pan || self.zero_g < PLACEMENT_JUMP_G {
            self.fresh_zero();
        }
        out.push(crate::Event::VesselChanged {
            scale: self.role,
            container_id: None,
            source: VesselSource::Cleared,
            others: Vec::new(),
        });
    }

    /// The scale went: no vessel, and nothing it read counts any more.
    fn link_lost(&mut self, now: Duration, out: &mut Vec<crate::Event>) {
        self.clear(now, out);
        self.fresh_zero();
        self.last_raw = None;
        self.last_steady_raw = None;
    }

    /// The vessel already on the scale, picked again: nothing about it
    /// changes, so its ledger, its zero and its steady window stay, and a shot
    /// right after keeps its weight stop. The pick is still told, as the
    /// answer to "Tall glass, or Mug?", and its measure after it. `false`,
    /// and nothing done, when it's off the scale or was edited since.
    fn repick(&mut self, id: &str, library: &[Container], out: &mut Vec<crate::Event>) -> bool {
        let same = self.active.as_ref().is_some_and(|a| {
            #[allow(clippy::float_cmp)]
            let unedited = |c: &Container| {
                c.is_live() && c.empty_g == a.empty_g && c.usual_contents == a.usual_contents
            };
            a.id == id && a.lifted_at.is_none() && library.iter().any(|c| c.id == id && unedited(c))
        });
        if same {
            self.last_view = None;
            out.push(crate::Event::VesselChanged {
                scale: self.role,
                container_id: Some(id.to_owned()),
                source: VesselSource::Picked,
                others: Vec::new(),
            });
        }
        same
    }

    /// "No container", picked by hand: the way out of a wrong guess, so the
    /// zero behind it goes too.
    fn pick_none(&mut self, now: Duration, out: &mut Vec<crate::Event>) {
        self.clear(now, out);
        self.fresh_zero();
    }

    /// The library changed: an active vessel deleted (or gone) clears.
    pub(crate) fn library_changed(
        &mut self,
        library: &[Container],
        now: Duration,
        out: &mut Vec<crate::Event>,
    ) {
        self.parked
            .retain(|p| library.iter().any(|c| c.id == p.vessel.id && c.is_live()));
        if let Some(a) = self.active.as_ref()
            && !library.iter().any(|c| c.id == a.id && c.is_live())
        {
            self.clear(now, out);
        }
    }

    /// The step's measure (`None` ends it).
    pub(crate) fn set_step(&mut self, step: Option<StepMeasure>) {
        self.step_fresh = step.is_some();
        self.step = step;
        // Off the scale, it counts from the net the vessel is back with.
        self.step_set_net = self.last_raw.and_then(|r| self.shown_net(r));
    }

    /// The shot completed (`ShotCompleted`, after the drip settle): its
    /// `Beverage` measure, held open since the session closed, commits once
    /// in the vessel's own frame (its net less the net when the shot
    /// opened, the drip included), and the next measure opens from here.
    /// The shot path's `final_weight` is never taken: it can be gross.
    pub(crate) fn commit_shot(
        &mut self,
        now: Duration,
        ctx: MeasureCtx,
        out: &mut Vec<crate::Event>,
    ) {
        if !self
            .open
            .as_ref()
            .is_some_and(|o| o.contents == Some(Contents::Beverage))
        {
            return;
        }
        let opened_at = self.open.as_ref().map(|o| o.opened_at);
        let committed = self.commit_open(now);
        if let Some(a) = self.active.as_mut()
            && a.lifted_at.is_some()
        {
            // Off the scale, with a return reference from before the shot
            // (it went back on unseen before the open, or came off before
            // the drip settled): a return now matches with the coffee in it
            // (#925 item 0).
            if let Some(g) = committed
                && opened_at.is_some_and(|at| a.steady_gross_at < at)
            {
                a.last_steady_gross += g;
                a.steady_gross_at = now;
            }
            // The next reading back reports the ledger.
            self.last_view = None;
        } else if let Some(raw) = self.last_raw {
            self.update_measure(raw, now, ctx, out);
        }
    }

    fn push_ledger(&mut self, contents: Contents, grams: f32, now: Duration) {
        if let Some(a) = self.active.as_mut() {
            a.attributed_g += grams;
        }
        self.ledger.push(LedgerEntry {
            contents,
            grams,
            at_ms: u64::try_from(now.as_millis()).unwrap_or(u64::MAX),
        });
    }

    /// The open measure ends: what it read goes into the ledger.
    fn commit_open(&mut self, now: Duration) -> Option<f32> {
        let open = self.open.take()?;
        let contents = open.contents?;
        let grams = if contents == Contents::Beverage {
            open.peak_g
        } else {
            open.step_g
        };
        // A Total chain commits once, when it ends (consecutive Totals keep
        // the first one's baseline and don't commit, #925).
        if grams >= COMMIT_MIN_G {
            self.push_ledger(contents, grams, now);
            return Some(grams);
        }
        None
    }

    /// Decide the measure, re-base it when it changed, and report it.
    fn update_measure(
        &mut self,
        raw: f32,
        now: Duration,
        ctx: MeasureCtx,
        out: &mut Vec<crate::Event>,
    ) {
        let Some(net) = self.net(raw) else {
            self.open = None;
            return;
        };
        let lifted_at = self.active.as_ref().and_then(|a| a.lifted_at);
        if let Some(lifted) = lifted_at.filter(|_| !ctx.session) {
            // Off the scale: a reading says nothing about what's in the
            // vessel. The measure holds, re-decided and re-read when it's
            // back, and keeps what it read on the scale (review-cw2).
            if lifted == now {
                self.hold_lifted_measure(now);
            }
            return;
        }
        let mut fresh = false;
        let (contents, target) = if let Some(m) = ctx.machine {
            (
                Some(match m {
                    MachineMeasure::Beverage => Contents::Beverage,
                    MachineMeasure::Water => Contents::Water,
                }),
                None,
            )
        } else if let Some(step) = &self.step {
            fresh = std::mem::take(&mut self.step_fresh);
            (Some(step.contents.clone()), step.target)
        } else if ctx.dose_follow {
            (Some(Contents::Dose), None)
        } else {
            // Usually coffee is only a label: the cup measures as one with
            // nothing set, so a shot in it opens a measure of its own.
            (
                self.active
                    .as_ref()
                    .and_then(|a| a.usual_contents.clone())
                    .filter(|c| *c != Contents::Beverage),
                None,
            )
        };
        let same = !fresh
            && self
                .open
                .as_ref()
                .is_some_and(|o| o.contents == contents && o.target == target);
        if !same {
            // Consecutive Total measures keep the first one's baseline.
            let keep_total = self
                .open
                .as_ref()
                .is_some_and(|o| o.target.is_some_and(|t| t.mode == TargetMode::Total))
                && target.is_some_and(|t| t.mode == TargetMode::Total);
            let set_at = self.step_set_net.take();
            let baseline = if keep_total {
                self.open.as_ref().map_or(net, |o| o.baseline_g)
            } else {
                // An `Add` counts from when its step became current.
                set_at.unwrap_or(net + self.off_scale_g(raw))
            };
            if !keep_total {
                self.commit_open(now);
            }
            self.open = Some(OpenMeasure {
                contents,
                target,
                baseline_g: baseline,
                step_g: 0.0,
                peak_g: 0.0,
                opened_at: now,
            });
        }
        let filtered_net = if self
            .open
            .as_ref()
            .is_some_and(|o| o.contents == Some(Contents::Beverage))
        {
            self.steady(now)
                .map(|(_, _, mean)| mean)
                .or_else(|| self.filtered_readings().next_back().map(|(_, g)| g))
                .and_then(|g| self.net(g))
        } else {
            None
        };
        if let Some(open) = self.open.as_mut() {
            open.step_g = net - open.baseline_g;
            if let Some(n) = filtered_net {
                open.peak_g = open.peak_g.max(n - open.baseline_g);
            }
        }
        let view = self.view(net);
        let changed = self.last_view.as_ref().is_none_or(|v| {
            v.contents != view.contents
                || v.target != view.target
                || (v.step_g - view.step_g).abs() >= 0.1
                || (v.scale_zero_g - view.scale_zero_g).abs() >= 0.1
                || v.vessel_total_g.is_some() != view.vessel_total_g.is_some()
                || v.ledger.len() != view.ledger.len()
        });
        if changed {
            self.last_view = Some(view.clone());
            out.push(crate::Event::MeasureChanged { measure: view });
        }
    }

    /// How far below what it left with the vessel reads, grams, when it's
    /// marked off and the scale reads it off (gross under the zero band): a
    /// measure opened then counts from its return, as if it were on (a shot
    /// opened with the cup off, put back in preheat, review-943). Otherwise 0.
    fn off_scale_g(&self, raw: f32) -> f32 {
        self.active
            .as_ref()
            .filter(|a| a.lifted_at.is_some())
            .map(|a| (a.last_steady_gross, raw + self.zero_g))
            .filter(|&(_, gross)| gross < ZERO_BAND_G)
            .map_or(0.0, |(left_with, gross)| left_with - gross)
    }

    /// The most the scale read, raw, over the last [`STEADY_SPAN`] before
    /// `now` and since the last tare or placement: what a tare zeroed.
    fn peak_before(&self, now: Duration) -> Option<f32> {
        let from = now.saturating_sub(STEADY_SPAN).max(self.floor);
        self.recent
            .iter()
            .filter(|(at, _)| *at >= from && *at < now)
            .map(|(_, g)| *g)
            .reduce(f32::max)
    }

    /// Readings for the vessel's peak and return reference. A rise larger
    /// than its matching tolerance needs a second reading to support it:
    /// a knock must not become a permanent peak, but a last small drip
    /// before lifting the cup still counts. Never bridge a tare or placement.
    fn filtered_readings(&self) -> impl DoubleEndedIterator<Item = (Duration, f32)> + '_ {
        let tolerance = self
            .active
            .as_ref()
            .map_or(STEADY_BAND_G, |a| a.tolerance_g);
        self.recent
            .iter()
            .zip(self.recent.iter().skip(1))
            .filter(move |&(&(before, _), _)| before >= self.floor)
            .map(move |(&(_, prev), &(at, raw))| {
                (at, if raw > prev + tolerance { prev } else { raw })
            })
    }

    /// As `peak_before`, but for lift/return and ledger measurements rather
    /// than the raw weight a tare zeroed.
    fn filtered_peak_before(&self, now: Duration) -> Option<f32> {
        let from = now.saturating_sub(STEADY_SPAN).max(self.floor);
        self.filtered_readings()
            .filter(|(at, _)| *at >= from && *at < now)
            .map(|(_, g)| g)
            .reduce(f32::max)
    }

    /// The vessel just went off the scale at `now`: the open measure keeps
    /// the most it read over the last [`STEADY_SPAN`] before this reading
    /// (since the last tare or placement), so a reading taken part-way
    /// through the lift doesn't count. What's added to a vessel only grows
    /// while it stands there: a shot's drip, a pour.
    fn hold_lifted_measure(&mut self, now: Duration) {
        let peak_net = self.filtered_peak_before(now).and_then(|g| self.net(g));
        if let Some(open) = self.open.as_mut()
            && let Some(n) = peak_net
        {
            open.step_g = open.step_g.max(n - open.baseline_g);
            open.peak_g = open.peak_g.max(n - open.baseline_g);
        }
    }

    fn view(&self, net: f32) -> MeasureView {
        let open = self.open.as_ref();
        MeasureView {
            scale: self.role,
            contents: open.and_then(|o| o.contents.clone()),
            target: open.and_then(|o| o.target),
            step_g: open.map_or(net, |o| o.step_g),
            vessel_total_g: self.active.as_ref().filter(|a| a.total_known).map(|_| net),
            scale_zero_g: self
                .active
                .as_ref()
                .filter(|a| a.tared)
                .map_or(0.0, |_| self.zero_g),
            ledger: self.ledger.clone(),
        }
    }

    /// The milk in this vessel for standalone steam from milk weight (SM1,
    /// #847), while it stands on the scale: a vessel whose usual contents is
    /// milk, its net less everything else in its ledger (the chocolate-milk
    /// jug steams for its milk alone). When its total isn't known (an
    /// unexplained re-zero), the milk the ledger and the open measure
    /// counted.
    ///
    /// A recipe's Steam step reads it too (#855), until its card opens a
    /// measure of its own.
    ///
    /// `None` with no such vessel, with it off the scale, or under a step's
    /// measure.
    pub(crate) fn milk_weigh(&self, now: Duration, library: &[Container]) -> Option<MilkWeigh> {
        let a = self.active.as_ref().filter(|a| a.lifted_at.is_none())?;
        let net = self.net(self.last_raw?)?;
        let open = self.open.as_ref();
        let open_milk = |o: &&OpenMeasure| o.contents == Some(Contents::Milk);
        if self.step.is_some() || a.usual_contents != Some(Contents::Milk) {
            return None;
        }
        let milk_g = {
            let ledger = |milk: bool| -> f32 {
                self.ledger
                    .iter()
                    .filter(|e| (e.contents == Contents::Milk) == milk)
                    .map(|e| e.grams)
                    .sum()
            };
            if a.total_known {
                let other_open = open
                    .filter(|o| o.contents.is_some() && !open_milk(o))
                    .map_or(0.0, |o| o.step_g);
                net - ledger(false) - other_open
            } else {
                ledger(true) + open.filter(open_milk).map_or(0.0, |o| o.step_g)
            }
        };
        Some(MilkWeigh {
            scale: self.role,
            container_id: a.id.clone(),
            milk_g,
            steady: self.steady(now).is_some(),
            capacity_g: library
                .iter()
                .find(|c| c.id == a.id)
                .and_then(|c| c.capacity_g),
        })
    }

    /// A milk vessel stands on the scale, weighed for steam or not.
    pub(crate) fn milk_stands(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|a| a.lifted_at.is_none() && a.usual_contents == Some(Contents::Milk))
    }

    /// Nothing is on the scale, steadily: whatever stood there is gone.
    pub(crate) fn stands_empty(&self, now: Duration) -> bool {
        self.active.as_ref().is_none_or(|a| a.lifted_at.is_some())
            && self
                .steady(now)
                .is_some_and(|(_, max, _)| max <= ZERO_BAND_G)
    }

    /// The step measure's contents names something other than the dose: the
    /// dose follow pauses (tea on the dose scale).
    pub(crate) fn pauses_dose_follow(&self) -> bool {
        self.step
            .as_ref()
            .is_some_and(|s| s.contents != Contents::Dose)
    }

    /// The net a reading event carries: `None` with no vessel, or with it
    /// off the scale (whatever is there now isn't in it).
    pub(crate) fn shown_net(&self, raw: f32) -> Option<f32> {
        self.active
            .as_ref()
            .filter(|a| a.lifted_at.is_none())
            .and_then(|_| self.net(raw))
    }

    /// What dose follow reads on this (dose) scale: the net while a vessel is
    /// on it, the raw reading otherwise. A vessel marked off the scale reads
    /// raw: a tare from the scale's own button that the core didn't see
    /// looks like a lift, and the beans then weigh as they are (#925 item a).
    pub(crate) fn dose_input(&self, raw: f32) -> f32 {
        self.shown_net(raw).unwrap_or(raw)
    }

    /// With auto-tare off, the zero an espresso takes at its open from the
    /// vessel on the cup scale, or `None` (today's rule stands):
    ///
    /// - a vessel is active, on the scale, and what's in it is known;
    /// - the readings since it went active (or since the last tare or
    ///   placement) are steady: [`STEADY_MIN_READINGS`] over [`STEADY_SPAN`]
    ///   within [`STEADY_BAND_G`];
    /// - that gross is the vessel's expected one, its empty weight plus what's
    ///   attributed to it, within its tolerance (weight nothing measured, a
    ///   spoon, keeps today's refusal).
    ///
    /// The zero is the steady window's maximum, so noise leaves it high:
    /// late, never early (review-750). In raw grams, as the readings are.
    pub(crate) fn zero_at_open(&self, now: Duration) -> Option<f32> {
        let a = self.active.as_ref()?;
        if !a.total_known || a.lifted_at.is_some() {
            return None;
        }
        let (_, max, _) = self.steady(now)?;
        let open_g = self
            .open
            .as_ref()
            .filter(|o| o.contents.is_some())
            .map_or(0.0, |o| o.step_g);
        let expected = a.empty_g + a.attributed_g + open_g.max(0.0);
        let gross = max + self.zero_g;
        ((gross - expected).abs() <= a.tolerance_g).then_some(max)
    }
}

// ── The core's side ─────────────────────────────────────────────────────────

/// How long after a dose-scale tare a reading at zero counts as its landing.
const DOSE_TARE_LANDING: Duration = Duration::from_millis(1500);

impl crate::CremaCore {
    /// The machine path's measure on the cup scale: a shot or hot water.
    ///
    /// A shot's `Beverage` stays the measure after its session closes, until
    /// `ShotCompleted` commits it with the drip ([`vessel_shot_completed`](Self::vessel_shot_completed)).
    /// A shot that ends without one (its metrics dropped) lets it go on the
    /// next reading, committing what it read.
    fn cup_machine_measure(&mut self) -> Option<MachineMeasure> {
        match self.session.map(|s| s.mode) {
            Some(de1_domain::session::ActiveMode::Espresso) => {
                self.vessel_cup_shot = true;
                Some(MachineMeasure::Beverage)
            }
            Some(de1_domain::session::ActiveMode::HotWater) => {
                self.vessel_cup_shot = false;
                Some(MachineMeasure::Water)
            }
            Some(_) => None,
            None if self.vessel_cup_shot && self.shot_metrics_open() => {
                Some(MachineMeasure::Beverage)
            }
            None => {
                self.vessel_cup_shot = false;
                None
            }
        }
    }

    /// Note when the slot's active container became active.
    fn note_used(&mut self, before: Option<String>, after: Option<&str>, now: Duration) {
        if let Some(id) = after
            && before.as_deref() != Some(id)
        {
            self.container_last_used.insert(id.to_owned(), now);
        }
    }

    /// The vessel step after a cup-scale reading of `raw` grams: the shot
    /// path has run. The reading's events from `first_event` on get the net.
    /// Nothing on a read-only mirror (the hub's core runs it).
    pub(crate) fn vessel_after_cup_reading(
        &mut self,
        raw: f32,
        first_event: usize,
        now: Duration,
        out: &mut crate::CoreOutput,
    ) {
        let landed = std::mem::take(&mut self.cup_tare_landed_now);
        if self.read_only {
            return;
        }
        let session = self.session.is_some() || self.shot_started.is_some();
        let ctx = MeasureCtx {
            machine: self.cup_machine_measure(),
            dose_follow: false,
            session,
        };
        let before = self.vessel_cup.active_id().map(str::to_owned);
        let mut events = Vec::new();
        self.vessel_cup.on_link(self.scale.link);
        self.vessel_cup.push(
            raw,
            now,
            landed,
            session,
            &self.containers,
            &self.container_last_used,
            ctx,
            &mut events,
        );
        let after = self.vessel_cup.active_id().map(str::to_owned);
        self.note_used(before, after.as_deref(), now);
        let net = self.vessel_cup.shown_net(raw);
        for e in &mut out.events[first_event..] {
            if let crate::Event::ScaleReading { net: n, .. } = e {
                *n = net;
            }
        }
        out.events.extend(events);
    }

    /// The vessel step on a dose-scale reading of `raw` grams, before dose
    /// follow reads it. Returns what dose follow reads: the net while a
    /// vessel is on.
    pub(crate) fn vessel_on_dose_reading(
        &mut self,
        raw: f32,
        now: Duration,
        out: &mut crate::CoreOutput,
    ) -> f32 {
        if self.read_only {
            return raw;
        }
        let landed = self.dose_tare_sent_at.is_some_and(|at| {
            now.saturating_sub(at) <= DOSE_TARE_LANDING && raw.abs() <= crate::TARE_SETTLE_G
        });
        if landed
            || self
                .dose_tare_sent_at
                .is_some_and(|at| now.saturating_sub(at) > DOSE_TARE_LANDING)
        {
            self.dose_tare_sent_at = None;
        }
        let ctx = MeasureCtx {
            machine: None,
            dose_follow: self.dose_follow.fill,
            session: false,
        };
        let before = self.vessel_dose.active_id().map(str::to_owned);
        let mut events = Vec::new();
        self.vessel_dose.on_link(self.dose_scale.link);
        self.vessel_dose.push(
            raw,
            now,
            landed,
            false,
            &self.containers,
            &self.container_last_used,
            ctx,
            &mut events,
        );
        let after = self.vessel_dose.active_id().map(str::to_owned);
        self.note_used(before, after.as_deref(), now);
        let tare = raw.abs() > AT_ZERO_G && self.dose_cup_to_tare(&events);
        self.dose_trail_vessel(&events, raw, tare, &mut out.events);
        out.events.extend(events);
        if tare {
            let o = self.send_dose_tare(crate::scale_trail::TareReason::DosingCup);
            out.events.extend(o.events);
            out.commands.extend(o.commands);
        }
        self.vessel_dose.dose_input(raw)
    }

    /// "Tare a dosing cup" (#1526): `events` recognise one on the dose scale,
    /// and nothing else fits. A recipe run weighing there keeps its zero. Not
    /// asked with the scale at 0 already: a tare still on its way when the
    /// beans go in would take them.
    fn dose_cup_to_tare(&self, events: &[crate::Event]) -> bool {
        self.dose_follow.tare_cup
            && !self.run_on_dose_scale()
            && events.iter().any(|e| {
                matches!(e, crate::Event::VesselChanged {
                    container_id: Some(id),
                    source: VesselSource::Recognised,
                    others,
                    ..
                } if others.is_empty()
                    && self.containers.iter().any(|c| c.id == *id && c.is_for_dosing()))
            })
    }

    /// The dose scale's net for its reading event, while a vessel is on.
    pub(crate) fn dose_vessel_net(&self, raw: f32) -> Option<f32> {
        self.vessel_dose.shown_net(raw)
    }

    /// A step on the dose scale names other contents than the dose: dose
    /// follow pauses for it.
    pub(crate) fn dose_follow_paused_by_vessel(&self) -> bool {
        self.vessel_dose.pauses_dose_follow()
    }

    /// The shell's container library (#669): recognition matches against it,
    /// and an active container deleted from it clears.
    pub fn set_containers(&mut self, containers: Vec<Container>) -> crate::CoreOutput {
        let mut out = crate::CoreOutput::default();
        self.containers = containers;
        let now = self.clock;
        self.vessel_cup
            .library_changed(&self.containers, now, &mut out.events);
        self.vessel_dose
            .library_changed(&self.containers, now, &mut out.events);
        out
    }

    /// [`set_containers`](Self::set_containers) over JSON (a `Container[]`).
    ///
    /// # Errors
    /// The JSON parse error string on a malformed `json`.
    pub fn set_containers_json(&mut self, json: &str) -> Result<crate::CoreOutput, String> {
        let containers: Vec<Container> = serde_json::from_str(json).map_err(|e| e.to_string())?;
        Ok(self.set_containers(containers))
    }

    /// Pick the vessel on `role`'s scale by hand (a jug already full of milk
    /// can't be recognised), or `None` for no vessel. The one already on it,
    /// picked again, stays as it is.
    pub fn pick_container(&mut self, role: ScaleRole, id: Option<&str>) -> crate::CoreOutput {
        let mut out = crate::CoreOutput::default();
        if self.read_only {
            return out;
        }
        let now = self.clock;
        let slot = match role {
            ScaleRole::Dose => &mut self.vessel_dose,
            _ => &mut self.vessel_cup,
        };
        let before = slot.active_id().map(str::to_owned);
        match id {
            Some(id) if slot.repick(id, &self.containers, &mut out.events) => {}
            Some(id) => slot.activate(
                id,
                &self.containers,
                VesselSource::Picked,
                Vec::new(),
                now,
                &mut out.events,
            ),
            None => slot.pick_none(now, &mut out.events),
        }
        let after = slot.active_id().map(str::to_owned);
        self.note_used(before, after.as_deref(), now);
        out
    }

    /// Set (or end) the current step's measure on `role`'s scale: the recipe
    /// run's, inside the core. No shell calls it.
    #[allow(dead_code)]
    pub(crate) fn set_step_measure(&mut self, role: ScaleRole, step: Option<StepMeasure>) {
        match role {
            ScaleRole::Dose => self.vessel_dose.set_step(step),
            _ => self.vessel_cup.set_step(step),
        }
    }

    /// With auto-tare off, the zero an espresso takes at its open from the
    /// vessel on the cup scale (review-750's design check), or `None`.
    ///
    /// With a tare on its way, only when its landing is a step the shot path
    /// sees in preheat ([`DISTURB_STEP_G`]): the settle then moves the zero
    /// with it, so a full glass keeps its weight stop. A smaller one would
    /// go unseen, and leave the stop off by the reading; the user's own zero
    /// is right once it lands.
    pub(crate) fn vessel_zero_at_open(&self) -> Option<f32> {
        let landing_seen = || {
            self.scale
                .last_reading_g
                .is_some_and(|g| g.abs() > DISTURB_STEP_G)
        };
        if self.tare_watch.is_some() && !landing_seen() {
            return None;
        }
        self.vessel_cup.zero_at_open(self.clock)
    }

    /// The shot completed: the ledger takes its beverage once, as the cup
    /// vessel's measure read it ([`VesselSlot::commit_shot`]).
    pub(crate) fn vessel_shot_completed(&mut self, out: &mut crate::CoreOutput) {
        self.vessel_cup_shot = false;
        if self.read_only {
            return;
        }
        let ctx = MeasureCtx {
            machine: None,
            dose_follow: false,
            session: false,
        };
        self.vessel_cup
            .commit_shot(self.clock, ctx, &mut out.events);
    }

    /// The cup scale's link dropped: no vessel on it any more.
    pub(crate) fn vessel_cup_link_lost(&mut self) -> Vec<crate::Event> {
        let mut out = Vec::new();
        self.vessel_cup.link_lost(self.clock, &mut out);
        self.steam_milk.scale_lost(ScaleRole::Cup);
        out
    }

    /// The dose scale's link dropped (or the roles swapped): no vessel on it
    /// any more.
    pub(crate) fn vessel_dose_link_lost(&mut self) -> Vec<crate::Event> {
        let mut out = Vec::new();
        self.vessel_dose.link_lost(self.clock, &mut out);
        self.steam_milk.scale_lost(ScaleRole::Dose);
        out
    }

    /// The container active on `role`'s scale, if any: what the shell shows
    /// after a call that returns no events (`disconnect_scale`,
    /// `swap_scale_roles`), or on a rebuild.
    #[must_use]
    pub fn active_vessel(&self, role: ScaleRole) -> Option<String> {
        match role {
            ScaleRole::Dose => &self.vessel_dose,
            _ => &self.vessel_cup,
        }
        .active_id()
        .map(str::to_owned)
    }

    /// The steady weight on `role`'s scale now, raw grams, or `None` while it
    /// moves or reads nothing: what the Containers sheet fills "Empty
    /// weight" with (#670).
    #[must_use]
    pub fn steady_weight_g(&self, role: ScaleRole) -> Option<f32> {
        match role {
            ScaleRole::Dose => &self.vessel_dose,
            _ => &self.vessel_cup,
        }
        .steady(self.clock)
        .map(|(_, _, mean)| mean)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jug() -> Container {
        Container {
            id: "container:jug".into(),
            name: "Small jug".into(),
            empty_g: 226.0,
            usual_contents: Some(Contents::Milk),
            ..Container::default()
        }
    }

    fn feed(
        slot: &mut VesselSlot,
        g: f32,
        from_ms: u64,
        to_ms: u64,
        lib: &[Container],
    ) -> Vec<crate::Event> {
        let mut out = Vec::new();
        for t in (from_ms..=to_ms).step_by(100) {
            slot.push(
                g,
                Duration::from_millis(t),
                false,
                false,
                lib,
                &HashMap::new(),
                MeasureCtx::default(),
                &mut out,
            );
        }
        out
    }

    #[test]
    fn steady_needs_five_readings_over_a_second_in_the_band() {
        let mut s = VesselSlot::new(ScaleRole::Cup);
        feed(&mut s, 0.0, 0, 300, &[]);
        assert!(s.steady(Duration::from_millis(300)).is_none());
        feed(&mut s, 0.0, 400, 1_000, &[]);
        assert!(s.steady(Duration::from_millis(1_000)).is_some());
    }

    #[test]
    fn a_placement_recognises_the_jug_and_its_milk_measure() {
        let lib = [jug()];
        let mut s = VesselSlot::new(ScaleRole::Cup);
        feed(&mut s, 0.0, 0, 1_200, &lib);
        let out = feed(&mut s, 226.3, 1_300, 2_600, &lib);
        assert!(out.iter().any(|e| matches!(e, crate::Event::VesselChanged { source: VesselSource::Recognised, container_id: Some(id), .. } if id == "container:jug")), "{out:?}");
        let out = feed(&mut s, 426.3, 2_700, 4_000, &lib);
        let last = out
            .iter()
            .rev()
            .find_map(|e| match e {
                crate::Event::MeasureChanged { measure } => Some(measure.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(last.contents, Some(Contents::Milk));
        assert!((last.step_g - 200.0).abs() < 0.5, "{last:?}");
    }
}
