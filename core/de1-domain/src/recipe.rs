//! Unified recipes (`recipes-unified.md` §2): the stored recipe document.
//!
//! A recipe is a list of steps. Machine steps are Shot, Steam and Water; hand
//! steps are Bloom, Pour, Add, Wait, Steep, Stir, Press, Drawdown and
//! Instruction. There is no drink type: a V60, a flat white and a tea are all
//! recipes.
//!
//! **Only the core decodes a recipe** (§2.1). The shells hold it as an opaque
//! JSON value, store it, back it up and send it as it is, and change it only
//! through core calls. So nothing here is typeshare'd: the shells see views.
//!
//! # The wire form
//!
//! camelCase JSON, written by hand ([`Serialize`] impls below; decoded by the
//! `from_value` functions), because three rules don't fit a derive:
//!
//! - **Passthrough at every level** (§2.9). Every object keeps the keys this
//!   build doesn't know in its `extra`, and writes them back, so a recipe
//!   from a newer Crema survives a save here **value-equal**. A step is one
//!   flat object (the envelope and its kind's fields side by side), so a step
//!   has one `extra`; the objects inside it (the profile, a yield, a target,
//!   a water amount) have their own.
//! - **Decode one step at a time.** A step that fails the typed decode at any
//!   depth (an unknown kind, `Target` mode, `ManualKind`, `Contents`,
//!   `Texture`, `WaterAmount`, `ProfileChoice` or `StepAdvance`, a number that
//!   isn't finite in `f32`, or a `requires` tag this build doesn't know) is
//!   held whole as [`StepKind::Unknown`] and written back unchanged.
//! - **A recipe that won't decode at all** (a broken envelope, a `v` above
//!   [`RECIPE_DOC_V`], or an unknown recipe-level `requires` tag) is kept as
//!   [`RecipeEntry::Opaque`]: never run, written back unchanged, deletable.
//!   Known but unsupported imported capability fields also keep the whole
//!   recipe opaque, even if the `requires` tag was removed or malformed.
//!
//! Original v1 known fields are always written, `null` when unset. Additive
//! imported fields are written only when present, preserving the canonical
//! v1 bytes for existing recipes.
//! Numbers are written straight from their `f32` (never through a
//! `serde_json::Value`, which would widen 15.3 to 15.300000190734863).
//!
//! **What a save canonicalises** (#930). "Value-equal" holds for what this
//! build reads as it is. Two kinds of known field are rewritten on the
//! first save, the same way by every build, and then stay put:
//!
//! - **A known number is narrowed to `f32`.** A value with more than about
//!   7 significant digits (18.123456789) reads back as its nearest `f32`
//!   (18.123457). Recipe numbers are grams, seconds and degrees typed with a
//!   few decimals, which `f32` holds exactly as written. Unknown fields and
//!   Unknown steps keep their numbers as they came.
//! - **`contents` is written canonical** ([`Contents::from_wire`]): a known
//!   name in lower case (`"Milk"` → `"milk"`), and an Other name trimmed,
//!   with each run of control characters and the spaces around it as one
//!   space (`" Oat\nmilk "` → `"Oat milk"`).
//!
//! The shared [`Contents`], [`Target`] and [`DeviceRole`] come from
//! [`crate::container`]; the yield is dual-scale's [`YieldTarget`].

use serde::de::DeserializeOwned;
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use typeshare::typeshare;

use crate::brew::StepAdvance;
use crate::container::{Contents, DeviceRole, Target, TargetMode};
use crate::yield_target::YieldTarget;

/// The document shape version this build reads and writes. It changes only
/// for a breaking change to the shape; additive features use `requires`
/// tags (§2.9).
pub const RECIPE_DOC_V: u32 = 1;

/// Recipe-level `requires` tags this build understands. Empty in v1: any tag
/// makes the recipe [`RecipeEntry::Opaque`] ("Needs a newer Crema").
pub const KNOWN_RECIPE_TAGS: &[&str] = &[];

/// Step-level `requires` tags this build understands. Empty in v1: any tag
/// makes the step [`StepKind::Unknown`], so it is never run wrongly.
pub const KNOWN_STEP_TAGS: &[&str] = &[];

/// Why a value didn't decode into a typed recipe or step. The value itself is
/// kept (opaque or Unknown); this only says why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeError(pub String);

impl DecodeError {
    fn new(msg: impl Into<String>) -> Self {
        Self(msg.into())
    }
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

type Decoded<T> = Result<T, DecodeError>;

// ── Reading a JSON object field by field ────────────────────────────

/// A JSON object being decoded: each read removes its key, and what is left
/// at the end is the object's `extra`.
pub(crate) struct Obj {
    map: Map<String, Value>,
}

impl Obj {
    pub(crate) fn new(v: Value, what: &str) -> Decoded<Self> {
        match v {
            Value::Object(map) => Ok(Self { map }),
            _ => Err(DecodeError::new(format!("{what}: not an object"))),
        }
    }

    /// The value at `key`, removed; `None` when absent or `null`.
    pub(crate) fn take(&mut self, key: &str) -> Option<Value> {
        self.map.remove(key).filter(|v| !v.is_null())
    }

    pub(crate) fn opt_str(&mut self, key: &str) -> Decoded<Option<String>> {
        match self.take(key) {
            None => Ok(None),
            Some(Value::String(s)) => Ok(Some(s)),
            Some(_) => Err(DecodeError::new(format!("{key}: not a string"))),
        }
    }

    pub(crate) fn req_str(&mut self, key: &str) -> Decoded<String> {
        self.opt_str(key)?
            .ok_or_else(|| DecodeError::new(format!("{key}: missing")))
    }

    /// A number that is finite as an `f32`.
    pub(crate) fn opt_f32(&mut self, key: &str) -> Decoded<Option<f32>> {
        self.take(key).map(|v| finite_f32(&v, key)).transpose()
    }

    pub(crate) fn req_f32(&mut self, key: &str) -> Decoded<f32> {
        self.opt_f32(key)?
            .ok_or_else(|| DecodeError::new(format!("{key}: missing")))
    }

    pub(crate) fn opt_i64(&mut self, key: &str) -> Decoded<Option<i64>> {
        match self.take(key) {
            None => Ok(None),
            Some(v) => v
                .as_i64()
                .map(Some)
                .ok_or_else(|| DecodeError::new(format!("{key}: not an integer"))),
        }
    }

    pub(crate) fn opt_u32(&mut self, key: &str) -> Decoded<Option<u32>> {
        match self.take(key) {
            None => Ok(None),
            Some(v) => v
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .map(Some)
                .ok_or_else(|| DecodeError::new(format!("{key}: not a u32"))),
        }
    }

    pub(crate) fn str_list(&mut self, key: &str) -> Decoded<Vec<String>> {
        match self.take(key) {
            None => Ok(Vec::new()),
            Some(Value::Array(items)) => items
                .into_iter()
                .map(|v| match v {
                    Value::String(s) => Ok(s),
                    _ => Err(DecodeError::new(format!("{key}: not a string list"))),
                })
                .collect(),
            Some(_) => Err(DecodeError::new(format!("{key}: not a list"))),
        }
    }

    /// A field read with its type's own serde (closed enums, `Contents`).
    pub(crate) fn opt_parse<T: DeserializeOwned>(&mut self, key: &str) -> Decoded<Option<T>> {
        self.take(key)
            .map(|v| serde_json::from_value(v).map_err(|e| DecodeError::new(format!("{key}: {e}"))))
            .transpose()
    }

    /// What is left: the keys this build doesn't know.
    pub(crate) fn rest(self) -> Map<String, Value> {
        self.map
    }
}

/// `v` as an `f32` that is finite: a number too large for `f32` would turn
/// into infinity and be written back as `null`, losing it.
pub(crate) fn finite_f32(v: &Value, key: &str) -> Decoded<f32> {
    #[allow(clippy::cast_possible_truncation)] // checked finite below; f32 is the stored width
    let x = v.as_f64().map(|f| f as f32);
    x.filter(|x| x.is_finite())
        .ok_or_else(|| DecodeError::new(format!("{key}: not a finite number")))
}

/// Write `extra`'s entries, skipping any key the object writes itself (so a
/// hand-built `extra` can't produce a duplicate key).
pub(crate) fn write_extra<M: SerializeMap>(
    map: &mut M,
    extra: &Map<String, Value>,
    known: &[&str],
) -> Result<(), M::Error> {
    for (k, v) in extra {
        if !known.contains(&k.as_str()) {
            map.serialize_entry(k, v)?;
        }
    }
    Ok(())
}

// ── Small nested objects ────────────────────────────────────────────

/// A shot yield (`g | 1:x`): dual-scale's [`YieldTarget`]
/// with this object's unknown keys. Written `{"mode":"grams","value":250.0}`.
#[derive(Debug, Clone, PartialEq)]
pub struct RecipeYield {
    pub target: YieldTarget,
    pub extra: Map<String, Value>,
}

impl RecipeYield {
    const KEYS: &[&str] = &["mode", "value"];

    #[must_use]
    pub fn new(target: YieldTarget) -> Self {
        Self {
            target,
            extra: Map::new(),
        }
    }

    pub(crate) fn from_value(v: Value) -> Decoded<Self> {
        let mut o = Obj::new(v, "yield")?;
        let mode = o.req_str("mode")?;
        let value = o.req_f32("value")?;
        let target = match mode.as_str() {
            "grams" => YieldTarget::Grams(value),
            "ratio" => YieldTarget::Ratio(value),
            other => return Err(DecodeError::new(format!("yield mode {other:?}"))),
        };
        Ok(Self {
            target,
            extra: o.rest(),
        })
    }
}

impl Serialize for RecipeYield {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let (mode, value) = match self.target {
            YieldTarget::Grams(g) => ("grams", g),
            YieldTarget::Ratio(x) => ("ratio", x),
        };
        let mut m = s.serialize_map(None)?;
        m.serialize_entry("mode", mode)?;
        m.serialize_entry("value", &value)?;
        write_extra(&mut m, &self.extra, Self::KEYS)?;
        m.end()
    }
}

/// A hand step's weight target: the shared [`Target`] with this object's
/// unknown keys. Written `{"mode":"total","g":50.0,"on":"cupScale"}`.
#[derive(Debug, Clone, PartialEq)]
pub struct StepTarget {
    pub target: Target,
    pub extra: Map<String, Value>,
}

impl StepTarget {
    const KEYS: &[&str] = &["mode", "g", "on"];

