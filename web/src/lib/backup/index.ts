/**
 * `#lib/backup/index.js` — whole-app local backup & restore, the web side of the
 * cross-shell `crema-backup/v1` bundle (core `export_backup_jsonl_from_json` /
 * the line-tagged JSONL; mirrors Android's `MainViewModel.backupBundleJson`).
 *
 * A `.crema.zip` bundles two parts:
 * - `backup.jsonl` — line-delimited JSON (NDJSON) = custom profiles +
 *   beans/roasters + shot history + the portable settings subset, serialised by
 *   the Rust core so web and Android emit **identical bytes** — a backup moves
 *   between devices.
 * - `images/<beanId>` — every bean's photo blob (from IndexedDB). Photos ARE
 *   bundled; restore unzips them and replays each back into IndexedDB keyed by
 *   the bean id.
 *
 * Excluded from the bundle: Visualizer OAuth tokens and the MQTT broker
 * password (separate storage), and any per-device state. The web has no
 * persisted BLE address (Web Bluetooth re-pairs each session), so the whole
 * settings bundle is portable; it's tagged `_shell: 'web'` so a restore only
 * re-applies settings on a matching shell (the cross-shell DATA still
 * restores either way).
 */

import { exportBackupBundle, guardRestoredVisualizerPrefs, webhookRestoreHoldJson } from '#lib/wasm/de1_wasm.js';
import { getBeanStore } from '#lib/bean/index.js';
import { beansWeighing } from '#lib/bean/store.svelte.js';
import { BAG_NOT_SET } from '#lib/history/history-bags.js';
import { refusedNoSamples } from '#lib/history/model.js';
import { ShotsMoved, getHistorySource, type ExportShots } from '#lib/history-source/source.js';
import {
	getSettingsStore,
	settingsToCommon,
	applyCommonToSettings,
	sanitizeFlat,
	settingsPlatformExtras,
	upgradeSettingsLine,
	withLegacyPlatformKeys,
	DEFAULT_SETTINGS,
	type Settings
} from '#lib/settings/index.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { getRecipeStore, type RecipeBackupMeta } from '#lib/brew/recipes.svelte.js';
import { getCustomMethodStore } from '#lib/brew/custom-methods.svelte.js';
import { getMaintenanceStore, maintenanceIsFresh } from '#lib/maintenance/index.js';
import {
	flowCalibrationForBackup,
	flowCalibrationRowCount,
	restoreFlowCalibration
} from '#lib/state/flow-calibration-store.js';
import { deletedShots } from '#lib/history/deleted-shots.js';
import {
	visualizerSyncPrefs,
	visualizerSyncPrefsAreDefault,
	applyVisualizerSyncPrefs
} from '#lib/visualizer/sync-config.js';
import { getBeanImageStore, refForBean } from '#lib/bean/image-storage.js';
import { getMqttSettings, mqttForBackup, type MqttBackup } from '#lib/mqtt/settings.svelte.js';
import { getSaverFeeds, type SaverHeadlinesBackup } from '#lib/saver/feeds.svelte.js';
import { webhookUrlVerdict } from '#lib/services/webhook-url.js';
import { strToU8, strFromU8 } from 'fflate';
import { writeZip } from '#lib/utils/zip.js';
import { BackupCancelled, streamBackup, sweepBackupTemp, type BackupWalkOptions } from './stream';
import { assertImportSize, unzipImportSync } from '#lib/utils/import-limits.js';
import { readStored, unreadableStores } from '#lib/utils/storage.js';
import { noteBackupMade } from './last-backup';
export { LAST_BACKUP_KEY, lastBackupAt, noteBackupMade, validBackupTime } from './last-backup';
import { downloadBlob, filenameStamp } from '#lib/utils/download.js';
import type { Bean, Roaster } from '#lib/bean/model.js';
import { getHistoryStore, type StoredShot } from '#lib/history/index.js';
import type { CremaProfile } from '#lib/profiles/model.js';
import { PlanAction, Verdict, type RestorePlan } from '#lib/core/crema-core.js';
import {
	planNow,
	prepareBackup,
	runRestore,
	settingsPristine,
	type RestoreDeps,
	type RestoreOutcome,
	type SingletonSink
} from '#lib/restore/engine.js';
import type {
	BrewRecipe,
	CommonSettings,
	CustomBrewMethod,
	GuardedVisualizerPrefs,
	HeldWebhook,
	MaintenanceState,
	VisualizerSyncPrefs
} from '#lib/core/crema-core.js';
import { archiveLayout, photoMember } from './layout';
import { recipeCapturePending } from '#lib/history-db/recipe-capture.js';
import { backupSections, type BackupSection } from '#lib/stores/registry.js';

/** localStorage key for the user's custom profiles (a `CremaProfile[]`). Mirror
 *  of `profiles/store`'s `CUSTOM_KEY` — read directly so the bundle carries the
 *  exact custom set without filtering the built-ins back out of the merged list. */
const CUSTOM_PROFILES_KEY = 'crema.profiles.custom.v1';

/** Human label for the backup header + filename. A user-settable device name is
 *  a later polish (it pairs with Android's `deviceLabel()`); v1 is a constant. */
const WEB_DEVICE_LABEL = 'Crema (web)';

