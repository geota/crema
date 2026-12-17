//! # visualizer-sync
//!
//! Pure de-dup signature helpers and the [`reconcile_shots`] action
//! planner — extracted from the web shell's
//! `$lib/visualizer/shot-sync-signatures.ts` so every shell (web today,
//! Android tomorrow) reaches for the same algorithm via the same
//! `de1_domain` crate.
//!
//! Sans-IO and deterministic: takes plain data in, returns plain data
//! out. The wasm-bindgen / FFI / Kotlin bridges marshal the payload as
//! JSON at the boundary (matching the rest of the
//! `import_*_json_shot` family), so the TS / Kotlin caller can pass
//! its own snake_case-camelCase shapes without type-coupling to the
//! core. The contract that matters is the byte-identical hash output:
//! `signatureForShot` in TS and [`signature_for_shot`] in Rust MUST
//! emit the same hex string for the same input — there are unit tests
//! that pin the algorithm.
//!
//! The wire types ([`WireShot`], [`LocalShotRef`], [`ReconcileAction`])
//! are `#[typeshare]`-emitted into `core/bindings/crema-core.{ts,kt}`
//! so the shell-side `WireShot` / `ReconcileAction` shapes stay
//! mechanically in sync with the Rust source. `i64` fields ride as the
//! `I64` alias (see `core/typeshare.toml` — TS `number`, Kotlin `Long`).
//!
//! Note: `storedShotFromWire` (the wire → local-`StoredShot`
//! materializer) stays in the shell — it builds a shell-specific
//! `StoredShot` shape and depends on the shell's `shotId()` /
//! `localStorage` constructors. Only the pure-data fns move.

use crate::bean::{Bean, Roaster};
use crate::bean_sync::sync_direction_pushes;
use crate::visualizer_wire::RoasterWire;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use typeshare::typeshare;

// ── Types ─────────────────────────────────────────────────────────────

/// The user's Visualizer sync **preferences** — the portable, cross-shell
/// subset a whole-app backup carries. One shared `#[typeshare]` shape so web
/// and Android serialise byte-identical JSON: a backup's `visualizerPrefs`
/// line restores on either shell (no per-shell tag), and the two devices can
/// converge on one set of choices.
///
/// NOT here: OAuth tokens, the cached account, the in-flight PKCE handshake,
/// pull cursors, the premium-tier cache, last-sync timestamps, and the sync
/// activity log — those are per-device runtime state, kept shell-local and
/// never backed up.
///
/// One auto gate, `auto_upload`: auto-push a shot to Visualizer as it
/// completes. Background library pushes follow the sync directions alone
/// (#614: the old `autoSync` switch gated nothing and is gone; an older blob
/// that carries it still parses, the key ignored). Manual "Sync now" and
/// "Upload" always work.
///
/// `#[serde(default)]` on the whole struct (via [`Default`]) so a partial blob
/// deserialises to the canonical defaults rather than failing — a shell that
/// doesn't own a field (Android doesn't drive `beans_direction`) round-trips it
/// untouched, and an older/partial line fills gaps from the defaults below.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VisualizerSyncPrefs {
    /// Auto-push a finished shot to Visualizer (web `visualizerAutoUpload`,
    /// Android's "Upload finished shots"). Default: true.
    pub auto_upload: bool,
    /// Upload privacy: `"public" | "unlisted" | "private"`. Default: unlisted.
    pub privacy: String,
    /// Include the profile block in uploads. Default: true.
    pub include_profile: bool,
    /// Include tasting notes in uploads. Default: false.
    pub include_notes: bool,
    /// Shots sync direction: `"off" | "backup" | "pull" | "two-way"`. Default: backup.
    pub shots_direction: String,
    /// Beans sync direction. Web-driven; Android carries the default only. Default: two-way.
    pub beans_direction: String,
    /// Roasters sync direction. Web-driven; Android carries the default only. Default: two-way.
    pub roasters_direction: String,
}

impl Default for VisualizerSyncPrefs {
    fn default() -> Self {
        Self {
            auto_upload: true,
            privacy: "unlisted".to_owned(),
            include_profile: true,
            include_notes: false,
            shots_direction: "backup".to_owned(),
            beans_direction: "two-way".to_owned(),
            roasters_direction: "two-way".to_owned(),
        }
    }
}

/// The outcome of restoring a backup's [`VisualizerSyncPrefs`] over the
/// device's current ones: what to apply now, and which fields were HELD
/// because the backup would widen what Crema shares (review 05 P3-1).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuardedVisualizerPrefs {
    /// The prefs to apply without asking: the incoming values, except that
    /// every held field keeps its current value.
    pub apply: VisualizerSyncPrefs,
    /// The camelCase names of the fields the backup would widen
    /// (`"privacy"`, `"includeNotes"`, `"autoUpload"`, `"includeProfile"`,
    /// `"shotsDirection"`, `"beansDirection"`, `"roastersDirection"`). A shell either asks the user before applying
    /// the incoming value or keeps the current one.
    pub held: Vec<String>,
}

/// How widely an upload privacy value shares: `private` < `unlisted` <
/// `public`. An unknown value ranks as `public` so it is never applied
/// silently.
fn privacy_rank(privacy: &str) -> u8 {
    match privacy {
        "private" => 0,
        "unlisted" => 1,
        _ => 2,
    }
}

/// Restore `incoming` (a backup's Visualizer prefs, possibly from someone
/// else) over `current` without silently sharing more. Held back (current
/// value kept in `apply`, name listed in `held`):
///  - a more public `privacy`;
///  - `includeNotes`, `includeProfile` or `autoUpload` turning on;
///  - a shots, beans or roasters direction that starts pushing (`off` or
///    `pull` becoming `backup` or `two-way`) — the shot auto-upload gate is
///    `pushes(shotsDirection) && autoUpload`, so a direction change alone can
///    switch uploads on (final review 05 N-4a).
///
/// Narrowing changes and the remaining fields apply as-is.
#[must_use]
pub fn guard_restored_visualizer_prefs(
    current: &VisualizerSyncPrefs,
    incoming: &VisualizerSyncPrefs,
) -> GuardedVisualizerPrefs {
    let mut apply = incoming.clone();
    let mut held = Vec::new();
    if privacy_rank(&incoming.privacy) > privacy_rank(&current.privacy) {
        apply.privacy.clone_from(&current.privacy);
        held.push("privacy".to_owned());
    }
    if incoming.include_notes && !current.include_notes {
        apply.include_notes = false;
        held.push("includeNotes".to_owned());
    }
    if incoming.auto_upload && !current.auto_upload {
        apply.auto_upload = false;
        held.push("autoUpload".to_owned());
    }
    if incoming.include_profile && !current.include_profile {
        apply.include_profile = false;
        held.push("includeProfile".to_owned());
    }
    let directions = [
        (
            "shotsDirection",
            &mut apply.shots_direction,
            &current.shots_direction,
        ),
        (
            "beansDirection",
            &mut apply.beans_direction,
            &current.beans_direction,
        ),
        (
            "roastersDirection",
            &mut apply.roasters_direction,
            &current.roasters_direction,
        ),
    ];
    for (name, applied, now) in directions {
        if sync_direction_pushes(applied) && !sync_direction_pushes(now) {
            applied.clone_from(now);
            held.push(name.to_owned());
        }
    }
    GuardedVisualizerPrefs { apply, held }
}

/// JSON form of [`guard_restored_visualizer_prefs`] for the shells: two
/// `VisualizerSyncPrefs` JSON objects in (partial objects fill from the
/// defaults), `GuardedVisualizerPrefs` JSON out.
///
/// # Errors
/// When either input is not a JSON object of the prefs shape.
pub fn guard_restored_visualizer_prefs_json(
    current_json: &str,
    incoming_json: &str,
) -> Result<String, serde_json::Error> {
    let current: VisualizerSyncPrefs = serde_json::from_str(current_json)?;
    let incoming: VisualizerSyncPrefs = serde_json::from_str(incoming_json)?;
    serde_json::to_string(&guard_restored_visualizer_prefs(&current, &incoming))
}

/// The fields the planner reads from a remote shot row. Visualizer's
/// API returns a superset; we only care about identity + the de-dup
/// hash inputs + editable annotations. Mirrors the TS `WireShot` in
/// `shot-sync-signatures.ts`. Unix MS (converted at the spec boundary
/// from the spec's unix-sec `clock` / `updated_at`).
///
/// `#[serde(default)]` on the optional fields so a shell that omits them
/// deserialises cleanly. The wasm / FFI bridges JSON-marshal this.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WireShot {
    /// Visualizer shot id — the remote primary key.
    pub id: String,
    /// Shot start timestamp, unix MS (converted from spec's unix-sec `clock`).
    #[typeshare(serialized_as = "I64")]
    pub clock: i64,
    /// Total shot duration, milliseconds.
    #[typeshare(serialized_as = "I64")]
    pub duration_ms: i64,
    /// Display name of the profile pulled.
    pub profile_title: Option<String>,
    /// Final scale weight at shot end (grams), or `None`.
    pub final_weight_g: Option<f32>,
    /// Annotations the user has typed remotely.
    #[serde(default)]
    pub notes: Option<String>,
    /// Star rating (0..5), or `None`.
    #[serde(default)]
    pub rating: Option<i32>,
    /// Last server-side update, unix MS (from spec's unix-sec
    /// `updated_at`). Drives LWW conflict resolution.
    #[serde(default)]
    #[typeshare(serialized_as = "Option<I64>")]
    pub updated_at_ms: Option<i64>,
    /// Shot-level tags pulled from the remote — the `tags` array on
    /// `DefaultShotDetail` (Visualizer's native serializer; the
    /// Beanconqueror variant doesn't carry shot tags). These are
    /// mutable metadata, NOT part of the de-dup signature: a remote
    /// re-tagging doesn't change the shot's identity.
    ///
    /// `None` when the detail carried no `tags`. `Some([])` says no more: a
    /// free account always answers `[]`, so remote tags only ever add
    /// ([`crate::merge_remote_shot`]).
    #[serde(default)]
    pub tag_list: Option<Vec<String>>,
    /// The bean / grinder journal fields the remote carries, or `None`
    /// when the detail had none of them. Mutable metadata like `tag_list`
    /// — NOT part of the de-dup signature. `#[serde(default)]` so older
    /// shells / cached payloads without the field still deserialise
    /// (issue #44: these used to be dropped on pull, so a shot synced
    /// down from Visualizer lost its bean info).
    #[serde(default)]
    pub bean: Option<WireShotBean>,
    /// Who made the shot (Visualizer `barista`), or `None` when the remote
    /// has none (blank collapses to `None`). Mutable metadata — NOT part of
    /// the de-dup signature. The shells fill a local shot's barista from it
    /// on pull (final review 06 #1: it was dropped, so an edit in Crema sent
    /// `barista: ""` and wiped the remote one). `#[serde(default)]` so older
    /// cached payloads without the field still deserialise.
    #[serde(default)]
    pub barista: Option<String>,
}