    #[must_use]
    pub fn new(target: Target) -> Self {
        Self {
            target,
            extra: Map::new(),
        }
    }

    pub(crate) fn from_value(v: Value) -> Decoded<Self> {
        let mut o = Obj::new(v, "target")?;
        let mode: TargetMode = o
            .opt_parse("mode")?
            .ok_or_else(|| DecodeError::new("target.mode: missing"))?;
        let g = o.req_f32("g")?;
        let on: DeviceRole = o.opt_parse("on")?.unwrap_or_default();
        Ok(Self {
            target: Target { mode, g, on },
            extra: o.rest(),
        })
    }
}

impl Serialize for StepTarget {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(None)?;
        m.serialize_entry("mode", &self.target.mode)?;
        m.serialize_entry("g", &self.target.g)?;
        m.serialize_entry("on", &self.target.on)?;
        write_extra(&mut m, &self.extra, Self::KEYS)?;
        m.end()
    }
}

/// Which profile a Shot step runs.
#[derive(Debug, Clone, PartialEq)]
pub enum ProfileChoice {
    /// This profile. `name` is a snapshot for display when it's missing.
    Profile {
        id: String,
        name: String,
        extra: Map<String, Value>,
    },
    /// The active bag's linked profile, else the fallback.
    BeanProfile {
        fallback_id: String,
        fallback_name: String,
        extra: Map<String, Value>,
    },
}

impl ProfileChoice {
    fn from_value(v: Value) -> Decoded<Self> {
        let mut o = Obj::new(v, "profile")?;
        match o.req_str("type")?.as_str() {
            "profile" => Ok(Self::Profile {
                id: o.req_str("id")?,
                name: o.req_str("name")?,
                extra: o.rest(),
            }),
            "beanProfile" => Ok(Self::BeanProfile {
                fallback_id: o.req_str("fallbackId")?,
                fallback_name: o.req_str("fallbackName")?,
                extra: o.rest(),
            }),
            other => Err(DecodeError::new(format!("profile type {other:?}"))),
        }
    }
}

impl Serialize for ProfileChoice {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(None)?;
        match self {
            Self::Profile { id, name, extra } => {
                m.serialize_entry("type", "profile")?;
                m.serialize_entry("id", id)?;
                m.serialize_entry("name", name)?;
                write_extra(&mut m, extra, &["type", "id", "name"])?;
            }
            Self::BeanProfile {
                fallback_id,
                fallback_name,
                extra,
            } => {
                m.serialize_entry("type", "beanProfile")?;
                m.serialize_entry("fallbackId", fallback_id)?;
                m.serialize_entry("fallbackName", fallback_name)?;
                write_extra(&mut m, extra, &["type", "fallbackId", "fallbackName"])?;
            }
        }
        m.end()
    }
}

/// How much a Water step pours: grams (10–250, the u8 wire cap) or a multiple
/// of the shot (A23).
#[derive(Debug, Clone, PartialEq)]
pub struct WaterAmount {
    pub amount: WaterAmountKind,
    pub extra: Map<String, Value>,
}

/// The amount of a Water step; imported volume is not a weight target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WaterAmountKind {
    Grams(f32),
    TimesShot(f32),
    VolumeMl(f32),
}

impl WaterAmount {
    const KEYS: &[&str] = &["mode", "value"];

    fn from_value(v: Value) -> Decoded<Self> {
        let mut o = Obj::new(v, "amount")?;
        let mode = o.req_str("mode")?;
        let value = o.req_f32("value")?;
        let amount = match mode.as_str() {
            "grams" => WaterAmountKind::Grams(value),
            "timesShot" => WaterAmountKind::TimesShot(value),
            "volumeMl" => WaterAmountKind::VolumeMl(value),
            other => return Err(DecodeError::new(format!("water amount mode {other:?}"))),
        };
        Ok(Self {
            amount,
            extra: o.rest(),
        })
    }
}

impl Serialize for WaterAmount {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let (mode, value) = match self.amount {
            WaterAmountKind::Grams(g) => ("grams", g),
            WaterAmountKind::TimesShot(x) => ("timesShot", x),
            WaterAmountKind::VolumeMl(ml) => ("volumeMl", ml),
        };
        let mut m = s.serialize_map(None)?;
        m.serialize_entry("mode", mode)?;
        m.serialize_entry("value", &value)?;
        write_extra(&mut m, &self.extra, Self::KEYS)?;
        m.end()
    }
}

/// The milk a Steam step steams (milk/02 decision 13). A plain string on the
/// wire; any other name is [`MilkKind::Other`], so it never fails a decode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MilkKind {
    Dairy,
    DairyLowFat,
    Oat,
    Soy,
    Almond,
    Coconut,
    Other(String),
}

impl MilkKind {
    pub(crate) fn wire(&self) -> &str {
        match self {
            Self::Dairy => "dairy",
            Self::DairyLowFat => "dairyLowFat",
            Self::Oat => "oat",
            Self::Soy => "soy",
            Self::Almond => "almond",
            Self::Coconut => "coconut",
            Self::Other(s) => s,
        }
    }

    /// The milks a Steam step offers; the first is the default.
    pub(crate) const OFFERED: [Self; 6] = [
        Self::Dairy,
        Self::DairyLowFat,
        Self::Oat,
        Self::Soy,
        Self::Almond,
        Self::Coconut,
    ];

    /// Its name as both shells show it: an unknown one as it is stored.
    pub(crate) fn name(&self) -> &str {
        match self {
            Self::Dairy => "Dairy",
            Self::DairyLowFat => "Low-fat",
            Self::Oat => "Oat",
            Self::Soy => "Soy",
            Self::Almond => "Almond",
            Self::Coconut => "Coconut",
            Self::Other(s) => s,
        }
    }

    /// The finish this milk is steamed to when the step names none, °C
    /// (`milk/02-design.md` decision 6): plant milks 55, the rest 60.
    #[must_use]
    pub fn default_finish_c(&self) -> f32 {
        match self {
            Self::Oat | Self::Soy | Self::Almond | Self::Coconut => 55.0,
            Self::Dairy | Self::DairyLowFat | Self::Other(_) => crate::steam_calc::DEFAULT_FINISH_C,
        }
    }

    pub(crate) fn from_wire(s: String) -> Self {
        match s.as_str() {
            "dairy" => Self::Dairy,
            "dairyLowFat" => Self::DairyLowFat,
            "oat" => Self::Oat,
            "soy" => Self::Soy,
            "almond" => Self::Almond,
            "coconut" => Self::Coconut,
            _ => Self::Other(s),
        }
    }
}

impl Serialize for MilkKind {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.wire())
    }
}

impl<'de> Deserialize<'de> for MilkKind {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d).map(Self::from_wire)
    }
}

/// The milk texture a Steam step aims for (milk/02 decision 8).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Texture {
    Silky,
    Smooth,
    Foamy,
}

// ── Steps ───────────────────────────────────────────────────────────

/// The group a step kind belongs to (§2.4): what the editor's Add a step
/// lists it under, and how an Unknown step of that group runs (§2.6).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StepGroup {
    /// Runs on the DE1.
    Machine,
    /// Runs on another device. Empty in v1 (§9).
    Device,
    /// Followed by a person.
    Hand,
}

impl StepGroup {
    fn wire(self) -> &'static str {
        match self {
            Self::Machine => "machine",
            Self::Device => "device",
            Self::Hand => "hand",
        }
    }
}

/// What a hand step is, for its default label, glyph and target mode.
/// `other` from today's `BrewStepKind` reads as `instruction` (§2.12).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ManualKind {
    Bloom,
    #[default]
    Pour,
    Add,
    Wait,
    Steep,
    Stir,
    Press,
    Drawdown,
    Instruction,
}

/// Every step kind this build runs, as the `kind` string a step is written
/// with. The key of [`step_kind_info`].
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StepKindName {
    Shot,
    Steam,
    Water,
    Bloom,
    Pour,
    Add,
    Wait,
    Steep,
    Stir,
    Press,
    Drawdown,
    Instruction,
}

impl StepKindName {
    /// Every kind, in the editor's order.
    pub const ALL: [Self; 12] = [
        Self::Shot,
        Self::Steam,
        Self::Water,
        Self::Bloom,
        Self::Pour,
        Self::Add,
        Self::Wait,
        Self::Steep,
        Self::Stir,
        Self::Press,
        Self::Drawdown,
        Self::Instruction,
    ];

    /// The `kind` string on the wire.
    #[must_use]
    pub fn wire(self) -> &'static str {
        match self {
            Self::Shot => "shot",
            Self::Steam => "steam",
            Self::Water => "water",
            Self::Bloom => "bloom",
            Self::Pour => "pour",
            Self::Add => "add",
            Self::Wait => "wait",
            Self::Steep => "steep",
            Self::Stir => "stir",
            Self::Press => "press",
            Self::Drawdown => "drawdown",
            Self::Instruction => "instruction",
        }
    }

    /// The kind a `kind` string names, if this build knows it.
    #[must_use]
    pub fn from_wire(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.wire() == s)
    }

    /// The hand kind this is, or `None` for a machine kind.
    #[must_use]
    pub fn manual(self) -> Option<ManualKind> {
        Some(match self {
            Self::Shot | Self::Steam | Self::Water => return None,
            Self::Bloom => ManualKind::Bloom,
            Self::Pour => ManualKind::Pour,
            Self::Add => ManualKind::Add,
            Self::Wait => ManualKind::Wait,
            Self::Steep => ManualKind::Steep,
            Self::Stir => ManualKind::Stir,
            Self::Press => ManualKind::Press,
            Self::Drawdown => ManualKind::Drawdown,
            Self::Instruction => ManualKind::Instruction,
        })
    }

    #[must_use]
    pub fn from_manual(kind: ManualKind) -> Self {
        match kind {
            ManualKind::Bloom => Self::Bloom,
            ManualKind::Pour => Self::Pour,
            ManualKind::Add => Self::Add,
            ManualKind::Wait => Self::Wait,
            ManualKind::Steep => Self::Steep,
            ManualKind::Stir => Self::Stir,
            ManualKind::Press => Self::Press,
            ManualKind::Drawdown => Self::Drawdown,
            ManualKind::Instruction => Self::Instruction,
        }
    }
}