/** What a backup contains, for the UI's pre-export summary / empty check. */
export interface BackupContents {
	profiles: number;
	beans: number;
	roasters: number;
	shots: number;
	/** Rows a built backup left out because they can't be read. */
	omitted?: readonly OmittedBackupRow[];
	/** Shots a built backup carries without their profile, by id. */
	degraded?: readonly string[];
	/** Machine shots a built backup carries with no curve. */
	noCurves?: number;
	/** Those shots, by id: Free up space keeps them (#310 P6w). */
	noCurveIds?: readonly string[];
	/** Stores that couldn't be read this session, so aren't in it, by name. */
	missing?: readonly string[];
	/** Built in memory, as this browser has no private file system, and large. */
	largeInMemory?: boolean;
}

/** One row a backup left out (the core's `OmittedBackupRow`). */
export interface OmittedBackupRow {
	/** The line kind: `shot`, `bean`, `roaster`, `recipe`, `brewMethod`, `profile`. */
	kind: string;
	/** Where the row sat in the list handed to the core. */
	index: number;
	id: string | null;
}

/** The core's `BackupExport`. */
interface BackupExport {
	jsonl: string;
	degraded: string[];
	omitted: OmittedBackupRow[];
}

/** A human one-liner for a completed backup. Falls back to "settings &
 *  favorites" when there's no library data (settings / pins always ride along). */
export function describeBackup(c: BackupContents): string {
	return c.profiles || c.beans || c.roasters || c.shots
		? `${c.profiles} profile(s), ${c.beans} bean(s), ${c.roasters} roaster(s), ${c.shots} shot(s)`
		: 'settings & favorites';
}

/** The sentence owed after a backup that left a row out or thinned one, with a
 *  leading space, or `''` for a clean backup. */
export function describeBackupGaps(c: BackupContents): string {
	const omitted = c.omitted ?? [];
	const degraded = c.degraded?.length ?? 0;
	const kinds = new Set(omitted.map((o) => o.kind));
	const noun = kinds.size === 1 ? ([...kinds][0] === 'brewMethod' ? 'method' : [...kinds][0]) : 'item';
	const left =
		omitted.length === 0
			? ''
			: ` ${omitted.length} ${noun}${omitted.length === 1 ? '' : 's'} couldn’t be read and ${omitted.length === 1 ? 'was' : 'were'} left out.`;
	const thin =
		degraded === 0
			? ''
			: ` ${degraded} shot${degraded === 1 ? ' was' : 's were'} backed up without ${degraded === 1 ? 'its' : 'their'} profile.`;
	const noCurves = c.noCurves ?? 0;
	const flat =
		noCurves === 0
			? ''
			: ` ${noCurves} shot${noCurves === 1 ? ' was' : 's were'} backed up without ${noCurves === 1 ? 'its' : 'their'} curve.`;
	const missing = c.missing ?? [];
	const names =
		missing.length <= 1 ? (missing[0] ?? '') : `${missing.slice(0, -1).join(', ')} and ${missing.at(-1)}`;
	const gone =
		missing.length === 0
			? ''
			: ` It doesn’t include your ${names}: ${missing.length === 1 ? 'it' : 'they'} couldn’t be read.`;
	const large = c.largeInMemory
		? ' This browser built it in memory, so a backup this size may not go through on a small device.'
		: '';
	return left + thin + flat + gone + large;
}

/**
 * What to say when a Drive backup didn't finish. A cancel that reached the
 * upload may have come after Drive had the whole file, so it doesn't promise
 * nothing was uploaded.
 */
export function driveBackupFailure(err: unknown, uploading: boolean): string {
	const cancelled =
		err instanceof BackupCancelled || (err instanceof DOMException && err.name === 'AbortError');
	if (cancelled) {
		return uploading
			? 'Backup cancelled during the upload: Drive may have it anyway. Check the list before backing up again.'
			: 'Backup cancelled: nothing was uploaded.';
	}
	return err instanceof Error ? `Drive backup failed: ${err.message}` : 'Drive backup failed.';
}

/**
 * Why a built backup shouldn't go to Drive, or `null`. A local file is the
 * user's to keep or not, but a restore from Drive starts at whatever is newest,
 * so a copy that lost its curves to a failed read must not land there.
 */
export function driveBackupRefusal(c: BackupContents): string | null {
	if (!getHistorySource().seriesFailed || !c.noCurves) return null;
	return `Shot curves couldn’t be read, so ${c.noCurves} shot${c.noCurves === 1 ? '' : 's'} would go without ${c.noCurves === 1 ? 'its curve' : 'their curves'}. Nothing was uploaded. Reload the app and try again.`;
}

/**
 * The custom profiles as stored, with their ids as written. The profile store
 * has read this key by now and dealt with what it found, so a value that can't
 * be read is only left out here.
 */
function storedCustomProfiles(): unknown[] {
	const read = readStored(CUSTOM_PROFILES_KEY);
	return read.kind === 'loaded' && Array.isArray(read.value) ? read.value : [];
}

/** Count what an export would include — lets the UI disable "Back up" / show a
 *  summary without building the bundle. */
export function backupContents(): BackupContents {
	const beanStore = getBeanStore();
	const customProfiles = storedCustomProfiles();
	return {
		profiles: customProfiles.length,
		beans: beanStore.beans.length,
		roasters: beanStore.roasters.length,
		// Every live row, past the view too (#310). None counted until they load.
		shots: getHistorySource().liveCount()
	};
}

/**
 * Build the `crema-backup/v1` bundle for the whole app and trigger a download.
 * Custom profiles only — the built-ins ship with the app, so bundling them
 * would only create duplicates on restore. Returns the per-type counts (or
 * `null` when there's nothing to back up).
 */
export interface BuiltBackup {
	jsonl: string;
	contents: BackupContents;
}

