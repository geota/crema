//! Unified recipes (`recipes-unified.md` §4): what one run of a recipe stores.
//!
//! Data only. The engine that fills these (`recipe_run`, PR 4) and the
//! history table that keeps them (`run`, PR 5) come later; this module fixes
//! the shape they share, with the same forward-compatibility rules as
//! [`crate::recipe`]:
//!
//! - **Passthrough at every level:** every object keeps the keys this build
//!   doesn't know and writes them back value-equal.
//! - **A part or a measurement that won't decode** (a newer part kind, an
//!   unknown status, role or basis) is kept whole as `Unknown` (Ext F5).
//! - **A record that won't decode at all** is the caller's to keep opaque
//!   ([`RunRecord::from_value`] says why).
//!
//! [`RunRef`] is the small, frozen link a history row carries. It sits on
//! `StoredShot`, which the shells decode, so it is typeshare'd and has no
//! passthrough.

use serde::ser::SerializeMap;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Map, Value};
use typeshare::typeshare;

use crate::container::DeviceRole;
use crate::recipe::{DecodeError, MilkKind, Obj, RecipeEntry, StepTarget, write_extra};

type Decoded<T> = Result<T, DecodeError>;

/// A history row's link to the run it was part of (§4.1), stamped by the
/// core and never rewritten.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRef {
    /// `run:<uuid-v7>`.
    pub run_id: String,
    pub step_id: String,
    /// 1-based position of the step in the run.
    pub step_no: u32,
    pub step_count: u32,
}

impl RunRef {
    /// Reads a stored row's `run` leniently (#941 F6), so a partial or
    /// damaged ref never makes the whole row unreadable to exports and
    /// uploads: a step id that isn't a string reads as empty, and a step
    /// number or count that isn't a whole number from 0 to `u32::MAX`
    /// reads as 0. Only `runId` is required, as the history's derive reads
    /// only that: `None` when it isn't a non-empty string, or when `run`
    /// isn't an object.
    #[must_use]
    pub fn from_value(v: &Value) -> Option<Self> {
        let o = v.as_object()?;
        let run_id = o
            .get("runId")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())?
            .to_owned();
        let count = |k: &str| -> u32 {
            o.get(k)
                .and_then(|n| {
                    n.as_u64().or_else(|| {
                        n.as_f64()
                            .filter(|f| f.fract() == 0.0 && *f >= 0.0 && *f <= f64::from(u32::MAX))
                            .map(|f| {
                                // Whole and in range, checked just above.
                                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                                let n = f as u64;
                                n
                            })
                    })
                })
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(0)
        };
        Some(Self {
            run_id,
            step_id: o
                .get("stepId")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            step_no: count("stepNo"),
            step_count: count("stepCount"),
        })
    }

    /// [`Self::from_value`] for serde's `deserialize_with`: an absent or
    /// null `run` and one that doesn't read are both `None`.
    ///
    /// # Errors
    /// Only when the input isn't JSON at all.
    pub fn deserialize_lenient<'de, D>(d: D) -> Result<Option<Self>, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        Ok(Option::<Value>::deserialize(d)?
            .as_ref()
            .and_then(Self::from_value))
    }
}

/// How a run ended. A status this build doesn't know is kept as
/// [`RunStatus::Other`], so the record still reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunStatus {
    Complete,
    Partial,
    Other(String),
}

impl RunStatus {
    fn wire(&self) -> &str {
        match self {
            Self::Complete => "complete",
            Self::Partial => "partial",
            Self::Other(s) => s,
        }
    }

    fn from_wire(s: String) -> Self {
        match s.as_str() {
            "complete" => Self::Complete,
            "partial" => Self::Partial,
            _ => Self::Other(s),
        }
    }
}

impl Serialize for RunStatus {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.wire())
    }
}

/// What happened to one step of a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PartStatus {
    Done,
    Skipped,
    Redone,
    /// The link to the machine's record was lost (`LinkLost`).
    Unconfirmed,
    NotRun,
}

/// Where a measurement's number came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MeasurementBasis {
    Measured,
    Estimated,
    Typed,
}

/// The device a measurement came from, by role, with its model.
#[derive(Debug, Clone, PartialEq)]
pub struct MeasurementSource {
    pub role: DeviceRole,
    pub model: Option<String>,
    pub extra: Map<String, Value>,
}

