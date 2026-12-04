//! The shared conformance suite (#652), Rust's runner.
//!
//! A rule both shells need lives in the core, and its answers are pinned once
//! in `tests/fixtures/conformance/<fn>.json`:
//! `{ "fn": "<name>", "cases": [{ "name", "input", "expected" }] }`. This test,
//! Android's `ConformanceTest.kt` (over the UniFFI bindings) and web's
//! `conformance.vitest.ts` (over the wasm bundle) replay every file, so a
//! vector can't pass on one shell while the other lacks the function:
//!
//! - every runner fails on a file whose `fn` it doesn't dispatch, naming the
//!   file and the function;
//! - every runner fails on an empty folder or a file with no cases, so a
//!   moved folder can't skip the suite;
//! - cases compare whole JSON values (field order aside, numbers exactly).
//!
//! The dispatch only passes JSON to the core's `*_json` bridge and back,
//! the same call each shell makes.
//!
//! The list views (#605: `bean_list_view`, `roaster_list_view`,
//! `list_sort_keys`) live in the same folder.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

/// The vector folders under `tests/fixtures/`, each replayed in full.
const FOLDERS: &[&str] = &["conformance"];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct VectorFile {
    #[serde(rename = "fn")]
    func: String,
    cases: Vec<Case>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    name: String,
    input: Value,
    expected: Value,
}

/// A core `*_json` bridge: JSON in, JSON out.
type Bridge = fn(&str) -> Result<String, String>;

/// The core's JSON bridge for `func`, or `None` when it isn't wired.
fn dispatch(func: &str) -> Option<Bridge> {
    Some(match func {
        "save_load_plan" => de1_domain::save_load_plan_json,
        "profile_load_verdict" => de1_domain::profile_load_verdict_json,
        "quick_save_plan" => de1_domain::quick_save_plan_json,
        "dial_in_from_shot" => de1_domain::dial_in_from_shot_json,
        "can_push_shots" => de1_domain::can_push_shots_json,
        "can_delete_remote" => de1_domain::can_delete_remote_json,
        "record_deleted_shots" => de1_domain::record_deleted_shots_json,
        "backup_reminder_due" => de1_domain::backup_reminder_due_json,
        "auto_backup_due" => de1_domain::auto_backup_due_json,
        "profile_library_view" => de1_domain::profile_library_view_json,
        "rank_for_picker" => de1_domain::rank_for_picker_json,
        "archive_read_plan" => de1_domain::archive_read_plan_json,
        "library_archive_import" => de1_domain::library_archive_import_json,
        "bc_archive_import" => de1_domain::bc_archive_import_json,
        "imported_shot_plan" => de1_domain::imported_shot_plan_json,
        "archive_photo_binds" => de1_domain::archive_photo_binds_json,
        "bag_prompt_shows" => de1_domain::bag_prompt_shows_json,
        "bean_list_view" => de1_domain::bean_list_view_json,
        "roaster_list_view" => de1_domain::roaster_list_view_json,
        "list_sort_keys" => de1_domain::list_sort_keys_json,
        "holds_screen" => de1_domain::holds_screen_json,
        "start_policy" => de1_domain::start_policy_json,
        "press_prompt" => de1_domain::press_prompt_json,
        _ => return None,
    })
}