/**
 * Whether settings are still as a fresh install leaves them — used by the empty
 * check so a customised theme / units / brew default counts as backup-worthy
 * even before the user has created any profiles / beans / shots. The shared
 * part goes by the core's `common_is_pristine`, as a first boot fills the
 * hot-water fields and they never equal the raw defaults; the web extras by
 * their defaults.
 */
function settingsAreDefault(s: Settings): boolean {
	if (!settingsPristine()) return false;
	const d = settingsPlatformExtras(DEFAULT_SETTINGS) as Record<string, unknown>;
	const cur = settingsPlatformExtras(s) as Record<string, unknown>;
	return Object.keys(d).every((k) => JSON.stringify(cur[k]) === JSON.stringify(d[k]));
}

/**
 * Each of `rows` as its own JSON string, for the core to read one at a time, as
 * Android hands them over, or `null` where encoding threw, which the core
 * reports as left out. Strings cost the core far less memory than a parsed
 * tree of every row at once.
 */
function rowStrings(rows: readonly unknown[]): (string | null)[] {
	return rows.map((row) => {
		try {
			return JSON.stringify(row) ?? null;
		} catch {
			return null;
		}
	});
}

/**
 * Build the `crema-backup/v1` JSONL for everything local, WITHOUT downloading —
 * custom profiles only (built-ins ship with the app). Shared by the local
 * export and the Drive upload. Returns null when there's nothing to back up.
 * Waits for the stored series, so no shot goes out without its curve, and
 * throws when they don't arrive.
 */
export async function buildBackupJsonl(cremaVersion = __APP_VERSION__): Promise<BuiltBackup | null> {
	const parts = await backupParts();
	if (!parts) return null;
	const { envelope, marks, customProfiles, beans, roasters } = parts;
	// Whole, in memory, as this string always was: one pass of the source's.
	let shots: StoredShot[];
	try {
		shots = [];
		for await (const s of parts.shots.pass()) shots.push(s);
		if (shots.length !== parts.shots.total) throw new ShotsMoved();
	} finally {
		await parts.shots.close();
	}
	const built = JSON.parse(
		exportBackupBundle(
			JSON.stringify({ ...envelope, matchMarks: { ids: marks }, shots: rowStrings(shots) }),
			Date.now(),
			cremaVersion,
			WEB_DEVICE_LABEL
		)
	) as BackupExport;
	// What was written, which the core's header counts too.
	const written = (kind: string, rows: number) =>
		rows - built.omitted.filter((o) => o.kind === kind).length;
	const left = new Set(built.omitted.filter((o) => o.kind === 'shot').map((o) => o.id));
	// A row here can be unreadable: that's what `omitted` is for.
	const noCurveIds = shots
		.filter((s) => !left.has(s.id) && refusedNoSamples(s, s.record?.samples?.length ?? 0))
		.map((s) => s.id);
	const noCurves = noCurveIds.length;
	return {
		jsonl: built.jsonl,
		contents: {
			profiles: written('profile', customProfiles.length),
			beans: written('bean', beans.length),
			roasters: written('roaster', roasters.length),
			shots: written('shot', shots.length),
			omitted: built.omitted,
			degraded: built.degraded,
			noCurves,
			noCurveIds,
			missing: unreadableStores()
		}
	};
}

/** Everything a backup carries, as a snapshot: the envelope without its shots, and the shots. */
interface BackupParts {
	/** The export envelope, rows as JSON strings, without `shots`. */
	envelope: Record<string, unknown>;
	/** The source's shots for this backup: the caller closes them. */
	shots: ExportShots;
	/** The shots to match at the same cut, by id: only one with a shot line is written. */
	marks: readonly string[];
	customProfiles: readonly unknown[];
	beans: readonly Bean[];
	roasters: readonly Roaster[];
}

/** Why a backup stops: `waiting` shots (0: not known how many) are in neither the rows nor the weights. */
function stillSaving(waiting: number): string {
	if (waiting === 0) return BAG_NOT_SET.waiting;
	return `${waiting === 1 ? '1 shot is' : `${waiting} shots are`} still being saved and would be missing from the backup. Try again in a moment.`;
}

/**
 * Snapshot what a backup carries, or null when there's nothing to back up.
 * Waits for the stored series, so no shot goes out without its curve, and
 * throws when they don't arrive.
 */
