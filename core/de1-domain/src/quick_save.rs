//! # quick_save
//!
//! What Quick Controls' **Save** writes, and its Undo (REVIEW-CORE M2;
//! save-boundaries review F1). One plan for both shells, so web and Android
//! stop writing the rule twice:
//!
//! - **Grind only** (Brew's grind differs from the bag's saved grind for the
//!   active grinder, the marker's rule, [`crate::brew_grind_view`]) → the
//!   grind goes to that (bag, grinder) row ([`crate::save_bag_grind`]); no
//!   profile copy, no name prompt.
//! - **Recipe changed** (a Quick Controls override is stored for the active
//!   profile) → a **custom** profile is updated in place, with an Undo and
//!   "Save as new…" beside Save; a **built-in** is read-only, so it is copied
//!   under a name the user gives. The copy is made active unless the pick
//!   lock holds it back ([`QuickSavePlan::activate_copy`], #611: the core's
//!   [`crate::save_load_plan`] for Quick Controls).
//! - **A recipe is armed** and the cup has values for its steps
//!   ([`crate::recipe_quick_save`]) → the recipe is written instead of the
//!   profile, with an Undo; "Save to profile instead…" asks for the plan
//!   again with [`QuickSaveInput::to_profile`] (settings-layering §2.9).
//! - **Nothing changed** → Save is off.
//! - **No profile** → Save saves the grind only.
//!
//! The Undo of an in-place Save ([`quick_save_undo`]) puts back each part
//! only while it still holds what the Save wrote: the profile while its
//! stored body is the written one (a later pin, rename or edit stands), and
//! the bag's grind while that one (bag, grinder) row is the written one (an
//! auto-save to another grinder's row in between doesn't block it).
//!
//! **Stays in the shells:** the name prompt, the profile store writes, the
//! baked profile (`effective_crema_profile`), the message wording, and
//! relaying Save to the hub on a remote.

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

use crate::bag_grind::{BagGrind, save_bag_grind_with_settings, saved_grind};
use crate::bean::Bean;
use crate::brew_selection::BrewPickLockInput;
use crate::effective_profile::CupChanges;
use crate::grind_value::{BrewGrindInput, brew_grind_view};
use crate::grinder::Grinder;
use crate::grinder_settings::GrinderSyncSettings;
use crate::load_verdict::{SaveLoadInput, SaveOrigin, save_load_plan};
use crate::recipe_edit::recipe_dirty;
use crate::recipe_quick_save::QuickSaveRecipe;

/// The kind of profile Save would write to.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QuickSaveProfileKind {
    /// No active profile: Save saves the grind only.
    #[default]
    None,
    /// A user-owned profile: updated in place.
    Custom,
    /// A read-only built-in: copied under a new name.
    Builtin,
}

/// The active profile, as the plan needs it.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QuickSaveProfile {
    /// Its library id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// Custom or built-in (`None` is read as no profile).
    pub kind: QuickSaveProfileKind,
}

/// What [`quick_save_plan`] reads: the state on screen (on a remote, the
/// hub's).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QuickSaveInput {
    /// The bag on Brew, if any.
    pub bag: Option<Bean>,
    /// The active grinder; `None` = the "no grinder" slot.
    pub grinder: Option<Grinder>,
    /// Brew's grind (the per-device session value); `None` = not set.
    pub brew_grind: Option<String>,
    /// The active profile, if any.
    pub profile: Option<QuickSaveProfile>,
    /// The Quick Controls override as stored, normalized by the core's
    /// lifecycle rule (`normalize_cup_changes`): a dial back at the
    /// profile's own value is no override, so an empty one is no change.
    pub recipe_overrides: CupChanges,
    /// What runs now (a shot, a guided brew here): whether a copy may be made
    /// active. Required in the shells' types.
    pub lock: BrewPickLockInput,
    /// What the active grinder is set to now (the core's
    /// `grinder_live_settings`), while the connected grinder is linked to
    /// it; `None` otherwise. Save stores them with the grind, so a change of
    /// speed or preset alone is a change worth saving (#1099 review).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grinder_settings: Option<GrinderSyncSettings>,
    /// The armed recipe with this cup's values in it (the core's
    /// `recipe_quick_save_json`); `None` = none armed, or none of the values
    /// is one of its steps'.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recipe: Option<QuickSaveRecipe>,
    /// "Save to profile instead…" was picked: the plan as with no recipe,
    /// unless that is a [`QuickSaveRecipe::recipe_only`] one, which never
    /// offers it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_profile: Option<bool>,
}

/// How Save writes the recipe.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QuickSaveProfileWrite {
    /// The recipe isn't written (unchanged, or no profile).
    #[default]
    None,
    /// The custom profile is updated in place; the message offers Undo.
    InPlace,
    /// A built-in is copied under a name the user gives; the copy is made
    /// active when [`QuickSavePlan::activate_copy`].
    Copy,
}

