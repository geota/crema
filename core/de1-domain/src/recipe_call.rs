//! One JSON dispatcher for the recipe functions (`recipes-unified.md` §11,
//! §12; Core B.3).
//!
//! The recipe surface is large, and each function wrapped twice (wasm and
//! UniFFI) is a function one shell can miss. So the shells reach every pure
//! recipe function through one call per bridge, `recipe_call(fn, input)`,
//! and the core lists what it answers in [`recipe_call_fns`]. The
//! conformance runners send each vector file whose `fn` is in that list
//! through `recipe_call`, so a vector can't pass on one shell while the
//! function is missing on the other.
//!
//! # Adding a function
//!
//! Add its arm to [`recipe_call`] and its name to [`RECIPE_CALL_FNS`] (a test
//! checks the two agree), and a vector file
//! `tests/fixtures/conformance/<fn>.json`. No bridge or runner changes.

use crate::mirror_run::{is_own_run_json, mirror_run_record_json, mirror_shot_ref_json};
use crate::recipe_edit::{recipe_dirty_json, recipe_edit_json, recipe_editor_view_json};
use crate::recipe_grinder::recipe_grinder_apply_json;
use crate::recipe_icon::{recipe_icon_choices_json, recipe_icon_json};
use crate::recipe_import::{
    recipe_file_limits_json, recipe_import_apply_json, recipe_import_preview_json,
};
use crate::recipe_lists::{
    recipe_library_view_json, recipe_menu_json, recipe_next_pin_rank_json, recipe_picker_view_json,
};
use crate::recipe_outside::recipe_share_formats_json;
use crate::recipe_relay::recipe_relay_read_json;
use crate::recipe_save::{recipe_from_plan_json, save_as_recipe_plan_json};
use crate::recipe_share::recipe_export_plan_json;

use crate::recipe_legacy::{
    recipe_from_legacy_json, recipe_legacy_views_json, recipe_row_copy_json, recipe_row_set_json,
};
use crate::recipe_rules::{resolve_steps_json, step_end_json};
use crate::recipe_store::recipe_store_load_json;
use crate::recipe_templates::{
    recipe_from_template_json, recipe_templates_json, steam_step_options_json,
};
use crate::recipe_update::{apply_recipe_update_json, recipe_update_diff_json};
use crate::recipe_validate::validate_recipe_json;
use crate::recipe_view::{recipe_armed_view_json, recipe_doc_summary_json};

/// Every function [`recipe_call`] answers.
///
/// `resolve_steps` and `step_end` are core-internal (§12): the shells read
/// their answers in views. They are listed so their conformance vectors run
/// on every bridge.
pub const RECIPE_CALL_FNS: &[&str] = &[
    "recipe_store_load",
    "recipe_legacy_views",
    "recipe_from_legacy",
    "recipe_row_set",
    "recipe_row_copy",
    "recipe_edit",
    "recipe_editor_view",
    "recipe_dirty",
    "recipe_file_limits",
    "recipe_import_preview",
    "recipe_import_apply",
    "recipe_grinder_apply",
    "recipe_summary",
    "recipe_icon",
    "recipe_icon_choices",
    "recipe_armed_view",
    "validate_recipe",
    "builtin_recipes",
    "builtin_drinks",
    "shot_profile_ids",
    "recipe_templates",
    "steam_step_options",
    "recipe_from_template",
    "resolve_steps",
    "settle_recipe_shot",
    "step_end",
    "legacy_run_view",
    "recipe_library_view",
    "recipe_picker_view",
    "recipe_menu",
    "recipe_next_pin_rank",
    "recipe_relay_read",
    "is_own_run",
    "mirror_shot_ref",
    "mirror_run_record",
    "save_as_recipe_plan",
    "recipe_from_plan",
    "recipe_export_plan",
    "recipe_share_formats",
    "recipe_update_diff",
    "apply_recipe_update",
    "run_detail_view",
    "run_row_views",
];

