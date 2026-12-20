//! Pure history operations for closed runs (§4.3–4.5). The store supplies the
//! current records from inside its transaction. Mutate only owned JSON keys:
//! a shot roundtrip through StoredShot would discard fields this build doesn't
//! know, and even a readable run can contain opaque parts.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::brew::StageMark;
use crate::run_record::{
    MeasurementEntry, PartDetail, PartStatus, RunPart, RunRecord, RunRef, RunStatus,
};

/// Read-only legacy detail; no synthetic run id or invented measurements.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyRunView {
    pub recipe_name: String,
    pub stage_marks: Vec<StageMark>,
}

/// Read only the snapshot fields used by the legacy view. No shot decode,
/// sample allocation or id minting is required.
///
/// # Errors
/// A malformed stage-mark list.
pub fn legacy_run_view(row: &Value) -> Result<Option<LegacyRunView>, String> {
    if row.get("run").is_some_and(|v| !v.is_null())
        || row.get("runOnly").and_then(Value::as_bool) == Some(true)
    {
        return Ok(None);
    }
    let Some(name) = row
        .get("recipeName")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
    else {
        return Ok(None);
    };
    let stage_marks = match row.pointer("/brewSeries/stageMarks") {
        None | Some(Value::Null) => Vec::new(),
        Some(v) => serde_json::from_value(v.clone()).map_err(|e| e.to_string())?,
    };
    Ok(Some(LegacyRunView {
        recipe_name: name.to_owned(),
        stage_marks,
    }))
}

/// # Errors
/// Malformed input or an unreadable shot row.
pub fn legacy_run_view_json(input: &str) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Input {
        row: Value,
    }
    let input: Input = serde_json::from_str(input).map_err(|e| e.to_string())?;
    serde_json::to_string(&legacy_run_view(&input.row)?).map_err(|e| e.to_string())
}

fn closed_record(record: &Value) -> Result<RunRecord, String> {
    let run = RunRecord::from_value(record.clone()).map_err(|e| e.to_string())?;
    if run.id.trim().is_empty() || !matches!(run.status, RunStatus::Complete | RunStatus::Partial) {
        return Err("This run cannot be edited".into());
    }
    Ok(run)
}

fn bumped(run: &RunRecord, now_ms: i64) -> Result<i64, String> {
    run.updated_at
        .checked_add(1)
        .map(|t| t.max(now_ms))
        .ok_or_else(|| "Run timestamp overflow".into())
}

/// Look up a uniquely named part, counting unknown parts too. An unknown part
/// with the same step id is an ambiguous owner, not one we can ignore.
fn part_index(value: &Value, step_id: &str) -> Result<usize, String> {
    if step_id.trim().is_empty() {
        return Err("Missing step id".into());
    }
    let parts = value
        .get("parts")
        .and_then(Value::as_array)
        .ok_or("Missing run parts")?;
    let mut matches = parts
        .iter()
        .enumerate()
        .filter(|(_, p)| p.get("stepId").and_then(Value::as_str) == Some(step_id));
    let (i, _) = matches.next().ok_or("Step isn't in this run")?;
    if matches.next().is_some() {
        return Err("Ambiguous step in this run".into());
    }
    Ok(i)
}

/// Outputs of a successful detach, or of its undo. Apply both in one store transaction.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DetachRunShot {
    pub shot: Value,
    pub run: Value,
}

