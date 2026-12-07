//! # archive-plan
//!
//! The bean library's two archive formats, export and import, one plan each
//! (#604, #612, #613): the **Crema library** (`.crema.zip`: `crema.jsonl` plus
//! `images/<bean id>`, the backup's layout) and the **Beanconqueror export**
//! (`.zip`: `Beanconqueror.json` plus one `photo_<uuid>.jpg` per bag).
//!
//! The core decides everything about the file: which records go in, the entry
//! names, the file name and the label on export; which entries to read, how a
//! damaged or partial file is refused, which shots are already here and which
//! bag each photo binds to on import. A shell only reads bytes from its own
//! stores and writes or reads the zip with its one zip writer.
//!
//! Export: [`library_archive_plan`] and [`bc_archive_plan`] take the library
//! (and, for Beanconqueror, every shot) plus the ids of the bags whose photo
//! bytes the shell holds, and return the main document and the photo entries.
//!
//! Import, in order:
//! 1. [`archive_read_plan`] over the entry names (zip members, or the dropped
//!    files) says the format and which entries to read.
//! 2. [`library_archive_import`] or [`bc_archive_import`] over those entries
//!    gives the records and each photo's bag, or refuses the whole file. A
//!    refused file applies nothing.
//! 3. The shell merges the records ([`crate::bean_import::merge_library_import`]), then
//!    [`imported_shot_plan`] drops the shots it already has and
//!    [`archive_photo_binds`] says which bag each photo lands on.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use typeshare::typeshare;

use crate::bean::{Bean, Roaster};
use crate::beanconqueror::{
    BcExport, ImportPlan, bc_to_crema, crema_to_bc_main_json, split_envelope_shots,
};
use crate::crema_jsonl::{CremaExportHeader, export_library_jsonl, parse_jsonl};
use crate::grinder::Grinder;
use crate::history::StoredShot;

/// The Crema library's JSONL member.
pub const LIBRARY_JSONL_MEMBER: &str = "crema.jsonl";
/// A full backup's JSONL member: a library import refuses it.
pub const BACKUP_JSONL_MEMBER: &str = "backup.jsonl";
/// Bag photos, `images/<bean id>`, in the library archive and the backup.
pub const ARCHIVE_IMAGES_DIR: &str = "images/";
/// Beanconqueror's main file.
pub const BC_MAIN_MEMBER: &str = "Beanconqueror.json";

const LIBRARY_KIND: &str = "crema/v1";
const BACKUP_KIND: &str = "crema-backup/v1";
/// Beanconqueror's first chunk file number: chunk 0 is in the main file.
const BC_FIRST_CHUNK: u32 = 1;
const IMAGE_EXTENSIONS: &[&str] = &[".jpg", ".jpeg", ".png", ".webp", ".heic", ".gif"];

/// The two bean-library archive formats.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ArchiveFormat {
    /// `.crema.zip`: `crema.jsonl` + `images/<bean id>`.
    CremaLibrary,
    /// Beanconqueror's `.zip`: `Beanconqueror.json` + `photo_<uuid>.jpg`.
    Beanconqueror,
}

/// An export format as the menus show it, and the file it writes:
/// `<fileStem>-<stamp><fileExtension>`.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveFormatInfo {
    pub format: ArchiveFormat,
    pub label: String,
    /// What is inside, for the menu's second line.
    pub detail: String,
    pub file_stem: String,
    pub file_extension: String,
}

/// Both export formats, Crema's first.
#[must_use]
pub fn archive_export_formats() -> Vec<ArchiveFormatInfo> {
    vec![
        ArchiveFormatInfo {
            format: ArchiveFormat::CremaLibrary,
            label: "Crema library (.zip)".to_owned(),
            detail: "Bags, roasters and photos. Re-importable in Crema.".to_owned(),
            file_stem: "crema-library".to_owned(),
            file_extension: ".crema.zip".to_owned(),
        },
        ArchiveFormatInfo {
            format: ArchiveFormat::Beanconqueror,
            label: "Beanconqueror (.zip)".to_owned(),
            detail: "Bags, roasters, brews and photos. Crema-only fields like tags don't survive."
                .to_owned(),
            file_stem: "crema-to-beanconqueror".to_owned(),
            file_extension: ".zip".to_owned(),
        },
    ]
}

/// [`archive_export_formats`] as JSON.
#[must_use]
pub fn archive_export_formats_json() -> String {
    serde_json::to_string(&archive_export_formats()).unwrap_or_else(|_| "[]".to_owned())
}

/// The member names inside a `.crema.zip`, for the shells' backup writers and
/// readers, so they can't drift from the core's (#704).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveLayout {
    /// The library's JSONL member, [`LIBRARY_JSONL_MEMBER`].
    pub library_jsonl_member: String,
    /// A full backup's JSONL member, [`BACKUP_JSONL_MEMBER`].
    pub backup_jsonl_member: String,
    /// The bag photos' directory, [`ARCHIVE_IMAGES_DIR`], with its trailing
    /// `/`: a photo is `<imagesDir><bean id>`.
    pub images_dir: String,
    /// How many of a photo's first bytes a Beanconqueror export's
    /// `photoHeads` carries, [`PHOTO_HEAD_BYTES`] (#704).
    pub photo_head_bytes: u32,
}

/// How many of a photo's first bytes [`photo_extension`] reads: the shells
/// send that many in [`BcArchiveInput::photo_heads`].
pub const PHOTO_HEAD_BYTES: u32 = 16;

/// The `.crema.zip` member names.
#[must_use]
pub fn archive_layout() -> ArchiveLayout {
    ArchiveLayout {
        library_jsonl_member: LIBRARY_JSONL_MEMBER.to_owned(),
        backup_jsonl_member: BACKUP_JSONL_MEMBER.to_owned(),
        images_dir: ARCHIVE_IMAGES_DIR.to_owned(),
        photo_head_bytes: PHOTO_HEAD_BYTES,
    }
}

/// [`archive_layout`] as JSON.
#[must_use]
pub fn archive_layout_json() -> String {
    serde_json::to_string(&archive_layout()).unwrap_or_else(|_| "{}".to_owned())
}