/// One row of the step-kind table (§2.4, Ext E1): what any reader needs to
/// list, draw and default a kind. The Rust enum stays closed, so adding a
/// kind makes the compiler find every `match`.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepKindInfo {
    pub kind: StepKindName,
    pub group: StepGroup,
    /// The devices it needs; the editor's "The machine" group is the kinds
    /// that need the De1.
    pub needs: Vec<DeviceRole>,
    /// The label when the step has none. The Shot step's label follows the
    /// profile's drink type in the views ("Shot" or "DE1 brew", §1.1).
    pub default_label: String,
    /// The glyph id (designs/recipes `K.STEP`).
    pub glyph: String,
    /// Whether adding it adds the hand brew when the recipe has none (§2.8).
    pub suggests_hand_brew: bool,
    /// The target mode a new target of this kind starts in.
    pub default_target_mode: Option<TargetMode>,
}

/// The step-kind table's row for `kind`.
#[must_use]
pub fn step_kind_info(kind: StepKindName) -> StepKindInfo {
    use StepKindName as K;
    let (group, needs, label, glyph, suggests, mode) = match kind {
        K::Shot => (
            StepGroup::Machine,
            vec![DeviceRole::De1],
            "Shot",
            "shot",
            false,
            None,
        ),
        K::Steam => (
            StepGroup::Machine,
            vec![DeviceRole::De1],
            "Steam",
            "milk",
            false,
            None,
        ),
        K::Water => (
            StepGroup::Machine,
            vec![DeviceRole::De1],
            "Hot water",
            "water",
            false,
            None,
        ),
        K::Bloom => (
            StepGroup::Hand,
            vec![DeviceRole::CupScale],
            "Bloom",
            "bloom",
            true,
            Some(TargetMode::Total),
        ),
        K::Pour => (
            StepGroup::Hand,
            vec![DeviceRole::CupScale],
            "Pour",
            "pour",
            true,
            Some(TargetMode::Total),
        ),
        K::Add => (
            StepGroup::Hand,
            vec![DeviceRole::CupScale],
            "Add",
            "add",
            false,
            Some(TargetMode::Add),
        ),
        K::Wait => (StepGroup::Hand, vec![], "Wait", "wait", false, None),
        K::Steep => (StepGroup::Hand, vec![], "Steep", "steep", false, None),
        K::Stir => (StepGroup::Hand, vec![], "Stir", "stir", false, None),
        K::Press => (StepGroup::Hand, vec![], "Press", "press", true, None),
        K::Drawdown => (StepGroup::Hand, vec![], "Drawdown", "drawdown", true, None),
        K::Instruction => (
            StepGroup::Hand,
            vec![],
            "Instruction",
            "hand",
            false,
            Some(TargetMode::Add),
        ),
    };
    StepKindInfo {
        kind,
        group,
        needs,
        default_label: label.to_owned(),
        glyph: glyph.to_owned(),
        suggests_hand_brew: suggests,
        default_target_mode: mode,
    }
}

/// Every row of the step-kind table, in the editor's order.
#[must_use]
pub fn step_kind_table() -> Vec<StepKindInfo> {
    StepKindName::ALL.into_iter().map(step_kind_info).collect()
}

/// A Shot step: one shot of a profile. Unset numbers follow the profile.
#[derive(Debug, Clone, PartialEq)]
pub struct ShotStep {
    pub profile: ProfileChoice,
    pub dose_g: Option<f32>,
    pub yield_target: Option<RecipeYield>,
    /// Offset from the profile's temperature anchor.
    pub temp_offset_c: Option<f32>,
    pub preinf_s: Option<f32>,
    /// Independent imported volume override, not shot yield.
    pub target_volume_ml: Option<f32>,
}

impl ShotStep {
    /// This step's values as the changes it makes to `profile`, the profile
    /// it runs (§3.6): the one conversion from a Shot step to the core's
    /// [`CupChanges`](crate::CupChanges). Unset values follow the profile;
    /// the temperature offset is taken from the profile's anchor
    /// ([`brew_temp_anchor`](crate::brew_temp_anchor)). The imported volume
    /// override has no Quick Controls value, so it is not one of them.
    #[must_use]
    pub fn cup_changes(&self, profile: &crate::CremaProfile) -> crate::CupChanges {
        let (yield_g, ratio) = match self.yield_target.as_ref().map(|y| y.target) {
            Some(crate::YieldTarget::Grams(g)) => (Some(g), None),
            Some(crate::YieldTarget::Ratio(r)) => (None, Some(r)),
            None => (None, None),
        };
        crate::CupChanges {
            dose: self.dose_g,
            yield_g,
            ratio,
            brew_temp: self
                .temp_offset_c
                .map(|offset| crate::brew_temp_anchor(profile) + offset),
            preinf: self.preinf_s,
        }
    }
}

impl ShotStep {
    const KEYS: &[&str] = &[
        "profile",
        "doseG",
        "yieldTarget",
        "tempOffsetC",
        "preinfS",
        "targetVolumeMl",
    ];

    fn read(o: &mut Obj) -> Decoded<Self> {
        Ok(Self {
            profile: ProfileChoice::from_value(
                o.take("profile")
                    .ok_or_else(|| DecodeError::new("profile: missing"))?,
            )?,
            dose_g: o.opt_f32("doseG")?,
            yield_target: o
                .take("yieldTarget")
                .map(RecipeYield::from_value)
                .transpose()?,
            temp_offset_c: o.opt_f32("tempOffsetC")?,
            preinf_s: o.opt_f32("preinfS")?,
            target_volume_ml: o.opt_f32("targetVolumeMl")?,
        })
    }

    fn write<M: SerializeMap>(&self, m: &mut M) -> Result<(), M::Error> {
        m.serialize_entry("profile", &self.profile)?;
        m.serialize_entry("doseG", &self.dose_g)?;
        m.serialize_entry("yieldTarget", &self.yield_target)?;
        m.serialize_entry("tempOffsetC", &self.temp_offset_c)?;
        m.serialize_entry("preinfS", &self.preinf_s)?;
        if let Some(ml) = self.target_volume_ml {
            m.serialize_entry("targetVolumeMl", &ml)?;
        }
        Ok(())
    }
}

/// Informational snapshot of a foreign container, not a local vessel assignment.
#[derive(Debug, Clone, PartialEq)]
pub struct VesselSnapshot {
    pub name: String,
    pub empty_g: Option<f32>,
    pub extra: Map<String, Value>,
}

impl VesselSnapshot {
    const KEYS: &[&str] = &["name", "emptyG"];
    fn from_value(v: Value) -> Decoded<Self> {
        let mut o = Obj::new(v, "vesselSnapshot")?;
        Ok(Self {
            name: o.req_str("name")?,
            empty_g: o.opt_f32("emptyG")?,
            extra: o.rest(),
        })
    }
}

impl Serialize for VesselSnapshot {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(None)?;
        m.serialize_entry("name", &self.name)?;
        if let Some(g) = self.empty_g {
            m.serialize_entry("emptyG", &g)?;
        }
        write_extra(&mut m, &self.extra, Self::KEYS)?;
        m.end()
    }
}

/// A Steam step (release 2): by milk weight or for a time (Q7).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SteamStep {
    /// "By milk": the time comes from steam-from-milk-weight.
    pub milk_g: Option<f32>,
    /// "For a time", or with no calibration; `None` = the machine's.
    pub steam_s: Option<f32>,
    /// The heater; `None` = the machine's.
    pub steam_temp_c: Option<f32>,
    /// `None` = dairy.
    pub milk: Option<MilkKind>,
    /// `None` = the milk kind's default.
    pub finish_c: Option<f32>,
    pub texture: Option<Texture>,
    pub vessel_id: Option<String>,
    pub flow_ml_per_sec: Option<f32>,
    /// Explicit foreign intent, distinct from no temperature supplied.
    pub heater_off: Option<bool>,
    pub disabled: Option<bool>,
    pub vessel_snapshot: Option<VesselSnapshot>,
}

impl SteamStep {
    /// The finish the milk is steamed to, °C: the step's, else its milk's.
    #[must_use]
    pub fn finish_or_default_c(&self) -> f32 {
        self.finish_c.unwrap_or(self.milk_finish_c())
    }

    /// Its milk's own finish, °C.
    pub(crate) fn milk_finish_c(&self) -> f32 {
        self.milk
            .as_ref()
            .unwrap_or(&MilkKind::Dairy)
            .default_finish_c()
    }

    const KEYS: &[&str] = &[
        "milkG",
        "steamS",
        "steamTempC",
        "milk",
        "finishC",
        "texture",
        "vesselId",
        "flowMlPerSec",
        "heaterOff",
        "disabled",
        "vesselSnapshot",
    ];

    fn read(o: &mut Obj) -> Decoded<Self> {
        Ok(Self {
            milk_g: o.opt_f32("milkG")?,
            steam_s: o.opt_f32("steamS")?,
            steam_temp_c: o.opt_f32("steamTempC")?,
            milk: o.opt_str("milk")?.map(MilkKind::from_wire),
            finish_c: o.opt_f32("finishC")?,
            texture: o.opt_parse("texture")?,
            vessel_id: o.opt_str("vesselId")?,
            flow_ml_per_sec: o.opt_f32("flowMlPerSec")?,
            heater_off: o.opt_parse("heaterOff")?,
            disabled: o.opt_parse("disabled")?,
            vessel_snapshot: o
                .take("vesselSnapshot")
                .map(VesselSnapshot::from_value)
                .transpose()?,
        })
    }

    fn write<M: SerializeMap>(&self, m: &mut M) -> Result<(), M::Error> {
        m.serialize_entry("milkG", &self.milk_g)?;
        m.serialize_entry("steamS", &self.steam_s)?;
        m.serialize_entry("steamTempC", &self.steam_temp_c)?;
        m.serialize_entry("milk", &self.milk)?;
        m.serialize_entry("finishC", &self.finish_c)?;
        m.serialize_entry("texture", &self.texture)?;
        m.serialize_entry("vesselId", &self.vessel_id)?;
        if let Some(flow) = self.flow_ml_per_sec {
            m.serialize_entry("flowMlPerSec", &flow)?;
        }
        if let Some(off) = self.heater_off {
            m.serialize_entry("heaterOff", &off)?;
        }
        if let Some(disabled) = self.disabled {
            m.serialize_entry("disabled", &disabled)?;
        }
        if let Some(vessel) = &self.vessel_snapshot {
            m.serialize_entry("vesselSnapshot", vessel)?;
        }
        Ok(())
    }
}

