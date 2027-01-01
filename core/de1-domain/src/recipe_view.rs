//! The views of a recipe both shells draw (`recipes-unified.md` §2.1): the
//! step envelope ([`StepView`]), the editor ([`RecipeEditorView`]), the run
//! ([`RecipeRunView`]) and the library row's additions to
//! [`RecipeSummary`]. Typeshare'd, read-only, adjacently tagged enums, no
//! `flatten`.
//!
//! A [`StepView`] is a generic envelope any shell can draw for any kind,
//! including a kind from a newer Crema (Ext F6): its words and numbers come
//! from here, its targets from [`resolve_steps`], its end from
//! [`crate::step_end`]. Kind-specific detail, for the step sheets, is
//! optional ([`StepDetail`]).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::brew::StepAdvance;
use crate::brew_dose::{BrewDoseView, brew_dose_view};
use crate::brew_selection::RecipeSummary;
use crate::container::{Contents, DeviceRole, Target, TargetMode};
use crate::cup_lines::{num, temp, weight};
use crate::grinder_catalogue::catalogue_entry;
use crate::grinder_settings::{GrinderSettable, grinder_settable_for};
use crate::recipe::{
    HandWaterTarget, ManualKind, ProfileChoice, RecipeDoc, RecipeIcon, RecipeStep, StepGroup,
    StepKind, StepKindInfo, StepKindName, Texture, WaterAmountKind, step_kind_info,
    step_kind_table,
};
use crate::recipe_rules::{
    EndRule, MachineSession, RECIPE_STEP_CAP, ResolveCup, ResolvedBrew, ResolvedRecipe,
    ResolvedStep, ResolvedTarget, StepEnd, resolve_steps,
};
use crate::recipe_shot_cup::RecipeShotView;
use crate::recipe_validate::{
    IssueTier, RecipeFacts, RecipeIssue, SuggestedName, suggested_name, validate_recipe,
};
use crate::steam_input::SteamStepView;
use crate::yield_target::YieldTarget;

/// The units the words are in: the user's weight (`g` or `oz`) and
/// temperature (`C` or `F`).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ViewUnits {
    pub weight: String,
    pub temp: String,
}

impl Default for ViewUnits {
    fn default() -> Self {
        Self {
            weight: "g".to_owned(),
            temp: "C".to_owned(),
        }
    }
}

/// Which Brew page a recipe shows (§3.3): the Manual page with a hand brew,
/// else the espresso page with the step card. Read from `brew`, never from
/// the current step, so it never flips mid-run.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RecipePage {
    Manual,
    Espresso,
}

/// The page `doc` shows.
#[must_use]
pub fn recipe_page(doc: &RecipeDoc) -> RecipePage {
    if doc.brew.is_some() {
        RecipePage::Manual
    } else {
        RecipePage::Espresso
    }
}

/// Where a step is in a run.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StepStatus {
    #[default]
    Pending,
    Current,
    Done,
    Skipped,
    /// Done again after a Redo: its new result replaced the old one.
    Redone,
    /// Its machine flow was running when the link to the DE1 was lost
    /// (§3.9): Mark done, Redo or Skip settles it, or the flow's record does.
    Unconfirmed,
    /// The run ended before the step ran.
    NotRun,
}

/// The run actions a step allows now.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepActions {
    pub next: bool,
    pub skip: bool,
    pub back: bool,
    pub redo: bool,
    /// An Unconfirmed step: settle it as done with what was recorded.
    pub mark_done: bool,
}

/// A Water step's amount, as the sheet edits it.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WaterMode {
    Grams,
    TimesShot,
}

/// A step's kind-specific values, for its sheet.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content", rename_all = "camelCase")]
pub enum StepDetail {
    #[serde(rename_all = "camelCase")]
    Shot {
        /// The profile's id: the pinned one, or the bean profile's fallback.
        profile_id: String,
        /// The name snapshot.
        profile_name: String,
        /// "The bean's profile": the active bag's link, else the fallback.
        bean_profile: bool,
        dose_g: Option<f32>,
        yield_target: Option<YieldTarget>,
        temp_offset_c: Option<f32>,
        preinf_s: Option<f32>,
    },
    #[serde(rename_all = "camelCase")]
    Steam {
        milk_g: Option<f32>,
        steam_s: Option<f32>,
        steam_temp_c: Option<f32>,
        /// The milk kind's wire name; `None` = dairy.
        milk: Option<String>,
        finish_c: Option<f32>,
        /// The milk's own finish, °C: the step's while it names none.
        milk_finish_c: f32,
        texture: Option<Texture>,
        vessel_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Water {
        mode: WaterMode,
        /// Grams, or the × of the shot.
        value: f32,
        temp_c: Option<f32>,
        vessel_id: Option<String>,
        /// The most × the shot before it takes, from the yield the recipe
        /// sets it (X68); `None` = the editor's range.
        times_shot_max: Option<f32>,
        /// "Runs as 250 g", when its grams are past what the machine is
        /// sent: a value saved before the cap, or a shot's yield raised
        /// since. The step keeps it.
        runs_as: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Hand {
        kind: ManualKind,
        /// As stored.
        target: Option<Target>,
        contents: Option<Contents>,
        duration_s: Option<u32>,
        advance: StepAdvance,
        vessel_id: Option<String>,
    },
}

/// One step, as any shell draws it (§3.2, Ext F6).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepView {
    pub id: String,
    /// 1-based, for the kind tile.
    pub number: u32,
    pub group: StepGroup,
    /// The kind; `None` = Unknown (made on a newer Crema).
    pub kind: Option<StepKindName>,
    /// The glyph id (designs/recipes `K.STEP`); [`UNKNOWN_GLYPH`] for an
    /// Unknown step.
    pub glyph: String,
    /// The step's label, else its kind's default label.
    pub label: String,
    /// Whether [`Self::label`] is the kind's default (grey in the editor).
    pub label_is_default: bool,
    pub prep: Option<String>,
    /// Words for a follower (a hand step's body).
    pub body: Option<String>,
    /// The main value: "18 → 36 g", "to 250 g · 0:45", "100 g", "× 3 the shot".
    pub primary: Option<String>,
    /// A second value: the profile, a temperature, "Made on a newer Crema".
    pub secondary: Option<String>,
    /// This cup's target (§2.7).
    pub target: Option<ResolvedTarget>,
    pub ends: StepEnd,
    /// Live progress 0..=1 in a run.
    pub progress: Option<f32>,
    pub status: StepStatus,
    pub actions: StepActions,
    /// Why the last action on it was refused.
    pub refusal_note: Option<String>,
    /// A line about how it ran: "Lost the DE1 during the shot", "Ran on the
    /// previous profile".
    pub note: Option<String>,
    /// Its issues, in tier order (the editor's row).
    pub issues: Vec<RecipeIssue>,
    pub detail: Option<StepDetail>,
    /// The current step's zero on its scale, grams: what it has measured is
    /// the scale's reading less this. For an Add target that is the weight as
    /// the step began, for a total 0. `None` for a step that watches no
    /// weight, with no reading to trust, and from an older hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weighs_from_g: Option<f32>,
    /// The current step's weight reached its target and its cue has fired:
    /// "Stop pouring".
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub target_met: bool,
    /// A Water step's grams for this cup, as they would run: × the shot as
    /// poured, or as targeted before it. `None` for × a shot with no known
    /// weight, any other step, outside a run's or a ready card's view, and
    /// from an older hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water_g: Option<f32>,
    /// What was recorded of a finished step, never its target. `None` when
    /// nothing was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<StepResult>,
}

/// What a finished step recorded.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StepResult {
    /// Grams: what a hand step reached (Add: from its start), or what a shot
    /// weighed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weight_g: Option<f32>,
    /// Seconds: how long a hand step took, or a machine step's flow ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f32>,
}

