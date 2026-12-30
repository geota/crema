//! Containers (#668, `container-weights.md`): the vessels a user stores the
//! empty weight of (a dosing cup, a jug, a glass, a mug, a server, a bowl),
//! so Crema can show net weight without a tare.
//!
//! This is the library model only: the record, the shared [`Contents`] and
//! [`Target`] types recipe steps also use, the matcher, edits with a soft
//! delete, and the backup line's reader. The live behaviour on a scale (the
//! active vessel, recognition, measures, ledgers) is #669's.
//!
//! - **The shape is presentation only:** the icon and the default name.
//!   Nothing reads it for behaviour.
//! - **The usual scale** decides which scale a container is looked for on;
//!   its default comes from the shape, and the user may change it.
//! - **A delete is soft** and never undone by a reference: a step or a
//!   measure naming a deleted container gets nothing back.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use typeshare::typeshare;

use crate::scale_buttons::ScaleRole;

/// How a container looks: its icon and default name. Presentation only.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ContainerShape {
    DoseCup,
    Portafilter,
    Jug,
    Mug,
    Cup,
    Glass,
    Server,
    Bowl,
    #[default]
    Other,
}

impl ContainerShape {
    /// The scale a new container of this shape is looked for on: a dosing
    /// cup or a portafilter on the dose scale, everything else on the cup
    /// scale.
    #[must_use]
    pub fn default_usual_scale(self) -> UsualScale {
        match self {
            Self::DoseCup | Self::Portafilter => UsualScale::Dose,
            _ => UsualScale::Cup,
        }
    }
}

/// Which scale a container is looked for on. `Any` fits either.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UsualScale {
    Dose,
    #[default]
    Cup,
    Any,
}

impl UsualScale {
    /// Whether a container with this usual scale is looked for on `scale`.
    #[must_use]
    pub fn fits(self, scale: ScaleRole) -> bool {
        matches!(
            (self, scale),
            (Self::Any, _) | (Self::Dose, ScaleRole::Dose) | (Self::Cup, ScaleRole::Cup)
        )
    }
}

/// What a weight is: the step's (or the container's usual) contents. Shared
/// with recipe steps. Only `Dose`, `Milk`, `Beverage` and `Water` change
/// behaviour; the rest are display and history.
///
/// On the wire, a plain string: `"dose"`, `"milk"`, `"beverage"`, `"water"`,
/// `"ice"`, or any other name (trimmed) for [`Contents::Other`]. A known name
/// in any case is that kind ("Milk" is milk).
#[typeshare(serialized_as = "String")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Contents {
    Dose,
    Milk,
    Beverage,
    Water,
    Ice,
    /// Anything a step names: ice cream, cocoa, syrup, tea, sugar.
    Other(String),
}

impl Contents {
    /// The wire string: a known kind's name, or the other name.
    #[must_use]
    pub fn wire(&self) -> &str {
        match self {
            Self::Dose => "dose",
            Self::Milk => "milk",
            Self::Beverage => "beverage",
            Self::Water => "water",
            Self::Ice => "ice",
            Self::Other(name) => name,
        }
    }

    /// Read a wire string: `None` when it's blank after trimming.
    #[must_use]
    pub fn from_wire(raw: &str) -> Option<Self> {
        let name = raw.trim();
        if name.is_empty() {
            return None;
        }
        Some(match name.to_ascii_lowercase().as_str() {
            "dose" => Self::Dose,
            "milk" => Self::Milk,
            "beverage" => Self::Beverage,
            "water" => Self::Water,
            "ice" => Self::Ice,
            _ => Self::Other(crate::grinder::clean_grinder_name(name)),
        })
    }
}

impl Serialize for Contents {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.wire())
    }
}

impl<'de> Deserialize<'de> for Contents {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(d)?;
        Self::from_wire(&raw).ok_or_else(|| serde::de::Error::custom("blank contents"))
    }
}

/// The device a target weighs on, by role. Shared with recipe steps.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeviceRole {
    De1,
    #[default]
    CupScale,
    DoseScale,
    Grinder,
    Thermometer,
    Refractometer,
}

/// Whether a target counts what the step adds, or the vessel's running total.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TargetMode {
    /// What the step adds ("Add 100 g ice").
    #[default]
    Add,
    /// The running total ("Pour to 250 g").
    Total,
}