async function backupParts(): Promise<BackupParts | null> {
	const history = getHistorySource();
	// Not loaded is not empty: false until the rows and their curves are in,
	// and a backup now would hold no shots.
	if (!(await history.seriesReady())) {
		throw new Error('Shot data is still loading — try again in a moment.');
	}
	const beanStore = getBeanStore();
	const settings = getSettingsStore();
	for (let attempt = 1; ; attempt++) {
		// One capture boundary (#1033 D): the bags and the shots come from the
		// same side of every local recipe capture. None may be pending, and
		// none may land between the bags' snapshot and the walk's.
		const before = await captureMark(history);
		// Where history.db holds the bags (X70) their weights come from the walk's
		// own cut, so shots and bags match whatever lands. One that hasn't landed
		// would be missing from both.
		const inHistory = beanStore.historyHoldsBags;
		if (inHistory && !(await getHistoryStore().landTakes())) throw new Error(stillSaving(getHistoryStore().waitingTakes));
		// The same for an ordinary shot (#1015): its row and its bag's debit
		// land together, in this tab's memory. The bags are taken first, then
		// the rows recorded so far reach the store the walk reads, so every
		// debit in the bags has its shot in the walk. A shot finished from here
		// until the walk has begun changes the bags, and the backup starts
		// again: it would otherwise carry that shot beside its bag's balance
		// from before it, and a restore would put the dose back in the bag.
		// Tombstones too (#488 review S5): a restore keeps a bag deleted here deleted.
		let beans = beanStore.allBeans;
		await getHistoryStore().queuedWritesLanded();
		const customProfiles = storedCustomProfiles();
		// Tombstones too (#488 review SF1): a roaster deleted here stays deleted.
		const roasters = beanStore.allRoasters;
		// Every live shot, the ones past the view too, each whole (#310 P3w), as
		// the source reads them: a snapshot, or the walk (R1w).
		const shots = await history.exportShots();
		try {
			if ((await captureMark(history)) !== before) throw new Error(CAPTURE_PENDING);
			// A shot moves its bag's balance. Any other edit (a photo, a note)
			// doesn't touch what the shots have to match, so it starts nothing over.
			if (inHistory) {
				const bags = await shots.bags?.();
				if (!bags) throw new Error('The bags can’t be read from the history. Try again in a moment.');
				beans = beansWeighing(beans, new Map(bags.map((b) => [b.beanId, b.weight])));
			} else if (bagBalances(beanStore.allBeans) !== bagBalances(beans)) {
				if (attempt >= BAG_CHANGE_TRIES) throw new Error(SHOT_LANDED);
				await shots.close();
				continue;
			}
			return await backupPartsAround(shots, customProfiles, beans, roasters, settings, await shots.runs?.());
		} catch (e) {
			// Nothing of a walk outlives the backup that began it.
			await shots.close();
			throw e;
		}
	}
}

const CAPTURE_PENDING = 'A recipe shot is still being saved — try again in a moment.';
const SHOT_LANDED = 'The bags changed while the backup began — try again in a moment.';
/** How many times a backup starts over when the bags change under it. */
const BAG_CHANGE_TRIES = 3;

/** What a shot changes in the bags: which there are, and what's left in each. */
function bagBalances(beans: readonly Bean[]): string {
	return JSON.stringify(beans.map((b) => [b.id, b.remaining]));
}

/** Where local recipe capture stands: its last acknowledged checkpoint.
 * Throws while a capture is pending. */
async function captureMark(history: ReturnType<typeof getHistorySource>): Promise<string> {
	if (await recipeCapturePending()) throw new Error(CAPTURE_PENDING);
	return JSON.stringify((await history.recipeCheckpoint?.())?.stamp ?? null);
}

/** What the "nothing to back up" check reads; the lists it may not need, as calls. */
export interface HeldForBackup {
	customProfiles: readonly unknown[];
	beans: readonly unknown[];
	roasters: readonly unknown[];
	grinders: () => readonly unknown[];
	containers: () => readonly unknown[];
	/** The shots' count. */
	shots: number;
	runs: readonly string[] | undefined;
	recipes: readonly unknown[];
	customMethods: readonly unknown[];
	profileMeta: { pinned: readonly string[]; hiddenBuiltins: readonly string[] };
	recipeMeta: { defaults: Readonly<Record<string, string>>; hiddenBuiltins: readonly string[]; builtinPins: Readonly<Record<string, number>> };
	settings: () => Settings;
	/** The MQTT settings a backup carries (#1296), or `null` when never set up. */
	mqtt: () => MqttBackup | null;
	/** The saver's headlines a backup carries (#1368), or `null` when never set up. */
	headlines: () => SaverHeadlinesBackup | null;
	maintenance: () => MaintenanceState;
	visualizerPrefs: () => VisualizerSyncPrefs;
	/** The flow-calibration ledger's rows, across machines. */
	flowCalibrationRows: () => number;
	deletedShots: () => readonly unknown[];
}

/**
 * Whether `section` holds something worth a backup on its own: something a
 * fresh install doesn't have, so a fresh install has nothing to back up.
 */
export function backupHolds(section: BackupSection, held: HeldForBackup): boolean {
	switch (section) {
		case 'profiles':
			return held.customProfiles.length > 0;
		case 'beans':
			return held.beans.length > 0;
		case 'roasters':
			return held.roasters.length > 0;
		case 'grinders':
			return held.grinders().length > 0;
		case 'containers':
			return held.containers().length > 0;
		case 'shots':
			return held.shots > 0;
		case 'runs':
			return !!held.runs?.length;
		case 'recipes':
			return held.recipes.length > 0;
		case 'customMethods':
			return held.customMethods.length > 0;
		case 'profileMeta':
			return held.profileMeta.pinned.length > 0 || held.profileMeta.hiddenBuiltins.length > 0;
		case 'recipeMeta':
			return (
				Object.keys(held.recipeMeta.defaults).length > 0 ||
				held.recipeMeta.hiddenBuiltins.length > 0 ||
				Object.keys(held.recipeMeta.builtinPins).length > 0
			);
		case 'settings':
			return held.mqtt() !== null || held.headlines() !== null || !settingsAreDefault(held.settings());
		case 'maintenance':
			return !maintenanceIsFresh(held.maintenance());
		case 'visualizerPrefs':
			return !visualizerSyncPrefsAreDefault(held.visualizerPrefs());
		case 'flowCalibration':
			return held.flowCalibrationRows() > 0;
		case 'deletedShots':
			return held.deletedShots().length > 0;
		// A photo is a bag's, so the bag already counts.
		case 'photos':
			return false;
		default:
			return unknownSection(section);
	}
}

