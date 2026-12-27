//! What both shells draw for the vessel on a scale (#670,
//! `designs/containers/containers.html`): the chip, the number, the line under
//! it, the ledger, the picker's rows and the Containers list's. Display only.
//! The shells hold the last `VesselChanged` and `MeasureChanged` and the live
//! reading, and draw the strings as they come.

use de1_domain::units::{WeightUnit, grams_to_oz};
use de1_domain::{Container, Contents, ScaleRole, TargetMode, UsualScale, close_containers};
use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::vessel::{MeasureView, PLACEMENT_JUMP_G, ZERO_BAND_G};

/// A scale zero this far from the untouched one is a tare, grams.
const TARED_MIN_G: f32 = 0.5;
/// The line while another container matches too.
pub(crate) const SWITCH_LINE: &str = "tap the chip to switch";
/// An open measure under this is nothing to list, grams (as the ledger's own).
const ROW_MIN_G: f32 = 0.5;

/// What [`vessel_readout`] draws from.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VesselReadoutInput {
    pub scale: ScaleRole,
    /// The active container; `None` with none, or when its row is gone.
    #[serde(default)]
    pub container: Option<Container>,
    /// The names of the other containers the reading matched.
    #[serde(default)]
    pub other_names: Vec<String>,
    /// The last `VesselChanged` was `Unrecognised`.
    #[serde(default)]
    pub unrecognised: bool,
    /// The library has a container: with none, nothing is asked.
    #[serde(default)]
    pub any_saved: bool,
    /// The last `MeasureChanged` of this vessel.
    #[serde(default)]
    pub measure: Option<MeasureView>,
    /// The scale's live reading, grams.
    #[serde(default)]
    pub raw_g: Option<f32>,
    /// The reading's net, grams: absent with no vessel, or with it off the
    /// scale.
    #[serde(default)]
    pub net_g: Option<f32>,
    /// A shot or hot water runs on this scale: no tare, and nothing is asked.
    #[serde(default)]
    pub busy: bool,
    /// The weight unit setting: `grams` or `ounces`.
    #[typeshare(serialized_as = "String")]
    #[serde(default)]
    pub unit: WeightUnit,
}

/// What a tap on the chip does.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VesselChipTap {
    /// Pick the one other container that matched.
    Switch,
    /// Open the picker.
    Pick,
}

/// The vessel on a weight readout, as it is drawn.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VesselReadout {
    /// "Tall glass", "Small jug · milk", "Mug · or Cortado glass?",
    /// "Cortado glass · off the scale", "Which container?".
    pub chip: String,
    pub chip_tap: VesselChipTap,
    /// The chip is quiet: off the scale, or not recognised.
    pub muted: bool,
    /// The big number: "0.0", "+112".
    pub number: String,
    /// The grams behind it, for what sits beside the weight (a ratio, a dose
    /// bar), so they never count the container.
    pub grams: f32,
    /// What follows it: "g net", "g milk", "/ 150 g milk", "g held".
    pub unit: String,
    /// The line under it.
    pub line: String,
    /// The line is the over-capacity warning.
    pub warns: bool,
    /// How far a step with a target is, 0 to 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<f32>,
    /// The dose readouts' line, for a vessel on the dose scale: "in Dosing
    /// cup (42.6 g) · no tare needed".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dose_line: Option<String>,
    /// What's in it; absent with nothing to list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ledger: Option<VesselLedgerView>,
}

/// The ledger popover.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VesselLedgerView {
    /// The container's name.
    pub title: String,
    /// "288 g in it"; absent when the total isn't known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<String>,
    /// One row per addition, oldest first.
    pub rows: Vec<VesselLedgerRow>,
    /// "empty weight 350.0 g".
    pub empty: String,
}

/// One addition.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VesselLedgerRow {
    pub contents: Contents,
    /// "Ice".
    pub label: String,
    /// "102 g".
    pub weight: String,
    /// Its part of what's listed, 0 to 1.
    pub share: f32,
}