/// A Water step: hot water from the DE1.
#[derive(Debug, Clone, PartialEq)]
pub struct WaterStep {
    pub amount: WaterAmount,
    /// `None` = the machine's.
    pub temp_c: Option<f32>,
    pub vessel_id: Option<String>,
    pub flow_ml_per_sec: Option<f32>,
    pub vessel_snapshot: Option<VesselSnapshot>,
}

impl WaterStep {
    const KEYS: &[&str] = &[
        "amount",
        "tempC",
        "vesselId",
        "flowMlPerSec",
        "vesselSnapshot",
    ];

    fn read(o: &mut Obj) -> Decoded<Self> {
        Ok(Self {
            amount: WaterAmount::from_value(
                o.take("amount")
                    .ok_or_else(|| DecodeError::new("amount: missing"))?,
            )?,
            temp_c: o.opt_f32("tempC")?,
            vessel_id: o.opt_str("vesselId")?,
            flow_ml_per_sec: o.opt_f32("flowMlPerSec")?,
            vessel_snapshot: o
                .take("vesselSnapshot")
                .map(VesselSnapshot::from_value)
                .transpose()?,
        })
    }

    fn write<M: SerializeMap>(&self, m: &mut M) -> Result<(), M::Error> {
        m.serialize_entry("amount", &self.amount)?;
        m.serialize_entry("tempC", &self.temp_c)?;
        m.serialize_entry("vesselId", &self.vessel_id)?;
        if let Some(flow) = self.flow_ml_per_sec {
            m.serialize_entry("flowMlPerSec", &flow)?;
        }
        if let Some(vessel) = &self.vessel_snapshot {
            m.serialize_entry("vesselSnapshot", vessel)?;
        }
        Ok(())
    }
}

/// Foreign pouring pattern. No machine control is implied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PourPattern {
    Centered,
    Spiral,
    Circular,
}

/// Additional pour intent, separate from mass-based StepTarget.
#[derive(Debug, Clone, PartialEq)]
pub struct PourSettings {
    pub volume_ml: Option<f32>,
    pub temp_c: Option<f32>,
    pub pattern: Option<PourPattern>,
    pub flow_ml_per_sec: Option<f32>,
    pub agitate_before: Option<bool>,
    pub agitate_after: Option<bool>,
    pub bypass: Option<bool>,
    pub extra: Map<String, Value>,
}
impl PourSettings {
    const KEYS: &[&str] = &[
        "volumeMl",
        "tempC",
        "pattern",
        "flowMlPerSec",
        "agitateBefore",
        "agitateAfter",
        "bypass",
    ];
    fn from_value(v: Value) -> Decoded<Self> {
        let mut o = Obj::new(v, "pourSettings")?;
        Ok(Self {
            volume_ml: o.opt_f32("volumeMl")?,
            temp_c: o.opt_f32("tempC")?,
            pattern: o.opt_parse("pattern")?,
            flow_ml_per_sec: o.opt_f32("flowMlPerSec")?,
            agitate_before: o.opt_parse("agitateBefore")?,
            agitate_after: o.opt_parse("agitateAfter")?,
            bypass: o.opt_parse("bypass")?,
            extra: o.rest(),
        })
    }
}
impl Serialize for PourSettings {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(None)?;
        if let Some(v) = self.volume_ml {
            m.serialize_entry("volumeMl", &v)?;
        }
        if let Some(v) = self.temp_c {
            m.serialize_entry("tempC", &v)?;
        }
        if let Some(v) = self.pattern {
            m.serialize_entry("pattern", &v)?;
        }
        if let Some(v) = self.flow_ml_per_sec {
            m.serialize_entry("flowMlPerSec", &v)?;
        }
        if let Some(v) = self.agitate_before {
            m.serialize_entry("agitateBefore", &v)?;
        }
        if let Some(v) = self.agitate_after {
            m.serialize_entry("agitateAfter", &v)?;
        }
        if let Some(v) = self.bypass {
            m.serialize_entry("bypass", &v)?;
        }
        write_extra(&mut m, &self.extra, Self::KEYS)?;
        m.end()
    }
}

/// A step a person follows. Its kind is the step's `kind` string.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ManualStep {
    pub kind: ManualKind,
    /// Words for a follower.
    pub body: Option<String>,
    pub target: Option<StepTarget>,
    /// `None` = water for Bloom and Pour.
    pub contents: Option<Contents>,
    pub duration_s: Option<u32>,
    pub advance: StepAdvance,
    pub vessel_id: Option<String>,
    pub pour_settings: Option<PourSettings>,
}

impl ManualStep {
    const KEYS: &[&str] = &[
        "body",
        "target",
        "contents",
        "durationS",
        "advance",
        "vesselId",
        "pourSettings",
    ];

    fn read(kind: ManualKind, o: &mut Obj) -> Decoded<Self> {
        let pour_settings = o
            .take("pourSettings")
            .map(PourSettings::from_value)
            .transpose()?;
        if pour_settings.is_some() && !matches!(kind, ManualKind::Pour | ManualKind::Bloom) {
            return Err(DecodeError::new("pourSettings belongs to Pour or Bloom"));
        }
        Ok(Self {
            kind,
            body: o.opt_str("body")?,
            target: o.take("target").map(StepTarget::from_value).transpose()?,
            contents: o.opt_parse("contents")?,
            duration_s: o.opt_u32("durationS")?,
            advance: o.opt_parse("advance")?.unwrap_or_default(),
            vessel_id: o.opt_str("vesselId")?,
            pour_settings,
        })
    }

    fn write<M: SerializeMap>(&self, m: &mut M) -> Result<(), M::Error> {
        m.serialize_entry("body", &self.body)?;
        m.serialize_entry("target", &self.target)?;
        m.serialize_entry("contents", &self.contents)?;
        m.serialize_entry("durationS", &self.duration_s)?;
        m.serialize_entry("advance", &self.advance)?;
        m.serialize_entry("vesselId", &self.vessel_id)?;
        if let Some(settings) = &self.pour_settings {
            m.serialize_entry("pourSettings", settings)?;
        }
        Ok(())
    }
}

/// What a step does.
#[derive(Debug, Clone, PartialEq)]
pub enum StepKind {
    Shot(ShotStep),
    Steam(SteamStep),
    Water(WaterStep),
    Manual(ManualStep),
    /// A newer kind, a failed typed decode, or an unknown `requires` tag: the
    /// whole step object, kept value-equal and written back unchanged (with
    /// its `id`). Shown from its envelope (`label`, `group`, `body`).
    Unknown(Value),
}

impl StepKind {
    /// The kind's name, or `None` for an Unknown step.
    #[must_use]
    pub fn name(&self) -> Option<StepKindName> {
        Some(match self {
            Self::Shot(_) => StepKindName::Shot,
            Self::Steam(_) => StepKindName::Steam,
            Self::Water(_) => StepKindName::Water,
            Self::Manual(m) => StepKindName::from_manual(m.kind),
            Self::Unknown(_) => return None,
        })
    }
}

/// The envelope keys every step carries, whatever its kind.
const STEP_ENVELOPE: &[&str] = &["id", "group", "label", "prep", "requires", "kind"];

/// One step: the envelope any reader can show (§2.3) plus its kind.
#[derive(Debug, Clone, PartialEq)]
pub struct RecipeStep {
    /// `s_<8 base36>`, stable across reorders (§2.10).
    pub id: String,
    /// "Swirl", "Add ice"; `None` = the kind's default label.
    pub label: Option<String>,
    /// "Small jug, 130 g milk under the wand"; `None` = the kind's default.
    pub prep: Option<String>,
    pub kind: StepKind,
    /// Keys this build doesn't know, on the step object. Always empty on an
    /// Unknown step, whose whole object is in [`StepKind::Unknown`].
    pub extra: Map<String, Value>,
}

impl RecipeStep {
    /// The step's group: from the kind table for a known kind; from the
    /// stored `group` for an Unknown step, where anything other than `hand`
    /// counts as a machine step, so a step this build can't read is never
    /// run as something a person can follow unless it says so.
    #[must_use]
    pub fn group(&self) -> StepGroup {
        match &self.kind {
            StepKind::Unknown(v) => match v.get("group").and_then(Value::as_str) {
                Some("hand") => StepGroup::Hand,
                Some("device") => StepGroup::Device,
                _ => StepGroup::Machine,
            },
            k => k
                .name()
                .map_or(StepGroup::Machine, |n| step_kind_info(n).group),
        }
    }

    /// Decode one step. Never fails: a step that won't decode is kept whole
    /// as [`StepKind::Unknown`]. `fallback_id` is used when it has no string
    /// `id` (the caller repairs duplicates).
    #[must_use]
    pub fn from_value(v: Value, fallback_id: &str) -> Self {
        match Self::typed(v.clone(), fallback_id) {
            Ok(step) => step,
            Err(_) => Self::unknown(v, fallback_id),
        }
    }

    /// Whether this is a step from a newer Crema: one kept whole because it
    /// has a kind, or requires something, this build doesn't know. A step of
    /// a known kind that just won't decode is not.
    pub(crate) fn is_newer(&self) -> bool {
        let StepKind::Unknown(v) = &self.kind else {
            return false;
        };
        let Some(kind) = v.get("kind").and_then(Value::as_str) else {
            return false;
        };
        StepKindName::from_wire(kind).is_none()
            || v.get("requires")
                .and_then(Value::as_array)
                .is_some_and(|tags| {
                    tags.iter()
                        .filter_map(Value::as_str)
                        .any(|t| !KNOWN_STEP_TAGS.contains(&t))
                })
    }

    fn unknown(v: Value, fallback_id: &str) -> Self {
        let id = v
            .get("id")
            .and_then(Value::as_str)
            .map_or_else(|| fallback_id.to_owned(), str::to_owned);
        let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
        let (label, prep) = (text("label"), text("prep"));
        Self {
            id,
            label,
            prep,
            kind: StepKind::Unknown(v),
            extra: Map::new(),
        }
    }

