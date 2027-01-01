//! The restore plan: strict reading of a backup's bytes, and the decisions a
//! plan makes per store (restore-safety design, sections 1 and 3).

use std::collections::HashMap;

use de1_domain::app_settings::CommonSettings;
use de1_domain::backup_plan::{LineError, LineIssue, PlanCode, RowStore, Verdict};
use de1_domain::{
    BackupImport, BackupLine, BackupRecord, BackupScan, ConfirmLevel, LocalState,
    MAX_BACKUP_LINE_BYTES, REPLACE_TYPED_WORD, RestoreMode, RestoreOpts, RestorePlan,
    common_is_pristine, export_backup_jsonl_from_json, import_backup_bytes, parse_backup_jsonl,
    parse_backup_line, plan_restore, scan_backup_bytes,
};
use serde_json::{Value, json};

const WEB: &[u8] = include_bytes!("fixtures/backup/web-backup.crema.jsonl");
const ANDROID: &[u8] = include_bytes!("fixtures/backup/android-backup.crema.jsonl");
const MATRIX: &str = include_str!("fixtures/restore/matrix.json");

fn lines_of(bytes: &[u8]) -> Vec<Value> {
    bytes
        .split(|&b| b == b'\n')
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::from_slice(l).unwrap())
        .collect()
}

fn to_bytes(lines: &[Value]) -> Vec<u8> {
    let mut out = Vec::new();
    for line in lines {
        out.extend(serde_json::to_vec(line).unwrap());
        out.push(b'\n');
    }
    out
}

/// A device with a row in every store, as a fresh install has none.
fn device_with_rows() -> LocalState {
    serde_json::from_value(json!({
        "shell": "web",
        "beans": ["here"], "roasters": ["here"], "profiles": ["here"],
        "recipes": ["recipe:here"], "customMethods": ["custom:here"],
        "shots": [{ "id": "here", "hasSamples": true }],
    }))
    .unwrap()
}

fn replace(bytes: &[u8]) -> Verdict {
    plan_restore(
        &scan_backup_bytes(bytes),
        &device_with_rows(),
        RestoreMode::Replace,
        RestoreOpts::default(),
    )
    .verdict
}

// ── Reading ────────────────────────────────────────────────────────────────

#[test]
fn both_fixtures_scan_clean_and_carry_every_store() {
    for bytes in [WEB, ANDROID] {
        let m = scan_backup_bytes(bytes);
        assert!(m.header.is_some());
        assert!(!m.header_damaged && !m.newer_format);
        assert_eq!(m.problems, vec![], "{m:?}");
        assert_eq!(m.bad_lines, 0);
        assert!(m.count_mismatches.is_empty());
        for store in [
            RowStore::Beans,
            RowStore::Roasters,
            RowStore::Shots,
            RowStore::Profiles,
            RowStore::Recipes,
            RowStore::CustomMethods,
        ] {
            assert!(m.carries(store), "{store:?}");
        }
        assert!(m.settings.is_some() && m.has_maintenance && m.has_visualizer_prefs);
        assert_eq!(m.shots.len(), 1);
        assert!(m.shots[0].has_samples);
        // Written before grinder records (#488): the store isn't carried.
        assert!(!m.carries(RowStore::Grinders));
    }
}

// ── Grinder records and saved grinds (#488) ───────────────────────────────

/// A backup with `grinders` and `beans` rows (each a full row object).
fn grinder_backup(grinders: Option<&[Value]>, beans: &[Value]) -> Vec<u8> {
    let mut header = json!({
        "kind": "crema-backup/v1", "createdAt": 1, "profileCount": 0,
        "beanCount": beans.len(), "roasterCount": 0, "shotCount": 0,
    });
    if let Some(g) = grinders {
        header["grinderCount"] = json!(g.len());
    }
    let mut lines = vec![header];
    for g in grinders.unwrap_or_default() {
        let mut g = g.clone();
        g["kind"] = json!("grinder");
        lines.push(g);
    }
    for b in beans {
        let mut b = b.clone();
        b["kind"] = json!("bean");
        lines.push(b);
    }
    to_bytes(&lines)
}

fn bean_row(id: &str, grinds: Option<Value>) -> Value {
    let mut b = json!({ "id": id, "name": id, "createdAt": 1, "updatedAt": 1, "metadata": {} });
    if let Some(g) = grinds {
        b["grinds"] = g;
    }
    b
}

fn grinder_row(id: &str) -> Value {
    json!({ "id": id, "name": id, "updatedAt": 1 })
}

fn local_with(beans: &[&str], grinders: &[&str], active_grinder: Option<&str>) -> LocalState {
    serde_json::from_value(json!({
        "shell": "web", "beans": beans, "grinders": grinders, "activeGrinderId": active_grinder,
    }))
    .unwrap()
}

#[test]
fn grinder_records_merge_by_id_like_roasters() {
    let bytes = grinder_backup(
        Some(&[grinder_row("grinder:a"), grinder_row("grinder:b")]),
        &[],
    );
    let m = scan_backup_bytes(&bytes);
    assert!(
        m.count_mismatches.is_empty() && m.problems.is_empty(),
        "{m:?}"
    );
    assert!(m.carries(RowStore::Grinders));
    let local = local_with(&[], &["grinder:a", "grinder:c"], Some("grinder:c"));
    let merge = plan_restore(&m, &local, RestoreMode::Merge, RestoreOpts::default());
    assert_eq!(merge.grinders.add, ["grinder:b"]);
    assert_eq!((merge.grinders.keep, merge.grinders.remove.len()), (1, 0));
    assert!(!merge.clear_active_grinder);
    let replace = plan_restore(&m, &local, RestoreMode::Replace, RestoreOpts::default());
    assert_eq!(replace.grinders.overwrite, ["grinder:a"]);
    assert_eq!(replace.grinders.remove, ["grinder:c"]);
    assert!(
        replace.clear_active_grinder,
        "the active grinder was removed"
    );
    // The records come through the import too.
    let records = import_backup_bytes(&bytes);
    assert_eq!(records.grinders.len(), 2);
}

#[test]
fn a_backup_without_grinder_records_keeps_the_devices() {
    let bytes = grinder_backup(None, &[]);
    let m = scan_backup_bytes(&bytes);
    let local = local_with(&[], &["grinder:a"], Some("grinder:a"));
    let replace = plan_restore(&m, &local, RestoreMode::Replace, RestoreOpts::default());
    assert!(replace.grinders.remove.is_empty() && replace.grinders.overwrite.is_empty());
    assert_eq!(replace.grinders.keep, 1);
    assert!(!replace.clear_active_grinder);
}

// ── Container records (#668) ─────────────────────────────────────────────

/// A backup with `container` rows (each a full row object); `count` is the
/// header's `containerCount` (`None` = the store isn't carried).
fn container_backup(containers: &[Value], count: Option<usize>) -> Vec<u8> {
    let mut header = json!({
        "kind": "crema-backup/v1", "createdAt": 1, "profileCount": 0,
        "beanCount": 0, "roasterCount": 0, "shotCount": 0,
    });
    if let Some(n) = count {
        header["containerCount"] = json!(n);
    }
    let mut lines = vec![header];
    for c in containers {
        let mut c = c.clone();
        c["kind"] = json!("container");
        lines.push(c);
    }
    to_bytes(&lines)
}

fn container_row(id: &str) -> Value {
    json!({ "id": id, "name": "Jug", "emptyG": 226, "shape": "jug", "createdAt": 1, "updatedAt": 1 })
}

fn local_containers(ids: &[&str]) -> LocalState {
    serde_json::from_value(json!({ "shell": "web", "containers": ids })).unwrap()
}

#[test]
fn container_records_merge_by_presence_and_replace_takes_the_backups() {
    let rows = [container_row("container:a"), container_row("container:b")];
    let bytes = container_backup(&rows, Some(2));
    let m = scan_backup_bytes(&bytes);
    assert!(
        m.count_mismatches.is_empty() && m.problems.is_empty(),
        "{m:?}"
    );
    assert!(m.carries(RowStore::Containers));
    let local = local_containers(&["container:a", "container:c"]);
    let merge = plan_restore(&m, &local, RestoreMode::Merge, RestoreOpts::default());
    assert_eq!(merge.containers.add, ["container:b"]);
    assert_eq!(
        (merge.containers.keep, merge.containers.remove.len()),
        (1, 0)
    );
    let replace = plan_restore(&m, &local, RestoreMode::Replace, RestoreOpts::default());
    assert_eq!(replace.containers.overwrite, ["container:a"]);
    assert_eq!(replace.containers.remove, ["container:c"]);
    // The records come through the import too.
    let records = import_backup_bytes(&bytes);
    assert_eq!(records.containers.len(), 2);
}

#[test]
fn a_backup_without_container_records_keeps_the_devices() {
    let m = scan_backup_bytes(&container_backup(&[], None));
    let local = local_containers(&["container:a"]);
    let replace = plan_restore(&m, &local, RestoreMode::Replace, RestoreOpts::default());
    assert!(replace.containers.remove.is_empty() && replace.containers.overwrite.is_empty());
    assert_eq!(replace.containers.keep, 1);
    // A shell with no container store sends none: nothing here, nothing removed.
    let none: LocalState = serde_json::from_value(json!({ "shell": "android" })).unwrap();
    let m = scan_backup_bytes(&container_backup(&[container_row("container:a")], Some(1)));
    let merge = plan_restore(&m, &none, RestoreMode::Merge, RestoreOpts::default());
    assert_eq!(merge.containers.add, ["container:a"]);
}