/// One reading about a part or the whole cup (§4.4), often after Done.
#[derive(Debug, Clone, PartialEq)]
pub struct Measurement {
    /// An open tag (`"tds"`, `"ey"`, `"temp_c"`, `"g"`), so a new quantity
    /// still reads on an older build.
    pub quantity: String,
    pub asked: Option<f32>,
    pub value: f32,
    pub source: MeasurementSource,
    pub basis: MeasurementBasis,
    /// Unix ms.
    pub at_ms: i64,
    pub extra: Map<String, Value>,
}

/// A measurement, or one this build can't read, kept whole.
#[derive(Debug, Clone, PartialEq)]
pub enum MeasurementEntry {
    Known(Measurement),
    Unknown(Value),
}

impl Measurement {
    const KEYS: &[&str] = &["quantity", "asked", "value", "source", "basis", "atMs"];

    fn from_value(v: Value) -> Decoded<Self> {
        let mut o = Obj::new(v, "measurement")?;
        let mut src = Obj::new(
            o.take("source")
                .ok_or_else(|| DecodeError("source: missing".into()))?,
            "source",
        )?;
        let source = MeasurementSource {
            role: src
                .opt_parse("role")?
                .ok_or_else(|| DecodeError("source.role: missing".into()))?,
            model: src.opt_str("model")?,
            extra: src.rest(),
        };
        Ok(Self {
            quantity: o.req_str("quantity")?,
            asked: o.opt_f32("asked")?,
            value: o.req_f32("value")?,
            source,
            basis: o
                .opt_parse("basis")?
                .ok_or_else(|| DecodeError("basis: missing".into()))?,
            at_ms: o
                .opt_i64("atMs")?
                .ok_or_else(|| DecodeError("atMs: missing".into()))?,
            extra: o.rest(),
        })
    }
}

impl MeasurementEntry {
    #[must_use]
    pub fn from_value(v: Value) -> Self {
        Measurement::from_value(v.clone()).map_or(Self::Unknown(v), Self::Known)
    }
}

struct SourceOut<'a>(&'a MeasurementSource);

impl Serialize for SourceOut<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(None)?;
        m.serialize_entry("role", &self.0.role)?;
        m.serialize_entry("model", &self.0.model)?;
        write_extra(&mut m, &self.0.extra, &["role", "model"])?;
        m.end()
    }
}

impl Serialize for MeasurementEntry {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let x = match self {
            Self::Unknown(v) => return v.serialize(s),
            Self::Known(x) => x,
        };
        let mut m = s.serialize_map(None)?;
        m.serialize_entry("quantity", &x.quantity)?;
        m.serialize_entry("asked", &x.asked)?;
        m.serialize_entry("value", &x.value)?;
        m.serialize_entry("source", &SourceOut(&x.source))?;
        m.serialize_entry("basis", &x.basis)?;
        m.serialize_entry("atMs", &x.at_ms)?;
        write_extra(&mut m, &x.extra, Measurement::KEYS)?;
        m.end()
    }
}

fn measured_list(o: &mut Obj) -> Decoded<Vec<MeasurementEntry>> {
    match o.take("measured") {
        None => Ok(Vec::new()),
        Some(Value::Array(items)) => Ok(items
            .into_iter()
            .map(MeasurementEntry::from_value)
            .collect()),
        Some(_) => Err(DecodeError("measured: not a list".into())),
    }
}

/// How a Water part's amount was asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WaterBasis {
    Grams,
    TimesShot,
}

/// Where a Water part's measured amount came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WaterSource {
    Scale,
    PumpEstimate,
}

/// A part's kind-specific record.
#[derive(Debug, Clone, PartialEq)]
pub enum PartDetail {
    /// The shot row has the numbers.
    Shot {
        shot_id: Option<String>,
        /// It ran on a profile other than the step's (an early press during
        /// the upload, §3.9). Written only when true.
        previous_profile: bool,
    },
    Steam {
        target_g: Option<f32>,
        weighed_g: Option<f32>,
        set_s: Option<f32>,
        ran_s: Option<f32>,
        /// An open tag: milk weight, a set time, the machine's.
        time_source: Option<String>,
        milk: Option<MilkKind>,
        finish_c: Option<f32>,
        finish_measured_c: Option<f32>,
        vessel_id: Option<String>,
    },
    Water {
        asked_g: Option<f32>,
        basis: Option<WaterBasis>,
        measured_g: Option<f32>,
        source: Option<WaterSource>,
        temp_c: Option<f32>,
    },
    Manual {
        title: Option<String>,
        target: Option<StepTarget>,
        reached_g: Option<f32>,
        took_s: Option<f32>,
    },
}