/// Removes only a shot with a unique positive reverse link. Preserve its
/// samples, metadata, bag debit and every unrelated run part. Never fabricate
/// a link for a run-only or hand-brew row.
///
/// # Errors
/// An unreadable record, inconsistent ownership, or uneditable row/part.
pub fn detach_run_shot(
    mut shot: Value,
    mut record: Value,
    now_ms: i64,
) -> Result<DetachRunShot, String> {
    let run = closed_record(&record)?;
    if shot.get("runOnly").and_then(Value::as_bool) == Some(true)
        || shot.get("brewMethod").and_then(Value::as_str).is_some()
    {
        return Err("This row cannot be detached as a shot".into());
    }
    let shot_id = shot
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or("Missing shot id")?;
    let link = shot
        .get("run")
        .and_then(RunRef::from_value)
        .ok_or("Shot has no run link")?;
    if link.run_id != run.id {
        return Err("Shot belongs to another run".into());
    }
    let i = part_index(&record, &link.step_id)?;
    if !matches!(&run.parts[i], RunPart::Known(p) if matches!(&p.detail, PartDetail::Shot { shot_id: Some(id), .. } if id == shot_id))
    {
        return Err("Run no longer owns this shot".into());
    }
    // The reverse link must also be unique across all (including unknown)
    // parts. A corrupted or partial redo must never clear a different shot.
    let count = record["parts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p.get("shotId").and_then(Value::as_str) == Some(shot_id))
        .count();
    if count != 1 {
        return Err("Shot has ambiguous run links".into());
    }
    if shot
        .get("recipeName")
        .and_then(Value::as_str)
        .is_some_and(|name| name != run.recipe_name)
    {
        return Err("Shot has a different recipe name".into());
    }
    // A closed step has at most one explicit detach. Do not overwrite a
    // marker from a conflicting or future record.
    if record["parts"][i]
        .get("detachedShotId")
        .is_some_and(|v| !v.is_null())
    {
        return Err("This step already records a detach".into());
    }
    let detached_id = shot_id.to_owned();
    let updated = bumped(&run, now_ms)?;
    // How the run ended before the first shot was taken out of it.
    let status = detached_parts(&record)
        .find_map(|p| p.pointer("/detachedFrom/runStatus").cloned())
        .unwrap_or_else(|| record["status"].clone());
    let steps = steps_as_run(&record);
    let row = shot.as_object_mut().ok_or("Shot isn't an object")?;
    let mut from = json!({
        "run": row.remove("run"),
        "status": record["parts"][i]["status"],
        "runStatus": status,
        "steps": steps,
        "endReason": record["endReason"],
        "endedAt": record["endedAt"],
    });
    // A row with no name key and one with a null are told apart.
    if let Some(name) = row.remove("recipeName") {
        from["recipeName"] = name;
    }
    record["parts"][i]["detachedFrom"] = from;
    record["parts"][i]["shotId"] = Value::Null;
    record["parts"][i]["detachedShotId"] = json!(detached_id);
    record["parts"][i]["status"] = json!("notRun");
    record["status"] = json!("partial");
    record["updatedAt"] = json!(updated);
    Ok(DetachRunShot { shot, run: record })
}

/// The parts whose shot was taken out of the run.
fn detached_parts(record: &Value) -> impl Iterator<Item = &Value> {
    record["parts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p.get("detachedShotId").is_some_and(|v| !v.is_null()))
}

/// The run's steps in order, each as it went before any shot was taken out:
/// taking another shot out, or putting it back, doesn't change them.
fn steps_as_run(record: &Value) -> Value {
    record["parts"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| {
            let status = Some(p)
                .filter(|p| p.get("detachedShotId").is_some_and(|v| !v.is_null()))
                .and_then(|p| p.pointer("/detachedFrom/status"))
                .unwrap_or(&p["status"]);
            json!({"stepId": p["stepId"], "kind": p["kind"], "status": status})
        })
        .collect()
}

/// The way back from [`detach_run_shot`]: the shot is linked again and its
/// part is as it was. Both are changed as they are now, so a note on the
/// shot or a late reading on the run stays. The run ends as it did before
/// once none of its shots is out. A recipe name the shot was given meanwhile
/// stays.
///
/// # Errors
/// A shot that has been given a run since, a part that no longer says it was
/// detached, one that doesn't say what it was (detached by an older build),
/// or a run whose steps or ending aren't what the detach left.
pub fn reattach_run_shot(
    mut shot: Value,
    mut record: Value,
    now_ms: i64,
) -> Result<DetachRunShot, String> {
    let run = closed_record(&record)?;
    if shot.get("runOnly").and_then(Value::as_bool) == Some(true)
        || shot.get("brewMethod").and_then(Value::as_str).is_some()
    {
        return Err("This row cannot be put back as a shot".into());
    }
    if shot.get("run").is_some_and(|v| !v.is_null()) {
        return Err("Shot is in a run already".into());
    }
    let shot_id = shot
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or("Missing shot id")?;
    let step_id = detached_parts(&record)
        .find(|p| p["detachedShotId"].as_str() == Some(shot_id))
        .and_then(|p| p.get("stepId")?.as_str())
        .ok_or("This run no longer says the shot was taken out")?;
    let i = part_index(&record, step_id)?;
    if !detached_at(&run, &record, i, shot_id) {
        return Err("This step is no longer free".into());
    }
    let was = record["parts"][i]
        .get("detachedFrom")
        .cloned()
        .ok_or("This run doesn't say where the shot was")?;
    let link = was["run"].clone();
    if RunRef::from_value(&link).is_none_or(|l| l.run_id != run.id || l.step_id != step_id) {
        return Err("The shot's link is for another step".into());
    }
    let status = serde_json::from_value::<PartStatus>(was["status"].clone())
        .ok()
        .filter(|s| *s != PartStatus::NotRun)
        .ok_or("Unreadable step status")?;
    let run_status = was["runStatus"]
        .as_str()
        .filter(|s| matches!(*s, "complete" | "partial"))
        .ok_or("Unreadable run status")?
        .to_owned();
    if was["steps"] != steps_as_run(&record)
        || was["endReason"] != record["endReason"]
        || was["endedAt"] != record["endedAt"]
    {
        return Err("The run has changed since the shot was taken out".into());
    }
    let updated = bumped(&run, now_ms)?;
    let id = json!(shot_id);
    let row = shot.as_object_mut().ok_or("Shot isn't an object")?;
    row.insert("run".into(), link);
    if row.get("recipeName").is_none_or(Value::is_null) {
        match was.get("recipeName") {
            Some(name) => row.insert("recipeName".into(), name.clone()),
            None => row.remove("recipeName"),
        };
    }
    let part = record["parts"][i]
        .as_object_mut()
        .ok_or("Step isn't an object")?;
    part.remove("detachedShotId");
    part.remove("detachedFrom");
    part.insert("shotId".into(), id);
    part.insert("status".into(), json!(status));
    let others = detached_parts(&record).next().is_some();
    record["status"] = if others {
        json!("partial")
    } else {
        json!(run_status)
    };
    record["updatedAt"] = json!(updated);
    Ok(DetachRunShot { shot, run: record })
}

/// Part `i` says that exactly this shot was taken out of it, and no other
/// part owns or names the shot, even one this build can't read.
fn detached_at(run: &RunRecord, record: &Value, i: usize, shot_id: &str) -> bool {
    if run.status != RunStatus::Partial
        || !matches!(&run.parts[i], RunPart::Known(p) if p.status == PartStatus::NotRun && matches!(p.detail, PartDetail::Shot { shot_id: None, .. }))
        || record["parts"][i]
            .get("detachedShotId")
            .and_then(Value::as_str)
            != Some(shot_id)
    {
        return false;
    }
    let Some(parts) = record["parts"].as_array() else {
        return false;
    };
    let named = |key: &str| {
        parts
            .iter()
            .filter(|p| p.get(key).and_then(Value::as_str) == Some(shot_id))
            .count()
    };
    named("shotId") == 0 && named("detachedShotId") == 1
}

/// Clear a stale backup link only when the winning, readable run explicitly
/// records that exact shot's detach. A missing reverse link alone is not
/// enough: a redone, damaged, or opaque part may still own an older shot.
/// Other fields (including an unrelated legacy recipe name) are untouched.
#[must_use]
pub fn clear_detached_run_ref(shot: &mut Value, record: &Value) -> bool {
    let Ok(run) = closed_record(record) else {
        return false;
    };
    let Some(link) = shot.get("run").and_then(RunRef::from_value) else {
        return false;
    };
    let Some(shot_id) = shot
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty())
    else {
        return false;
    };
    if run.id != link.run_id
        || shot.get("runOnly").and_then(Value::as_bool) == Some(true)
        || shot.get("brewMethod").and_then(Value::as_str).is_some()
    {
        return false;
    }
    let Ok(i) = part_index(record, &link.step_id) else {
        return false;
    };
    if !detached_at(&run, record, i, shot_id) {
        return false;
    }
    let Some(row) = shot.as_object_mut() else {
        return false;
    };
    row.remove("run");
    if row.get("recipeName").and_then(Value::as_str) == Some(&run.recipe_name) {
        row.remove("recipeName");
    }
    true
}

/// The other half of [`clear_detached_run_ref`], for a backup that has the
/// shot as it was while it was out of the run: gives an unlinked shot its
/// link back when the winning, readable run owns it at one step and nowhere
/// says it was taken out. A missing recipe name comes back with the link, as
/// a detach takes both; nothing else changes.
#[must_use]
pub fn link_owned_shot(shot: &mut Value, record: &Value) -> bool {
    let Ok(run) = closed_record(record) else {
        return false;
    };
    let Some(shot_id) = shot
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.trim().is_empty())
    else {
        return false;
    };
    if shot.get("run").is_some_and(|v| !v.is_null())
        || shot.get("runOnly").and_then(Value::as_bool) == Some(true)
        || shot.get("brewMethod").and_then(Value::as_str).is_some()
    {
        return false;
    }
    let Some(parts) = record["parts"].as_array() else {
        return false;
    };
    let names = |p: &Value, key: &str| p.get(key).and_then(Value::as_str) == Some(shot_id);
    let mut owners = parts.iter().enumerate().filter(|(_, p)| names(p, "shotId"));
    let (Some((i, part)), None) = (owners.next(), owners.next()) else {
        return false;
    };
    if parts.iter().any(|p| names(p, "detachedShotId"))
        || !matches!(&run.parts[i], RunPart::Known(p) if matches!(p.detail, PartDetail::Shot { .. }))
    {
        return false;
    }
    let Some(step_id) = part["stepId"].as_str() else {
        return false;
    };
    if part_index(record, step_id) != Ok(i) {
        return false;
    }
    let (Ok(step_no), Ok(step_count)) = (u32::try_from(i + 1), u32::try_from(parts.len())) else {
        return false;
    };
    let link = json!(RunRef {
        run_id: run.id,
        step_id: step_id.to_owned(),
        step_no,
        step_count,
    });
    let Some(row) = shot.as_object_mut() else {
        return false;
    };
    row.insert("run".into(), link);
    if row.get("recipeName").is_none_or(Value::is_null) && !run.recipe_name.trim().is_empty() {
        row.insert("recipeName".into(), json!(run.recipe_name));
    }
    true
}

