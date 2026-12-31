//! What crema knows about DE1 firmware builds — a small, explicitly versioned
//! table of Decent's published builds, and a classifier that says what an
//! installed build *means* against it.
//!
//! ## Why a table, not `installed < latest`
//!
//! DE1 build numbers are not chronological. de1app shipped **1363** in Sep 2023
//! (`de1app:09baaa10`) and reverted to **1333** in Jan 2024 (`c8087ad0`,
//! "before the STANDBY switch bootup message bug"); 1337 … 1358 followed in
//! 2026. A raw numeric compare reads a machine left on 1363 as *newer* than
//! 1358. So every comparison goes through [`KNOWN_FIRMWARE_BUILDS`]: a
//! rolled-back row is [`FirmwareBuildStatus::RolledBack`], and only a build
//! above the newest released row reads as
//! [`FirmwareBuildStatus::NewerThanKnown`].
//!
//! ## Two sources: the label and the file
//!
//! What a build is *called* and which channel *serves* it are separate facts,
//! and since 2026-12-09 they disagree. The table keeps both.
//!
//! - **The label** ([`KnownFirmwareBuild::stable_release`], [`FirmwareLabel`])
//!   comes from Decent's release page, `github.com/decentespresso/decent-firmware`.
//!   Its `de1-stable-v1358.0.0` (2026-12-09) is the only DE1 release there and
//!   says 1358 is stable. decaid labels 1358 stable too
//!   (`assets/firmware/manifest.json`).
//! - **The file** ([`KnownFirmwareBuild::channels`], [`FirmwareChannel`]) comes
//!   from de1app's sync folders,
//!   `https://fast.decentespresso.com/download/sync/<channel>/fw/bootfwupdate.dat`.
//!   Read 2026-12-31: `de1plus` (its default) and `de1beta` still serve
//!   **1333**, and `de1nightly` serves **1358**. So Decent's own app still
//!   installs 1333.
//!
//! [`stable_firmware_build`] goes by the label. It is the build crema
//! recommends to a DE1 on an older or withdrawn one, as decaid does. 1333 is an
//! older build: the updater still lists it for going back, and never recommends
//! it.
//!
//! ## The channel that isn't Decent's own
//!
//! **1359** is a build Decent made for Decenza (delivered 2026-10-30; Decenza
//! `6f81941b`, `resources/firmware/manifest.json`), never published in de1app
//! or decaid and on none of Decent's own channels. It answers a requested
//! `SteamRinse` with `Steam` (see `de1-app`'s `machine_requests`). Its row is
//! [`KnownBuildState::Vendor`] on [`FirmwareChannel::NightlyDecenza`], which is
//! not an official channel ([`FirmwareChannel::is_official`]). So there are two
//! answers to "what is newest", and they are never mixed:
//!
//! - [`newest_known_firmware_build`]: Decent's newest, on its own channels.
//!   Updates and the updater's first choice go by [`stable_firmware_build`],
//!   which is never newer than this.
//! - [`FirmwareBuildReport::newest_pre_release`]: a build on another channel, only while it is
//!   newer than Decent's newest. The updater offers it for the user to pick
//!   (`firmware_image::offered_firmware`). Once Decent serves the same build or
//!   a newer one there is no such answer.
//!
//! ## Maintenance
//!
//! Bump [`KNOWN_FIRMWARE_BUILDS_REVISION`] and [`KNOWN_FIRMWARE_BUILDS_VERIFIED`]
//! on every edit. Sources: `git log -- de1plus/fw/bootfwupdate.dat` in de1app
//! (each row cites its commit), the release page and the channels above. The
//! table starts at the build Decent's own app installs; anything below the stable
//! build classifies as [`FirmwareBuildStatus::OlderThanStable`], row or not.

use serde::{Deserialize, Serialize};
use typeshare::typeshare;