/// A step's weight target. Shared with recipe steps.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub mode: TargetMode,
    /// Grams, greater than 0.
    pub g: f32,
    /// The scale it weighs on: the cup scale when omitted.
    #[serde(default)]
    pub on: DeviceRole,
}

impl Target {
    /// Whether the target can be used: grams finite and greater than 0.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.g.is_finite() && self.g > 0.0
    }
}

/// A vessel the user stores the empty weight of: a bean-library record, next
/// to the grinders, synced in backups. Read leniently (`default` on every
/// field), so a stored row with a missing field still loads.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Container {
    /// Stable id, `container:<uuid v7>` ([`add_container`] mints it).
    pub id: String,
    pub name: String,
    /// The weight subtracted while it's on a scale, grams.
    pub empty_g: f32,
    /// What it holds, grams, for an over-fill warning.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capacity_g: Option<f32>,
    pub shape: ContainerShape,
    pub usual_scale: UsualScale,
    /// What its net weight is when no step says: "milk" on a jug. A hint, on
    /// any shape.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usual_contents: Option<Contents>,
    /// Unix epoch ms.
    #[typeshare(serialized_as = "I64")]
    pub created_at: i64,
    /// Unix epoch ms of the last change.
    #[typeshare(serialized_as = "I64")]
    pub updated_at: i64,
    /// Unix epoch ms of its tombstone; `None` = not deleted.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[typeshare(serialized_as = "Option<I64>")]
    pub deleted_at: Option<i64>,
}

impl Container {
    /// Not deleted: offered, matched and pickable.
    #[must_use]
    pub fn is_live(&self) -> bool {
        self.deleted_at.is_none()
    }

    /// Beans are weighed in it: a dosing cup, or one that usually holds the
    /// dose.
    #[must_use]
    pub fn is_for_dosing(&self) -> bool {
        self.shape == ContainerShape::DoseCup || self.usual_contents == Some(Contents::Dose)
    }
}

/// What the user typed in the add or edit sheet.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ContainerDraft {
    pub name: String,
    pub empty_g: f32,
    pub capacity_g: Option<f32>,
    pub shape: ContainerShape,
    /// `None` = the shape's default ([`ContainerShape::default_usual_scale`]).
    pub usual_scale: Option<UsualScale>,
    pub usual_contents: Option<Contents>,
}

/// Why a draft can't be saved, in the sheet's words.
pub const NAME_NEEDED: &str = "Give it a name.";
/// Why a draft can't be saved, in the sheet's words.
pub const EMPTY_WEIGHT_NEEDED: &str = "Enter its empty weight, more than 0 g.";

/// The matching tolerance for a container: `max(1.0 g, 0.5 % of empty_g)`.
#[must_use]
pub fn container_tolerance_g(empty_g: f32) -> f32 {
    (empty_g.abs() * 0.005).max(1.0)
}

/// Which containers a reading matches.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "details", rename_all = "camelCase")]
pub enum ContainerMatch {
    None,
    One(String),
    /// Several: the preferred one first when it's among them, then in the
    /// order the candidates were given (the caller passes most recently used
    /// first).
    Many(Vec<String>),
}

/// The containers `reading_g` matches on `scale`: live ones whose usual scale
/// fits and whose empty weight is within its tolerance of the reading.
/// `preferred` (a recipe step's vessel) goes first when it matches, and never
/// matches outside its tolerance.
#[must_use]
pub fn match_container(
    reading_g: f32,
    candidates: &[Container],
    scale: ScaleRole,
    preferred: Option<&str>,
) -> ContainerMatch {
    if !reading_g.is_finite() {
        return ContainerMatch::None;
    }
    let mut ids: Vec<String> = candidates
        .iter()
        .filter(|c| c.is_live() && c.usual_scale.fits(scale) && c.empty_g.is_finite())
        .filter(|c| (c.empty_g - reading_g).abs() <= container_tolerance_g(c.empty_g))
        .map(|c| c.id.clone())
        .collect();
    let mut seen = std::collections::HashSet::new();
    ids.retain(|id| seen.insert(id.clone()));
    if let Some(p) = preferred
        && let Some(i) = ids.iter().position(|id| id == p)
    {
        let id = ids.remove(i);
        ids.insert(0, id);
    }
    match ids.len() {
        0 => ContainerMatch::None,
        1 => ContainerMatch::One(ids.remove(0)),
        _ => ContainerMatch::Many(ids),
    }
}