/// One bag's photo entry in an archive.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveEntry {
    pub bean_id: String,
    pub entry: String,
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// A name that is safe as a zip entry at the archive's root: no directory
/// part, nothing hidden, no `..`, no control characters.
fn safe_entry_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains(['/', '\\'])
        && !name.chars().any(char::is_control)
}

// ── Export ──────────────────────────────────────────────────────────────

/// What the Crema library export reads.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryArchiveInput {
    pub beans: Vec<Bean>,
    pub roasters: Vec<Roaster>,
    /// Grinder records (#488); written when given.
    #[serde(default)]
    pub grinders: Option<Vec<Grinder>>,
    /// Bags whose photo bytes the shell holds; each gets `images/<bean id>`.
    pub photo_bean_ids: Vec<String>,
    pub now_ms: i64,
    pub crema_version: String,
}

/// The Crema library archive: write `jsonl` as `jsonl_entry`, then each
/// image entry's bag photo, in this order.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryArchivePlan {
    pub jsonl_entry: String,
    pub jsonl: String,
    pub image_entries: Vec<ArchiveEntry>,
    pub bag_count: u32,
    pub roaster_count: u32,
}

/// The Crema library archive for `input`. Deleted bags stay out (a library
/// import never needs them: a tombstone here already wins over an older
/// copy); shots have their own export. A photo goes in for each listed bag
/// that is in the file and whose id is a safe entry name.
#[must_use]
pub fn library_archive_plan(input: &LibraryArchiveInput) -> LibraryArchivePlan {
    let beans: Vec<Bean> = input
        .beans
        .iter()
        .filter(|b| b.deleted_at.is_none())
        .cloned()
        .collect();
    let with_photo: HashSet<&str> = input.photo_bean_ids.iter().map(String::as_str).collect();
    let image_entries = beans
        .iter()
        .filter(|b| with_photo.contains(b.id.as_str()) && safe_entry_name(&b.id))
        .map(|b| ArchiveEntry {
            bean_id: b.id.clone(),
            entry: format!("{ARCHIVE_IMAGES_DIR}{}", b.id),
        })
        .collect();
    let jsonl = export_library_jsonl(
        &beans,
        &input.roasters,
        input.grinders.as_deref(),
        &[],
        input.now_ms,
        &input.crema_version,
    );
    LibraryArchivePlan {
        jsonl_entry: LIBRARY_JSONL_MEMBER.to_owned(),
        jsonl,
        image_entries,
        bag_count: count(beans.len()),
        roaster_count: count(input.roasters.len()),
    }
}

/// [`library_archive_plan`] over JSON.
///
/// # Errors
/// On malformed input.
pub fn library_archive_plan_json(input_json: &str) -> Result<String, String> {
    let input: LibraryArchiveInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&library_archive_plan(&input)).map_err(|e| e.to_string())
}

/// What the Beanconqueror export reads.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BcArchiveInput {
    pub beans: Vec<Bean>,
    pub roasters: Vec<Roaster>,
    /// Every shot row the shell holds, as JSON with its `bean` snapshot;
    /// deleted ones are left out here.
    pub shots: Vec<Value>,
    /// Bags whose photo bytes the shell holds.
    pub photo_bean_ids: Vec<String>,
    /// Each photo's first [`PHOTO_HEAD_BYTES`], by bag: what a minted name's
    /// extension says (#704). A bag missing here mints `.jpg`.
    #[serde(default)]
    pub photo_heads: HashMap<String, Vec<u8>>,
    pub now_ms: i64,
}

/// HEIC's `ftyp` brands, as bytes 4..12 of the file give them.
const HEIC_BRANDS: [&[u8; 8]; 5] = [
    b"ftypheic",
    b"ftypheix",
    b"ftyphevc",
    b"ftypmif1",
    b"ftypmsf1",
];

/// A photo's file extension from its first bytes (#704): PNG, GIF, WebP and
/// HEIC by their signatures, JPEG for anything else (what a camera writes,
/// and what Beanconqueror names its own).
fn photo_extension(head: &[u8]) -> &'static str {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        "gif"
    } else if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WEBP".as_slice()) {
        "webp"
    } else if head
        .get(4..12)
        .is_some_and(|brand| HEIC_BRANDS.iter().any(|b| b.as_slice() == brand))
    {
        "heic"
    } else {
        "jpg"
    }
}

/// The Beanconqueror archive: write `main_json` as `main_entry`, then each
/// photo entry's bag photo.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BcArchivePlan {
    pub main_entry: String,
    pub main_json: String,
    pub photo_entries: Vec<ArchiveEntry>,
    pub bag_count: u32,
    pub brew_count: u32,
}

/// ASCII letters, digits, `.`, `_` and `-` only: a name that is one file on
/// every file system (no case folding past ASCII, no Unicode normalization:
/// `Ä.jpg` and `ä.jpg`, or the NFC and NFD forms of `á.jpg`, can be one file).
fn plain_ascii_name(n: &str) -> bool {
    !n.is_empty()
        && n.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// The name a bag mints: `photo_<uuid>.<ext>` when its id's part after
/// `bean:` is a plain ASCII name, else `photo_bag<n>.<ext>` ([index] is its
/// place among the bags), `ext` its photo's ([photo_extension]).
fn minted_photo_name(bean: &Bean, index: usize, ext: &str) -> String {
    let uuid = bean.id.strip_prefix("bean:").unwrap_or(&bean.id);
    if plain_ascii_name(uuid) {
        format!("photo_{uuid}.{ext}")
    } else {
        format!("photo_bag{index}.{ext}")
    }
}

/// A bag's photo entry name: its first stashed Beanconqueror photo name when
/// that is a free, plain ASCII image name, else its minted name
/// ([minted_photo_name], with `-2`, `-3`, … when that is taken); `None` only
/// when no name is free. A stashed name comes from an imported file, so it is
/// never trusted to be a photo: one that names the main file, a chunk, or
/// anything without an image extension would overwrite or shadow an entry
/// Beanconqueror reads (#704). `used` holds the names taken so far, lower case
/// (a case-insensitive file system unzips `A.jpg` and `a.jpg` onto one file),
/// the main entry's included. `reserved` holds every photo bag's minted name,
/// lower case, with its bag: a stash can't take another bag's minted name and
/// leave that bag without a photo.
fn bc_photo_name(
    bean: &Bean,
    index: usize,
    ext: &str,
    used: &HashSet<String>,
    reserved: &HashMap<String, String>,
) -> Option<String> {
    let free = |n: &str| {
        let key = n.to_ascii_lowercase();
        safe_entry_name(n)
            && plain_ascii_name(n)
            && !used.contains(&key)
            && reserved.get(&key).is_none_or(|owner| *owner == bean.id)
    };
    let stashed = bean
        .metadata
        .get("beanconqueror")
        .and_then(|bc| bc.get("photo_filenames"))
        .and_then(Value::as_array)
        .and_then(|names| names.first())
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|n| {
            free(n)
                && has_image_extension(n)
                && !n.eq_ignore_ascii_case(BC_MAIN_MEMBER)
                && chunk_of(n).is_none()
        })
        .map(str::to_owned);
    stashed.or_else(|| {
        let minted = minted_photo_name(bean, index, ext);
        if free(&minted) {
            return Some(minted);
        }
        let stem = minted
            .strip_suffix(&format!(".{ext}"))
            .unwrap_or(&minted)
            .to_owned();
        (2..1_000)
            .map(|k| format!("{stem}-{k}.{ext}"))
            .find(|n| free(n))
    })
}