/// Revision of [`KNOWN_FIRMWARE_BUILDS`]. Bump on every edit to the table.
pub const KNOWN_FIRMWARE_BUILDS_REVISION: u32 = 4;

/// The date the table was last checked against Decent's release page and its
/// live update channels (ISO 8601).
pub const KNOWN_FIRMWARE_BUILDS_VERIFIED: &str = "2026-12-31";

/// Where a firmware file is served from. Decent makes every build; three of the
/// channels are its own (de1app's), and one is another app's. These are the
/// channels' names, not what a build is called: see [`FirmwareLabel`].
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FirmwareChannel {
    /// `de1plus`, de1app's default channel: what Decent's own app installs. It
    /// can be behind the stable build.
    Stable,
    /// `de1beta`.
    Beta,
    /// `de1nightly`.
    Nightly,
    /// Pre-releases Decent makes for the Decenza app, served by Decenza's
    /// public GitHub repository. Not an official channel.
    NightlyDecenza,
}

impl FirmwareChannel {
    /// Whether Decent itself serves this channel.
    #[must_use]
    pub const fn is_official(self) -> bool {
        match self {
            Self::Stable | Self::Beta | Self::Nightly => true,
            Self::NightlyDecenza => false,
        }
    }
}

/// What crema calls a build in the updater's list. It goes by Decent's release
/// page, not by the channel that serves the file.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FirmwareLabel {
    /// Decent's newest stable build.
    Stable,
    /// Older than the stable build. Kept for going back, never recommended.
    Older,
    /// Newer than the stable build, on one of Decent's own channels.
    EarlyAccess,
    /// A pre-release Decent made for the Decenza app.
    NightlyDecenza,
}

/// Whether a build in the table is a live release or one Decent withdrew.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnownBuildState {
    /// Published and never withdrawn (it may since have been superseded).
    Released,
    /// Published, then withdrawn — Decent reverted to an older build.
    RolledBack,
    /// Made by Decent for another app and never on Decent's own channels
    /// (1359, for Decenza).
    Vendor,
}

/// One row of [`KNOWN_FIRMWARE_BUILDS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KnownFirmwareBuild {
    /// The build number the DE1 reports at MMR `0x800010`.
    pub build: u32,
    /// When de1app first shipped it (commit date, ISO 8601); for a vendor
    /// build, when Decent delivered it.
    pub released: &'static str,
    /// The de1app commit that shipped it; empty for a vendor build, which
    /// de1app never shipped.
    pub de1app_commit: &'static str,
    /// The tag Decent's release page published this build under as stable
    /// (`github.com/decentespresso/decent-firmware`), if it did. This is where
    /// the "stable" label comes from, whatever `channels` says.
    pub stable_release: Option<&'static str>,
    /// The channels serving this build on [`KNOWN_FIRMWARE_BUILDS_VERIFIED`].
    pub channels: &'static [FirmwareChannel],
    /// Released, rolled back, or a vendor build.
    pub state: KnownBuildState,
}