/// A container deleted here is in the shell's ids as a tombstone: a Merge
/// keeps it, so the backup's live copy never brings it back.
#[test]
fn a_merge_never_resurrects_a_container_deleted_here() {
    let m = scan_backup_bytes(&container_backup(
        &[container_row("container:gone")],
        Some(1),
    ));
    let local = local_containers(&["container:gone"]);
    let merge = plan_restore(&m, &local, RestoreMode::Merge, RestoreOpts::default());
    assert!(merge.containers.add.is_empty() && merge.containers.overwrite.is_empty());
    assert_eq!(merge.containers.keep, 1);
}

/// Review-759 (b): a backup cut off inside the container section can't
/// remove this device's containers: the count doesn't match, and a Replace is
/// refused exactly as for grinders.
#[test]
fn a_short_container_section_refuses_a_replace() {
    let m = scan_backup_bytes(&container_backup(&[container_row("container:a")], Some(2)));
    assert_eq!(m.count_mismatches.len(), 1, "{m:?}");
    assert_eq!(m.count_mismatches[0].store, RowStore::Containers);
    let local = local_containers(&["container:a", "container:b"]);
    let replace = plan_restore(&m, &local, RestoreMode::Replace, RestoreOpts::default());
    assert_eq!(replace.verdict, Verdict::Refused);
    assert!(
        replace
            .refusals
            .iter()
            .any(|n| n.code == PlanCode::CountMismatch),
        "{:?}",
        replace.refusals
    );
    // The same as a short grinder section.
    let g = scan_backup_bytes(&grinder_backup(Some(&[grinder_row("grinder:a")]), &[]));
    let mut short = lines_of(&grinder_backup(Some(&[grinder_row("grinder:a")]), &[]));
    short[0]["grinderCount"] = json!(2);
    let gm = scan_backup_bytes(&to_bytes(&short));
    assert!(g.count_mismatches.is_empty());
    assert_eq!(
        plan_restore(
            &gm,
            &local_with(&[], &["grinder:a"], None),
            RestoreMode::Replace,
            RestoreOpts::default()
        )
        .verdict,
        Verdict::Refused
    );
}

/// Review-759 (c): a damaged copy of a container that is here doesn't read as
/// "not in the backup": the line is a bad line, which refuses a Replace (and
/// leaves the count short), so the device's container stays.
#[test]
fn a_damaged_container_line_refuses_a_replace() {
    let damaged = json!({ "id": "container:b", "name": "Jug", "emptyG": 0 });
    let m = scan_backup_bytes(&container_backup(
        &[container_row("container:a"), damaged],
        Some(2),
    ));
    assert_eq!(m.bad_lines, 1, "{m:?}");
    assert_eq!(m.count_mismatches.len(), 1, "{m:?}");
    let local = local_containers(&["container:a", "container:b"]);
    let replace = plan_restore(&m, &local, RestoreMode::Replace, RestoreOpts::default());
    assert_eq!(replace.verdict, Verdict::Refused);
    // A Merge still adds what read, and keeps the rest.
    let merge = plan_restore(&m, &local, RestoreMode::Merge, RestoreOpts::default());
    assert!(merge.containers.remove.is_empty());
}

#[test]
fn the_backup_writer_carries_containers_only_when_the_shell_sends_them() {
    let with = export_backup_jsonl_from_json(
        &json!({ "containers": [container_row("container:a"), { "id": "container:bad", "name": "", "emptyG": 3 }] }).to_string(),
        1, "test", "Test",
    )
    .unwrap();
    let lines = lines_of(with.jsonl.as_bytes());
    assert_eq!(lines[0]["containerCount"], json!(1));
    assert_eq!(lines.iter().filter(|l| l["kind"] == "container").count(), 1);
    assert_eq!(with.omitted.len(), 1);
    let m = scan_backup_bytes(with.jsonl.as_bytes());
    assert!(m.count_mismatches.is_empty() && m.bad_lines == 0, "{m:?}");
    let without = export_backup_jsonl_from_json("{}", 1, "test", "Test").unwrap();
    assert!(!without.jsonl.contains("containerCount") && !without.jsonl.contains("\"container\""));
}

/// Review F7: Replace overwrites a bean with an older app's row (no
/// `grinds`): the plan says to keep the device's saved grinds on it.
#[test]
fn replace_keeps_the_saved_grinds_a_pre_488_bean_row_lacks() {
    let rows = [
        bean_row("bean:old", None),
        bean_row(
            "bean:new",
            Some(json!([{ "grinderId": "grinder:a", "grind": "14" }])),
        ),
        bean_row("bean:added", None),
    ];
    let m = scan_backup_bytes(&grinder_backup(None, &rows));
    assert_eq!(m.beans_without_grinds, ["bean:old", "bean:added"]);
    let local = local_with(&["bean:old", "bean:new"], &[], None);
    let replace = plan_restore(&m, &local, RestoreMode::Replace, RestoreOpts::default());
    assert_eq!(replace.beans.overwrite, ["bean:old", "bean:new"]);
    assert_eq!(replace.beans_keep_grinds, ["bean:old"]);
    // Merge never changes a bean that's here.
    let merge = plan_restore(&m, &local, RestoreMode::Merge, RestoreOpts::default());
    assert!(merge.beans_keep_grinds.is_empty() && merge.beans.overwrite.is_empty());
}

/// Review S5: a bag deleted here stays a tombstone through a restore, so the
/// next Visualizer pull can't add it back blank.
#[test]
fn a_restore_keeps_the_tombstone_of_a_bag_deleted_here() {
    let m = scan_backup_bytes(&grinder_backup(None, &[bean_row("bean:kept", None)]));
    let mut local = local_with(&["bean:kept", "bean:gone", "bean:other"], &[], None);
    local.deleted_beans = vec!["bean:gone".to_owned()];
    let replace = plan_restore(&m, &local, RestoreMode::Replace, RestoreOpts::default());
    assert_eq!(replace.beans.remove, ["bean:other"], "the tombstone stays");
    assert_eq!(replace.beans.overwrite, ["bean:kept"]);
    // A backup that has the row is the backup's to restore, as any row.
    let m = scan_backup_bytes(&grinder_backup(None, &[bean_row("bean:gone", None)]));
    let replace = plan_restore(&m, &local, RestoreMode::Replace, RestoreOpts::default());
    assert_eq!(replace.beans.overwrite, ["bean:gone"]);
    // Merge never adds a second row over it: the id is here.
    let merge = plan_restore(&m, &local, RestoreMode::Merge, RestoreOpts::default());
    assert!(merge.beans.add.is_empty() && merge.beans.overwrite.is_empty());
}

/// Review S5: a report counts bags, not tombstones, the backup's or the device's.
#[test]
fn a_restore_report_counts_no_tombstones() {
    let mut dead = bean_row("bean:dead", None);
    dead["deletedAt"] = json!(5);
    let rows = [
        bean_row("bean:live", None),
        dead,
        bean_row("bean:here", None),
        bean_row("bean:gone", None),
    ];
    let m = scan_backup_bytes(&grinder_backup(None, &rows));
    assert_eq!(m.deleted_beans, ["bean:dead"]);
    let mut local = local_with(&["bean:here", "bean:gone"], &[], None);
    local.deleted_beans = vec!["bean:gone".to_owned()];
    let merge = plan_restore(&m, &local, RestoreMode::Merge, RestoreOpts::default());
    assert_eq!(
        merge.beans.add,
        ["bean:live", "bean:dead"],
        "both rows are written"
    );
    assert_eq!((merge.bag_counts.add, merge.bag_counts.keep), (1, 1));
    let replace = plan_restore(&m, &local, RestoreMode::Replace, RestoreOpts::default());
    assert_eq!(
        (replace.bag_counts.add, replace.bag_counts.overwrite),
        (1, 2)
    );
}

fn roaster_backup(roasters: &[Value]) -> Vec<u8> {
    let header = json!({
        "kind": "crema-backup/v1", "createdAt": 1, "profileCount": 0,
        "beanCount": 0, "roasterCount": roasters.len(), "shotCount": 0,
    });
    let mut lines = vec![header];
    for r in roasters {
        let mut r = r.clone();
        r["kind"] = json!("roaster");
        lines.push(r);
    }
    to_bytes(&lines)
}

fn roaster_row(id: &str) -> Value {
    json!({ "id": id, "name": id, "notes": "", "createdAt": 1, "updatedAt": 1, "metadata": {} })
}

fn local_roasters(roasters: &[&str], deleted: &[&str]) -> LocalState {
    serde_json::from_value(json!({
        "shell": "web", "roasters": roasters, "deletedRoasters": deleted,
    }))
    .unwrap()
}