/// One container in the picker or the Containers list.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerRow {
    pub id: String,
    pub name: String,
    /// "226.0 g".
    pub weight: String,
    /// "cup scale · usually milk · holds 350 g".
    pub sub: String,
}

fn unit_word(unit: WeightUnit) -> &'static str {
    match unit {
        WeightUnit::Grams => "g",
        WeightUnit::Ounces => "oz",
    }
}

/// `value` at `places` decimals, with no "-0.0".
fn fixed(value: f32, places: usize) -> String {
    let s = format!("{value:.places$}");
    if s.starts_with('-') && s.chars().all(|c| matches!(c, '-' | '0' | '.')) {
        return s[1..].to_owned();
    }
    s
}

/// A scale's own precision: "226.0", "7.97" in ounces.
fn precise(g: f32, unit: WeightUnit) -> String {
    match unit {
        WeightUnit::Grams => fixed(g, 1),
        WeightUnit::Ounces => fixed(grams_to_oz(g), 2),
    }
}

/// For a sentence: "102", "36.4", "150".
fn short(g: f32, unit: WeightUnit) -> String {
    match unit {
        WeightUnit::Grams if g.abs() >= 99.95 => fixed(g, 0),
        WeightUnit::Grams => {
            let s = fixed(g, 1);
            s.strip_suffix(".0").map_or(s.clone(), str::to_owned)
        }
        WeightUnit::Ounces => precise(g, unit),
    }
}

/// "102 g".
fn short_unit(g: f32, unit: WeightUnit) -> String {
    format!("{} {}", short(g, unit), unit_word(unit))
}

/// "226.0 g".
fn precise_unit(g: f32, unit: WeightUnit) -> String {
    format!("{} {}", precise(g, unit), unit_word(unit))
}

/// The word after a weight: "milk". A dose and a shot go without.
fn contents_word(contents: &Contents) -> Option<&str> {
    match contents {
        Contents::Dose | Contents::Beverage => None,
        other => Some(other.wire()),
    }
}

/// What a container usually holds, as its picker names it: "coffee", "beans".
fn usual_word(contents: &Contents) -> &str {
    match contents {
        Contents::Beverage => "coffee",
        Contents::Dose => "beans",
        other => other.wire(),
    }
}

/// A ledger row's name: "Ice", "Espresso".
fn contents_label(contents: &Contents) -> String {
    let word = match contents {
        Contents::Beverage => "espresso",
        other => other.wire(),
    };
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |c| {
        c.to_uppercase().collect::<String>() + chars.as_str()
    })
}

fn finite(v: Option<f32>) -> Option<f32> {
    v.filter(|g| g.is_finite())
}