/// Decent's DE1 firmware builds from the one its own app installs up, plus the
/// rolled-back 1363 and the vendor build 1359. Revision
/// [`KNOWN_FIRMWARE_BUILDS_REVISION`].
pub const KNOWN_FIRMWARE_BUILDS: &[KnownFirmwareBuild] = &[
    // Shipped 2022-11-14 (360f4def); restored 2024-01-18 when 1363 was
    // reverted (c8087ad0). Still what de1plus and de1beta serve, so what
    // Decent's own app installs. Not on the release page.
    KnownFirmwareBuild {
        build: 1333,
        released: "2022-11-14",
        de1app_commit: "360f4def",
        stable_release: None,
        channels: &[FirmwareChannel::Stable, FirmwareChannel::Beta],
        state: KnownBuildState::Released,
    },
    KnownFirmwareBuild {
        build: 1337,
        released: "2026-03-23",
        de1app_commit: "d2b0180c",
        stable_release: None,
        channels: &[],
        state: KnownBuildState::Released,
    },
    KnownFirmwareBuild {
        build: 1341,
        released: "2026-03-24",
        de1app_commit: "e8a133f8",
        stable_release: None,
        channels: &[],
        state: KnownBuildState::Released,
    },
    KnownFirmwareBuild {
        build: 1342,
        released: "2026-03-25",
        de1app_commit: "fa8eb78a",
        stable_release: None,
        channels: &[],
        state: KnownBuildState::Released,
    },
    KnownFirmwareBuild {
        build: 1346,
        released: "2026-04-01",
        de1app_commit: "e9233f42",
        stable_release: None,
        channels: &[],
        state: KnownBuildState::Released,
    },
    KnownFirmwareBuild {
        build: 1352,
        released: "2026-04-20",
        de1app_commit: "74cacdcd",
        stable_release: None,
        channels: &[],
        state: KnownBuildState::Released,
    },
    // On the release page as stable since 2026-12-09. The file is still served
    // from de1nightly.
    KnownFirmwareBuild {
        build: 1358,
        released: "2026-08-10",
        de1app_commit: "25a66f66",
        stable_release: Some("de1-stable-v1358.0.0"),
        channels: &[FirmwareChannel::Nightly],
        state: KnownBuildState::Released,
    },
    // Decent's special build for Decenza, delivered 2026-10-30 as
    // fwupdate-1C5874E1-1359.dat (Decenza 6f81941b, manifest.json "early
    // access"); not in de1app, not on any channel of Decent's own.
    KnownFirmwareBuild {
        build: 1359,
        released: "2026-10-30",
        de1app_commit: "",
        stable_release: None,
        channels: &[FirmwareChannel::NightlyDecenza],
        state: KnownBuildState::Vendor,
    },
    // Shipped 2023-09-18, reverted to 1333 on 2024-01-18 (c8087ad0). Its
    // number is higher than every 2026 build, but it is not newer.
    KnownFirmwareBuild {
        build: 1363,
        released: "2023-09-18",
        de1app_commit: "09baaa10",
        stable_release: None,
        channels: &[],
        state: KnownBuildState::RolledBack,
    },
];

/// What an installed build means against [`KNOWN_FIRMWARE_BUILDS`]. Each
/// variant is a status key the shells map to localized copy.
#[typeshare]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FirmwareBuildStatus {
    /// No build to classify: no DE1 connected, or MMR `0x800010` not read yet
    /// (or it read 0).
    Unknown,
    /// The newest released build in the table.
    Newest,
    /// Decent's stable build, when it has a newer one that isn't stable yet.
    Stable,
    /// Newer than Decent's stable build, older than the newest release.
    BetweenStableAndNewest,
    /// Older than Decent's stable build.
    OlderThanStable,
    /// A build Decent published and then withdrew (e.g. 1363). Not "newer",
    /// whatever its number.
    RolledBack,
    /// A pre-release Decent made for another app, on none of its own channels
    /// (1359, Decenza's). Whether it is still the newest one is
    /// [`FirmwareBuildReport::newest_pre_release`].
    VendorBuild,
    /// Above the newest released build and not a known rolled-back one —
    /// released after this table was written.
    NewerThanKnown,
}

/// The classification plus the reference points the shells need to explain
/// it.
#[typeshare]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FirmwareBuildReport {
    /// What the installed build means.
    pub status: FirmwareBuildStatus,
    /// The installed build, when known.
    pub installed: Option<u32>,
    /// Decent's newest: the newest released build on its own channels. Never
    /// a pre-release from another channel.
    pub newest_build: u32,
    /// The newest pre-release from another channel (Decenza's), only while it
    /// is newer than `newest_build`.
    pub newest_pre_release: Option<u32>,
    /// Crema recommends Decent's stable build: the installed one is older, or
    /// was withdrawn.
    pub official_update: bool,
    /// Decent's newest stable build, by its release page.
    pub stable_build: u32,
    /// The build Decent's own app installs (its default channel). It can be
    /// older than `stable_build`.
    pub decent_app_build: u32,
    /// The channels serving the installed build today (empty when
    /// none do, or the build is unknown).
    pub channels: Vec<FirmwareChannel>,
    /// [`KNOWN_FIRMWARE_BUILDS_REVISION`].
    pub table_revision: u32,
    /// [`KNOWN_FIRMWARE_BUILDS_VERIFIED`].
    pub table_verified: String,
}