/// What leads the runner's card: the one measure its big number shows. The
/// words, units and layout are the shells'.
///
/// A shot, water or steam running on the DE1 leads whatever step is current,
/// its own or not (steam from the group head during a hand step): `Shot`,
/// `Water` or `Steam` then, and the step is still the current one.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RunLead {
    /// What to do. A step with a weight target and no reading to trust leads
    /// with this too: the amount to add ([`StepView::target`]), never an old
    /// reading. So does a machine step whose flow was lost.
    Instruction,
    /// The weight on the step's scale, from [`StepView::weighs_from_g`].
    Weight,
    /// The step's clock.
    Time,
    Shot,
    Water,
    Steam,
}

impl RunLead {
    pub(crate) fn of_flow(flow: MachineSession) -> Self {
        match flow {
            MachineSession::Shot => Self::Shot,
            MachineSession::Water => Self::Water,
            MachineSession::Steam => Self::Steam,
        }
    }
}

/// What leads a current step that ends as `end`. `lost`: its flow was lost
/// with the DE1. `weighed`: its scale reads now. `target_met`: that weight
/// reached its target.
pub(crate) fn run_lead(end: &StepEnd, lost: bool, weighed: bool, target_met: bool) -> RunLead {
    let pouring = end.stop_pouring.is_some() && weighed && !target_met;
    match &end.rule {
        _ if lost => RunLead::Instruction,
        EndRule::MachineSession { session, .. } => RunLead::of_flow(*session),
        EndRule::Weight { .. } if weighed => RunLead::Weight,
        EndRule::Timer { .. } | EndRule::Tap if pouring => RunLead::Weight,
        // The timer runs on after the weight, and with the scale lost.
        EndRule::Timer { .. } => RunLead::Time,
        EndRule::Tap if end.expected_s.is_some() => RunLead::Time,
        EndRule::Weight { .. } | EndRule::Tap | EndRule::Skipped => RunLead::Instruction,
    }
}

/// A link of the library chain: a step's glyph and its key numbers
/// ("☕ 18 → 36 g › ♨ 130 g").
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChainLink {
    pub step_id: String,
    pub glyph: String,
    pub text: Option<String>,
}

/// The glyph of a step made on a newer Crema (designs/recipes `K.STEP.unknown`).
pub const UNKNOWN_GLYPH: &str = "unknown";

pub(crate) fn mmss(s: u32) -> String {
    format!("{}:{:02}", s / 60, s % 60)
}

/// The profile each Shot step of a run's or a ready card's `view` starts on,
/// by name: for "the bean's profile" the one `resolved` for the step, `(id,
/// name)` by step id, or that there is none. A step that names its profile
/// says so already.
pub fn name_bean_profiles(view: &mut [StepView], resolved: &BTreeMap<String, (String, String)>) {
    for step in view {
        if let Some(StepDetail::Shot {
            profile_id,
            profile_name,
            bean_profile: true,
            ..
        }) = &mut step.detail
        {
            if let Some((id, name)) = resolved.get(&step.id) {
                profile_id.clone_from(id);
                name.trim().clone_into(profile_name);
            } else {
                crate::recipe_templates::NO_PROFILE.clone_into(profile_name);
            }
            step.secondary = Some(profile_name.clone());
        }
    }
}

fn detail(
    step: &RecipeStep,
    r: &ResolvedStep,
    shot_out_g: Option<f32>,
    u: &ViewUnits,
) -> Option<StepDetail> {
    Some(match &step.kind {
        StepKind::Shot(s) => {
            let (profile_id, profile_name, bean_profile) = match &s.profile {
                ProfileChoice::Profile { id, name, .. } => (id.clone(), name.clone(), false),
                ProfileChoice::BeanProfile {
                    fallback_id,
                    fallback_name,
                    ..
                } => (fallback_id.clone(), fallback_name.clone(), true),
            };
            StepDetail::Shot {
                profile_id,
                profile_name,
                bean_profile,
                dose_g: s.dose_g,
                yield_target: s.yield_target.as_ref().map(|y| y.target),
                temp_offset_c: s.temp_offset_c,
                preinf_s: s.preinf_s,
            }
        }
        StepKind::Steam(s) => StepDetail::Steam {
            milk_g: s.milk_g,
            steam_s: s.steam_s,
            steam_temp_c: s.steam_temp_c,
            milk: s.milk.as_ref().map(|m| m.wire().to_owned()),
            finish_c: s.finish_c,
            milk_finish_c: s.milk_finish_c(),
            texture: s.texture,
            vessel_id: s.vessel_id.clone(),
        },
        StepKind::Water(w) => {
            let (mode, value) = match w.amount.amount {
                WaterAmountKind::Grams(g) => (WaterMode::Grams, g),
                WaterAmountKind::TimesShot(x) => (WaterMode::TimesShot, x),
                WaterAmountKind::VolumeMl(_) => return None,
            };
            StepDetail::Water {
                mode,
                value,
                temp_c: w.temp_c,
                vessel_id: w.vessel_id.clone(),
                times_shot_max: shot_out_g.and_then(crate::hot_water::times_shot_max),
                runs_as: r
                    .water_pours()
                    .filter(|(_, clamp)| clamp.is_some())
                    .map(|(g, _)| format!("Runs as {}", weight(g, &u.weight))),
            }
        }
        StepKind::Manual(m) => StepDetail::Hand {
            kind: m.kind,
            target: m.target.as_ref().map(|t| t.target),
            contents: m.contents.clone(),
            duration_s: m.duration_s,
            advance: m.advance,
            vessel_id: m.vessel_id.clone(),
        },
        StepKind::Unknown(_) => return None,
    })
}