/// What Save would write, for the state on screen.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickSavePlan {
    /// The bag the grind would be saved to.
    pub bean_id: Option<String>,
    /// Its name, for the message.
    pub bean_name: Option<String>,
    /// The active grinder's id; `None` = the "no grinder" slot.
    pub grinder_id: Option<String>,
    /// Its name, for the message.
    pub grinder_name: Option<String>,
    /// Brew's grind to save to the (bag, grinder) row, when it differs from
    /// the saved one ([`crate::BrewGrindView::save_grind`]); else `None`.
    pub grind: Option<String>,
    /// The active profile's id.
    pub profile_id: Option<String>,
    /// The active profile's name.
    pub profile_name: Option<String>,
    /// The kind of profile Save writes to.
    pub profile_kind: QuickSaveProfileKind,
    /// The recipe dials differ from the active profile's own.
    pub recipe_changed: bool,
    /// How the recipe is written ("Save" with nothing else chosen).
    pub profile_write: QuickSaveProfileWrite,
    /// Save writes the recipe to a profile (there is one to write to).
    pub writes_recipe: bool,
    /// Save has something to write; else the button is off.
    pub enabled: bool,
    /// Save asks for a name first: a built-in is read-only, so it's a copy.
    pub needs_name: bool,
    /// "Save as new…" is offered: a custom profile would otherwise be
    /// updated in place.
    pub offers_save_as_new: bool,
    /// Save includes the grind: the button carries the unsaved-grind dot.
    pub includes_grind: bool,
    /// The name a copy's prompt starts from: "‹name› (copy)", or empty.
    pub copy_name_seed: String,
    /// A copy this Save writes (a built-in's, or "Save as new…") is made the
    /// active profile. `false` while the pick lock holds (a shot, or a guided
    /// brew here): the copy is saved, and the message offers "Load now".
    pub activate_copy: bool,
    /// The lock's note when it holds the copy back, for the message.
    pub copy_load_note: Option<String>,
    /// The Save button's label, naming where it writes (#662): "Save to
    /// ‹profile›" for a custom profile updated in place, "Save copy…" for a
    /// built-in (it asks for a name), else "Save" (the grind alone, or
    /// nothing to write). "Save to ‹recipe›" for an armed one.
    pub label: String,
    /// The armed recipe Save writes, instead of a profile: in place, or as a
    /// copy under the name asked for ([`QuickSaveRecipe::copy`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe: Option<QuickSaveRecipe>,
    /// "Save to profile instead…" is offered: the dials would go to the
    /// recipe. Absent is `false`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offers_save_to_profile: Option<bool>,
}

/// What a copy saved from an unfinished drink says after "Saved ‹name›".
pub(crate) const COPY_KEEPS_RUN: &str = "This drink goes on as it was";

/// The Quick Controls Save plan (REVIEW-CORE M2): see the module docs.
#[must_use]
pub fn quick_save_plan(input: &QuickSaveInput) -> QuickSavePlan {
    let view = brew_grind_view(&BrewGrindInput {
        bag: input.bag.clone(),
        grinder: input.grinder.clone(),
        brew_grind: input.brew_grind.clone(),
        family: None,
    });
    let profile = input
        .profile
        .as_ref()
        .filter(|p| p.kind != QuickSaveProfileKind::None);
    let profile_kind = profile.map_or(QuickSaveProfileKind::None, |p| p.kind);
    let recipe_changed = profile.is_some() && !input.recipe_overrides.is_empty();
    let recipe = input
        .recipe
        .as_ref()
        .filter(|r| r.recipe_only == Some(true) || input.to_profile != Some(true));
    let writes_recipe = recipe_changed && recipe.is_none();
    // Brew's grind as it stands, when only the grinder's settings differ
    // from the row's: Save writes them with it (#1099 review).
    let grind = view.save_grind.or_else(|| {
        let value = view.value.as_deref()?;
        let bag = input.bag.as_ref()?;
        let settings = input.grinder_settings.as_ref()?;
        save_bag_grind_with_settings(bag, input.grinder.as_ref(), None, value, Some(settings), 0)
            .changed
            .then(|| value.to_owned())
    });
    let armed = recipe.filter(|r| r.changed);
    let enabled = grind.is_some() || writes_recipe || armed.is_some();
    let mut copy_load = save_load_plan(SaveLoadInput {
        origin: SaveOrigin::QuickControls,
        lock: input.lock,
    });
    if armed.is_some_and(|r| r.keep_run == Some(true)) {
        copy_load.load = false;
        copy_load.note = Some(COPY_KEEPS_RUN.to_owned());
    }
    let profile_write = match (writes_recipe, profile_kind) {
        (true, QuickSaveProfileKind::Custom) => QuickSaveProfileWrite::InPlace,
        (true, QuickSaveProfileKind::Builtin) => QuickSaveProfileWrite::Copy,
        _ => QuickSaveProfileWrite::None,
    };
    QuickSavePlan {
        bean_id: input.bag.as_ref().map(|b| b.id.clone()),
        bean_name: input.bag.as_ref().map(|b| b.name.clone()),
        grinder_id: input.grinder.as_ref().map(|g| g.id.clone()),
        grinder_name: input.grinder.as_ref().map(|g| g.name.clone()),
        includes_grind: grind.is_some(),
        grind,
        profile_id: profile.map(|p| p.id.clone()),
        profile_name: profile.map(|p| p.name.clone()),
        profile_kind,
        recipe_changed,
        profile_write,
        writes_recipe,
        enabled,
        needs_name: enabled
            && (profile_write == QuickSaveProfileWrite::Copy || armed.is_some_and(|r| r.copy)),
        offers_save_as_new: enabled && profile_write == QuickSaveProfileWrite::InPlace,
        copy_name_seed: armed
            .filter(|r| r.copy)
            .map(|r| r.name.trim())
            .or(profile.map(|p| p.name.trim()))
            .filter(|n| !n.is_empty())
            .map(|n| format!("{n} (copy)"))
            .unwrap_or_default(),
        activate_copy: copy_load.load,
        copy_load_note: copy_load.note,
        label: match armed.map(|r| (r.copy, r.name.trim())) {
            Some((true, _)) => save_label(QuickSaveProfileWrite::Copy, None),
            Some((false, "")) => "Save to recipe".to_owned(),
            Some((false, name)) => format!("Save to {name}"),
            None => save_label(profile_write, profile.map(|p| p.name.trim())),
        },
        recipe: armed.cloned(),
        offers_save_to_profile: (armed.is_some_and(|r| r.recipe_only != Some(true))
            && recipe_changed)
            .then_some(true),
    }
}

