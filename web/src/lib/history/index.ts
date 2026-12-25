/**
 * `#lib/history/index.js` — the shot-history library: the persisted record model and
 * the localStorage-backed store.
 *
 * Shot records are real and persisted in `localStorage`. They are written by
 * the orchestrator's `ShotCompleted` handler (see `lib/state/app.svelte.ts`)
 * — there is no mock data. See `store.svelte.ts` for the persistence detail.
 */

export {
	type StoredShot,
	type ShotRow,
	type ShotFields,
	type AnyShot,
	isShotRow,
	sampleCountOf,
	brewSampleCountOf,
	hasSamples,
	type ShotBean,
	type ShotMetadata,
	type ShotPeaks,
	shotId,
	ratioLabel,
	effectiveGrindSetting,
	grindLabel,
	grinderObservationText,
	shotFilename,
	snapshotFromBean,
	peaksOf,
	pourAveragesOf,
	yieldOf,
	estimatedYieldOf,
	flowMultiplierLine,
	statsOf,
	brewStatsOf,
	methodOf,
	isBrewLog,
	isManualLog,
	isLoggedByHand,
	hasTelemetry,
	flatSamplesOf
} from './model';

export {
	BREW_DATE_FUTURE,
	brewDateError,
	brewDateTooOld,
	fitsHistory,
	fromLocalInput,
	historyDroppedNotice,
	newestFirst,
	toLocalInput
} from './brew-date';

export {
	HistoryStore,
	getHistoryStore,
	type ImportExtras,
	type ImportBeanExtras,
	type ManualBrewInput,
	type ManualBrewPatch
} from './store.svelte';

export { exportStoredShotAsV2Json, extractCremaExtras } from './v2-export';

export {
	historySearch,
	coffeeKey,
	shotCoffee,
	recentNames,
	COFFEE_FILTER_PREFIX,
	type ShotCoffee
} from './search';

export { filterScopeKey, liveShot, selectedShot, shotStamp, shotTime, type SelectionPin } from './selection';