/// The other live containers within either one's tolerance of `container`:
/// the editor warns "Close to ‹other›: Crema may mix them up". Saving is
/// allowed.
#[must_use]
pub fn close_containers(container: &Container, library: &[Container]) -> Vec<String> {
    library
        .iter()
        .filter(|c| c.is_live() && c.id != container.id && c.empty_g.is_finite())
        .filter(|c| {
            let gap = (c.empty_g - container.empty_g).abs();
            gap <= container_tolerance_g(c.empty_g)
                || gap <= container_tolerance_g(container.empty_g)
        })
        .map(|c| c.id.clone())
        .collect()
}

/// The one rule for what a container must have, used by the editor and by
/// the backup reader alike (so a container the editor saved always survives
/// its own backup): a name, once control characters are collapsed and the
/// ends trimmed, and an empty weight finite and greater than 0. The name as
/// stored, or the sheet's reason.
fn valid_name_and_empty(name: &str, empty_g: f32) -> Result<String, &'static str> {
    let name = crate::grinder::clean_grinder_name(name);
    if name.is_empty() {
        return Err(NAME_NEEDED);
    }
    if !(empty_g.is_finite() && empty_g > 0.0) {
        return Err(EMPTY_WEIGHT_NEEDED);
    }
    Ok(name)
}

/// A capacity as stored: kept only when finite and greater than 0; anything
/// else drops the field, never the container.
fn kept_capacity(capacity_g: Option<f32>) -> Option<f32> {
    capacity_g.filter(|c| c.is_finite() && *c > 0.0)
}

/// A draft's fields as stored, or why not: [`valid_name_and_empty`], the
/// capacity through [`kept_capacity`], a blank contents dropped.
fn checked(
    draft: &ContainerDraft,
) -> Result<(String, Option<f32>, Option<Contents>), &'static str> {
    let name = valid_name_and_empty(&draft.name, draft.empty_g)?;
    let contents = draft
        .usual_contents
        .as_ref()
        .and_then(|c| Contents::from_wire(c.wire()));
    Ok((name, kept_capacity(draft.capacity_g), contents))
}

/// A backup's (or a stored file's) container line, read leniently field by
/// field, or `None` when it can't be a container: an id that isn't
/// `container:…`, or a name and empty weight [`valid_name_and_empty`]
/// refuses. A bad optional field drops that field, not the row: a capacity
/// through [`kept_capacity`]; an unknown shape reads as `other`, an unknown
/// usual scale as the shape's default; blank contents as none; a missing
/// time as 0.
#[must_use]
pub fn coerce_container(value: &serde_json::Value) -> Option<Container> {
    let map = value.as_object()?;
    let id = map.get("id")?.as_str()?;
    if !id.starts_with("container:") || id.len() <= "container:".len() {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)]
    let num = |k: &str| {
        map.get(k)
            .and_then(serde_json::Value::as_f64)
            .map(|v| v as f32)
    };
    let time = |k: &str| map.get(k).and_then(serde_json::Value::as_i64);
    let empty_g = num("emptyG")?;
    let name = valid_name_and_empty(
        map.get("name")
            .and_then(serde_json::Value::as_str)
            .unwrap_or(""),
        empty_g,
    )
    .ok()?;
    let shape: ContainerShape = map
        .get("shape")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    let usual_scale = map
        .get("usualScale")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_else(|| shape.default_usual_scale());
    let created_at = time("createdAt").unwrap_or(0);
    Some(Container {
        id: id.to_owned(),
        name,
        empty_g,
        capacity_g: kept_capacity(num("capacityG")),
        shape,
        usual_scale,
        usual_contents: map
            .get("usualContents")
            .and_then(serde_json::Value::as_str)
            .and_then(Contents::from_wire),
        created_at,
        updated_at: time("updatedAt").unwrap_or(created_at),
        deleted_at: time("deletedAt"),
    })
}

