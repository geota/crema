//! A hub's vessel on its remotes (#677). A remote's own core is read-only and
//! has no containers, so the hub sends what [`vessel_readout`] draws from,
//! but for the weight, and the remote draws it with the readings it already
//! gets. One drawing, so both screens say the same.
//!
//! The net weight goes as an offset on the scale's reading: it changes with
//! the vessel and with a tare, not with every reading.
//!
//! A remote's own pick runs on the hub ([`CremaCore::hub_pick_container`]).
use de1_domain::{Container, ScaleRole, WeightUnit};
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::vessel::MeasureView;
use crate::vessel_readout::{SWITCH_LINE, VesselReadout, VesselReadoutInput, vessel_readout};
use crate::{CoreOutput, CremaCore};

/// What a hub sends of the vessel on one of its scales.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RelayedVessel {
    /// The hub's container, by value: a remote never stores it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub container: Option<Container>,
    /// The names of the other containers the reading matched.
    pub other_names: Vec<String>,
    /// Something is on the scale that no saved container matches.
    pub unrecognised: bool,
    /// The hub has a container saved: with none, nothing is asked.
    pub any_saved: bool,
    /// What the scale's reading takes to be the net weight, grams; absent
    /// with no vessel, or with it off the scale.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset_g: Option<f32>,
    /// What the net weight means, and the ledger.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measure: Option<MeasureView>,
}

/// What a remote draws a [`RelayedVessel`] from.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayedVesselInput {
    pub scale: ScaleRole,
    pub vessel: RelayedVessel,
    /// The scale's reading as this remote has it, grams, container and all.
    #[serde(default)]
    pub raw_g: Option<f32>,
    /// A shot or hot water runs on this scale.
    #[serde(default)]
    pub busy: bool,
    /// This remote can pick a container: not view-only, on a hub that takes
    /// its picks.
    #[serde(default)]
    pub can_pick: bool,
    /// The remote's own weight unit: `grams` or `ounces`.
    #[typeshare(serialized_as = "String")]
    #[serde(default)]
    pub unit: WeightUnit,
}

/// What the hub sends for `input`, its own readout's. `None` when it has
/// nothing to say: no reading, or no vessel and nothing to ask.
#[must_use]
pub fn relayed_vessel(input: &VesselReadoutInput) -> Option<RelayedVessel> {
    let raw = input.raw_g.filter(|g| g.is_finite())?;
    if input.container.is_none() && !input.unrecognised {
        return None;
    }
    Some(RelayedVessel {
        container: input.container.clone(),
        other_names: input.other_names.clone(),
        unrecognised: input.unrecognised,
        any_saved: input.any_saved,
        // To a thousandth: the subtraction's own noise isn't a change.
        offset_g: input
            .net_g
            .filter(|g| g.is_finite())
            .map(|net| ((net - raw) * 1000.0).round() / 1000.0),
        measure: input.measure.clone(),
    })
}

/// A remote's pick during a shot, on the cup scale.
pub const PICK_REFUSED_SHOT: &str = "Can’t change the container during a shot";
/// A remote's pick while hot water runs, on the cup scale.
pub const PICK_REFUSED_HOT_WATER: &str = "Can’t change the container while hot water runs";
/// A remote's pick on a scale the hub has no link to.
pub const PICK_REFUSED_NO_SCALE: &str = "That scale isn’t connected to the hub";
/// A remote's pick of a container deleted on the hub, or never there.
pub const PICK_REFUSED_UNKNOWN: &str = "That container isn’t on the hub any more";
/// A remote's pick of a container the hub's own picker doesn't list for that
/// scale ([`container_rows`](crate::vessel_readout::container_rows)).
pub const PICK_REFUSED_OTHER_SCALE: &str = "That container is for the other scale";

impl CremaCore {
    /// A remote's pick of the container on `role`'s scale, or none with
    /// `None` (#677): [`pick_container`](Self::pick_container), but what that
    /// ignores is refused with a reason, and so is a pick on the cup scale
    /// while a shot or hot water runs, when the hub closes its own picker.
    /// `scale_up` is the link's state now, which the shell hears of first.
    ///
    /// # Errors
    /// Why not, for the remote's user. Nothing changed.
    pub fn hub_pick_container(
        &mut self,
        role: ScaleRole,
        id: Option<&str>,
        scale_up: bool,
    ) -> Result<CoreOutput, &'static str> {
        if role == ScaleRole::Cup {
            if self.shot_started.is_some() {
                return Err(PICK_REFUSED_SHOT);
            }
            if self.hot_water_pouring() {
                return Err(PICK_REFUSED_HOT_WATER);
            }
        }
        if !scale_up || self.read_only {
            return Err(PICK_REFUSED_NO_SCALE);
        }
        if let Some(id) = id {
            let live = self.containers.iter().find(|c| c.id == id && c.is_live());
            let picked = live.ok_or(PICK_REFUSED_UNKNOWN)?;
            if !picked.usual_scale.fits(role) {
                return Err(PICK_REFUSED_OTHER_SCALE);
            }
        }
        Ok(self.pick_container(role, id))
    }
}

/// The question a vessel asks is answered on the hub: this remote can't pick.
const ON_THE_HUB: &str = "pick it on the hub";

/// The hub's vessel as a remote draws it: [`vessel_readout`] on the remote's
/// own reading, but for the words that ask for a pick it can't make.
#[must_use]
pub fn relayed_vessel_readout(input: &RelayedVesselInput) -> Option<VesselReadout> {
    let v = &input.vessel;
    let mut drawn = vessel_readout(&VesselReadoutInput {
        scale: input.scale,
        container: v.container.clone(),
        other_names: v.other_names.clone(),
        unrecognised: v.unrecognised,
        any_saved: v.any_saved,
        measure: v.measure.clone(),
        raw_g: input.raw_g,
        net_g: input
            .raw_g
            .zip(v.offset_g)
            .map(|(raw, offset)| raw + offset),
        busy: input.busy,
        unit: input.unit,
    })?;
    if !input.can_pick && (v.container.is_none() || drawn.line == SWITCH_LINE) {
        drawn.line = ON_THE_HUB.to_owned();
    }
    Some(drawn)
}