/// The main and second value words of a step, for this cup.
fn values(step: &RecipeStep, r: &ResolvedStep, u: &ViewUnits) -> (Option<String>, Option<String>) {
    let w = |g: f32| weight(g, &u.weight);
    match &step.kind {
        StepKind::Shot(s) => {
            let name = match &s.profile {
                ProfileChoice::Profile { name, .. } => name.trim().to_owned(),
                ProfileChoice::BeanProfile { fallback_name, .. } => {
                    format!("The bean's profile, else {}", fallback_name.trim())
                }
            };
            let primary = match (
                r.shot_dose_g.or(s.dose_g),
                r.shot_out_g,
                s.yield_target.as_ref().map(|y| y.target),
            ) {
                // "18 → 36 g": the dose's unit is the yield's.
                (Some(d), Some(out), _) if u.weight != "oz" => {
                    Some(format!("{} → {}", num(d, 1), w(out)))
                }
                (Some(d), Some(out), _) => Some(format!("{} → {}", w(d), w(out))),
                (None, Some(out), _) => Some(format!("→ {}", w(out))),
                (Some(d), None, Some(YieldTarget::Ratio(x))) => {
                    Some(format!("{} · 1:{}", w(d), num(x, 1)))
                }
                (None, None, Some(YieldTarget::Ratio(x))) => Some(format!("1:{}", num(x, 1))),
                (Some(d), None, _) => Some(w(d)),
                (None, None, _) => None,
            };
            (primary, Some(name))
        }
        StepKind::Steam(s) => {
            let primary = match (s.milk_g, s.steam_s) {
                (Some(g), _) => Some(format!("{} milk", w(g))),
                (None, Some(t)) => Some(format!("{} s", num(t, 0))),
                (None, None) => None,
            };
            (primary, s.steam_temp_c.map(|c| temp(c, &u.temp)))
        }
        StepKind::Water(wa) => {
            let primary = match wa.amount.amount {
                WaterAmountKind::Grams(g) => w(g),
                WaterAmountKind::VolumeMl(ml) => format!("{} mL", num(ml, 1)),
                WaterAmountKind::TimesShot(x) => match r.water_g {
                    Some(g) => format!("× {} the shot · {}", num(x, 1), w(g)),
                    None => format!("× {} the shot", num(x, 1)),
                },
            };
            (Some(primary), wa.temp_c.map(|c| temp(c, &u.temp)))
        }
        StepKind::Manual(m) => {
            let target = r.target.map(|t| match t.mode {
                TargetMode::Total => format!("to {}", w(t.g)),
                TargetMode::Add => format!("+{}", w(t.g)),
            });
            let time = match (r.end.expected_s, m.duration_s.filter(|d| *d > 0)) {
                (Some(e), _) => Some(format!("about {}", mmss(e))),
                (None, Some(d)) => Some(mmss(d)),
                (None, None) => None,
            };
            let primary = match (target, time) {
                (Some(a), Some(b)) => Some(format!("{a} · {b}")),
                (a, b) => a.or(b),
            };
            (primary, None)
        }
        StepKind::Unknown(_) => (None, Some("Made on a newer Crema".to_owned())),
    }
}

fn step_view(
    index: usize,
    step: &RecipeStep,
    r: &ResolvedStep,
    shot_out_g: Option<f32>,
    issues: &[RecipeIssue],
    u: &ViewUnits,
) -> StepView {
    let group = step.group();
    let info = step.kind.name().map(step_kind_info);
    let label = step
        .label
        .as_deref()
        .map(str::trim)
        .filter(|l| !l.is_empty());
    let default_label = match &step.kind {
        StepKind::Unknown(v) => v
            .get("kind")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("Step")
            .to_owned(),
        _ => info
            .as_ref()
            .map(|i| i.default_label.clone())
            .unwrap_or_default(),
    };
    let body = match &step.kind {
        StepKind::Manual(m) => m.body.clone(),
        StepKind::Unknown(v) => v
            .get("body")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
        _ => None,
    };
    let (primary, secondary) = values(step, r, u);
    StepView {
        id: step.id.clone(),
        number: u32::try_from(index + 1).unwrap_or(u32::MAX),
        group,
        kind: step.kind.name(),
        glyph: info.map_or_else(|| UNKNOWN_GLYPH.to_owned(), |i| i.glyph),
        label: label.map_or(default_label, str::to_owned),
        label_is_default: label.is_none(),
        prep: step.prep.clone(),
        body,
        primary,
        secondary,
        target: r.target,
        ends: r.end.clone(),
        progress: None,
        status: StepStatus::Pending,
        actions: StepActions::default(),
        refusal_note: None,
        note: None,
        issues: issues
            .iter()
            .filter(|i| i.step_id.as_deref() == Some(step.id.as_str()))
            .cloned()
            .collect(),
        detail: detail(step, r, shot_out_g, u),
        weighs_from_g: None,
        target_met: false,
        water_g: None,
        result: None,
    }
}

/// Each Water step's grams, for a cup's own view: the editor's has the words.
pub(crate) fn put_water(steps: &mut [StepView], resolved: &ResolvedRecipe) {
    for (view, r) in steps.iter_mut().zip(&resolved.steps) {
        view.water_g = r.water_pours().map(|(g, _)| g);
    }
}

/// Every step's view for this cup, with its issues.
#[must_use]
pub fn step_views(
    doc: &RecipeDoc,
    resolved: &ResolvedRecipe,
    issues: &[RecipeIssue],
    units: &ViewUnits,
) -> Vec<StepView> {
    // The yield the last Shot before each step sets, for × the shot.
    let mut shot_out_g = None;
    doc.steps
        .iter()
        .zip(&resolved.steps)
        .enumerate()
        .map(|(i, (s, r))| {
            let view = step_view(i, s, r, shot_out_g, issues, units);
            if matches!(s.kind, StepKind::Shot(_)) {
                shot_out_g = r.shot_out_g;
            }
            view
        })
        .collect()
}

/// The library chain of `doc`: every step's glyph and main value.
#[must_use]
pub fn recipe_chain(doc: &RecipeDoc, units: &ViewUnits) -> Vec<ChainLink> {
    let resolved = resolve_steps(doc, &ResolveCup::default());
    step_views(doc, &resolved, &[], units)
        .into_iter()
        .map(|v| ChainLink {
            step_id: v.id,
            glyph: v.glyph,
            text: v.primary,
        })
        .collect()
}

/// The devices a recipe needs (§2.5): every known step's `needs`, in the
/// role order. An Unknown machine step adds the De1, so a relay field never
/// offers it to a phone that can't run it.
#[must_use]
pub fn recipe_needs(doc: &RecipeDoc) -> Vec<DeviceRole> {
    let mut needs = step_needs(doc);
    if recipe_weighs_on(doc) == DeviceRole::DoseScale {
        needs.retain(|r| *r != DeviceRole::CupScale);
        if !needs.contains(&DeviceRole::DoseScale) {
            needs.push(DeviceRole::DoseScale);
        }
    }
    needs
}

/// The scale a recipe's run weighs on (DECISIONS X48): the one it remembers
/// ([`RecipeDoc::weigh_on`]) when no step needs the machine, else the cup
/// scale, whose weight a shot needs.
#[must_use]
pub fn recipe_weighs_on(doc: &RecipeDoc) -> DeviceRole {
    if step_needs(doc).contains(&DeviceRole::De1) {
        DeviceRole::CupScale
    } else {
        doc.weigh_on
    }
}

fn step_needs(doc: &RecipeDoc) -> Vec<DeviceRole> {
    let mut needs = Vec::new();
    for s in &doc.steps {
        let roles = match s.kind.name() {
            Some(k) => step_kind_info(k).needs,
            None if s.group() == StepGroup::Machine => vec![DeviceRole::De1],
            None => vec![],
        };
        for r in roles {
            if !needs.contains(&r) {
                needs.push(r);
            }
        }
    }
    needs
}