/// [`coerce_container`] over JSON: a stored row in, the [`Container`] out,
/// or `None` when it can't be one (or doesn't parse).
#[must_use]
pub fn coerce_container_json(raw_json: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(raw_json).ok()?;
    serde_json::to_string(&coerce_container(&value)?).ok()
}

/// A new container from `draft`, or the sheet's reason it can't be saved.
///
/// # Errors
/// [`NAME_NEEDED`] or [`EMPTY_WEIGHT_NEEDED`].
pub fn add_container(draft: &ContainerDraft, now_ms: i64) -> Result<Container, &'static str> {
    let (name, capacity_g, usual_contents) = checked(draft)?;
    Ok(Container {
        id: crate::ids::new_container_id(),
        name,
        empty_g: draft.empty_g,
        capacity_g,
        shape: draft.shape,
        usual_scale: draft
            .usual_scale
            .unwrap_or_else(|| draft.shape.default_usual_scale()),
        usual_contents,
        created_at: now_ms,
        updated_at: now_ms,
        deleted_at: None,
    })
}

/// `existing` with `draft`'s fields: its id, creation time and tombstone
/// kept, `updated_at` now.
///
/// # Errors
/// [`NAME_NEEDED`] or [`EMPTY_WEIGHT_NEEDED`].
pub fn edit_container(
    existing: &Container,
    draft: &ContainerDraft,
    now_ms: i64,
) -> Result<Container, &'static str> {
    let (name, capacity_g, usual_contents) = checked(draft)?;
    Ok(Container {
        name,
        empty_g: draft.empty_g,
        capacity_g,
        shape: draft.shape,
        usual_scale: draft
            .usual_scale
            .unwrap_or_else(|| draft.shape.default_usual_scale()),
        usual_contents,
        updated_at: now_ms,
        ..existing.clone()
    })
}

/// `existing`, deleted: a tombstone at `now_ms` (kept, and carried in
/// backups, so a merge can't bring it back). Deleting a tombstone keeps its
/// first time.
#[must_use]
pub fn delete_container(existing: &Container, now_ms: i64) -> Container {
    Container {
        deleted_at: Some(existing.deleted_at.unwrap_or(now_ms)),
        updated_at: now_ms,
        ..existing.clone()
    }
}

/// [`match_container`] over JSON: `{"readingG", "containers", "scale",
/// "preferred"?}` in, a [`ContainerMatch`] out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn match_container_json(input_json: &str) -> Result<String, String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct In {
        reading_g: f32,
        containers: Vec<Container>,
        #[serde(default)]
        scale: ScaleRole,
        #[serde(default)]
        preferred: Option<String>,
    }
    let i: In = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let m = match_container(i.reading_g, &i.containers, i.scale, i.preferred.as_deref());
    serde_json::to_string(&m).map_err(|e| e.to_string())
}

/// [`close_containers`] over JSON: `{"container", "library"}` in, the ids out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`.
pub fn close_containers_json(input_json: &str) -> Result<String, String> {
    #[derive(Deserialize)]
    struct In {
        container: Container,
        library: Vec<Container>,
    }
    let i: In = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&close_containers(&i.container, &i.library)).map_err(|e| e.to_string())
}

/// What an add or an edit gives the shell: the container, or the reason.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "details", rename_all = "camelCase")]
pub enum ContainerEdit {
    Saved(Container),
    Refused(String),
}

fn edit_out(r: Result<Container, &'static str>) -> ContainerEdit {
    match r {
        Ok(c) => ContainerEdit::Saved(c),
        Err(why) => ContainerEdit::Refused(why.to_owned()),
    }
}

/// [`add_container`] over JSON: a [`ContainerDraft`] in, a [`ContainerEdit`] out.
///
/// # Errors
/// The JSON parse error string on a malformed `draft_json`.
pub fn add_container_json(draft_json: &str, now_ms: i64) -> Result<String, String> {
    let draft: ContainerDraft = serde_json::from_str(draft_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&edit_out(add_container(&draft, now_ms))).map_err(|e| e.to_string())
}