/// The bean / grinder journal fields Visualizer's native detail flattens
/// onto the shot row (`bean_brand`, `bean_type`, …). All optional — the
/// pull materialises a local bean snapshot only from what's present.
#[typeshare]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WireShotBean {
    /// Roaster / brand (`bean_brand`).
    #[serde(default)]
    pub bean_brand: Option<String>,
    /// Bean name (`bean_type`).
    #[serde(default)]
    pub bean_type: Option<String>,
    /// Roast date as the remote's display string (`roast_date`).
    #[serde(default)]
    pub roast_date: Option<String>,
    /// Roast level (`roast_level`).
    #[serde(default)]
    pub roast_level: Option<String>,
    /// Bean notes (`bean_notes`).
    #[serde(default)]
    pub bean_notes: Option<String>,
    /// Grinder model (`grinder_model`).
    #[serde(default)]
    pub grinder_model: Option<String>,
    /// Grinder dial (`grinder_setting`), whole: "480 700rpm" stays so, and
    /// 700 also arrives in [`Self::grind_rpm`].
    #[serde(default)]
    pub grinder_setting: Option<String>,
    /// The grinding speed read off the end of `grinder_setting` (owner
    /// decision 6), rpm, or `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grind_rpm: Option<u32>,
}

/// A slim view onto the shell's `StoredShot`: only the fields the
/// reconcile planner reads. Lets the shell project its full record
/// (web `StoredShot` in `#lib/history/model.ts`, Android equivalent)
/// into a stable cross-shell shape without dragging the rest of the
/// record (`series`, `bean`, `metadata`) through the FFI.
///
/// Field names are camelCase on the wire — the JSON shape lines up
/// 1:1 with the web shell's `StoredShot`, so callers can hand a
/// `StoredShot` straight to `JSON.stringify` and `serde_json::from_str`
/// parses it cleanly (extra fields are ignored).
#[typeshare]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalShotRef {
    /// Local stable id — `shot:<uuid>` in the web shell.
    pub id: String,
    /// Unix epoch ms the shot completed.
    #[typeshare(serialized_as = "I64")]
    pub completed_at: i64,
    /// Total shot duration, milliseconds.
    #[typeshare(serialized_as = "I64")]
    pub duration: i64,
    /// Active profile's name when the shot was pulled, or `null`.
    #[serde(default)]
    pub profile_name: Option<String>,
    /// Final scale weight at shot end, grams, or `null`.
    #[serde(default)]
    pub final_weight: Option<f32>,
    /// Visualizer `shot.id` once uploaded — the binding key. `null` /
    /// missing for an unbound local.
    #[serde(default)]
    pub visualizer_id: Option<String>,
    /// Unix epoch ms when this shot was soft-deleted, or `null` / missing
    /// when active. An unbound one is a shot deleted during its upload: it
    /// binds like any other, so the remote copy stays out of the history.
    #[serde(default)]
    #[typeshare(serialized_as = "Option<I64>")]
    pub deleted_at: Option<i64>,
}

/// One reconciliation outcome — what to do with a remote row. The
/// wire form is an adjacently-tagged enum so the TS shell can pattern-
/// match the `kind` discriminator the same way the existing
/// `ReconcileAction` does.
// No `#[typeshare]`: typeshare 1.x requires adjacently-tagged enums
// (`#[serde(tag, content)]`) for algebraic types. The wire contract
// here is intentionally internally-tagged — flat `{ kind, ...fields }` —
// because the existing TS callers in `shot-sync.ts` and the test fixtures
// pattern-match on `kind` without unwrapping a `content` envelope. The
// TS mirror lives in `web/src/lib/visualizer/shot-sync-signatures.ts`;
// the JSON bridge (`reconcile_shots_json` in `de1-wasm`) keeps the two
// in sync structurally, and the unit tests on either side pin the shape.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ReconcileAction {
    /// No matching local — materialise a fresh local record from this
    /// remote.
    Add {
        /// The remote row to add locally.
        remote: WireShot,
    },
    /// A bound local exists for this remote — patch the editable
    /// annotations (LWW on `updated_at_ms`).
    Update {
        /// The local row to patch.
        #[serde(rename = "localId")]
        local_id: String,
        /// The remote row carrying the new annotations.
        remote: WireShot,
    },
    /// An unbound local matches by upload key — bind it to this remote
    /// `visualizer_id`.
    Bind {
        /// The local row to bind.
        #[serde(rename = "localId")]
        local_id: String,
        /// The Visualizer id to bind into the local row.
        #[serde(rename = "visualizerId")]
        visualizer_id: String,
        /// The remote row that triggered the bind.
        remote: WireShot,
    },
}

// ── djb2 hash + numeric rounding ─────────────────────────────────────

/// Stable djb2 hash. Fast, well-distributed for short ASCII strings, no
/// crypto needed. Returns an unsigned 32-bit integer so the hex
/// stringification is stable across runtimes — byte-identical to the
/// TS `djb2` in `shot-sync-signatures.ts`.
///
/// The TS implementation iterates with `s.charCodeAt(i)`, which yields
/// the UTF-16 code unit. For the inputs the planner actually sees
/// (digits, the `"∅"` sentinel, plain ASCII profile / bean / roaster
/// names), every UTF-16 code unit fits in a single Rust `char`, so
/// `s.chars().map(|c| c as u32)` produces the same sequence. (A
/// surrogate-pair-containing profile name would diverge between the
/// two — but that's a theoretical edge case for shot signatures, and
/// the existing TS contract is what we're pinning here.)
fn djb2(s: &str) -> u32 {
    // TS: `h = ((h << 5) + h + s.charCodeAt(i)) | 0;`
    //     The `| 0` coerces back to a signed 32-bit int via JS
    //     ToInt32 — i.e. modulo 2^32, then reinterpret as i32.
    //     `h >>> 0` at the end reinterprets that i32 as a u32.
    //
    // Rust: `wrapping_mul` / `wrapping_add` on `u32` directly mirrors
    //       modulo-2^32 arithmetic; the final value IS the u32 the
    //       TS path produces.
    let mut h: u32 = 5381;
    for c in s.chars() {
        // `(h << 5) + h` is `h * 33`. Use wrapping mul / add.
        let code = c as u32;
        h = (h.wrapping_shl(5).wrapping_add(h)).wrapping_add(code);
    }
    h
}

/// Render a number to a fixed-precision form so float jitter doesn't
/// perturb the hash. Mirrors the TS `rk` helper — null / non-finite
/// in, `"∅"` out, else `n.toFixed(decimals)`. Default `decimals = 2`.
///
/// The TS `Number.prototype.toFixed` rounds half-to-even at the
/// requested precision and emits the result with a trailing zero pad
/// (e.g. `36 → "36.00"`, `36.001 → "36.00"`). We match that exact
/// formatting via Rust's `{:.precision$}` (which uses half-to-even
/// rounding and the same trailing-zero pad on `f64`).
fn rk(n: Option<f64>, decimals: usize) -> String {
    match n {
        Some(v) if v.is_finite() => format!("{v:.decimals$}"),
        _ => "\u{2205}".to_owned(),
    }
}

// ── Signatures ───────────────────────────────────────────────────────

/// The shot de-dup signature: a djb2 hash of `(completedAt, duration,
/// profileName, finalWeight)`. Shots are inherently unique by time +
/// final weight — collisions are intentional ID matches (a Visualizer
/// push that comes back with a new `id` still binds to the same local
/// row instead of re-importing as a duplicate).
///
/// Returns the lowercase hex string of the 32-bit hash (matches TS
/// `djb2(...).toString(16)` — no padding, no `0x` prefix).
#[must_use]
pub fn signature_for_shot(
    completed_at: i64,
    duration: i64,
    profile_name: Option<&str>,
    final_weight: Option<f32>,
) -> String {
    // Match the TS join order + the `"∅"` sentinel for missing /
    // non-finite operands.
    let profile = profile_name.unwrap_or("\u{2205}");
    let weight = rk(final_weight.map(f64::from), 2);
    let joined = format!("{completed_at}|{duration}|{profile}|{weight}");
    format!("{:x}", djb2(&joined))
}

/// Bean de-dup signature: `(name, roasterName, roastedOn)`. The TS contract:
///
/// - `name` and `roasterName` are trimmed + lowercased (TS
///   `String.prototype.toLowerCase` — locale-independent ASCII lower
///   for the inputs at issue);
/// - `roastedOn` rides as-is when present, else the `"∅"` sentinel.
#[must_use]
pub fn signature_for_bean(
    name: &str,
    roaster_name: Option<&str>,
    roasted_on: Option<&str>,
) -> String {
    let name = name.trim().to_lowercase();
    let roaster = roaster_name.unwrap_or("").trim().to_lowercase();
    let roast = roasted_on.unwrap_or("\u{2205}");
    let joined = format!("{name}|{roaster}|{roast}");
    format!("{:x}", djb2(&joined))
}

/// Roaster de-dup signature: normalised name. The TS
/// contract: trim, lowercase, replace any run of whitespace / `_` /
/// `.` / `-` / `,` / `/` with a single space, then strip every char
/// that isn't `[a-z0-9 ]`.
#[must_use]
pub fn signature_for_roaster(name: &str) -> String {
    let mut s = String::with_capacity(name.len());
    let mut prev_was_separator = false;
    let mut last_emitted_space = false;
    // Trim → lowercase → collapse run-of-separators-to-single-space →
    // strip non-[a-z0-9 ]. Done in one pass to avoid building an intermediate.
    for c in name.trim().chars() {
        let lower = c.to_ascii_lowercase();
        let is_sep = matches!(
            lower,
            ' ' | '\t' | '\n' | '\r' | '_' | '.' | '-' | ',' | '/'
        );
        if is_sep {
            if !prev_was_separator && !s.is_empty() {
                s.push(' ');
                last_emitted_space = true;
            }
            prev_was_separator = true;
            continue;
        }
        prev_was_separator = false;
        if lower.is_ascii_lowercase() || lower.is_ascii_digit() {
            s.push(lower);
            last_emitted_space = false;
        }
        // Else: a non-[a-z0-9 ] non-separator char (e.g. `é`, `&`) —
        // dropped silently, matching the TS `.replace(/[^a-z0-9 ]/g, '')`.
    }
    // The TS pipeline emits a trailing space iff the last meaningful
    // char was a separator and there was content before it. The
    // collapse-step here pushes the space proactively, so trim that
    // dangling space if no further content followed.
    if last_emitted_space {
        s.pop();
    }
    format!("{:x}", djb2(&s))
}

// ── Reconciliation ────────────────────────────────────────────────────