function unknownSection(section: never): never {
	throw new Error(`No backup rule for section ${String(section)}`);
}

/** No section of the registry's holds anything: the "nothing to back up" check. */
export function nothingToBackUp(held: HeldForBackup): boolean {
	const sections = backupSections();
	// The settings last, as before: theirs is the one check that calls the core.
	const last = sections.filter((s) => s === 'settings');
	return ![...sections.filter((s) => s !== 'settings'), ...last].some((section) => backupHolds(section, held));
}

/** The rest of {@link backupParts}, around the shots it took. */
async function backupPartsAround(
	shots: ExportShots,
	customProfiles: readonly unknown[],
	beans: readonly Bean[],
	roasters: readonly Roaster[],
	settings: ReturnType<typeof getSettingsStore>,
	runs: string[] | undefined
): Promise<BackupParts | null> {
	const meta = getProfileStore().backupMeta();
	// User brew recipes (copies + own) — built-ins ship with the app and are
	// never written (the core drops any that slip through).
	const recipeStore = getRecipeStore();
	const recipes = recipeStore.backupRecipes();
	const recipeMeta = recipeStore.backupMeta();
	// The user's own brew methods, tombstones included (`kind:"brewMethod"`).
	const customMethods = getCustomMethodStore().backupMethods();

	// "Nothing to back up" only when no section the bundle carries holds
	// anything — not just the four data types. Customised settings (theme,
	// units, …) and pinned / hidden built-in profiles are backup-worthy on their
	// own, even with no custom profiles / beans / shots yet.
	const held: HeldForBackup = {
		customProfiles,
		beans,
		roasters,
		grinders: () => getBeanStore().allGrinders,
		containers: () => getBeanStore().allContainers,
		shots: shots.total,
		runs,
		recipes,
		customMethods,
		profileMeta: meta,
		recipeMeta,
		settings: () => settings.current,
		mqtt: mqttForBackup,
		headlines: () => getSaverFeeds().forBackup(),
		maintenance: () => getMaintenanceStore().current,
		visualizerPrefs: visualizerSyncPrefs,
		flowCalibrationRows: flowCalibrationRowCount,
		deletedShots
	};
	if (nothingToBackUp(held)) {
		await shots.close();
		return null;
	}

	const mqtt = mqttForBackup();
	const headlines = getSaverFeeds().forBackup();
	const envelope = {
		...(runs?.length ? { runs } : {}),
		profiles: rowStrings(customProfiles),
		beans: rowStrings(beans),
		roasters: rowStrings(roasters),
		// Grinder records (#488), archived and tombstones included: written
		// as `grinder` lines with a `grinderCount`, so a restore on either
		// shell brings them back and a Replace knows the backup carries them.
		grinders: rowStrings(getBeanStore().allGrinders),
		// Containers (#670), tombstones included: `container` lines and a
		// `containerCount`, by the same rule.
		containers: rowStrings(getBeanStore().allContainers),
		recipes: rowStrings(recipes),
		customMethods: rowStrings(customMethods),
		// Settings line: the shared cross-shell `common` block (CommonSettings —
		// both shells emit it identically, so common prefs restore web<->Android)
		// + this shell's `_shell` tag + the web-only platform extras (density,
		// … — re-applied only on web).
		settings: {
			common: settingsToCommon(settings.current),
			_shell: 'web',
			...settingsPlatformExtras(settings.current),
			// The MQTT settings (#1296), never the password; re-applied only on web.
			...(mqtt && { mqtt }),
			// The saver's headlines and feeds (#1368), one shape on both shells.
			...(headlines && { headlines })
		},
		// Profile organisation — pinned + hidden built-in ids (cross-shell) plus
		// the web-native overrides superset. Custom-profile pins ride in the
		// profile JSON above.
		profileMeta: getProfileStore().backupMeta(),
		// Recipe organisation — per-method default pointers + hidden built-in
		// recipe ids (cross-shell; built-in ids are the core's).
		recipeMeta,
		// Maintenance counters — a shared core type (`MaintenanceState`), fully
		// portable between shells.
		maintenance: getMaintenanceStore().current,
		// Visualizer SYNC preferences (never the OAuth token) — the shared core
		// `VisualizerSyncPrefs` shape both shells serialise identically, so this
		// line restores on web or Android with no per-shell tag.
		visualizerPrefs: visualizerSyncPrefs(),
		// The flow-calibration ledger (#673): the core's opaque blob, per DE1
		// serial. Never synced anywhere else.
		flowCalibration: flowCalibrationForBackup(),
		// The deleted-shots ledger (#944, X28): a restored or new device won't
		// re-import a shot deleted here.
		deletedShots: { entries: deletedShots() }
	};
	// A snapshot: a shot saved during a long walk is in the next backup.
	return { envelope, shots, marks: (await shots.marks?.()) ?? [], customProfiles, beans: [...beans], roasters: [...roasters] };
}

/** A backup built as a file, and what's in it. */
export interface BuiltBackupFile {
	file: Blob;
	contents: BackupContents;
	/** Remove its temporary file, once whatever reads it is done. */
	release(): Promise<void>;
}

/**
 * Build the `.crema.zip` one line at a time into a temporary file (#310 P2w):
 * the same bytes as {@link buildBackupJsonl}'s, with the bean photos. Null
 * when there's nothing to back up. Progress and cancel as {@link streamBackup}.
 */