/// [`edit_container`] over JSON: a [`Container`] and a [`ContainerDraft`] in,
/// a [`ContainerEdit`] out.
///
/// # Errors
/// The JSON parse error string on malformed input.
pub fn edit_container_json(
    container_json: &str,
    draft_json: &str,
    now_ms: i64,
) -> Result<String, String> {
    let existing: Container = serde_json::from_str(container_json).map_err(|e| e.to_string())?;
    let draft: ContainerDraft = serde_json::from_str(draft_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&edit_out(edit_container(&existing, &draft, now_ms)))
        .map_err(|e| e.to_string())
}

/// [`delete_container`] over JSON: a [`Container`] in, its tombstone out.
///
/// # Errors
/// The JSON parse error string on a malformed `container_json`.
pub fn delete_container_json(container_json: &str, now_ms: i64) -> Result<String, String> {
    let existing: Container = serde_json::from_str(container_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&delete_container(&existing, now_ms)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(id: &str, empty_g: f32, usual_scale: UsualScale) -> Container {
        Container {
            id: id.to_owned(),
            name: id.to_owned(),
            empty_g,
            usual_scale,
            ..Container::default()
        }
    }

    #[test]
    fn tolerance_is_one_gram_or_half_percent() {
        assert!((container_tolerance_g(100.0) - 1.0).abs() < 1e-6);
        assert!((container_tolerance_g(400.0) - 2.0).abs() < 1e-6);
        assert!((container_tolerance_g(42.6) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn match_one_within_tolerance() {
        let lib = [
            c("container:jug", 226.0, UsualScale::Cup),
            c("container:glass", 350.0, UsualScale::Cup),
        ];
        assert_eq!(
            match_container(226.9, &lib, ScaleRole::Cup, None),
            ContainerMatch::One("container:jug".into())
        );
        assert_eq!(
            match_container(351.7, &lib, ScaleRole::Cup, None),
            ContainerMatch::One("container:glass".into())
        );
    }

    #[test]
    fn match_none_outside_tolerance() {
        let lib = [c("container:jug", 226.0, UsualScale::Cup)];
        assert_eq!(
            match_container(227.2, &lib, ScaleRole::Cup, None),
            ContainerMatch::None
        );
        assert_eq!(
            match_container(f32::NAN, &lib, ScaleRole::Cup, None),
            ContainerMatch::None
        );
    }

    #[test]
    fn match_many_puts_preferred_first() {
        let lib = [
            c("container:a", 300.0, UsualScale::Cup),
            c("container:b", 300.5, UsualScale::Cup),
            c("container:c", 301.0, UsualScale::Cup),
        ];
        assert_eq!(
            match_container(300.4, &lib, ScaleRole::Cup, None),
            ContainerMatch::Many(vec![
                "container:a".into(),
                "container:b".into(),
                "container:c".into()
            ])
        );
        assert_eq!(
            match_container(300.4, &lib, ScaleRole::Cup, Some("container:c")),
            ContainerMatch::Many(vec![
                "container:c".into(),
                "container:a".into(),
                "container:b".into()
            ])
        );
        // A preferred container outside tolerance never matches.
        let far = [
            c("container:a", 300.0, UsualScale::Cup),
            c("container:z", 500.0, UsualScale::Cup),
        ];
        assert_eq!(
            match_container(300.0, &far, ScaleRole::Cup, Some("container:z")),
            ContainerMatch::One("container:a".into())
        );
    }

    #[test]
    fn match_skips_deleted() {
        let mut gone = c("container:jug", 226.0, UsualScale::Cup);
        gone.deleted_at = Some(5);
        assert_eq!(
            match_container(226.0, &[gone], ScaleRole::Cup, None),
            ContainerMatch::None
        );
    }

    #[test]
    fn match_respects_usual_scale() {
        let lib = [c("container:cup", 42.6, UsualScale::Dose)];
        assert_eq!(
            match_container(42.6, &lib, ScaleRole::Cup, None),
            ContainerMatch::None
        );
        assert_eq!(
            match_container(42.6, &lib, ScaleRole::Dose, None),
            ContainerMatch::One("container:cup".into())
        );
    }

    #[test]
    fn any_fits_both_scales() {
        let lib = [c("container:bowl", 52.0, UsualScale::Any)];
        for scale in [ScaleRole::Cup, ScaleRole::Dose] {
            assert_eq!(
                match_container(52.3, &lib, scale, None),
                ContainerMatch::One("container:bowl".into())
            );
        }
    }

    #[test]
    fn close_containers_flags_two_cups_0_4_g_apart() {
        let a = c("container:a", 42.6, UsualScale::Dose);
        let lib = [
            a.clone(),
            c("container:b", 43.0, UsualScale::Dose),
            c("container:c", 60.0, UsualScale::Dose),
        ];
        assert_eq!(close_containers(&a, &lib), vec!["container:b".to_owned()]);
        let mut gone = c("container:b", 43.0, UsualScale::Dose);
        gone.deleted_at = Some(1);
        assert!(close_containers(&a, &[a.clone(), gone]).is_empty());
    }

    #[test]
    fn default_usual_scale_from_shape() {
        assert_eq!(
            ContainerShape::DoseCup.default_usual_scale(),
            UsualScale::Dose
        );
        assert_eq!(
            ContainerShape::Portafilter.default_usual_scale(),
            UsualScale::Dose
        );
        for s in [
            ContainerShape::Jug,
            ContainerShape::Mug,
            ContainerShape::Glass,
            ContainerShape::Other,
        ] {
            assert_eq!(s.default_usual_scale(), UsualScale::Cup);
        }
        let draft = ContainerDraft {
            name: "Cup".into(),
            empty_g: 42.6,
            shape: ContainerShape::DoseCup,
            ..Default::default()
        };
        let made = add_container(&draft, 7).unwrap();
        assert_eq!(made.usual_scale, UsualScale::Dose);
        assert!(made.id.starts_with("container:"));
        assert_eq!(
            (made.created_at, made.updated_at, made.deleted_at),
            (7, 7, None)
        );
        let any = ContainerDraft {
            usual_scale: Some(UsualScale::Any),
            ..draft
        };
        assert_eq!(add_container(&any, 7).unwrap().usual_scale, UsualScale::Any);
    }

    #[test]
    fn add_rejects_blank_name_and_zero_empty() {
        let ok = ContainerDraft {
            name: " Small\n jug ".into(),
            empty_g: 226.0,
            ..Default::default()
        };
        assert_eq!(add_container(&ok, 1).unwrap().name, "Small jug");
        assert_eq!(
            add_container(
                &ContainerDraft {
                    name: " \t".into(),
                    ..ok.clone()
                },
                1
            ),
            Err(NAME_NEEDED)
        );
        for bad in [0.0, -3.0, f32::NAN, f32::INFINITY] {
            assert_eq!(
                add_container(
                    &ContainerDraft {
                        empty_g: bad,
                        ..ok.clone()
                    },
                    1
                ),
                Err(EMPTY_WEIGHT_NEEDED)
            );
        }
        let cap = add_container(
            &ContainerDraft {
                capacity_g: Some(-1.0),
                ..ok.clone()
            },
            1,
        )
        .unwrap();
        assert_eq!(cap.capacity_g, None);
    }

    #[test]
    fn edit_keeps_identity_and_delete_is_soft() {
        let made = add_container(
            &ContainerDraft {
                name: "Mug".into(),
                empty_g: 310.0,
                ..Default::default()
            },
            1,
        )
        .unwrap();
        let edited = edit_container(
            &made,
            &ContainerDraft {
                name: "Big mug".into(),
                empty_g: 312.0,
                shape: ContainerShape::Mug,
                ..Default::default()
            },
            5,
        )
        .unwrap();
        assert_eq!(
            (edited.id.as_str(), edited.created_at, edited.updated_at),
            (made.id.as_str(), 1, 5)
        );
        assert_eq!(edited.name, "Big mug");
        let gone = delete_container(&edited, 9);
        assert_eq!((gone.deleted_at, gone.updated_at), (Some(9), 9));
        assert!(!gone.is_live());
        assert_eq!(delete_container(&gone, 12).deleted_at, Some(9));
    }

    #[test]
    fn contents_round_trip() {
        for (c, wire) in [
            (Contents::Dose, "\"dose\""),
            (Contents::Milk, "\"milk\""),
            (Contents::Beverage, "\"beverage\""),
            (Contents::Water, "\"water\""),
            (Contents::Ice, "\"ice\""),
            (Contents::Other("cocoa".into()), "\"cocoa\""),
        ] {
            assert_eq!(serde_json::to_string(&c).unwrap(), wire);
            assert_eq!(serde_json::from_str::<Contents>(wire).unwrap(), c);
        }
        assert_eq!(
            serde_json::from_str::<Contents>("\" Milk \"").unwrap(),
            Contents::Milk
        );
        assert_eq!(
            serde_json::from_str::<Contents>("\"  ice cream \"").unwrap(),
            Contents::Other("ice cream".into())
        );
        assert!(serde_json::from_str::<Contents>("\"  \"").is_err());
    }

    #[test]
    fn target_on_defaults_to_cup_scale() {
        let t: Target = serde_json::from_str(r#"{"mode":"total","g":250}"#).unwrap();
        assert_eq!(
            t,
            Target {
                mode: TargetMode::Total,
                g: 250.0,
                on: DeviceRole::CupScale
            }
        );
        assert!(t.is_valid());
        assert!(!Target { g: 0.0, ..t }.is_valid());
        let dose: Target =
            serde_json::from_str(r#"{"mode":"add","g":3,"on":"doseScale"}"#).unwrap();
        assert_eq!(dose.on, DeviceRole::DoseScale);
    }

    #[test]
    fn a_container_reads_leniently_and_round_trips() {
        let c: Container = serde_json::from_str(
            r#"{"id":"container:x","name":"Jug","emptyG":226,"usualContents":"milk"}"#,
        )
        .unwrap();
        assert_eq!(
            (c.shape, c.usual_scale, c.usual_contents.clone()),
            (ContainerShape::Other, UsualScale::Cup, Some(Contents::Milk))
        );
        let back: Container = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back, c);
    }

    #[test]
    fn every_container_the_editor_saves_reads_back_from_its_backup_line() {
        let drafts = [
            ContainerDraft {
                name: "Cup".into(),
                empty_g: 0.1,
                shape: ContainerShape::DoseCup,
                ..Default::default()
            },
            ContainerDraft {
                name: " Tall\tglass ".into(),
                empty_g: 350.0,
                capacity_g: Some(400.0),
                shape: ContainerShape::Glass,
                usual_scale: Some(UsualScale::Any),
                usual_contents: Some(Contents::Other("ice cream".into())),
            },
            ContainerDraft {
                name: "Jug".into(),
                empty_g: 226.0,
                usual_contents: Some(Contents::Milk),
                ..Default::default()
            },
        ];
        for d in &drafts {
            let saved = add_container(d, 5).unwrap();
            let line = serde_json::to_value(&saved).unwrap();
            assert_eq!(coerce_container(&line), Some(saved.clone()));
            let gone = delete_container(&saved, 9);
            assert_eq!(
                coerce_container(&serde_json::to_value(&gone).unwrap()),
                Some(gone)
            );
        }
    }

    #[test]
    fn a_bad_optional_field_drops_the_field_not_the_row() {
        let row = serde_json::json!({
            "id": "container:x", "name": "Jug", "emptyG": 226,
            "capacityG": -4, "shape": "teapot", "usualContents": "  ", "updatedAt": "soon"
        });
        let c = coerce_container(&row).unwrap();
        assert_eq!(
            (
                c.capacity_g,
                c.shape,
                c.usual_scale,
                c.usual_contents,
                c.created_at,
                c.updated_at
            ),
            (None, ContainerShape::Other, UsualScale::Cup, None, 0, 0)
        );
        let dose_cup = serde_json::json!({"id": "container:y", "name": "Cup", "emptyG": 42.6, "shape": "doseCup"});
        assert_eq!(
            coerce_container(&dose_cup).unwrap().usual_scale,
            UsualScale::Dose
        );
    }

    #[test]
    fn a_row_that_cant_be_a_container_is_refused() {
        for row in [
            serde_json::json!({"id": "grinder:x", "name": "Jug", "emptyG": 226}),
            serde_json::json!({"id": "container:", "name": "Jug", "emptyG": 226}),
            serde_json::json!({"id": "container:x", "name": " ", "emptyG": 226}),
            serde_json::json!({"id": "container:x", "name": "Jug", "emptyG": 0}),
            serde_json::json!({"id": "container:x", "name": "Jug"}),
            serde_json::json!(["container:x"]),
        ] {
            assert_eq!(coerce_container(&row), None, "{row}");
        }
    }
}