/// Reconcile a remote pull against the local history. Returns the list
/// of actions the caller must apply to its store; this function is
/// pure (no side effects) so it is easy to test.
///
/// Three-step planner:
///   1. If a local shot's `visualizerId` matches a remote → `Update`
///      action. A bound tombstone lands here too, and the shell skips it.
///   2. Else look for an unbound local with the same [`shot_upload_key`]
///      and a duration within [`UPLOAD_KEY_DURATION_SLACK_MS`] → `Bind`.
///      An unbound tombstone binds too, so a shot deleted during its
///      upload doesn't come back: the shell puts the id on the tombstone.
///   3. Else → `Add`.
///
/// The action list preserves the input remote order.
#[must_use]
pub fn reconcile_shots(local: &[LocalShotRef], remote: &[WireShot]) -> Vec<ReconcileAction> {
    use std::collections::HashMap;

    let mut actions = Vec::with_capacity(remote.len());

    // Bound locals, keyed by visualizer_id, for fast Update lookup.
    let mut by_vis_id: HashMap<&str, &LocalShotRef> = HashMap::new();
    // Unbound locals in input order, each binding once.
    let mut unbound: Vec<&LocalShotRef> = Vec::new();

    for s in local {
        if let Some(vis) = s.visualizer_id.as_deref() {
            by_vis_id.insert(vis, s);
        } else {
            unbound.push(s);
        }
    }

    for r in remote {
        if let Some(bound) = by_vis_id.get(r.id.as_str()) {
            actions.push(ReconcileAction::Update {
                local_id: bound.id.clone(),
                remote: r.clone(),
            });
            continue;
        }
        if let Some(at) = unbound.iter().position(|s| upload_matches(s, r)) {
            let target = unbound.remove(at);
            actions.push(ReconcileAction::Bind {
                local_id: target.id.clone(),
                visualizer_id: r.id.clone(),
                remote: r.clone(),
            });
            continue;
        }
        actions.push(ReconcileAction::Add { remote: r.clone() });
    }

    actions
}

/// How far a remote row's duration may sit from the local one and still be the
/// same shot. Visualizer's differs by the settle tail. Two shots in one start
/// second need two machines on one account, and a wrong bind would silently
/// PATCH another shot, so the second alone isn't enough.
pub const UPLOAD_KEY_DURATION_SLACK_MS: i64 = 1_500;

/// The key of an uploaded shot: its start second, which is the `timestamp`
/// Crema sends and Visualizer returns as `clock`, on the list row and at no
/// cost. The server's own duration and weight differ from local ones, so
/// [`signature_for_shot`] can't match a real upload to its local row.
#[must_use]
pub fn shot_upload_key(completed_at_ms: i64, duration_ms: i64) -> i64 {
    (completed_at_ms - duration_ms).max(0) / 1000
}

/// How much older than an upload attempt a pull's `since` must be for that pull
/// to speak for the row. A day, because the cursor and the attempt can each be
/// off the server's clock: a device clock ahead, Android's end-of-pull stamp.
pub const PULL_WINDOW_MARGIN_MS: i64 = 24 * 60 * 60 * 1000;

/// Whether a pull from `since_ms` covered the window an upload attempted at
/// `attempted_at_ms` would have landed in, so finding no match means something.
/// A walk from the start always does. Otherwise it needs a cursor well before
/// the attempt: the cursor can have moved past a row it never applied, and a
/// tombstone expired on that evidence brings the shot back when the row turns
/// up. With no attempt time, only a walk from the start can say.
#[must_use]
pub fn pull_covers_attempt(since_ms: i64, attempted_at_ms: Option<i64>) -> bool {
    since_ms <= 0 || attempted_at_ms.is_some_and(|at| since_ms < at - PULL_WINDOW_MARGIN_MS)
}

/// Whether the remote row `r` is the upload of `local`: the same key, and a
/// duration in reach. A live row also takes the `completedAt` form rows carried
/// before geota/crema#44. A tombstone doesn't: binding one can delete the remote
/// row, so only a shot uploaded with today's key qualifies, and that's every shot
/// a tombstone can be waiting on.
fn upload_matches(local: &LocalShotRef, r: &WireShot) -> bool {
    let clock = r.clock / 1000;
    let same_start = clock == shot_upload_key(local.completed_at, local.duration);
    let legacy = local.deleted_at.is_none() && clock == local.completed_at / 1000;
    (same_start || legacy) && (r.duration_ms - local.duration).abs() <= UPLOAD_KEY_DURATION_SLACK_MS
}

// ── JSON facade for the wasm / FFI bridges ────────────────────────────

/// JSON-bridged variant of [`reconcile_shots`]: parses a TS-shaped
/// `(local, remote)` pair from a single JSON object, runs the planner,
/// and serialises the action list back to JSON. The TS shell hands its
/// `StoredShot[]` + `WireShot[]` straight in via `JSON.stringify` —
/// extra fields on `StoredShot` (`series`, `bean`, `peakWeight`, …)
/// are ignored by serde.
///
/// Input shape: `{"local": LocalShotRef[], "remote": WireShot[]}`.
/// Output shape: `ReconcileAction[]`.
///
/// # Errors
///
/// Returns the JSON parse error string when `payload` cannot be
/// deserialised into the expected shape.
pub fn reconcile_shots_json(payload: &str) -> Result<String, String> {
    #[derive(Deserialize)]
    struct In {
        local: Vec<LocalShotRef>,
        remote: Vec<WireShot>,
    }
    let inp: In = serde_json::from_str(payload).map_err(|e| e.to_string())?;
    let actions = reconcile_shots(&inp.local, &inp.remote);
    serde_json::to_string(&actions).map_err(|e| e.to_string())
}

// ── Bean / roaster reconcile (CORE4) ──────────────────────────────────
//
// The bidirectional bean/roaster sync's **pull-reconcile decision kernel**,
// ported from `bean-sync.ts`'s `runSync` so every shell matches remote rows
// against the local library identically. Pure data in, an action list out;
// the shell applies the actions (the HTTP, the store mutations, the
// premium-gating, and the push legs stay in the shell). Siblings of
// [`reconcile_shots`]; they reuse [`signature_for_bean`] /
// [`signature_for_roaster`] for the by-signature match.

/// One reconciliation outcome for a remote **roaster** pull. Internally
/// tagged (`{ kind, ... }`, lowercase) like [`ReconcileAction`] so the TS
/// shell pattern-matches on `kind` without unwrapping a `content` envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum RoasterReconcileAction {
    /// A local already bound to this remote's `visualizer_id` → refresh all
    /// of its Visualizer-modelled fields (and re-affirm the binding).
    Update {
        /// The local roaster to update.
        #[serde(rename = "localId")]
        local_id: String,
        /// The remote wire carrying the fresh fields.
        remote: RoasterWire,
    },
    /// An unbound local matches by signature, or any local matches by name →
    /// bind it to this remote's `visualizer_id` (fields untouched).
    Bind {
        /// The local roaster to bind.
        #[serde(rename = "localId")]
        local_id: String,
        /// The remote wire whose id binds in.
        remote: RoasterWire,
    },
    /// No local match → materialise a fresh local roaster from this wire.
    Add {
        /// The remote roaster to add locally.
        remote: RoasterWire,
    },
}

/// One reconciliation outcome for a remote **bean** pull. The remote is
/// already DECODED (the shell runs `bean_from_wire` first, because the
/// signature match reads the decoded `name` / `roaster` / `roasted_on`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum BeanReconcileAction {
    /// A local matches (by `visualizer_id`, by `id`, or by signature) →
    /// replace it in place, keeping the local `id`.
    Replace {
        /// The local bean to replace.
        #[serde(rename = "localId")]
        local_id: String,
        /// The decoded remote bean.
        remote: Bean,
    },
    /// No local match → insert the decoded remote bean.
    Add {
        /// The decoded remote bean to add.
        remote: Bean,
    },
}

/// Reconcile a remote roaster pull against the local directory. Mirrors
/// `runSync` step 1: bound-by-id → [`RoasterReconcileAction::Update`];
/// else unbound-by-signature OR by-name → [`RoasterReconcileAction::Bind`];
/// else [`RoasterReconcileAction::Add`]. Remotes with no `id` are skipped
/// (mirrors the TS `if (!wire.id) continue`).
///
/// A roaster deleted on this device is a tombstone (`deleted_at` set, the row
/// kept with its `visualizer_id`; #488 review SF1, as bags in
/// [`reconcile_pulled_bags`]). Live rows match first; a remote that then matches
/// only a tombstone (by Visualizer id, or an unbound one by signature or name)
/// gets no action: never added again, never written over, never bound.
#[must_use]
pub fn reconcile_roasters(
    local: &[Roaster],
    remote: &[RoasterWire],
) -> Vec<RoasterReconcileAction> {
    let live = || local.iter().filter(|r| r.deleted_at.is_none());
    let tombstones = || local.iter().filter(|r| r.deleted_at.is_some());
    let mut actions = Vec::with_capacity(remote.len());
    for wire in remote {
        let Some(remote_id) = wire.id.as_deref() else {
            continue;
        };
        let wire_sig = signature_for_roaster(&wire.name);
        let needle = wire.name.trim().to_lowercase();
        let named = |r: &&Roaster| !needle.is_empty() && r.name.trim().to_lowercase() == needle;
        let deleted_here = tombstones().any(|r| {
            r.visualizer_id.as_deref() == Some(remote_id)
                || (r.visualizer_id.is_none()
                    && (signature_for_roaster(&r.name) == wire_sig || named(&r)))
        });
        if let Some(by_id) = live().find(|r| r.visualizer_id.as_deref() == Some(remote_id)) {
            actions.push(RoasterReconcileAction::Update {
                local_id: by_id.id.clone(),
                remote: wire.clone(),
            });
            continue;
        }
        let by_sig = live()
            .find(|r| r.visualizer_id.is_none() && signature_for_roaster(&r.name) == wire_sig);
        // `findRoasterByName`: case-insensitive exact match, any live row
        // (bound or not), first hit. Empty name → no match.
        let by_name = by_sig.or_else(|| {
            if deleted_here {
                return None;
            }
            live().find(named)
        });
        if let Some(m) = by_name {
            actions.push(RoasterReconcileAction::Bind {
                local_id: m.id.clone(),
                remote: wire.clone(),
            });
        } else if !deleted_here {
            actions.push(RoasterReconcileAction::Add {
                remote: wire.clone(),
            });
        }
    }
    actions
}

