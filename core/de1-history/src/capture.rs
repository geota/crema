//! Pure immutable capture and history-write wire types. Both bridges and the
//! app can build the exact same payload without linking SQLite.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// A row to write: its `row_json` (the P3 `ShotRow`, the truth), and on
/// Android its heavy parts.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RowIn {
    /// The row, as a JSON object with an `id`.
    pub row_json: String,
    /// Profile and brew series, for `shot_heavy`. `None`, or a field `None`,
    /// keeps what is stored (M10).
    pub heavy: Option<Heavy>,
    /// The row was pulled from a remote (Visualizer): when it is new and
    /// another row already holds its `visualizer_id`, nothing is written and
    /// the existing row's id comes back (N8).
    pub pulled: bool,
}

impl RowIn {
    /// A row with no heavy parts, not pulled.
    #[must_use]
    pub fn new(row_json: impl Into<String>) -> RowIn {
        RowIn {
            row_json: row_json.into(),
            heavy: None,
            pulled: false,
        }
    }
}

/// A row's heavy parts (`shot_heavy`, Android). Truth after the flip.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Heavy {
    /// The profile, as JSON.
    pub profile_json: Option<String>,
    /// The brew series, as JSON.
    pub brew_series_json: Option<String>,
}

pub use de1_domain::{
    CaptureAuthority, CaptureCheckpoint, CaptureRevision, OpenRunProjection, OwnedShot,
    OwnerRelease,
};

/// Local evidence for a potentially rowless terminal transition. Read from
/// the current durable receipt and its canonical raw linked group under the
/// same exclusive history/input gate; never infer it from positive owners.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecipeCaptureGroupEvidence {
    pub stamp: CaptureRevision,
    pub run_id: String,
    pub has_linked_rows: bool,
}

/// One immutable capture of a newly kept shot (including Undo), a run close,
/// or both, including a light whole-run row for a recipe with no shots.
/// Existing rows and closed runs are never replaced.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeCaptureCommit {
    /// Exact predecessor, or None for the first capture in this authority.
    pub expected: Option<CaptureRevision>,
    pub checkpoint: CaptureCheckpoint,
    /// The run affected by this capture, not necessarily the newly rearmed run.
    pub run_id: String,
    pub rows: Vec<RowIn>,
    /// New closed record as originally encoded by the core, including extras.
    pub closed_run_json: Option<String>,
    /// Exact former positive owners superseded by a newly captured row at
    /// the same step. Their old rows and links stay intact; only the active
    /// or closing part's positive owner changes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replaced_shots: Vec<OwnedShot>,
    /// Exact active owner release, separately ordered from new captures:
    /// an interrupted redo leaves the older row linked; a detach unlinks it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub released_shots: Vec<OwnerRelease>,
    /// The actual live hand-brew debit plan, fingerprinted with its row.
    /// No plan on recovered/ordinary rows (no bag effect replay).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brew_debit: Option<de1_domain::BrewDebitPlan>,
    /// Fresh physical component's exact existing debit, if planned by the
    /// ordered caller. Undo/recovery must not re-debit a previously ground dose.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub component_debit: Option<de1_domain::ComponentDebitPlan>,
    /// Rowless physical-abort effect, committed before offering Undo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aborted_ground: Option<de1_domain::AbortedGroundEffect>,
    /// Exact previously acknowledged physical-abort effect when keeping
    /// that actual row on Undo. No new component debit belongs to this row.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prior_abort: Option<RecipeCaptureEffectMarker>,
    /// Exact prior marker of the device's atomic bean-library effect save.
    /// This remains unchanged by ordinary session-only or no-effect captures;
    /// a physical abort always advances it, even without any bag change.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_library_effect: Option<RecipeCaptureEffectMarker>,
    /// A discrete session checkpoint without a capture or ownership change.
    /// It may replace an actually unused group, not merely an empty set
    /// of positive owners. The store verifies the prior group in the same
    /// transaction before advancing the receipt.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub session_only: bool,
    /// The close's run-only row goes in only if the run has no row in
    /// History when this lands (X66). The store decides inside its own
    /// write: when the run has one, the row is left out and the stored run
    /// record names no summary row.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub run_only_if_no_rows: bool,
}

/// The one immutable outstanding local capture in the shell's durable
/// journal. Persist this exact envelope before calling `Store::apply`;
/// the original RPC identity is part of the delivery, never regenerated
/// after an uncertain result. Not portable history, not a general outbox.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecipeCaptureJournalItem {
    pub tab: String,
    pub seq: u64,
    pub at_ms: i64,
    pub capture: RecipeCaptureCommit,
}

#[cfg(feature = "store")]
impl RecipeCaptureJournalItem {
    pub(crate) fn valid_identity(&self) -> bool {
        !self.tab.trim().is_empty() && self.seq != 0 && i64::try_from(self.seq).is_ok()
    }
}