/// Set (or, with `None`, clear) `metadata.beanconqueror.photo_filenames`, the
/// list the main JSON's `attachments` is written from.
fn set_bc_photo(bean: &mut Bean, name: Option<&str>) {
    if !bean.metadata.is_object() {
        if name.is_none() {
            return;
        }
        bean.metadata = Value::Object(serde_json::Map::new());
    }
    let Some(meta) = bean.metadata.as_object_mut() else {
        return;
    };
    let bc = meta
        .entry("beanconqueror")
        .or_insert_with(|| Value::Object(serde_json::Map::new()));
    if !bc.is_object() {
        *bc = Value::Object(serde_json::Map::new());
    }
    let Some(bc) = bc.as_object_mut() else {
        return;
    };
    match name {
        Some(n) => {
            bc.insert(
                "photo_filenames".to_owned(),
                Value::Array(vec![Value::String(n.to_owned())]),
            );
        }
        None => {
            bc.remove("photo_filenames");
        }
    }
}

/// The Beanconqueror archive for `input`: live bags, every roaster (the bags'
/// roaster names), every live shot as a brew, and one photo per listed bag.
/// A bag's `attachments` name exactly the photo the archive carries for it,
/// or nothing, so the file never points at a photo it lacks.
///
/// # Errors
/// When a shot isn't a `StoredShot`.
pub fn bc_archive_plan(input: &BcArchiveInput) -> Result<BcArchivePlan, String> {
    let with_photo: HashSet<&str> = input.photo_bean_ids.iter().map(String::as_str).collect();
    let ext_of = |bean: &Bean| {
        input
            .photo_heads
            .get(&bean.id)
            .map_or("jpg", |head| photo_extension(head))
    };
    // The main entry is taken first: no photo may overwrite it.
    let mut used: HashSet<String> = HashSet::from([BC_MAIN_MEMBER.to_ascii_lowercase()]);
    let live: Vec<&Bean> = input
        .beans
        .iter()
        .filter(|b| b.deleted_at.is_none())
        .collect();
    // Every photo bag's minted name, reserved for it first (the first bag
    // keeps a name two would mint; the second suffixes).
    let mut reserved: HashMap<String, String> = HashMap::new();
    for (i, bean) in live.iter().enumerate() {
        if with_photo.contains(bean.id.as_str()) {
            reserved
                .entry(minted_photo_name(bean, i, ext_of(bean)).to_ascii_lowercase())
                .or_insert_with(|| bean.id.clone());
        }
    }
    let mut photo_entries = Vec::new();
    let mut beans = Vec::new();
    for (i, bean) in live.into_iter().enumerate() {
        let mut bean = bean.clone();
        let name = with_photo
            .contains(bean.id.as_str())
            .then(|| bc_photo_name(&bean, i, ext_of(&bean), &used, &reserved))
            .flatten();
        set_bc_photo(&mut bean, name.as_deref());
        if let Some(name) = name {
            used.insert(name.to_ascii_lowercase());
            photo_entries.push(ArchiveEntry {
                bean_id: bean.id.clone(),
                entry: name,
            });
        }
        beans.push(bean);
    }
    let live_shots: Vec<Value> = input
        .shots
        .iter()
        .filter(|s| s.get("deletedAt").is_none_or(Value::is_null))
        .cloned()
        .collect();
    let (shots, shot_bean_ids) = split_envelope_shots(live_shots)?;
    let main_json = crema_to_bc_main_json(
        &beans,
        &input.roasters,
        &shots,
        &shot_bean_ids,
        input.now_ms,
    );
    Ok(BcArchivePlan {
        main_entry: BC_MAIN_MEMBER.to_owned(),
        main_json,
        photo_entries,
        bag_count: count(beans.len()),
        brew_count: count(shots.len()),
    })
}

/// [`bc_archive_plan`] over JSON.
///
/// # Errors
/// On malformed input.
pub fn bc_archive_plan_json(input_json: &str) -> Result<String, String> {
    let input: BcArchiveInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&bc_archive_plan(&input)?).map_err(|e| e.to_string())
}

// ── Import: which entries to read ───────────────────────────────────────

/// Why an archive is refused. A refused archive applies nothing.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ArchiveRefusalCode {
    /// Neither a `crema.jsonl` nor a `Beanconqueror.json`.
    NotAnArchive,
    /// A full backup: it is restored from Settings.
    FullBackup,
    /// Two main files, or two chunks with one number.
    DuplicateEntry,
    /// A numbered Beanconqueror chunk is missing.
    MissingChunk,
    /// A line or a file isn't what it should be.
    Damaged,
    /// The header's counts say records are missing.
    Truncated,
    /// Written by a newer Crema.
    NewerFormat,
    /// No records at all.
    Empty,
}

#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveRefusal {
    pub code: ArchiveRefusalCode,
    /// For the import dialog, as is.
    pub message: String,
}

impl ArchiveRefusal {
    fn new(code: ArchiveRefusalCode, message: String) -> Self {
        ArchiveRefusal { code, message }
    }
}

