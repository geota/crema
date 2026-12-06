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

use crate::recipe_store::recipe_store_load_json;

/// Every function [`recipe_call`] answers.
pub const RECIPE_CALL_FNS: &[&str] = &["recipe_store_load"];

/// Call the recipe function `fn_name` with a JSON input; its JSON output.
///
/// # Errors
/// An unknown `fn_name`, or the function's own error (malformed input).
pub fn recipe_call(fn_name: &str, input_json: &str) -> Result<String, String> {
    match fn_name {
        "recipe_store_load" => recipe_store_load_json(input_json),
        _ => Err(format!("recipe_call: no function `{fn_name}`")),
    }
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