/// [`QuickSavePlan::label`]: where Save writes.
fn save_label(write: QuickSaveProfileWrite, name: Option<&str>) -> String {
    match (write, name.filter(|n| !n.is_empty())) {
        (QuickSaveProfileWrite::InPlace, Some(name)) => format!("Save to {name}"),
        (QuickSaveProfileWrite::InPlace, None) => "Save to profile".to_owned(),
        (QuickSaveProfileWrite::Copy, _) => "Save copy\u{2026}".to_owned(),
        (QuickSaveProfileWrite::None, _) => "Save".to_owned(),
    }
}

/// The grind half of an in-place Save's Undo: the one (bag, grinder) row as
/// it was before the Save and as the Save wrote it.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QuickSaveGrindUndo {
    /// The bag.
    pub bean_id: String,
    /// The row's grinder id ([`crate::NO_GRINDER_ID`] for the "no grinder"
    /// slot).
    pub grinder_id: String,
    /// The row before the Save; `None` = there was none (Undo removes it).
    pub before: Option<BagGrind>,
    /// The row as the Save wrote it.
    pub written: Option<BagGrind>,
    /// The bag had no grinds list before the Save (`grinds: None`, not
    /// migrated): an Undo that leaves no rows puts `None` back, not `[]`
    /// (#488 follow-up 44). `None` (absent on an older Undo record) =
    /// `false`; optional so the generated shell types decode JSON without
    /// it (closing check, PLAN 63).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grinds_were_none: Option<bool>,
    /// The row's grind family ([`crate::grind_family`]); `None` (absent on
    /// an older Undo record) is espresso, Brew's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
}

impl QuickSaveGrindUndo {
    /// The grind half for a Save that turned `before` into `after` for
    /// `grinder_id` in `family` (`None` = espresso).
    #[must_use]
    pub fn of(before: &Bean, after: &Bean, grinder_id: &str, family: Option<&str>) -> Self {
        Self {
            bean_id: after.id.clone(),
            grinder_id: grinder_id.to_owned(),
            before: saved_grind(before, grinder_id, family).cloned(),
            written: saved_grind(after, grinder_id, family).cloned(),
            grinds_were_none: Some(before.grinds.is_none()),
            family: crate::grind_family(family),
        }
    }
}

/// What an in-place Save wrote, for its Undo.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QuickSaveUndo {
    /// The profile updated in place.
    pub profile_id: String,
    /// Its name, for the message.
    pub profile_name: String,
    /// Its stored body as the Save wrote it (the shell's stored JSON): Undo
    /// restores the profile only over this, compared by value.
    #[typeshare(serialized_as = "Json")]
    pub written_profile: serde_json::Value,
    /// The grind the same Save wrote, if it wrote one.
    pub grind: Option<QuickSaveGrindUndo>,
    /// The recipe the Save wrote instead of a profile.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recipe: Option<QuickSaveRecipeUndo>,
}

/// The armed recipe a Save wrote, for its Undo.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QuickSaveRecipeUndo {
    /// Its id.
    pub id: String,
    /// Its name, for the message.
    pub name: String,
    /// The stored recipe before the Save.
    #[typeshare(serialized_as = "Json")]
    pub before: serde_json::Value,
    /// The stored recipe as the Save wrote it: it is put back only over this.
    #[typeshare(serialized_as = "Json")]
    pub written: serde_json::Value,
}

/// What [`quick_save_undo`] reads: the Undo and the state now.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QuickSaveUndoInput {
    /// What the Save wrote.
    pub undo: QuickSaveUndo,
    /// The profile's stored body now (as JSON); `null` = it is gone.
    #[typeshare(serialized_as = "Json")]
    pub now_profile: serde_json::Value,
    /// The bag as stored now; `None` = it is gone.
    pub now_bag: Option<Bean>,
    /// The recipe as stored now; `None` = it is gone, or the Save wrote none.
    #[typeshare(serialized_as = "Option<Json>")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub now_recipe: Option<serde_json::Value>,
}

/// How an Undo came out; the shells word the message.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QuickSaveUndoOutcome {
    /// Everything the Save wrote came back: "Save undone".
    Undone,
    /// The profile came back; the grind changed since and stands.
    ProfileOnly,
    /// The grind came back; the profile changed since and stands: "Grind put
    /// back; “X” changed since, not undone".
    GrindOnly,
    /// Nothing came back: "“X” changed since; not undone".
    NotUndone,
}