/// The entries an import reads.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveReadPlan {
    pub format: ArchiveFormat,
    /// `crema.jsonl` or `Beanconqueror.json` (or a lone `.json`).
    pub main_entry: String,
    /// Beanconqueror's `Beanconqueror_{Beans,Brews}_N.json`, in merge order.
    pub chunk_entries: Vec<String>,
    /// The library's `images/<bean id>`, with the bag each names.
    pub image_entries: Vec<ArchiveEntry>,
    /// Beanconqueror photo files beside the main file, bound by name later.
    pub photo_entries: Vec<String>,
    /// Beanconqueror's barista-mode brews (`Beanconqueror_Baristamode_N.json`)
    /// sit beside the main file. They aren't imported; the summary says so (#704).
    #[serde(default)]
    pub barista_mode_skipped: bool,
}

/// A picked zip to open: list its entries and ask [`archive_zip_read_plan`]
/// with them and `siblings`.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveZip {
    pub entry: String,
    /// The image files picked beside the zip (Beanconqueror's "with photos"
    /// export puts them next to it).
    pub siblings: Vec<String>,
}

/// [`archive_read_plan`]'s answer: a plan, a zip to open, or a refusal.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveRead {
    pub plan: Option<ArchiveReadPlan>,
    pub open_zip: Option<ArchiveZip>,
    pub refusal: Option<ArchiveRefusal>,
}

/// `(dir with its trailing slash, base name)`.
fn split_name(name: &str) -> (&str, &str) {
    match name.rfind('/') {
        Some(i) => (&name[..=i], &name[i + 1..]),
        None => ("", name),
    }
}

/// A directory, macOS metadata (`__MACOSX/`, `._x`), or nothing at all.
fn ignored(name: &str) -> bool {
    let (dir, base) = split_name(name);
    base.is_empty()
        || base.starts_with("._")
        || dir.starts_with("__MACOSX/")
        || dir.contains("/__MACOSX/")
}

fn has_image_extension(base: &str) -> bool {
    let lower = base.to_ascii_lowercase();
    IMAGE_EXTENSIONS.iter().any(|ext| lower.ends_with(ext))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ChunkKind {
    Beans,
    Brews,
}

impl ChunkKind {
    fn file_word(self) -> &'static str {
        match self {
            ChunkKind::Beans => "Beans",
            ChunkKind::Brews => "Brews",
        }
    }
    fn key(self) -> &'static str {
        match self {
            ChunkKind::Beans => "BEANS",
            ChunkKind::Brews => "BREWS",
        }
    }
}