/// The vessel on a scale as both shells draw it, or `None` when the readout
/// is the plain scale's: no vessel, no reading, or one marked off the scale
/// while a shot runs (the live weight must show).
#[must_use]
pub fn vessel_readout(input: &VesselReadoutInput) -> Option<VesselReadout> {
    let raw = finite(input.raw_g)?;
    let unit = input.unit;
    let word = unit_word(unit);
    let Some(c) = &input.container else {
        let asks = input.unrecognised && input.any_saved && !input.busy && raw >= PLACEMENT_JUMP_G;
        return asks.then(|| VesselReadout {
            chip: "Which container?".to_owned(),
            chip_tap: VesselChipTap::Pick,
            muted: true,
            number: precise(raw, unit),
            grams: raw,
            unit: word.to_owned(),
            line: "no saved container matches · long-press to pick".to_owned(),
            warns: false,
            progress: None,
            dose_line: None,
            ledger: None,
        });
    };
    let measure = input.measure.as_ref();
    let target = measure.and_then(|m| m.target).filter(|t| t.is_valid());
    let Some(net) = finite(input.net_g) else {
        if input.busy {
            return None;
        }
        let held = measure.map_or(0.0, |m| match m.vessel_total_g {
            Some(total) if target.is_none() => total,
            _ => m.step_g,
        });
        return Some(VesselReadout {
            chip: format!("{} · off the scale", c.name),
            chip_tap: VesselChipTap::Pick,
            muted: true,
            number: precise(held, unit),
            grams: held,
            unit: format!("{word} held"),
            line: "put it back to carry on".to_owned(),
            warns: false,
            progress: None,
            dose_line: None,
            ledger: None,
        });
    };
    // Known until the core says otherwise; the live net is fresher than the
    // last measure's total.
    let total = measure
        .is_none_or(|m| m.vessel_total_g.is_some())
        .then_some(net);
    let contents = measure.and_then(|m| m.contents.as_ref());
    let tared = measure.is_some_and(|m| m.scale_zero_g.abs() > TARED_MIN_G);

    let (number, grams, number_unit, progress) = if let (Some(t), Some(m)) = (target, measure) {
        let of = [
            Some(format!("/ {}", short_unit(t.g, unit))),
            contents.and_then(contents_word).map(str::to_owned),
        ];
        let sign = if t.mode == TargetMode::Add && m.step_g >= 0.0 {
            "+"
        } else {
            ""
        };
        (
            format!("{sign}{}", short(m.step_g, unit)),
            m.step_g,
            of.into_iter().flatten().collect::<Vec<_>>().join(" "),
            Some((m.step_g / t.g).clamp(0.0, 1.0)),
        )
    } else if tared {
        (precise(raw, unit), raw, word.to_owned(), None)
    } else {
        let after = match contents {
            Some(what) => contents_word(what).map_or(word.to_owned(), |w| format!("{word} {w}")),
            None => format!("{word} net"),
        };
        (precise(net, unit), net, after, None)
    };

    let ledger = ledger_view(c, measure, total, unit);
    let inside = total.map_or_else(
        || format!("in {}", c.name),
        |g| format!("{} in {}", short_unit(g, unit), c.name),
    );
    let over = total.filter(|g| c.capacity_g.is_some_and(|cap| *g > cap));
    let line = if let Some(g) = over {
        format!("More than {} holds · {} in it", c.name, short_unit(g, unit))
    } else if target.is_some() {
        inside
    } else if !input.other_names.is_empty() {
        SWITCH_LINE.to_owned()
    } else if tared && raw.abs() < ZERO_BAND_G && !input.busy {
        format!("Tared · {inside}")
    } else if tared || ledger.as_ref().is_some_and(|l| l.rows.len() > 1) {
        inside
    } else {
        let gross = format!("gross {}", precise_unit(net + c.empty_g, unit));
        if input.busy {
            gross
        } else {
            format!("{gross} · tap to tare")
        }
    };

    let chip = if !input.other_names.is_empty() {
        format!("{} · or {}?", c.name, input.other_names.join(", "))
    } else if target.is_none()
        && let Some(usual) = c.usual_contents.as_ref().and_then(contents_word)
    {
        format!("{} · {usual}", c.name)
    } else {
        c.name.clone()
    };
    Some(VesselReadout {
        chip,
        chip_tap: if input.other_names.len() == 1 {
            VesselChipTap::Switch
        } else {
            VesselChipTap::Pick
        },
        muted: false,
        number,
        grams,
        unit: number_unit,
        line,
        warns: over.is_some(),
        progress,
        dose_line: (input.scale == ScaleRole::Dose && !tared).then(|| {
            format!(
                "in {} ({}) · no tare needed",
                c.name,
                precise_unit(c.empty_g, unit)
            )
        }),
        ledger,
    })
}