/// The table everything here goes by: [`KNOWN_FIRMWARE_BUILDS`], or the one a
/// test set with [`test_tables`].
pub(crate) fn known_builds() -> &'static [KnownFirmwareBuild] {
    #[cfg(any(test, feature = "test-tables"))]
    if let Some(rows) = test_tables::current() {
        return rows;
    }
    KNOWN_FIRMWARE_BUILDS
}

/// The table as it would be after Decent moves a channel, for tests.
#[cfg(any(test, feature = "test-tables"))]
pub mod test_tables {
    use std::cell::Cell;

    use super::{FirmwareChannel, KNOWN_FIRMWARE_BUILDS, KnownBuildState, KnownFirmwareBuild};

    thread_local! {
        static ROWS: Cell<Option<&'static [KnownFirmwareBuild]>> = const { Cell::new(None) };
    }

    pub(super) fn current() -> Option<&'static [KnownFirmwareBuild]> {
        ROWS.get()
    }

    /// The table with Decent's `channel` on `build` and everything else as it is.
    #[must_use]
    pub fn moved(channel: FirmwareChannel, build: u32) -> Vec<KnownFirmwareBuild> {
        let on = |row: &KnownFirmwareBuild| -> &'static [FirmwareChannel] {
            let left = row.channels.iter().copied().filter(|&c| c != channel);
            let added = (row.build == build).then_some(channel);
            Vec::leak(left.chain(added).collect())
        };
        let mut rows = KNOWN_FIRMWARE_BUILDS.to_vec();
        if !rows.iter().any(|row| row.build == build) {
            rows.push(KnownFirmwareBuild {
                build,
                released: "2027-01-15",
                de1app_commit: "0000000a",
                stable_release: None,
                channels: &[],
                state: KnownBuildState::Released,
            });
        }
        for row in &mut rows {
            row.channels = on(row);
            if row.build == build {
                row.state = KnownBuildState::Released;
            }
        }
        rows
    }

    /// [`moved`] to Nightly, with `build` on the release page as stable too.
    #[must_use]
    pub fn published(build: u32) -> Vec<KnownFirmwareBuild> {
        let mut rows = moved(FirmwareChannel::Nightly, build);
        for row in rows.iter_mut().filter(|row| row.build == build) {
            row.stable_release = Some("de1-stable-test");
        }
        rows
    }

    /// Run `f` with [`moved`] as the table, on this thread.
    pub fn with_moved<R>(channel: FirmwareChannel, build: u32, f: impl FnOnce() -> R) -> R {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                ROWS.set(None);
            }
        }
        let _reset = Reset;
        ROWS.set(Some(Vec::leak(moved(channel, build))));
        f()
    }
}

/// The table row for `build`, if it has one.
#[must_use]
pub fn known_firmware_build(build: u32) -> Option<&'static KnownFirmwareBuild> {
    known_builds().iter().find(|row| row.build == build)
}

/// Decent's newest: the newest released build in the table, never a rolled-back
/// one or a pre-release from another channel.
#[must_use]
pub fn newest_known_firmware_build() -> u32 {
    newest_official_in(known_builds())
}

/// [`newest_known_firmware_build`] over `rows`.
fn newest_official_in(rows: &[KnownFirmwareBuild]) -> u32 {
    rows.iter()
        .filter(|row| row.state == KnownBuildState::Released)
        .map(|row| row.build)
        .max()
        .unwrap_or(0)
}