pub(crate) fn icon_name(doc: &RecipeDoc) -> Option<String> {
    match &doc.icon {
        Some(RecipeIcon::Glyph(g)) => Some(g.clone()),
        Some(RecipeIcon::Other(_)) | None => None,
    }
}

/// The [`RecipeSummary`] of a recipe document. A recipe with no hand brew
/// has no method, dose or water: `method` is empty and `dose_g` and
/// `water_g` are 0, and the row shows its [`RecipeSummary::chain`].
#[must_use]
pub fn recipe_doc_summary(doc: &RecipeDoc, units: &ViewUnits) -> RecipeSummary {
    let resolved = resolve_steps(doc, &ResolveCup::default());
    let (method, dose_g, water_g, temp_c) =
        resolved
            .brew
            .as_ref()
            .map_or((String::new(), 0.0, 0.0, None), |b| {
                (
                    b.method.clone(),
                    b.dose_g,
                    b.water_g,
                    b.temp_c.filter(|t| t.is_finite()),
                )
            });
    let mut timed = false;
    let mut total_ms = 0u64;
    let mut open_ended = false;
    for s in &doc.steps {
        if let StepKind::Manual(m) = &s.kind {
            match m.duration_s {
                Some(d) => {
                    timed = true;
                    total_ms = total_ms.saturating_add(u64::from(d) * 1000);
                }
                None => open_ended |= m.target.is_none(),
            }
        }
    }
    RecipeSummary {
        id: doc.id.clone(),
        name: doc.name.trim().to_owned(),
        method,
        dose_g,
        water_g,
        temp_c,
        estimated: timed.then_some(crate::brew::RecipeTimeEstimate {
            total_ms,
            open_ended,
        }),
        step_count: u32::try_from(doc.steps.len()).unwrap_or(u32::MAX),
        icon: icon_name(doc),
        chain: recipe_chain(doc, units),
        needs: recipe_needs(doc),
    }
}

/// The Hand brew group (§6.2).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandBrewView {
    pub method: String,
    pub dose_g: f32,
    /// As stored: grams or 1:x.
    pub water: YieldTarget,
    /// This cup's grams.
    pub water_g: f32,
    pub temp_c: Option<f32>,
}

/// Add a step (§6.2): The machine and By hand, from the kind table.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddStepView {
    pub machine: Vec<StepKindInfo>,
    pub hand: Vec<StepKindInfo>,
    /// False at the cap.
    pub enabled: bool,
    /// "20 steps is the most" at the cap.
    pub note: Option<String>,
}

/// The Usually with group (A18).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsuallyView {
    pub coffee_key: Option<String>,
    pub coffee_name: Option<String>,
    pub roaster: Option<String>,
    pub grinder_id: Option<String>,
}

/// One grinder model of the editor's Grinder settings group (#861).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeGrinderView {
    /// The catalogue id the recipe keys its settings by.
    pub model: String,
    /// The model's name ("BOOKOO Motto 80"); its id when Crema doesn't
    /// know the model.
    pub name: String,
    /// What it can be set to; `None`: Crema can't set this model. Its
    /// settings are kept and never sent, and the row shows them with a
    /// Clear (X58(3)).
    pub settable: Option<GrinderSettable>,
    /// The recipe's settings for it, as stored; `null` = none.
    #[typeshare(serialized_as = "Json")]
    pub settings: serde_json::Value,
    /// The stored settings as a person reads them ("preset 2, 600 rpm"),
    /// for a model Crema can't set, which has no fields to show them in.
    pub summary: Option<String>,
    /// A grinder of this model is in Devices.
    pub on_devices: bool,
}

/// The models the group shows: those in Devices that Crema can set, then
/// every other model the recipe has settings for, so they can be seen and
/// cleared, Crema able to set it or not (X58(3)). Empty: no group.
fn recipe_grinders(doc: &RecipeDoc, facts: &RecipeFacts) -> Vec<RecipeGrinderView> {
    let devices: &[String] = facts
        .library
        .as_ref()
        .map(|l| l.grinder_models.as_slice())
        .unwrap_or_default();
    let stored = doc.grinder_settings.iter().map(|g| &g.grinder_model);
    let mut out: Vec<RecipeGrinderView> = Vec::new();
    for model in devices.iter().chain(stored) {
        if out.iter().any(|g| &g.model == model) {
            continue;
        }
        let settings = doc
            .grinder_settings
            .iter()
            .find(|g| &g.grinder_model == model)
            .map(|g| &g.settings);
        let entry = catalogue_entry(model);
        let settable = grinder_settable_for(Some(model)).filter(|_| entry.is_some());
        if settable.is_none() && settings.is_none() {
            continue;
        }
        out.push(RecipeGrinderView {
            model: model.clone(),
            name: entry.map_or_else(|| model.clone(), |e| e.name()),
            summary: settings
                .filter(|_| settable.is_none())
                .map(settings_summary),
            settable,
            settings: settings.map_or(serde_json::Value::Null, |s| {
                serde_json::Value::Object(s.clone())
            }),
            on_devices: devices.contains(model),
        });
    }
    out
}

/// A recipe's stored settings for one grinder as a person reads them:
/// "preset ‘Espresso’, 600 rpm, feed 40 rpm", then any other value by its
/// key. Empty settings read "No values".
fn settings_summary(settings: &serde_json::Map<String, serde_json::Value>) -> String {
    use serde_json::Value as V;
    let plain = |v: &V| match v {
        V::String(s) => s.clone(),
        other => other.to_string(),
    };
    let preset = |p: &V| {
        let name = p
            .get("name")
            .and_then(V::as_str)
            .map(str::trim)
            .filter(|n| !n.is_empty());
        match (name, p.get("index").and_then(V::as_i64)) {
            (Some(name), _) => format!("preset \u{2018}{name}\u{2019}"),
            (None, Some(-1)) => "manual mode".to_owned(),
            (None, Some(i)) => format!("preset {}", i + 1),
            (None, None) => format!("preset {}", plain(p)),
        }
    };
    let mut parts: Vec<String> = Vec::new();
    for key in ["preset", "grindRpm", "feedRpm"] {
        if let Some(v) = settings.get(key) {
            parts.push(match key {
                "preset" => preset(v),
                "grindRpm" => format!("{} rpm", plain(v)),
                _ => format!("feed {} rpm", plain(v)),
            });
        }
    }
    for (key, v) in settings {
        if !matches!(key.as_str(), "preset" | "grindRpm" | "feedRpm") {
            parts.push(format!("{key} {}", plain(v)));
        }
    }
    if parts.is_empty() {
        "No values".to_owned()
    } else {
        parts.join(", ")
    }
}

/// The Details group.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetailsView {
    pub drinker: Option<String>,
    pub notes: Option<String>,
    pub credit: Option<String>,
    pub source_url: Option<String>,
    pub pin_rank: Option<u32>,
}