export async function buildBackupFile(
	cremaVersion = __APP_VERSION__,
	opts: BackupWalkOptions = {}
): Promise<BuiltBackupFile | null> {
	const parts = await backupParts();
	if (!parts) return null;
	const { envelope, shots, marks, customProfiles, beans, roasters } = parts;
	const imageStore = getBeanImageStore();
	const withPhotos = beans.filter((b) => b.imageRef);
	// The shots written without a curve, as they go by: no list of every shot is kept.
	const flat: string[] = [];
	let built: Awaited<ReturnType<typeof streamBackup>>;
	try {
		await sweepBackupTemp();
		built = await streamBackup(
			{
				envelope: JSON.stringify(envelope),
				shots,
				marks,
				createdAt: Date.now(),
				appVersion: cremaVersion,
				deviceLabel: WEB_DEVICE_LABEL,
				photos: async function* () {
					for (const bean of withPhotos) {
						try {
							const blob = await imageStore.get(bean.imageRef!);
							if (blob) yield [bean.id, new Uint8Array(await blob.arrayBuffer())];
						} catch {
							// IDB miss / read error — skip this bean's photo, don't fail the backup.
						}
					}
				}
			},
			{
				...opts,
				onShot(row) {
					const s = row as StoredShot;
					if (refusedNoSamples(s, s.record?.samples?.length ?? 0)) flat.push(s.id);
					opts.onShot?.(row);
				}
			}
		);
	} finally {
		await shots.close();
	}
	const omitted: OmittedBackupRow[] = [
		...built.omitted,
		...built.shotsOmitted.map((o) => ({ kind: 'shot', index: o.index, id: o.id }))
	];
	const written = (kind: string, rows: number) => rows - omitted.filter((o) => o.kind === kind).length;
	const noCurveIds = flat;
	const noCurves = noCurveIds.length;
	return {
		file: built.file,
		release: built.release,
		contents: {
			profiles: written('profile', customProfiles.length),
			beans: written('bean', beans.length),
			roasters: written('roaster', roasters.length),
			shots: built.shotsWritten,
			omitted,
			degraded: built.degraded,
			noCurves,
			noCurveIds,
			missing: unreadableStores(),
			largeInMemory: built.largeInMemory
		}
	};
}

/** Filename for a backup (local download + Drive upload share it). A `.crema.zip`
 *  is a real zip: `backup.jsonl` (line-delimited JSON) + `images/<beanId>` photo
 *  blobs. The `crema` prefix keeps it recognisable + is what Drive lists on. */
export function backupFileName(): string {
	return `crema-backup-web-${filenameStamp()}.crema.zip`;
}

/**
 * Build the full `.crema.zip` bundle: the `crema-backup/v1` JSONL plus every
 * bean photo (`images/<beanId>`, pulled from IndexedDB). A backup with no photos
 * is still a single-member zip, so the restore path is uniform. Returns null when
 * there's nothing to back up.
 */
export async function buildBackupZip(
	cremaVersion = __APP_VERSION__
): Promise<{ zip: Uint8Array; contents: BackupContents } | null> {
	const built = await buildBackupJsonl(cremaVersion);
	if (!built) return null;
	const entries: Record<string, Uint8Array> = { [archiveLayout().backupJsonlMember]: strToU8(built.jsonl) };
	// The photos are stored, not deflated again (#704).
	const stored = new Set<string>();
	const imageStore = getBeanImageStore();
	for (const bean of getBeanStore().beans) {
		if (!bean.imageRef) continue;
		try {
			const blob = await imageStore.get(bean.imageRef);
			if (blob) {
				entries[photoMember(bean.id)] = new Uint8Array(await blob.arrayBuffer());
				stored.add(photoMember(bean.id));
			}
		} catch {
			// IDB miss / read error — skip this bean's photo, don't fail the backup.
		}
	}
	return { zip: await writeZip(entries, stored), contents: built.contents };
}

/**
 * Build a `.crema.zip` bundle of everything local (incl. bean photos) as a
 * file, and download it. The temporary file stays while the browser saves it,
 * and goes at the next backup or boot ({@link sweepBackupTemp}).
 */
export async function exportBackup(
	cremaVersion = __APP_VERSION__,
	opts: BackupWalkOptions = {}
): Promise<BackupContents | null> {
	const built = await buildBackupFile(cremaVersion, opts);
	if (!built) return null;
	downloadBlob(backupFileName(), built.file);
	return built.contents;
}

/**
 * Run a backup and word what happened. A build that throws ends in a message
 * like any other, so the UI can't stay on "Building backup…".
 */
export async function backupNote(run: () => Promise<BackupContents | null> = exportBackup): Promise<string> {
	return (await backupOutcome(run)).line;
}

/**
 * {@link backupNote}, and whether a backup was saved: a step that may only
 * run after a backup (Replace's "Back up, then replace") runs only on `ok`.
 */
export async function backupOutcome(
	run: () => Promise<BackupContents | null> = exportBackup
): Promise<{ ok: boolean; line: string }> {
	try {
		const result = await run();
		if (result) noteBackupMade();
		return result
			? { ok: true, line: `Backed up — ${describeBackup(result)}.${describeBackupGaps(result)}` }
			: { ok: false, line: 'Nothing to back up yet.' };
	} catch (err) {
		if (err instanceof BackupCancelled) return { ok: false, line: 'Backup cancelled: nothing was saved.' };
		console.error('Backup failed', err);
		return { ok: false, line: `Backup failed: nothing was saved.${err instanceof Error ? ` ${err.message}` : ''}` };
	}
}

export type RestoreMode = 'merge' | 'wipe';