/// `Beanconqueror_Baristamode_N.json` (any case): a barista-mode brews file,
/// which isn't imported.
fn is_barista_mode(base: &str) -> bool {
    base.to_ascii_lowercase()
        .strip_prefix("beanconqueror_baristamode_")
        .and_then(|rest| rest.strip_suffix(".json"))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// `Beanconqueror_{Beans,Brews}_N.json` (any case) as its kind and number.
fn chunk_of(base: &str) -> Option<(ChunkKind, u32)> {
    let lower = base.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("beanconqueror_")?
        .strip_suffix(".json")?;
    let (kind, n) = rest.split_once('_')?;
    let kind = match kind {
        "beans" => ChunkKind::Beans,
        "brews" => ChunkKind::Brews,
        _ => return None,
    };
    if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((kind, n.parse().ok()?))
}

fn refused(code: ArchiveRefusalCode, message: String) -> ArchiveRead {
    ArchiveRead {
        plan: None,
        open_zip: None,
        refusal: Some(ArchiveRefusal::new(code, message)),
    }
}

fn read(plan: ArchiveReadPlan) -> ArchiveRead {
    ArchiveRead {
        plan: Some(plan),
        open_zip: None,
        refusal: None,
    }
}

fn ends_with_ci(name: &str, ext: &str) -> bool {
    name.to_ascii_lowercase().ends_with(ext)
}

/// What to read from a pick or a drop (the files' names), #704: a Crema
/// `.jsonl` wins (`crema.jsonl`, else a lone `.jsonl`, such as an older
/// Android `.crema.jsonl`), then a `.zip` (open it, with the image files
/// beside it), then loose Beanconqueror files ([`archive_zip_read_plan`]'s
/// rules over the names). Two `.zip` files, or two `.jsonl` files none of
/// which is `crema.jsonl`, are refused: pick one.
#[must_use]
pub fn archive_read_plan(picked: &[String]) -> ArchiveRead {
    let names: Vec<&str> = picked
        .iter()
        .map(String::as_str)
        .filter(|n| !ignored(n))
        .collect();
    let jsonls: Vec<&str> = names
        .iter()
        .copied()
        .filter(|n| ends_with_ci(n, ".jsonl"))
        .collect();
    if !jsonls.is_empty() {
        let named = |member: &str| {
            jsonls
                .iter()
                .any(|n| split_name(n).1.eq_ignore_ascii_case(member))
        };
        if !named(LIBRARY_JSONL_MEMBER) && !named(BACKUP_JSONL_MEMBER) {
            if jsonls.len() > 1 {
                return refused(
                    ArchiveRefusalCode::DuplicateEntry,
                    format!(
                        "Pick one .jsonl file, not {}; nothing was imported.",
                        jsonls.len()
                    ),
                );
            }
            return read(ArchiveReadPlan {
                format: ArchiveFormat::CremaLibrary,
                main_entry: jsonls[0].to_owned(),
                chunk_entries: Vec::new(),
                image_entries: Vec::new(),
                photo_entries: Vec::new(),
                barista_mode_skipped: false,
            });
        }
        return entries_plan(&names, &[]);
    }
    let zips: Vec<&str> = names
        .iter()
        .copied()
        .filter(|n| ends_with_ci(n, ".zip"))
        .collect();
    match zips.as_slice() {
        [] => entries_plan(&names, &[]),
        [zip] => ArchiveRead {
            plan: None,
            open_zip: Some(ArchiveZip {
                entry: (*zip).to_owned(),
                siblings: names
                    .iter()
                    .filter(|n| has_image_extension(split_name(n).1))
                    .map(|n| (*n).to_owned())
                    .collect(),
            }),
            refusal: None,
        },
        _ => refused(
            ArchiveRefusalCode::DuplicateEntry,
            format!(
                "Pick one archive, not {} .zip files; nothing was imported.",
                zips.len()
            ),
        ),
    }
}

/// Which entries to read from a zip's entry names, with the image files
/// picked beside it (`siblings`, from [`ArchiveZip`]).
///
/// - **Crema library:** one `crema.jsonl` (any folder, any case), and the
///   `images/<bean id>` beside it. Two `crema.jsonl` are refused.
/// - **Full backup** (`backup.jsonl`, no `crema.jsonl`): refused; it is
///   restored from Settings.
/// - **Beanconqueror:** one `Beanconqueror.json` (or, with none, a lone
///   `.json`), its numbered chunks beside it (beans before brews, by number;
///   a gap or a repeated number is refused, as a chunk missing would drop
///   rows), and the image files beside it, then the siblings whose name
///   none of those has.
///
/// Folders, `__MACOSX/` and `._` files are ignored.
#[must_use]
pub fn archive_zip_read_plan(entries: &[String], siblings: &[String]) -> ArchiveRead {
    let names: Vec<&str> = entries
        .iter()
        .map(String::as_str)
        .filter(|n| !ignored(n))
        .collect();
    entries_plan(&names, siblings)
}

fn entries_plan(names: &[&str], siblings: &[String]) -> ArchiveRead {
    let named = |member: &str| -> Vec<&str> {
        names
            .iter()
            .copied()
            .filter(|n| split_name(n).1.eq_ignore_ascii_case(member))
            .collect()
    };

    let library = named(LIBRARY_JSONL_MEMBER);
    if library.len() > 1 {
        return refused(
            ArchiveRefusalCode::DuplicateEntry,
            format!(
                "The archive holds {} copies of {LIBRARY_JSONL_MEMBER}; nothing was imported.",
                library.len()
            ),
        );
    }
    if let Some(main) = library.first() {
        let images = format!("{}{ARCHIVE_IMAGES_DIR}", split_name(main).0);
        let image_entries = names
            .iter()
            .filter_map(|n| {
                let head = n.get(..images.len())?;
                let bean_id = &n[images.len()..];
                (head.eq_ignore_ascii_case(&images)
                    && !bean_id.is_empty()
                    && !bean_id.contains('/'))
                .then(|| ArchiveEntry {
                    bean_id: bean_id.to_owned(),
                    entry: (*n).to_owned(),
                })
            })
            .collect();
        return read(ArchiveReadPlan {
            format: ArchiveFormat::CremaLibrary,
            main_entry: (*main).to_owned(),
            chunk_entries: Vec::new(),
            image_entries,
            photo_entries: Vec::new(),
            barista_mode_skipped: false,
        });
    }
    if !named(BACKUP_JSONL_MEMBER).is_empty() {
        return refused(
            ArchiveRefusalCode::FullBackup,
            "This is a full Crema backup, not a bean library. Restore it from Settings instead."
                .to_owned(),
        );
    }

    let mut bc = named(BC_MAIN_MEMBER);
    if bc.len() > 1 {
        return refused(
            ArchiveRefusalCode::DuplicateEntry,
            format!(
                "The archive holds {} copies of {BC_MAIN_MEMBER}; nothing was imported.",
                bc.len()
            ),
        );
    }
    if bc.is_empty() {
        // A lone `.json`: the main file under another name (an extracted
        // export someone renamed).
        let jsons: Vec<&str> = names
            .iter()
            .copied()
            .filter(|n| {
                let base = split_name(n).1;
                base.to_ascii_lowercase().ends_with(".json")
                    && chunk_of(base).is_none()
                    && !is_barista_mode(base)
            })
            .collect();
        if jsons.len() == 1 {
            bc = jsons;
        }
    }
    let Some(main) = bc.first().copied() else {
        return refused(
            ArchiveRefusalCode::NotAnArchive,
            format!(
                "This isn't a Crema library or a Beanconqueror export: it has no {LIBRARY_JSONL_MEMBER} or {BC_MAIN_MEMBER}."
            ),
        );
    };
    let dir = split_name(main).0;
    let beside: Vec<(&str, &str)> = names
        .iter()
        .map(|n| (*n, split_name(n)))
        .filter(|(_, (d, _))| *d == dir)
        .map(|(n, (_, base))| (n, base))
        .collect();
    let mut chunks: Vec<(ChunkKind, u32, &str)> = beside
        .iter()
        .filter_map(|(n, base)| chunk_of(base).map(|(k, i)| (k, i, *n)))
        .collect();
    chunks.sort_unstable();
    // Beanconqueror writes chunk 0 into the main file and numbers the chunk
    // files from 1 (`uiExportImportHelper.ts`, `chunkFileName`), so each kind
    // runs 1, 2, 3, … with no gap: a missing number (the first included) or a
    // repeated one would drop rows.
    let mut expected: Option<(ChunkKind, u32)> = None;
    for &(kind, n, name) in &chunks {
        let want = match expected {
            Some((k, next)) if k == kind => next,
            _ => BC_FIRST_CHUNK,
        };
        if n < want {
            // A chunk numbered below the first is a file that isn't what it
            // should be, not a second copy of one (#704).
            return refused(
                if n < BC_FIRST_CHUNK {
                    ArchiveRefusalCode::Damaged
                } else {
                    ArchiveRefusalCode::DuplicateEntry
                },
                if n < BC_FIRST_CHUNK {
                    format!(
                        "{name} isn't a Beanconqueror chunk (they start at {BC_FIRST_CHUNK}); nothing was imported."
                    )
                } else {
                    format!(
                        "The archive holds two {} chunks numbered {n} ({name}); nothing was imported.",
                        kind.file_word()
                    )
                },
            );
        }
        if n > want {
            return refused(
                ArchiveRefusalCode::MissingChunk,
                format!(
                    "The archive is incomplete: Beanconqueror_{}_{want}.json is missing; nothing was imported.",
                    kind.file_word()
                ),
            );
        }
        expected = Some((kind, n + 1));
    }
    read(ArchiveReadPlan {
        format: ArchiveFormat::Beanconqueror,
        main_entry: main.to_owned(),
        chunk_entries: chunks.iter().map(|(_, _, n)| (*n).to_owned()).collect(),
        image_entries: Vec::new(),
        photo_entries: {
            let mut photos: Vec<String> = beside
                .iter()
                .filter(|(_, base)| has_image_extension(base))
                .map(|(n, _)| (*n).to_owned())
                .collect();
            // A picked file never shadows a zipped one, in any case (#704):
            // names are matched without case everywhere else here.
            let taken: HashSet<String> = photos
                .iter()
                .map(|n| split_name(n).1.to_ascii_lowercase())
                .collect();
            photos.extend(
                siblings
                    .iter()
                    .filter(|n| !ignored(n))
                    .filter(|n| {
                        let base = split_name(n).1;
                        has_image_extension(base) && !taken.contains(&base.to_ascii_lowercase())
                    })
                    .cloned(),
            );
            photos
        },
        barista_mode_skipped: beside.iter().any(|(_, base)| is_barista_mode(base)),
    })
}

/// Inside a zip: the image files picked beside it.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ZipContext {
    siblings: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ArchiveReadInput {
    entries: Vec<String>,
    /// Present when `entries` are a zip's ([`archive_zip_read_plan`]);
    /// absent for a pick or a drop ([`archive_read_plan`]).
    #[serde(default)]
    zip: Option<ZipContext>,
}

/// [`archive_read_plan`] (`{ entries }`, the picked files' names) or
/// [`archive_zip_read_plan`] (`{ entries, zip: { siblings } }`, a zip's entry
/// names) over JSON; an [`ArchiveRead`] out.
///
/// # Errors
/// On malformed input.
pub fn archive_read_plan_json(input_json: &str) -> Result<String, String> {
    let input: ArchiveReadInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    let out = match &input.zip {
        Some(zip) => archive_zip_read_plan(&input.entries, &zip.siblings),
        None => archive_read_plan(&input.entries),
    };
    serde_json::to_string(&out).map_err(|e| e.to_string())
}

// ── Import: the records ─────────────────────────────────────────────────

/// A photo from the archive (an entry, or a dropped file's name) and the
/// incoming bag it belongs to.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchivePhoto {
    pub bean_id: String,
    pub source: String,
}