impl PartDetail {
    fn keys(&self) -> &'static [&'static str] {
        match self {
            Self::Shot { .. } => &["shotId", "previousProfile"],
            Self::Steam { .. } => &[
                "targetG",
                "weighedG",
                "setS",
                "ranS",
                "timeSource",
                "milk",
                "finishC",
                "finishMeasuredC",
                "vesselId",
            ],
            Self::Water { .. } => &["askedG", "basis", "measuredG", "source", "tempC"],
            Self::Manual { .. } => &["title", "target", "reachedG", "tookS"],
        }
    }

    fn wire(&self) -> &'static str {
        match self {
            Self::Shot { .. } => "shot",
            Self::Steam { .. } => "steam",
            Self::Water { .. } => "water",
            Self::Manual { .. } => "manual",
        }
    }
}

/// One step's record in a run, in step order.
#[derive(Debug, Clone, PartialEq)]
pub struct PartRecord {
    pub step_id: String,
    pub status: PartStatus,
    pub measured: Vec<MeasurementEntry>,
    pub detail: PartDetail,
    pub extra: Map<String, Value>,
}

/// A run's part, or a newer build's part kept value-equal (Ext F5).
#[derive(Debug, Clone, PartialEq)]
pub enum RunPart {
    Known(PartRecord),
    Unknown(Value),
}

const PART_COMMON: &[&str] = &["kind", "stepId", "status", "measured"];

impl RunPart {
    #[must_use]
    pub fn from_value(v: Value) -> Self {
        Self::typed(v.clone()).map_or(Self::Unknown(v), Self::Known)
    }

    fn typed(v: Value) -> Decoded<PartRecord> {
        let mut o = Obj::new(v, "part")?;
        let kind = o.req_str("kind")?;
        let step_id = o.req_str("stepId")?;
        let status = o
            .opt_parse("status")?
            .ok_or_else(|| DecodeError("status: missing".into()))?;
        let measured = measured_list(&mut o)?;
        let detail = match kind.as_str() {
            "shot" => PartDetail::Shot {
                shot_id: o.opt_str("shotId")?,
                previous_profile: o.opt_parse("previousProfile")?.unwrap_or(false),
            },
            "steam" => PartDetail::Steam {
                target_g: o.opt_f32("targetG")?,
                weighed_g: o.opt_f32("weighedG")?,
                set_s: o.opt_f32("setS")?,
                ran_s: o.opt_f32("ranS")?,
                time_source: o.opt_str("timeSource")?,
                milk: o.opt_str("milk")?.map(MilkKind::from_wire),
                finish_c: o.opt_f32("finishC")?,
                finish_measured_c: o.opt_f32("finishMeasuredC")?,
                vessel_id: o.opt_str("vesselId")?,
            },
            "water" => PartDetail::Water {
                asked_g: o.opt_f32("askedG")?,
                basis: o.opt_parse("basis")?,
                measured_g: o.opt_f32("measuredG")?,
                source: o.opt_parse("source")?,
                temp_c: o.opt_f32("tempC")?,
            },
            "manual" => PartDetail::Manual {
                title: o.opt_str("title")?,
                target: o.take("target").map(StepTarget::from_value).transpose()?,
                reached_g: o.opt_f32("reachedG")?,
                took_s: o.opt_f32("tookS")?,
            },
            other => return Err(DecodeError(format!("part kind {other:?}"))),
        };
        Ok(PartRecord {
            step_id,
            status,
            measured,
            detail,
            extra: o.rest(),
        })
    }
}

impl Serialize for RunPart {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let p = match self {
            Self::Unknown(v) => return v.serialize(s),
            Self::Known(p) => p,
        };
        let mut m = s.serialize_map(None)?;
        m.serialize_entry("kind", p.detail.wire())?;
        m.serialize_entry("stepId", &p.step_id)?;
        m.serialize_entry("status", &p.status)?;
        m.serialize_entry("measured", &p.measured)?;
        match &p.detail {
            PartDetail::Shot {
                shot_id,
                previous_profile,
            } => {
                m.serialize_entry("shotId", shot_id)?;
                if *previous_profile {
                    m.serialize_entry("previousProfile", &true)?;
                }
            }
            PartDetail::Steam {
                target_g,
                weighed_g,
                set_s,
                ran_s,
                time_source,
                milk,
                finish_c,
                finish_measured_c,
                vessel_id,
            } => {
                m.serialize_entry("targetG", target_g)?;
                m.serialize_entry("weighedG", weighed_g)?;
                m.serialize_entry("setS", set_s)?;
                m.serialize_entry("ranS", ran_s)?;
                m.serialize_entry("timeSource", time_source)?;
                m.serialize_entry("milk", milk)?;
                m.serialize_entry("finishC", finish_c)?;
                m.serialize_entry("finishMeasuredC", finish_measured_c)?;
                m.serialize_entry("vesselId", vessel_id)?;
            }
            PartDetail::Water {
                asked_g,
                basis,
                measured_g,
                source,
                temp_c,
            } => {
                m.serialize_entry("askedG", asked_g)?;
                m.serialize_entry("basis", basis)?;
                m.serialize_entry("measuredG", measured_g)?;
                m.serialize_entry("source", source)?;
                m.serialize_entry("tempC", temp_c)?;
            }
            PartDetail::Manual {
                title,
                target,
                reached_g,
                took_s,
            } => {
                m.serialize_entry("title", title)?;
                m.serialize_entry("target", target)?;
                m.serialize_entry("reachedG", reached_g)?;
                m.serialize_entry("tookS", took_s)?;
            }
        }
        let keys = p.detail.keys();
        for (k, v) in &p.extra {
            if !PART_COMMON.contains(&k.as_str()) && !keys.contains(&k.as_str()) {
                m.serialize_entry(k, v)?;
            }
        }
        m.end()
    }
}