/// The newest build on a channel that isn't Decent's own, only while it is
/// newer than every build Decent serves itself.
pub(crate) fn newest_pre_release_in(rows: &[KnownFirmwareBuild]) -> Option<u32> {
    let official = newest_official_in(rows);
    rows.iter()
        .filter(|row| row.state == KnownBuildState::Vendor)
        .filter(|row| row.channels.iter().any(|c| !c.is_official()))
        .map(|row| row.build)
        .max()
        .filter(|&build| build > official)
}

/// Decent's newest stable build: the newest one its release page published as
/// stable. This is the build crema recommends.
#[must_use]
pub fn stable_firmware_build() -> u32 {
    stable_in(known_builds())
}

/// [`stable_firmware_build`] over `rows`.
pub(crate) fn stable_in(rows: &[KnownFirmwareBuild]) -> u32 {
    rows.iter()
        .filter(|row| row.state == KnownBuildState::Released && row.stable_release.is_some())
        .map(|row| row.build)
        .max()
        .unwrap_or(0)
}

/// Whether `build` is newer than Decent's stable build. A withdrawn build isn't,
/// whatever its number.
pub(crate) fn newer_than_stable_in(rows: &[KnownFirmwareBuild], build: u32) -> bool {
    build > stable_in(rows)
        && !rows
            .iter()
            .any(|row| row.build == build && row.state == KnownBuildState::RolledBack)
}

/// What to call `build`, one of the pinned images.
pub(crate) fn label_in(rows: &[KnownFirmwareBuild], build: u32) -> FirmwareLabel {
    let stable = stable_in(rows);
    let vendor = rows
        .iter()
        .any(|row| row.build == build && row.state == KnownBuildState::Vendor);
    if vendor {
        FirmwareLabel::NightlyDecenza
    } else if build == stable {
        FirmwareLabel::Stable
    } else if build < stable {
        FirmwareLabel::Older
    } else {
        FirmwareLabel::EarlyAccess
    }
}

/// The build `channel` serves, per the table.
#[must_use]
pub fn channel_build(channel: FirmwareChannel) -> u32 {
    channel_build_in(known_builds(), channel)
}

fn channel_build_in(rows: &[KnownFirmwareBuild], channel: FirmwareChannel) -> u32 {
    rows.iter()
        .find(|row| row.channels.contains(&channel))
        .map_or(0, |row| row.build)
}

/// Classify an installed DE1 firmware build (MMR `0x800010`) against
/// [`KNOWN_FIRMWARE_BUILDS`].
///
/// `None` and `Some(0)` are [`FirmwareBuildStatus::Unknown`]. A rolled-back
/// row wins over any numeric position; then the newest release, the stable
/// build, and the ranges either side of them.
#[must_use]
pub fn classify_firmware_build(installed: Option<u32>) -> FirmwareBuildReport {
    classify_in(known_builds(), installed)
}

/// [`classify_firmware_build`] against `rows`.
fn classify_in(rows: &[KnownFirmwareBuild], installed: Option<u32>) -> FirmwareBuildReport {
    let installed = installed.filter(|&b| b != 0);
    let newest = newest_official_in(rows);
    let stable = stable_in(rows);
    let row = installed.and_then(|b| rows.iter().find(|row| row.build == b));
    let status = match installed {
        None => FirmwareBuildStatus::Unknown,
        Some(_) if row.is_some_and(|r| r.state == KnownBuildState::RolledBack) => {
            FirmwareBuildStatus::RolledBack
        }
        Some(_) if row.is_some_and(|r| r.state == KnownBuildState::Vendor) => {
            FirmwareBuildStatus::VendorBuild
        }
        Some(b) if b > newest => FirmwareBuildStatus::NewerThanKnown,
        Some(b) if b == newest => FirmwareBuildStatus::Newest,
        Some(b) if b == stable => FirmwareBuildStatus::Stable,
        Some(b) if b > stable => FirmwareBuildStatus::BetweenStableAndNewest,
        Some(_) => FirmwareBuildStatus::OlderThanStable,
    };
    let official_update = installed.is_some_and(|b| !newer_than_stable_in(rows, b) && b != stable);
    FirmwareBuildReport {
        status,
        installed,
        newest_build: newest,
        newest_pre_release: newest_pre_release_in(rows),
        official_update,
        stable_build: stable,
        decent_app_build: channel_build_in(rows, FirmwareChannel::Stable),
        channels: row.map(|r| r.channels.to_vec()).unwrap_or_default(),
        table_revision: KNOWN_FIRMWARE_BUILDS_REVISION,
        table_verified: KNOWN_FIRMWARE_BUILDS_VERIFIED.to_string(),
    }
}

