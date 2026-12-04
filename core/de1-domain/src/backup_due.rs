//! When a backup is due (#619: one rule for both shells).
//!
//! - [`backup_reminder_due`]: the nudge to back up (#487). Once the last
//!   backup (a file or a Drive copy, by hand or automatic) is
//!   [`BACKUP_REMINDER_DAYS`] days old and there are shots newer than it, the
//!   shell asks for one. Never backed up, the clock starts at the oldest
//!   shot, so a new user isn't asked on day one. A dismissal puts it off for
//!   as long again, and until there are shots newer than the dismissal. No
//!   shots, no reminder.
//! - [`auto_backup_due`]: the automatic Drive copy (#36). Due when the last
//!   attempt is [`AUTO_BACKUP_INTERVAL_MS`] old (seven times that for a weekly
//!   cadence), or there was none.
//!
//! A clock behind the last backup is never due: the gap is negative.
//! Neither rule backs anything up or deletes anything.

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// How old the last backup gets, with new shots since, before the reminder
/// shows.
pub const BACKUP_REMINDER_DAYS: i64 = 14;

/// The gap between two automatic Drive copies on the daily cadence.
pub const AUTO_BACKUP_INTERVAL_MS: i64 = DAY_MS;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// The newest and oldest live shots' times (unix ms).
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShotSpan {
    #[typeshare(serialized_as = "I64")]
    pub newest_ms: i64,
    #[typeshare(serialized_as = "I64")]
    pub oldest_ms: i64,
}

/// [`backup_reminder_due`]'s input. `nowMs` is required; a missing time
/// reads as "never" and missing `shots` as none.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BackupReminderInput {
    #[typeshare(serialized_as = "I64")]
    pub now_ms: i64,
    /// The last backup this device made, of any kind.
    #[typeshare(serialized_as = "Option<I64>")]
    pub last_backup_at_ms: Option<i64>,
    /// When the reminder was last dismissed.
    #[typeshare(serialized_as = "Option<I64>")]
    pub dismissed_at_ms: Option<i64>,
    /// The live shots' span, or `None` with no shots.
    pub shots: Option<ShotSpan>,
}

/// Whether the backup reminder shows: see the module docs.
#[must_use]
pub fn backup_reminder_due(input: &BackupReminderInput) -> bool {
    let Some(shots) = input.shots else {
        return false;
    };
    let covered = input.last_backup_at_ms.max(input.dismissed_at_ms);
    // Nothing newer than the last backup, or than the dismissal.
    if covered.is_some_and(|at| shots.newest_ms <= at) {
        return false;
    }
    let since = input
        .last_backup_at_ms
        .unwrap_or(shots.oldest_ms)
        .max(input.dismissed_at_ms.unwrap_or(i64::MIN));
    input.now_ms.saturating_sub(since) >= BACKUP_REMINDER_DAYS * DAY_MS
}

/// JSON-bridged [`backup_reminder_due`]: a [`BackupReminderInput`] JSON in,
/// a JSON boolean out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`, including one
/// without `nowMs`.
pub fn backup_reminder_due_json(input_json: &str) -> Result<String, String> {
    let input: BackupReminderInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&backup_reminder_due(&input)).map_err(|e| e.to_string())
}

/// [`auto_backup_due`]'s input. Every field but `lastAutoAtMs` is required.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AutoBackupDueInput {
    #[typeshare(serialized_as = "I64")]
    pub now_ms: i64,
    /// The last automatic attempt, or `None` for never.
    #[typeshare(serialized_as = "Option<I64>")]
    pub last_auto_at_ms: Option<i64>,
    /// The weekly cadence rather than the daily one.
    pub weekly: bool,
}

/// Whether the automatic Drive copy is due: see the module docs.
#[must_use]
pub fn auto_backup_due(input: &AutoBackupDueInput) -> bool {
    let interval = if input.weekly {
        7 * AUTO_BACKUP_INTERVAL_MS
    } else {
        AUTO_BACKUP_INTERVAL_MS
    };
    input
        .last_auto_at_ms
        .is_none_or(|last| input.now_ms.saturating_sub(last) >= interval)
}

/// JSON-bridged [`auto_backup_due`]: an [`AutoBackupDueInput`] JSON in, a
/// JSON boolean out.
///
/// # Errors
/// The JSON parse error string on a malformed `input_json`, including one
/// without `nowMs` or `weekly`.
pub fn auto_backup_due_json(input_json: &str) -> Result<String, String> {
    let input: AutoBackupDueInput = serde_json::from_str(input_json).map_err(|e| e.to_string())?;
    serde_json::to_string(&auto_backup_due(&input)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_795_000_000_000;

    fn span(newest_days_ago: i64, oldest_days_ago: i64) -> Option<ShotSpan> {
        Some(ShotSpan {
            newest_ms: NOW - newest_days_ago * DAY_MS,
            oldest_ms: NOW - oldest_days_ago * DAY_MS,
        })
    }

    fn due(last: Option<i64>, dismissed: Option<i64>, shots: Option<ShotSpan>) -> bool {
        backup_reminder_due(&BackupReminderInput {
            now_ms: NOW,
            last_backup_at_ms: last,
            dismissed_at_ms: dismissed,
            shots,
        })
    }

    #[test]
    fn the_reminder_waits_fourteen_days_with_newer_shots() {
        assert!(!due(None, None, None));
        assert!(!due(Some(NOW - 100 * DAY_MS), None, None));
        assert!(due(Some(NOW - 14 * DAY_MS), None, span(1, 30)));
        assert!(!due(Some(NOW - 14 * DAY_MS + 1), None, span(1, 30)));
        assert!(!due(Some(NOW - 20 * DAY_MS), None, span(20, 30)));
        assert!(!due(None, None, span(0, 13)));
        assert!(due(None, None, span(0, 14)));
        let last = Some(NOW - 40 * DAY_MS);
        assert!(!due(last, Some(NOW - 13 * DAY_MS), span(1, 60)));
        assert!(due(last, Some(NOW - 14 * DAY_MS), span(1, 60)));
        assert!(!due(last, Some(NOW - 15 * DAY_MS), span(16, 60)));
        assert!(!due(Some(NOW + 5 * DAY_MS), None, span(-6, 30)));
    }

    #[test]
    fn the_automatic_copy_waits_a_day_or_a_week() {
        let at = |last: Option<i64>, weekly| {
            auto_backup_due(&AutoBackupDueInput {
                now_ms: NOW,
                last_auto_at_ms: last,
                weekly,
            })
        };
        assert!(at(None, false));
        assert!(at(None, true));
        assert!(at(Some(NOW - DAY_MS), false));
        assert!(!at(Some(NOW - DAY_MS + 1), false));
        assert!(!at(Some(NOW - 7 * DAY_MS + 1), true));
        assert!(at(Some(NOW - 7 * DAY_MS), true));
        assert!(!at(Some(NOW + DAY_MS), false));
        assert!(at(Some(i64::MIN), false));
    }

    #[test]
    fn the_inputs_are_checked() {
        assert!(backup_reminder_due_json("{}").is_err());
        assert!(auto_backup_due_json(r#"{"nowMs":1}"#).is_err());
        assert_eq!(
            auto_backup_due_json(r#"{"nowMs":1,"weekly":false}"#).unwrap(),
            "true"
        );
        assert_eq!(backup_reminder_due_json(r#"{"nowMs":1}"#).unwrap(), "false");
    }
}