/// Review SF1: a roaster deleted here stays a tombstone through a restore,
/// and a report counts roasters, not tombstones.
#[test]
fn a_restore_keeps_the_tombstone_of_a_roaster_deleted_here() {
    let m = scan_backup_bytes(&roaster_backup(&[roaster_row("roaster:kept")]));
    assert!(
        m.problems.is_empty() && m.count_mismatches.is_empty(),
        "{m:?}"
    );
    let local = local_roasters(
        &["roaster:kept", "roaster:gone", "roaster:other"],
        &["roaster:gone"],
    );
    let replace = plan_restore(&m, &local, RestoreMode::Replace, RestoreOpts::default());
    assert_eq!(
        replace.roasters.remove,
        ["roaster:other"],
        "the tombstone stays"
    );
    assert_eq!(replace.roasters.overwrite, ["roaster:kept"]);
    assert_eq!(
        (
            replace.roaster_counts.overwrite,
            replace.roaster_counts.remove
        ),
        (1, 1)
    );

    let mut dead = roaster_row("roaster:dead");
    dead["deletedAt"] = json!(5);
    let m = scan_backup_bytes(&roaster_backup(&[
        roaster_row("roaster:live"),
        dead,
        roaster_row("roaster:gone"),
    ]));
    assert_eq!(m.deleted_roasters, ["roaster:dead"]);
    let merge = plan_restore(&m, &local, RestoreMode::Merge, RestoreOpts::default());
    assert_eq!(
        merge.roasters.add,
        ["roaster:live", "roaster:dead"],
        "both rows are written"
    );
    // Merge keeps the device's row of each id the backup has too: here only
    // the tombstone, which the report doesn't count as a roaster.
    assert_eq!((merge.roasters.keep, merge.roaster_counts.keep), (1, 0));
    assert_eq!(merge.roaster_counts.add, 1);
}

#[test]
fn import_reads_what_the_old_parser_read() {
    for bytes in [WEB, ANDROID] {
        let new = serde_json::to_value(import_backup_bytes(bytes)).unwrap();
        let old =
            serde_json::to_value(parse_backup_jsonl(std::str::from_utf8(bytes).unwrap())).unwrap();
        assert_eq!(new, old);
    }
}

#[test]
fn a_line_is_read_strictly() {
    assert_eq!(parse_backup_line(b"\xff{}"), Err(LineError::Utf8));
    assert_eq!(parse_backup_line(b"{\"kind\":"), Err(LineError::Json));
    assert_eq!(parse_backup_line(b"[1]"), Err(LineError::NotObject));
    assert_eq!(parse_backup_line(b"{\"id\":\"x\"}"), Err(LineError::NoKind));
    assert_eq!(
        parse_backup_line(b"{\"kind\":\"bean\",\"id\":1}"),
        Err(LineError::BadRow)
    );
    assert_eq!(
        parse_backup_line(b"{\"kind\":\"profile\"}"),
        Err(LineError::BadRow)
    );
    assert_eq!(
        parse_backup_line(b"{\"kind\":\"crema-backup/v2\"}"),
        Err(LineError::NewerFormat)
    );
    assert!(
        matches!(parse_backup_line(b"{\"kind\":\"later\"}"), Ok(BackupLine::Unknown(k)) if k == "later")
    );
}

#[test]
fn every_prefix_but_the_whole_file_is_refused_for_replace() {
    for bytes in [WEB, ANDROID] {
        assert_eq!(replace(bytes), Verdict::Confirm, "the whole file");
        let whole_minus_newline = bytes.len() - 1;
        for end in 0..bytes.len() {
            let verdict = replace(&bytes[..end]);
            if end == whole_minus_newline {
                assert_eq!(verdict, Verdict::Confirm, "all but the final newline");
            } else {
                assert_eq!(verdict, Verdict::Refused, "a prefix of {end} bytes");
            }
        }
    }
}

#[test]
fn one_bad_byte_costs_one_line() {
    let mut bytes = WEB.to_vec();
    let at = bytes.windows(9).position(|w| w == b"\"kind\":\"b").unwrap() + 3;
    bytes[at] = 0xff; // inside the bean line
    let m = scan_backup_bytes(&bytes);
    assert_eq!(m.bad_lines, 1);
    assert_eq!(m.problems[0].issue, LineIssue::Utf8);
    assert!(m.beans.is_empty() && m.shots.len() == 1);

    let merge = plan_restore(
        &m,
        &LocalState::default(),
        RestoreMode::Merge,
        RestoreOpts::default(),
    );
    assert_eq!(
        merge.verdict,
        Verdict::Confirm,
        "merge goes ahead, after the report"
    );
    assert_eq!(merge.shots.add.len(), 1);
    assert_eq!(replace(&bytes), Verdict::Refused);
}

#[test]
fn a_damaged_header_is_not_not_a_backup() {
    let mut lines = lines_of(WEB);
    let mut bytes = b"{\"kind\":\"crema-backup/v1\",\"createdAt\":".to_vec();
    lines.remove(0);
    bytes.push(b'\n');
    bytes.extend(to_bytes(&lines));
    let m = scan_backup_bytes(&bytes);
    assert!(m.header_damaged && m.header.is_none());
    let merge = plan_restore(
        &m,
        &LocalState::default(),
        RestoreMode::Merge,
        RestoreOpts::default(),
    );
    assert_eq!(merge.verdict, Verdict::Confirm);
    assert!(
        merge
            .warnings
            .iter()
            .any(|w| w.code == PlanCode::HeaderDamaged)
    );
    let replace = plan_restore(
        &m,
        &device_with_rows(),
        RestoreMode::Replace,
        RestoreOpts::default(),
    );
    assert!(
        replace
            .refusals
            .iter()
            .any(|r| r.code == PlanCode::HeaderDamaged)
    );
}

#[test]
fn a_file_that_is_no_backup_is_refused() {
    for bytes in [&b"hello\nworld\n"[..], b"", b"{\"kind\":\"later\"}\n"] {
        let plan = plan_restore(
            &scan_backup_bytes(bytes),
            &LocalState::default(),
            RestoreMode::Merge,
            RestoreOpts::default(),
        );
        assert_eq!(plan.refusals[0].code, PlanCode::NotABackup, "{bytes:?}");
    }
}

#[test]
fn a_newer_format_says_update() {
    let mut lines = lines_of(WEB);
    lines[0]["kind"] = json!("crema-backup/v2");
    let m = scan_backup_bytes(&to_bytes(&lines));
    let plan = plan_restore(
        &m,
        &LocalState::default(),
        RestoreMode::Merge,
        RestoreOpts::default(),
    );
    assert_eq!(plan.refusals[0].code, PlanCode::NewerFormat);

    let mut lines = lines_of(WEB);
    let shot = lines.iter_mut().find(|l| l["kind"] == "shot").unwrap();
    shot["formatVersion"] = json!(4);
    let m = scan_backup_bytes(&to_bytes(&lines));
    assert!(m.newer_format);
}

#[test]
fn a_count_mismatch_is_refused_for_replace_and_noted_for_merge() {
    let mut lines = lines_of(WEB);
    lines[0]["beanCount"] = json!(2);
    let m = scan_backup_bytes(&to_bytes(&lines));
    assert_eq!(m.count_mismatches.len(), 1);
    assert_eq!(replace(&to_bytes(&lines)), Verdict::Refused);
    let merge = plan_restore(
        &m,
        &LocalState::default(),
        RestoreMode::Merge,
        RestoreOpts::default(),
    );
    assert_eq!(merge.verdict, Verdict::Confirm);
}

#[test]
fn a_line_with_no_kind_is_a_bad_line_not_a_skip() {
    let mut bytes = WEB.to_vec();
    bytes.extend(b"{\"id\":\"stray\"}\n");
    assert_eq!(scan_backup_bytes(&bytes).bad_lines, 1);
    assert_eq!(replace(&bytes), Verdict::Refused);
}

/// #1091, #1099 review: a bean line whose grinder settings are malformed (a
/// string rpm, a preset with a uid and no index, settings that aren't an
/// object) still restores, without its `grinds`: the real Replace plan keeps
/// the device's saved grinds on the bag rather than stripping a saved value,
/// and a Merge still adds the bag a device lacks. A well-formed one restores
/// with its grinds.
#[test]
fn malformed_grinder_settings_keep_the_devices_saved_grinds() {
    let bag = |settings: Value| {
        bean_row(
            "bean:placeholder",
            Some(json!([{
                "grinderId": "grinder:placeholder", "grinderName": "Placeholder Grinder",
                "grind": "4", "starred": true, "settings": settings
            }])),
        )
    };
    let here = local_with(&["bean:placeholder"], &[], None);
    let elsewhere = local_with(&[], &[], None);
    let good = scan_backup_bytes(&grinder_backup(
        None,
        &[bag(json!({"grindRpm": 1200, "burrTemp": 31}))],
    ));
    assert_eq!(good.bad_lines, 0);
    assert!(good.beans_without_grinds.is_empty());
    let plan = plan_restore(&good, &here, RestoreMode::Replace, RestoreOpts::default());
    assert_ne!(plan.verdict, Verdict::Refused);
    assert!(
        plan.beans_keep_grinds.is_empty(),
        "a good line's grinds restore"
    );
    for bad in [
        json!({"grindRpm": "1200"}),
        json!({"preset": {"uid": "0123456789abcdef0123456789abcdef"}, "grindRpm": 1200}),
        json!("1200"),
    ] {
        let m = scan_backup_bytes(&grinder_backup(None, &[bag(bad.clone())]));
        assert_eq!(m.bad_lines, 0, "{bad}");
        assert_eq!(m.beans, ["bean:placeholder"], "{bad}");
        assert_eq!(m.beans_without_grinds, ["bean:placeholder"], "{bad}");
        let replace = plan_restore(&m, &here, RestoreMode::Replace, RestoreOpts::default());
        assert_ne!(replace.verdict, Verdict::Refused, "{bad}");
        assert_eq!(replace.beans.overwrite, ["bean:placeholder"], "{bad}");
        assert_eq!(replace.beans_keep_grinds, ["bean:placeholder"], "{bad}");
        let merge = plan_restore(&m, &elsewhere, RestoreMode::Merge, RestoreOpts::default());
        assert_ne!(merge.verdict, Verdict::Refused, "{bad}");
        assert_eq!(merge.beans.add, ["bean:placeholder"], "{bad}");
    }
}