/// Append an existing-device or typed reading to a closed run. The target
/// is either the whole drink or a part with no shot row (§4.4).
///
/// # Errors
/// Unknown measurement, unreadable record, unknown/ambiguous target, a shot
/// part with its own row, or a timestamp that cannot be bumped.
pub fn run_add_measurement(
    mut record: Value,
    step_id: Option<&str>,
    measurement: Value,
    now_ms: i64,
) -> Result<Value, String> {
    let run = closed_record(&record)?;
    if !matches!(MeasurementEntry::from_value(measurement.clone()), MeasurementEntry::Known(m) if !m.quantity.trim().is_empty() && m.value.is_finite() && m.asked.is_none_or(f32::is_finite))
    {
        return Err("Invalid measurement".into());
    }
    let updated = bumped(&run, now_ms)?;
    let place = if let Some(id) = step_id {
        let i = part_index(&record, id)?;
        match &run.parts[i] {
            RunPart::Known(p)
                if !matches!(
                    &p.detail,
                    PartDetail::Shot {
                        shot_id: Some(_),
                        ..
                    }
                ) =>
            {
                &mut record["parts"][i]
            }
            _ => return Err("Reading belongs on its own row or an unreadable step".into()),
        }
    } else {
        &mut record
    };
    let root = place.as_object_mut().ok_or("Not an object")?;
    let list = root
        .entry("measured")
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or("Malformed measurement list")?;
    list.push(measurement);
    record["updatedAt"] = json!(updated);
    Ok(record)
}