/// One run of a recipe, stored in the history's `run` table (§4.1), keyed by
/// its id and never listed.
#[derive(Debug, Clone, PartialEq)]
pub struct RunRecord {
    /// `run:<uuid-v7>`, minted at arm.
    pub id: String,
    pub recipe_id: String,
    /// The recipe's name when it ran.
    pub recipe_name: String,
    /// A frozen copy of the resolved recipe, so Make again and Save as recipe
    /// work after the recipe is edited or deleted. Kept opaque if this build
    /// can't read it.
    pub recipe: RecipeEntry,
    pub drinker: Option<String>,
    /// Unix ms.
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub status: RunStatus,
    /// An open tag (done, ended, timed out…).
    pub end_reason: Option<String>,
    /// One per step, in step order.
    pub parts: Vec<RunPart>,
    /// Whole-run summary row, not a positive per-step machine shot owner.
    pub summary_shot_id: Option<String>,
    /// The actual resolved hand-brew dose and water plan for a captured summary.
    pub resolved_brew: Option<crate::ResolvedBrew>,
    /// Only an actual live close can carry an ordered debit effect.
    /// Absent on older records and checked recovery rows.
    pub summary_brew_live: bool,
    /// Readings about the whole cup (§4.4).
    pub measured: Vec<MeasurementEntry>,
    /// A remote's copy of a run on the hub.
    pub mirror: bool,
    /// Bumped by every late change (a measurement, a rating), so a restore
    /// can merge.
    pub updated_at: i64,
    pub extra: Map<String, Value>,
}

/// Whether a step with this status did something.
fn ran(status: PartStatus) -> bool {
    !matches!(status, PartStatus::Skipped | PartStatus::NotRun)
}

impl RunRecord {
    /// A recipe with no shot or hand-brew step can have a light summary.
    /// The history caller still checks its canonical linked group is empty.
    #[must_use]
    pub fn run_only_row(&self, duration: std::time::Duration) -> Option<crate::StoredShot> {
        let RecipeEntry::Doc(doc) = &self.recipe else {
            return None;
        };
        if doc
            .steps
            .iter()
            .any(|step| matches!(step.kind, crate::StepKind::Shot(_)))
        {
            return None;
        }
        self.run_only_row_for_empty_group(duration)
    }

    /// The exact empty-group terminal contract also covers a known shot
    /// step whose flow was lost and has no actual recorded shot. Only a
    /// caller with canonical durable group evidence may use this extension.
    #[must_use]
    pub fn run_only_row_for_empty_group(
        &self,
        duration: std::time::Duration,
    ) -> Option<crate::StoredShot> {
        let RecipeEntry::Doc(doc) = &self.recipe else {
            return None;
        };
        if self.summary_brew_live
            || self.resolved_brew.is_some()
            || doc.brew.is_some()
            || doc.steps.len() != self.parts.len()
            || doc.steps.iter().zip(&self.parts).any(|(step, part)| {
                let RunPart::Known(p) = part else { return true };
                p.step_id != step.id
                    || !match (&step.kind, &p.detail) {
                        (
                            crate::StepKind::Shot(_),
                            PartDetail::Shot {
                                shot_id: None,
                                previous_profile: false,
                            },
                        ) => true,
                        (crate::StepKind::Shot(_) | crate::StepKind::Unknown(_), _)
                        | (_, PartDetail::Shot { .. }) => false,
                        _ => true,
                    }
            })
        {
            return None;
        }
        let mut row = self.summary_row_at(duration, doc, 0)?;
        row.run_only = true;
        Some(row)
    }