/// An archive's records and photos, or its refusal.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveImport {
    pub plan: Option<ImportPlan>,
    /// Each photo with its incoming bag, one per bag.
    pub photos: Vec<ArchivePhoto>,
    /// Photos no bag in the file claims (left out).
    pub unbound_photos: u32,
    pub refusal: Option<ArchiveRefusal>,
}

impl ArchiveImport {
    fn refused(refusal: ArchiveRefusal) -> Self {
        ArchiveImport {
            refusal: Some(refusal),
            ..ArchiveImport::default()
        }
    }
}

fn damaged(entry: &str, line: usize) -> ArchiveRefusal {
    ArchiveRefusal::new(
        ArchiveRefusalCode::Damaged,
        format!("{entry} is damaged at line {line}; nothing was imported."),
    )
}

/// Every line of a library JSONL checked before anything is read from it:
/// a line that isn't JSON, or a record that doesn't parse, refuses the file
/// (the lenient [`parse_jsonl`] would skip it and import the rest); so do a
/// newer format, a full backup, and a header whose counts the records don't
/// meet (a file cut short at a line end).
fn check_library_jsonl(entry: &str, text: &str) -> Result<(), ArchiveRefusal> {
    let text = crate::crema_jsonl::strip_bom(text);
    let mut header: Option<CremaExportHeader> = None;
    let (mut beans, mut roasters, mut grinders, mut shots, mut records) = (0, 0, 0, 0, 0);
    for (i, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let at = i + 1;
        let value: Value = serde_json::from_str(trimmed).map_err(|_| damaged(entry, at))?;
        if !value.is_object() {
            return Err(damaged(entry, at));
        }
        match value.get("kind").and_then(Value::as_str).unwrap_or("") {
            LIBRARY_KIND => {
                if header.is_some() || records > 0 {
                    return Err(damaged(entry, at));
                }
                header = Some(serde_json::from_value(value).map_err(|_| damaged(entry, at))?);
                continue;
            }
            BACKUP_KIND => {
                return Err(ArchiveRefusal::new(
                    ArchiveRefusalCode::FullBackup,
                    format!(
                        "{entry} is a full Crema backup, not a bean library. Restore it from Settings instead."
                    ),
                ));
            }
            kind if kind.starts_with("crema/") || kind.starts_with("crema-backup/") => {
                return Err(ArchiveRefusal::new(
                    ArchiveRefusalCode::NewerFormat,
                    format!(
                        "{entry} was written by a newer Crema ({kind}). Update Crema to import it."
                    ),
                ));
            }
            "roaster" => {
                serde_json::from_value::<Roaster>(value).map_err(|_| damaged(entry, at))?;
                roasters += 1;
            }
            "bean" => {
                serde_json::from_value::<Bean>(value).map_err(|_| damaged(entry, at))?;
                beans += 1;
            }
            "grinder" => {
                crate::bean_coerce::coerce_grinder(&value).ok_or_else(|| damaged(entry, at))?;
                grinders += 1;
            }
            "shot" => {
                serde_json::from_value::<StoredShot>(value).map_err(|_| damaged(entry, at))?;
                shots += 1;
            }
            // Other kinds are later record types: skipped, as `parse_jsonl` does.
            _ => {}
        }
        records += 1;
    }
    let Some(h) = header else {
        return if records == 0 {
            Err(ArchiveRefusal::new(
                ArchiveRefusalCode::Empty,
                format!("{entry} is empty; nothing was imported."),
            ))
        } else {
            // No header (a hand-made or pasted file): nothing to count against.
            Ok(())
        };
    };
    let short = [
        ("bags", h.bean_count, beans),
        ("roasters", h.roaster_count, roasters),
        ("grinders", h.grinder_count.unwrap_or(grinders), grinders),
        ("shots", h.shot_count, shots),
    ]
    .into_iter()
    .find(|(_, listed, held)| listed != held);
    match short {
        // More rows than the header lists: not cut short, so not "incomplete" (#704).
        Some((what, listed, held)) if held > listed => Err(ArchiveRefusal::new(
            ArchiveRefusalCode::Truncated,
            format!(
                "{entry} holds more records than its header lists ({what}: {held}, not {listed}); nothing was imported."
            ),
        )),
        Some((what, listed, held)) => Err(ArchiveRefusal::new(
            ArchiveRefusalCode::Truncated,
            format!(
                "{entry} is incomplete: it lists {listed} {what} but holds {held}; nothing was imported."
            ),
        )),
        None => Ok(()),
    }
}