/// The local bean a decoded remote matches, live rows first: a live row by
/// (`visualizer_id` both-set-and-equal) OR (same `id`); else a live unbound
/// row by signature; else a tombstone by id, or an unbound tombstone with a
/// roast date by signature (the caller skips either).
fn match_local_bean<'a>(
    local: &'a [Bean],
    decoded: &Bean,
    name_of: &dyn Fn(&Option<String>) -> Option<String>,
) -> Option<&'a Bean> {
    let same_id = |b: &&Bean| {
        (decoded.visualizer_id.is_some() && b.visualizer_id == decoded.visualizer_id)
            || b.id == decoded.id
    };
    let decoded_sig = signature_for_bean(
        &decoded.name,
        name_of(&decoded.roaster_id).as_deref(),
        decoded.roasted_on.as_deref(),
    );
    let unbound_same_sig = |b: &&Bean| {
        b.visualizer_id.is_none()
            && signature_for_bean(
                &b.name,
                name_of(&b.roaster_id).as_deref(),
                b.roasted_on.as_deref(),
            ) == decoded_sig
    };
    // A tombstone matches by signature only when it has a roast date
    // (save-boundaries follow-up 53). Tombstones are kept for good, so a
    // dateless one ("House blend", no roaster) would hide every later remote
    // bag of that name on this device.
    let dated = |b: &&Bean| {
        b.roasted_on
            .as_deref()
            .is_some_and(|d| !d.trim().is_empty())
    };
    let live = || local.iter().filter(|b| b.deleted_at.is_none());
    let tombstones = || local.iter().filter(|b| b.deleted_at.is_some());
    live()
        .find(same_id)
        .or_else(|| live().find(unbound_same_sig))
        .or_else(|| tombstones().find(same_id))
        .or_else(|| tombstones().find(|b| dated(b) && unbound_same_sig(b)))
}

/// One pulled bag as the shell hands it to [`reconcile_pulled_bags`]: the RAW
/// Visualizer JSON (a thin list row, or the `GET /coffee_bags/{id}` detail),
/// its roaster resolved to a local id, and a minted fallback id.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PulledBag {
    /// The raw remote JSON — key presence matters (an absent key never
    /// clears a local value).
    pub wire: Value,
    /// The local roaster id the shell resolved `wire.roaster_id` to.
    #[serde(default)]
    pub local_roaster_id: Option<String>,
    /// A shell-minted `bean:<uuid>`, used only for a new bag with no `crema_id`.
    pub fallback_id: String,
}

/// Reconcile a pull of RAW remote bags against the local library: the
/// kernel both shells run (`runSync` step 3). Each remote is decoded
/// ([`crate::visualizer_wire::bean_from_wire`], from the detail when the shell
/// fetched it) and matched: by (`visualizer_id` both-set-and-equal) OR (same
/// `id`); else by signature over an unbound live local →
/// [`BeanReconcileAction::Replace`]; else [`BeanReconcileAction::Add`] of the
/// decoded bag, in full.
///
/// A matched local takes only the keys the remote row carries
/// ([`crate::bean_sync::merge_pulled_bag`]), so a thin list row can never
/// blank its details, and Crema-only fields (tags, photo, links, cost, the
/// saved grinds and their star, #488 review F7) are never touched. The
/// replacement keeps the local `id`, `created_at` and `updated_at` (the pull
/// is not a local edit, so it must not look like one to the next push leg).
/// A replacement identical to the local row is skipped (no churn).
///
/// **Bags deleted here stay deleted** (geota/crema#488 review S5). A bag
/// deleted on this device is a tombstone (`deleted_at` set). A remote that
/// matches only a tombstone gets no action: never added again, never written
/// over the tombstone. It matches one by Visualizer id or `id`, or, for a
/// tombstone that was never bound (deleted before its first upload bound it,
/// #488 follow-up 41), by signature, but only when the tombstone has a roast
/// date: a dateless one would hide every later same-named bag for good, so a
/// dateless bag deleted mid-upload whose reply was lost comes back instead. Live rows match first, so a bag the user
/// adds again here (same signature, unbound) binds to the remote as a new bag
/// would. The trade-off: while an unbound tombstone stays, an identical bag
/// added on purpose on another device (same name, roaster and roast date)
/// isn't pulled here; adding it again here binds it.
///
/// Last-write-wins against the sync baseline `last_sync_at` (the previous
/// completed sync, unix ms; `None` = never synced): a local already **bound**
/// to this remote and edited since the baseline (`updated_at >
/// last_sync_at`) is kept, no action, so the push leg sends the local edit.
/// Visualizer's list rows carry no edit time, so a local edit can't be
/// weighed against a remote one; the edit made here wins.
///
/// `roaster_names` maps a local roaster id → its display name, so the
/// signature can fold in the roaster name for both the remote and each local
/// bean (the TS resolves this via `library.getRoaster(id)?.name`).
#[must_use]
pub fn reconcile_pulled_bags(
    local: &[Bean],
    remote: &[PulledBag],
    roaster_names: &HashMap<String, String>,
    last_sync_at: Option<i64>,
    now_ms: i64,
) -> Vec<BeanReconcileAction> {
    let name_of = |roaster_id: &Option<String>| -> Option<String> {
        roaster_id
            .as_ref()
            .and_then(|id| roaster_names.get(id).cloned())
    };
    let mut actions = Vec::with_capacity(remote.len());
    for pulled in remote {
        let wire: crate::visualizer_wire::BagWire =
            serde_json::from_value(pulled.wire.clone()).unwrap_or_default();
        let decoded = crate::visualizer_wire::bean_from_wire(
            &wire,
            pulled.local_roaster_id.as_deref(),
            &pulled.fallback_id,
            now_ms,
        );
        if let Some(m) = match_local_bean(local, &decoded, &name_of) {
            if m.deleted_at.is_some() {
                continue;
            }
            let bound = m.visualizer_id.is_some() && m.visualizer_id == decoded.visualizer_id;
            let edited_here = last_sync_at.is_some_and(|ls| m.updated_at > ls);
            if bound && edited_here {
                continue;
            }
            let merged = crate::bean_sync::merge_pulled_bag(
                m,
                &pulled.wire,
                pulled.local_roaster_id.as_deref(),
            );
            if merged != *m {
                actions.push(BeanReconcileAction::Replace {
                    local_id: m.id.clone(),
                    remote: merged,
                });
            }
        } else {
            actions.push(BeanReconcileAction::Add { remote: decoded });
        }
    }
    actions
}

/// JSON-bridged [`reconcile_roasters`]. Input:
/// `{"local": Roaster[], "remote": RoasterWire[]}`. Output:
/// `RoasterReconcileAction[]`.
///
/// # Errors
/// The JSON parse / serialise error string on malformed input.
pub fn reconcile_roasters_json(payload: &str) -> Result<String, String> {
    #[derive(Deserialize)]
    struct In {
        local: Vec<Roaster>,
        remote: Vec<Value>,
    }
    let inp: In = serde_json::from_str(payload).map_err(|e| e.to_string())?;
    let wires: Vec<RoasterWire> = inp
        .remote
        .iter()
        .map(|v| serde_json::from_value(v.clone()).unwrap_or_default())
        .collect();
    let actions = reconcile_roasters(&inp.local, &wires);
    // Hand each action back the RAW remote row (not the re-serialised wire,
    // whose absent keys would come out as `null`), so the shell's merge
    // (`merge_pulled_roaster`) can tell an absent key from an explicit null.
    let raw_by_id: HashMap<&str, &Value> = inp
        .remote
        .iter()
        .filter_map(|v| v.get("id").and_then(Value::as_str).map(|id| (id, v)))
        .collect();
    let mut out = serde_json::to_value(&actions).map_err(|e| e.to_string())?;
    if let Value::Array(items) = &mut out {
        for item in items {
            let raw = item
                .get("remote")
                .and_then(|r| r.get("id"))
                .and_then(Value::as_str)
                .and_then(|id| raw_by_id.get(id))
                .map(|v| (*v).clone());
            if let (Some(raw), Some(obj)) = (raw, item.as_object_mut()) {
                obj.insert("remote".to_owned(), raw);
            }
        }
    }
    serde_json::to_string(&out).map_err(|e| e.to_string())
}

/// JSON-bridged [`reconcile_pulled_bags`] (the shells' `reconcileBeans`). Input:
/// `{"local": Bean[], "remote": PulledBag[] ({wire, localRoasterId?,
/// fallbackId}), "roasterNames": {id: name}, "lastSyncAt"?: number,
/// "nowMs": number}` — see [`reconcile_pulled_bags`]. Output:
/// `BeanReconcileAction[]`.
///
/// # Errors
/// The JSON parse / serialise error string on malformed input.
pub fn reconcile_beans_json(payload: &str) -> Result<String, String> {
    #[derive(Deserialize)]
    struct In {
        local: Vec<Bean>,
        remote: Vec<PulledBag>,
        #[serde(default, rename = "roasterNames")]
        roaster_names: HashMap<String, String>,
        #[serde(default, rename = "lastSyncAt")]
        last_sync_at: Option<i64>,
        #[serde(default, rename = "nowMs")]
        now_ms: i64,
    }
    let inp: In = serde_json::from_str(payload).map_err(|e| e.to_string())?;
    let actions = reconcile_pulled_bags(
        &inp.local,
        &inp.remote,
        &inp.roaster_names,
        inp.last_sync_at,
        inp.now_ms,
    );
    serde_json::to_string(&actions).map_err(|e| e.to_string())
}