    /// The light row of a closed run whose last shot was taken out of it
    /// (#1225), under `id`: what else ran stays in History. `None` when
    /// nothing else did. Unlike the rows a closing run gets, it needs no
    /// readable recipe: the run's own parts say what ran.
    #[must_use]
    pub fn row_for_what_is_left(&self, id: String) -> Option<crate::StoredShot> {
        if self.mirror || !matches!(self.status, RunStatus::Complete | RunStatus::Partial) {
            return None;
        }
        // A shot that is still the run's has a row of its own, or had one
        // the person deleted.
        let (index, step_id) = self.parts.iter().enumerate().find_map(|(i, part)| {
            let (ran, step_id) = match part {
                RunPart::Known(p) => (
                    ran(p.status)
                        && !matches!(
                            p.detail,
                            PartDetail::Shot {
                                shot_id: Some(_),
                                ..
                            }
                        ),
                    p.step_id.as_str(),
                ),
                RunPart::Unknown(v) => (
                    v.get("status")
                        .and_then(|s| PartStatus::deserialize(s).ok())
                        .is_some_and(ran),
                    v.get("stepId").and_then(Value::as_str).unwrap_or_default(),
                ),
            };
            (ran && !step_id.trim().is_empty()).then_some((i, step_id))
        })?;
        let ended = self.light_row_at();
        let duration = std::time::Duration::from_millis(
            u64::try_from(ended.saturating_sub(self.started_at)).unwrap_or(0),
        );
        let mut row = self.light_row(id, ended, duration, index, step_id)?;
        row.run_only = true;
        Some(row)
    }

    /// When [`Self::row_for_what_is_left`]'s row is listed: where the run ended.
    #[must_use]
    pub fn light_row_at(&self) -> i64 {
        self.ended_at.unwrap_or(self.started_at)
    }

    /// The whole-run hand-brew envelope is separate from machine owners.
    /// Mixed closures keep every actual part and its original locator.
    pub(crate) fn hand_brew_row_base(
        &self,
        duration: std::time::Duration,
    ) -> Option<crate::StoredShot> {
        let RecipeEntry::Doc(doc) = &self.recipe else {
            return None;
        };
        let brew = self.resolved_brew.as_ref()?;
        let computed = crate::resolve_steps(
            doc,
            &crate::ResolveCup {
                dose_g: Some(brew.dose_g),
                dose_from: brew.dose_from,
                ..Default::default()
            },
        )
        .brew?;
        if &computed != brew
            || !brew.dose_g.is_finite()
            || brew.dose_g <= 0.0
            || !brew.water_g.is_finite()
            || brew.water_g <= 0.0
            || brew.temp_c.is_some_and(|t| !t.is_finite())
            || doc.steps.len() != self.parts.len()
            || doc.steps.iter().zip(&self.parts).any(|(step, part)| {
                let RunPart::Known(p) = part else {
                    return true;
                };
                p.step_id != step.id
                    || !match (&step.kind, &p.detail) {
                        (crate::StepKind::Manual(_), PartDetail::Manual { .. })
                        | (crate::StepKind::Shot(_), PartDetail::Shot { .. })
                        | (crate::StepKind::Steam(_), PartDetail::Steam { .. })
                        | (crate::StepKind::Water(_), PartDetail::Water { .. }) => true,
                        // The runner preserves unknown steps as Manual facts,
                        // but only informational hand steps can be followed.
                        (
                            crate::StepKind::Unknown(_),
                            PartDetail::Manual {
                                target: None,
                                reached_g: None,
                                took_s,
                                ..
                            },
                        ) => {
                            step.group() == crate::StepGroup::Hand
                                || (took_s.is_none()
                                    && matches!(p.status, PartStatus::Skipped | PartStatus::NotRun))
                        }
                        _ => false,
                    }
            })
        {
            return None;
        }
        // Prefer the first step that actually concerns the coffee bed.
        // An explicitly retained brew with no pour still uses a real hand step.
        let step = doc
            .steps
            .iter()
            .position(|step| {
                matches!(&step.kind,
            crate::StepKind::Manual(m) if matches!(m.kind, crate::ManualKind::Bloom
                | crate::ManualKind::Pour | crate::ManualKind::Press | crate::ManualKind::Drawdown))
            })
            .or_else(|| {
                doc.steps
                    .iter()
                    .position(|step| step.group() == crate::StepGroup::Hand)
            })?;
        let mut row = self.summary_row_at(duration, doc, step)?;
        row.brew_method = Some(crate::normalize_brew_method(&brew.method)?);
        row.metadata.dose = Some(brew.dose_g);
        row.brew_temp_target = brew.temp_c;
        Some(row)
    }

