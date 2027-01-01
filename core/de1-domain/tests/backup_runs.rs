//! The portable run line is deliberately opaque, including unknown kinds and
//! the original record's bytes. Scanning validates identity only.
use de1_domain::backup_plan::{BackupImport, BackupLine, BackupRecord, RowStore};
use de1_domain::{
    backup_prelude_jsonl, backup_run_line, backup_tail_jsonl, export_backup_jsonl_from_json,
    import_backup_bytes, parse_backup_jsonl, parse_backup_line, scan_backup_bytes,
};
use serde_json::json;

const OPAQUE: &str = r#"{ "id": "run:future", "kind": "later", "status": {"later":true}, "updatedAt": 20, "extra": [1, null] }"#;

#[test]
fn full_and_streaming_backups_keep_the_raw_run() {
    let envelope = json!({"runs":[OPAQUE]}).to_string();
    let full = export_backup_jsonl_from_json(&envelope, 50, "example", "Example device").unwrap();
    let prelude = backup_prelude_jsonl(&envelope, 0, 0, 50, "example", "Example device").unwrap();
    let tail = backup_tail_jsonl(&envelope, Vec::new()).unwrap();
    assert_eq!(full.jsonl, prelude.jsonl + &tail);
    let scan = scan_backup_bytes(full.jsonl.as_bytes());
    assert_eq!(scan.runs, ["run:future"]);
    assert!(scan.carries(RowStore::Runs));
    assert_eq!(scan.header.unwrap().run_count, Some(1));
    assert!(scan.count_mismatches.is_empty());
    assert_eq!(import_backup_bytes(full.jsonl.as_bytes()).runs, [OPAQUE]);
    assert_eq!(parse_backup_jsonl(&full.jsonl).runs, [OPAQUE]);
}

#[test]
fn every_version_is_returned_to_the_timestamp_ordered_merge() {
    let later = OPAQUE.replace("20", "30");
    let earlier = OPAQUE.replace("20", "10");
    let mut import = BackupImport::new();
    for raw in [OPAQUE, &later, &earlier] {
        let line = backup_run_line(raw).unwrap();
        let BackupLine::Run(record, id) = parse_backup_line(line.as_bytes()).unwrap() else {
            panic!("not run")
        };
        assert_eq!(record, raw);
        assert_eq!(id, "run:future");
        let Some(BackupRecord::Run { row_json }) = import.push_line(line.as_bytes()) else {
            panic!("run version dropped")
        };
        assert_eq!(row_json, raw);
    }
}

#[test]
fn malformed_identity_is_a_bad_line_not_a_valid_run() {
    for raw in ["{}", "not json", r#"{"id":"  "}"#] {
        assert!(backup_run_line(raw).is_err());
        let bad = json!({"kind":"run","rowJson":raw}).to_string();
        assert!(parse_backup_line(bad.as_bytes()).is_err());
    }
}

#[test]
fn run_backup_refuses_a_shell_without_run_storage() {
    use de1_domain::backup_plan::{
        LocalState, PlanCode, RestoreMode, RestoreOpts, Verdict, plan_restore,
    };
    let line = backup_run_line(OPAQUE).unwrap();
    let manifest = scan_backup_bytes(line.as_bytes());
    for mode in [RestoreMode::Merge, RestoreMode::Replace] {
        let local = LocalState::default();
        let refused = plan_restore(&manifest, &local, mode, RestoreOpts::default());
        assert_eq!(refused.verdict, Verdict::Refused);
        assert!(refused.refusals.iter().any(|n| n.code == PlanCode::StoreUnavailable && n.store.as_deref() == Some("runs")));
        let supported = LocalState {
            runs: Some(vec![]),
            ..local
        };
        assert!(
            !plan_restore(&manifest, &supported, mode, RestoreOpts::default())
                .refusals
                .iter()
                .any(|n| n.store.as_deref() == Some("runs"))
        );
    }
}