/// Delivery state of the original persisted journal item, read from one
/// consistent SQLite cut. Only Committed is a receipt for effects. Ready
/// allows the exact retry, not a new capture or a library mutation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum RecipeCaptureDelivery {
    Ready,
    Committed,
    /// It doesn't follow the stored checkpoint, so it can never land: as
    /// definite as a refused apply (#1187), and it changed nothing.
    Refused {
        reason: String,
    },
    Blocked {
        reason: String,
    },
}

/// What the store made of a numbered recipe entry (X66): written, or a
/// verdict, in one transaction. Only [`Self::NotYet`] is retried.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RecipeEntryWrite {
    /// Written now.
    Written,
    /// Its number is already used: written before, or set aside before.
    AlreadyWritten,
    /// An earlier number isn't written yet, or an earlier abort waits for
    /// its library acknowledgement: send it again later, in order.
    NotYet { reason: String },
    /// The store will never take it. Its number is used up and its new
    /// shots were written as plain rows with no recipe (#1197), in the same
    /// transaction; the shell applies `plain`'s bag debits.
    SetAside {
        reason: String,
        plain: RecipeCapturePlain,
    },
    /// It belongs to a history that is gone (erased, or restored over):
    /// nothing is written, not even a plain shot. In a file a recovery made
    /// after a lost history, one with a new shot is [`Self::SetAside`] (#1343).
    Discarded,
}

/// Device-local marker stored atomically with affected bean weights, never
/// a portable library field. It proves an acknowledged capture's effects
/// already landed when a crash occurred before deleting its journal item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecipeCaptureEffectMarker {
    pub stamp: CaptureRevision,
    pub fingerprint: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeCaptureBagUpdate {
    pub bean_id: String,
    pub before: de1_domain::BagWeight,
    pub remaining: f32,
    pub emptied: bool,
}

/// The caller reads current (non-tombstoned) local bags and its durable
/// marker under the same library writer lock. Apply means save *all* the
/// changes + marker together, await durable success, then retire journal.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum RecipeCaptureLibraryEffects {
    NoChange,
    AlreadyApplied,
    Apply {
        marker: RecipeCaptureEffectMarker,
        updates: Vec<RecipeCaptureBagUpdate>,
    },
    Blocked {
        reason: String,
    },
}

/// What is kept of a capture the store refuses (#1187): its new shots as
/// plain rows with no recipe, each with its own bag debit. The shape of the
/// shells' unowned delivery, which is how each lands, in this order.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipeCapturePlain {
    /// The machine's shot before a hand brew, as their debits follow each
    /// other. Empty when the capture brings nothing new.
    pub parts: Vec<RecipePlainPart>,
    /// What was left out and why, for the app's log.
    pub left_out: Vec<String>,
    /// One of its new shots could not be kept: it is not in history.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub shot_lost: bool,
}

/// One new shot and its bag debit.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipePlainPart {
    /// `None` for an aborted shot: only its ground coffee counts.
    pub row_json: Option<String>,
    pub debit: Option<RecipePlainDebit>,
}

/// An exact bag update: the bag was at `before` when the shot was captured.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecipePlainDebit {
    pub bean_id: String,
    pub before: f32,
    pub remaining: f32,
}

#[cfg(feature = "store")]
impl RecipePlainDebit {
    pub(crate) fn new(
        bag: Option<&de1_domain::BrewDebitBag>,
        debit: &de1_domain::ShotDebit,
    ) -> Option<Self> {
        let bag = bag?;
        Some(Self {
            bean_id: bag.bean_id.clone(),
            before: bag.weight.remaining,
            remaining: debit.remaining?,
        })
    }
}

impl RecipeCaptureCommit {
    /// Fingerprint the exact serialized immutable payload, not the RPC
    /// envelope. The original envelope is checked separately at delivery.
    pub fn fingerprint(&self) -> Result<[u8; 32], serde_json::Error> {
        Ok(Sha256::digest(serde_json::to_vec(self)?).into())
    }
}

/// One local-library fact cut, read under its exclusive writer gate.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecipeCaptureEffectsInput {
    pub item: RecipeCaptureJournalItem,
    pub marker: Option<RecipeCaptureEffectMarker>,
    pub bags: Vec<de1_domain::BrewDebitBag>,
}

/// A numbered entry's library effects (X66): its commit, as written, with
/// the library's marker and bags now.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecipeEntryEffectsInput {
    pub commit: RecipeCaptureCommit,
    pub marker: Option<RecipeCaptureEffectMarker>,
    pub bags: Vec<de1_domain::BrewDebitBag>,
}

/// A numbered entry's spent grounds, acknowledged after the marker and
/// weights are saved (X66).
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecipeEntryGroundAck {
    pub commit: RecipeCaptureCommit,
    pub marker: RecipeCaptureEffectMarker,
}

/// Exact physical-abort library acknowledgement after saving the marker.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecipeCaptureGroundAck {
    pub item: RecipeCaptureJournalItem,
    pub marker: RecipeCaptureEffectMarker,
}