    fn typed(v: Value, fallback_id: &str) -> Decoded<Self> {
        let mut o = Obj::new(v, "step")?;
        // An id that is missing or not a string is the caller's to repair,
        // as for an Unknown step: it never makes a known step Unknown, so a
        // step reads the same on its first load as after the repair is
        // written (#930).
        let id = match o.take("id") {
            Some(Value::String(id)) => id,
            _ => fallback_id.to_owned(),
        };
        let label = o.opt_str("label")?;
        let prep = o.opt_str("prep")?;
        let requires = o.str_list("requires")?;
        if let Some(tag) = requires
            .iter()
            .find(|t| !KNOWN_STEP_TAGS.contains(&t.as_str()))
        {
            return Err(DecodeError::new(format!("requires {tag:?}")));
        }
        // Written by the core from the kind table, so a stored value is
        // never trusted for a kind this build knows.
        let _group = o.take("group");
        let kind_name = o.req_str("kind")?;
        let name = StepKindName::from_wire(&kind_name)
            .ok_or_else(|| DecodeError::new(format!("kind {kind_name:?}")))?;
        let kind = match name {
            StepKindName::Shot => StepKind::Shot(ShotStep::read(&mut o)?),
            StepKindName::Steam => StepKind::Steam(SteamStep::read(&mut o)?),
            StepKindName::Water => StepKind::Water(WaterStep::read(&mut o)?),
            other => StepKind::Manual(ManualStep::read(
                other.manual().unwrap_or_default(),
                &mut o,
            )?),
        };
        Ok(Self {
            id,
            label,
            prep,
            kind,
            extra: o.rest(),
        })
    }
}

impl Serialize for RecipeStep {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if let StepKind::Unknown(v) = &self.kind {
            // Written back as it came, with the (possibly repaired) id.
            return match v {
                Value::Object(map) => {
                    let mut m = s.serialize_map(Some(map.len() + 1))?;
                    m.serialize_entry("id", &self.id)?;
                    for (k, x) in map {
                        if k != "id" {
                            m.serialize_entry(k, x)?;
                        }
                    }
                    m.end()
                }
                other => other.serialize(s),
            };
        }
        let mut m = s.serialize_map(None)?;
        m.serialize_entry("id", &self.id)?;
        m.serialize_entry("group", self.group().wire())?;
        m.serialize_entry("label", &self.label)?;
        m.serialize_entry("prep", &self.prep)?;
        m.serialize_entry("requires", &[] as &[String])?;
        let name = self.kind.name().map_or("unknown", StepKindName::wire);
        m.serialize_entry("kind", name)?;
        let kind_keys: &[&str] = match &self.kind {
            StepKind::Shot(x) => {
                x.write(&mut m)?;
                ShotStep::KEYS
            }
            StepKind::Steam(x) => {
                x.write(&mut m)?;
                SteamStep::KEYS
            }
            StepKind::Water(x) => {
                x.write(&mut m)?;
                WaterStep::KEYS
            }
            StepKind::Manual(x) => {
                x.write(&mut m)?;
                ManualStep::KEYS
            }
            StepKind::Unknown(_) => &[],
        };
        for (k, v) in &self.extra {
            if !STEP_ENVELOPE.contains(&k.as_str()) && !kind_keys.contains(&k.as_str()) {
                m.serialize_entry(k, v)?;
            }
        }
        m.end()
    }
}

/// A migrated or repaired step's id (§2.10): `s_` plus 8 base36 characters
/// from SHA-256 over `recipe_id`, a NUL byte and the step index in decimal.
/// The first 8 bytes of the digest, big-endian, modulo 36^8, in lowercase
/// base36, zero-padded. Deterministic, so two devices migrating the same
/// recipe, or a backup restored later, get the same ids. Never
/// `DefaultHasher`.
#[must_use]
pub fn derived_step_id(recipe_id: &str, salt: &str) -> String {
    const ALPHABET: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut h = Sha256::new();
    h.update(recipe_id.as_bytes());
    h.update([0u8]);
    h.update(salt.as_bytes());
    let digest = h.finalize();
    let mut first = [0u8; 8];
    first.copy_from_slice(&digest[..8]);
    let mut n = u64::from_be_bytes(first) % 36u64.pow(8);
    let mut out = [b'0'; 8];
    for slot in out.iter_mut().rev() {
        // n % 36 < 36: the index is in range and the cast is lossless.
        #[allow(clippy::cast_possible_truncation)]
        let d = (n % 36) as usize;
        *slot = ALPHABET[d];
        n /= 36;
    }
    format!("s_{}", String::from_utf8_lossy(&out))
}

/// The id a migrated step at `index` gets: [`derived_step_id`] over its index.
#[must_use]
pub fn migrated_step_id(recipe_id: &str, index: usize) -> String {
    derived_step_id(recipe_id, &index.to_string())
}

/// Give every step a unique id: a step with no id, or a later step with an
/// id an earlier step already has (a hand-edited import), gets
/// [`migrated_step_id`] for its index (with a suffix in the rare case that
/// is taken too). Returns whether anything changed.
pub fn repair_step_ids(recipe_id: &str, steps: &mut [RecipeStep]) -> bool {
    let mut seen = std::collections::HashSet::new();
    let mut changed = false;
    for i in 0..steps.len() {
        if steps[i].id.is_empty() || seen.contains(&steps[i].id) {
            let mut id = migrated_step_id(recipe_id, i);
            let mut n = 1u32;
            while seen.contains(&id) || steps.iter().any(|s| s.id == id) {
                id = derived_step_id(recipe_id, &format!("{i}/{n}"));
                n += 1;
            }
            steps[i].id = id;
            changed = true;
        }
        seen.insert(steps[i].id.clone());
    }
    changed
}

// Typed storage does not enable any of these capabilities. If decoding a
// step fails, inspect its raw known field names as well: otherwise a bad
// value could become a skippable Unknown step despite required semantics.
pub(crate) fn import_step_unsupported(step: &RecipeStep) -> bool {
    const KEYS: &[&str] = &[
        "targetVolumeMl",
        "flowMlPerSec",
        "heaterOff",
        "disabled",
        "pourSettings",
        "vesselSnapshot",
    ];
    // A known field on the wrong kind must not silently become display-only extra.
    let nonnull = |obj: &Map<String, Value>| {
        KEYS.iter()
            .any(|k| obj.get(*k).is_some_and(|v| !v.is_null()))
    };
    if nonnull(&step.extra) {
        return true;
    }
    match &step.kind {
        StepKind::Shot(s) => s.target_volume_ml.is_some(),
        StepKind::Water(w) => {
            matches!(w.amount.amount, WaterAmountKind::VolumeMl(_)) || w.flow_ml_per_sec.is_some()
        }
        StepKind::Steam(s) => {
            s.flow_ml_per_sec.is_some() || s.disabled.is_some() || s.heater_off.is_some()
        }
        StepKind::Manual(m) => m.pour_settings.is_some(),
        StepKind::Unknown(raw) => {
            raw.as_object().is_some_and(nonnull)
                || raw.pointer("/amount/mode").is_some_and(|v| v == "volumeMl")
                || raw
                    .get("requires")
                    .and_then(Value::as_array)
                    .is_some_and(|tags| {
                        tags.iter().any(|tag| {
                            tag.as_str().is_some_and(|t| {
                                matches!(
                                    t,
                                    "steam"
                                        | "water-volume"
                                        | "water-flow"
                                        | "shot-volume"
                                        | "direct-control-profile"
                                        | "xbloom-pour-settings"
                                )
                            })
                        })
                    })
        }
    }
}

// ── The recipe document ─────────────────────────────────────────────

/// Hand water is mass-based or an explicitly imported volume. The volume
/// is fixed; a reported mL/g ratio is informational, not a scaling command.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HandWaterTarget {
    Mass(YieldTarget),
    VolumeMl(f32),
}

#[derive(Debug, Clone, PartialEq)]
pub struct HandWater {
    pub target: HandWaterTarget,
    pub ratio_ml_per_g: Option<f32>,
    pub extra: Map<String, Value>,
}
impl HandWater {
    const KEYS: &[&str] = &["mode", "value", "ratioMlPerG"];
    #[must_use]
    pub fn new(target: YieldTarget) -> Self {
        Self {
            target: HandWaterTarget::Mass(target),
            ratio_ml_per_g: None,
            extra: Map::new(),
        }
    }
    pub(crate) fn from_value(v: Value) -> Decoded<Self> {
        let mut o = Obj::new(v, "water")?;
        let mode = o.req_str("mode")?;
        let value = o.req_f32("value")?;
        let target = match mode.as_str() {
            "grams" => HandWaterTarget::Mass(YieldTarget::Grams(value)),
            "ratio" => HandWaterTarget::Mass(YieldTarget::Ratio(value)),
            "volumeMl" => HandWaterTarget::VolumeMl(value),
            other => return Err(DecodeError::new(format!("hand water mode {other:?}"))),
        };
        Ok(Self {
            target,
            ratio_ml_per_g: o.opt_f32("ratioMlPerG")?,
            extra: o.rest(),
        })
    }
}
impl Serialize for HandWater {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let (mode, value) = match self.target {
            HandWaterTarget::Mass(YieldTarget::Grams(g)) => ("grams", g),
            HandWaterTarget::Mass(YieldTarget::Ratio(r)) => ("ratio", r),
            HandWaterTarget::VolumeMl(ml) => ("volumeMl", ml),
        };
        let mut m = s.serialize_map(None)?;
        m.serialize_entry("mode", mode)?;
        m.serialize_entry("value", &value)?;
        if let Some(r) = self.ratio_ml_per_g {
            m.serialize_entry("ratioMlPerG", &r)?;
        }
        write_extra(&mut m, &self.extra, Self::KEYS)?;
        m.end()
    }
}

/// A recipe's coffee made by hand: one bed of coffee shared by its pours.
/// Explicit, never inferred from the steps (§2.8).
#[derive(Debug, Clone, PartialEq)]
pub struct HandBrew {
    /// The method string as stored (`normalize_brew_method`'s, or a
    /// `custom:<uuid>` id, kept as it is).
    pub method: String,
    /// The recipe-level dose; this cup's dose beats it.
    pub dose_g: f32,
    /// Grams or a ratio: the A1 `g | 1:x` toggle.
    pub water: HandWater,
    /// The kettle; display and history only.
    pub temp_c: Option<f32>,
    pub extra: Map<String, Value>,
}

impl HandBrew {
    const KEYS: &[&str] = &["method", "doseG", "water", "tempC"];

    fn from_value(v: Value) -> Decoded<Self> {
        let mut o = Obj::new(v, "brew")?;
        Ok(Self {
            method: o.req_str("method")?,
            dose_g: o.req_f32("doseG")?,
            water: HandWater::from_value(
                o.take("water")
                    .ok_or_else(|| DecodeError::new("water: missing"))?,
            )?,
            temp_c: o.opt_f32("tempC")?,
            extra: o.rest(),
        })
    }
}