/// What went in, the open measure last; `None` with nothing to list.
fn ledger_view(
    c: &Container,
    measure: Option<&MeasureView>,
    total: Option<f32>,
    unit: WeightUnit,
) -> Option<VesselLedgerView> {
    let m = measure?;
    let open = m
        .contents
        .as_ref()
        .filter(|_| m.step_g >= ROW_MIN_G)
        .map(|what| (what, m.step_g));
    let entries: Vec<(&Contents, f32)> = m
        .ledger
        .iter()
        .map(|e| (&e.contents, e.grams))
        .chain(open)
        .filter(|(_, g)| g.is_finite() && *g > 0.0)
        .collect();
    if entries.is_empty() {
        return None;
    }
    let sum: f32 = entries.iter().map(|(_, g)| g).sum();
    Some(VesselLedgerView {
        title: c.name.clone(),
        total: total.map(|g| format!("{} in it", short_unit(g, unit))),
        rows: entries
            .into_iter()
            .map(|(what, g)| VesselLedgerRow {
                contents: what.clone(),
                label: contents_label(what),
                weight: short_unit(g, unit),
                share: g / sum,
            })
            .collect(),
        empty: format!("empty weight {}", precise_unit(c.empty_g, unit)),
    })
}

/// The live containers as rows, in the library's order: every one for the
/// Containers list (`scale` `None`), or those looked for on `scale` for the
/// picker.
#[must_use]
pub fn container_rows(
    library: &[Container],
    scale: Option<ScaleRole>,
    unit: WeightUnit,
) -> Vec<ContainerRow> {
    library
        .iter()
        .filter(|c| c.is_live() && scale.is_none_or(|s| c.usual_scale.fits(s)))
        .map(|c| {
            let on = match c.usual_scale {
                UsualScale::Dose => "dose scale",
                UsualScale::Cup => "cup scale",
                UsualScale::Any => "any scale",
            };
            let sub = [
                Some(on.to_owned()),
                c.usual_contents
                    .as_ref()
                    .map(|what| format!("usually {}", usual_word(what))),
                c.capacity_g
                    .map(|g| format!("holds {}", short_unit(g, unit))),
            ];
            ContainerRow {
                id: c.id.clone(),
                name: c.name.clone(),
                weight: precise_unit(c.empty_g, unit),
                sub: sub.into_iter().flatten().collect::<Vec<_>>().join(" · "),
            }
        })
        .collect()
}

/// The add and edit sheet's warning when `container` weighs about the same as
/// another: "Close to Mug: Crema may mix them up". Saving is allowed.
#[must_use]
pub fn close_warning(container: &Container, library: &[Container]) -> Option<String> {
    let names: Vec<String> = close_containers(container, library)
        .iter()
        .filter_map(|id| library.iter().find(|c| c.id == *id))
        .map(|c| c.name.clone())
        .collect();
    (!names.is_empty()).then(|| format!("Close to {}: Crema may mix them up", names.join(" and ")))
}

/// [`vessel_readout`] over JSON: a [`VesselReadoutInput`] in, a
/// [`VesselReadout`] or `null` out.
///
/// # Errors
/// Malformed input.
pub fn vessel_readout_json(input_json: &str) -> Result<String, String> {
    let input: VesselReadoutInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&vessel_readout(&input)).map_err(|e| e.to_string())
}

/// [`container_rows`] over JSON: `{"containers", "scale"?, "unit"}` in, the
/// [`ContainerRow`]s out.
///
/// # Errors
/// Malformed input.
pub fn container_rows_json(input_json: &str) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Input {
        containers: Vec<Container>,
        #[serde(default)]
        scale: Option<ScaleRole>,
        #[serde(default)]
        unit: WeightUnit,
    }
    let i: Input = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&container_rows(&i.containers, i.scale, i.unit))
        .map_err(|e| e.to_string())
}