// ── A line at a time (#310 P2w) ────────────────────────────────────────────

/// What [`BackupImport`] gives for each line of `bytes`, as JSON.
fn records(bytes: &[u8]) -> Vec<Value> {
    let mut import = BackupImport::new();
    bytes
        .split(|&b| b == b'\n')
        .filter_map(|line| import.push_line(line))
        .map(|r| serde_json::to_value(r).unwrap())
        .collect()
}

#[test]
fn the_import_a_line_at_a_time_is_the_whole_import() {
    for bytes in [WEB, ANDROID] {
        let whole = serde_json::to_value(import_backup_bytes(bytes)).unwrap();
        let mut by_line = json!({
            "hasHeader": true, "profiles": [], "beans": [], "roasters": [], "grinders": [], "containers": [], "shots": [],
            "recipes": [], "customMethods": [],
            "settings": null, "profileMeta": null, "maintenance": null,
            "visualizerPrefs": null, "recipeMeta": null, "flowCalibration": null, "deletedShots": null, "matchMarks": null,
        });
        let lists = [
            ("shot", "shot", "shots"),
            ("bean", "bean", "beans"),
            ("roaster", "roaster", "roasters"),
            ("grinder", "grinder", "grinders"),
            ("container", "container", "containers"),
            ("recipe", "recipe", "recipes"),
            ("brewMethod", "method", "customMethods"),
            ("profile", "profile", "profiles"),
        ];
        for r in records(bytes) {
            let line = r["line"].as_str().unwrap();
            if line == "singleton" {
                by_line[r["kind"].as_str().unwrap()] = r["value"].clone();
                continue;
            }
            let (_, field, list) = lists.iter().find(|(l, _, _)| *l == line).unwrap();
            by_line[*list]
                .as_array_mut()
                .unwrap()
                .push(r[*field].clone());
        }
        // Every recipe line rides verbatim too (recipes-unified §7.2); this
        // backup's are all the old shape, so typed and verbatim agree.
        if by_line["recipes"].as_array().is_some_and(|a| !a.is_empty()) {
            by_line["recipeRows"] = by_line["recipes"].clone();
        }
        assert_eq!(by_line, whole);
    }
}