impl Serialize for HandBrew {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(None)?;
        m.serialize_entry("method", &self.method)?;
        m.serialize_entry("doseG", &self.dose_g)?;
        m.serialize_entry("water", &self.water)?;
        m.serialize_entry("tempC", &self.temp_c)?;
        write_extra(&mut m, &self.extra, Self::KEYS)?;
        m.end()
    }
}

/// A coffee a recipe is usually made with (A18), by the history's
/// `coffee_key`, with a name snapshot.
#[derive(Debug, Clone, PartialEq)]
pub struct CoffeeRef {
    pub coffee_key: String,
    pub name: String,
    pub roaster: Option<String>,
    pub extra: Map<String, Value>,
}

impl CoffeeRef {
    const KEYS: &[&str] = &["coffeeKey", "name", "roaster"];

    fn from_value(v: Value) -> Decoded<Self> {
        let mut o = Obj::new(v, "coffee")?;
        Ok(Self {
            coffee_key: o.req_str("coffeeKey")?,
            name: o.req_str("name")?,
            roaster: o.opt_str("roaster")?,
            extra: o.rest(),
        })
    }
}

impl Serialize for CoffeeRef {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(None)?;
        m.serialize_entry("coffeeKey", &self.coffee_key)?;
        m.serialize_entry("name", &self.name)?;
        m.serialize_entry("roaster", &self.roaster)?;
        write_extra(&mut m, &self.extra, Self::KEYS)?;
        m.end()
    }
}

/// "Usually with" (A18): a coffee and a grinder.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Usually {
    pub coffee: Option<CoffeeRef>,
    pub grinder_id: Option<String>,
    pub extra: Map<String, Value>,
}

impl Usually {
    const KEYS: &[&str] = &["coffee", "grinderId"];

    fn from_value(v: Value) -> Decoded<Self> {
        let mut o = Obj::new(v, "usually")?;
        Ok(Self {
            coffee: o.take("coffee").map(CoffeeRef::from_value).transpose()?,
            grinder_id: o.opt_str("grinderId")?,
            extra: o.rest(),
        })
    }
}

impl Serialize for Usually {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(None)?;
        m.serialize_entry("coffee", &self.coffee)?;
        m.serialize_entry("grinderId", &self.grinder_id)?;
        write_extra(&mut m, &self.extra, Self::KEYS)?;
        m.end()
    }
}

/// Grinder settings for one grinder model (A17). Keyed by model, not by a
/// grinder id, because recipes travel between households; sent only when
/// the connected grinder's model matches. The settings themselves stay a
/// JSON object until the grinder-settings work (PR 17) gives them a type.
#[derive(Debug, Clone, PartialEq)]
pub struct GrinderSettingsFor {
    pub grinder_model: String,
    pub settings: Map<String, Value>,
    pub extra: Map<String, Value>,
}

impl GrinderSettingsFor {
    const KEYS: &[&str] = &["grinderModel", "settings"];

    fn from_value(v: Value) -> Decoded<Self> {
        let mut o = Obj::new(v, "grinderSettings")?;
        let grinder_model = o.req_str("grinderModel")?;
        let settings = match o.take("settings") {
            None => Map::new(),
            Some(Value::Object(m)) => m,
            Some(_) => return Err(DecodeError::new("settings: not an object")),
        };
        Ok(Self {
            grinder_model,
            settings,
            extra: o.rest(),
        })
    }
}

impl Serialize for GrinderSettingsFor {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(None)?;
        m.serialize_entry("grinderModel", &self.grinder_model)?;
        m.serialize_entry("settings", &self.settings)?;
        write_extra(&mut m, &self.extra, Self::KEYS)?;
        m.end()
    }
}

/// A recipe's picked icon (A29). An icon this build can't read (a newer
/// variant, or extra keys) is kept as [`RecipeIcon::Other`].
#[derive(Debug, Clone, PartialEq)]
pub enum RecipeIcon {
    /// A cup, a brewer or one of the glyphs (designs/recipes/icons.html).
    Glyph(String),
    Other(Value),
}

impl RecipeIcon {
    fn from_value(v: Value) -> Self {
        let glyph = v.as_object().and_then(|o| {
            let only_known = o.keys().all(|k| k == "type" || k == "name");
            let is_glyph = o.get("type").and_then(Value::as_str) == Some("glyph");
            (only_known && is_glyph)
                .then(|| o.get("name").and_then(Value::as_str).map(str::to_owned))
                .flatten()
        });
        glyph.map_or(Self::Other(v), Self::Glyph)
    }
}

impl Serialize for RecipeIcon {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Glyph(name) => {
                let mut m = s.serialize_map(Some(2))?;
                m.serialize_entry("type", "glyph")?;
                m.serialize_entry("name", name)?;
                m.end()
            }
            Self::Other(v) => v.serialize(s),
        }
    }
}

/// Where a recipe came from. One this build can't read is kept as
/// [`Provenance::Other`].
#[derive(Debug, Clone, PartialEq)]
pub enum Provenance {
    Template(String),
    FromRun(String),
    FromShot(String),
    Duplicate(String),
    Imported(String),
    Other(Value),
}

impl Provenance {
    const VARIANTS: [(&str, &str); 5] = [
        ("template", "slug"),
        ("fromRun", "runId"),
        ("fromShot", "shotId"),
        ("duplicate", "id"),
        ("imported", "format"),
    ];

    fn from_value(v: Value) -> Self {
        let read = |o: &Map<String, Value>| {
            let tag = o.get("type")?.as_str()?;
            let (t, key) = Self::VARIANTS.into_iter().find(|(t, _)| *t == tag)?;
            if o.len() != 2 {
                return None;
            }
            let val = o.get(key)?.as_str()?.to_owned();
            Some(match t {
                "template" => Self::Template(val),
                "fromRun" => Self::FromRun(val),
                "fromShot" => Self::FromShot(val),
                "duplicate" => Self::Duplicate(val),
                _ => Self::Imported(val),
            })
        };
        v.as_object().and_then(read).unwrap_or(Self::Other(v))
    }
}

impl Serialize for Provenance {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let (tag, key, val) = match self {
            Self::Template(x) => ("template", "slug", x),
            Self::FromRun(x) => ("fromRun", "runId", x),
            Self::FromShot(x) => ("fromShot", "shotId", x),
            Self::Duplicate(x) => ("duplicate", "id", x),
            Self::Imported(x) => ("imported", "format", x),
            Self::Other(v) => return v.serialize(s),
        };
        let mut m = s.serialize_map(Some(2))?;
        m.serialize_entry("type", tag)?;
        m.serialize_entry(key, val)?;
        m.end()
    }
}

/// A recipe (§2.2). Core-only: the shells hold its JSON as an opaque value.
#[derive(Debug, Clone, PartialEq)]
pub struct RecipeDoc {
    /// Document shape version, [`RECIPE_DOC_V`].
    pub v: u32,
    /// Feature tags a reader must know to run it; empty in v1. A decoded doc
    /// only ever holds tags in [`KNOWN_RECIPE_TAGS`].
    pub requires: Vec<String>,
    /// `recipe:<uuid-v7>` (user) or `builtin:<slug>` (built-in).
    pub id: String,
    pub name: String,
    /// 1..=20 from the editor; longer ones from migration or import are kept.
    pub steps: Vec<RecipeStep>,
    pub brew: Option<HandBrew>,
    pub usually: Usually,
    /// The scale the recipe's hand steps weigh on (DECISIONS X48): the cup
    /// scale, or the dose scale. Only written when it is the dose scale, so
    /// a recipe without the key reads as the cup scale. A recipe with a
    /// machine step keeps the cup scale whatever this says: ask
    /// [`crate::recipe_weighs_on`].
    pub weigh_on: DeviceRole,
    pub grinder_settings: Vec<GrinderSettingsFor>,
    /// `None` = drawn from the steps or the method's brewer.
    pub icon: Option<RecipeIcon>,
    /// `None` = not pinned; `Some(n)` = the user's order among pins.
    pub pin_rank: Option<u32>,
    /// "For": display and history only.
    pub drinker: Option<String>,
    pub notes: Option<String>,
    pub credit: Option<String>,
    pub source_url: Option<String>,
    pub provenance: Option<Provenance>,
    pub created_at: i64,
    pub updated_at: i64,
    pub last_used_at: Option<i64>,
    /// Tombstone, Unix ms.
    pub deleted_at: Option<i64>,
    pub extra: Map<String, Value>,
}

/// Whether a role is a scale a recipe can weigh on.
pub(crate) fn is_scale(role: DeviceRole) -> bool {
    matches!(role, DeviceRole::CupScale | DeviceRole::DoseScale)
}

impl RecipeDoc {
    /// Every key the document writes itself.
    pub const KEYS: &[&str] = &[
        "v",
        "requires",
        "id",
        "name",
        "steps",
        "brew",
        "usually",
        "weighOn",
        "grinderSettings",
        "icon",
        "pinRank",
        "drinker",
        "notes",
        "credit",
        "sourceUrl",
        "provenance",
        "createdAt",
        "updatedAt",
        "lastUsedAt",
        "deletedAt",
    ];