/// What an Undo writes.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickSaveUndoPlan {
    /// Store the profile's body from before the Save (the shell kept it).
    pub restore_profile: bool,
    /// The bag to store with the row put back (`updated_at` moved), or `None`
    /// to leave the bag alone.
    pub restore_bean: Option<Bean>,
    /// The recipe to store, as it was before the Save; `None` to leave it.
    #[typeshare(serialized_as = "Option<Json>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_recipe: Option<serde_json::Value>,
    /// How it came out; the recipe counts as the profile does.
    pub outcome: QuickSaveUndoOutcome,
}

/// The recipe as it was before the Save, unless it is gone or was edited
/// since: then the edit stands. A use since is no edit, and is kept.
fn recipe_back(undo: &QuickSaveRecipeUndo, now: &serde_json::Value) -> Option<serde_json::Value> {
    if recipe_dirty(undo.written.clone(), now.clone()) {
        return None;
    }
    let mut back = undo.before.clone();
    if let (Some(back), Some(used)) = (back.as_object_mut(), now.get("lastUsedAt")) {
        back.insert("lastUsedAt".to_owned(), used.clone());
    }
    Some(back)
}

/// The Undo of an in-place Save (REVIEW-CORE M2): each half comes back only
/// while it still holds what the Save wrote. The profile while its stored
/// body equals [`QuickSaveUndo::written_profile`] (by value); the grind
/// while the bag's row for that grinder equals the written row, checked per
/// row, so a save to another grinder's row since doesn't block it. The row
/// goes back in place (or goes, when there was none before); a bag that had
/// no grinds list before the Save gets `None` back when no rows are left.
#[must_use]
pub fn quick_save_undo(input: &QuickSaveUndoInput, now_ms: i64) -> QuickSaveUndoPlan {
    let undo = &input.undo;
    let restore_profile = !input.now_profile.is_null() && input.now_profile == undo.written_profile;
    let restore_bean = undo.grind.as_ref().and_then(|g| {
        let bag = input.now_bag.as_ref().filter(|b| b.id == g.bean_id)?;
        let written = g.written.as_ref()?;
        let family = g.family.as_deref();
        if saved_grind(bag, &g.grinder_id, family) != Some(written) {
            return None;
        }
        let mut out = bag.clone();
        let rows = out.grinds.get_or_insert_with(Vec::new);
        match (
            rows.iter().position(|r| r.is_for(&g.grinder_id, family)),
            &g.before,
        ) {
            (Some(i), Some(before)) => rows[i].clone_from(before),
            (Some(i), None) => {
                rows.remove(i);
            }
            (None, _) => return None,
        }
        // The Save made the list: an Undo that empties it puts back `None`.
        if g.grinds_were_none == Some(true) && rows.is_empty() {
            out.grinds = None;
            out.legacy_grind_pending = None;
        }
        out.updated_at = now_ms.max(bag.updated_at);
        Some(out)
    });
    let restore_recipe = undo
        .recipe
        .as_ref()
        .and_then(|r| recipe_back(r, input.now_recipe.as_ref()?));
    let grind_back = restore_bean.is_some();
    let values_back = restore_profile || restore_recipe.is_some();
    let outcome = match (values_back, undo.grind.is_some(), grind_back) {
        (true, false, _) | (true, true, true) => QuickSaveUndoOutcome::Undone,
        (true, true, false) => QuickSaveUndoOutcome::ProfileOnly,
        (false, _, true) => QuickSaveUndoOutcome::GrindOnly,
        (false, _, false) => QuickSaveUndoOutcome::NotUndone,
    };
    QuickSaveUndoPlan {
        restore_profile,
        restore_bean,
        restore_recipe,
        outcome,
    }
}

fn parse<T: serde::de::DeserializeOwned>(json: &str) -> Result<T, String> {
    serde_json::from_str(json).map_err(|e| e.to_string())
}

fn to_json<T: Serialize>(value: &T) -> Result<String, String> {
    serde_json::to_string(value).map_err(|e| e.to_string())
}

/// JSON-bridged [`quick_save_plan`]: a [`QuickSaveInput`] JSON in, a
/// [`QuickSavePlan`] JSON out.
///
/// # Errors
/// The JSON parse error string on malformed input.
pub fn quick_save_plan_json(input_json: &str) -> Result<String, String> {
    to_json(&quick_save_plan(&parse(input_json)?))
}