/// What a Crema library import reads: the JSONL's text (from the archive, or
/// a bare `.crema.jsonl`) and the read plan's image entries.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryArchiveImportInput {
    /// The entry or file name, for messages.
    pub entry: String,
    pub jsonl: String,
    pub image_entries: Vec<ArchiveEntry>,
}

/// A Crema library's records, checked whole first (every line parses, the header's counts are met);
/// each image entry binds to the bag it names when that bag is in the file.
#[must_use]
pub fn library_archive_import(input: &LibraryArchiveImportInput) -> ArchiveImport {
    if let Err(refusal) = check_library_jsonl(&input.entry, &input.jsonl) {
        return ArchiveImport::refused(refusal);
    }
    let plan = match parse_jsonl(&input.jsonl) {
        Ok(plan) => plan,
        Err(e) => {
            return ArchiveImport::refused(ArchiveRefusal::new(
                ArchiveRefusalCode::Damaged,
                format!("{} is damaged ({e}); nothing was imported.", input.entry),
            ));
        }
    };
    let in_file: HashSet<&str> = plan.beans.iter().map(|b| b.id.as_str()).collect();
    let mut photos = Vec::new();
    let mut bound: HashSet<&str> = HashSet::new();
    let mut unbound = 0;
    for image in &input.image_entries {
        if in_file.contains(image.bean_id.as_str()) && bound.insert(image.bean_id.as_str()) {
            photos.push(ArchivePhoto {
                bean_id: image.bean_id.clone(),
                source: image.entry.clone(),
            });
        } else {
            unbound += 1;
        }
    }
    ArchiveImport {
        plan: Some(plan),
        photos,
        unbound_photos: unbound,
        refusal: None,
    }
}

/// [`library_archive_import`] over JSON.
///
/// # Errors
/// On malformed input.
pub fn library_archive_import_json(input_json: &str) -> Result<String, String> {
    let input: LibraryArchiveImportInput =
        serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&library_archive_import(&input)).map_err(|e| e.to_string())
}

/// What a Beanconqueror import reads: the text of every entry the read plan
/// named (main and chunks), by entry name, and the photo files' names.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BcArchiveImportInput {
    pub texts: HashMap<String, String>,
    pub photo_files: Vec<String>,
    pub now_ms: i64,
}

fn bc_damaged(entry: &str, why: &str) -> ArchiveRefusal {
    ArchiveRefusal::new(
        ArchiveRefusalCode::Damaged,
        format!("{entry} is damaged ({why}); nothing was imported."),
    )
}

/// The main file with every chunk's rows appended, checked whole: a main file
/// or a chunk that isn't JSON, or isn't the right shape, refuses the archive.
fn merge_bc(input: &BcArchiveImportInput) -> Result<BcExport, ArchiveRefusal> {
    let mut names: Vec<String> = input.texts.keys().cloned().collect();
    names.sort();
    let plan = match archive_zip_read_plan(&names, &[]) {
        ArchiveRead {
            plan: Some(plan), ..
        } if plan.format == ArchiveFormat::Beanconqueror => plan,
        ArchiveRead {
            refusal: Some(refusal),
            ..
        } => return Err(refusal),
        _ => {
            return Err(ArchiveRefusal::new(
                ArchiveRefusalCode::NotAnArchive,
                format!("This isn't a Beanconqueror export: it has no {BC_MAIN_MEMBER}."),
            ));
        }
    };
    let text = |entry: &str| {
        crate::crema_jsonl::strip_bom(input.texts.get(entry).map_or("", String::as_str))
    };
    let mut main: Value = serde_json::from_str(text(&plan.main_entry))
        .map_err(|e| bc_damaged(&plan.main_entry, &e.to_string()))?;
    let Some(main_obj) = main.as_object_mut() else {
        return Err(bc_damaged(&plan.main_entry, "not a JSON object"));
    };
    for entry in &plan.chunk_entries {
        let Some((kind, _)) = chunk_of(split_name(entry).1) else {
            continue;
        };
        let rows: Value =
            serde_json::from_str(text(entry)).map_err(|e| bc_damaged(entry, &e.to_string()))?;
        let Value::Array(rows) = rows else {
            return Err(bc_damaged(entry, "not a JSON array"));
        };
        let slot = main_obj
            .entry(kind.key())
            .or_insert_with(|| Value::Array(Vec::new()));
        let Some(existing) = slot.as_array_mut() else {
            return Err(bc_damaged(
                &plan.main_entry,
                &format!("{} isn't a list", kind.key()),
            ));
        };
        existing.extend(rows);
    }
    serde_json::from_value(main).map_err(|e| bc_damaged(&plan.main_entry, &e.to_string()))
}

/// A Beanconqueror archive's records ([`crate::beanconqueror::bc_to_crema`]
/// over the merged main file and chunks), with `mint_id` for new roaster
/// ids. Each bag's photo is the first of its attachment names among the photo
/// files.
pub fn bc_archive_import_with<F>(input: &BcArchiveImportInput, mint_id: F) -> ArchiveImport
where
    F: FnMut() -> String,
{
    let export = match merge_bc(input) {
        Ok(export) => export,
        Err(refusal) => return ArchiveImport::refused(refusal),
    };
    let plan = bc_to_crema(&export, input.now_ms, mint_id);
    let mut by_name: HashMap<&str, &str> = HashMap::new();
    for file in &input.photo_files {
        by_name.entry(split_name(file).1).or_insert(file.as_str());
    }
    let mut claimed: HashSet<&str> = HashSet::new();
    let mut photos = Vec::new();
    for bean in &plan.beans {
        let names = bean
            .metadata
            .get("beanconqueror")
            .and_then(|bc| bc.get("photo_filenames"))
            .and_then(Value::as_array);
        let found = names
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .find_map(|n| by_name.get(split_name(n).1).copied());
        if let Some(source) = found {
            claimed.insert(source);
            photos.push(ArchivePhoto {
                bean_id: bean.id.clone(),
                source: source.to_owned(),
            });
        }
    }
    let unbound = by_name.values().filter(|s| !claimed.contains(*s)).count();
    ArchiveImport {
        plan: Some(plan),
        photos,
        unbound_photos: count(unbound),
        refusal: None,
    }
}