/// Call the recipe function `fn_name` with a JSON input; its JSON output.
///
/// # Errors
/// An unknown `fn_name`, or the function's own error (malformed input).
pub fn recipe_call(fn_name: &str, input_json: &str) -> Result<String, String> {
    match fn_name {
        "recipe_store_load" => recipe_store_load_json(input_json),
        "recipe_legacy_views" => recipe_legacy_views_json(input_json),
        "recipe_from_legacy" => recipe_from_legacy_json(input_json),
        "recipe_row_set" => recipe_row_set_json(input_json),
        "recipe_row_copy" => recipe_row_copy_json(input_json),
        "recipe_edit" => recipe_edit_json(input_json),
        "recipe_editor_view" => recipe_editor_view_json(input_json),
        "recipe_dirty" => recipe_dirty_json(input_json),
        "recipe_file_limits" => no_input(input_json, recipe_file_limits_json),
        "recipe_import_preview" => recipe_import_preview_json(input_json),
        "recipe_import_apply" => recipe_import_apply_json(input_json),
        "recipe_grinder_apply" => recipe_grinder_apply_json(input_json),

        "recipe_summary" => recipe_doc_summary_json(input_json),
        "recipe_icon" => recipe_icon_json(input_json),
        "recipe_armed_view" => recipe_armed_view_json(input_json),
        "validate_recipe" => validate_recipe_json(input_json),
        // No input: the core's own files.
        "recipe_icon_choices" => no_input(input_json, recipe_icon_choices_json),
        "builtin_recipes" => no_input(input_json, crate::builtin_recipes_json),
        "builtin_drinks" => crate::builtin_drinks_json(input_json),
        "shot_profile_ids" => crate::shot_profile_ids_json(input_json),
        "recipe_templates" => no_input(input_json, recipe_templates_json),
        "steam_step_options" => no_input(input_json, steam_step_options_json),
        "recipe_from_template" => recipe_from_template_json(input_json),
        "resolve_steps" => resolve_steps_json(input_json),
        "settle_recipe_shot" => crate::recipe_shot_cup::settle_recipe_shot_json(input_json),
        "step_end" => step_end_json(input_json),
        "legacy_run_view" => crate::legacy_run_view_json(input_json),
        "recipe_library_view" => recipe_library_view_json(input_json),
        "recipe_picker_view" => recipe_picker_view_json(input_json),
        "recipe_menu" => recipe_menu_json(input_json),
        "recipe_next_pin_rank" => recipe_next_pin_rank_json(input_json),
        "recipe_relay_read" => recipe_relay_read_json(input_json),
        "is_own_run" => is_own_run_json(input_json),
        "mirror_shot_ref" => mirror_shot_ref_json(input_json),
        "mirror_run_record" => mirror_run_record_json(input_json),
        "save_as_recipe_plan" => save_as_recipe_plan_json(input_json),
        "recipe_from_plan" => recipe_from_plan_json(input_json),
        "recipe_export_plan" => recipe_export_plan_json(input_json),
        "recipe_share_formats" => recipe_share_formats_json(input_json),
        "recipe_update_diff" => recipe_update_diff_json(input_json),
        "apply_recipe_update" => apply_recipe_update_json(input_json),
        "run_detail_view" => crate::run_detail_view_json(input_json),
        "run_row_views" => crate::run_row_views_json(input_json),
        _ => Err(format!("recipe_call: no function `{fn_name}`")),
    }
}

/// A function that takes nothing: any JSON input (`{}` or `null`).
fn no_input(input_json: &str, f: fn() -> String) -> Result<String, String> {
    serde_json::from_str::<serde_json::Value>(input_json).map_err(|e| e.to_string())?;
    Ok(f())
}

/// The functions [`recipe_call`] answers, as a JSON list of names.
#[must_use]
pub fn recipe_call_fns() -> Vec<String> {
    RECIPE_CALL_FNS.iter().map(|&f| f.to_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_fn_is_answered_and_nothing_else() {
        for f in RECIPE_CALL_FNS {
            let err = recipe_call(f, "not json").unwrap_err();
            assert!(!err.contains("no function"), "{f}: {err}");
        }
        assert!(
            recipe_call("nope", "{}")
                .unwrap_err()
                .contains("no function `nope`")
        );
    }
}