    /// The recovered hand-brew row is a guided log, not a machine capture
    /// or a debit replay. Validate the durable payload against the exact
    /// whole-run envelope and frozen resolved dose. Weight and marks came
    /// from the runner; there cannot be a restored sample stream.
    #[must_use]
    pub fn matches_recovered_brew_row(&self, row: &crate::StoredShot) -> bool {
        !self.summary_brew_live && self.matches_brew_row(row, None)
    }

    /// Exact live summary row and once-debit plan, with actual hand samples.
    #[must_use]
    pub fn matches_live_brew_row(
        &self,
        row: &crate::StoredShot,
        plan: &crate::BrewDebitPlan,
    ) -> bool {
        self.summary_brew_live && self.matches_brew_row(row, Some(plan))
    }

    /// The runner records even a skipped unknown machine/device step as
    /// Manual. Its group, not that fallback detail alone, decides whether a
    /// mark belongs in a hand-brew summary.
    pub(crate) fn is_hand_brew_stage(&self, index: u64) -> bool {
        let RecipeEntry::Doc(doc) = &self.recipe else {
            return false;
        };
        let Ok(index) = usize::try_from(index) else {
            return false;
        };
        doc.steps.get(index).is_some_and(|step| {
            step.group() == crate::StepGroup::Hand
                && matches!(self.parts.get(index), Some(RunPart::Known(part))
                    if part.step_id == step.id && matches!(part.detail, PartDetail::Manual { .. }))
        })
    }

    fn matches_brew_row(
        &self,
        row: &crate::StoredShot,
        plan: Option<&crate::BrewDebitPlan>,
    ) -> bool {
        let Some(mut expected) = self.hand_brew_row_base(row.record.duration) else {
            return false;
        };
        let Some(series) = &row.brew_series else {
            return false;
        };
        if (plan.is_none() && !series.samples.is_empty())
            || series.samples.len() > crate::brew_session::MAX_BREW_SAMPLES
            || series.samples.iter().any(|sample| {
                !sample.weight_g.is_finite()
                    || sample.flow_g_s.is_some_and(|f| !f.is_finite())
                    || u128::from(sample.elapsed_ms) > row.record.duration.as_millis()
            })
            || series
                .samples
                .windows(2)
                .any(|samples| samples[0].elapsed_ms >= samples[1].elapsed_ms)
            || series.stage_marks.iter().any(|mark| {
                !self.is_hand_brew_stage(mark.step_index)
                    || u128::from(mark.elapsed_ms) > row.record.duration.as_millis()
                    || mark.target_water_g.is_some_and(|g| !g.is_finite())
            })
        {
            return false;
        }
        let espresso = crate::is_espresso_method(expected.brew_method.as_deref());
        let weight = if espresso {
            row.metadata.yield_out
        } else {
            row.metadata.water_g
        };
        let Some(weight) = weight.filter(|g| g.is_finite() && *g > 0.0) else {
            return false;
        };
        if espresso {
            expected.metadata.yield_out = Some(weight);
        } else {
            expected.metadata.water_g = Some(weight);
        }
        if row
            .bean
            .as_ref()
            .is_some_and(|b| b.grinder.is_some() || b.grinder_setting.is_some())
        {
            return false;
        }
        expected.bean = row.bean.clone();
        expected.grinder_id = row.grinder_id.clone();
        expected.grinder_model = row.grinder_model.clone();
        expected.metadata.grinder_setting = row.metadata.grinder_setting.clone();
        expected.brew_series = Some(series.clone());
        expected.bag_debit = if let Some(plan) = plan {
            if !plan.matches(row) {
                return false;
            }
            plan.debit.bag_debit
        } else {
            crate::shot_debit(&crate::ShotDebitInput {
                has_bag: row.bean.as_ref().and_then(|b| b.bean_id.as_ref()).is_some(),
                ..Default::default()
            })
            .bag_debit
        };
        row == &expected
    }

    fn summary_row_at(
        &self,
        duration: std::time::Duration,
        doc: &crate::RecipeDoc,
        index: usize,
    ) -> Option<crate::StoredShot> {
        let id = self
            .summary_shot_id
            .as_ref()
            .filter(|id| !id.trim().is_empty())?;
        if self.mirror || !matches!(self.status, RunStatus::Complete | RunStatus::Partial) {
            return None;
        }
        let step = doc.steps.get(index)?;
        if step.id.trim().is_empty() || doc.steps.iter().filter(|s| s.id == step.id).count() != 1 {
            return None;
        }
        self.light_row(id.clone(), self.ended_at?, duration, index, &step.id)
    }