    /// Decode a new-shape recipe. `Err` means it must be kept opaque: not an
    /// object, a `v` this build doesn't read, an unknown recipe-level
    /// `requires` tag, a known unsupported imported capability, or a broken
    /// envelope. Other steps that won't decode become [`StepKind::Unknown`]. Missing or duplicate step
    /// ids are repaired deterministically ([`repair_step_ids`]).
    ///
    /// # Errors
    /// A [`DecodeError`] naming why it stays opaque.
    pub fn from_value(v: Value) -> Decoded<Self> {
        let mut o = Obj::new(v, "recipe")?;
        let ver = o
            .opt_u32("v")?
            .ok_or_else(|| DecodeError::new("v: missing"))?;
        if ver != RECIPE_DOC_V {
            return Err(DecodeError::new(format!("v {ver}")));
        }
        let requires = o.str_list("requires")?;
        if let Some(tag) = requires
            .iter()
            .find(|t| !KNOWN_RECIPE_TAGS.contains(&t.as_str()))
        {
            return Err(DecodeError::new(format!("requires {tag:?}")));
        }
        let id = o.req_str("id")?;
        let name = o.req_str("name")?;
        let steps_raw = match o.take("steps") {
            None => Vec::new(),
            Some(Value::Array(items)) => items,
            Some(_) => return Err(DecodeError::new("steps: not a list")),
        };
        let mut steps: Vec<RecipeStep> = steps_raw
            .into_iter()
            .map(|s| RecipeStep::from_value(s, ""))
            .collect();
        // Knowing these field shapes does not give this build their runtime
        // capability. In particular a malformed step must not fall back to
        // an Unknown step that an otherwise runnable recipe can skip.
        if steps.iter().any(import_step_unsupported) {
            return Err(DecodeError::new("unsupported imported step semantics"));
        }
        repair_step_ids(&id, &mut steps);
        let grinder_settings = match o.take("grinderSettings") {
            None => Vec::new(),
            Some(Value::Array(items)) => items
                .into_iter()
                .map(GrinderSettingsFor::from_value)
                .collect::<Decoded<_>>()?,
            Some(_) => return Err(DecodeError::new("grinderSettings: not a list")),
        };
        let weigh_on = o.opt_parse::<DeviceRole>("weighOn")?.unwrap_or_default();
        if !is_scale(weigh_on) {
            return Err(DecodeError::new("weighOn: not a scale"));
        }
        let brew = o.take("brew").map(HandBrew::from_value).transpose()?;
        if brew.as_ref().is_some_and(|b| {
            matches!(b.water.target, HandWaterTarget::VolumeMl(_))
                || b.water.ratio_ml_per_g.is_some()
        }) {
            return Err(DecodeError::new(
                "unsupported imported hand water semantics",
            ));
        }
        Ok(Self {
            v: ver,
            requires,
            id,
            name,
            steps,
            brew,
            usually: o
                .take("usually")
                .map(Usually::from_value)
                .transpose()?
                .unwrap_or_default(),
            weigh_on,
            grinder_settings,
            icon: o.take("icon").map(RecipeIcon::from_value),
            pin_rank: o.opt_u32("pinRank")?,
            drinker: o.opt_str("drinker")?,
            notes: o.opt_str("notes")?,
            credit: o.opt_str("credit")?,
            source_url: o.opt_str("sourceUrl")?,
            provenance: o.take("provenance").map(Provenance::from_value),
            created_at: o.opt_i64("createdAt")?.unwrap_or(0),
            updated_at: o.opt_i64("updatedAt")?.unwrap_or(0),
            last_used_at: o.opt_i64("lastUsedAt")?,
            deleted_at: o.opt_i64("deletedAt")?,
            extra: o.rest(),
        })
    }
}

impl Serialize for RecipeDoc {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(None)?;
        m.serialize_entry("v", &self.v)?;
        m.serialize_entry("requires", &self.requires)?;
        m.serialize_entry("id", &self.id)?;
        m.serialize_entry("name", &self.name)?;
        m.serialize_entry("steps", &self.steps)?;
        m.serialize_entry("brew", &self.brew)?;
        m.serialize_entry("usually", &self.usually)?;
        if self.weigh_on != DeviceRole::CupScale {
            m.serialize_entry("weighOn", &self.weigh_on)?;
        }
        m.serialize_entry("grinderSettings", &self.grinder_settings)?;
        m.serialize_entry("icon", &self.icon)?;
        m.serialize_entry("pinRank", &self.pin_rank)?;
        m.serialize_entry("drinker", &self.drinker)?;
        m.serialize_entry("notes", &self.notes)?;
        m.serialize_entry("credit", &self.credit)?;
        m.serialize_entry("sourceUrl", &self.source_url)?;
        m.serialize_entry("provenance", &self.provenance)?;
        m.serialize_entry("createdAt", &self.created_at)?;
        m.serialize_entry("updatedAt", &self.updated_at)?;
        m.serialize_entry("lastUsedAt", &self.last_used_at)?;
        m.serialize_entry("deletedAt", &self.deleted_at)?;
        write_extra(&mut m, &self.extra, Self::KEYS)?;
        m.end()
    }
}

/// One row of a recipe library: a recipe this build reads, or one it keeps
/// opaque (§2.9). An opaque row shows its name if readable and "Needs a
/// newer Crema", never runs, is written back unchanged, and can be deleted.
#[derive(Debug, Clone, PartialEq)]
pub enum RecipeEntry {
    Doc(Box<RecipeDoc>),
    Opaque(Value),
}

impl RecipeEntry {
    /// Decode a new-shape library row: typed when it decodes, else opaque.
    #[must_use]
    pub fn from_value(v: Value) -> Self {
        match RecipeDoc::from_value(v.clone()) {
            Ok(doc) => Self::Doc(Box::new(doc)),
            Err(_) => Self::Opaque(v),
        }
    }

    /// The row's id, when it has a readable one.
    #[must_use]
    pub fn id(&self) -> Option<&str> {
        match self {
            Self::Doc(d) => Some(&d.id),
            Self::Opaque(v) => v.get("id").and_then(Value::as_str),
        }
    }

    /// The row's name, when it has a readable one.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        match self {
            Self::Doc(d) => Some(&d.name),
            Self::Opaque(v) => v.get("name").and_then(Value::as_str),
        }
    }
}

impl Serialize for RecipeEntry {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Doc(d) => d.serialize(s),
            Self::Opaque(v) => v.serialize(s),
        }
    }
}