/// JSON-bridged [`quick_save_undo`]: a [`QuickSaveUndoInput`] JSON and now
/// in, a [`QuickSaveUndoPlan`] JSON out.
///
/// # Errors
/// The JSON parse error string on malformed input.
pub fn quick_save_undo_json(input_json: &str, now_ms: i64) -> Result<String, String> {
    to_json(&quick_save_undo(&parse(input_json)?, now_ms))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bag_grind::save_bag_grind;
    use serde_json::json;

    const NOW: i64 = 9_000;

    fn grinder(id: &str, name: &str) -> Grinder {
        Grinder {
            id: id.into(),
            name: name.into(),
            ..Grinder::default()
        }
    }

    fn row(id: &str, grind: &str) -> BagGrind {
        BagGrind {
            grinder_id: id.into(),
            grinder_name: id.into(),
            grind: grind.into(),
            starred: false,
            family: None,
            settings: None,
        }
    }

    fn bag(rows: Vec<BagGrind>) -> Bean {
        let mut b = Bean::new("bean:1".into(), "Guji".into(), 100);
        b.grinds = Some(rows);
        b
    }

    fn profile(kind: QuickSaveProfileKind) -> Option<QuickSaveProfile> {
        Some(QuickSaveProfile {
            id: "profile:1".into(),
            name: "Blooming".into(),
            kind,
        })
    }

    fn dialled() -> CupChanges {
        CupChanges {
            dose: Some(19.0),
            ..CupChanges::default()
        }
    }

    fn input(
        brew_grind: Option<&str>,
        profile: Option<QuickSaveProfile>,
        qc: CupChanges,
    ) -> QuickSaveInput {
        QuickSaveInput {
            recipe: None,
            to_profile: None,
            bag: Some(bag(vec![row("grinder:ek", "8")])),
            grinder: Some(grinder("grinder:ek", "EK43")),
            brew_grind: brew_grind.map(str::to_owned),
            profile,
            recipe_overrides: qc,
            lock: BrewPickLockInput::default(),
            grinder_settings: None,
        }
    }

    /// #1099 review: with the grind unchanged, a speed changed on the
    /// grinder alone is still a change Save writes (with Brew's grind); the
    /// same settings as saved are none.
    #[test]
    fn a_settings_only_change_is_saved_with_the_grind() {
        let rpm = |n: u32| GrinderSyncSettings {
            grind_rpm: Some(n),
            ..GrinderSyncSettings::default()
        };
        let mut i = input(Some("8"), None, CupChanges::default());
        i.grinder_settings = Some(rpm(1_200));
        let p = quick_save_plan(&i);
        assert_eq!(p.grind.as_deref(), Some("8"));
        assert!(p.enabled && p.includes_grind);
        // Saved as it says, then the same again is no change.
        let saved = save_bag_grind_with_settings(
            i.bag.as_ref().unwrap(),
            i.grinder.as_ref(),
            None,
            "8",
            i.grinder_settings.as_ref(),
            NOW,
        );
        assert!(saved.changed);
        i.bag = Some(saved.bean);
        let same = quick_save_plan(&i);
        assert_eq!(same.grind, None);
        assert!(!same.enabled);
        // Another speed on the grinder: a change again.
        i.grinder_settings = Some(rpm(1_100));
        assert_eq!(quick_save_plan(&i).grind.as_deref(), Some("8"));
        // No grind on Brew: nothing to save the settings with.
        i.brew_grind = None;
        assert_eq!(quick_save_plan(&i).grind, None);
    }

    /// #611: a copy is made active only with no lock; an in-place update never
    /// changes the active profile, so the lock doesn't touch it.
    #[test]
    fn a_copy_is_activated_only_while_nothing_holds_the_pick() {
        use crate::brew_selection::{LOCK_NOTE_BREW, LOCK_NOTE_SHOT};
        let at = |shot_running, guided_brew_running, kind| {
            quick_save_plan(&QuickSaveInput {
                lock: BrewPickLockInput {
                    shot_running,
                    guided_brew_running,
                },
                ..input(None, profile(kind), dialled())
            })
        };
        let free = at(false, false, QuickSaveProfileKind::Builtin);
        assert_eq!(free.profile_write, QuickSaveProfileWrite::Copy);
        assert!(free.activate_copy);
        assert_eq!(free.copy_load_note, None);

        let shot = at(true, false, QuickSaveProfileKind::Builtin);
        assert_eq!(shot.profile_write, QuickSaveProfileWrite::Copy);
        assert!(shot.enabled && shot.needs_name, "the copy is still saved");
        assert!(!shot.activate_copy);
        assert_eq!(shot.copy_load_note.as_deref(), Some(LOCK_NOTE_SHOT));

        let brew = at(false, true, QuickSaveProfileKind::Builtin);
        assert!(!brew.activate_copy);
        assert_eq!(brew.copy_load_note.as_deref(), Some(LOCK_NOTE_BREW));

        // "Save as new…" on a custom profile writes a copy under the same rule.
        let custom = at(true, false, QuickSaveProfileKind::Custom);
        assert_eq!(custom.profile_write, QuickSaveProfileWrite::InPlace);
        assert!(custom.offers_save_as_new && !custom.activate_copy);
        assert!(at(false, false, QuickSaveProfileKind::Custom).activate_copy);
        // The lock changes nothing else in the plan.
        let unlocked = at(false, false, QuickSaveProfileKind::Builtin);
        assert_eq!(
            QuickSavePlan {
                activate_copy: true,
                copy_load_note: None,
                ..shot
            },
            unlocked
        );
    }

    /// #662 `save_label_names_destination`: the label names where Save writes.
    #[test]
    fn save_label_names_destination() {
        let label =
            |grind: Option<&str>, kind, qc| quick_save_plan(&input(grind, profile(kind), qc)).label;
        assert_eq!(
            label(None, QuickSaveProfileKind::Custom, dialled()),
            "Save to Blooming"
        );
        assert_eq!(
            label(None, QuickSaveProfileKind::Builtin, dialled()),
            "Save copy\u{2026}"
        );
        // The grind alone writes no profile, so it names none.
        assert_eq!(
            label(
                Some("9"),
                QuickSaveProfileKind::Custom,
                CupChanges::default()
            ),
            "Save"
        );
        assert_eq!(
            label(None, QuickSaveProfileKind::Custom, CupChanges::default()),
            "Save"
        );
        let unnamed = quick_save_plan(&input(
            None,
            Some(QuickSaveProfile {
                id: "p".into(),
                name: "  ".into(),
                kind: QuickSaveProfileKind::Custom,
            }),
            dialled(),
        ));
        assert_eq!(unnamed.label, "Save to profile");
    }

    #[test]
    fn grind_only_goes_to_the_bag_with_no_name_prompt() {
        let p = quick_save_plan(&input(
            Some("9"),
            profile(QuickSaveProfileKind::Builtin),
            CupChanges::default(),
        ));
        assert_eq!(p.grind.as_deref(), Some("9"));
        assert!(p.enabled && p.includes_grind);
        assert_eq!(p.profile_write, QuickSaveProfileWrite::None);
        assert!(!p.needs_name && !p.offers_save_as_new && !p.writes_recipe);
        assert_eq!(
            (p.bean_id.as_deref(), p.grinder_name.as_deref()),
            (Some("bean:1"), Some("EK43"))
        );
        // The same grind as saved (as numbers) is no change.
        let same = quick_save_plan(&input(Some("8.0"), None, CupChanges::default()));
        assert_eq!(same.grind, None);
        assert!(!same.enabled, "nothing changed: Save is off");
    }

    #[test]
    fn a_custom_profile_is_updated_in_place_and_a_builtin_copied_under_a_name() {
        let custom = quick_save_plan(&input(
            None,
            profile(QuickSaveProfileKind::Custom),
            dialled(),
        ));
        assert_eq!(custom.profile_write, QuickSaveProfileWrite::InPlace);
        assert!(
            custom.enabled
                && custom.writes_recipe
                && custom.offers_save_as_new
                && !custom.needs_name
        );
        assert!(!custom.includes_grind);
        let builtin = quick_save_plan(&input(
            Some("9"),
            profile(QuickSaveProfileKind::Builtin),
            dialled(),
        ));
        assert_eq!(builtin.profile_write, QuickSaveProfileWrite::Copy);
        assert!(builtin.needs_name && !builtin.offers_save_as_new && builtin.includes_grind);
        assert_eq!(builtin.copy_name_seed, "Blooming (copy)");
    }

    #[test]
    fn with_no_profile_save_saves_the_grind_only() {
        let p = quick_save_plan(&input(Some("9"), None, dialled()));
        assert!(!p.recipe_changed && !p.writes_recipe);
        assert_eq!(p.profile_kind, QuickSaveProfileKind::None);
        assert!(p.enabled && p.includes_grind);
        assert_eq!(p.copy_name_seed, "");
        let none_kind =
            quick_save_plan(&input(None, profile(QuickSaveProfileKind::None), dialled()));
        assert!(!none_kind.enabled, "a profile of kind None is no profile");
        // No bag: no grind to save.
        let mut no_bag = input(Some("9"), None, CupChanges::default());
        no_bag.bag = None;
        assert!(!quick_save_plan(&no_bag).enabled);
    }

    fn undo_after_save(before: &Bean, grinder_id: &str, grind: &str) -> (Bean, QuickSaveUndo) {
        let g = grinder(grinder_id, grinder_id);
        let after = save_bag_grind(before, Some(&g), None, grind, NOW).bean;
        let undo = QuickSaveUndo {
            recipe: None,
            profile_id: "profile:1".into(),
            profile_name: "Blooming".into(),
            written_profile: json!({ "id": "profile:1", "dose": 19 }),
            grind: Some(QuickSaveGrindUndo::of(before, &after, grinder_id, None)),
        };
        (after, undo)
    }

    #[test]
    fn undo_puts_back_each_part_that_still_holds_what_save_wrote() {
        let before = bag(vec![row("grinder:ek", "8")]);
        let (after, undo) = undo_after_save(&before, "grinder:ek", "9");
        let run = |now_profile: serde_json::Value, now_bag: Option<Bean>| {
            quick_save_undo(
                &QuickSaveUndoInput {
                    now_recipe: None,
                    undo: undo.clone(),
                    now_profile,
                    now_bag,
                },
                NOW + 1,
            )
        };
        // Key order doesn't matter: compared by value.
        let all = run(
            json!({ "dose": 19, "id": "profile:1" }),
            Some(after.clone()),
        );
        assert_eq!(all.outcome, QuickSaveUndoOutcome::Undone);
        assert!(all.restore_profile);
        let back = all.restore_bean.unwrap();
        assert_eq!(back.grinds, before.grinds);
        assert_eq!(back.updated_at, NOW + 1);
        // A rename since: the profile stands, the grind comes back.
        let renamed = run(
            json!({ "id": "profile:1", "dose": 19, "name": "Mine" }),
            Some(after.clone()),
        );
        assert_eq!(renamed.outcome, QuickSaveUndoOutcome::GrindOnly);
        assert!(!renamed.restore_profile && renamed.restore_bean.is_some());
        // A new grind since on that row: it stands.
        let regrind = save_bag_grind(
            &after,
            Some(&grinder("grinder:ek", "EK43")),
            None,
            "10",
            NOW,
        )
        .bean;
        let p = run(
            json!({ "id": "profile:1", "dose": 19 }),
            Some(regrind.clone()),
        );
        assert_eq!(p.outcome, QuickSaveUndoOutcome::ProfileOnly);
        assert!(p.restore_bean.is_none());
        assert_eq!(
            run(json!(null), Some(regrind)).outcome,
            QuickSaveUndoOutcome::NotUndone
        );
        assert_eq!(
            run(json!(null), None).outcome,
            QuickSaveUndoOutcome::NotUndone
        );
    }

    #[test]
    fn a_save_to_another_grinders_row_since_does_not_block_the_grind_undo() {
        // REVIEW-CORE M2: web compared the whole list, Android the row.
        let before = bag(vec![row("grinder:ek", "8")]);
        let (after, undo) = undo_after_save(&before, "grinder:ek", "9");
        let auto = save_bag_grind(
            &after,
            Some(&grinder("grinder:c40", "C40")),
            None,
            "22",
            NOW,
        )
        .bean;
        let plan = quick_save_undo(
            &QuickSaveUndoInput {
                now_recipe: None,
                undo,
                now_profile: json!("changed"),
                now_bag: Some(auto),
            },
            NOW,
        );
        assert_eq!(plan.outcome, QuickSaveUndoOutcome::GrindOnly);
        assert_eq!(
            plan.restore_bean.unwrap().grinds.unwrap(),
            vec![
                row("grinder:ek", "8"),
                BagGrind {
                    grinder_name: "C40".into(),
                    ..row("grinder:c40", "22")
                }
            ]
        );
    }

    #[test]
    fn undo_removes_a_row_the_save_added_and_ignores_another_bag() {
        let before = bag(Vec::new());
        let (after, undo) = undo_after_save(&before, "grinder:ek", "9");
        let plan = quick_save_undo(
            &QuickSaveUndoInput {
                now_recipe: None,
                undo: undo.clone(),
                now_profile: undo.written_profile.clone(),
                now_bag: Some(after.clone()),
            },
            NOW,
        );
        assert_eq!(plan.restore_bean.unwrap().grinds, Some(Vec::new()));
        let mut other = after;
        other.id = "bean:2".into();
        let plan = quick_save_undo(
            &QuickSaveUndoInput {
                now_recipe: None,
                undo,
                now_profile: json!(null),
                now_bag: Some(other),
            },
            NOW,
        );
        assert!(plan.restore_bean.is_none());
    }

    /// recipes-unified §3.5: the Undo of Brew's Save puts back the espresso
    /// row only; a V60 row on the same grinder stays as it is.
    #[test]
    fn undo_touches_only_the_espresso_row() {
        let v60 = BagGrind {
            family: Some("pourover".into()),
            ..row("grinder:ek", "22")
        };
        let before = bag(vec![v60.clone()]);
        let (after, undo) = undo_after_save(&before, "grinder:ek", "9");
        assert_eq!(after.grinds.as_ref().unwrap().len(), 2);
        let plan = quick_save_undo(
            &QuickSaveUndoInput {
                now_recipe: None,
                undo: undo.clone(),
                now_profile: undo.written_profile.clone(),
                now_bag: Some(after),
            },
            NOW,
        );
        assert_eq!(plan.restore_bean.unwrap().grinds, Some(vec![v60]));
    }

    /// #488 follow-up 44: a bag whose grinds were `None` gets `None` back.
    #[test]
    fn undo_puts_back_no_grinds_list_when_the_bag_had_none() {
        let mut before = bag(Vec::new());
        before.grinds = None;
        before.grinder_setting = "14".to_owned();
        let (after, undo) = undo_after_save(&before, "grinder:ek", "9");
        // The old grind waits to be folded in (save-boundaries follow-up 60).
        assert_eq!(after.legacy_grind_pending, Some(true));
        let grind = undo.grind.clone().unwrap();
        assert_eq!(grind.grinds_were_none, Some(true));
        let run = |now_bag: Bean| {
            quick_save_undo(
                &QuickSaveUndoInput {
                    now_recipe: None,
                    undo: undo.clone(),
                    now_profile: json!(null),
                    now_bag: Some(now_bag),
                },
                NOW,
            )
        };
        let back = run(after.clone()).restore_bean.unwrap();
        assert_eq!(back.grinds, None);
        assert_eq!(
            back.legacy_grind_pending, None,
            "exactly as before the Save"
        );
        // A row for another grinder added since stays, so the list does too.
        let auto = save_bag_grind(
            &after,
            Some(&grinder("grinder:c40", "C40")),
            None,
            "22",
            NOW,
        )
        .bean;
        let kept_bag = run(auto).restore_bean.unwrap();
        assert_eq!(kept_bag.legacy_grind_pending, Some(true), "still waiting");
        let kept = kept_bag.grinds.unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].grinder_id, "grinder:c40");
        // On the wire; an older record without it reads as false.
        let wire = serde_json::to_value(&grind).unwrap();
        assert_eq!(wire["grindsWereNone"], true);
        let old: QuickSaveGrindUndo =
            serde_json::from_value(json!({ "beanId": "bean:1", "grinderId": "g" })).unwrap();
        assert_eq!(old.grinds_were_none, None, "absent: read as false");
        let migrated = QuickSaveGrindUndo::of(&bag(Vec::new()), &after, "grinder:ek", None);
        assert_eq!(
            migrated.grinds_were_none,
            Some(false),
            "a bag with a list, even empty"
        );
    }

    fn armed(changed: bool) -> QuickSaveRecipe {
        QuickSaveRecipe {
            id: "recipe:1".into(),
            name: "Example drink".into(),
            changed,
            ..QuickSaveRecipe::default()
        }
    }

    /// settings-layering §2.9: one Save, to the armed recipe, and the profile
    /// only when asked for.
    #[test]
    fn an_armed_recipe_takes_the_save_and_the_profile_only_when_asked() {
        for kind in [QuickSaveProfileKind::Custom, QuickSaveProfileKind::Builtin] {
            let mut i = input(Some("9"), profile(kind), dialled());
            i.recipe = Some(armed(true));
            let plan = quick_save_plan(&i);
            assert_eq!(plan.label, "Save to Example drink");
            assert_eq!(plan.recipe, i.recipe);
            assert_eq!(plan.profile_write, QuickSaveProfileWrite::None);
            assert!(!plan.needs_name && !plan.offers_save_as_new && !plan.writes_recipe);
            assert!(plan.enabled && plan.includes_grind, "the grind goes too");
            assert_eq!(plan.offers_save_to_profile, Some(true));
            i.to_profile = Some(true);
            let instead = quick_save_plan(&i);
            i.recipe = None;
            i.to_profile = None;
            assert_eq!(instead, quick_save_plan(&i), "as with none armed");
            // A built-in drink's is a copy, or nothing: never the profile (#1488).
            for (changed, to_profile) in [
                (true, None),
                (true, Some(true)),
                (false, None),
                (false, Some(true)),
            ] {
                i.recipe = Some(QuickSaveRecipe {
                    copy: true,
                    recipe_only: Some(true),
                    ..armed(changed)
                });
                i.to_profile = to_profile;
                let plan = quick_save_plan(&i);
                assert!(!plan.writes_recipe && plan.offers_save_to_profile.is_none());
                assert_eq!(plan.profile_write, QuickSaveProfileWrite::None);
                assert_eq!((plan.needs_name, plan.recipe.is_some()), (changed, changed));
            }
        }
        // Milk alone: a profile has no place for it.
        let mut i = input(
            Some("8"),
            profile(QuickSaveProfileKind::Custom),
            CupChanges::default(),
        );
        i.recipe = Some(armed(true));
        let plan = quick_save_plan(&i);
        assert!(plan.enabled && plan.offers_save_to_profile.is_none());
        // The recipe has the values already: off, and never the profile.
        let mut i = input(Some("8"), profile(QuickSaveProfileKind::Custom), dialled());
        i.recipe = Some(armed(false));
        let plan = quick_save_plan(&i);
        assert!(!plan.enabled && plan.recipe.is_none());
        assert_eq!(plan.profile_write, QuickSaveProfileWrite::None);
        assert_eq!(plan.label, "Save");
    }

    #[test]
    fn a_recipe_edited_since_is_never_put_back() {
        let stored = |name: &str, updated: u64, used: u64| {
            json!({"v": 1, "id": "recipe:1", "name": name, "steps": [],
                   "createdAt": 1, "updatedAt": updated, "lastUsedAt": used})
        };
        let undo = QuickSaveUndo {
            recipe: Some(QuickSaveRecipeUndo {
                id: "recipe:1".into(),
                name: "Example drink".into(),
                before: stored("before", 1, 1),
                written: stored("written", 2, 1),
            }),
            ..QuickSaveUndo::default()
        };
        let run = |now| {
            let input = QuickSaveUndoInput {
                undo: undo.clone(),
                now_recipe: now,
                ..QuickSaveUndoInput::default()
            };
            quick_save_undo(&input, NOW)
        };
        // Made since, which is no edit: that is kept.
        let back = run(Some(stored("written", 3, 7)));
        assert_eq!(back.outcome, QuickSaveUndoOutcome::Undone);
        assert_eq!(back.restore_recipe, Some(stored("before", 1, 7)));
        assert!(!back.restore_profile);
        for now in [Some(stored("edited", 3, 1)), None] {
            let refused = run(now);
            assert_eq!(refused.outcome, QuickSaveUndoOutcome::NotUndone);
            assert_eq!(refused.restore_recipe, None);
        }
    }

    #[test]
    fn the_bridges_round_trip() {
        let inp = serde_json::to_string(&input(
            Some("9"),
            profile(QuickSaveProfileKind::Custom),
            dialled(),
        ))
        .unwrap();
        let plan: QuickSavePlan =
            serde_json::from_str(&quick_save_plan_json(&inp).unwrap()).unwrap();
        assert_eq!(plan.profile_write, QuickSaveProfileWrite::InPlace);
        let s = quick_save_plan_json(
            r#"{"profile":{"id":"p","name":"P","kind":"builtin"},"recipeOverrides":{"yield":40}}"#,
        )
        .unwrap();
        assert!(s.contains(r#""profileWrite":"copy""#), "{s}");
        let undo = quick_save_undo_json(
            r#"{"undo":{"profileId":"p","writtenProfile":{"a":1}},"nowProfile":{"a":1}}"#,
            NOW,
        )
        .unwrap();
        assert!(undo.contains(r#""outcome":"undone""#), "{undo}");
        assert!(quick_save_plan_json("nope").is_err());
    }
}