export interface RestoreSummary {
	/** The plan that ran, or was refused: the report words it. */
	outcome: RestoreOutcome;
	/** Changes the restore did NOT apply because they need the user's OK. */
	held: HeldRestoreChanges | null;
}

/**
 * Settings a backup carries that change where this device's data goes. A
 * backup can come from someone else, so a restore never applies these on its
 * own (review 05 P3-1): the caller shows them ({@link describeHeldRestoreChanges})
 * and applies them only on an explicit OK ({@link applyHeldRestoreChanges}).
 */
export interface HeldRestoreChanges {
	/** The backup's webhook settings, when they would change this device's (the core's rule). */
	webhook: HeldWebhook | null;
	/** Visualizer prefs that would share more, with the backup's values. */
	visualizer: { fields: string[]; incoming: VisualizerSyncPrefs } | null;
}

/**
 * The backup's webhook block to ask about, by the core's rule
 * (`webhook_restore_hold`): `null` when nothing would be sent anywhere new, or
 * when the backup's URL is one Crema won't send to.
 */
function heldWebhook(current: Settings, incoming: CommonSettings): HeldWebhook | null {
	const input = { current: settingsToCommon(current), incoming };
	return JSON.parse(webhookRestoreHoldJson(JSON.stringify(input))) as HeldWebhook | null;
}

/** `next` with `before`'s webhook settings: a restore applies them only on the user's OK. */
function keepWebhook(next: Record<string, unknown>, before: Settings): Record<string, unknown> {
	return {
		...next,
		webhookEnabled: before.webhookEnabled,
		webhookUrl: before.webhookUrl,
		webhookEvents: before.webhookEvents
	};
}

const VISUALIZER_FIELD_LABELS: Record<string, (p: VisualizerSyncPrefs) => string> = {
	privacy: (p) => `make Visualizer uploads ${p.privacy}`,
	includeNotes: () => 'include your tasting notes in Visualizer uploads',
	autoUpload: () => 'upload every new shot to Visualizer automatically',
	includeProfile: () => 'include the profile in Visualizer uploads',
	shotsDirection: (p) => `upload shots to Visualizer (shot sync: ${p.shotsDirection})`,
	beansDirection: (p) => `upload your beans to Visualizer (bean sync: ${p.beansDirection})`,
	roastersDirection: (p) => `upload your roasters to Visualizer (roaster sync: ${p.roastersDirection})`
};

/**
 * The webhook lines over this device's `current` settings: only what would
 * change. A new address shows the parsed host (the core's) on its own line,
 * then the full address; changed events are named.
 */
function describeWebhook(webhook: HeldWebhook, current: Settings): string {
	const lines: string[] = [];
	const address = `\n    ${webhook.host}\n    Full address: ${webhook.url}`;
	// The held URL is normalized: compare it with this device's, normalized (blank if refused).
	const currentUrl = webhookUrlVerdict(current.webhookUrl).normalized ?? '';
	const newUrl = webhook.url !== currentUrl;
	if (newUrl && !webhook.host) {
		lines.push('• Clear the webhook URL');
		if (webhook.enabled !== current.webhookEnabled) {
			lines.push(webhook.enabled ? '• Turn webhooks on' : '• Turn webhooks off');
		}
	} else if (newUrl && webhook.enabled) {
		lines.push(`• Send events to a webhook at:${address}`);
	} else if (newUrl) {
		lines.push(`• Set the webhook address to ${webhook.host} (left switched off)\n    Full address: ${webhook.url}`);
	} else if (webhook.enabled && !current.webhookEnabled) {
		lines.push(`• Turn webhooks on, sending to:${address}`);
	} else if (!webhook.enabled && current.webhookEnabled) {
		lines.push('• Turn webhooks off');
	}
	const events = webhook.events as unknown as Record<string, boolean>;
	const mine = current.webhookEvents as unknown as Record<string, boolean>;
	if (EVENT_TITLES.some(([key]) => events[key] !== mine[key])) {
		const on = EVENT_TITLES.filter(([key]) => events[key]).map(([, title]) => title);
		lines.push(on.length === 0 ? '• Send no events' : `• Send these events: ${on.join(', ')}`);
	}
	return lines.join('\n');
}

/** The webhook events by key, with the titles Settings shows, in its order. */
const EVENT_TITLES: ReadonlyArray<readonly [string, string]> = [
	['shotCompleted', 'Shot completed'],
	['machineError', 'Machine error'],
	['profileUploaded', 'Profile uploaded'],
	['scaleConnected', 'Scale connected'],
	['de1Connected', 'DE1 connected']
];

/** Plain-language list of what applying `held` would change, for a confirm dialog. */
export function describeHeldRestoreChanges(held: HeldRestoreChanges): string {
	const lines: string[] = [];
	if (held.webhook) lines.push(describeWebhook(held.webhook, getSettingsStore().current));
	if (held.visualizer) {
		for (const f of held.visualizer.fields) {
			const label = VISUALIZER_FIELD_LABELS[f];
			if (label) lines.push(`• ${label(held.visualizer.incoming)}`);
		}
	}
	return lines.join('\n');
}