/// JSON equality with numbers compared by value (`250` equals `250.0`), as
/// the shells' JSON does: what "value-equal" means for a saved recipe.
#[must_use]
pub fn json_value_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => match (x.as_i64(), y.as_i64()) {
            (Some(i), Some(j)) => i == j,
            _ => x.as_f64() == y.as_f64(),
        },
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| json_value_eq(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| json_value_eq(v, w)))
        }
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn to_value<T: Serialize>(t: &T) -> Value {
        serde_json::from_str(&serde_json::to_string(t).unwrap()).unwrap()
    }

    fn shot_step() -> Value {
        json!({
            "id": "s_00000001", "group": "machine", "label": null, "prep": null, "requires": [],
            "kind": "shot",
            "profile": {"type": "profile", "id": "p1", "name": "Adaptive"},
            "doseG": 18.0, "yieldTarget": {"mode": "ratio", "value": 2.0},
            "tempOffsetC": null, "preinfS": null
        })
    }

    /// A Shot step's values as Quick Controls changes: grams or a ratio,
    /// the temperature from the profile's anchor, the volume left out.
    #[test]
    fn a_shot_steps_values_are_its_cup_changes() {
        let profile = crate::blank_profile(&crate::BrewDefaults::default());
        let anchor = crate::brew_temp_anchor(&profile);
        let step = |v: Value| {
            let StepKind::Shot(s) = RecipeStep::from_value(v, "s_00000001").kind else {
                panic!("a shot step")
            };
            s
        };
        let ratio = step(shot_step()).cup_changes(&profile);
        assert_eq!(
            ratio,
            crate::CupChanges {
                dose: Some(18.0),
                ratio: Some(2.0),
                ..crate::CupChanges::default()
            }
        );
        let mut v = shot_step();
        v["yieldTarget"] = json!({"mode": "grams", "value": 40});
        v["tempOffsetC"] = json!(-1.5);
        v["preinfS"] = json!(8);
        v["targetVolumeMl"] = json!(60);
        v["doseG"] = Value::Null;
        assert_eq!(
            step(v).cup_changes(&profile),
            crate::CupChanges {
                yield_g: Some(40.0),
                brew_temp: Some(anchor - 1.5),
                preinf: Some(8.0),
                ..crate::CupChanges::default()
            }
        );
    }

    #[test]
    fn imported_water_and_shot_volumes_are_typed_and_not_mass() {
        let mut raw = shot_step();
        raw["targetVolumeMl"] = json!(42.0);
        let step = RecipeStep::from_value(raw.clone(), "x");
        let StepKind::Shot(s) = &step.kind else {
            panic!("typed shot")
        };
        assert_eq!(s.target_volume_ml, Some(42.0));
        assert_eq!(
            s.yield_target.as_ref().unwrap().target,
            YieldTarget::Ratio(2.0)
        );
        assert_eq!(to_value(&step), raw);
        let raw = json!({"id":"s_water", "kind":"water", "amount":{"mode":"volumeMl","value":42.0,"future":17},"flowMlPerSec":6.5,"vesselSnapshot":{"name":"Example cup","future":"retained"}});
        let step = RecipeStep::from_value(raw, "x");
        let StepKind::Water(w) = &step.kind else {
            panic!("typed water")
        };
        assert_eq!(w.amount.amount, WaterAmountKind::VolumeMl(42.0));
        assert_ne!(w.amount.amount, WaterAmountKind::Grams(42.0));
        let snapshot = w.vessel_snapshot.as_ref().unwrap();
        assert_eq!(snapshot.empty_g, None);
        assert_eq!(snapshot.extra["future"], "retained");
        assert!(w.vessel_id.is_none());
        let saved = to_value(&step);
        assert_eq!(saved["amount"]["future"], 17);
        assert_eq!(saved["vesselSnapshot"]["future"], "retained");
        assert_eq!(RecipeStep::from_value(saved, "x"), step);
        let water = HandWater::from_value(
            json!({"mode":"volumeMl","value":42.0,"ratioMlPerG":2.0,"future":3}),
        )
        .unwrap();
        assert_eq!(water.target, HandWaterTarget::VolumeMl(42.0));
        assert_eq!(water.ratio_ml_per_g, Some(2.0));
        assert_eq!(
            to_value(&water),
            json!({"mode":"volumeMl","value":42.0,"ratioMlPerG":2.0,"future":3})
        );
        assert_eq!(
            to_value(&HandWater::new(YieldTarget::Grams(42.0))),
            to_value(&RecipeYield::new(YieldTarget::Grams(42.0)))
        );
    }

    #[test]
    fn imported_capability_fields_keep_entire_document_opaque_without_requires() {
        for step in [
            json!({"kind":"shot", "profile":{"type":"profile","id":"p1","name":"Example"}, "targetVolumeMl":42}),
            json!({"kind":"shot", "profile":{"type":"profile","id":"p1","name":"Example"}, "targetVolumeMl":"invalid"}),
            json!({"kind":"water", "amount":{"mode":"volumeMl","value":42}}),
            json!({"kind":"water", "amount":{"mode":"volumeMl","value":"invalid"}}),
            json!({"kind":"water", "amount":{"mode":"grams","value":42}, "flowMlPerSec":6.5}),
            json!({"kind":"water", "amount":{"mode":"grams","value":42}, "flowMlPerSec":{}}),
            json!({"kind":"steam", "heaterOff":false}),
            json!({"kind":"steam", "disabled":false}),
            json!({"kind":"steam", "disabled":"invalid"}),
            json!({"kind":"pour", "pourSettings":{"volumeMl":42,"pattern":"spiral"}}),
            json!({"kind":"pour", "pourSettings":{"pattern":"unknown"}}),
            json!({"kind":"wait", "pourSettings":{"volumeMl":42}}),
            json!({"kind":"wait", "targetVolumeMl":42}),
            json!({"kind":"water", "amount":{"mode":"grams","value":42}, "vesselSnapshot":42}),
            json!({"kind":"water", "amount":{"mode":"grams","value":42}, "requires":["water-volume"]}),
        ] {
            // A second ordinary shot must not make the affected cup armable.
            let raw = json!({"v":1,"id":"recipe:example","name":"Example cup","steps":[shot_step(),step]});
            assert!(RecipeDoc::from_value(raw.clone()).is_err(), "{raw}");
            let entry = RecipeEntry::from_value(raw.clone());
            assert!(matches!(entry, RecipeEntry::Opaque(_)));
            assert_eq!(to_value(&entry), raw);
        }
        for water in [
            json!({"mode":"volumeMl","value":250}),
            json!({"mode":"grams","value":250,"ratioMlPerG":16}),
            json!({"mode":"volumeMl","value":{}}),
        ] {
            let raw = json!({"v":1,"id":"recipe:example","name":"Example cup","steps":[shot_step()],"brew":{"method":"pourover","doseG":15,"water":water}});
            assert!(
                matches!(RecipeEntry::from_value(raw.clone()), RecipeEntry::Opaque(v) if v == raw)
            );
        }
    }

    #[test]
    fn imported_pour_settings_are_typed_and_roundtrip_unknown_nested_fields() {
        let raw = json!({"kind":"pour","pourSettings":{"volumeMl":40,"tempC":93,"pattern":"spiral","flowMlPerSec":3.5,"agitateBefore":true,"agitateAfter":false,"future":[1,2]},"id":"s_pour"});
        let step = RecipeStep::from_value(raw, "x");
        let StepKind::Manual(m) = &step.kind else {
            panic!("typed pour")
        };
        assert!(m.target.is_none());
        let settings = m.pour_settings.as_ref().unwrap();
        assert_eq!(settings.pattern, Some(PourPattern::Spiral));
        assert_eq!(settings.volume_ml, Some(40.0));
        assert_eq!(settings.agitate_before, Some(true));
        assert_eq!(settings.agitate_after, Some(false));
        assert_eq!(to_value(&step)["pourSettings"]["future"], json!([1, 2]));
        assert_eq!(RecipeStep::from_value(to_value(&step), "x"), step);
    }

    #[test]
    fn a_known_step_round_trips_value_equal() {
        let v = shot_step();
        let step = RecipeStep::from_value(v.clone(), "x");
        assert!(matches!(step.kind, StepKind::Shot(_)));
        assert_eq!(to_value(&step), v);
    }

    #[test]
    fn a_known_step_without_an_id_stays_known_and_takes_the_fallback() {
        for id in [None, Some(json!(7)), Some(json!(null))] {
            let mut v = shot_step();
            match &id {
                None => {
                    v.as_object_mut().unwrap().remove("id");
                }
                Some(bad) => v["id"] = bad.clone(),
            }
            let step = RecipeStep::from_value(v.clone(), "s_fallback");
            assert!(matches!(step.kind, StepKind::Shot(_)), "{id:?}");
            assert_eq!(step.id, "s_fallback");
            v["id"] = json!("s_fallback");
            assert_eq!(to_value(&step), v, "{id:?}");
        }
    }

    #[test]
    fn numbers_are_written_from_f32_not_widened() {
        let mut v = shot_step();
        v["doseG"] = json!(15.3);
        let step = RecipeStep::from_value(v.clone(), "x");
        assert!(serde_json::to_string(&step).unwrap().contains("15.3,"));
        assert_eq!(to_value(&step), v);
    }

    #[test]
    fn a_save_narrows_known_numbers_to_f32_and_writes_contents_canonical() {
        let mut v = shot_step();
        v["doseG"] = json!(18.123_456_789);
        let step = RecipeStep::from_value(v, "x");
        assert!(
            serde_json::to_string(&step)
                .unwrap()
                .contains("\"doseG\":18.123457,")
        );
        let hand = |contents: &str| {
            json!({"id": "s_1", "group": "hand", "label": null, "prep": null, "requires": [],
                "kind": "add", "body": null, "target": null, "contents": contents,
                "durationS": null, "advance": "manual", "vesselId": null})
        };
        for (stored, saved) in [
            ("Milk", "milk"),
            ("ICE", "ice"),
            (" Oat\nmilk ", "Oat milk"),
            ("oat milk", "oat milk"),
        ] {
            let step = RecipeStep::from_value(hand(stored), "x");
            assert!(!matches!(step.kind, StepKind::Unknown(_)), "{stored:?}");
            assert_eq!(to_value(&step), hand(saved), "{stored:?}");
            // And then it stays put.
            assert_eq!(
                to_value(&RecipeStep::from_value(hand(saved), "x")),
                hand(saved)
            );
        }
    }

    #[test]
    fn unknown_keys_survive_at_every_depth() {
        let mut v = shot_step();
        v["future"] = json!({"a": [1, 2]});
        v["profile"]["pin"] = json!(true);
        v["yieldTarget"]["round"] = json!("up");
        let step = RecipeStep::from_value(v.clone(), "x");
        assert!(matches!(step.kind, StepKind::Shot(_)), "{step:?}");
        assert_eq!(to_value(&step), v);
    }

    #[test]
    fn a_step_that_fails_any_typed_decode_is_kept_whole() {
        let cases = [
            ("kind", json!("flush")),
            ("requires", json!(["end.temperature"])),
            ("doseG", json!(1e300)),
            ("doseG", json!("18")),
            ("profile", json!({"type": "fromCloud", "id": "x"})),
        ];
        for (k, bad) in cases {
            let mut v = shot_step();
            v[k] = bad;
            let step = RecipeStep::from_value(v.clone(), "x");
            assert!(matches!(step.kind, StepKind::Unknown(_)), "{k}");
            assert_eq!(to_value(&step), v, "{k}");
            assert_eq!(step.group(), StepGroup::Machine);
        }
        let hand = json!({"id": "s_1", "group": "hand", "label": "Swirl", "kind": "pour",
            "target": {"mode": "upTo", "g": 50.0}, "advance": "auto"});
        let step = RecipeStep::from_value(hand.clone(), "x");
        assert!(matches!(step.kind, StepKind::Unknown(_)));
        assert_eq!(step.group(), StepGroup::Hand);
        assert_eq!(step.label.as_deref(), Some("Swirl"));
        assert_eq!(to_value(&step), hand);
    }

    #[test]
    fn a_stored_group_is_rewritten_from_the_kind_table() {
        let mut v = shot_step();
        v["group"] = json!("hand");
        let step = RecipeStep::from_value(v, "x");
        assert_eq!(to_value(&step)["group"], "machine");
    }

    #[test]
    fn opaque_recipes_keep_their_value() {
        for v in [
            json!({"v": 2, "id": "recipe:a", "name": "Later"}),
            json!({"v": 1, "requires": ["chain"], "id": "recipe:a", "name": "Chained"}),
            json!({"v": 1, "id": 7, "name": "Bad id"}),
            json!({"v": 1, "id": "recipe:a", "name": "x", "brew": {"method": "v60"}}),
            json!([1, 2]),
        ] {
            let e = RecipeEntry::from_value(v.clone());
            assert!(matches!(e, RecipeEntry::Opaque(_)), "{v}");
            assert_eq!(to_value(&e), v);
        }
    }

    #[test]
    fn duplicate_and_missing_step_ids_are_repaired_deterministically() {
        let doc = json!({"v": 1, "id": "recipe:a", "name": "x", "steps": [
            {"id": "s_aaaaaaaa", "kind": "wait", "durationS": 10},
            {"id": "s_aaaaaaaa", "kind": "wait", "durationS": 20},
            {"kind": "wait", "durationS": 30}
        ]});
        let a = RecipeDoc::from_value(doc.clone()).unwrap();
        let b = RecipeDoc::from_value(doc).unwrap();
        let ids: Vec<_> = a.steps.iter().map(|s| s.id.clone()).collect();
        assert_eq!(ids[0], "s_aaaaaaaa");
        assert_eq!(ids[1], migrated_step_id("recipe:a", 1));
        assert_eq!(ids[2], migrated_step_id("recipe:a", 2));
        assert_eq!(a, b);
    }

    #[test]
    fn step_ids_are_s_plus_eight_base36() {
        let id = migrated_step_id("recipe:0191", 0);
        assert_eq!(id.len(), 10);
        assert!(id.starts_with("s_"));
        assert!(
            id[2..]
                .bytes()
                .all(|b| b.is_ascii_digit() || b.is_ascii_lowercase())
        );
        assert_ne!(id, migrated_step_id("recipe:0191", 1));
        // Pinned: the ids are committed in builtin.json and stored in users'
        // libraries, so the function may never change.
        assert_eq!(
            migrated_step_id("builtin:hoffmann-1-cup-v60", 0),
            "s_47vw80gf"
        );
    }

    #[test]
    fn the_kind_table_covers_every_kind() {
        let table = step_kind_table();
        assert_eq!(table.len(), 12);
        for row in &table {
            assert_eq!(StepKindName::from_wire(row.kind.wire()), Some(row.kind));
            let machine = row.needs.contains(&DeviceRole::De1);
            assert_eq!(machine, row.group == StepGroup::Machine, "{:?}", row.kind);
        }
        let suggest: Vec<_> = table
            .iter()
            .filter(|r| r.suggests_hand_brew)
            .map(|r| r.kind)
            .collect();
        assert_eq!(
            suggest,
            [
                StepKindName::Bloom,
                StepKindName::Pour,
                StepKindName::Press,
                StepKindName::Drawdown
            ]
        );
    }

    #[test]
    fn json_value_eq_compares_numbers_by_value() {
        assert!(json_value_eq(&json!({"a": 250}), &json!({"a": 250.0})));
        assert!(!json_value_eq(&json!({"a": 250}), &json!({"a": 250.5})));
        assert!(!json_value_eq(&json!({"a": null}), &json!({})));
    }
}