/// [`bc_archive_import_with`] minting UUID v7 roaster ids.
#[must_use]
pub fn bc_archive_import(input: &BcArchiveImportInput) -> ArchiveImport {
    bc_archive_import_with(input, crate::new_profile_id)
}

/// [`bc_archive_import`] over JSON.
///
/// # Errors
/// On malformed input.
pub fn bc_archive_import_json(input_json: &str) -> Result<String, String> {
    let input: BcArchiveImportInput =
        serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&bc_archive_import(&input)).map_err(|e| e.to_string())
}

// ── Import: what lands ──────────────────────────────────────────────────

/// A shot as the dedupe sees it.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShotKey {
    pub completed_at: u64,
    /// The shot's bag name; `None` for a shot with no bag.
    pub bean_name: Option<String>,
}

impl ShotKey {
    pub(crate) fn key(&self) -> (u64, String) {
        (
            // Whole seconds: Beanconqueror keeps a brew's time in seconds, so
            // a shot exported there and imported back has lost its
            // milliseconds (`crema_to_bc_main_json` writes `completed_at / 1000`).
            self.completed_at / 1000,
            self.bean_name
                .as_deref()
                .unwrap_or("")
                .trim()
                .to_lowercase(),
        )
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedShotInput {
    /// The import's shots, in order.
    pub incoming: Vec<ShotKey>,
    /// The shot rows the shell holds (both shells pass the live ones here).
    pub existing: Vec<ShotKey>,
    /// Shots deleted here, kept out and counted apart (#729): the tombstones
    /// and the deleted-shots ledger's entries ([`crate::deleted_shots`]). In
    /// `existing` they would count as duplicates.
    #[serde(default)]
    pub deleted: Vec<ShotKey>,
}

/// Which imported shots land.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedShotPlan {
    /// Indexes into `incoming`, in order.
    pub keep: Vec<u32>,
    /// Shots left out: already here, or twice in the file.
    pub duplicates: u32,
    /// Shots left out because they were deleted here (on the ledger, and
    /// not already here), so the import can say so (#729).
    #[serde(default)]
    pub deleted: u32,
}

/// The imported shots that aren't here yet. A shot is its completion time, to
/// the second, and its bag's name (trimmed, any case): an import mints fresh
/// shot ids, but a Beanconqueror brew's timestamp is stable across exports, so
/// the same file imported again adds nothing, a shot exported to
/// Beanconqueror and imported back finds itself, and a file listing one shot
/// twice lands it once. `existing` includes deleted rows, so a shot deleted
/// here stays deleted, and so does one on the ledger (`deleted`), counted
/// apart: a shot both here and on the ledger is a duplicate, and a deleted
/// shot listed twice in the file counts once as deleted, then as a duplicate.
#[must_use]
pub fn imported_shot_plan(input: &ImportedShotInput) -> ImportedShotPlan {
    let mut seen: HashSet<(u64, String)> = input.existing.iter().map(ShotKey::key).collect();
    let deleted: HashSet<(u64, String)> = input.deleted.iter().map(ShotKey::key).collect();
    let mut plan = ImportedShotPlan::default();
    for (i, shot) in input.incoming.iter().enumerate() {
        let key = shot.key();
        let on_ledger = deleted.contains(&key);
        if !seen.insert(key) {
            plan.duplicates += 1;
        } else if on_ledger {
            plan.deleted += 1;
        } else {
            plan.keep.push(count(i));
        }
    }
    plan
}

/// [`imported_shot_plan`] over JSON.
///
/// # Errors
/// On malformed input.
pub fn imported_shot_plan_json(input_json: &str) -> Result<String, String> {
    let input: ImportedShotInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&imported_shot_plan(&input)).map_err(|e| e.to_string())
}

/// What the photo binding reads, after the merge.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchivePhotoBindInput {
    /// The import's photos ([`ArchiveImport::photos`]).
    pub photos: Vec<ArchivePhoto>,
    /// The merge's `beanIdRemap`: incoming bag → the bag it lands as.
    pub bean_id_remap: HashMap<String, String>,
    /// The merge's new and updated bags.
    pub imported_bean_ids: Vec<String>,
    /// Live library bags with no photo.
    pub library_beans_without_photo: Vec<String>,
}

/// Which photo lands on which bag.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchivePhotoBinds {
    /// `beanId` is the bag the photo lands on.
    pub binds: Vec<ArchivePhoto>,
    /// Photos left out: their bag keeps its own photo, or isn't here.
    pub skipped: u32,
}

/// Each photo follows its bag through the merge's remap. It lands when that
/// bag is new or updated by the import (the file's copy won), or is a live
/// library bag with no photo yet (an earlier run that stopped before the
/// photos). Otherwise the bag keeps its own photo. One photo per bag.
#[must_use]
pub fn archive_photo_binds(input: &ArchivePhotoBindInput) -> ArchivePhotoBinds {
    let imported: HashSet<&str> = input.imported_bean_ids.iter().map(String::as_str).collect();
    let bare: HashSet<&str> = input
        .library_beans_without_photo
        .iter()
        .map(String::as_str)
        .collect();
    let mut taken: HashSet<&str> = HashSet::new();
    let mut out = ArchivePhotoBinds::default();
    for photo in &input.photos {
        let target = input
            .bean_id_remap
            .get(&photo.bean_id)
            .map_or(photo.bean_id.as_str(), String::as_str);
        if (imported.contains(target) || bare.contains(target)) && taken.insert(target) {
            out.binds.push(ArchivePhoto {
                bean_id: target.to_owned(),
                source: photo.source.clone(),
            });
        } else {
            out.skipped += 1;
        }
    }
    out
}

/// [`archive_photo_binds`] over JSON.
///
/// # Errors
/// On malformed input.
pub fn archive_photo_binds_json(input_json: &str) -> Result<String, String> {
    let input: ArchivePhotoBindInput =
        serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&archive_photo_binds(&input)).map_err(|e| e.to_string())
}