/** Apply the changes a restore held back — only after the user confirmed them. */
export function applyHeldRestoreChanges(held: HeldRestoreChanges): void {
	if (held.webhook) {
		const settingsStore = getSettingsStore();
		settingsStore.replaceAll({
			...settingsStore.current,
			webhookEnabled: held.webhook.enabled,
			webhookUrl: held.webhook.url,
			webhookEvents: held.webhook.events
		});
	}
	if (held.visualizer) {
		const current = visualizerSyncPrefs() as unknown as Record<string, unknown>;
		const incoming = held.visualizer.incoming as unknown as Record<string, unknown>;
		const next = { ...current };
		for (const f of held.visualizer.fields) if (f in incoming) next[f] = incoming[f];
		applyVisualizerSyncPrefs(next as unknown as VisualizerSyncPrefs);
	}
}

/** The backup's MQTT settings (#1296), left off; a merge keeps the ones set up here. */
function restoreMqtt(mqtt: unknown, replace: boolean): boolean {
	if (mqtt === null || typeof mqtt !== 'object') return true;
	if (!replace && mqttForBackup() !== null) return true;
	return getMqttSettings().restore(mqtt);
}

/**
 * The settings-like lines a restore applies at step 8, by the plan. A backup's
 * webhook and wider Visualizer sharing are never applied here: they come back
 * as {@link HeldRestoreChanges} for the user's OK, as a backup can come from
 * someone else. `common` is cross-shell; the web extras apply only when the
 * plan says the backup is the web's.
 */
export function webSingletons(): { sink: SingletonSink; held: () => HeldRestoreChanges | null } {
	let webhook: HeldRestoreChanges['webhook'] = null;
	let visualizer: HeldRestoreChanges['visualizer'] = null;
	const sink: SingletonSink = {
		settings(line, plan, replace) {
			// A backup from an older version, in today's shape: as an upgrade reads it.
			const settings = upgradeSettingsLine(line);
			const store = getSettingsStore();
			// What this device sends now: kept unless the user OKs the backup's.
			const before = store.current;
			// Replace starts from a reset; `LOC` entries always stay (the core's reset rule).
			if (replace) store.reset();
			const extras = plan.extras === PlanAction.Apply;
			if (settings.common) {
				const common = settings.common as unknown as CommonSettings;
				webhook = heldWebhook(before, common);
				const next = applyCommonToSettings(common, store.current) as unknown as Record<string, unknown>;
				if (extras) {
					for (const key of Object.keys(settingsPlatformExtras(store.current))) {
						if (key in settings) next[key] = settings[key];
					}
				}
				const saved = store.replaceAll(keepWebhook(next, before) as unknown as typeof store.current);
				// From either shell's backup (#1368).
				const headlines = getSaverFeeds().restore(settings.headlines, replace);
				return (!extras || restoreMqtt(settings.mqtt, replace)) && headlines && saved;
			}
			if (!extras) return true;
			// A line from before `common`: the recognised keys, over this device's.
			const next = { ...store.current } as Record<string, unknown>;
			for (const key of Object.keys(store.current)) {
				if (key in settings) next[key] = settings[key];
			}
			// Only the webhook keys the line carries are offered.
			webhook = heldWebhook(before, withLegacyPlatformKeys({} as CommonSettings, settings));
			return store.replaceAll(sanitizeFlat(keepWebhook(next, before) as unknown as Settings));
		},
		maintenance(state) {
			return getMaintenanceStore().replaceAll(state as unknown as MaintenanceState);
		},
		flowCalibration(state, merge) {
			return restoreFlowCalibration(state, merge);
		},
		visualizerPrefs(prefs) {
			const guarded = JSON.parse(
				guardRestoredVisualizerPrefs(JSON.stringify(visualizerSyncPrefs()), JSON.stringify(prefs))
			) as GuardedVisualizerPrefs;
			applyVisualizerSyncPrefs(guarded.apply);
			if (guarded.held.length > 0) {
				// The backup's values with any missing field filled from the core
				// defaults (guarding a blob against itself holds nothing).
				const incoming = JSON.parse(
					guardRestoredVisualizerPrefs(JSON.stringify(prefs), JSON.stringify(prefs))
				) as GuardedVisualizerPrefs;
				visualizer = { fields: guarded.held, incoming: incoming.apply };
			}
			return true;
		}
	};
	return {
		sink,
		held: () => (webhook || visualizer ? { webhook, visualizer } : null)
	};
}

/**
 * Restore a backup from raw bytes or text, with no report first: the plan
 * runs if the core says it may (`ok`), or `confirm` is passed for a plan the
 * user has seen. The file picker and Drive go through the report in the
 * Settings section; this is the path for both once the user has said yes.
 */
export async function restoreBackupData(
	data: ArrayBuffer | Uint8Array | string,
	mode: RestoreMode,
	opts: { name?: string; confirmed?: RestorePlan | null; reviveDeleted?: boolean; deps?: Partial<RestoreDeps> } = {}
): Promise<RestoreSummary> {
	const prepared = prepareBackup(data, opts.name ?? 'a backup');
	const singletons = webSingletons();
	const outcome = await runRestore(
		prepared,
		mode,
		{ reviveDeleted: opts.reviveDeleted, expected: opts.confirmed ?? null },
		{ singletons: singletons.sink, ...opts.deps }
	);
	return { outcome, held: singletons.held() };
}

/** {@link restoreBackupData} for JSONL text, applying whatever the plan allows: for tests and imports. */
export async function restoreBackup(text: string, mode: RestoreMode): Promise<RestoreSummary> {
	const prepared = prepareBackup(text, 'a backup');
	const plan = await planNow(prepared, mode);
	if (plan.verdict === Verdict.Refused) {
		return { outcome: { kind: 'refused', plan }, held: null };
	}
	return restoreBackupData(text, mode, { confirmed: plan });
}