#[test]
fn the_import_takes_the_first_of_each_and_skips_what_the_scan_skips() {
    let mut lines = lines_of(WEB);
    let bean = lines.iter().find(|l| l["kind"] == "bean").unwrap().clone();
    let settings = lines
        .iter()
        .find(|l| l["kind"] == "settings")
        .unwrap()
        .clone();
    lines.push(json!({ "kind": "bean", "id": bean["id"], "name": "second" }));
    lines.push(settings);
    lines.push(json!({ "kind": "later" }));
    lines.push(json!({ "kind": "crema-backup/v1", "createdAt": 1 }));
    let mut bytes = to_bytes(&lines);
    bytes.extend(b"{ not json\n\n   \n");
    let mut import = BackupImport::new();
    let got: Vec<BackupRecord> = bytes
        .split(|&b| b == b'\n')
        .filter_map(|line| import.push_line(line))
        .collect();
    assert!(import.has_header());
    let beans: Vec<_> = got
        .iter()
        .filter_map(|r| match r {
            BackupRecord::Bean { bean } => Some(bean.name.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(beans.len(), 1);
    assert_ne!(beans[0], "second", "the first row of an id wins");
    let settings = got
        .iter()
        .filter(|r| matches!(r, BackupRecord::Singleton { .. }))
        .filter(|r| serde_json::to_value(r).unwrap()["kind"] == "settings")
        .count();
    assert_eq!(settings, 1, "the first settings line wins");
    assert_eq!(records(&bytes).len(), records(WEB).len());
}

#[test]
fn a_record_is_in_the_shells_line_shape() {
    let all = records(WEB);
    let kinds: Vec<&str> = all.iter().map(|r| r["line"].as_str().unwrap()).collect();
    for kind in [
        "shot",
        "bean",
        "roaster",
        "recipe",
        "brewMethod",
        "profile",
        "singleton",
    ] {
        assert!(kinds.contains(&kind), "{kind} in {kinds:?}");
    }
    // A singleton's kind is its line's kind, as `parseBackupLine` says it.
    for r in all.iter().filter(|r| r["line"] == "singleton") {
        let kind = r["kind"].as_str().unwrap();
        let line = lines_of(WEB)
            .into_iter()
            .find(|l| l["kind"] == kind)
            .unwrap();
        let parsed = serde_json::from_str::<Value>(&de1_domain::parse_backup_line_json(
            &serde_json::to_vec(&line).unwrap(),
        ))
        .unwrap();
        assert_eq!(parsed["kind"], r["kind"]);
        assert_eq!(parsed["value"], r["value"]);
    }
}

/// The fixture's bean line padded with JSON whitespace to exactly `len` bytes.
fn bean_line_of(len: usize) -> Vec<u8> {
    let bean = lines_of(WEB)
        .into_iter()
        .find(|l| l["kind"] == "bean")
        .unwrap();
    let mut line = serde_json::to_vec(&bean).unwrap();
    line.resize(len, b' ');
    line
}

#[test]
fn a_line_past_the_limit_is_too_long_and_one_at_it_reads() {
    assert!(matches!(
        parse_backup_line(&bean_line_of(MAX_BACKUP_LINE_BYTES)),
        Ok(BackupLine::Bean(_))
    ));
    assert_eq!(
        parse_backup_line(&bean_line_of(MAX_BACKUP_LINE_BYTES + 1)),
        Err(LineError::TooLong)
    );
}

#[test]
fn a_line_too_long_to_buffer_counts_as_a_bad_line_read_or_skipped() {
    let long = bean_line_of(MAX_BACKUP_LINE_BYTES + 1);
    // In the middle of the file, and before its header.
    for at in [2, 0] {
        let mut file: Vec<Option<&[u8]>> = WEB.split(|&b| b == b'\n').map(Some).collect();
        file.insert(at, None);
        let mut whole = Vec::new();
        let mut scan = BackupScan::new();
        let mut import = BackupImport::new();
        let mut taken = 0;
        for line in &file {
            match line {
                Some(line) => {
                    whole.extend(*line);
                    scan.push_line(line);
                    taken += usize::from(import.push_line(line).is_some());
                }
                None => {
                    whole.extend(&long);
                    scan.push_oversized_line();
                    import.push_oversized_line();
                }
            }
            whole.push(b'\n');
        }
        whole.pop();
        let pushed = scan.finish();
        assert_eq!(
            pushed,
            scan_backup_bytes(&whole),
            "skipping the line is reading it, at {at}"
        );
        let whole_import = serde_json::to_value(import_backup_bytes(&whole)).unwrap();
        assert_eq!(
            import.has_header(),
            whole_import["hasHeader"] == true,
            "at {at}"
        );
        assert_eq!(
            import.has_header(),
            at != 0,
            "a header after it isn't first"
        );
        assert_eq!(taken, records(&whole).len());
        let issue = if at == 0 {
            LineIssue::HeaderDamaged
        } else {
            LineIssue::TooLong
        };
        assert_eq!(pushed.problems[0].issue, issue, "{:?}", pushed.problems);
        // Replace refuses it; Merge goes ahead, and says so.
        assert_eq!(replace(&whole), Verdict::Refused, "at {at}");
        let merge = plan_restore(
            &pushed,
            &LocalState::default(),
            RestoreMode::Merge,
            RestoreOpts::default(),
        );
        assert_ne!(merge.verdict, Verdict::Refused, "at {at}");
        assert!(!merge.warnings.is_empty(), "at {at}");
    }
}

#[test]
fn a_blank_line_is_blank_at_any_length() {
    // A reader that skipped it pushes an empty line, as reading it would count it.
    let blank = vec![b' '; MAX_BACKUP_LINE_BYTES + 1];
    let mut with_blank = WEB.to_vec();
    with_blank.extend(&blank);
    with_blank.push(b'\n');
    let mut with_empty = WEB.to_vec();
    with_empty.push(b'\n');
    assert_eq!(
        scan_backup_bytes(&with_blank),
        scan_backup_bytes(&with_empty)
    );
    assert_eq!(scan_backup_bytes(&with_blank).bad_lines, 0);
    assert_eq!(replace(&with_blank), Verdict::Confirm);
    assert_eq!(records(&with_blank), records(WEB));
}

#[test]
fn a_duplicate_id_keeps_the_first_and_is_noted() {
    let mut lines = lines_of(WEB);
    let bean = lines.iter().find(|l| l["kind"] == "bean").unwrap().clone();
    lines.push(bean);
    lines[0]["beanCount"] = json!(2);
    let m = scan_backup_bytes(&to_bytes(&lines));
    assert_eq!(m.beans.len(), 1);
    assert_eq!(m.duplicates, 1);
    assert_eq!(import_backup_bytes(&to_bytes(&lines)).beans.len(), 1);
}

#[test]
fn an_export_scans_clean() {
    for bytes in [WEB, ANDROID] {
        let plan = parse_backup_jsonl(std::str::from_utf8(bytes).unwrap());
        let envelope = json!({
            "profiles": plan.profiles, "beans": plan.beans, "roasters": plan.roasters,
            "shots": plan.shots, "recipes": plan.recipes, "customMethods": plan.custom_methods,
            "settings": plan.settings, "profileMeta": plan.profile_meta, "recipeMeta": plan.recipe_meta,
            "maintenance": plan.maintenance, "visualizerPrefs": plan.visualizer_prefs,
        });
        let built = export_backup_jsonl_from_json(&envelope.to_string(), 1, "t", "t").unwrap();
        let m = scan_backup_bytes(built.jsonl.as_bytes());
        assert!(
            m.problems.is_empty() && m.count_mismatches.is_empty(),
            "{m:?}"
        );
    }
}

// ── Settings ───────────────────────────────────────────────────────────────

#[test]
fn a_fresh_install_is_pristine_on_both_shells() {
    assert!(common_is_pristine(&CommonSettings::default()));
    // The web after `migrateHotWater`: the four hot-water fields it fills.
    let web = CommonSettings {
        qc_hot_water_mode: Some(de1_domain::hot_water::HotWaterMode::Ratio),
        qc_hot_water_time_s: Some(30.0),
        qc_hot_water_time_no_limit: Some(false),
        qc_hot_water_ratio: Some(3.0),
        idle_sleep_min: Some(30),
        ..CommonSettings::default()
    };
    assert!(common_is_pristine(&web));
    // Android's first launch: the idle-sleep default and `resolveHotWater`.
    let reset = de1_domain::app_settings::reset_settings(&CommonSettings::default(), 0.0);
    assert!(common_is_pristine(&reset.common));
}

#[test]
fn a_settings_grinder_is_not_pristine() {
    // #488: grinders are library records now; the old settings field still
    // counts as a change.
    let owned = CommonSettings {
        grinder_model: "EK43".to_owned(),
        ..CommonSettings::default()
    };
    assert!(!common_is_pristine(&owned));
}

#[test]
fn a_setting_someone_changed_is_not_pristine() {
    let themed = CommonSettings {
        theme_mode: "light".to_owned(),
        ..CommonSettings::default()
    };
    assert!(!common_is_pristine(&themed));
    let poured = CommonSettings {
        qc_hot_water_volume_ml: 210.0,
        ..CommonSettings::default()
    };
    assert!(!common_is_pristine(&poured));
}

// ── The matrix ─────────────────────────────────────────────────────────────

/// The fixture's first row of each kind, to give a case's ids real rows.
fn templates() -> HashMap<String, Value> {
    let mut out = HashMap::new();
    for line in lines_of(WEB) {
        let kind = line["kind"].as_str().unwrap().to_owned();
        out.entry(kind).or_insert(line);
    }
    out
}

/// A case's backup as bytes, and its photos.
fn backup_of(spec: &Value) -> (Vec<u8>, Vec<String>) {
    let t = templates();
    let ids = |key: &str| -> Vec<String> {
        spec.get(key)
            .and_then(Value::as_array)
            .map(|a| a.iter().map(|v| v.as_str().unwrap().to_owned()).collect())
            .unwrap_or_default()
    };
    let shots = spec
        .get("shots")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut header = t["crema-backup/v1"].clone();
    for (key, n) in [
        ("beanCount", ids("beans").len()),
        ("roasterCount", ids("roasters").len()),
        ("shotCount", shots.len()),
        ("profileCount", ids("profiles").len()),
        ("recipeCount", ids("recipes").len()),
        ("customMethodCount", ids("customMethods").len()),
    ] {
        header[key] = json!(n);
    }
    for key in ids("omitCounts") {
        header.as_object_mut().unwrap().remove(&key);
    }
    let mut lines = vec![header];
    if let Some(settings) = spec.get("settings") {
        let mut line = t["settings"].clone();
        match settings.get("_shell") {
            Some(shell) => line["_shell"] = shell.clone(),
            None => {
                line.as_object_mut().unwrap().remove("_shell");
            }
        }
        lines.push(line);
    }
    for key in ["profileMeta", "recipeMeta"] {
        if let Some(Value::Object(meta)) = spec.get(key) {
            let mut line = Value::Object(meta.clone());
            line["kind"] = json!(key);
            lines.push(line);
        }
    }
    for key in ["maintenance", "visualizerPrefs"] {
        if spec.get(key) == Some(&json!(true)) {
            lines.push(t[key].clone());
        }
    }
    let row = |kind: &str, id: &str| {
        let mut line = t[kind].clone();
        line["id"] = json!(id);
        line
    };
    lines.extend(ids("roasters").iter().map(|id| row("roaster", id)));
    lines.extend(ids("beans").iter().map(|id| row("bean", id)));
    for shot in &shots {
        let mut line = row("shot", shot["id"].as_str().unwrap());
        match shot.get("bean").and_then(Value::as_str) {
            Some(bean) => line["bean"]["beanId"] = json!(bean),
            None => {
                line.as_object_mut().unwrap().remove("bean");
            }
        }
        if shot.get("samples") != Some(&json!(true)) {
            line["record"]["samples"] = json!([]);
        }
        line["completedAt"] = shot.get("completedAt").cloned().unwrap_or(json!(1));
        if shot.get("pinned") == Some(&json!(true)) {
            line["pinned"] = json!(true);
        }
        lines.push(line);
    }
    lines.extend(ids("customMethods").iter().map(|id| row("brewMethod", id)));
    lines.extend(ids("recipes").iter().map(|id| row("recipe", id)));
    lines.extend(ids("profiles").iter().map(|id| row("profile", id)));
    (to_bytes(&lines), ids("photos"))
}

#[test]
fn the_matrix() {
    let matrix: Value = serde_json::from_str(MATRIX).unwrap();
    let cases = matrix["cases"].as_array().unwrap();
    assert!(cases.len() >= 40);
    let mut failures = Vec::new();
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let (bytes, photos) = backup_of(&case["backup"]);
        let mut m = scan_backup_bytes(&bytes);
        assert!(
            m.problems.is_empty() && m.count_mismatches.is_empty(),
            "{name}: the case's backup is bad: {m:?}"
        );
        m.photos = photos;
        let local: LocalState = serde_json::from_value(case["local"].clone()).unwrap();
        let mode: RestoreMode = serde_json::from_value(case["mode"].clone()).unwrap();
        let opts: RestoreOpts = case.get("opts").map_or_else(RestoreOpts::default, |o| {
            serde_json::from_value(o.clone()).unwrap()
        });
        let plan = serde_json::to_value(plan_restore(&m, &local, mode, opts)).unwrap();
        for (pointer, want) in case["expect"].as_object().unwrap() {
            let got = plan.pointer(pointer);
            if got != Some(want) {
                failures.push(format!("{name}: {pointer} is {got:?}, want {want}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

// ── The shots export, and the old parser ───────────────────────────────────

#[test]
fn a_shots_export_is_sent_to_import() {
    let bytes = include_bytes!("fixtures/shots/web-shots.crema.jsonl");
    let m = scan_backup_bytes(bytes);
    assert!(m.shots_export);
    for mode in [RestoreMode::Merge, RestoreMode::Replace] {
        let plan = plan_restore(&m, &device_with_rows(), mode, RestoreOpts::default());
        assert_eq!(plan.verdict, Verdict::Refused);
        assert_eq!(plan.refusals[0].code, PlanCode::ShotsExport, "{mode:?}");
        assert!(
            !plan
                .refusals
                .iter()
                .any(|r| r.code == PlanCode::HeaderDamaged)
        );
    }
}

/// Where `import_backup_bytes` and the old `parse_backup_jsonl` part: each is
/// the new reader being strict where the old one wasn't. PR7 takes records
/// only from `import_backup_bytes`, and "is it a backup?" only from the plan.
mod parsers_differ {
    use super::*;

    fn both(lines: &[Value]) -> (Value, Value) {
        let bytes = to_bytes(lines);
        let new = serde_json::to_value(import_backup_bytes(&bytes)).unwrap();
        let old =
            serde_json::to_value(parse_backup_jsonl(std::str::from_utf8(&bytes).unwrap())).unwrap();
        (new, old)
    }

    fn with(edit: impl FnOnce(&mut Vec<Value>)) -> (Value, Value) {
        let mut lines = lines_of(WEB);
        edit(&mut lines);
        both(&lines)
    }

    #[test]
    fn a_duplicate_row_is_kept_once_not_twice() {
        let (new, old) = with(|l| {
            let bean = l.iter().find(|x| x["kind"] == "bean").unwrap().clone();
            l.push(bean);
        });
        assert_eq!(new["beans"].as_array().unwrap().len(), 1);
        assert_eq!(old["beans"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn a_second_settings_line_loses_not_wins() {
        let (new, old) = with(|l| {
            let mut second = l.iter().find(|x| x["kind"] == "settings").unwrap().clone();
            second["_shell"] = json!("second");
            l.push(second);
        });
        assert_eq!(new["settings"]["_shell"], "web");
        assert_eq!(old["settings"]["_shell"], "second");
    }

    #[test]
    fn a_header_anywhere_but_first_is_no_header() {
        let (new, old) = with(|l| {
            let header = l.remove(0);
            l.push(header);
        });
        assert_eq!(new["hasHeader"], false);
        assert_eq!(old["hasHeader"], true);
    }

    #[test]
    fn a_profile_with_no_id_is_left_out() {
        let (new, old) = with(|l| {
            let p = l.iter_mut().find(|x| x["kind"] == "profile").unwrap();
            p.as_object_mut().unwrap().remove("id");
        });
        assert_eq!(new["profiles"].as_array().unwrap().len(), 0);
        assert_eq!(old["profiles"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_shot_from_a_newer_build_is_left_out() {
        let (new, old) = with(|l| {
            l.iter_mut().find(|x| x["kind"] == "shot").unwrap()["formatVersion"] = json!(4);
        });
        assert_eq!(new["shots"].as_array().unwrap().len(), 0);
        assert_eq!(old["shots"].as_array().unwrap().len(), 1);
    }
}

/// A Merge stopped after its beans landed: the re-run's plan must not read the
/// beans it added as this device's own bag, or the shots on them lose their
/// debit, and the re-run ends somewhere a clean run doesn't.
#[test]
fn beans_a_restore_added_dont_zero_its_shots_debit() {
    let lines = vec![
        json!({ "kind": "crema-backup/v1", "createdAt": 1, "beanCount": 1, "shotCount": 1 }),
        json!({ "kind": "bean", "id": "new-1", "name": "New", "roasterId": null }),
    ];
    let mut lines = lines;
    let shot = lines_of(include_bytes!("fixtures/backup/web-backup.crema.jsonl"))
        .into_iter()
        .find(|l| l["kind"] == "shot")
        .map(|mut s| {
            s["id"] = json!("sb2");
            s["bean"] = json!({ "beanId": "new-1", "name": "New" });
            s
        })
        .unwrap();
    lines.push(shot);
    let bytes = to_bytes(&lines);
    let plan = |added: &[&str]| {
        let local: LocalState = serde_json::from_value(json!({
            "shell": "web",
            "beans": ["new-1"],
            "addedBeans": added,
        }))
        .unwrap();
        plan_restore(
            &scan_backup_bytes(&bytes),
            &local,
            RestoreMode::Merge,
            RestoreOpts::default(),
        )
    };
    assert_eq!(
        plan(&[]).shots.zero_debit,
        vec!["sb2".to_owned()],
        "a bag that was here already"
    );
    assert!(
        plan(&["new-1"]).shots.zero_debit.is_empty(),
        "the restore's own bean"
    );
}

/// History's cap counts unpinned rows only (#311): a device full of pinned rows
/// still has room, and a pinned backup row always fits.
#[test]
fn merge_room_counts_unpinned_rows_only() {
    let shot = lines_of(include_bytes!("fixtures/backup/web-backup.crema.jsonl"))
        .into_iter()
        .find(|l| l["kind"] == "shot")
        .unwrap();
    let with = |id: &str, pinned: bool, at: i64| {
        let mut s = shot.clone();
        s["id"] = json!(id);
        s["completedAt"] = json!(at);
        if pinned {
            s["pinned"] = json!(true);
        }
        s
    };
    let bytes = to_bytes(&[
        json!({ "kind": "crema-backup/v1", "createdAt": 1, "shotCount": 3 }),
        with("n1", false, 3),
        with("n2", false, 2),
        with("np", true, 1),
    ]);
    let local: LocalState = serde_json::from_value(json!({
        "shell": "web",
        "historyCapacity": 2,
        "shots": [
            { "id": "p1", "hasSamples": true, "pinned": true },
            { "id": "p2", "hasSamples": true, "pinned": true },
            { "id": "u1", "hasSamples": true },
        ],
    }))
    .unwrap();
    let plan = plan_restore(
        &scan_backup_bytes(&bytes),
        &local,
        RestoreMode::Merge,
        RestoreOpts::default(),
    );
    // One unpinned row here leaves room for one more: the newest, and the pinned one besides.
    assert_eq!(plan.shots.add, vec!["n1".to_owned(), "np".to_owned()]);
    assert_eq!(plan.shots.not_added, 1);
}

// ── The confirm gate (#608) ────────────────────────────────────────────────

fn plan_of(bytes: &[u8], local: &LocalState, mode: RestoreMode, revive: bool) -> RestorePlan {
    plan_restore(
        &scan_backup_bytes(bytes),
        local,
        mode,
        RestoreOpts {
            revive_deleted: revive,
        },
    )
}

fn erase() -> ConfirmLevel {
    ConfirmLevel::Typed("ERASE".to_owned())
}

#[test]
fn replace_asks_for_the_typed_word() {
    assert_eq!(REPLACE_TYPED_WORD, "ERASE");
    for bytes in [WEB, ANDROID] {
        for local in [device_with_rows(), LocalState::default()] {
            let plan = plan_of(bytes, &local, RestoreMode::Replace, false);
            assert_eq!(plan.verdict, Verdict::Confirm);
            assert_eq!(plan.confirm, erase(), "{local:?}");
        }
    }
}

#[test]
fn a_refused_replace_still_asks_for_the_typed_word() {
    // A shell that missed the verdict still can't wipe on one tap.
    let plan = plan_of(
        &WEB[..WEB.len() / 2],
        &device_with_rows(),
        RestoreMode::Replace,
        false,
    );
    assert_eq!(plan.verdict, Verdict::Refused);
    assert_eq!(plan.confirm, erase());
}

#[test]
fn a_clean_merge_asks_nothing() {
    for bytes in [WEB, ANDROID] {
        let plan = plan_of(bytes, &LocalState::default(), RestoreMode::Merge, false);
        assert_eq!(plan.verdict, Verdict::Ok, "{:?}", plan.warnings);
        assert_eq!(plan.confirm, ConfirmLevel::None);
    }
}

#[test]
fn a_merge_whose_warnings_ask_asks() {
    let mut lines = lines_of(WEB);
    lines[0]["beanCount"] = json!(2);
    let plan = plan_of(
        &to_bytes(&lines),
        &LocalState::default(),
        RestoreMode::Merge,
        false,
    );
    assert_eq!(plan.verdict, Verdict::Confirm);
    assert_eq!(plan.confirm, ConfirmLevel::Ask);
}

#[test]
fn a_merge_with_shots_deleted_here_asks_and_bringing_them_back_does_not() {
    let local: LocalState = serde_json::from_value(json!({
        "shell": "web",
        "shots": [{ "id": "shot:web-1", "hasSamples": true, "deleted": true }],
    }))
    .unwrap();
    let plan = plan_of(WEB, &local, RestoreMode::Merge, false);
    assert_eq!(plan.shots.deleted_here, vec!["shot:web-1".to_owned()]);
    // Only noted, so the verdict alone would run it at once.
    assert_eq!(plan.verdict, Verdict::Ok);
    assert_eq!(plan.confirm, ConfirmLevel::Ask);

    let revived = plan_of(WEB, &local, RestoreMode::Merge, true);
    assert!(revived.shots.deleted_here.is_empty());
    assert_eq!(revived.verdict, Verdict::Ok);
    assert_eq!(revived.confirm, ConfirmLevel::None);

    let replace = plan_of(WEB, &local, RestoreMode::Replace, false);
    assert_eq!(replace.confirm, erase());
}

/// #956: Merge never brings back a shot deleted here whose row is gone; the
/// deleted-shots ledger proves which (#1013): by the shot's id, or for an
/// older entry without one, by its exact time and bag.
#[test]
fn a_merge_leaves_out_a_shot_on_the_deleted_shots_ledger() {
    let bytes = backup_shots(&[("shot:web-1", 1_700_000_000_250, Some("  Example Bag "))]);
    let by_id = entry(Some("shot:web-1"), 1_700_000_000_250, "example bag");
    // An entry from before ids were kept, whose time is the shot's exact ms.
    let older = entry(None, 1_700_000_000_250, "example bag");

    for e in [&by_id, &older] {
        for revive in [false, true] {
            let plan = plan_of(
                &bytes,
                &ledger(std::slice::from_ref(e), json!({})),
                RestoreMode::Merge,
                revive,
            );
            assert_eq!(
                plan.shots.deleted_left_out,
                ["shot:web-1"],
                "{e} revive {revive}"
            );
            assert!(plan.shots.add.is_empty() && plan.shots.revive.is_empty());
            assert!(plan.shots.deleted_here.is_empty());
            assert_eq!(plan.verdict, Verdict::Ok);
            assert_eq!(plan.confirm, ConfirmLevel::None);
        }
        // Replace makes the device the backup: the shot comes back.
        let replace = plan_of(
            &bytes,
            &ledger(std::slice::from_ref(e), json!({})),
            RestoreMode::Replace,
            false,
        );
        assert_eq!(replace.shots.add, ["shot:web-1"]);
        assert!(replace.shots.deleted_left_out.is_empty());
    }

    // An older entry's coarse key (the second), another bag, or another id is
    // another shot.
    for e in [
        entry(None, 1_700_000_000_000, "example bag"),
        entry(None, 1_700_000_000_250, "other bag"),
        entry(Some("shot:web-9"), 1_700_000_000_250, "example bag"),
    ] {
        let plan = plan_of(
            &bytes,
            &ledger(std::slice::from_ref(&e), json!({})),
            RestoreMode::Merge,
            false,
        );
        assert_eq!(plan.shots.add, ["shot:web-1"], "{e}");
        assert!(plan.shots.deleted_left_out.is_empty());
    }

    // A live row with the id is kept, and a tombstone is offered back as
    // before: the ledger only speaks for a shot with no row here.
    let live = ledger(
        std::slice::from_ref(&by_id),
        json!({ "shots": [{ "id": "shot:web-1", "hasSamples": true }] }),
    );
    let plan = plan_of(&bytes, &live, RestoreMode::Merge, false);
    assert_eq!(plan.shots.keep, 1);
    assert!(plan.shots.deleted_left_out.is_empty());
    let tombstone = ledger(
        &[by_id],
        json!({ "shots": [{ "id": "shot:web-1", "hasSamples": true, "deleted": true }] }),
    );
    let plan = plan_of(&bytes, &tombstone, RestoreMode::Merge, false);
    assert_eq!(plan.shots.deleted_here, ["shot:web-1"]);
    assert!(plan.shots.deleted_left_out.is_empty());
}

/// #1013: shot B, never deleted, in the same second as deleted shot A, on the
/// same bag, or both bagless, or one bagless and one on a blank name. The
/// ledger's entry for A (with its id, or as an older version wrote it, cut to
/// the second) never leaves B out, with or without bring-back.
#[test]
fn a_merge_never_leaves_out_a_shot_in_the_same_second_as_a_deleted_one() {
    let a_at = 1_700_000_000_100_u64;
    let b_at = 1_700_000_000_900_u64;
    for (a_bag, b_bag) in [
        (Some("Example Bag"), Some(" example bag ")),
        (None, None),
        (None, Some("   ")),
        (Some(""), None),
    ] {
        let a_name = a_bag.unwrap_or("").trim().to_lowercase();
        let entries = [
            entry(Some("shot:a"), a_at as i64, &a_name),
            // As an older version wrote A's entry: the second, no id.
            entry(None, 1_700_000_000_000, &a_name),
        ];
        let case = format!("{a_bag:?} {b_bag:?}");
        for revive in [false, true] {
            // Only B in the backup: it comes in.
            let only_b = backup_shots(&[("shot:b", b_at, b_bag)]);
            let plan = plan_of(
                &only_b,
                &ledger(&entries, json!({})),
                RestoreMode::Merge,
                revive,
            );
            assert_eq!(plan.shots.add, ["shot:b"], "{case} revive {revive}");
            assert!(plan.shots.deleted_left_out.is_empty(), "{case}");

            // Both: A stays out, B comes in.
            let both = backup_shots(&[("shot:a", a_at, a_bag), ("shot:b", b_at, b_bag)]);
            let plan = plan_of(
                &both,
                &ledger(&entries, json!({})),
                RestoreMode::Merge,
                revive,
            );
            assert_eq!(plan.shots.add, ["shot:b"], "{case} revive {revive}");
            assert_eq!(
                plan.shots.deleted_left_out,
                ["shot:a"],
                "{case} revive {revive}"
            );
            assert!(plan.shots.revive.is_empty());
        }
    }
}

/// #1013: a ledger that couldn't be read can't prove anything, so a Merge of
/// shots is refused instead of bringing deleted ones back. Replace still
/// runs, and a Merge with no shots isn't held up.
#[test]
fn a_merge_of_shots_is_refused_when_the_ledger_couldnt_be_read() {
    let bytes = backup_shots(&[("shot:web-1", 1_700_000_000_250, Some("Example Bag"))]);
    let unread = ledger(&[], json!({ "deletedShotsUnavailable": true }));
    for revive in [false, true] {
        let plan = plan_of(&bytes, &unread, RestoreMode::Merge, revive);
        assert_eq!(plan.verdict, Verdict::Refused);
        assert_eq!(plan.refusals[0].code, PlanCode::DeletedShotsUnavailable);
    }
    let replace = plan_of(&bytes, &unread, RestoreMode::Replace, false);
    assert!(
        replace
            .refusals
            .iter()
            .all(|n| n.code != PlanCode::DeletedShotsUnavailable),
        "{:?}",
        replace.refusals
    );
    assert_eq!(replace.shots.add, ["shot:web-1"]);

    let no_shots = backup_shots(&[]);
    let plan = plan_of(&no_shots, &unread, RestoreMode::Merge, false);
    assert!(
        plan.refusals
            .iter()
            .all(|n| n.code != PlanCode::DeletedShotsUnavailable)
    );
}

/// #1033 D: Replace during an unfinished recipe run would wipe the shots
/// the run owns, so it is refused before any write. Merge still runs.
#[test]
fn replace_is_refused_while_a_recipe_run_is_open() {
    let bytes = backup_shots(&[("shot:web-1", 1_700_000_000_250, Some("Example Bag"))]);
    let open = ledger(&[], json!({ "recipeRunOpen": true }));
    let replace = plan_of(&bytes, &open, RestoreMode::Replace, false);
    assert_eq!(replace.verdict, Verdict::Refused);
    assert_eq!(replace.refusals[0].code, PlanCode::RecipeRunOpen);
    let merge = plan_of(&bytes, &open, RestoreMode::Merge, false);
    assert!(
        merge
            .refusals
            .iter()
            .all(|n| n.code != PlanCode::RecipeRunOpen),
        "{:?}",
        merge.refusals
    );
    let closed = plan_of(&bytes, &ledger(&[], json!({})), RestoreMode::Replace, false);
    assert!(
        closed
            .refusals
            .iter()
            .all(|n| n.code != PlanCode::RecipeRunOpen)
    );
}

/// The web fixture with its one shot line replaced by `shots`: `(id, completed
/// ms, bag name)`, `None` for a bagless shot.
fn backup_shots(shots: &[(&str, u64, Option<&str>)]) -> Vec<u8> {
    let lines = lines_of(WEB);
    let template = lines.iter().find(|l| l["kind"] == "shot").unwrap().clone();
    let mut out: Vec<Value> = Vec::new();
    for line in lines {
        if line["kind"] == "shot" {
            for &(id, at, bag) in shots {
                let mut shot = template.clone();
                shot["id"] = json!(id);
                shot["completedAt"] = json!(at);
                match bag {
                    Some(name) => shot["bean"]["name"] = json!(name),
                    None => shot["bean"] = Value::Null,
                }
                out.push(shot);
            }
        } else {
            out.push(line);
        }
    }
    out[0]["shotCount"] = json!(shots.len());
    to_bytes(&out)
}

/// One deleted-shots ledger entry; `id` `None` is one written before ids.
fn entry(id: Option<&str>, completed_at: i64, bean_name: &str) -> Value {
    let mut e = json!({ "completedAt": completed_at, "beanName": bean_name, "deletedAt": 1_700_000_500_000_i64 });
    if let Some(id) = id {
        e["shotId"] = json!(id);
    }
    e
}

/// A web device holding `entries` on its ledger, plus `extra` fields.
fn ledger(entries: &[Value], extra: Value) -> LocalState {
    let mut local = json!({ "shell": "web", "deletedShots": entries });
    for (k, v) in extra.as_object().unwrap() {
        local[k] = v.clone();
    }
    serde_json::from_value(local).unwrap()
}

#[test]
fn a_refused_merge_asks_nothing() {
    let plan = plan_of(
        b"hello\n",
        &LocalState::default(),
        RestoreMode::Merge,
        false,
    );
    assert_eq!(plan.verdict, Verdict::Refused);
    assert_eq!(plan.confirm, ConfirmLevel::None);
}

/// Every matrix case, both modes: Replace always asks for the word, a Merge
/// never does, and a Merge runs at once only when nothing needs saying.
#[test]
fn every_matrix_plan_has_the_gate_its_mode_and_report_need() {
    let matrix: Value = serde_json::from_str(MATRIX).unwrap();
    for case in matrix["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let (bytes, _) = backup_of(&case["backup"]);
        let local: LocalState = serde_json::from_value(case["local"].clone()).unwrap();
        for mode in [RestoreMode::Merge, RestoreMode::Replace] {
            for revive in [false, true] {
                let plan = plan_of(&bytes, &local, mode, revive);
                let quiet = plan.verdict == Verdict::Ok && plan.shots.deleted_here.is_empty();
                let want = match mode {
                    RestoreMode::Replace => erase(),
                    RestoreMode::Merge if plan.verdict == Verdict::Refused || quiet => {
                        ConfirmLevel::None
                    }
                    RestoreMode::Merge => ConfirmLevel::Ask,
                };
                assert_eq!(plan.confirm, want, "{name}: {mode:?}, revive {revive}");
            }
        }
    }
}

// ── Flow calibration (#673) ────────────────────────────────────────────────

/// The flow-calibration ledger rides a backup as one opaque line, and the plan
/// applies it on Replace or into an empty ledger, and merges it into a
/// ledger with rows (#697).
#[test]
fn the_flow_calibration_ledger_rides_a_backup() {
    use de1_domain::backup_plan::PlanAction;
    let ledger = json!({ "machines": { "1790": { "rows": [], "nextSeq": 3, "checks": {} } } });
    let built = export_backup_jsonl_from_json(
        &json!({ "flowCalibration": ledger }).to_string(),
        1,
        "t",
        "t",
    )
    .unwrap();
    assert!(
        built.jsonl.contains(r#""kind":"flowCalibration""#),
        "{}",
        built.jsonl
    );
    let bytes = built.jsonl.as_bytes();
    let m = scan_backup_bytes(bytes);
    assert!(m.has_flow_calibration && m.problems.is_empty(), "{m:?}");
    // Read back verbatim, `kind` stripped, by both readers.
    assert_eq!(
        import_backup_bytes(bytes).flow_calibration,
        Some(ledger.clone())
    );
    assert_eq!(
        parse_backup_jsonl(&built.jsonl).flow_calibration,
        Some(ledger.clone())
    );
    let line = built.jsonl.lines().nth(1).unwrap();
    assert!(matches!(
        parse_backup_line(line.as_bytes()),
        Ok(BackupLine::Singleton(_, v)) if v == ledger
    ));

    let plan = |rows: Option<u32>, mode| {
        let mut local = device_with_rows();
        local.flow_calibration_rows = rows;
        let p = plan_restore(&m, &local, mode, RestoreOpts::default());
        (p.flow_calibration, p.flow_calibration_merge)
    };
    assert_eq!(
        plan(Some(0), RestoreMode::Merge),
        (PlanAction::Apply, false)
    );
    assert_eq!(plan(Some(4), RestoreMode::Merge), (PlanAction::Apply, true));
    assert_eq!(
        plan(None, RestoreMode::Merge),
        (PlanAction::Keep, false),
        "not reported"
    );
    assert_eq!(
        plan(Some(4), RestoreMode::Replace),
        (PlanAction::Apply, false)
    );
    // A backup without the line keeps the device's.
    let plain = scan_backup_bytes(WEB);
    assert!(!plain.has_flow_calibration);
    assert_eq!(
        plan_restore(
            &plain,
            &device_with_rows(),
            RestoreMode::Replace,
            RestoreOpts::default()
        )
        .flow_calibration,
        PlanAction::Keep
    );
}

// ── Deleted shots (#944, X28) ──────────────────────────────────────────────

/// The deleted-shots ledger rides a backup as one line, after the other
/// settings-like lines; the plan applies it in either mode, and applying it
/// adds the backup's entries to the device's through `record_deleted_shots`.
#[test]
fn the_deleted_shots_ledger_rides_a_backup() {
    use de1_domain::backup_plan::PlanAction;
    use de1_domain::deleted_shots::{DeletedShot, RecordDeletedInput, record_deleted_shots};
    let entries = json!([
        { "completedAt": 1_700_000_123_000_i64, "beanName": "sample bag", "deletedAt": 20 },
        { "completedAt": 1_700_000_456_000_i64, "beanName": "", "deletedAt": 10 }
    ]);
    let built = export_backup_jsonl_from_json(
        &json!({
            "flowCalibration": { "machines": {} },
            // An entry that isn't one is left out, not the line.
            "deletedShots": { "entries": [entries[0], entries[1], { "completedAt": "soon" }] }
        })
        .to_string(),
        1,
        "t",
        "t",
    )
    .unwrap();
    let lines: Vec<&str> = built.jsonl.lines().collect();
    assert!(
        lines[1].contains(r#""kind":"flowCalibration""#),
        "{}",
        built.jsonl
    );
    assert!(
        lines[2].contains(r#""kind":"deletedShots""#),
        "{}",
        built.jsonl
    );
    let line_value = json!({ "entries": entries });
    let bytes = built.jsonl.as_bytes();
    let m = scan_backup_bytes(bytes);
    assert!(m.has_deleted_shots && m.problems.is_empty(), "{m:?}");
    assert_eq!(
        import_backup_bytes(bytes).deleted_shots,
        Some(line_value.clone())
    );
    assert_eq!(
        parse_backup_jsonl(&built.jsonl).deleted_shots,
        Some(line_value.clone())
    );
    // The line-by-line writer writes the same line.
    let prelude = de1_domain::crema_jsonl::backup_prelude_jsonl(
        &json!({ "deletedShots": { "entries": entries } }).to_string(),
        0,
        0,
        1,
        "t",
        "t",
    )
    .unwrap();
    assert!(
        prelude
            .jsonl
            .lines()
            .nth(1)
            .unwrap()
            .contains(r#""kind":"deletedShots""#)
    );
    // A read backup's line goes back in as it is.
    let again = export_backup_jsonl_from_json(
        &json!({ "deletedShots": line_value }).to_string(),
        1,
        "t",
        "t",
    )
    .unwrap();
    assert_eq!(again.jsonl.lines().nth(1), Some(lines[2]));
    // An empty ledger writes no line.
    let empty = export_backup_jsonl_from_json(
        &json!({ "deletedShots": { "entries": [] } }).to_string(),
        1,
        "t",
        "t",
    )
    .unwrap();
    assert!(!empty.jsonl.contains("deletedShots"));

    for mode in [RestoreMode::Merge, RestoreMode::Replace] {
        assert_eq!(
            plan_restore(&m, &device_with_rows(), mode, RestoreOpts::default()).deleted_shots,
            PlanAction::Apply,
            "{mode:?}"
        );
        let plain = scan_backup_bytes(WEB);
        assert!(!plain.has_deleted_shots);
        assert_eq!(
            plan_restore(&plain, &device_with_rows(), mode, RestoreOpts::default()).deleted_shots,
            PlanAction::Keep,
            "{mode:?}: no line keeps the device's"
        );
    }

    // Applying: the device's ledger and the backup's, one entry per key, the
    // newer delete kept, re-keyed by the core.
    let backup: Vec<DeletedShot> = serde_json::from_value(entries).unwrap();
    let device = vec![
        DeletedShot {
            completed_at: 1_700_000_123_000,
            bean_name: "sample bag".into(),
            deleted_at: 30,
            shot_id: None,
        },
        DeletedShot {
            completed_at: 1_700_000_999_000,
            bean_name: "other bag".into(),
            deleted_at: 5,
            shot_id: None,
        },
    ];
    let merged = record_deleted_shots(&RecordDeletedInput {
        ledger: device,
        deleted: Vec::new(),
        now_ms: 100,
        restored: backup,
    });
    assert_eq!(
        merged
            .iter()
            .map(|e| (e.completed_at, e.deleted_at))
            .collect::<Vec<_>>(),
        vec![
            (1_700_000_123_000, 30),
            (1_700_000_456_000, 10),
            (1_700_000_999_000, 5)
        ]
    );
}

/// A deleted-shots line with an entry that isn't one is a bad line: the
/// device's ledger is kept whole.
#[test]
fn a_corrupt_deleted_shots_line_keeps_the_devices() {
    use de1_domain::backup_plan::PlanAction;
    let mut lines = lines_of(WEB);
    lines.push(json!({ "kind": "deletedShots", "entries": [{ "completedAt": "soon" }] }));
    let bytes = to_bytes(&lines);
    let m = scan_backup_bytes(&bytes);
    assert!(!m.has_deleted_shots);
    assert_eq!(m.bad_lines, 1);
    assert_eq!(import_backup_bytes(&bytes).deleted_shots, None);
    assert_eq!(
        plan_restore(
            &m,
            &device_with_rows(),
            RestoreMode::Replace,
            RestoreOpts::default()
        )
        .deleted_shots,
        PlanAction::Keep
    );
}

/// A backup ledger the core can't read keeps the device's ledger, whatever
/// the mode, with a warning: not a bad line, so a Replace still runs (#697).
#[test]
fn a_corrupt_backup_ledger_keeps_the_devices() {
    use de1_domain::backup_plan::{PlanAction, PlanCode, Verdict};
    let mut lines = lines_of(WEB);
    lines.push(json!({ "kind": "flowCalibration", "machines": [1, 2] }));
    let bytes = to_bytes(&lines);
    let m = scan_backup_bytes(&bytes);
    assert!(!m.has_flow_calibration);
    assert!(m.flow_calibration_unreadable);
    assert_eq!(m.bad_lines, 0);
    assert_eq!(import_backup_bytes(&bytes).flow_calibration, None);
    for mode in [RestoreMode::Merge, RestoreMode::Replace] {
        let mut local = device_with_rows();
        local.flow_calibration_rows = Some(0);
        let plan = plan_restore(&m, &local, mode, RestoreOpts::default());
        assert_eq!(plan.flow_calibration, PlanAction::Keep, "{mode:?}");
        assert_ne!(
            plan.verdict,
            Verdict::Refused,
            "{mode:?}: {:?}",
            plan.refusals
        );
        assert!(
            plan.warnings
                .iter()
                .any(|w| w.code == PlanCode::FlowCalibrationKept),
            "{mode:?}: {:?}",
            plan.warnings
        );
    }
}