/// [`classify_firmware_build`] as JSON, for the wasm + uniffi bridges.
#[must_use]
pub fn classify_firmware_build_json(installed: Option<u32>) -> String {
    // Serializing this plain struct cannot fail; degrade to a minimal
    // Unknown report rather than panic.
    serde_json::to_string(&classify_firmware_build(installed))
        .unwrap_or_else(|_| r#"{"status":"Unknown"}"#.to_string())
}

#[cfg(test)]
mod tests {
    use super::test_tables::{moved, published};
    use super::*;

    fn status(build: u32) -> FirmwareBuildStatus {
        classify_firmware_build(Some(build)).status
    }

    #[test]
    fn the_table_matches_decents_release_page_and_channels_on_the_verified_date() {
        assert_eq!(KNOWN_FIRMWARE_BUILDS_REVISION, 4);
        assert_eq!(KNOWN_FIRMWARE_BUILDS_VERIFIED, "2026-12-31");
        assert_eq!(stable_firmware_build(), 1358);
        let tags: Vec<_> = KNOWN_FIRMWARE_BUILDS
            .iter()
            .filter_map(|row| Some((row.build, row.stable_release?)))
            .collect();
        assert_eq!(tags, [(1358, "de1-stable-v1358.0.0")]);
        assert_eq!(channel_build(FirmwareChannel::Stable), 1333);
        assert_eq!(channel_build(FirmwareChannel::Beta), 1333);
        assert_eq!(channel_build(FirmwareChannel::Nightly), 1358);
        assert_eq!(channel_build(FirmwareChannel::NightlyDecenza), 1359);
        assert_eq!(newest_known_firmware_build(), 1358);
    }

    #[test]
    fn the_table_is_well_formed() {
        // Sorted, no duplicates.
        for pair in KNOWN_FIRMWARE_BUILDS.windows(2) {
            assert!(
                pair[0].build < pair[1].build,
                "{} !< {}",
                pair[0].build,
                pair[1].build
            );
        }
        // Each channel serves exactly one build, never a rolled-back one, and
        // another app's builds are never on one of Decent's own.
        for channel in [
            FirmwareChannel::Stable,
            FirmwareChannel::Beta,
            FirmwareChannel::Nightly,
            FirmwareChannel::NightlyDecenza,
        ] {
            let rows: Vec<_> = KNOWN_FIRMWARE_BUILDS
                .iter()
                .filter(|r| r.channels.contains(&channel))
                .collect();
            assert_eq!(rows.len(), 1, "{channel:?}");
            if channel.is_official() {
                assert_eq!(rows[0].state, KnownBuildState::Released);
            } else {
                assert_ne!(rows[0].state, KnownBuildState::RolledBack);
            }
        }
        // Decent's newest is on one of its own channels.
        let newest = known_firmware_build(newest_known_firmware_build()).unwrap();
        assert!(newest.channels.iter().any(|c| c.is_official()));
        // The table starts at the build Decent's own app installs.
        assert_eq!(
            KNOWN_FIRMWARE_BUILDS[0].build,
            channel_build(FirmwareChannel::Stable)
        );
    }

    #[test]
    fn missing_build_is_unknown() {
        let report = classify_firmware_build(None);
        assert_eq!(report.status, FirmwareBuildStatus::Unknown);
        assert_eq!(report.installed, None);
        assert!(report.channels.is_empty());
        // The reference points are still filled in for the copy.
        assert_eq!(report.newest_build, 1358);
        assert_eq!(report.stable_build, 1358);
        assert_eq!(report.decent_app_build, 1333);
    }

    #[test]
    fn a_zero_build_is_unknown() {
        assert_eq!(status(0), FirmwareBuildStatus::Unknown);
        assert_eq!(classify_firmware_build(Some(0)).installed, None);
    }

    #[test]
    fn build_1358_is_the_newest_and_stable_though_nightly_serves_it() {
        let report = classify_firmware_build(Some(1358));
        assert_eq!(report.status, FirmwareBuildStatus::Newest);
        assert_eq!(report.installed, Some(1358));
        assert_eq!(report.stable_build, 1358);
        assert_eq!(report.channels, vec![FirmwareChannel::Nightly]);
    }

    #[test]
    fn build_1333_is_an_older_build_decents_own_app_still_installs() {
        let report = classify_firmware_build(Some(1333));
        assert_eq!(report.status, FirmwareBuildStatus::OlderThanStable);
        assert_eq!(report.decent_app_build, 1333);
        assert!(report.official_update);
        assert_eq!(
            report.channels,
            vec![FirmwareChannel::Stable, FirmwareChannel::Beta]
        );
    }

    #[test]
    fn every_build_below_stable_is_older() {
        // With a row, without one (decaid's test machine ran 1356), and below
        // the table.
        for build in [1238, 1332, 1333, 1337, 1341, 1342, 1346, 1352, 1356, 1357] {
            assert_eq!(
                status(build),
                FirmwareBuildStatus::OlderThanStable,
                "{build}"
            );
        }
    }

    #[test]
    fn a_newer_build_off_the_release_page_is_neither_stable_nor_recommended() {
        let rows = moved(FirmwareChannel::Nightly, 1362);
        let on = |build| {
            let r = classify_in(&rows, Some(build));
            assert_eq!((r.stable_build, r.newest_build), (1358, 1362));
            (r.status, r.official_update)
        };
        assert_eq!(on(1352), (FirmwareBuildStatus::OlderThanStable, true));
        assert_eq!(on(1358), (FirmwareBuildStatus::Stable, false));
        assert_eq!(
            on(1360),
            (FirmwareBuildStatus::BetweenStableAndNewest, false)
        );
        assert_eq!(on(1362), (FirmwareBuildStatus::Newest, false));
        assert_eq!(on(1363), (FirmwareBuildStatus::RolledBack, true));
        assert_eq!(label_in(&rows, 1362), FirmwareLabel::EarlyAccess);
        assert_eq!(label_in(&published(1362), 1362), FirmwareLabel::Stable);
        assert_eq!(label_in(&published(1362), 1358), FirmwareLabel::Older);
    }

    #[test]
    fn build_1363_is_rolled_back_not_newer() {
        let report = classify_firmware_build(Some(1363));
        assert_eq!(report.status, FirmwareBuildStatus::RolledBack);
        assert_eq!(report.installed, Some(1363));
        assert!(report.channels.is_empty());
    }

    #[test]
    fn every_rolled_back_row_classifies_as_rolled_back() {
        for row in KNOWN_FIRMWARE_BUILDS
            .iter()
            .filter(|r| r.state == KnownBuildState::RolledBack)
        {
            assert_eq!(
                status(row.build),
                FirmwareBuildStatus::RolledBack,
                "{}",
                row.build
            );
        }
    }

    #[test]
    fn build_1359_is_decenzas_vendor_build() {
        let report = classify_firmware_build(Some(1359));
        assert_eq!(report.status, FirmwareBuildStatus::VendorBuild);
        assert_eq!(report.installed, Some(1359));
        assert_eq!(report.channels, vec![FirmwareChannel::NightlyDecenza]);
        // The newest pre-release, never Decent's newest.
        assert_eq!(report.newest_build, 1358);
        assert_eq!(report.newest_pre_release, Some(1359));
        assert!(!report.official_update);
        assert_eq!(
            known_firmware_build(1359).map(|r| r.state),
            Some(KnownBuildState::Vendor)
        );
    }

    #[test]
    fn a_pre_release_counts_only_while_it_is_newer_than_decents_newest() {
        assert_eq!(newest_pre_release_in(KNOWN_FIRMWARE_BUILDS), Some(1359));
        for build in [1359, 1360] {
            let rows = moved(FirmwareChannel::Nightly, build);
            assert_eq!(newest_official_in(&rows), build);
            assert_eq!(newest_pre_release_in(&rows), None, "{build}");
        }
    }

    #[test]
    fn a_de1_on_1359_is_told_of_a_newer_stable_build_of_decents() {
        let on = |rows: &[KnownFirmwareBuild]| {
            let r = classify_in(rows, Some(1359));
            (r.status, r.newest_build, r.official_update)
        };
        let vendor = FirmwareBuildStatus::VendorBuild;
        assert_eq!(on(KNOWN_FIRMWARE_BUILDS), (vendor, 1358, false));
        assert_eq!(
            on(&moved(FirmwareChannel::Nightly, 1360)),
            (vendor, 1360, false)
        );
        assert_eq!(on(&published(1360)), (vendor, 1360, true));
        let newest = FirmwareBuildStatus::Newest;
        assert_eq!(
            on(&moved(FirmwareChannel::Nightly, 1359)),
            (newest, 1359, false)
        );
    }

    #[test]
    fn official_update_goes_by_decents_stable_build_alone() {
        for (build, update) in [
            (1320, true),
            (1333, true),
            (1352, true),
            (1358, false),
            (1363, true),
            (1400, false),
        ] {
            let report = classify_firmware_build(Some(build));
            assert_eq!(report.official_update, update, "{build}");
            assert_eq!(report.newest_build, 1358, "{build}");
        }
        assert!(!classify_firmware_build(None).official_update);
    }

    #[test]
    fn builds_above_the_newest_release_are_newer_than_known() {
        // Below the rolled-back 1363 and above it alike.
        for build in [1360, 1362, 1364, 1400, u32::from(u16::MAX)] {
            let report = classify_firmware_build(Some(build));
            assert_eq!(
                report.status,
                FirmwareBuildStatus::NewerThanKnown,
                "{build}"
            );
            assert_eq!(report.installed, Some(build));
        }
    }

    #[test]
    fn json_facade_uses_camel_case_and_variant_names() {
        let json: serde_json::Value =
            serde_json::from_str(&classify_firmware_build_json(Some(1363))).unwrap();
        assert_eq!(json["status"], "RolledBack");
        assert_eq!(json["installed"], 1363);
        assert_eq!(json["newestBuild"], 1358);
        assert_eq!(json["newestPreRelease"], 1359);
        assert_eq!(json["officialUpdate"], true);
        assert_eq!(json["stableBuild"], 1358);
        assert_eq!(json["decentAppBuild"], 1333);
        assert_eq!(json["tableRevision"], 4);
        assert_eq!(json["tableVerified"], "2026-12-31");

        let json: serde_json::Value =
            serde_json::from_str(&classify_firmware_build_json(Some(1358))).unwrap();
        assert_eq!(json["channels"], serde_json::json!(["Nightly"]));

        let json: serde_json::Value =
            serde_json::from_str(&classify_firmware_build_json(None)).unwrap();
        assert_eq!(json["status"], "Unknown");
        assert!(json["installed"].is_null());
    }
}