    /// A row with no samples for the whole run, linked at part `index`.
    fn light_row(
        &self,
        id: String,
        completed_at: i64,
        duration: std::time::Duration,
        index: usize,
        step_id: &str,
    ) -> Option<crate::StoredShot> {
        let mut row = crate::StoredShot::with_capture_id(
            u64::try_from(completed_at).ok()?,
            crate::ShotRecord {
                duration,
                samples: vec![],
            },
            id,
        );
        row.recipe_name = Some(self.recipe_name.clone());
        row.recipe_icon = match &self.recipe {
            RecipeEntry::Doc(doc) => match &doc.icon {
                Some(icon) => Some(serde_json::to_value(icon).ok()?),
                None => None,
            },
            _ => None,
        };
        row.metadata.drinker = self.drinker.clone();
        // A whole-cup summary uses a real step only as a locator; its
        // reverse link is on the record, never on a fabricated shot part.
        row.run = Some(RunRef {
            run_id: self.id.clone(),
            step_id: step_id.to_owned(),
            step_no: u32::try_from(index + 1).ok()?,
            step_count: u32::try_from(self.parts.len()).ok()?,
        });
        Some(row)
    }

    const KEYS: &[&str] = &[
        "id",
        "recipeId",
        "recipeName",
        "recipe",
        "drinker",
        "startedAt",
        "endedAt",
        "status",
        "endReason",
        "parts",
        "summaryShotId",
        "resolvedBrew",
        "summaryBrewLive",
        "measured",
        "mirror",
        "updatedAt",
    ];

    /// Decode a stored run. `Err` means the caller keeps the row opaque and
    /// writes it back unchanged (§4.1).
    ///
    /// # Errors
    /// A [`DecodeError`] naming the broken field.
    pub fn from_value(v: Value) -> Decoded<Self> {
        let mut o = Obj::new(v, "run")?;
        let parts = match o.take("parts") {
            None => Vec::new(),
            Some(Value::Array(items)) => items.into_iter().map(RunPart::from_value).collect(),
            Some(_) => return Err(DecodeError("parts: not a list".into())),
        };
        let mirror = match o.take("mirror") {
            None => false,
            Some(Value::Bool(b)) => b,
            Some(_) => return Err(DecodeError("mirror: not a bool".into())),
        };
        Ok(Self {
            id: o.req_str("id")?,
            recipe_id: o.req_str("recipeId")?,
            recipe_name: o.req_str("recipeName")?,
            recipe: RecipeEntry::from_value(
                o.take("recipe")
                    .ok_or_else(|| DecodeError("recipe: missing".into()))?,
            ),
            drinker: o.opt_str("drinker")?,
            started_at: o
                .opt_i64("startedAt")?
                .ok_or_else(|| DecodeError("startedAt: missing".into()))?,
            ended_at: o.opt_i64("endedAt")?,
            status: RunStatus::from_wire(o.req_str("status")?),
            end_reason: o.opt_str("endReason")?,
            parts,
            summary_shot_id: o.opt_str("summaryShotId")?,
            resolved_brew: o.opt_parse("resolvedBrew")?,
            summary_brew_live: o.opt_parse("summaryBrewLive")?.unwrap_or(false),
            measured: measured_list(&mut o)?,
            mirror,
            updated_at: o.opt_i64("updatedAt")?.unwrap_or(0),
            extra: o.rest(),
        })
    }
}

/// Read back through the stored-run decoder, so a durable capture inbox
/// entry holds exactly the record its history write would.
impl<'de> Deserialize<'de> for RunRecord {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Self::from_value(Value::deserialize(d)?).map_err(|e| serde::de::Error::custom(e.0))
    }
}

impl Serialize for RunRecord {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(None)?;
        m.serialize_entry("id", &self.id)?;
        m.serialize_entry("recipeId", &self.recipe_id)?;
        m.serialize_entry("recipeName", &self.recipe_name)?;
        m.serialize_entry("recipe", &self.recipe)?;
        m.serialize_entry("drinker", &self.drinker)?;
        m.serialize_entry("startedAt", &self.started_at)?;
        m.serialize_entry("endedAt", &self.ended_at)?;
        m.serialize_entry("status", &self.status)?;
        m.serialize_entry("endReason", &self.end_reason)?;
        m.serialize_entry("parts", &self.parts)?;
        if let Some(id) = &self.summary_shot_id {
            m.serialize_entry("summaryShotId", id)?;
        }
        if let Some(brew) = &self.resolved_brew {
            m.serialize_entry("resolvedBrew", brew)?;
        }
        if self.summary_brew_live {
            m.serialize_entry("summaryBrewLive", &true)?;
        }
        m.serialize_entry("measured", &self.measured)?;
        m.serialize_entry("mirror", &self.mirror)?;
        m.serialize_entry("updatedAt", &self.updated_at)?;
        write_extra(&mut m, &self.extra, Self::KEYS)?;
        m.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn written(v: &impl Serialize) -> Value {
        serde_json::from_str(&serde_json::to_string(v).unwrap()).unwrap()
    }