/// Replay every vector file in `dir` through `dispatch`. `Ok` is the number of
/// cases run; `Err` lists every failure, each naming its file.
fn replay(dir: &Path, dispatch: impl Fn(&str) -> Option<Bridge>) -> Result<usize, String> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<Result<_, _>>()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    files.retain(|p| p.extension().is_some_and(|x| x == "json"));
    files.sort();
    if files.is_empty() {
        return Err(format!("{}: no vector files", dir.display()));
    }
    let mut failures = Vec::new();
    let mut ran = 0;
    for path in &files {
        let file = path.display();
        let text = fs::read_to_string(path).map_err(|e| format!("{file}: {e}"))?;
        let vectors: VectorFile =
            serde_json::from_str(&text).map_err(|e| format!("{file}: not a vector file: {e}"))?;
        let Some(call) = dispatch(&vectors.func) else {
            failures.push(format!("{file}: fn `{}` is not dispatched", vectors.func));
            continue;
        };
        if vectors.cases.is_empty() {
            failures.push(format!("{file}: no cases"));
            continue;
        }
        for case in &vectors.cases {
            ran += 1;
            let got = call(&case.input.to_string())
                .map_err(|e| format!("error: {e}"))
                .and_then(|out| {
                    serde_json::from_str::<Value>(&out).map_err(|e| format!("bad output: {e}"))
                });
            match got {
                Ok(got) if got == case.expected => {}
                Ok(got) => failures.push(format!(
                    "{file}: {} / {}:\n  expected {}\n  got      {got}",
                    vectors.func, case.name, case.expected
                )),
                Err(e) => failures.push(format!("{file}: {} / {}: {e}", vectors.func, case.name)),
            }
        }
    }
    if failures.is_empty() {
        Ok(ran)
    } else {
        Err(failures.join("\n"))
    }
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

#[test]
fn conformance_suite_replays_every_file() {
    for folder in FOLDERS {
        let ran = replay(&fixtures().join(folder), dispatch).unwrap_or_else(|e| panic!("{e}"));
        assert!(ran > 0, "{folder}: no cases ran");
    }
}

/// A scratch folder under the target dir, emptied first.
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn runner_rejects_unknown_fn() {
    let dir = scratch("conformance-unknown-fn");
    fs::write(
        dir.join("no_such_fn.json"),
        r#"{"fn":"no_such_fn","cases":[{"name":"x","input":{},"expected":{}}]}"#,
    )
    .unwrap();
    let err = replay(&dir, dispatch).unwrap_err();
    assert!(
        err.contains("no_such_fn.json") && err.contains("`no_such_fn` is not dispatched"),
        "{err}"
    );
}

#[test]
fn runner_rejects_a_dispatch_entry_that_went_missing() {
    // Every real file, with one entry dropped from the map: the suite names it.
    let without_quick_save = |f: &str| {
        if f == "quick_save_plan" {
            None
        } else {
            dispatch(f)
        }
    };
    let err = replay(&fixtures().join("conformance"), without_quick_save).unwrap_err();
    assert!(
        err.contains("quick_save_plan.json") && err.contains("`quick_save_plan` is not dispatched"),
        "{err}"
    );
}

#[test]
fn runner_rejects_empty_folder() {
    let dir = scratch("conformance-empty");
    let err = replay(&dir, dispatch).unwrap_err();
    assert!(err.contains("no vector files"), "{err}");
    assert!(replay(&dir.join("missing"), dispatch).is_err());
}

#[test]
fn runner_rejects_a_file_with_no_cases() {
    let dir = scratch("conformance-no-cases");
    fs::write(
        dir.join("save_load_plan.json"),
        r#"{"fn":"save_load_plan","cases":[]}"#,
    )
    .unwrap();
    let err = replay(&dir, dispatch).unwrap_err();
    assert!(
        err.contains("save_load_plan.json") && err.contains("no cases"),
        "{err}"
    );
}

#[test]
fn runner_reports_a_wrong_answer() {
    let dir = scratch("conformance-wrong");
    fs::write(
        dir.join("profile_load_verdict.json"),
        r#"{"fn":"profile_load_verdict","cases":[{"name":"shot","input":{"lock":{"shotRunning":true,"guidedBrewRunning":false}},"expected":{"load":true,"message":null}}]}"#,
    )
    .unwrap();
    let err = replay(&dir, dispatch).unwrap_err();
    assert!(
        err.contains("profile_load_verdict / shot") && err.contains("expected"),
        "{err}"
    );
}