/// The JSON face of [`relayed_vessel`], for the shells.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn relayed_vessel_json(input_json: &str) -> Result<String, String> {
    let input: VesselReadoutInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&relayed_vessel(&input)).map_err(|e| e.to_string())
}

/// The JSON face of [`relayed_vessel_readout`], for the shells.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn relayed_vessel_readout_json(input_json: &str) -> Result<String, String> {
    let input: RelayedVesselInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&relayed_vessel_readout(&input)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vessel::LedgerEntry;
    use de1_domain::{Contents, DeviceRole, Target, TargetMode};

    fn jug() -> Container {
        Container {
            id: "container:jug".into(),
            name: "Small jug".into(),
            empty_g: 226.3,
            capacity_g: Some(350.0),
            usual_contents: Some(Contents::Milk),
            ..Container::default()
        }
    }

    fn on(raw: f32, net: Option<f32>) -> VesselReadoutInput {
        VesselReadoutInput {
            scale: ScaleRole::Cup,
            container: Some(jug()),
            other_names: Vec::new(),
            unrecognised: false,
            any_saved: true,
            measure: None,
            raw_g: Some(raw),
            net_g: net,
            busy: false,
            unit: WeightUnit::Grams,
        }
    }

    /// Through the wire, as a remote gets it.
    fn on_remote(hub: &VesselReadoutInput, raw_g: Option<f32>) -> Option<VesselReadout> {
        remote_that(true, hub, raw_g)
    }

    fn remote_that(
        can_pick: bool,
        hub: &VesselReadoutInput,
        raw_g: Option<f32>,
    ) -> Option<VesselReadout> {
        let sent = serde_json::to_string(&relayed_vessel(hub)?).unwrap();
        relayed_vessel_readout(&RelayedVesselInput {
            scale: hub.scale,
            vessel: serde_json::from_str(&sent).unwrap(),
            raw_g,
            busy: hub.busy,
            can_pick,
            unit: hub.unit,
        })
    }

    #[test]
    fn a_remote_draws_what_the_hub_does() {
        let measure = |zero: f32, target: Option<Target>| MeasureView {
            scale: ScaleRole::Cup,
            contents: Some(Contents::Milk),
            target,
            step_g: 112.0,
            vessel_total_g: Some(150.2),
            scale_zero_g: zero,
            ledger: vec![LedgerEntry {
                contents: Contents::Milk,
                grams: 150.2,
                at_ms: 1,
            }],
        };
        let add = Target {
            mode: TargetMode::Add,
            g: 150.0,
            on: DeviceRole::default(),
        };
        let mut unknown = on(180.0, None);
        unknown.container = None;
        unknown.unrecognised = true;
        let mut two = on(226.4, Some(0.1));
        two.other_names = vec!["Mug".into()];
        let mut milk = on(376.5, Some(150.2));
        milk.measure = Some(measure(0.0, None));
        let mut step = milk.clone();
        step.measure = Some(measure(0.0, Some(add)));
        let mut tared = on(0.0, Some(150.2));
        tared.measure = Some(measure(376.5, None));
        let mut over = on(600.0, Some(373.7));
        over.unit = WeightUnit::Ounces;
        let mut busy = milk.clone();
        busy.busy = true;
        for hub in [&unknown, &two] {
            let mut drawn = vessel_readout(hub).unwrap();
            let mut remote = remote_that(false, hub, hub.raw_g).unwrap();
            assert_eq!(remote.line, "pick it on the hub");
            remote.line.clone_from(&drawn.line);
            drawn.grams = remote.grams;
            assert_eq!(remote, drawn);
        }
        for hub in [
            unknown,
            two,
            on(226.3, Some(0.0)),
            on(0.0, None),
            milk,
            step,
            tared,
            over,
            busy,
        ] {
            let drawn = vessel_readout(&hub);
            assert!(drawn.is_some(), "{hub:?}");
            let mut remote = on_remote(&hub, hub.raw_g);
            // The hundred-thousandths of a sum the other way round.
            if let (Some(r), Some(d)) = (&mut remote, &drawn) {
                assert!((r.grams - d.grams).abs() < 0.001, "{r:?} {d:?}");
                r.grams = d.grams;
            }
            assert_eq!(remote, drawn, "{hub:?}");
        }
    }

    #[test]
    fn the_net_follows_the_remotes_own_readings() {
        let hub = on(226.3, Some(0.0));
        let drawn = on_remote(&hub, Some(262.7)).unwrap();
        assert_eq!(drawn.number, "36.4");
        assert_eq!(on_remote(&hub, None), None, "no reading, no readout");
        // The same vessel at any weight is the same message.
        assert_eq!(relayed_vessel(&hub), relayed_vessel(&on(262.7, Some(36.4))));
    }

    #[test]
    fn nothing_is_sent_with_nothing_to_say() {
        let mut none = on(12.0, None);
        none.container = None;
        assert_eq!(relayed_vessel(&none), None);
        let mut silent = on(0.0, None);
        silent.raw_g = None;
        assert_eq!(relayed_vessel(&silent), None, "the scale is gone");
        assert!(relayed_vessel_json("{}").is_err());
        // A block from a hub that adds or leaves out a field still reads.
        let v: RelayedVessel = serde_json::from_str(r#"{"later":1}"#).unwrap();
        assert_eq!(v, RelayedVessel::default());
    }
}
