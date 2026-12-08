//! The bean-library archives (#612, #613): export goldens, round trips,
//! re-imports, partial and damaged archives, and older files.
//!
//! The goldens (`tests/fixtures/archives/*.golden.json`) hold each format's
//! entry names and main document for `archives/library.json`; web's
//! `archive.vitest.ts` replays the same files through the shell's export and
//! zip writer, and Android's export test will too. Regenerate with
//! `UPDATE_ARCHIVE_GOLDENS=1 cargo test -p de1-domain --test archive_plan`
//! and read the diff.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use de1_domain::archive_plan::{
    ArchiveEntry, ArchiveFormat, ArchiveImport, ArchivePhoto, ArchivePhotoBindInput,
    ArchiveRefusalCode, ArchiveZip, BcArchiveImportInput, BcArchiveInput, ImportedShotInput,
    LibraryArchiveImportInput, LibraryArchiveInput, ShotKey, archive_photo_binds,
    archive_read_plan, archive_zip_read_plan, bc_archive_import_with, bc_archive_plan,
    imported_shot_plan, library_archive_import, library_archive_plan,
};
use de1_domain::bean::{Bean, Roaster};
use de1_domain::bean_import::merge_library_import;
use de1_domain::grinder::Grinder;
use serde_json::{Value, json};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn library_json() -> Value {
    let text = fs::read_to_string(fixtures().join("archives/library.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn library_input() -> LibraryArchiveInput {
    serde_json::from_value(library_json()).unwrap()
}

fn bc_input() -> BcArchiveInput {
    serde_json::from_value(library_json()).unwrap()
}

fn names(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
}

/// Sequential roaster ids, so an import is deterministic.
fn minter() -> impl FnMut() -> String {
    let mut n = 0;
    move || {
        n += 1;
        format!("roaster:minted-{n}")
    }
}

fn check_golden(file: &str, got: &Value) {
    let path = fixtures().join("archives").join(file);
    if std::env::var_os("UPDATE_ARCHIVE_GOLDENS").is_some() {
        fs::write(&path, serde_json::to_string_pretty(got).unwrap() + "\n").unwrap();
    }
    let want: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        got, &want,
        "{file} differs; regenerate with UPDATE_ARCHIVE_GOLDENS=1 and read the diff"
    );
}

// ── Export goldens ──────────────────────────────────────────────────────

#[test]
fn beanconqueror_export_matches_its_golden() {
    let plan = bc_archive_plan(&bc_input()).unwrap();
    let mut entries = vec![plan.main_entry.clone()];
    entries.extend(plan.photo_entries.iter().map(|e| e.entry.clone()));
    let main: Value = serde_json::from_str(&plan.main_json).unwrap();
    check_golden(
        "beanconqueror.golden.json",
        &json!({ "entries": entries, "main": main }),
    );
    assert_eq!((plan.bag_count, plan.brew_count), (3, 2));
}

#[test]
fn crema_library_export_matches_its_golden() {
    let plan = library_archive_plan(&library_input());
    let mut entries = vec![plan.jsonl_entry.clone()];
    entries.extend(plan.image_entries.iter().map(|e| e.entry.clone()));
    let lines: Vec<Value> = plan
        .jsonl
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    check_golden(
        "crema-library.golden.json",
        &json!({ "entries": entries, "main": lines }),
    );
    assert_eq!((plan.bag_count, plan.roaster_count), (3, 1));
}

#[test]
fn beanconqueror_export_carries_live_bags_and_brews_and_only_held_photos() {
    let plan = bc_archive_plan(&bc_input()).unwrap();
    let main: Value = serde_json::from_str(&plan.main_json).unwrap();
    let beans = main["BEANS"].as_array().unwrap();
    let uuids: Vec<&str> = beans
        .iter()
        .map(|b| b["config"]["uuid"].as_str().unwrap())
        .collect();
    // The deleted bag stays out.
    assert_eq!(uuids, ["a", "b", "c"]);
    // A Crema-only bag gets a minted name; a Beanconqueror bag keeps its own;
    // a bag whose photo isn't held names none.
    assert_eq!(beans[0]["attachments"], json!(["photo_a.jpg"]));
    assert_eq!(beans[1]["attachments"], json!(["photo_bc-b.jpg"]));
    assert_eq!(beans[2]["attachments"], json!([]));
    assert_eq!(
        beans[1]["qr_code"], "Q-B",
        "unmapped Beanconqueror fields survive"
    );
    assert_eq!(
        plan.photo_entries,
        [
            ArchiveEntry {
                bean_id: "bean:a".into(),
                entry: "photo_a.jpg".into()
            },
            ArchiveEntry {
                bean_id: "bean:b".into(),
                entry: "photo_bc-b.jpg".into()
            },
        ]
    );
    // Every live shot, the deleted one out.
    let brews = main["BREWS"].as_array().unwrap();
    assert_eq!(brews.len(), 2);
    assert_eq!(brews[0]["bean"], "a");
    assert_eq!(brews[1]["bean"], "b");
}

#[test]
fn beanconqueror_export_never_writes_an_unsafe_or_repeated_photo_name() {
    let mut input = bc_input();
    // A stash name with a path (an imported file could carry one), and a
    // second bag stashing the same name as bag b.
    input.beans[0].metadata = json!({ "beanconqueror": { "photo_filenames": ["../../evil.jpg"] } });
    input.beans[2].metadata = json!({ "beanconqueror": { "photo_filenames": ["photo_bc-b.jpg"] } });
    input.photo_bean_ids = vec!["bean:a".into(), "bean:b".into(), "bean:c".into()];
    let plan = bc_archive_plan(&input).unwrap();
    let entries: Vec<&str> = plan
        .photo_entries
        .iter()
        .map(|e| e.entry.as_str())
        .collect();
    assert_eq!(entries, ["photo_a.jpg", "photo_bc-b.jpg", "photo_c.jpg"]);
    let main: Value = serde_json::from_str(&plan.main_json).unwrap();
    assert_eq!(main["BEANS"][2]["attachments"], json!(["photo_c.jpg"]));
}

#[test]
fn library_export_leaves_out_deleted_bags_and_unsafe_image_names() {
    let mut input = library_input();
    input.beans[1].id = "bean:../x".into();
    input.photo_bean_ids.push("bean:../x".into());
    let plan = library_archive_plan(&input);
    let entries: Vec<&str> = plan
        .image_entries
        .iter()
        .map(|e| e.entry.as_str())
        .collect();
    assert_eq!(entries, ["images/bean:a"]);
    assert!(!plan.jsonl.contains("Deleted bag"));
}

// ── Round trips ─────────────────────────────────────────────────────────

/// The Beanconqueror archive as a reader sees it: entry names plus the main
/// file's text.
fn bc_archive_texts() -> (BcArchiveImportInput, Vec<String>) {
    let plan = bc_archive_plan(&bc_input()).unwrap();
    let mut entries = vec![plan.main_entry.clone()];
    entries.extend(plan.photo_entries.iter().map(|e| e.entry.clone()));
    let read = archive_read_plan(&entries).plan.unwrap();
    assert_eq!(read.format, ArchiveFormat::Beanconqueror);
    let input = BcArchiveImportInput {
        texts: HashMap::from([(read.main_entry.clone(), plan.main_json)]),
        photo_files: read.photo_entries.clone(),
        now_ms: 1_795_000_000_000,
    };
    (input, entries)
}

#[test]
fn beanconqueror_export_imports_back_with_brews_and_photos() {
    let (input, _) = bc_archive_texts();
    let import = bc_archive_import_with(&input, minter());
    assert!(import.refusal.is_none());
    let plan = import.plan.unwrap();
    let ids: Vec<&str> = plan.beans.iter().map(|b| b.id.as_str()).collect();
    assert_eq!(ids, ["bean:a", "bean:b", "bean:c"]);
    assert_eq!(plan.shots.len(), 2, "every live shot comes back as a brew");
    assert_eq!(plan.shots[0].bean_id.as_deref(), Some("bean:a"));
    assert_eq!(plan.shots[1].bean_name, "Gesha Village");
    assert_eq!(
        import.photos,
        [
            ArchivePhoto {
                bean_id: "bean:a".into(),
                source: "photo_a.jpg".into()
            },
            ArchivePhoto {
                bean_id: "bean:b".into(),
                source: "photo_bc-b.jpg".into()
            },
        ]
    );
    assert_eq!(import.unbound_photos, 0);
}

fn library_archive_import_of(input: &LibraryArchiveInput) -> ArchiveImport {
    let plan = library_archive_plan(input);
    let mut entries = vec![plan.jsonl_entry.clone()];
    entries.extend(plan.image_entries.iter().map(|e| e.entry.clone()));
    let read = archive_read_plan(&entries).plan.unwrap();
    assert_eq!(read.format, ArchiveFormat::CremaLibrary);
    assert_eq!(read.main_entry, "crema.jsonl");
    library_archive_import(&LibraryArchiveImportInput {
        entry: read.main_entry,
        jsonl: plan.jsonl,
        image_entries: read.image_entries,
    })
}

#[test]
fn crema_library_export_imports_back_whole() {
    let input = library_input();
    let import = library_archive_import_of(&input);
    assert!(import.refusal.is_none());
    let plan = import.plan.unwrap();
    let live: Vec<&Bean> = input
        .beans
        .iter()
        .filter(|b| b.deleted_at.is_none())
        .collect();
    assert_eq!(
        plan.beans.iter().collect::<Vec<_>>(),
        live,
        "bags round-trip exactly"
    );
    assert_eq!(plan.roasters, input.roasters);
    assert_eq!(plan.grinders.len(), 1);
    let bound: Vec<(&str, &str)> = import
        .photos
        .iter()
        .map(|p| (p.bean_id.as_str(), p.source.as_str()))
        .collect();
    assert_eq!(
        bound,
        [("bean:a", "images/bean:a"), ("bean:b", "images/bean:b")]
    );
}

// ── Importing the same archive twice ────────────────────────────────────

/// A shell's library and history, applied the way both shells apply an
/// import: merge, land the new shots, bind the photos.
#[derive(Default)]
struct Library {
    beans: Vec<Bean>,
    roasters: Vec<Roaster>,
    grinders: Vec<Grinder>,
    /// (completedAt, bean name) per stored shot.
    shots: Vec<(u64, Option<String>)>,
    /// bean id → photo source.
    photos: HashMap<String, String>,
}

/// What one import changed.
#[derive(Debug, PartialEq, Eq)]
struct Landed {
    new_beans: usize,
    updated_beans: usize,
    new_roasters: usize,
    shots: usize,
    shot_duplicates: u32,
    photos: usize,
}

impl Library {
    fn apply(&mut self, import: &ArchiveImport) -> Landed {
        let plan = import.plan.as_ref().expect("not refused");
        let merge = merge_library_import(
            &plan.beans,
            &plan.roasters,
            &plan.grinders,
            &self.beans,
            &self.roasters,
            &self.grinders,
        );
        let shot_plan = imported_shot_plan(&ImportedShotInput {
            incoming: plan
                .shots
                .iter()
                .map(|s| ShotKey {
                    completed_at: s.stored_shot.completed_at,
                    bean_name: Some(s.bean_name.clone()),
                })
                .collect(),
            existing: self
                .shots
                .iter()
                .map(|(at, name)| ShotKey {
                    completed_at: *at,
                    bean_name: name.clone(),
                })
                .collect(),
            deleted: Vec::new(),
        });
        let imported: Vec<String> = merge
            .new_beans
            .iter()
            .chain(&merge.updated_beans)
            .map(|b| b.id.clone())
            .collect();
        let binds = archive_photo_binds(&ArchivePhotoBindInput {
            photos: import.photos.clone(),
            bean_id_remap: merge.bean_id_remap.clone(),
            imported_bean_ids: imported,
            library_beans_without_photo: self
                .beans
                .iter()
                .filter(|b| b.deleted_at.is_none() && !self.photos.contains_key(&b.id))
                .map(|b| b.id.clone())
                .collect(),
        });
        for b in merge.updated_beans.iter().chain(&merge.new_beans) {
            self.beans.retain(|x| x.id != b.id);
            self.beans.push(b.clone());
        }
        for r in merge.updated_roasters.iter().chain(&merge.new_roasters) {
            self.roasters.retain(|x| x.id != r.id);
            self.roasters.push(r.clone());
        }
        self.grinders.extend(merge.new_grinders.iter().cloned());
        for &i in &shot_plan.keep {
            let s = &plan.shots[i as usize];
            self.shots
                .push((s.stored_shot.completed_at, Some(s.bean_name.clone())));
        }
        for bind in &binds.binds {
            self.photos
                .insert(bind.bean_id.clone(), bind.source.clone());
        }
        Landed {
            new_beans: merge.new_beans.len(),
            updated_beans: merge.updated_beans.len(),
            new_roasters: merge.new_roasters.len(),
            shots: shot_plan.keep.len(),
            shot_duplicates: shot_plan.duplicates,
            photos: binds.binds.len(),
        }
    }
}

#[test]
fn a_beanconqueror_archive_imported_twice_lands_once() {
    let (input, _) = bc_archive_texts();
    let mut lib = Library::default();
    let first = lib.apply(&bc_archive_import_with(&input, minter()));
    assert_eq!(
        first,
        Landed {
            new_beans: 3,
            updated_beans: 0,
            new_roasters: 1,
            shots: 2,
            shot_duplicates: 0,
            photos: 2
        }
    );
    // A second run mints different roaster ids and a later `now`: still nothing new.
    let mut again = input.clone();
    again.now_ms += 60_000;
    let second = lib.apply(&bc_archive_import_with(&again, || "roaster:other".into()));
    assert_eq!(
        second,
        Landed {
            new_beans: 0,
            updated_beans: 0,
            new_roasters: 0,
            shots: 0,
            shot_duplicates: 2,
            photos: 0
        }
    );
    assert_eq!(lib.beans.len(), 3);
    assert_eq!(lib.shots.len(), 2);
    assert_eq!(lib.roasters.len(), 1);
    assert_eq!(lib.photos.len(), 2);
}

#[test]
fn re_importing_a_beanconqueror_file_keeps_edits_and_deletions_made_here() {
    let (input, _) = bc_archive_texts();
    let mut lib = Library::default();
    lib.apply(&bc_archive_import_with(&input, minter()));
    // Edited here after the first import, a moment later.
    let edited = lib.beans.iter_mut().find(|b| b.id == "bean:a").unwrap();
    edited.remaining = 42.0;
    edited.updated_at = input.now_ms + 1;
    // And one bag deleted here.
    let deleted = lib.beans.iter_mut().find(|b| b.id == "bean:b").unwrap();
    deleted.deleted_at = Some(input.now_ms + 1);
    // The same file a day later: its bags are as old as their records.
    let mut later = input.clone();
    later.now_ms += 86_400_000;
    let again = lib.apply(&bc_archive_import_with(&later, minter()));
    assert_eq!((again.new_beans, again.updated_beans), (0, 0));
    let a = lib.beans.iter().find(|b| b.id == "bean:a").unwrap();
    assert!(
        (a.remaining - 42.0).abs() < f32::EPSILON,
        "the edit survives"
    );
    let b = lib.beans.iter().find(|b| b.id == "bean:b").unwrap();
    assert!(b.deleted_at.is_some(), "the deleted bag stays deleted");
}

#[test]
fn a_crema_library_imported_twice_lands_once() {
    let import = library_archive_import_of(&library_input());
    let mut lib = Library::default();
    let first = lib.apply(&import);
    assert_eq!(
        (first.new_beans, first.new_roasters, first.photos),
        (3, 1, 2)
    );
    let second = lib.apply(&import);
    assert_eq!(
        second,
        Landed {
            new_beans: 0,
            updated_beans: 0,
            new_roasters: 0,
            shots: 0,
            shot_duplicates: 0,
            photos: 0
        }
    );
    assert_eq!(
        (lib.beans.len(), lib.roasters.len(), lib.photos.len()),
        (3, 1, 2)
    );
}

#[test]
fn a_rerun_after_the_photos_failed_finishes_them() {
    let (input, _) = bc_archive_texts();
    let mut lib = Library::default();
    lib.apply(&bc_archive_import_with(&input, minter()));
    // The first run's photo writes failed (quota, private mode).
    lib.photos.clear();
    let rerun = lib.apply(&bc_archive_import_with(&input, minter()));
    assert_eq!((rerun.new_beans, rerun.shots, rerun.photos), (0, 0, 2));
}

#[test]
fn a_bag_that_already_has_a_photo_keeps_it() {
    let import = library_archive_import_of(&library_input());
    let mut lib = Library::default();
    lib.apply(&import);
    lib.photos.insert("bean:a".into(), "mine".into());
    lib.apply(&import);
    assert_eq!(lib.photos["bean:a"], "mine");
}

// ── Partial and damaged archives ────────────────────────────────────────

fn refusal_code(import: &ArchiveImport) -> ArchiveRefusalCode {
    assert!(
        import.plan.is_none(),
        "a refused archive carries no records"
    );
    assert!(
        import.photos.is_empty(),
        "a refused archive carries no photos"
    );
    import.refusal.as_ref().expect("refused").code
}

fn library_import(jsonl: &str) -> ArchiveImport {
    library_archive_import(&LibraryArchiveImportInput {
        entry: "crema.jsonl".into(),
        jsonl: jsonl.into(),
        image_entries: vec![],
    })
}

fn exported_jsonl() -> String {
    library_archive_plan(&library_input()).jsonl
}

#[test]
fn a_library_cut_short_at_a_line_end_is_refused() {
    let jsonl = exported_jsonl();
    let lines: Vec<&str> = jsonl.lines().collect();
    let cut = lines[..lines.len() - 1].join("\n");
    let import = library_import(&cut);
    assert_eq!(refusal_code(&import), ArchiveRefusalCode::Truncated);
    let message = import.refusal.unwrap().message;
    assert!(message.contains("lists 3 bags but holds 2"), "{message}");
}

#[test]
fn a_library_cut_mid_line_is_refused() {
    let jsonl = exported_jsonl();
    let cut = &jsonl[..jsonl.len() - 40];
    let import = library_import(cut);
    assert_eq!(refusal_code(&import), ArchiveRefusalCode::Damaged);
    assert!(import.refusal.unwrap().message.contains("line 6"));
}

#[test]
fn a_damaged_record_refuses_the_whole_library() {
    // The lenient JSONL reader would skip this bag and import the rest.
    let jsonl = exported_jsonl().replacen("\"name\":\"Gesha Village\"", "\"name\":7", 1);
    assert_eq!(
        refusal_code(&library_import(&jsonl)),
        ArchiveRefusalCode::Damaged
    );
    let not_json = exported_jsonl() + "{not json\n";
    assert_eq!(
        refusal_code(&library_import(&not_json)),
        ArchiveRefusalCode::Damaged
    );
    let array_line = exported_jsonl() + "[1,2]\n";
    assert_eq!(
        refusal_code(&library_import(&array_line)),
        ArchiveRefusalCode::Damaged
    );
}

#[test]
fn a_header_after_records_or_twice_is_damaged() {
    let jsonl = exported_jsonl();
    let mut lines: Vec<&str> = jsonl.lines().collect();
    lines.swap(0, 1);
    assert_eq!(
        refusal_code(&library_import(&lines.join("\n"))),
        ArchiveRefusalCode::Damaged
    );
    let twice = format!("{}\n{jsonl}", jsonl.lines().next().unwrap());
    assert_eq!(
        refusal_code(&library_import(&twice)),
        ArchiveRefusalCode::Damaged
    );
}

#[test]
fn newer_formats_backups_and_empty_files_are_refused() {
    let newer = exported_jsonl().replacen("crema/v1", "crema/v2", 1);
    assert_eq!(
        refusal_code(&library_import(&newer)),
        ArchiveRefusalCode::NewerFormat
    );
    let backup = r#"{"kind":"crema-backup/v1","createdAt":1,"deviceLabel":"x"}"#;
    assert_eq!(
        refusal_code(&library_import(backup)),
        ArchiveRefusalCode::FullBackup
    );
    assert_eq!(
        refusal_code(&library_import("\n  \n")),
        ArchiveRefusalCode::Empty
    );
}

fn read_code(entries: &[&str]) -> ArchiveRefusalCode {
    let names: Vec<String> = entries.iter().map(|s| (*s).to_owned()).collect();
    let read = archive_read_plan(&names);
    assert!(read.plan.is_none());
    read.refusal.unwrap().code
}

#[test]
fn archives_without_a_main_file_or_with_two_are_refused() {
    assert_eq!(
        read_code(&["images/bean:a", "notes.txt"]),
        ArchiveRefusalCode::NotAnArchive
    );
    assert_eq!(read_code(&[]), ArchiveRefusalCode::NotAnArchive);
    assert_eq!(
        read_code(&["crema.jsonl", "old/crema.jsonl"]),
        ArchiveRefusalCode::DuplicateEntry
    );
    assert_eq!(
        read_code(&["backup.jsonl", "images/bean:a"]),
        ArchiveRefusalCode::FullBackup
    );
    assert_eq!(
        read_code(&["Beanconqueror.json", "x/beanconqueror.json"]),
        ArchiveRefusalCode::DuplicateEntry
    );
    // Two loose .json files: neither is known to be the main file.
    assert_eq!(
        read_code(&["a.json", "b.json"]),
        ArchiveRefusalCode::NotAnArchive
    );
}

#[test]
fn a_beanconqueror_archive_missing_a_chunk_is_refused() {
    assert_eq!(
        read_code(&[
            "Beanconqueror.json",
            "Beanconqueror_Brews_1.json",
            "Beanconqueror_Brews_3.json"
        ]),
        ArchiveRefusalCode::MissingChunk
    );
    assert_eq!(
        read_code(&[
            "Beanconqueror.json",
            "Beanconqueror_Beans_1.json",
            "Beanconqueror_Beans_01.json"
        ]),
        ArchiveRefusalCode::DuplicateEntry
    );
    // Beanconqueror numbers chunk files from 1 (chunk 0 is in the main file):
    // a missing first chunk drops rows too.
    assert_eq!(
        read_code(&[
            "Beanconqueror.json",
            "Beanconqueror_Brews_2.json",
            "Beanconqueror_Brews_3.json"
        ]),
        ArchiveRefusalCode::MissingChunk
    );
    assert_eq!(
        read_code(&["Beanconqueror.json", "Beanconqueror_Beans_0.json"]),
        ArchiveRefusalCode::Damaged
    );
}

fn bc_texts(texts: &[(&str, &str)]) -> BcArchiveImportInput {
    BcArchiveImportInput {
        texts: texts
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        photo_files: vec![],
        now_ms: 1_795_000_000_000,
    }
}

#[test]
fn a_damaged_beanconqueror_chunk_refuses_the_archive() {
    let main = r#"{"BEANS":[],"BREWS":[]}"#;
    let import = bc_archive_import_with(
        &bc_texts(&[
            ("Beanconqueror.json", main),
            ("Beanconqueror_Brews_1.json", "[{\"config\":"),
        ]),
        minter(),
    );
    assert_eq!(refusal_code(&import), ArchiveRefusalCode::Damaged);
    assert!(
        import
            .refusal
            .unwrap()
            .message
            .contains("Beanconqueror_Brews_1.json")
    );
    let not_array = bc_archive_import_with(
        &bc_texts(&[
            ("Beanconqueror.json", main),
            ("Beanconqueror_Beans_1.json", "{}"),
        ]),
        minter(),
    );
    assert_eq!(refusal_code(&not_array), ArchiveRefusalCode::Damaged);
    let bad_main = bc_archive_import_with(&bc_texts(&[("Beanconqueror.json", "[]")]), minter());
    assert_eq!(refusal_code(&bad_main), ArchiveRefusalCode::Damaged);
    let cut_main = bc_archive_import_with(
        &bc_texts(&[("Beanconqueror.json", "{\"BEANS\":[")]),
        minter(),
    );
    assert_eq!(refusal_code(&cut_main), ArchiveRefusalCode::Damaged);
    let wrong_shape = bc_archive_import_with(
        &bc_texts(&[("Beanconqueror.json", r#"{"BEANS":[{"name":5}]}"#)]),
        minter(),
    );
    assert_eq!(refusal_code(&wrong_shape), ArchiveRefusalCode::Damaged);
}

// ── Older archives ──────────────────────────────────────────────────────

#[test]
fn an_old_android_crema_jsonl_still_imports() {
    let text = fs::read_to_string(fixtures().join("beans/android-beans.crema.jsonl")).unwrap();
    let names = vec!["crema-beans.crema.jsonl".to_owned()];
    // A lone picked .jsonl is the library's JSONL (#704).
    let read = archive_read_plan(&names).plan.unwrap();
    assert_eq!(
        (read.format, read.main_entry.as_str()),
        (ArchiveFormat::CremaLibrary, "crema-beans.crema.jsonl")
    );
    let import = library_archive_import(&LibraryArchiveImportInput {
        entry: names[0].clone(),
        jsonl: text,
        image_entries: vec![],
    });
    assert!(import.refusal.is_none(), "{:?}", import.refusal);
    let plan = import.plan.unwrap();
    assert_eq!(
        (plan.beans.len(), plan.roasters.len(), plan.grinders.len()),
        (2, 1, 0)
    );
}

#[test]
fn an_old_web_crema_zip_without_grinders_still_imports() {
    // Before #488: no grinderCount, no grinder lines; photos under images/.
    let mut input = library_input();
    input.grinders = None;
    let jsonl = library_archive_plan(&input).jsonl;
    assert!(!jsonl.contains("grinderCount"));
    let read = archive_read_plan(&names_of(&[
        "crema.jsonl",
        "images/bean:a",
        "images/bean:gone",
    ]))
    .plan
    .unwrap();
    let import = library_archive_import(&LibraryArchiveImportInput {
        entry: read.main_entry,
        jsonl,
        image_entries: read.image_entries,
    });
    assert!(import.refusal.is_none());
    assert_eq!(import.plan.unwrap().beans.len(), 3);
    assert_eq!(import.photos.len(), 1);
    assert_eq!(
        import.unbound_photos, 1,
        "a photo for a bag not in the file"
    );
}

fn names_of(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn a_leading_byte_order_mark_is_read_past() {
    // An editor on Windows adds one; the old lenient reader imported the file.
    let import = library_import(&format!("\u{feff}{}", exported_jsonl()));
    assert!(import.refusal.is_none(), "{:?}", import.refusal);
    assert_eq!(import.plan.unwrap().beans.len(), 3);
    let (mut input, _) = bc_archive_texts();
    for text in input.texts.values_mut() {
        text.insert(0, '\u{feff}');
    }
    assert!(bc_archive_import_with(&input, minter()).refusal.is_none());
}

#[test]
fn a_headerless_library_still_imports() {
    let jsonl: String = exported_jsonl()
        .lines()
        .skip(1)
        .map(|l| format!("{l}\n"))
        .collect();
    let import = library_import(&jsonl);
    assert!(import.refusal.is_none());
    assert_eq!(import.plan.unwrap().beans.len(), 3);
}

#[test]
fn a_re_zipped_folder_and_macos_metadata_are_read() {
    let read = archive_read_plan(&names_of(&[
        "export/",
        "export/crema.jsonl",
        "export/images/bean:a",
        "export/images/",
        "__MACOSX/export/._crema.jsonl",
        "images/bean:outside",
        "export/images/nested/x",
    ]))
    .plan
    .unwrap();
    assert_eq!(read.main_entry, "export/crema.jsonl");
    assert_eq!(
        read.image_entries,
        [ArchiveEntry {
            bean_id: "bean:a".into(),
            entry: "export/images/bean:a".into()
        }]
    );
}

#[test]
fn a_chunked_beanconqueror_export_merges_in_order() {
    let read = archive_read_plan(&names_of(&[
        "Beanconqueror_Brews_2.json",
        "Beanconqueror.json",
        "Beanconqueror_Brews_1.json",
        "Beanconqueror_Beans_1.json",
        "photo_x.jpg",
        "notes.txt",
    ]))
    .plan
    .unwrap();
    assert_eq!(
        names(&read.chunk_entries),
        [
            "Beanconqueror_Beans_1.json",
            "Beanconqueror_Brews_1.json",
            "Beanconqueror_Brews_2.json"
        ]
    );
    assert_eq!(names(&read.photo_entries), ["photo_x.jpg"]);

    let bean = |uuid: &str, name: &str| json!({ "config": { "uuid": uuid, "unix_timestamp": 1_700_000_000 }, "name": name, "roaster": "" });
    let brew = |uuid: &str, bean: &str, ts: i64| json!({ "config": { "uuid": uuid, "unix_timestamp": ts }, "bean": bean, "method_of_preparation": "p1", "grind_weight": 18, "brew_beverage_quantity": 36 });
    let main = json!({
        "BEANS": [bean("b1", "First")],
        "BREWS": [brew("w1", "b1", 1_700_000_100)],
        "PREPARATION": [{ "config": { "uuid": "p1" }, "name": "Espresso", "type": "PORTAFILTER", "style_type": "ESPRESSO" }],
    });
    let import = bc_archive_import_with(
        &bc_texts(&[
            ("Beanconqueror.json", &main.to_string()),
            (
                "Beanconqueror_Beans_1.json",
                &json!([bean("b2", "Second")]).to_string(),
            ),
            (
                "Beanconqueror_Brews_1.json",
                &json!([brew("w2", "b2", 1_700_000_200)]).to_string(),
            ),
            (
                "Beanconqueror_Brews_2.json",
                &json!([brew("w3", "b1", 1_700_000_300)]).to_string(),
            ),
        ]),
        minter(),
    );
    let plan = import.plan.expect("merged");
    let beans: Vec<&str> = plan.beans.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(beans, ["First", "Second"]);
    let shots: Vec<u64> = plan
        .shots
        .iter()
        .map(|s| s.stored_shot.completed_at)
        .collect();
    assert_eq!(
        shots,
        [1_700_000_100_000, 1_700_000_200_000, 1_700_000_300_000]
    );
}

#[test]
fn a_pre_5_2_beanconqueror_photo_in_file_path_still_binds() {
    // Before Beanconqueror 5.2 a bag's one photo sat in `filePath`.
    let main = json!({
        "BEANS": [{ "config": { "uuid": "old", "unix_timestamp": 1_600_000_000 }, "name": "Old bag", "roaster": "", "filePath": "photo_old.jpg" }]
    });
    let mut input = bc_texts(&[("Beanconqueror.json", &main.to_string())]);
    input.photo_files = vec!["photo_old.jpg".into(), "photo_stray.png".into()];
    let import = bc_archive_import_with(&input, minter());
    assert_eq!(
        import.photos,
        [ArchivePhoto {
            bean_id: "bean:old".into(),
            source: "photo_old.jpg".into()
        }]
    );
    assert_eq!(import.unbound_photos, 1);
}

#[test]
fn a_lone_renamed_json_is_the_beanconqueror_main_file() {
    let read = archive_read_plan(&names_of(&["my-export.json", "photo_a.jpg"]))
        .plan
        .unwrap();
    assert_eq!(read.format, ArchiveFormat::Beanconqueror);
    assert_eq!(read.main_entry, "my-export.json");
}

// ── The shot dedupe and the photo binding ───────────────────────────────

fn key(at: u64, name: Option<&str>) -> ShotKey {
    ShotKey {
        completed_at: at,
        bean_name: name.map(str::to_owned),
    }
}

#[test]
fn shots_already_here_or_twice_in_the_file_land_once() {
    let s = |n: u64| 1_790_000_000_000 + n * 1000;
    let plan = imported_shot_plan(&ImportedShotInput {
        incoming: vec![
            key(s(1), Some("Gesha")),
            key(s(1), Some("  gesha ")), // the same shot, spelled differently
            key(s(1), Some("Kenya")),    // same moment, another bag
            key(s(2), None),
            key(s(2), Some("")), // no bag either way
            key(s(3), Some("Halo")),
        ],
        existing: vec![key(s(3), Some("HALO"))],
        deleted: Vec::new(),
    });
    assert_eq!(plan.keep, [0, 2, 3]);
    assert_eq!(plan.duplicates, 3);
}

#[test]
fn a_shot_back_from_beanconqueror_finds_its_millisecond_row() {
    // Beanconqueror keeps whole seconds: …123 ms comes back as …000.
    let plan = imported_shot_plan(&ImportedShotInput {
        incoming: vec![
            key(1_790_000_123_000, Some("A")),
            key(1_790_000_124_000, Some("A")),
        ],
        existing: vec![key(1_790_000_123_456, Some("A"))],
        deleted: Vec::new(),
    });
    assert_eq!(plan.keep, [1]);
}

#[test]
fn a_beanconqueror_export_imported_into_the_same_library_adds_no_shots() {
    // The device that exported still holds the shots, with their milliseconds.
    let l = library_json();
    let mut lib = Library::default();
    for shot in l["shots"].as_array().unwrap() {
        lib.shots.push((
            shot["completedAt"].as_u64().unwrap(),
            shot["bean"]["name"].as_str().map(str::to_owned),
        ));
    }
    assert!(
        lib.shots.iter().all(|(at, _)| at % 1000 != 0),
        "the fixture has milliseconds"
    );
    let (input, _) = bc_archive_texts();
    let landed = lib.apply(&bc_archive_import_with(&input, minter()));
    assert_eq!((landed.shots, landed.shot_duplicates), (0, 2));
}

#[test]
fn photos_follow_the_merge_and_never_replace_a_kept_bags_photo() {
    let photo = |bean: &str, source: &str| ArchivePhoto {
        bean_id: bean.into(),
        source: source.into(),
    };
    let binds = archive_photo_binds(&ArchivePhotoBindInput {
        photos: vec![
            photo("in:new", "p1"),
            photo("in:dupe", "p2"),    // skipped as a duplicate of lib:bare
            photo("in:kept", "p3"),    // lands on a library bag with a photo
            photo("in:gone", "p4"),    // remapped to a bag deleted here
            photo("in:new", "p5"),     // a second photo for one bag
            photo("in:updated", "p6"), // the file's copy won
        ],
        bean_id_remap: HashMap::from([
            ("in:new".into(), "in:new".into()),
            ("in:dupe".into(), "lib:bare".into()),
            ("in:kept".into(), "lib:has-photo".into()),
            ("in:gone".into(), "lib:deleted".into()),
            ("in:updated".into(), "in:updated".into()),
        ]),
        imported_bean_ids: vec!["in:new".into(), "in:updated".into()],
        library_beans_without_photo: vec!["lib:bare".into()],
    });
    let got: Vec<(&str, &str)> = binds
        .binds
        .iter()
        .map(|b| (b.bean_id.as_str(), b.source.as_str()))
        .collect();
    assert_eq!(
        got,
        [("in:new", "p1"), ("lib:bare", "p2"), ("in:updated", "p6")]
    );
    assert_eq!(binds.skipped, 3);
}

// ── What a pick or a drop reads (#704) ──────────────────────────────────

#[test]
fn a_jsonl_wins_over_a_zip_which_wins_over_loose_json() {
    let jsonl = archive_read_plan(&names_of(&[
        "Beanconqueror.json",
        "x.zip",
        "beans.crema.jsonl",
    ]));
    assert_eq!(jsonl.plan.unwrap().main_entry, "beans.crema.jsonl");
    let zip = archive_read_plan(&names_of(&[
        "Beanconqueror.json",
        "export.zip",
        "photo_a.jpg",
        "notes.txt",
    ]));
    assert!(zip.plan.is_none());
    assert_eq!(
        zip.open_zip,
        Some(ArchiveZip {
            entry: "export.zip".into(),
            siblings: vec!["photo_a.jpg".into()]
        })
    );
    let loose = archive_read_plan(&names_of(&["Beanconqueror.json", "photo_a.JPG"]))
        .plan
        .unwrap();
    assert_eq!(
        (loose.format, loose.photo_entries.len()),
        (ArchiveFormat::Beanconqueror, 1)
    );
}

#[test]
fn a_picked_photo_never_shadows_a_zipped_one_in_any_case() {
    let plan = archive_zip_read_plan(
        &["Beanconqueror.json".to_owned(), "photo_a.jpg".to_owned()],
        &["PHOTO_A.JPG".to_owned(), "photo_b.jpg".to_owned()],
    )
    .plan
    .unwrap();
    assert_eq!(plan.photo_entries, vec!["photo_a.jpg", "photo_b.jpg"]);
}

#[test]
fn two_zips_or_two_loose_jsonl_files_are_refused() {
    assert_eq!(
        read_code(&["a.zip", "b.ZIP"]),
        ArchiveRefusalCode::DuplicateEntry
    );
    assert_eq!(
        read_code(&["a.jsonl", "b.jsonl"]),
        ArchiveRefusalCode::DuplicateEntry
    );
    // crema.jsonl among them is the library; backup.jsonl is a backup.
    let read = archive_read_plan(&names_of(&["notes.jsonl", "crema.jsonl"]))
        .plan
        .unwrap();
    assert_eq!(read.main_entry, "crema.jsonl");
    assert_eq!(
        read_code(&["backup.jsonl", "notes.jsonl"]),
        ArchiveRefusalCode::FullBackup
    );
}

#[test]
fn inside_a_zip_photos_beside_it_join_the_zips_own() {
    let read = archive_zip_read_plan(
        &names_of(&["Beanconqueror.json", "photo_a.jpg", "inner.zip"]),
        &names_of(&["photo_a.jpg", "photo_b.png", "notes.txt"]),
    )
    .plan
    .unwrap();
    // The zip's photo_a first; the picked photo_a is shadowed; inner.zip is not opened.
    assert_eq!(names(&read.photo_entries), ["photo_a.jpg", "photo_b.png"]);
    let library = archive_zip_read_plan(
        &names_of(&["crema.jsonl", "images/bean:a"]),
        &names_of(&["photo_x.jpg"]),
    )
    .plan
    .unwrap();
    assert!(
        library.photo_entries.is_empty(),
        "a library ignores picked photos"
    );
}

// ── A stashed photo name is never trusted (#704, security) ──────────────

#[test]
fn a_stashed_name_that_isnt_a_free_photo_name_gets_a_minted_one() {
    let mut input = bc_input();
    let stash = |name: &str| json!({ "beanconqueror": { "photo_filenames": [name] } });
    // From an imported file: the main file (any case), a chunk, a non-image.
    input.beans[0].metadata = stash("Beanconqueror.json");
    input.beans[1].metadata = stash("Beanconqueror_Brews_2.json");
    input.beans[2].metadata = stash("notes.txt");
    input.photo_bean_ids = vec!["bean:a".into(), "bean:b".into(), "bean:c".into()];
    let plan = bc_archive_plan(&input).unwrap();
    let entries: Vec<&str> = plan
        .photo_entries
        .iter()
        .map(|e| e.entry.as_str())
        .collect();
    assert_eq!(entries, ["photo_a.jpg", "photo_b.jpg", "photo_c.jpg"]);
    // The main entry stays the only one of its name, and its attachments match.
    assert_eq!(plan.main_entry, "Beanconqueror.json");
    let main: Value = serde_json::from_str(&plan.main_json).unwrap();
    assert_eq!(main["BEANS"][0]["attachments"], json!(["photo_a.jpg"]));
    assert_eq!(main["BEANS"][1]["attachments"], json!(["photo_b.jpg"]));
    assert_eq!(main["BEANS"][2]["attachments"], json!(["photo_c.jpg"]));

    // The main file's name in another case would land on it on a
    // case-insensitive file system.
    input.beans[0].metadata = stash("BEANCONQUEROR.JSON");
    input.beans[1].metadata = stash("Photo_A.JPG");
    let plan = bc_archive_plan(&input).unwrap();
    let entries: Vec<&str> = plan
        .photo_entries
        .iter()
        .map(|e| e.entry.as_str())
        .collect();
    assert_eq!(
        entries,
        ["photo_a.jpg", "photo_b.jpg", "photo_c.jpg"],
        "Photo_A.JPG is photo_a.jpg on such a disk"
    );
}

#[test]
fn a_stash_never_takes_another_bags_minted_name() {
    let mut input = bc_input();
    // Bag a stashes the name bag b would mint; b has a photo and no stash.
    input.beans[0].metadata = json!({ "beanconqueror": { "photo_filenames": ["photo_b.jpg"] } });
    input.beans[1].metadata = json!({});
    input.photo_bean_ids = vec!["bean:a".into(), "bean:b".into()];
    let plan = bc_archive_plan(&input).unwrap();
    let got: Vec<(&str, &str)> = plan
        .photo_entries
        .iter()
        .map(|e| (e.bean_id.as_str(), e.entry.as_str()))
        .collect();
    assert_eq!(
        got,
        [("bean:a", "photo_a.jpg"), ("bean:b", "photo_b.jpg")],
        "both bags ship a photo"
    );
}

#[test]
fn a_stash_outside_plain_ascii_is_minted() {
    let mut input = bc_input();
    let stash = |name: &str| json!({ "beanconqueror": { "photo_filenames": [name] } });
    // One file on a case-folding or normalizing file system, three names here.
    input.beans[0].metadata = stash("Ä.jpg");
    input.beans[1].metadata = stash("ä.jpg");
    input.beans[2].metadata = stash("a\u{301}.jpg");
    input.beans[2].image_ref = Some("img:c".into());
    input.photo_bean_ids = vec!["bean:a".into(), "bean:b".into(), "bean:c".into()];
    let plan = bc_archive_plan(&input).unwrap();
    let entries: Vec<&str> = plan
        .photo_entries
        .iter()
        .map(|e| e.entry.as_str())
        .collect();
    assert_eq!(entries, ["photo_a.jpg", "photo_b.jpg", "photo_c.jpg"]);
}

#[test]
fn two_bags_minting_one_name_get_two() {
    let mut input = bc_input();
    // `bean:x` and `x` both mint photo_x.jpg; a bag id outside plain ASCII mints by place.
    input.beans[0].id = "bean:x".into();
    input.beans[1].id = "x".into();
    input.beans[2].id = "bean:ü".into();
    input.beans[2].image_ref = Some("img:c".into());
    for b in &mut input.beans {
        b.metadata = json!({});
    }
    input.photo_bean_ids = vec!["bean:x".into(), "x".into(), "bean:ü".into()];
    input.shots.clear();
    let plan = bc_archive_plan(&input).unwrap();
    let entries: Vec<&str> = plan
        .photo_entries
        .iter()
        .map(|e| e.entry.as_str())
        .collect();
    assert_eq!(entries, ["photo_x.jpg", "photo_x-2.jpg", "photo_bag2.jpg"]);
}

/// A minted photo name says what the photo is (#704): PNG, GIF, WebP and HEIC
/// by their first bytes, JPEG otherwise, and with no bytes given.
#[test]
fn a_minted_photo_name_takes_its_photos_extension() {
    let mut input = bc_input();
    input.beans.truncate(3);
    input.beans[0].id = "bean:p".into();
    input.beans[1].id = "bean:h".into();
    input.beans[2].id = "bean:j".into();
    for b in &mut input.beans {
        b.metadata = json!({});
    }
    input.photo_bean_ids = vec!["bean:p".into(), "bean:h".into(), "bean:j".into()];
    input.photo_heads = HashMap::from([
        ("bean:p".to_owned(), b"\x89PNG\r\n\x1a\n\0\0\0\x0d".to_vec()),
        ("bean:h".to_owned(), b"\0\0\0\x18ftypheic\0\0".to_vec()),
        ("bean:j".to_owned(), vec![0xFF, 0xD8, 0xFF, 0xE0]),
    ]);
    input.shots.clear();
    let plan = bc_archive_plan(&input).unwrap();
    let entries: Vec<&str> = plan
        .photo_entries
        .iter()
        .map(|e| e.entry.as_str())
        .collect();
    assert_eq!(entries, ["photo_p.png", "photo_h.heic", "photo_j.jpg"]);
    // The main JSON's attachments name the same files.
    for name in entries {
        assert!(plan.main_json.contains(name), "{name}");
    }
}

/// The shells read the `.crema.zip` member names from here (#704): the JSON
/// the wasm and FFI hand them holds the core's constants, camelCase.
#[test]
fn archive_layout_names_the_members() {
    let v: Value = serde_json::from_str(&de1_domain::archive_layout_json()).unwrap();
    assert_eq!(
        v,
        json!({
            "libraryJsonlMember": de1_domain::LIBRARY_JSONL_MEMBER,
            "backupJsonlMember": de1_domain::archive_plan::BACKUP_JSONL_MEMBER,
            "imagesDir": de1_domain::ARCHIVE_IMAGES_DIR,
            "photoHeadBytes": de1_domain::archive_plan::PHOTO_HEAD_BYTES,
        })
    );
    assert_eq!(v["backupJsonlMember"], "backup.jsonl");
    assert_eq!(v["imagesDir"], "images/");
}