    fn record() -> Value {
        json!({
            "id": "run:1", "recipeId": "recipe:a", "recipeName": "Flat white",
            "recipe": {"v": 9, "id": "recipe:a", "name": "Flat white"},
            "drinker": null, "startedAt": 10, "endedAt": 20, "status": "complete",
            "endReason": "done",
            "parts": [
                {"kind": "shot", "stepId": "s_1", "status": "done", "measured": [], "shotId": "shot:1"},
                {"kind": "water", "stepId": "s_2", "status": "skipped", "measured": [],
                 "askedG": 120.5, "basis": "grams", "measuredG": null, "source": "pumpEstimate",
                 "tempC": null, "nozzle": "x"},
                {"kind": "manual", "stepId": "s_3", "status": "done",
                 "measured": [{"quantity": "g", "asked": 100.0, "value": 98.4,
                   "source": {"role": "cupScale", "model": "Lunar", "fw": 2},
                   "basis": "measured", "atMs": 15}],
                 "title": "Add ice", "target": {"mode": "add", "g": 100.0, "on": "cupScale"},
                 "reachedG": 98.4, "tookS": 12.0},
                {"kind": "grind", "stepId": "s_4", "status": "done"},
                {"kind": "steam", "stepId": "s_5", "status": "later", "measured": []}
            ],
            "measured": [{"quantity": "tds", "value": 1.4, "source": {"role": "spectrometer"},
              "basis": "measured", "atMs": 30}],
            "mirror": false, "updatedAt": 30, "rating": 4
        })
    }

    #[test]
    fn a_shot_on_the_previous_profile_keeps_its_tag_and_an_untagged_one_writes_none() {
        let tagged = json!({"kind": "shot", "stepId": "s_1", "status": "done", "measured": [],
                            "shotId": "shot:1", "previousProfile": true});
        let p = RunPart::from_value(tagged.clone());
        assert!(matches!(
            &p,
            RunPart::Known(PartRecord {
                detail: PartDetail::Shot {
                    previous_profile: true,
                    ..
                },
                ..
            })
        ));
        assert_eq!(written(&p), tagged);
        let plain = json!({"kind": "shot", "stepId": "s_1", "status": "done", "measured": [],
                           "shotId": "shot:1"});
        assert_eq!(written(&RunPart::from_value(plain.clone())), plain);
    }

    #[test]
    fn a_run_round_trips_value_equal_and_keeps_what_it_cant_read() {
        let r = RunRecord::from_value(record()).unwrap();
        assert!(matches!(r.recipe, RecipeEntry::Opaque(_)));
        assert!(matches!(r.parts[0], RunPart::Known(_)));
        assert!(matches!(r.parts[1], RunPart::Known(_)));
        assert!(
            matches!(r.parts[3], RunPart::Unknown(_)),
            "a newer part kind"
        );
        assert!(
            matches!(r.parts[4], RunPart::Unknown(_)),
            "an unknown status"
        );
        assert!(
            matches!(r.measured[0], MeasurementEntry::Unknown(_)),
            "an unknown role"
        );
        assert_eq!(r.status, RunStatus::Complete);
        assert_eq!(written(&r), record());
    }

    #[test]
    fn a_broken_record_says_why() {
        let mut v = record();
        v["startedAt"] = json!("soon");
        assert!(RunRecord::from_value(v).is_err());
        let mut v = record();
        v["status"] = json!("abandoned");
        let r = RunRecord::from_value(v.clone()).unwrap();
        assert_eq!(r.status, RunStatus::Other("abandoned".into()));
        assert_eq!(written(&r), v);
    }

    #[test]
    fn run_ref_is_camel_case() {
        let r = RunRef {
            run_id: "run:1".into(),
            step_id: "s_1".into(),
            step_no: 1,
            step_count: 3,
        };
        assert_eq!(
            written(&r),
            json!({"runId": "run:1", "stepId": "s_1", "stepNo": 1, "stepCount": 3})
        );
    }
}