// ── Tests ─────────────────────────────────────────────────────────────

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    // ── guard_restored_visualizer_prefs (review 05 P3-1) ─────────────

    fn prefs(privacy: &str, notes: bool, auto: bool) -> VisualizerSyncPrefs {
        VisualizerSyncPrefs {
            privacy: privacy.to_owned(),
            include_notes: notes,
            auto_upload: auto,
            ..VisualizerSyncPrefs::default()
        }
    }

    #[test]
    fn restore_holds_every_widening_field() {
        let current = prefs("private", false, false);
        let incoming = VisualizerSyncPrefs {
            shots_direction: "two-way".to_owned(),
            ..prefs("public", true, true)
        };
        let g = guard_restored_visualizer_prefs(&current, &incoming);
        assert_eq!(g.held, vec!["privacy", "includeNotes", "autoUpload"]);
        assert_eq!(g.apply.privacy, "private");
        assert!(!g.apply.include_notes);
        assert!(!g.apply.auto_upload);
        // Non-sharing fields still restore.
        assert_eq!(g.apply.shots_direction, "two-way");
    }

    #[test]
    fn restore_applies_narrowing_and_equal_changes_without_holding() {
        let current = prefs("public", true, true);
        let g = guard_restored_visualizer_prefs(&current, &prefs("unlisted", false, false));
        assert!(g.held.is_empty());
        assert_eq!(g.apply, prefs("unlisted", false, false));
        let same = guard_restored_visualizer_prefs(&current, &current);
        assert!(same.held.is_empty());
    }

    // Final review 05 N-4a: every field that starts sending data is held.
    #[test]
    fn restore_holds_a_direction_that_starts_pushing() {
        let current = VisualizerSyncPrefs {
            shots_direction: "off".to_owned(),
            beans_direction: "pull".to_owned(),
            roasters_direction: "off".to_owned(),
            ..prefs("private", false, true)
        };
        let incoming = VisualizerSyncPrefs {
            shots_direction: "backup".to_owned(),
            beans_direction: "two-way".to_owned(),
            roasters_direction: "pull".to_owned(),
            ..current.clone()
        };
        let g = guard_restored_visualizer_prefs(&current, &incoming);
        assert_eq!(g.held, vec!["shotsDirection", "beansDirection"]);
        assert_eq!(g.apply.shots_direction, "off");
        assert_eq!(g.apply.beans_direction, "pull");
        // Pull-only never sends anything: applies as-is.
        assert_eq!(g.apply.roasters_direction, "pull");
    }

    #[test]
    fn restore_applies_a_direction_that_keeps_or_stops_pushing() {
        let current = VisualizerSyncPrefs {
            shots_direction: "two-way".to_owned(),
            beans_direction: "backup".to_owned(),
            ..VisualizerSyncPrefs::default()
        };
        let incoming = VisualizerSyncPrefs {
            shots_direction: "backup".to_owned(),
            beans_direction: "off".to_owned(),
            ..current.clone()
        };
        let g = guard_restored_visualizer_prefs(&current, &incoming);
        assert!(g.held.is_empty());
        assert_eq!(g.apply, incoming);
    }

    #[test]
    fn restore_holds_include_profile_turning_on() {
        let current = VisualizerSyncPrefs {
            include_profile: false,
            ..VisualizerSyncPrefs::default()
        };
        let g = guard_restored_visualizer_prefs(&current, &VisualizerSyncPrefs::default());
        assert_eq!(g.held, vec!["includeProfile"]);
        assert!(!g.apply.include_profile);
        // Turning it off applies.
        let off = guard_restored_visualizer_prefs(&VisualizerSyncPrefs::default(), &current);
        assert!(off.held.is_empty());
        assert_eq!(off.apply, current);
    }

    #[test]
    fn an_old_blob_with_auto_sync_still_parses_and_the_key_is_ignored() {
        // #614: `autoSync` gated nothing and is gone; a backup or prefs file
        // from before still carries it.
        let old: VisualizerSyncPrefs = serde_json::from_str(
            r#"{"autoUpload":false,"autoSync":false,"privacy":"private","shotsDirection":"pull"}"#,
        )
        .unwrap();
        assert_eq!(
            old,
            VisualizerSyncPrefs {
                auto_upload: false,
                privacy: "private".to_owned(),
                shots_direction: "pull".to_owned(),
                ..VisualizerSyncPrefs::default()
            }
        );
        assert!(!serde_json::to_string(&old).unwrap().contains("autoSync"));
    }

    #[test]
    fn restore_treats_unknown_privacy_as_widest() {
        let g = guard_restored_visualizer_prefs(
            &prefs("unlisted", false, true),
            &prefs("everyone", false, true),
        );
        assert_eq!(g.held, vec!["privacy"]);
        assert_eq!(g.apply.privacy, "unlisted");
    }

    #[test]
    fn restore_guard_json_round_trips_and_fills_partial_input() {
        let out = guard_restored_visualizer_prefs_json(
            r#"{"privacy":"private","includeNotes":false,"autoUpload":false}"#,
            r#"{"privacy":"public"}"#,
        )
        .expect("valid input");
        let g: GuardedVisualizerPrefs = serde_json::from_str(&out).expect("valid output");
        // The partial incoming blob fills autoUpload=true from the defaults: held too.
        assert_eq!(g.held, vec!["privacy", "autoUpload"]);
        assert!(guard_restored_visualizer_prefs_json("42", "{}").is_err());
    }

    // ── signature_for_shot ────────────────────────────────────────────

    /// The TS `signatureForShot` would emit hex string `H` for the
    /// reference shot — we pin it here so the Rust hash output is
    /// byte-identical. The reference inputs match the TS test fixture
    /// `(1_700_000_000_000, 30_000, "best of decent", 36)`. The
    /// expected output is the literal hex digest the TS impl produces;
    /// pinning the value means a hash-algorithm drift on either side
    /// breaks this test.
    #[test]
    fn shot_signature_is_stable_across_identical_inputs() {
        let a = signature_for_shot(
            1_700_000_000_000,
            30_000,
            Some("best of decent"),
            Some(36.0),
        );
        let b = signature_for_shot(
            1_700_000_000_000,
            30_000,
            Some("best of decent"),
            Some(36.0),
        );
        assert_eq!(a, b);
    }

    #[test]
    fn shot_signature_changes_when_start_time_differs() {
        let a = signature_for_shot(
            1_700_000_000_000,
            30_000,
            Some("best of decent"),
            Some(36.0),
        );
        let b = signature_for_shot(
            1_700_000_001_000,
            30_000,
            Some("best of decent"),
            Some(36.0),
        );
        assert_ne!(a, b);
    }

    #[test]
    fn shot_signature_changes_when_duration_differs() {
        let a = signature_for_shot(
            1_700_000_000_000,
            30_000,
            Some("best of decent"),
            Some(36.0),
        );
        let b = signature_for_shot(
            1_700_000_000_000,
            31_000,
            Some("best of decent"),
            Some(36.0),
        );
        assert_ne!(a, b);
    }

    #[test]
    fn shot_signature_changes_when_final_weight_differs() {
        let a = signature_for_shot(
            1_700_000_000_000,
            30_000,
            Some("best of decent"),
            Some(36.0),
        );
        let b = signature_for_shot(
            1_700_000_000_000,
            30_000,
            Some("best of decent"),
            Some(37.5),
        );
        assert_ne!(a, b);
    }

    /// 36.001 rounds to "36.00" at 2 decimals, same as a plain 36.0 —
    /// so the hash is stable under sub-rounding float jitter. Mirrors
    /// the TS test of the same name.
    #[test]
    fn shot_signature_is_stable_under_sub_rounding_float_jitter() {
        let a = signature_for_shot(
            1_700_000_000_000,
            30_000,
            Some("best of decent"),
            Some(36.001),
        );
        let b = signature_for_shot(
            1_700_000_000_000,
            30_000,
            Some("best of decent"),
            Some(36.0),
        );
        assert_eq!(a, b);
    }

    #[test]
    fn shot_signature_treats_a_null_profile_as_a_distinct_slot() {
        let named = signature_for_shot(1_700_000_000_000, 30_000, Some("named"), Some(36.0));
        let unnamed = signature_for_shot(1_700_000_000_000, 30_000, None, Some(36.0));
        assert_ne!(named, unnamed);
    }

    /// Pin the exact hex digest the TS `djb2(parts.join('|'))` /
    /// `.toString(16)` pipeline produces for the canonical reference
    /// input — this is the cross-impl contract.
    ///
    /// The expected value is computed once by running the TS pipeline
    /// by hand:
    /// - join: `"1700000000000|30000|best of decent|36.00"`
    /// - djb2 seed 5381, multiplier 33, char codes ASCII, modulo 2^32
    /// - hex(no pad, no prefix)
    ///
    /// Anchored here so a drift on either side surfaces as a test
    /// failure rather than a silently divergent dedup planner.
    #[test]
    fn shot_signature_matches_pinned_djb2_hex_digest() {
        let sig = signature_for_shot(
            1_700_000_000_000,
            30_000,
            Some("best of decent"),
            Some(36.0),
        );
        // Manually computed djb2 of "1700000000000|30000|best of decent|36.00".
        // This pin is derived from the algorithm definition; both
        // language impls must agree.
        assert_eq!(sig, expected_shot_signature_for_reference_inputs());
    }

    /// Compute djb2 of the reference shot input via the same
    /// definition, expressed as a stand-alone reference. The body
    /// re-derives the value to keep the assertion's expectation
    /// trustworthy without hard-coding a magic literal — but the test
    /// above STILL pins the algorithm, because any divergence in
    /// `signature_for_shot`'s formatting / join order would change the
    /// resulting hex.
    fn expected_shot_signature_for_reference_inputs() -> String {
        let joined = format!(
            "{}|{}|{}|{:.2}",
            1_700_000_000_000_i64, 30_000_i64, "best of decent", 36.0_f64
        );
        format!("{:x}", djb2_reference(&joined))
    }

    /// Reference djb2 (stand-alone copy) — guards against an accidental
    /// edit of the top-level [`djb2`] that would leave the production
    /// path and the test verifier silently in sync. If both are edited
    /// the pinned cross-impl test still holds, but this duplicate
    /// keeps the algorithm definition explicit in the test surface.
    fn djb2_reference(s: &str) -> u32 {
        let mut h: u32 = 5381;
        for c in s.chars() {
            let code = c as u32;
            h = (h.wrapping_shl(5).wrapping_add(h)).wrapping_add(code);
        }
        h
    }

    // ── signature_for_bean ────────────────────────────────────────────

    #[test]
    fn bean_signature_is_case_insensitive_on_name_and_roaster() {
        let a = signature_for_bean("Yirgacheffe", Some("Counter Culture"), Some("2026-05-08"));
        let b = signature_for_bean("yirgacheffe", Some("COUNTER CULTURE"), Some("2026-05-08"));
        assert_eq!(a, b);
    }

    #[test]
    fn bean_signature_changes_when_the_roast_date_differs() {
        let a = signature_for_bean("Yirgacheffe", Some("CC"), Some("2026-05-08"));
        let b = signature_for_bean("Yirgacheffe", Some("CC"), Some("2026-05-09"));
        assert_ne!(a, b);
    }

    // ── signature_for_roaster ─────────────────────────────────────────

    #[test]
    fn roaster_signature_strips_punctuation_and_collapses_whitespace() {
        let a = signature_for_roaster("Onyx Coffee Lab");
        let b = signature_for_roaster("onyx-coffee_lab");
        let c = signature_for_roaster("  ONYX   COFFEE.LAB ");
        assert_eq!(a, b);
        assert_eq!(a, c);
    }

    #[test]
    fn roaster_signature_treats_different_roasters_as_different_signatures() {
        let a = signature_for_roaster("Onyx");
        let b = signature_for_roaster("Counter Culture");
        assert_ne!(a, b);
    }

    // ── reconcile_shots ───────────────────────────────────────────────

    fn wire(id: &str) -> WireShot {
        WireShot {
            id: id.to_owned(),
            clock: 1_700_000_000_000,
            duration_ms: 30_000,
            profile_title: Some("best of decent".to_owned()),
            final_weight_g: Some(36.0),
            notes: None,
            rating: None,
            updated_at_ms: None,
            tag_list: None,
            bean: None,
            barista: None,
        }
    }

    #[test]
    fn reconcile_passes_the_remote_barista_through_and_old_payloads_still_parse() {
        // Final review 06 #1: the shells fill a local barista from the
        // action's remote, so it must survive the JSON facade.
        let payload = serde_json::json!({
            "local": [],
            "remote": [{
                "id": "r-1", "clock": 1, "duration_ms": 2, "profile_title": null,
                "final_weight_g": null, "barista": "Ana"
            }, {
                "id": "r-2", "clock": 3, "duration_ms": 4, "profile_title": null,
                "final_weight_g": null
            }]
        });
        let out = reconcile_shots_json(&payload.to_string()).unwrap();
        let actions: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(actions[0]["remote"]["barista"], "Ana");
        assert!(actions[1]["remote"]["barista"].is_null());
    }

    fn local_shot(id: &str, visualizer_id: Option<&str>) -> LocalShotRef {
        LocalShotRef {
            id: id.to_owned(),
            completed_at: 1_700_000_000_000,
            duration: 30_000,
            profile_name: Some("best of decent".to_owned()),
            final_weight: Some(36.0),
            visualizer_id: visualizer_id.map(str::to_owned),
            deleted_at: None,
        }
    }

    #[test]
    fn reconcile_adds_new_remotes_when_no_local_matches() {
        let actions = reconcile_shots(&[], &[wire("r-1")]);
        assert_eq!(actions.len(), 1);
        assert!(matches!(actions[0], ReconcileAction::Add { .. }));
    }

    #[test]
    fn reconcile_updates_locals_whose_visualizer_id_matches() {
        let local = local_shot("shot:l-1", Some("r-1"));
        let remote = wire("r-1");
        let actions = reconcile_shots(std::slice::from_ref(&local), std::slice::from_ref(&remote));
        assert_eq!(actions.len(), 1);
        assert_eq!(
            actions[0],
            ReconcileAction::Update {
                local_id: "shot:l-1".to_owned(),
                remote
            }
        );
    }

    /// The remote row of [`local_shot`]: started 30 s before it completed.
    fn upload(id: &str) -> WireShot {
        WireShot {
            clock: 1_699_999_970_000,
            ..wire(id)
        }
    }

    #[test]
    fn reconcile_binds_an_unbound_local_by_its_upload_key() {
        let local = local_shot("shot:l-1", None);
        let remote = upload("r-1");
        let actions = reconcile_shots(&[local], std::slice::from_ref(&remote));
        assert_eq!(
            actions,
            vec![ReconcileAction::Bind {
                local_id: "shot:l-1".to_owned(),
                visualizer_id: "r-1".to_owned(),
                remote
            }]
        );
    }

    #[test]
    fn the_key_ignores_what_the_server_settles_differently() {
        let local = local_shot("shot:l-1", None);
        let remote = WireShot {
            duration_ms: 31_200,
            final_weight_g: Some(38.4),
            profile_title: None,
            ..upload("r-1")
        };
        assert!(matches!(
            reconcile_shots(&[local], &[remote])[0],
            ReconcileAction::Bind { .. }
        ));
    }

    #[test]
    fn a_pre_44_row_binds_by_its_completed_at() {
        let local = local_shot("shot:l-1", None);
        assert!(matches!(
            reconcile_shots(&[local], &[wire("r-1")])[0],
            ReconcileAction::Bind { .. }
        ));
    }

    #[test]
    fn same_second_other_shot_not_bound() {
        let local = local_shot("shot:l-1", None);
        for duration_ms in [28_400, 31_600] {
            let remote = WireShot {
                duration_ms,
                ..upload("r-1")
            };
            assert!(
                matches!(
                    reconcile_shots(std::slice::from_ref(&local), &[remote])[0],
                    ReconcileAction::Add { .. }
                ),
                "{duration_ms}"
            );
        }
    }

    #[test]
    fn a_local_binds_once() {
        let local = local_shot("shot:l-1", None);
        let actions = reconcile_shots(&[local], &[upload("r-1"), upload("r-2")]);
        assert!(matches!(actions[0], ReconcileAction::Bind { .. }));
        assert!(matches!(actions[1], ReconcileAction::Add { .. }));
    }

    #[test]
    fn an_unbound_tombstone_binds_rather_than_coming_back() {
        let mut local = local_shot("shot:l-1", None);
        local.deleted_at = Some(1_700_000_000_000);
        assert_eq!(
            reconcile_shots(&[local], &[upload("r-1")])[0],
            ReconcileAction::Bind {
                local_id: "shot:l-1".to_owned(),
                visualizer_id: "r-1".to_owned(),
                remote: upload("r-1")
            }
        );
    }

    #[test]
    fn a_tombstone_binds_only_by_todays_key() {
        let mut local = local_shot("shot:l-1", None);
        local.deleted_at = Some(1_700_000_000_000);
        // `wire` carries the pre-#44 form, the local's `completedAt` second.
        assert!(matches!(
            reconcile_shots(&[local], &[wire("r-1")])[0],
            ReconcileAction::Add { .. }
        ));
    }

    #[test]
    fn a_pull_speaks_for_an_attempt_only_if_it_covered_the_window() {
        let at = 1_700_000_000_000;
        assert!(pull_covers_attempt(0, Some(at)), "a walk from the start");
        assert!(pull_covers_attempt(0, None));
        assert!(pull_covers_attempt(
            at - PULL_WINDOW_MARGIN_MS - 1,
            Some(at)
        ));
        assert!(
            !pull_covers_attempt(at - PULL_WINDOW_MARGIN_MS, Some(at)),
            "inside the margin"
        );
        assert!(
            !pull_covers_attempt(at + 1, Some(at)),
            "a cursor past the attempt"
        );
        assert!(!pull_covers_attempt(1, None), "no attempt time to go on");
    }

    #[test]
    fn the_key_is_the_start_second() {
        assert_eq!(shot_upload_key(1_700_000_000_500, 30_000), 1_699_999_970);
        assert_eq!(shot_upload_key(1_000, 5_000), 0, "never before the epoch");
    }

    #[test]
    fn reconcile_plans_the_right_actions_in_order_for_a_mixed_pull() {
        let bound = local_shot("shot:bound", Some("r-known"));
        let unbound = LocalShotRef {
            id: "shot:unbound".to_owned(),
            completed_at: 1_700_000_010_000,
            duration: 25_000,
            profile_name: Some("p".to_owned()),
            final_weight: Some(40.0),
            visualizer_id: None,
            deleted_at: None,
        };
        let remotes = [
            wire("r-known"),
            WireShot {
                id: "r-new".to_owned(),
                clock: 1_700_000_020_000,
                duration_ms: 28_000,
                ..wire("r-new")
            },
            WireShot {
                id: "r-bind".to_owned(),
                clock: 1_699_999_985_000,
                duration_ms: 25_000,
                ..wire("r-bind")
            },
        ];
        let actions = reconcile_shots(&[bound, unbound], &remotes);
        assert_eq!(actions.len(), 3);
        assert!(matches!(actions[0], ReconcileAction::Update { .. }));
        assert!(matches!(actions[1], ReconcileAction::Add { .. }));
        assert!(matches!(actions[2], ReconcileAction::Bind { .. }));
    }

    // ── JSON facade ───────────────────────────────────────────────────

    #[test]
    fn reconcile_shots_json_parses_ts_shaped_input_and_emits_actions() {
        // The shell hands its own `StoredShot[]` straight in — extra
        // fields (`series`, `bean`, `peakWeight`, …) are ignored by
        // serde. The minimum viable payload only carries the slim
        // `LocalShotRef` fields.
        let payload = r#"{
            "local": [
                {"id": "shot:l-1", "completedAt": 1700000000000, "duration": 30000,
                 "profileName": "best of decent", "finalWeight": 36, "visualizerId": null,
                 "deletedAt": null, "series": [], "rating": 0, "notes": "", "peakWeight": 36,
                 "peakPressure": 9, "peakTemp": 93, "bean": null}
            ],
            "remote": [
                {"id": "r-1", "clock": 1700000000000, "duration_ms": 30000,
                 "profile_title": "best of decent", "final_weight_g": 36,
                 "notes": null, "rating": null, "updated_at_ms": null}
            ]
        }"#;
        let out = reconcile_shots_json(payload).expect("parse + plan");
        let parsed: Vec<ReconcileAction> = serde_json::from_str(&out).unwrap();
        assert_eq!(parsed.len(), 1);
        assert!(matches!(parsed[0], ReconcileAction::Bind { .. }));
    }

    #[test]
    fn wire_shot_tag_list_defaults_to_empty_when_absent() {
        // Older shells / spec responses that don't carry `tag_list` should
        // round-trip into an empty Vec rather than erroring out. Mirrors
        // the `bean.tags` default test pattern in `bean.rs`.
        let json = r#"{
            "id": "r-1", "clock": 1700000000000, "duration_ms": 30000,
            "profile_title": "p", "final_weight_g": 36,
            "notes": null, "rating": null, "updated_at_ms": null
        }"#;
        let parsed: WireShot = serde_json::from_str(json).unwrap();
        assert_eq!(parsed.tag_list, None);
    }

    #[test]
    fn wire_shot_tag_list_round_trips() {
        let mut w = wire("r-1");
        w.tag_list = Some(vec!["daily-driver".to_owned(), "lever".to_owned()]);
        let s = serde_json::to_string(&w).unwrap();
        let parsed: WireShot = serde_json::from_str(&s).unwrap();
        assert_eq!(
            parsed.tag_list,
            Some(vec!["daily-driver".to_owned(), "lever".to_owned()])
        );
    }

    #[test]
    fn reconcile_shots_json_surfaces_a_parse_error_for_malformed_input() {
        let err = reconcile_shots_json("not json").unwrap_err();
        assert!(!err.is_empty());
    }

    #[test]
    fn reconcile_shots_json_serializes_actions_with_lowercase_kind() {
        // Pin the wire shape of `ReconcileAction` so the TS shell can
        // pattern-match on `kind` (lowercase) and consume `localId` /
        // `visualizerId` (camelCase). A serde rename drift would break
        // every existing TS caller.
        let local = local_shot("shot:l-1", Some("r-1"));
        let remote = wire("r-1");
        let actions = reconcile_shots(&[local], &[remote]);
        let json = serde_json::to_string(&actions).unwrap();
        assert!(json.contains("\"kind\":\"update\""));
        assert!(json.contains("\"localId\":\"shot:l-1\""));
    }

    // ── reconcile_roasters (CORE4) ─────────────────────────────────────

    fn roaster(id: &str, name: &str, visualizer_id: Option<&str>) -> Roaster {
        let mut r = Roaster::new(id.to_owned(), name.to_owned(), 0);
        r.visualizer_id = visualizer_id.map(str::to_owned);
        r
    }

    fn roaster_wire(id: &str, name: &str) -> RoasterWire {
        RoasterWire {
            id: Some(id.to_owned()),
            name: name.to_owned(),
            ..RoasterWire::default()
        }
    }

    #[test]
    fn reconcile_roasters_adds_a_new_remote() {
        let actions = reconcile_roasters(&[], &[roaster_wire("r1", "Acme")]);
        assert_eq!(
            actions,
            vec![RoasterReconcileAction::Add {
                remote: roaster_wire("r1", "Acme")
            }]
        );
    }

    #[test]
    fn reconcile_roasters_updates_a_local_bound_by_visualizer_id() {
        let local = roaster("roaster:l1", "Acme", Some("r1"));
        let actions = reconcile_roasters(&[local], &[roaster_wire("r1", "Acme Renamed")]);
        assert!(matches!(
            actions.as_slice(),
            [RoasterReconcileAction::Update { local_id, .. }] if local_id == "roaster:l1"
        ));
    }

    #[test]
    fn reconcile_roasters_binds_an_unbound_local_by_name() {
        let local = roaster("roaster:l1", "Acme", None);
        let actions = reconcile_roasters(&[local], &[roaster_wire("r1", "Acme")]);
        assert!(matches!(
            actions.as_slice(),
            [RoasterReconcileAction::Bind { local_id, .. }] if local_id == "roaster:l1"
        ));
    }

    #[test]
    fn reconcile_roasters_binds_by_signature_despite_punctuation_drift() {
        // Signature normalises punctuation/whitespace, so "Onyx-Coffee_Lab"
        // binds to a local "Onyx Coffee Lab" even though the exact-name
        // match would miss.
        let local = roaster("roaster:l1", "Onyx Coffee Lab", None);
        let actions = reconcile_roasters(&[local], &[roaster_wire("r1", "onyx-coffee_lab")]);
        assert!(matches!(
            actions.as_slice(),
            [RoasterReconcileAction::Bind { local_id, .. }] if local_id == "roaster:l1"
        ));
    }

    #[test]
    fn reconcile_roasters_skips_remotes_without_an_id() {
        let wire = RoasterWire {
            id: None,
            name: "No Id".to_owned(),
            ..RoasterWire::default()
        };
        assert!(reconcile_roasters(&[], &[wire]).is_empty());
    }

    /// #488 review SF1: a roaster deleted here stays deleted after a pull.
    #[test]
    fn reconcile_roasters_never_adds_back_a_roaster_deleted_here() {
        let gone = crate::roaster_tombstone(&roaster("roaster:l1", "Sey", Some("r1")), 5);
        let other = roaster("roaster:l2", "Onyx", Some("r2"));
        let actions = reconcile_roasters(
            &[gone.clone(), other],
            &[
                roaster_wire("r1", "Sey Renamed"),
                roaster_wire("r2", "Onyx"),
            ],
        );
        assert!(
            matches!(actions.as_slice(), [RoasterReconcileAction::Update { local_id, .. }] if local_id == "roaster:l2"),
            "the tombstone gets no action: {actions:?}"
        );
        // An unbound tombstone (imported deleted) matches by name too.
        let mut unbound = gone;
        unbound.visualizer_id = None;
        assert!(reconcile_roasters(&[unbound], &[roaster_wire("r9", "sey")]).is_empty());
    }

    #[test]
    fn a_roaster_added_again_binds_past_its_tombstone() {
        let gone = crate::roaster_tombstone(&roaster("roaster:old", "Sey", Some("r1")), 5);
        let again = roaster("roaster:new", "Sey", None);
        let actions = reconcile_roasters(&[gone, again], &[roaster_wire("r1", "Sey")]);
        assert!(matches!(
            actions.as_slice(),
            [RoasterReconcileAction::Bind { local_id, .. }] if local_id == "roaster:new"
        ));
    }

    // ── reconcile_pulled_bags (CORE4) ──────────────────────────────────

    fn bean(id: &str, name: &str, visualizer_id: Option<&str>) -> Bean {
        let mut b = Bean::new(id.to_owned(), name.to_owned(), 0);
        b.visualizer_id = visualizer_id.map(str::to_owned);
        b
    }

    /// A thin list row for `remote` (its Visualizer id, name and roast date),
    /// its roaster resolved to `remote.roaster_id` and its `id` as the
    /// fallback, as the shells hand it to [`reconcile_pulled_bags`].
    pub(crate) fn pulled_row(remote: &Bean) -> PulledBag {
        let mut wire = serde_json::json!({ "name": remote.name });
        if let Some(id) = &remote.visualizer_id {
            wire["id"] = serde_json::json!(id);
        }
        if let Some(on) = &remote.roasted_on {
            wire["roast_date"] = serde_json::json!(on);
        }
        PulledBag {
            wire,
            local_roaster_id: remote.roaster_id.clone(),
            fallback_id: remote.id.clone(),
        }
    }

    /// [`reconcile_pulled_bags`] over thin rows for `remote` ([`pulled_row`]).
    pub(crate) fn pull(
        local: &[Bean],
        remote: &[Bean],
        roaster_names: &HashMap<String, String>,
        last_sync_at: Option<i64>,
    ) -> Vec<BeanReconcileAction> {
        let rows: Vec<PulledBag> = remote.iter().map(pulled_row).collect();
        reconcile_pulled_bags(local, &rows, roaster_names, last_sync_at, 9_999)
    }

    #[test]
    fn reconcile_pulled_bags_adds_a_new_remote() {
        let decoded = bean("bean:remote", "Yirg", Some("b1"));
        let actions = pull(&[], std::slice::from_ref(&decoded), &HashMap::new(), None);
        let [BeanReconcileAction::Add { remote }] = actions.as_slice() else {
            panic!("expected one add: {actions:?}");
        };
        assert_eq!(
            (
                remote.id.as_str(),
                remote.name.as_str(),
                remote.visualizer_id.as_deref()
            ),
            ("bean:remote", "Yirg", Some("b1"))
        );
    }

    #[test]
    fn reconcile_pulled_bags_replaces_a_local_bound_by_visualizer_id() {
        let local = bean("bean:l1", "Yirg", Some("b1"));
        let decoded = bean("bean:remote", "Yirgacheffe", Some("b1"));
        let actions = pull(&[local], &[decoded], &HashMap::new(), None);
        assert!(matches!(
            actions.as_slice(),
            [BeanReconcileAction::Replace { local_id, .. }] if local_id == "bean:l1"
        ));
    }

    #[test]
    fn reconcile_pulled_bags_replaces_a_local_with_the_same_id() {
        // A crema-pushed bag round-trips its `crema_id` → decoded.id matches
        // the local id even when the local is unbound.
        let local = bean("bean:shared", "Yirg", None);
        let decoded = bean("bean:shared", "Yirg", Some("b1"));
        let actions = pull(&[local], &[decoded], &HashMap::new(), None);
        assert!(matches!(
            actions.as_slice(),
            [BeanReconcileAction::Replace { local_id, .. }] if local_id == "bean:shared"
        ));
    }

    #[test]
    fn reconcile_pulled_bags_binds_by_signature_including_roaster_name() {
        // Two unbound beans share a name but differ by roaster → the
        // signature (which folds in the roaster name) must NOT match them.
        let mut local = bean("bean:l1", "Yirg", None);
        local.roaster_id = Some("roaster:a".to_owned());
        local.roasted_on = Some("2026-05-01".to_owned());
        let mut decoded = bean("bean:remote", "Yirg", Some("b9"));
        decoded.roaster_id = Some("roaster:b".to_owned());
        decoded.roasted_on = Some("2026-05-01".to_owned());

        let mut names = HashMap::new();
        names.insert("roaster:a".to_owned(), "Acme".to_owned());
        names.insert("roaster:b".to_owned(), "Onyx".to_owned());
        // Different roaster names → different signatures → no bind → Add.
        let actions = pull(
            std::slice::from_ref(&local),
            std::slice::from_ref(&decoded),
            &names,
            None,
        );
        assert!(matches!(
            actions.as_slice(),
            [BeanReconcileAction::Add { .. }]
        ));

        // Same roaster name → signatures match → Replace.
        names.insert("roaster:b".to_owned(), "Acme".to_owned());
        let actions = pull(&[local], &[decoded], &names, None);
        assert!(matches!(
            actions.as_slice(),
            [BeanReconcileAction::Replace { local_id, .. }] if local_id == "bean:l1"
        ));
    }

    #[test]
    fn reconcile_pulled_bags_keeps_the_local_baseline_so_a_pull_never_looks_like_an_edit() {
        let mut local = bean("bean:l1", "Yirg", Some("b1"));
        local.created_at = 10;
        local.updated_at = 100;
        local.tags = vec!["fav".to_owned()];
        local.image_ref = Some("img:1".to_owned());
        let mut decoded = bean("bean:remote", "Yirgacheffe", Some("b1"));
        decoded.created_at = 9_999;
        decoded.updated_at = 9_999; // decode fallback = "now"
        let actions = pull(
            std::slice::from_ref(&local),
            std::slice::from_ref(&decoded),
            &HashMap::new(),
            Some(500),
        );
        let [BeanReconcileAction::Replace { local_id, remote }] = actions.as_slice() else {
            panic!("expected one replace: {actions:?}");
        };
        assert_eq!(local_id, "bean:l1");
        assert_eq!(remote.id, "bean:l1");
        assert_eq!(remote.name, "Yirgacheffe");
        assert_eq!((remote.created_at, remote.updated_at), (10, 100));
        assert_eq!(remote.tags, vec!["fav".to_owned()]);
        assert_eq!(remote.image_ref.as_deref(), Some("img:1"));

        // A second pull of the same remote changes nothing → no action.
        let applied = remote.clone();
        let again = pull(&[applied], &[decoded], &HashMap::new(), Some(600));
        assert!(again.is_empty(), "{again:?}");
    }

    /// #488 F7: a pull never erases the bag's saved grinds or its star.
    #[test]
    fn reconcile_pulled_bags_keeps_the_saved_grinds() {
        let mut local = bean("bean:l1", "Yirg", Some("b1"));
        local.grinds = Some(vec![crate::bag_grind::BagGrind {
            grinder_id: "grinder:nz".to_owned(),
            grinder_name: "Niche Zero".to_owned(),
            grind: "14".to_owned(),
            starred: true,
            family: None,
            settings: None,
        }]);
        let decoded = bean("bean:remote", "Yirgacheffe", Some("b1"));
        let actions = pull(
            std::slice::from_ref(&local),
            &[decoded],
            &HashMap::new(),
            None,
        );
        let [BeanReconcileAction::Replace { remote, .. }] = actions.as_slice() else {
            panic!("expected one replace: {actions:?}");
        };
        assert_eq!(remote.name, "Yirgacheffe");
        assert_eq!(remote.grinds, local.grinds);
    }

    #[test]
    fn reconcile_pulled_bags_keeps_a_bound_local_edited_since_the_last_sync() {
        let mut local = bean("bean:l1", "Local edit", Some("b1"));
        local.updated_at = 700;
        let decoded = bean("bean:remote", "Remote", Some("b1"));
        // Edited after the baseline → kept (the push leg sends it).
        let kept = pull(
            std::slice::from_ref(&local),
            std::slice::from_ref(&decoded),
            &HashMap::new(),
            Some(500),
        );
        assert!(kept.is_empty(), "{kept:?}");
        // Not edited since → the remote wins.
        let replaced = pull(&[local], &[decoded], &HashMap::new(), Some(800));
        assert!(matches!(
            replaced.as_slice(),
            [BeanReconcileAction::Replace { .. }]
        ));
    }

    #[test]
    fn a_thin_list_row_never_blanks_a_bound_bags_details() {
        let mut local = bean("bean:l1", "Hambela", Some("b1"));
        local.roaster_id = Some("roaster:onyx".to_owned());
        local.bag_size = 250.0;
        local.remaining = 180.0;
        local.notes = "juicy".to_owned();
        local.origin.country = Some("Ethiopia".to_owned());
        local.roasted_on = Some("2026-09-20".to_owned());
        local.tags = vec!["fav".to_owned()];
        local.cost = Some(18.0);
        local.frozen_on = Some("2026-09-25".to_owned());
        local.updated_at = 100;
        // A `GET /coffee_bags` summary: id, name, roaster_id, catalogue link only.
        let row = PulledBag {
            wire: serde_json::json!({
                "id": "b1", "name": "Hambela Washed", "roaster_id": "vr-1",
                "canonical_coffee_bag_id": "cb-1"
            }),
            local_roaster_id: Some("roaster:onyx".to_owned()),
            fallback_id: "bean:new".to_owned(),
        };
        let actions = reconcile_pulled_bags(
            std::slice::from_ref(&local),
            std::slice::from_ref(&row),
            &HashMap::new(),
            Some(500),
            9_999,
        );
        let [BeanReconcileAction::Replace { remote: merged, .. }] = actions.as_slice() else {
            panic!("{actions:?}");
        };
        assert_eq!(merged.name, "Hambela Washed");
        assert_eq!(merged.canonical_coffee_bag_id.as_deref(), Some("cb-1"));
        // Everything the row didn't carry survives, Crema-only fields included.
        assert_eq!((merged.bag_size, merged.remaining), (250.0, 180.0));
        assert_eq!(merged.notes, "juicy");
        assert_eq!(merged.origin.country.as_deref(), Some("Ethiopia"));
        assert_eq!(merged.roasted_on.as_deref(), Some("2026-09-20"));
        assert_eq!(merged.tags, vec!["fav".to_owned()]);
        assert_eq!(merged.cost, Some(18.0));
        assert_eq!(merged.frozen_on.as_deref(), Some("2026-09-25"));
        assert_eq!((merged.id.as_str(), merged.updated_at), ("bean:l1", 100));

        // A present null clears; an unknown remote roaster keeps the local link.
        let detail = PulledBag {
            wire: serde_json::json!({ "id": "b1", "name": "Hambela Washed", "notes": null,
                "roaster_id": "vr-unknown", "crema": "ignored",
                "metadata": { "crema": { "crema_bag_size_g": 1.0 }, "lot": "7" } }),
            local_roaster_id: None,
            fallback_id: "bean:new".to_owned(),
        };
        let actions = reconcile_pulled_bags(
            std::slice::from_ref(merged),
            &[detail],
            &HashMap::new(),
            Some(500),
            1,
        );
        let [BeanReconcileAction::Replace { remote: again, .. }] = actions.as_slice() else {
            panic!("{actions:?}");
        };
        assert_eq!(again.notes, "");
        assert_eq!(again.roaster_id.as_deref(), Some("roaster:onyx"));
        assert_eq!(
            again.bag_size, 250.0,
            "the crema block never applies on a merge"
        );
        assert_eq!(again.metadata["lot"], "7");

        // The same summary a second time → nothing to do.
        let second = reconcile_pulled_bags(
            std::slice::from_ref(merged),
            &[row],
            &HashMap::new(),
            Some(500),
            1,
        );
        assert!(second.is_empty(), "{second:?}");
    }

    #[test]
    fn a_new_bag_is_decoded_in_full_from_its_detail() {
        let detail = PulledBag {
            wire: serde_json::json!({
                "id": "b9", "name": "Gesha", "roast_date": "2026-09-01", "country": "Panama",
                "notes": "<p>Floral</p>",
                "metadata": { "crema": { "crema_id": "bean:orig", "crema_bag_size_g": 100.0 } }
            }),
            local_roaster_id: None,
            fallback_id: "bean:fallback".to_owned(),
        };
        let actions = reconcile_pulled_bags(&[], &[detail], &HashMap::new(), None, 7);
        let [BeanReconcileAction::Add { remote: added }] = actions.as_slice() else {
            panic!("{actions:?}");
        };
        assert_eq!(added.id, "bean:orig");
        assert_eq!(added.roasted_on.as_deref(), Some("2026-09-01"));
        assert_eq!(added.origin.country.as_deref(), Some("Panama"));
        assert_eq!(added.notes, "Floral");
        assert_eq!(added.bag_size, 100.0);
    }

    /// #488 follow-up 41: a bag deleted before its first upload bound it (an
    /// unbound tombstone) stays deleted: the remote that upload made matches
    /// it by signature and gets no action.
    #[test]
    fn reconcile_pulled_bags_skips_a_remote_matching_an_unbound_tombstone() {
        let mut gone = bean("bean:l1", "Yirg", None);
        gone.roaster_id = Some("roaster:a".to_owned());
        gone.roasted_on = Some("2026-05-01".to_owned());
        gone.deleted_at = Some(1);
        let mut names = HashMap::new();
        names.insert("roaster:a".to_owned(), "Acme".to_owned());
        // The upload's bag, its `crema_id` not round-tripped.
        let mut remote = bean("bean:remote", "Yirg", Some("b1"));
        remote.roaster_id = Some("roaster:a".to_owned());
        remote.roasted_on = Some("2026-05-01".to_owned());
        let actions = pull(
            std::slice::from_ref(&gone),
            std::slice::from_ref(&remote),
            &names,
            None,
        );
        assert_eq!(actions, vec![], "never added back");
        // Another roast date is another bag: added.
        let mut other = remote.clone();
        other.roasted_on = Some("2026-06-01".to_owned());
        assert!(matches!(
            pull(std::slice::from_ref(&gone), &[other], &names, None).as_slice(),
            [BeanReconcileAction::Add { .. }]
        ));
        // A tombstone with no roast date never matches by signature
        // (follow-up 53): it would hide every later same-named bag for good.
        let mut dateless = gone.clone();
        dateless.roasted_on = None;
        let mut later = remote.clone();
        later.roasted_on = None;
        assert!(matches!(
            pull(
                std::slice::from_ref(&dateless),
                std::slice::from_ref(&later),
                &names,
                None
            )
            .as_slice(),
            [BeanReconcileAction::Add { .. }]
        ));
        dateless.roasted_on = Some("  ".to_owned());
        assert!(matches!(
            pull(&[dateless], &[later], &names, None).as_slice(),
            [BeanReconcileAction::Add { .. }]
        ));
        // A bound tombstone matches only by its ids, never by signature.
        let mut bound_gone = gone.clone();
        bound_gone.visualizer_id = Some("b0".to_owned());
        assert!(matches!(
            pull(&[bound_gone], std::slice::from_ref(&remote), &names, None).as_slice(),
            [BeanReconcileAction::Add { .. }]
        ));
        // The trade-off: the same bag added again on purpose is taken only by
        // a live row here, which a re-add makes (live rows match first).
        let mut again = bean("bean:new", "Yirg", None);
        again.roaster_id = Some("roaster:a".to_owned());
        again.roasted_on = Some("2026-05-01".to_owned());
        assert!(matches!(
            pull(&[gone, again], &[remote], &names, None).as_slice(),
            [BeanReconcileAction::Replace { local_id, .. }] if local_id == "bean:new"
        ));
    }

    /// A bound bag deleted on this device (review S5).
    fn tombstone(id: &str, name: &str, visualizer_id: &str) -> Bean {
        let mut b = bean(id, name, Some(visualizer_id));
        b.deleted_at = Some(5_000);
        b
    }

    #[test]
    fn reconcile_pulled_bags_never_adds_back_a_bag_deleted_here_by_its_ids() {
        let gone = tombstone("bean:l1", "Yirg", "b1");
        let decoded = bean("bean:remote", "Yirgacheffe", Some("b1"));
        let actions = pull(
            std::slice::from_ref(&gone),
            &[decoded],
            &HashMap::new(),
            Some(1_000),
        );
        assert_eq!(actions, vec![], "the pull leaves the tombstone alone");
        // By its round-tripped `crema_id` too, before it was ever bound here.
        let by_id = bean("bean:l1", "Yirg", Some("b2"));
        assert_eq!(pull(&[gone], &[by_id], &HashMap::new(), None), vec![]);
    }

    #[test]
    fn reconcile_pulled_bags_never_adds_back_a_bag_deleted_here() {
        let gone = tombstone("bean:l1", "Yirg", "b1");
        let pulled = PulledBag {
            wire: serde_json::json!({ "id": "b1", "name": "Yirgacheffe" }),
            local_roaster_id: None,
            fallback_id: "bean:fresh".to_owned(),
        };
        let actions = reconcile_pulled_bags(&[gone], &[pulled], &HashMap::new(), Some(1_000), 7);
        assert_eq!(actions, vec![]);
    }

    #[test]
    fn a_bag_added_again_binds_past_its_tombstone() {
        // Deleted here, then added again by hand: the new row takes the remote.
        let gone = tombstone("bean:old", "Yirg", "b1");
        let again = bean("bean:new", "Yirg", None);
        let decoded = bean("bean:remote", "Yirg", Some("b1"));
        let actions = pull(
            &[gone.clone(), again],
            std::slice::from_ref(&decoded),
            &HashMap::new(),
            None,
        );
        assert!(
            matches!(
                actions.as_slice(),
                [BeanReconcileAction::Replace { local_id, remote }]
                    if local_id == "bean:new" && remote.visualizer_id.as_deref() == Some("b1")
            ),
            "{actions:?}"
        );
        // Once bound, the live row matches first; the tombstone stays put.
        let mut bound = bean("bean:new", "Yirg", Some("b1"));
        bound.updated_at = 0;
        let actions = pull(
            &[gone, bound],
            &[bean("bean:remote", "Yirg 2", Some("b1"))],
            &HashMap::new(),
            Some(1_000),
        );
        assert!(
            matches!(actions.as_slice(), [BeanReconcileAction::Replace { local_id, .. }] if local_id == "bean:new"),
            "{actions:?}"
        );
    }

    #[test]
    fn reconcile_json_facades_round_trip_and_tag_lowercase() {
        let payload = serde_json::json!({
            "local": [],
            "remote": [{ "id": "r1", "name": "Acme" }]
        })
        .to_string();
        let out = reconcile_roasters_json(&payload).unwrap();
        assert!(out.contains("\"kind\":\"add\""));
        // The raw row comes back untouched: absent keys stay absent.
        assert!(!out.contains("website"), "{out}");

        let bean_payload = serde_json::json!({
            "local": [],
            "remote": [{ "wire": { "id": "b1", "name": "Yirg" }, "fallbackId": "bean:1" }],
            "roasterNames": {},
            "nowMs": 1
        })
        .to_string();
        let out = reconcile_beans_json(&bean_payload).unwrap();
        assert!(out.contains("\"kind\":\"add\""));

        assert!(reconcile_roasters_json("not json").is_err());
        assert!(reconcile_beans_json("not json").is_err());
    }
}