/// The editor page (§6.2): every row the shell draws, with its values,
/// issues and enabled actions.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeEditorView {
    pub id: String,
    /// As stored; the shell shows [`Self::suggested_name`] grey when empty.
    pub name: String,
    pub suggested_name: SuggestedName,
    /// A built-in: read-only, Duplicate to edit.
    pub read_only: bool,
    pub icon: Option<String>,
    pub chain: Vec<ChainLink>,
    pub needs: Vec<DeviceRole>,
    /// The scale it weighs on, when the recipe may choose one: no step needs
    /// the machine. `None` = no choice, the cup scale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weigh_on: Option<DeviceRole>,
    pub page: RecipePage,
    pub brew: Option<HandBrewView>,
    pub steps: Vec<StepView>,
    pub add_step: AddStepView,
    pub usually: UsuallyView,
    /// The Grinder settings group; empty = no group.
    pub grinders: Vec<RecipeGrinderView>,
    pub details: DetailsView,
    /// Every issue, recipe-level first.
    pub issues: Vec<RecipeIssue>,
    /// Some issue blocks Save.
    pub blocks_save: bool,
    /// How many issues block running ("1 thing to fix before it can run").
    pub blocks_run: u32,
}

/// The editor view of `doc`, checked against `facts`.
#[must_use]
pub fn recipe_editor_view(
    doc: &RecipeDoc,
    facts: &RecipeFacts,
    units: &ViewUnits,
) -> RecipeEditorView {
    let resolved = resolve_steps(doc, &ResolveCup::default());
    let issues = validate_recipe(doc, facts);
    let steps = step_views(doc, &resolved, &issues, units);
    let at_cap = doc.steps.len() >= RECIPE_STEP_CAP;
    let (machine, hand): (Vec<StepKindInfo>, Vec<StepKindInfo>) = step_kind_table()
        .into_iter()
        .partition(|i| i.needs.contains(&DeviceRole::De1));
    let brew = doc
        .brew
        .as_ref()
        .zip(resolved.brew.as_ref())
        .and_then(|(b, r)| {
            let HandWaterTarget::Mass(water) = b.water.target else {
                return None;
            };
            Some(HandBrewView {
                method: b.method.clone(),
                dose_g: b.dose_g,
                water,
                water_g: r.water_g,
                temp_c: b.temp_c,
            })
        });
    let coffee = doc.usually.coffee.as_ref();
    RecipeEditorView {
        id: doc.id.clone(),
        name: doc.name.clone(),
        suggested_name: suggested_name(doc),
        read_only: crate::is_builtin_recipe(&doc.id),
        icon: icon_name(doc),
        chain: steps
            .iter()
            .map(|v| ChainLink {
                step_id: v.id.clone(),
                glyph: v.glyph.clone(),
                text: v.primary.clone(),
            })
            .collect(),
        needs: recipe_needs(doc),
        weigh_on: (!step_needs(doc).contains(&DeviceRole::De1)).then_some(doc.weigh_on),
        page: recipe_page(doc),
        brew,
        steps,
        add_step: AddStepView {
            machine,
            hand,
            enabled: !at_cap,
            note: at_cap.then(|| format!("{RECIPE_STEP_CAP} steps is the most")),
        },
        usually: UsuallyView {
            coffee_key: coffee.map(|c| c.coffee_key.clone()),
            coffee_name: coffee.map(|c| c.name.clone()),
            roaster: coffee.and_then(|c| c.roaster.clone()),
            grinder_id: doc.usually.grinder_id.clone(),
        },
        grinders: recipe_grinders(doc, facts),
        details: DetailsView {
            drinker: doc.drinker.clone(),
            notes: doc.notes.clone(),
            credit: doc.credit.clone(),
            source_url: doc.source_url.clone(),
            pin_rank: doc.pin_rank,
        },
        blocks_save: issues.iter().any(|i| i.tier == IssueTier::BlocksSave),
        blocks_run: u32::try_from(
            issues
                .iter()
                .filter(|i| i.tier == IssueTier::BlocksRun)
                .count(),
        )
        .unwrap_or(u32::MAX),
        issues,
    }
}

/// A run's phase.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RunPhase {
    /// Selected and ready; nothing has run.
    Armed,
    Running,
    Paused,
    /// Every step done or skipped; the Done card.
    Done,
    /// Ended early (End, a pick, the timeout).
    Ended,
    /// Still selected but not armed: the DE1 slept while it was armed
    /// (§3.12), so no flow counts for it until it is armed again.
    Parked,
    /// On a remote only: a phase of a newer hub's, which this build doesn't
    /// know (`recipe_relay_read`). The run shows; nothing can be done on it.
    Unknown,
}

/// A clock as an anchor (§3.2): the shell's only arithmetic is
/// `elapsed_ms + (now − at_ms)` while `running`.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunClock {
    #[typeshare(serialized_as = "I64")]
    pub elapsed_ms: u64,
    /// Wall-clock ms the anchor was taken at.
    #[typeshare(serialized_as = "I64")]
    pub at_ms: u64,
    pub running: bool,
}

/// Which way a step clock counts.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClockCounts {
    Up,
    Down,
}

/// The current step's clock, as an anchor.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepClock {
    /// Remaining (counting down) or elapsed (counting up), ms at `at_ms`.
    #[typeshare(serialized_as = "I64")]
    pub remaining_ms: u64,
    #[typeshare(serialized_as = "I64")]
    pub at_ms: u64,
    pub running: bool,
    pub counts: ClockCounts,
}

/// What a run holds, one field per surface (§3.13).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunHolds {
    /// Feeds `idle_sleep_busy` inside the core.
    pub de1_awake: bool,
    /// Both savers.
    pub saver: bool,
    /// Web wake lock, Android `FLAG_KEEP_SCREEN_ON`.
    pub screen: bool,
    /// A timed screen hold (Q1's armed start-on-first-pour).
    #[typeshare(serialized_as = "Option<I64>")]
    pub screen_until_ms: Option<u64>,
    /// Android's background link.
    pub keep_alive: bool,
    /// Firmware flash, both shells.
    pub flash_blocked: bool,
    /// Web reload, update and restore.
    pub reload_waits: bool,
}

/// The Done card (§3.12): what the cup was, shown on the next cup's armed
/// view until it fades. Every line is the core's.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoneCard {
    /// The run it closed.
    pub run_id: String,
    /// One line per step ("Bloom · 45 g · 0:45", "Shot skipped").
    pub lines: Vec<String>,
    /// How long the cup took, its run clock where it closed (pauses
    /// excluded): the card's "done · 3:34". 0 on a card from before it.
    #[serde(default)]
    #[typeshare(serialized_as = "I64")]
    pub duration_ms: u64,
    /// "Back to … for next cup", from the cup the run ended; `None` when no
    /// one-off ended (filled where the cup lives).
    pub reset_line: Option<String>,
    /// An unsaved grind ("Grind 13.5 not saved to the bag"), filled where the
    /// grind lives.
    pub grind_line: Option<String>,
    /// Wall-clock ms the card fades at.
    #[typeshare(serialized_as = "I64")]
    pub fades_at_ms: u64,
}

/// What a [`RunScaleNote`] says of the run's scale.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RunScaleNoteKind {
    /// Its link is gone: the weight's end of a step waits for it, or for Next.
    Lost,
    /// It reads on where it was.
    Back,
    /// It came back with another zero, so its weights are off for this run.
    Rezeroed,
}