/// [`close_warning`] over JSON: `{"container", "library"}` in, the warning or
/// `None` out.
///
/// # Errors
/// Malformed input.
pub fn close_warning_json(input_json: &str) -> Result<Option<String>, String> {
    #[derive(Deserialize)]
    struct Input {
        container: Container,
        library: Vec<Container>,
    }
    let i: Input = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    Ok(close_warning(&i.container, &i.library))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vessel::LedgerEntry;
    use de1_domain::Target;

    fn container(name: &str, empty_g: f32, usual_scale: UsualScale) -> Container {
        Container {
            id: format!("container:{name}"),
            name: name.to_owned(),
            empty_g,
            usual_scale,
            ..Container::default()
        }
    }

    fn glass() -> Container {
        container("Tall glass", 350.0, UsualScale::Cup)
    }

    fn measure(
        contents: Option<Contents>,
        target: Option<(TargetMode, f32)>,
        step_g: f32,
        total: Option<f32>,
        ledger: &[(Contents, f32)],
    ) -> MeasureView {
        MeasureView {
            scale: ScaleRole::Cup,
            contents,
            target: target.map(|(mode, g)| Target {
                mode,
                g,
                ..Target::default()
            }),
            step_g,
            vessel_total_g: total,
            scale_zero_g: 0.0,
            ledger: ledger
                .iter()
                .map(|(contents, grams)| LedgerEntry {
                    contents: contents.clone(),
                    grams: *grams,
                    at_ms: 0,
                })
                .collect(),
        }
    }

    fn input(c: Option<Container>, raw: f32, net: Option<f32>) -> VesselReadoutInput {
        VesselReadoutInput {
            scale: ScaleRole::Cup,
            container: c,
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

    /// Chip, number, unit and line, as drawn.
    fn drawn(i: &VesselReadoutInput) -> [String; 4] {
        let r = vessel_readout(i).expect("a readout");
        [r.chip, r.number, r.unit, r.line]
    }

    #[test]
    fn recognised_reads_net_and_its_gross() {
        let i = input(Some(glass()), 350.0, Some(0.0));
        assert_eq!(
            drawn(&i),
            ["Tall glass", "0.0", "g net", "gross 350.0 g · tap to tare"]
        );
    }

    #[test]
    fn a_jugs_hint_names_the_milk() {
        let mut jug = container("Small jug", 226.0, UsualScale::Cup);
        jug.usual_contents = Some(Contents::Milk);
        let mut i = input(Some(jug), 368.0, Some(142.0));
        i.measure = Some(measure(Some(Contents::Milk), None, 142.0, Some(142.0), &[]));
        assert_eq!(
            drawn(&i),
            [
                "Small jug · milk",
                "142.0",
                "g milk",
                "gross 368.0 g · tap to tare"
            ]
        );
    }

    #[test]
    fn an_add_step_counts_up_to_its_target_over_the_vessels_total() {
        let mut i = input(Some(glass()), 612.0, Some(262.0));
        let ice = [(Contents::Ice, 150.0)];
        i.measure = Some(measure(
            Some(Contents::Milk),
            Some((TargetMode::Add, 150.0)),
            112.0,
            Some(262.0),
            &ice,
        ));
        assert_eq!(
            drawn(&i),
            ["Tall glass", "+112", "/ 150 g milk", "262 g in Tall glass"]
        );
        // An unexplained drop: no grams to claim.
        i.measure.as_mut().unwrap().vessel_total_g = None;
        assert_eq!(drawn(&i)[3], "in Tall glass");
    }

    #[test]
    fn a_total_step_has_no_plus() {
        let mut i = input(Some(glass()), 395.0, Some(45.0));
        i.measure = Some(measure(
            Some(Contents::Dose),
            Some((TargetMode::Total, 45.0)),
            45.0,
            Some(45.0),
            &[],
        ));
        let r = vessel_readout(&i).unwrap();
        assert_eq!((r.number.as_str(), r.unit.as_str()), ("45", "/ 45 g"));
        assert_eq!(r.progress, Some(1.0));
    }

    #[test]
    fn a_tare_keeps_the_vessel_and_what_it_carries() {
        let mut i = input(Some(glass()), 0.0, Some(102.0));
        i.measure = Some(MeasureView {
            scale_zero_g: 452.0,
            ..measure(None, None, 0.0, Some(102.0), &[])
        });
        assert_eq!(
            drawn(&i),
            ["Tall glass", "0.0", "g", "Tared · 102 g in Tall glass"]
        );
        // Then a shot pours on top: the shot's own weight, and the total.
        i.busy = true;
        (i.raw_g, i.net_g) = (Some(36.4), Some(138.4));
        assert_eq!(
            drawn(&i),
            ["Tall glass", "36.4", "g", "138 g in Tall glass"]
        );
    }

    #[test]
    fn a_lifted_vessel_holds_what_it_had() {
        let mut i = input(Some(glass()), 0.0, None);
        i.measure = Some(measure(None, None, 0.0, Some(36.0), &[]));
        assert_eq!(
            drawn(&i),
            [
                "Tall glass · off the scale",
                "36.0",
                "g held",
                "put it back to carry on"
            ]
        );
        // A shot runs: the live weight shows, whatever the vessel is.
        i.busy = true;
        assert_eq!(vessel_readout(&i), None);
    }

    #[test]
    fn several_matches_offer_the_others() {
        let mut i = input(Some(glass()), 350.0, Some(0.0));
        i.other_names = vec!["Mug".to_owned()];
        let r = vessel_readout(&i).unwrap();
        assert_eq!(r.chip, "Tall glass · or Mug?");
        assert_eq!(r.line, "tap the chip to switch");
        assert_eq!(r.chip_tap, VesselChipTap::Switch);
        i.other_names.push("Server".to_owned());
        let r = vessel_readout(&i).unwrap();
        assert_eq!(r.chip, "Tall glass · or Mug, Server?");
        assert_eq!(r.chip_tap, VesselChipTap::Pick);
    }

    #[test]
    fn an_unrecognised_vessel_asks_only_while_it_stands_there() {
        let mut i = input(None, 412.0, None);
        assert_eq!(vessel_readout(&i), None, "no vessel");
        i.unrecognised = true;
        assert_eq!(
            drawn(&i),
            [
                "Which container?",
                "412.0",
                "g",
                "no saved container matches · long-press to pick"
            ]
        );
        for quiet in [
            VesselReadoutInput {
                raw_g: Some(0.0),
                ..i.clone()
            },
            VesselReadoutInput {
                any_saved: false,
                ..i.clone()
            },
            VesselReadoutInput {
                busy: true,
                ..i.clone()
            },
            VesselReadoutInput {
                raw_g: None,
                ..i.clone()
            },
            VesselReadoutInput {
                raw_g: Some(f32::NAN),
                ..i.clone()
            },
        ] {
            assert_eq!(vessel_readout(&quiet), None);
        }
    }

    #[test]
    fn over_capacity_warns() {
        let mut c = glass();
        c.capacity_g = Some(450.0);
        let mut i = input(Some(c), 800.0, Some(450.0));
        assert!(!vessel_readout(&i).unwrap().warns, "full isn't over");
        i.net_g = Some(468.0);
        let r = vessel_readout(&i).unwrap();
        assert!(r.warns);
        assert_eq!(r.line, "More than Tall glass holds · 468 g in it");
    }

    #[test]
    fn the_dose_scale_needs_no_tare() {
        let cup = container("Dosing cup", 42.6, UsualScale::Dose);
        let mut i = input(Some(cup), 60.7, Some(18.1));
        i.scale = ScaleRole::Dose;
        i.measure = Some(measure(Some(Contents::Dose), None, 18.1, Some(18.1), &[]));
        let r = vessel_readout(&i).unwrap();
        assert_eq!((r.number.as_str(), r.unit.as_str()), ("18.1", "g"));
        assert_eq!(
            r.dose_line.as_deref(),
            Some("in Dosing cup (42.6 g) · no tare needed")
        );
        // Tared anyway: the claim would be wrong.
        (i.raw_g, i.net_g) = (Some(0.0), Some(18.1));
        i.measure.as_mut().unwrap().scale_zero_g = 60.7;
        assert_eq!(vessel_readout(&i).unwrap().dose_line, None);
    }

    #[test]
    fn the_ledger_lists_each_addition_and_the_open_one() {
        let mut i = input(Some(glass()), 150.0, Some(288.4));
        i.measure = Some(measure(
            Some(Contents::Milk),
            Some((TargetMode::Add, 150.0)),
            150.0,
            Some(288.4),
            &[(Contents::Ice, 102.0), (Contents::Beverage, 36.4)],
        ));
        let l = vessel_readout(&i).unwrap().ledger.expect("a ledger");
        assert_eq!(l.total.as_deref(), Some("288 g in it"));
        assert_eq!(l.empty, "empty weight 350.0 g");
        let rows: Vec<_> = l
            .rows
            .iter()
            .map(|r| (r.label.as_str(), r.weight.as_str()))
            .collect();
        assert_eq!(
            rows,
            [("Ice", "102 g"), ("Espresso", "36.4 g"), ("Milk", "150 g")]
        );
        assert!((l.rows.iter().map(|r| r.share).sum::<f32>() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn ounces_and_a_negative_zero() {
        let mut i = input(Some(glass()), 349.98, Some(-0.02));
        assert_eq!(drawn(&i)[1], "0.0");
        i.unit = WeightUnit::Ounces;
        assert_eq!(
            drawn(&i),
            [
                "Tall glass",
                "0.00",
                "oz net",
                "gross 12.35 oz · tap to tare"
            ]
        );
    }

    #[test]
    fn the_picker_lists_what_fits_the_scale_and_the_list_everything() {
        let mut jug = container("Small jug", 226.0, UsualScale::Cup);
        jug.usual_contents = Some(Contents::Milk);
        jug.capacity_g = Some(350.0);
        let mut gone = glass();
        gone.deleted_at = Some(1);
        let lib = [
            container("Dosing cup", 42.6, UsualScale::Dose),
            jug,
            container("Small bowl", 52.0, UsualScale::Any),
            gone,
        ];
        let names = |scale| {
            container_rows(&lib, scale, WeightUnit::Grams)
                .into_iter()
                .map(|r| r.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(Some(ScaleRole::Cup)), ["Small jug", "Small bowl"]);
        assert_eq!(names(Some(ScaleRole::Dose)), ["Dosing cup", "Small bowl"]);
        assert_eq!(names(None), ["Dosing cup", "Small jug", "Small bowl"]);
        let rows = container_rows(&lib, None, WeightUnit::Grams);
        assert_eq!(rows[1].sub, "cup scale · usually milk · holds 350 g");
        assert_eq!(rows[1].weight, "226.0 g");
        assert_eq!(rows[2].sub, "any scale");
    }

    #[test]
    fn the_list_says_coffee_and_beans() {
        let sub = |wire: &str| {
            let mut c = container("Example cup", 100.0, UsualScale::Cup);
            c.usual_contents = Contents::from_wire(wire);
            container_rows(&[c], None, WeightUnit::Grams).remove(0).sub
        };
        assert_eq!(sub("beverage"), "cup scale · usually coffee");
        assert_eq!(sub("dose"), "cup scale · usually beans");
        assert_eq!(sub("espresso"), "cup scale · usually espresso");
    }

    #[test]
    fn a_close_empty_weight_warns_by_name() {
        let a = container("Cup A", 42.6, UsualScale::Dose);
        let lib = [a.clone(), container("Mug", 43.0, UsualScale::Dose), glass()];
        assert_eq!(
            close_warning(&a, &lib).as_deref(),
            Some("Close to Mug: Crema may mix them up")
        );
        assert_eq!(close_warning(&glass(), &lib), None);
    }

    /// #670: what sits beside the weight gets the number's own grams, in every
    /// state: untared, tared and lifted.
    #[test]
    fn the_grams_are_the_numbers() {
        let m = |zero: f32| MeasureView {
            scale_zero_g: zero,
            ..measure(None, None, 102.0, Some(102.0), &[])
        };
        let mut i = input(Some(glass()), 452.0, Some(102.0));
        i.measure = Some(m(0.0));
        assert_eq!(vessel_readout(&i).unwrap().grams, 102.0);
        (i.raw_g, i.net_g, i.measure) = (Some(18.0), Some(120.0), Some(m(452.0)));
        assert_eq!(vessel_readout(&i).unwrap().grams, 18.0);
        (i.raw_g, i.net_g) = (Some(-452.0), None);
        assert_eq!(vessel_readout(&i).unwrap().grams, 102.0);
    }
}
