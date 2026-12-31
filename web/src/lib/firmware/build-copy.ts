/**
 * `#lib/firmware/build-copy` — the Settings → Machine firmware card's copy.
 *
 * The classification (what an installed DE1 build *means*) lives in the core:
 * `de1_domain::classify_firmware_build`, which compares the build with a
 * versioned table of Decent's builds, release page and channels instead of a raw "is it
 * below the latest number" check (the rolled-back 1363 is numerically above
 * 1358). This module only maps the core's status key to English copy, the way
 * the Android shell's `FirmwareBuildCopy.kt` does.
 *
 * `offerUpdate` says whether crema recommends Decent's stable build over the
 * installed one; the card then leads with "Update firmware…" (the alpha flow in
 * `#lib/firmware/firmware-update.svelte.js`). The flow is available on request
 * either way.
 */

import { classifyFirmwareBuild } from '#lib/wasm/de1_wasm.js';
import { FirmwareBuildStatus, type FirmwareBuildReport } from '#lib/core/crema-core.js';

/** Classify an installed build (MMR `0x800010`; `null` = not read yet). */
export function firmwareBuildReport(build: number | null | undefined): FirmwareBuildReport {
	return JSON.parse(classifyFirmwareBuild(build ?? undefined)) as FirmwareBuildReport;
}

/** What the firmware card shows. */
export interface FirmwareCardCopy {
	/** Headline, e.g. "Build 1358 · stable". */
	title: string;
	/** One short sentence explaining the headline. */
	note: string;
	/** Decent's stable build is newer than the installed one, or replaces it. */
	offerUpdate: boolean;
}

/** The card copy for a classified build. `connected` = a DE1 is connected. */
export function firmwareCardCopy(r: FirmwareBuildReport, connected: boolean): FirmwareCardCopy {
	const b = r.installed;
	if (!connected) {
		return {
			title: 'No build info',
			note: 'Connect your DE1 to see which firmware build it runs.',
			offerUpdate: false
		};
	}
	if (r.status === FirmwareBuildStatus.Unknown || b == null) {
		return {
			title: 'Build not read yet',
			note: 'Waiting for the DE1 to report its firmware build.',
			offerUpdate: false
		};
	}
	const stable = `build ${r.stableBuild} (stable)`;
	// A newer build of Decent's own that isn't stable yet.
	const early = r.newestBuild > r.stableBuild ? `build ${r.newestBuild} (early access)` : null;
	// Decent's newest and the newest pre-release are two answers: say which.
	const preRelease =
		r.newestPreRelease != null && r.newestPreRelease !== b
			? `A newer pre-release, build ${r.newestPreRelease} (Decenza), is available.`
			: null;
	const card = (title: string, ...note: (string | null)[]): FirmwareCardCopy => ({
		title: `Build ${b} · ${title}`,
		note: note.filter((n) => n !== null).join(' '),
		offerUpdate: r.officialUpdate
	});
	switch (r.status) {
		case FirmwareBuildStatus.Newest:
			return card(
				early ? "Decent's newest" : 'stable',
				early ? `Decent's stable build is ${r.stableBuild}.` : "Decent's newest stable build.",
				preRelease ?? 'There is no newer build.'
			);
		case FirmwareBuildStatus.Stable:
			return card('stable', "Decent's newest stable build.", early && `Newer: ${early}.`);
		case FirmwareBuildStatus.BetweenStableAndNewest:
			return card('newer than stable', `Newer than Decent's stable build ${r.stableBuild}.`, early && `Decent's newest: ${early}.`);
		case FirmwareBuildStatus.OlderThanStable:
			return card(
				'older than stable',
				r.decentAppBuild === b ? "An older build that Decent's own app still installs." : null,
				`Newer: ${stable}.`
			);
		case FirmwareBuildStatus.RolledBack:
			return card(
				'withdrawn',
				`Decent withdrew this build. Its stable build is ${r.stableBuild}.`,
				b > r.newestBuild ? `Its number is higher, but it isn't newer than build ${r.newestBuild}.` : null
			);
		case FirmwareBuildStatus.VendorBuild:
			return card(
				r.newestPreRelease === b ? 'newest, pre-release' : 'pre-release',
				'Nightly (Decenza): a build Decent made for the Decenza app.',
				r.officialUpdate ? `Newer: ${stable}.` : `Newest on Decent's own channels: ${early ?? stable}.`,
				preRelease
			);
		case FirmwareBuildStatus.NewerThanKnown:
			return card(
				'newer than Crema knows',
				`Newer than build ${r.newestBuild}, Decent's newest in Crema's list (checked ${r.tableVerified}).`
			);
		default:
			return { title: `Build ${b}`, note: '', offerUpdate: false };
	}
}