/// The runner's note on a scale that dropped mid-run (#877).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunScaleNote {
    pub kind: RunScaleNoteKind,
    /// "Dose scale lost at 96 g."
    pub title: String,
    /// What it means for the brew; `None` once it is back.
    pub body: Option<String>,
}

/// A run as both shells and the relay draw it (§3.2). The runner
/// (`recipe_run`) fills it; before a run it is the armed view of the recipe,
/// from [`recipe_armed_view`]. The detach offer comes with the machine steps.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeRunView {
    /// `run:<uuid-v7>`, minted at arm; `None` for a preview.
    pub run_id: Option<String>,
    pub recipe_id: String,
    pub recipe_name: String,
    pub phase: RunPhase,
    pub page: RecipePage,
    /// The scale the run weighs on ([`recipe_weighs_on`]): whose readings it
    /// takes, whose weight the runner shows and whose loss it speaks of.
    #[serde(default)]
    pub weighs_on: DeviceRole,
    /// What became of that scale mid-run, when it is the dose scale: lost,
    /// back, or back with another zero (#877). `None` otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale_note: Option<RunScaleNote>,
    /// The hand brew for this cup: its dose and where that came from, its
    /// water. `None` for a recipe without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brew: Option<ResolvedBrew>,
    /// This cup's dose for the hand brew, and what can be done to it (#1215).
    /// `None` for a recipe without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brew_dose: Option<BrewDoseView>,
    /// The current step's id.
    pub current: Option<String>,
    pub steps: Vec<StepView>,
    pub clock: RunClock,
    pub step_clock: Option<StepClock>,
    pub holds: RunHolds,
    /// When the core wants its next tick, on its monotonic clock.
    #[typeshare(serialized_as = "Option<I64>")]
    pub next_wake_ms: Option<u64>,
    /// The last cup's card, on the next cup's armed view.
    pub done: Option<DoneCard>,
    /// "↺ Not part of this recipe" on the machine step just done (§3.9).
    pub detach_offer: Option<DetachOffer>,
    /// Armed, and the first pour on the cup scale starts it: the shells pass
    /// it that scale's weight. Says nothing of the screen
    /// ([`RunHolds::screen_until_ms`]). Not set by an older hub.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub starts_on_pour: bool,
    /// Why an armed start-on-pour run hasn't started on a pour (#940): the
    /// last cup is still on the cup scale, so it waits for the scale to read
    /// under the threshold. Start stays available. `None` otherwise.
    pub start_note: Option<String>,
    /// What armed this run when it wasn't a tap here (§3.8): the card says
    /// "Armed by Home Assistant · Undo". `None` for a local arm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub armed_by: Option<HeadlessSource>,
    /// A shot, steam, hot water or a flush runs on the DE1, or a shot is
    /// still settling: Pause and Skip wait for it. A start only asked for
    /// doesn't count. It says nothing about whether a pick is allowed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flow_running: bool,
    /// The shot, water or steam asked for that the DE1 hasn't begun: it waits
    /// for the profile, or for the machine. The card then says it starts, not
    /// what to tap. `None` once it runs or the start is given up, and from an
    /// older hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starting: Option<MachineSession>,
    /// The one shot of the recipe for this cup, and what can be done to it
    /// (#1494). `None` for a recipe with none or several, one whose profile
    /// isn't known here, and from an older hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot: Option<RecipeShotView>,
    /// The recipe's first Steam step in this cup, on a ready view alone: as
    /// Start would give it, with what waits for that (#1494). A run's is
    /// `SteamMilkView.step`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steam: Option<SteamStepView>,
    /// The hot water that follows the shot by itself (#864): that it will,
    /// its countdown, or why it waits for a tap. `None` otherwise, and from
    /// an older hub: the step then shows with Start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water_follow: Option<WaterFollowView>,
    /// What leads the runner's card, while the run runs or is paused. An
    /// armed run has one only while a shot, water or steam runs on the DE1.
    /// `None` else, and from an older hub: the remote then goes by the step's
    /// kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead: Option<RunLead>,
    /// The current step won't end by itself from here, only on Next: a step
    /// ended by a tap, one whose time or weight is up but holds for one, or a
    /// weight with no scale to read it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waits_for_next: bool,
}

/// A longer wait than this isn't a countdown: a clock that differs from the
/// hub's.
const WATER_WAIT_MAX_MS: i64 = 8_000;

/// "Water in 4 s" at `now_ms`; past its time the DE1 is about to start it.
#[must_use]
pub fn water_countdown_text(ends_at_ms: Option<i64>, now_ms: i64) -> String {
    let left = ends_at_ms.map_or(0, |at| at.saturating_sub(now_ms).min(WATER_WAIT_MAX_MS));
    if left > 0 {
        format!("Water in {} s", (left + 999) / 1_000)
    } else {
        "Starting the water".to_owned()
    }
}

/// The countdown's line: "109 g at 90 °C, 3 × the 36.4 g in the cup. Leave
/// the cup where it is." `step`: the Water step. `shot_g`: the shot's weight.
#[must_use]
pub fn water_countdown_line(step: &StepView, shot_g: Option<f32>, u: &ViewUnits) -> String {
    let leave = "Leave the cup where it is.";
    let Some(StepDetail::Water {
        mode,
        value,
        temp_c,
        ..
    }) = &step.detail
    else {
        return leave.to_owned();
    };
    let (g, of_shot) = match (mode, shot_g) {
        (WaterMode::Grams, _) => (*value, String::new()),
        (WaterMode::TimesShot, Some(shot)) => (
            crate::hot_water::times_shot_ml(*value, shot),
            format!(
                ", {} × the {} in the cup",
                num(*value, 1),
                weight(shot, &u.weight)
            ),
        ),
        (WaterMode::TimesShot, None) => return leave.to_owned(),
    };
    let (g, _) = crate::hot_water::clamp_ml(g);
    let at = temp_c.map_or_else(String::new, |c| format!(" at {}", temp(c, &u.temp)));
    format!("{}{at}{of_shot}. {leave}", weight(g, &u.weight))
}

/// Where the hot water after a shot is (#864).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WaterFollowKind {
    /// Before the start: a tap here makes the shot and its water. The button
    /// says so.
    Ready,
    /// Before the start: this cup's water will wait for a tap.
    WillWait,
    /// The shot runs, and the water follows it.
    Follows,
    /// The water starts at `ends_at_ms`, or was asked for and hasn't started.
    /// The big button is Stop.
    Countdown,
    /// It didn't start, and won't by itself.
    Waiting,
}

/// The hot water after the shot, as the runner's card shows it (#864).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaterFollowView {
    pub kind: WaterFollowKind,
    /// The Water step it is about.
    pub step_id: String,
    /// Why it waits, in bold: "The cup moved, so the water didn’t start."
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// "Leave the cup where it is."
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// Wall-clock ms the countdown ends at.
    #[typeshare(serialized_as = "Option<I64>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends_at_ms: Option<u64>,
}

/// Where a headless arm came from (§3.8): the pick verdict's source. A
/// headless source arms, and only arms: its entry point can't express a
/// step or a start.
pub use crate::recipe_pick::HeadlessSource;

/// "↺ Not part of this recipe" (§3.9): for a minute after a machine step is
/// done, its flow can be taken out of the run, this one or (on the Done
/// card) the run that just closed.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetachOffer {
    pub run_id: String,
    pub step_id: String,
    /// Wall-clock ms the offer ends at.
    #[typeshare(serialized_as = "I64")]
    pub until_ms: u64,
}

/// The armed view of `doc` for this cup, before anything runs: every step
/// pending with this cup's targets (the Manual page's staircase before
/// Start, and the editor's Preview run). An armed recipe holds nothing (Q1).
#[must_use]
pub fn recipe_armed_view(
    doc: &RecipeDoc,
    cup: &ResolveCup,
    units: &ViewUnits,
    run_id: Option<String>,
) -> RecipeRunView {
    let resolved = resolve_steps(doc, cup);
    let mut steps = step_views(doc, &resolved, &[], units);
    put_water(&mut steps, &resolved);
    RecipeRunView {
        run_id,
        recipe_id: doc.id.clone(),
        recipe_name: doc.name.trim().to_owned(),
        phase: RunPhase::Armed,
        page: recipe_page(doc),
        weighs_on: recipe_weighs_on(doc),
        scale_note: None,
        brew_dose: brew_dose_view(doc, &resolved, cup, true, units),
        brew: resolved.brew,
        current: steps.first().map(|s| s.id.clone()),
        steps,
        clock: RunClock::default(),
        step_clock: None,
        holds: RunHolds::default(),
        next_wake_ms: None,
        done: None,
        detach_offer: None,
        starts_on_pour: false,
        start_note: None,
        armed_by: None,
        flow_running: false,
        starting: None,
        shot: None,
        steam: None,
        water_follow: None,
        lead: None,
        waits_for_next: false,
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SummaryInput {
    doc: serde_json::Value,
    #[serde(default)]
    units: ViewUnits,
}

/// [`recipe_doc_summary`] over JSON: `{ doc, units? }` in, a
/// [`RecipeSummary`] out.
///
/// # Errors
/// On malformed input, or a recipe that needs a newer Crema.
pub fn recipe_doc_summary_json(input_json: &str) -> Result<String, String> {
    let input: SummaryInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let doc = RecipeDoc::from_value(input.doc).map_err(|e| e.to_string())?;
    serde_json::to_string(&recipe_doc_summary(&doc, &input.units)).map_err(|e| e.to_string())
}

/// The hand brew's first step, when this cup's dose is the hand brew's:
/// after a Shot step it was that shot's.
#[must_use]
pub fn recipe_brew_dose_step(doc: &RecipeDoc) -> Option<usize> {
    doc.brew.as_ref()?;
    doc.steps
        .iter()
        .position(|s| s.group() == StepGroup::Hand || matches!(s.kind, StepKind::Shot(_)))
        .filter(|i| doc.steps[*i].group() == StepGroup::Hand)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ArmedInput {
    doc: serde_json::Value,
    #[serde(default)]
    cup: ResolveCup,
    #[serde(default)]
    units: ViewUnits,
}

/// [`recipe_armed_view`] over JSON: `{ doc, cup?, units? }` in, a
/// [`RecipeRunView`] out (no run id).
///
/// # Errors
/// On malformed input, or a recipe that needs a newer Crema.
pub fn recipe_armed_view_json(input_json: &str) -> Result<String, String> {
    let input: ArmedInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let doc = RecipeDoc::from_value(input.doc).map_err(|e| e.to_string())?;
    serde_json::to_string(&recipe_armed_view(&doc, &input.cup, &input.units, None))
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_wait_for_the_water_counts_down_and_never_reads_as_a_long_one() {
        let at = |ends, now| water_countdown_text(ends, now);
        assert_eq!(at(Some(14_000), 10_000), "Water in 4 s");
        assert_eq!(at(Some(14_000), 10_001), "Water in 4 s");
        assert_eq!(at(Some(14_000), 13_999), "Water in 1 s");
        assert_eq!(at(Some(14_000), 14_000), "Starting the water");
        assert_eq!(at(None, 14_000), "Starting the water");
        // A clock far from the hub's.
        assert_eq!(at(Some(900_000), 0), "Water in 8 s");
        assert_eq!(at(Some(0), 900_000), "Starting the water");
    }

    /// X68: a Water step's × the shot stops where the shot before it
    /// reaches 250 g; past that, its row says what runs, and keeps its value.
    #[test]
    fn a_water_step_knows_its_cap_and_says_what_runs() {
        let water = |yield_g: f32, times: f32| {
            let doc = RecipeDoc::from_value(json!({
                "v": 1, "id": "recipe:w", "name": "Long black", "createdAt": 1, "updatedAt": 1,
                "steps": [
                    {"id": "s_shot0001", "kind": "shot", "profile": {"type": "profile", "id": "p", "name": "Adaptive"},
                     "doseG": 18, "yieldTarget": {"mode": "grams", "value": yield_g}},
                    {"id": "s_water001", "kind": "water", "amount": {"mode": "timesShot", "value": times}}
                ]
            }))
            .unwrap();
            let resolved = resolve_steps(&doc, &ResolveCup::default());
            let views = step_views(&doc, &resolved, &[], &ViewUnits::default());
            let Some(StepDetail::Water {
                times_shot_max,
                runs_as,
                value,
                ..
            }) = views[1].detail.clone()
            else {
                panic!("a Water step")
            };
            (times_shot_max, runs_as, value)
        };
        assert_eq!(water(60.0, 4.0), (Some(4.1), None, 4.0));
        // The shot's yield raised since: the step keeps 6 × and says so.
        assert_eq!(
            water(60.0, 6.0),
            (Some(4.1), Some("Runs as 250 g".to_owned()), 6.0)
        );
        assert_eq!(water(36.0, 6.0), (Some(6.0), None, 6.0));
    }

    fn drink() -> RecipeDoc {
        RecipeDoc::from_value(json!({
            "v": 1, "id": "recipe:d", "name": " Flat white ", "createdAt": 1, "updatedAt": 1,
            "icon": {"type": "glyph", "name": "flatwhite"},
            "steps": [
                {"id": "s_shot0001", "kind": "shot", "profile": {"type": "profile", "id": "p", "name": "Adaptive"},
                 "doseG": 18, "yieldTarget": {"mode": "grams", "value": 36}},
                {"id": "s_steam001", "kind": "steam", "milkG": 130, "steamTempC": 140},
                {"id": "s_flush001", "group": "machine", "kind": "flush", "label": "Flush"}
            ]
        }))
        .unwrap()
    }

    #[test]
    fn a_drinks_summary_has_its_chain_needs_and_icon_and_no_hand_brew() {
        let s = recipe_doc_summary(&drink(), &ViewUnits::default());
        assert_eq!(s.name, "Flat white");
        assert_eq!((s.method.as_str(), s.dose_g, s.water_g), ("", 0.0, 0.0));
        assert_eq!(s.icon.as_deref(), Some("flatwhite"));
        let chain: Vec<(&str, Option<&str>)> = s
            .chain
            .iter()
            .map(|l| (l.glyph.as_str(), l.text.as_deref()))
            .collect();
        assert_eq!(
            chain,
            [
                ("shot", Some("18 → 36 g")),
                ("milk", Some("130 g milk")),
                (UNKNOWN_GLYPH, None)
            ]
        );
        assert_eq!(s.needs, [DeviceRole::De1]);
    }

    #[test]
    fn words_follow_the_users_units() {
        let u = ViewUnits {
            weight: "oz".into(),
            temp: "F".into(),
        };
        let doc = drink();
        let r = resolve_steps(&doc, &ResolveCup::default());
        let views = step_views(&doc, &r, &[], &u);
        assert_eq!(views[0].primary.as_deref(), Some("0.63 oz → 1.27 oz"));
        assert_eq!(views[1].secondary.as_deref(), Some("284 °F"));
        assert_eq!(views[2].label, "Flush");
        assert_eq!(views[2].secondary.as_deref(), Some("Made on a newer Crema"));
    }

    #[test]
    fn the_armed_view_holds_nothing_and_picks_the_page_from_the_hand_brew() {
        let v = recipe_armed_view(
            &drink(),
            &ResolveCup::default(),
            &ViewUnits::default(),
            None,
        );
        assert_eq!(v.page, RecipePage::Espresso);
        assert_eq!(v.phase, RunPhase::Armed);
        assert_eq!(v.holds, RunHolds::default());
        assert_eq!(v.current.as_deref(), Some("s_shot0001"));
        let v60 = &crate::builtin_recipe_docs()[0];
        assert_eq!(recipe_page(v60), RecipePage::Manual);
    }

    #[test]
    fn an_old_recipes_summary_gains_the_chain_of_its_migration() {
        let old = crate::builtin_brew_recipes().remove(0);
        let s = crate::recipe_summary(&old);
        assert_eq!(s.chain.len(), old.steps.len());
        assert_eq!(s.chain[0].text.as_deref(), Some("to 50 g · 0:45"));
        assert_eq!(s.needs, [DeviceRole::CupScale]);
        assert_eq!(s.icon, None);
    }

    #[test]
    fn the_grinder_group_lists_what_crema_can_set_and_an_edit_keeps_the_rest() {
        const MOTTO: &str = "bookoo-motto-80";
        let doc = |settings: serde_json::Value| {
            serde_json::json!({"v": 1, "id": "recipe:placeholder", "name": "Placeholder",
                   "steps": [{"id": "s_shot0001", "kind": "shot"}],
                   "grinderSettings": settings, "createdAt": 1, "updatedAt": 1})
        };
        let view = |doc: &serde_json::Value, models: serde_json::Value| -> serde_json::Value {
            let input =
                serde_json::json!({"doc": doc, "facts": {"library": {"grinderModels": models}}});
            serde_json::from_str(
                &crate::recipe_edit::recipe_editor_view_json(&input.to_string()).unwrap(),
            )
            .unwrap()
        };
        // Nothing Crema can set: no group.
        let plain = doc(serde_json::json!([]));
        assert_eq!(
            view(&plain, serde_json::json!(["niche-zero"]))["grinders"],
            serde_json::json!([])
        );
        // In Devices twice: one row, empty.
        let got = view(&plain, serde_json::json!(["niche-zero", MOTTO, MOTTO]));
        assert_eq!(got["grinders"].as_array().unwrap().len(), 1);
        assert_eq!(got["grinders"][0]["name"], "BOOKOO Motto 80");
        assert_eq!(got["grinders"][0]["settings"], serde_json::Value::Null);
        assert_eq!(got["grinders"][0]["onDevices"], true);
        // Only in the recipe: shown, so it can be cleared, Crema able to
        // set the model (fields) or not (a summary, X58(3)).
        let theirs = doc(serde_json::json!([
            {"grinderModel": "niche-zero", "settings": {"grindRpm": 600}},
            {"grinderModel": MOTTO, "settings": {"grindRpm": 1200, "later": 1}}
        ]));
        let got = view(&theirs, serde_json::json!(["niche-zero"]));
        let rows = got["grinders"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["name"], "Niche Zero");
        assert_eq!(rows[0]["settable"], serde_json::Value::Null);
        assert_eq!(rows[0]["summary"], "600 rpm");
        assert_eq!(rows[0]["onDevices"], true);
        assert_eq!(rows[1]["onDevices"], false);
        assert!(rows[1]["settable"].is_object());
        assert_eq!(rows[1]["summary"], serde_json::Value::Null);
        assert_eq!(
            rows[1]["settings"],
            serde_json::json!({"grindRpm": 1200, "later": 1})
        );
        // Cleared: the other model's entry stays, and the row goes.
        let input = serde_json::json!({"doc": theirs, "op": {"type": "setGrinderSettings",
            "content": {"model": MOTTO, "settingsJson": null}},
            "facts": {"library": {"grinderModels": ["niche-zero"]}}});
        let out: serde_json::Value = serde_json::from_str(
            &crate::recipe_edit::recipe_edit_json(&input.to_string()).unwrap(),
        )
        .unwrap();
        assert_eq!(out["view"]["grinders"].as_array().unwrap().len(), 1);
        assert_eq!(
            out["doc"]["grinderSettings"][0]["grinderModel"],
            "niche-zero"
        );
        // The one Crema can't set clears too, and the group goes.
        let input = serde_json::json!({"doc": out["doc"], "op": {"type": "setGrinderSettings",
            "content": {"model": "niche-zero", "settingsJson": null}},
            "facts": {"library": {"grinderModels": ["niche-zero"]}}});
        let out: serde_json::Value = serde_json::from_str(
            &crate::recipe_edit::recipe_edit_json(&input.to_string()).unwrap(),
        )
        .unwrap();
        assert_eq!(out["view"]["grinders"], serde_json::json!([]));
        assert_eq!(out["doc"]["grinderSettings"], serde_json::json!([]));
    }

    #[test]
    fn a_model_crema_does_not_know_shows_by_its_id_with_what_it_keeps() {
        let input = serde_json::json!({"doc": {"v": 1, "id": "recipe:placeholder",
            "name": "Placeholder", "steps": [{"id": "s_shot0001", "kind": "shot"}],
            "grinderSettings": [{"grinderModel": "example-grinder",
                "settings": {"feedRpm": 30, "preset": {"index": 1, "name": " "}, "dial": "4.5"}}],
            "createdAt": 1, "updatedAt": 1}, "facts": {}});
        let got: serde_json::Value = serde_json::from_str(
            &crate::recipe_edit::recipe_editor_view_json(&input.to_string()).unwrap(),
        )
        .unwrap();
        let row = &got["grinders"][0];
        assert_eq!(row["name"], "example-grinder");
        assert_eq!(row["settable"], serde_json::Value::Null);
        assert_eq!(row["summary"], "preset 2, feed 30 rpm, dial 4.5");
        let empty = serde_json::Map::new();
        assert_eq!(super::settings_summary(&empty), "No values");
        let manual = serde_json::json!({"preset": {"index": -1}});
        assert_eq!(
            super::settings_summary(manual.as_object().unwrap()),
            "manual mode"
        );
    }
}
