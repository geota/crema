/**
 * `#lib/restore/engine` — a web restore through the core's plan
 * (restore-safety design, sections 1 and 2, PR7w).
 *
 * The core reads the backup's bytes, strictly, and decides per store and mode;
 * this file reads the file or zip, says what the device holds, and writes the
 * plan in its order. Each store computes its next value and lands in one
 * write: nothing is cleared, and `remove` names ids, so a shot that lands
 * during the restore survives it.
 *
 * Crema runs in one tab (#1334). `crema-restore` is held from before the first
 * write until after the last, so one restore runs at a time. The busy lock at
 * step 8 isn't proof that no shot runs: one that starts while step 8 waits is
 * refused the lock, and is saved as any shot.
 */
import {
	BackupImporter,
	BackupScanner,
	commonIsPristine,
	planRestore,
	scanBackupBytes
} from '#lib/wasm/de1_wasm.js';
import {
	PlanAction,
	PlanCode,
	RestoreMode as CoreMode,
	Verdict,
	type LocalState,
	type PlanNote,
	type RestorePlan,
	type StorePlan
} from '#lib/core/crema-core.js';
import { getBeanStore } from '#lib/bean/index.js';
import { coerceBean, coerceRoaster, type Bean, type Roaster } from '#lib/bean/model.js';
import { coerceGrinder, type Grinder } from '#lib/bean/grinder.js';
import { coerceContainer, type Container } from '#lib/bean/container.js';
import { bagsOf, runGrinderMigration } from '#lib/bean/store.svelte.js';
import { BAG_NOT_SET, bagsSettable, setBags } from '#lib/history/history-bags.js';
import { getBeanImageStore, photoKey, refForBean } from '#lib/bean/image-storage.js';
import type { StoredShot } from '#lib/history/index.js';
import { coerceStoredShot, getHistoryStore } from '#lib/history/store.svelte.js';
import { getHistorySource } from '#lib/history-source/source.js';
import { recipeCapturePending } from '#lib/history-db/recipe-capture.js';
import { getProfileStore } from '#lib/profiles/index.js';
import type { CremaProfile } from '#lib/profiles/model.js';
import { getRecipeStore, type RecipeRow } from '#lib/brew/recipes.svelte.js';
import { getCustomMethodStore, isCustomMethodId } from '#lib/brew/custom-methods.svelte.js';
import type { BrewRecipe, CustomBrewMethod, DeletedShot, MatchMarksLine } from '#lib/core/crema-core.js';
import { getSettingsStore, settingsToCommon } from '#lib/settings/index.js';
import { getMaintenanceStore } from '#lib/maintenance/index.js';
import {
	flowCalibrationRowCount,
	readFlowCalibrationBlob,
	type FlowCalibrationRestoreResult
} from '#lib/state/flow-calibration-store.js';
import { historyLiveSent } from '#lib/history/live.svelte.js';
import { deletedShotsLine, readDeletedShots, restoreDeletedShots } from '#lib/history/deleted-shots.js';
import { visualizerSyncPrefs } from '#lib/visualizer/sync-config.js';
import { dequeueEntry } from '#lib/services/queue-store.js';
import { cancelUnboundTombstone, releaseRemoteOut } from '#lib/visualizer/upload-marks.js';
import { storeHealth } from '#lib/utils/storage.js';
import { restoreHealthLines } from '#lib/stores/registry.js';
import { assertImportSize, unzipImportSync } from '#lib/utils/import-limits.js';
import {
	BACKUP_READ_LIMITS,
	BackupReadError,
	backupLines,
	blobBytes,
	checkEntries,
	crc32,
	entryBytes,
	isZipStart,
	earlierEndRecords,
	exactDirectoryAt,
	looksLikeZip,
	readCentralDirectory,
	type BackupLinePiece,
	type BackupReadLimits,
	type ZipEntry
} from '#lib/backup/zip-reader.js';
import {
	MACHINE_BUSY_LOCK,
	RESTORE_LOCK,
	getMachineBusy,
	markRestoringHere,
	shotIsOpen,
	type LockManagerLike
} from './tab-safety';
import { beginMarker, dropMarker, finishMarker, isRunOf, readMarker } from './marker';
import { archiveLayout, photoBeanId } from '#lib/backup/layout.js';

export { localShotsOf, nextShots, type LocalShot } from './shots';

/** How long step 8 waits for a shot or flash to end. */
export const MACHINE_WAIT_MS = 120_000;

/** The backup's JSONL member, and the one an older backup used (the library's). */
const backupMember = (): string => archiveLayout().backupJsonlMember;
const legacyMember = (): string => archiveLayout().libraryJsonlMember;

/**
 * A backup read off its file and scanned: what a plan needs, and a way back
 * to its lines and photos for the run. A file is read a piece at a time
 * ({@link prepareBackupFile}), so a restore holds a line, not the backup.
 */
export interface PreparedBackup {
	/** For the marker and the report: the file's name. */
	readonly name: string;
	/** The core's `BackupManifest`, as JSON. */
	readonly manifestJson: string;
	/**
	 * Which backup this is, by its header (`createdAt`, device, app version),
	 * so the same backup from Drive or from a file is the same; the file name
	 * stands in only when the header didn't read.
	 */
	readonly identity: string;
	/** The backup's lines, read again from the start. */
	lines(): AsyncIterable<BackupLinePiece>;
	/** A bean's photo from the zip, or null. */
	photo(beanId: string): Promise<Uint8Array | null>;
}

/** A backup held in memory whole: its JSONL bytes and the zip's photos. */
export interface InMemoryBackup extends PreparedBackup {
	readonly jsonl: Uint8Array;
	/** Bean id → photo bytes. */
	readonly photos: ReadonlyMap<string, Uint8Array>;
}

function identityOf(manifestJson: string, name: string): string {
	const header = (
		JSON.parse(manifestJson) as {
			header?: { createdAt?: number; deviceLabel?: string; appVersion?: string } | null;
		}
	).header;
	return header
		? JSON.stringify([header.createdAt ?? null, header.deviceLabel ?? '', header.appVersion ?? ''])
		: JSON.stringify(['file', name]);
}

/** `bytes` split on `0x0A`, as the core splits them. */
async function* linesOfBytes(bytes: Uint8Array): AsyncGenerator<BackupLinePiece> {
	let from = 0;
	for (let nl = bytes.indexOf(0x0a); nl >= 0; nl = bytes.indexOf(0x0a, from)) {
		yield { line: bytes.subarray(from, nl) };
		from = nl + 1;
	}
	yield { line: bytes.subarray(from) };
}

/**
 * Read a backup held in memory: a `.crema.zip` (its `backup.jsonl` and
 * `images/<beanId>`) or bare JSONL. The bytes go to the core undecoded: one
 * bad byte is one bad line. For tests and small imports; a file the user
 * picks, or one from Drive, goes through {@link prepareBackupFile}.
 */
export function prepareBackup(data: ArrayBuffer | Uint8Array | string, name: string): InMemoryBackup {
	const bytes =
		typeof data === 'string'
			? new TextEncoder().encode(data)
			: data instanceof Uint8Array
				? data
				: new Uint8Array(data);
	assertImportSize(bytes.length, 'The backup');
	let jsonl = bytes;
	const photos = new Map<string, Uint8Array>();
	if (isZipStart(bytes)) {
		const files = unzipImportSync(
			bytes,
			(n) => n === backupMember() || n === legacyMember() || photoBeanId(n) != null
		);
		const member = files[backupMember()] ?? files[legacyMember()];
		if (!member) throw new Error(`Not a Crema backup zip (no ${backupMember()} inside).`);
		jsonl = member;
		for (const [path, file] of Object.entries(files)) {
			const beanId = photoBeanId(path);
			if (beanId != null && file.length > 0) photos.set(beanId, file);
		}
	}
	const manifestJson = scanBackupBytes(jsonl, JSON.stringify([...photos.keys()]));
	return {
		name,
		jsonl,
		photos,
		manifestJson,
		identity: identityOf(manifestJson, name),
		lines: () => linesOfBytes(jsonl),
		photo: async (beanId) => photos.get(beanId) ?? null
	};
}

/** Feed `lines` to a scan, a line at a time. */
async function scanLines(lines: AsyncIterable<BackupLinePiece>, photoIds: readonly string[]): Promise<string> {
	const scanner = new BackupScanner();
	try {
		for await (const piece of lines) {
			if ('line' in piece) scanner.pushLine(piece.line);
			else scanner.pushOversizedLine();
		}
	} catch (e) {
		scanner.free();
		throw e;
	}
	return scanner.finish(JSON.stringify(photoIds));
}

/**
 * Read a backup from a `File` or `Blob` (#310 P2w-b): a `.crema.zip` through
 * its central directory, or bare JSONL, a piece at a time. Every byte the
 * restore will use is read here once, checked (each zip entry's CRC and size,
 * the limits) and scanned, before a plan is made; the run reads it again.
 * A zip whose end record's directory won't read is read through an earlier
 * directory only if one agrees exactly and reads whole
 * ({@link exactDirectoryAt}, #413).
 */
export async function prepareBackupFile(
	file: Blob,
	name: string,
	limits: BackupReadLimits = BACKUP_READ_LIMITS
): Promise<PreparedBackup> {
	if (!(await looksLikeZip(file))) {
		if (file.size > limits.maxFileBytes) {
			throw new BackupReadError(
				`This backup is ${Math.ceil(file.size / 2 ** 20)} MB. Crema restores backups up to ${Math.ceil(limits.maxFileBytes / 2 ** 20)} MB.`
			);
		}
		// The first read keeps the file's CRC and length; every later read must
		// match them, or the run stops before its first write (REVIEW-394).
		let seen: { crc: number; length: number } | null = null;
		async function* checked(): AsyncGenerator<Uint8Array> {
			let crc = 0;
			let length = 0;
			for await (const piece of blobBytes(file)) {
				crc = crc32(crc, piece);
				length += piece.length;
				yield piece;
			}
			if (!seen) seen = { crc, length };
			else if (seen.crc !== crc || seen.length !== length) {
				throw new BackupReadError('This backup changed since it was checked. Nothing was changed.');
			}
		}
		const lines = () => backupLines(checked(), limits.maxLineBytes);
		const manifestJson = await scanLines(lines(), []);
		return { name, manifestJson, identity: identityOf(manifestJson, name), lines, photo: async () => null };
	}
	try {
		return await prepareZip(file, name, limits, await readCentralDirectory(file, limits), false);
	} catch (e) {
		// A backup Android saved over a larger file before #391 can end with the
		// old zip's tail, whose directory doesn't fit (#413, as Android since
		// #410). An earlier directory is read only if it agrees exactly with the
		// local headers and every entry reads whole; otherwise the refusal stands.
		if (!(e instanceof BackupReadError) || !e.damaged) throw e;
		for (const at of await earlierEndRecords(file)) {
			const directory = await exactDirectoryAt(file, at, limits);
			if (!directory) continue;
			try {
				return await prepareZip(file, name, limits, directory.entries, true);
			} catch (err) {
				// A read refusal: not this one, so the next, or the first refusal.
				// Anything else isn't the candidate's to explain (as Android, #425).
				if (!(err instanceof BackupReadError)) throw err;
			}
		}
		throw e;
	}
}

/**
 * A zip's first read, through `entries`: checked within `limits`, its photos
 * read whole, its lines scanned. `wholly` (an earlier directory) reads every
 * entry whole first, each within its declared size, the skipped ones too.
 */
async function prepareZip(
	file: Blob,
	name: string,
	limits: BackupReadLimits,
	entries: ZipEntry[],
	wholly: boolean
): Promise<PreparedBackup> {
	const kind = (e: ZipEntry) =>
		e.name === backupMember() || e.name === legacyMember() ? 'backup' : photoBeanId(e.name) != null ? 'photo' : null;
	checkEntries(entries, kind, limits);
	if (wholly) {
		let total = 0;
		for (const e of entries) {
			total += e.size;
			if (total > limits.maxInflatedBytes) {
				throw new BackupReadError(`This backup unpacks to more than ${Math.ceil(limits.maxInflatedBytes / 2 ** 20)} MB.`);
			}
			for await (const piece of entryBytes(file, e)) void piece;
		}
	}
	const member =
		entries.find((e) => e.name === backupMember()) ?? entries.find((e) => e.name === legacyMember());
	if (!member) throw new Error(`Not a Crema backup zip (no ${backupMember()} inside).`);
	if (member.size > limits.maxInflatedBytes) {
		throw new BackupReadError(`This backup unpacks to more than ${Math.ceil(limits.maxInflatedBytes / 2 ** 20)} MB.`);
	}
	const photos = new Map<string, ZipEntry>();
	for (const e of entries) {
		const beanId = kind(e) === 'photo' ? (photoBeanId(e.name) ?? '') : '';
		if (!beanId || e.size === 0) continue;
		// Its CRC now, so step 3 never meets a bad photo after the first write.
		for await (const piece of entryBytes(file, e)) void piece;
		photos.set(beanId, e);
	}
	const lines = () => backupLines(entryBytes(file, member), limits.maxLineBytes);
	const manifestJson = await scanLines(lines(), [...photos.keys()]);
	return {
		name,
		manifestJson,
		identity: identityOf(manifestJson, name),
		lines,
		photo: async (beanId) => {
			const e = photos.get(beanId);
			if (!e) return null;
			const parts: Uint8Array[] = [];
			for await (const piece of entryBytes(file, e)) parts.push(piece);
			const out = new Uint8Array(e.size);
			let at = 0;
			for (const p of parts) {
				out.set(p, at);
				at += p.length;
			}
			return out;
		}
	};
}

/** Whether a shot or flash holds the busy lock. */
async function busyLockHeld(locks: LockManagerLike | undefined): Promise<boolean> {
	const query = (locks as { query?: () => Promise<{ held?: { name?: string }[] }> } | undefined)?.query;
	if (!query) return false;
	try {
		const snapshot = await query.call(locks);
		return (snapshot.held ?? []).some((l) => l.name === MACHINE_BUSY_LOCK);
	} catch {
		return false;
	}
}

function defaultLocks(): LockManagerLike | undefined {
	return typeof navigator !== 'undefined' && 'locks' in navigator
		? (navigator.locks as unknown as LockManagerLike)
		: undefined;
}

/** Bean ids a stored photo exists for, and those whose photo isn't there. */
async function storedPhotoBeans(beans: readonly Bean[]): Promise<{ have: string[]; missing: string[] }> {
	let keys: Set<string>;
	try {
		keys = new Set(await getBeanImageStore().keys());
	} catch {
		// Not readable is not missing: a Merge would put the backup's photo
		// over the one here.
		return { have: [], missing: [] };
	}
	const have: string[] = [];
	const missing: string[] = [];
	for (const b of beans) {
		const key = photoKey(b, keys);
		if (key || keys.has(refForBean(b.id))) have.push(b.id);
		if (b.imageRef && !key) missing.push(b.id);
	}
	return { have, missing };
}

/**
 * What the device holds, for the plan. After the series have loaded: before
 * that every row looks curveless, and Merge would offer to fill them all.
 */
export async function buildLocalState(locks: LockManagerLike | undefined = defaultLocks()): Promise<LocalState> {
	const history = getHistorySource();
	// Not loaded is not empty: a plan over no rows would add every shot again.
	await history.whenReady();
	await history.seriesReady();
	const beans = getBeanStore();
	const profiles = getProfileStore();
	const recipes = getRecipeStore();
	const methods = getCustomMethodStore();
	const settings = getSettingsStore();
	// Each store reads its keys when it's made: their health is known after.
	const maintenance = getMaintenanceStore();
	const photos = await storedPhotoBeans(beans.beans);
	const profileMeta = profiles.backupMeta();
	const recipeMeta = recipes.backupMeta();
	// The ledger is read when it's asked for: a key storage won't read refuses
	// the plan, so a restore never writes over rows it couldn't see (#697).
	readFlowCalibrationBlob();
	// In the registry's order, which the core's first refusal goes by. The
	// rows' health is the history store's: `crema-history`, or the old copy on
	// the legacy backend.
	const health: { store: string; health: string }[] = restoreHealthLines().map((line) => ({
		store: line.store,
		health: line.from === 'historyRows' ? history.rowsHealth() : storeHealth(line.name)
	}));
	const ledger = readDeletedShots();
	return {
		shell: 'web',
		// Every row is kept on `crema-history`, past the view (SPEC §7).
		historyCapacity: history.restoreCapacity,
		machineBusy: getMachineBusy().busy || shotIsOpen() || (await busyLockHeld(locks)),
		health,
		// Tombstones too, named, so Replace keeps them (#488 review S5).
		beans: beans.allBeans.map((b) => b.id),
		deletedBeans: beans.allBeans.filter((b) => b.deletedAt != null).map((b) => b.id),
		roasters: beans.allRoasters.map((r) => r.id),
		deletedRoasters: beans.allRoasters.filter((r) => r.deletedAt != null).map((r) => r.id),
		grinders: beans.allGrinders.map((g) => g.id),
		// Every row, tombstones too: a Merge keeps one deleted here deleted.
		containers: beans.allContainers.map((c) => c.id),
		profiles: profiles.customProfiles.map((p) => p.id),
		recipes: recipes.ownRecipes.map((r) => r.id),
		customMethods: methods.everything.map((m) => m.id),
		shots: await history.localShots(),
		runs: history.mergeRuns ? [] : undefined,
		photos: photos.have,
		beansMissingPhoto: photos.missing,
		profileMeta: { pinned: profileMeta.pinned, hiddenBuiltins: profileMeta.hiddenBuiltins },
		recipeMeta: { defaults: recipeMeta.defaults ?? {}, hiddenBuiltins: recipeMeta.hiddenBuiltins ?? [], builtinPins: recipeMeta.builtinPins },
		common: settingsToCommon(settings.current),
		visualizerPrefs: visualizerSyncPrefs(),
		totalLitres: maintenance.current.totalLitres ?? 0,
		flowCalibrationRows: flowCalibrationRowCount(),
		activeBeanId: beans.activeBeanId,
		activeGrinderId: beans.activeGrinderId ?? undefined,
		// Filled per backup by planNow, from the marker of a run of that same backup.
		addedBeans: [],
		// Merge leaves out a backup shot deleted here whose row is gone (#956),
		// and is refused while the ledger can't be read (#1013).
		deletedShots: ledger.entries,
		deletedShotsUnavailable: ledger.unavailable,
		// Replace is refused while a local recipe run is open (#1033 D): its
		// shots are owned by the run, and the wipe would be refused half-way.
		recipeRunOpen: (await history.recipeCheckpoint?.())?.openRun != null
	} as unknown as LocalState;
}

/** The web's two restore buttons, in the core's words. */
export type WebMode = 'merge' | 'wipe';
const coreMode = (m: WebMode): CoreMode => (m === 'wipe' ? CoreMode.Replace : CoreMode.Merge);

/** The plan for `prepared` against `local`. */
export function planFor(
	prepared: PreparedBackup,
	mode: WebMode,
	local: LocalState,
	reviveDeleted = false
): RestorePlan {
	return JSON.parse(
		planRestore(prepared.manifestJson, JSON.stringify(local), coreMode(mode), JSON.stringify({ reviveDeleted }))
	) as RestorePlan;
}

/** Nothing of a restore runs over a recipe change not yet saved, one only in
 * this page's memory included (X66): the writers' one fence. */
async function refuseWhileRecipeWaits(): Promise<void> {
	if (await recipeCapturePending()) throw new Error('A recipe shot is still being saved. Nothing was changed: try again in a moment.');
}

/** Plan against this device as it is now. */
export async function planNow(
	prepared: PreparedBackup,
	mode: WebMode,
	reviveDeleted = false,
	locks: LockManagerLike | undefined = defaultLocks()
): Promise<RestorePlan> {
	await refuseWhileRecipeWaits();
	const local = await buildLocalState(locks);
	// A re-run after an interrupted one of this same backup, by its header
	// (DECISIONS §7): the beans it added aren't this device's own bag.
	const m = readMarker();
	const addedBeans = m && isRunOf(m, prepared.identity) ? (m.addedBeans ?? []) : [];
	return planFor(prepared, mode, { ...local, addedBeans } as LocalState, reviveDeleted);
}

/** Whether a fresh install's settings are still as it left them (the core's rule). */
export function settingsPristine(): boolean {
	return commonIsPristine(JSON.stringify(settingsToCommon(getSettingsStore().current)));
}

// ── Records ─────────────────────────────────────────────────────────────────

/** A backup's records, from the same strict line rules the plan counted. */
export interface BackupRecords {
	profiles: CremaProfile[];
	beans: Bean[];
	roasters: Roaster[];
	grinders: Grinder[];
	containers: Container[];
	shots: StoredShot[];
	runs: string[];
	recipes: (RecipeRow & { id: string })[];
	customMethods: CustomBrewMethod[];
	settings: Record<string, unknown> | null;
	maintenance: Record<string, unknown> | null;
	visualizerPrefs: Record<string, unknown> | null;
	/** The flow-calibration ledger (#673), the core's opaque blob. */
	flowCalibration: Record<string, unknown> | null;
	/** The deleted-shots ledger's entries (#944). */
	deletedShots: DeletedShot[] | null;
	/** The shots to match, by id. */
	marks: string[];
}

/** A record the core's importer gives for a line: `BackupRecord`, tagged by `line`. */
type ImportedRecord =
	| { line: 'run'; rowJson: string }
	| { line: 'shot'; shot: Record<string, unknown> }
	| { line: 'bean'; bean: unknown }
	| { line: 'roaster'; roaster: unknown }
	| { line: 'grinder'; grinder: unknown }
	| { line: 'container'; container: unknown }
	| { line: 'recipe'; recipe: unknown }
	| { line: 'brewMethod'; method: unknown }
	| { line: 'profile'; profile: unknown }
	| { line: 'singleton'; kind: string; value: unknown };

/**
 * The records, read from the backup's lines through the core's importer and
 * each decoded to the shell's own type before the first write. A row the
 * shell can't take is a refusal for the whole restore: the plan counted it.
 *
 * Only the shots in `shots` are kept, as those are all a plan's step 7 can
 * write: every shot is still decoded, but a large backup's others go as they
 * are read, so what a restore holds is bounded by the history it keeps, not
 * by the backup.
 */
export async function readRecords(prepared: PreparedBackup, shots?: ReadonlySet<string>): Promise<BackupRecords> {
	const importer = new BackupImporter();
	const out: BackupRecords = {
		profiles: [],
		beans: [],
		roasters: [],
		grinders: [],
		containers: [],
		shots: [],
		runs: [],
		recipes: [],
		customMethods: [],
		settings: null,
		maintenance: null,
		visualizerPrefs: null,
		flowCalibration: null,
		deletedShots: null,
		marks: []
	};
	const obj = (v: unknown) => (typeof v === 'object' && v !== null ? (v as Record<string, unknown>) : null);
	/** A row the stores keep as the core typed it: an object with an id. */
	const withId = <T>(row: unknown): T | null => {
		const o = obj(row);
		return o && typeof o.id === 'string' && o.id.length > 0 ? (o as T) : null;
	};
	const one = <T>(row: unknown, what: string, decode: (row: unknown) => T | null): T => decodeRows([row], what, decode)[0];
	try {
		for await (const piece of prepared.lines()) {
			if (!('line' in piece)) {
				importer.pushOversizedLine();
				continue;
			}
			const json = importer.pushLine(piece.line);
			if (json === undefined) continue;
			const r = JSON.parse(json) as ImportedRecord;
			switch (r.line) {
				case 'run':
					out.runs.push(r.rowJson);
					break;
				case 'shot': {
					const shot = coerceStoredShot(r.shot);
					if (!shot) {
						throw new Error(`A shot in this backup can't be read here (${String(r.shot.id ?? '?')}). Nothing was changed.`);
					}
					if (!shots || shots.has(shot.id)) out.shots.push(shot);
					break;
				}
				case 'bean':
					out.beans.push(one(r.bean, 'bean', coerceBean));
					break;
				case 'roaster':
					out.roasters.push(one(r.roaster, 'roaster', coerceRoaster));
					break;
				case 'grinder':
					out.grinders.push(one(r.grinder, 'grinder', coerceGrinder));
					break;
				case 'container':
					out.containers.push(one(r.container, 'container', coerceContainer));
					break;
				case 'recipe':
					out.recipes.push(one(r.recipe, 'recipe', withId<RecipeRow & { id: string }>));
					break;
				case 'brewMethod':
					out.customMethods.push(
						one(r.method, 'brew method', (m) => {
							const method = withId<CustomBrewMethod>(m);
							return method && isCustomMethodId(method.id) ? method : null;
						})
					);
					break;
				case 'profile':
					out.profiles.push(one(r.profile, 'profile', withId<CremaProfile>));
					break;
				case 'singleton':
					if (r.kind === 'settings') out.settings = obj(r.value);
					else if (r.kind === 'maintenance') out.maintenance = obj(r.value);
					else if (r.kind === 'visualizerPrefs') out.visualizerPrefs = obj(r.value);
					else if (r.kind === 'flowCalibration') out.flowCalibration = obj(r.value);
					else if (r.kind === 'deletedShots') out.deletedShots = deletedShotsLine(r.value);
					// The core read the line's ids.
					else if (r.kind === 'matchMarks') out.marks = (r.value as MatchMarksLine).ids;
					break;
				default: {
					const never: never = r;
					throw new Error(`An unknown record in this backup: ${JSON.stringify(never)}`);
				}
			}
		}
	} finally {
		importer.free();
	}
	return out;
}

/** Every shot id in the backup, from the scan that read every line before any write (M3). */
export function backupShotIds(prepared: PreparedBackup): Set<string> {
	const m = JSON.parse(prepared.manifestJson) as { shots?: { id?: unknown }[] };
	return new Set((m.shots ?? []).map((s) => s.id).filter((id): id is string => typeof id === 'string'));
}

/** The backup shots a plan's step 7 can write. */
export function shotsTheRunWrites(plan: RestorePlan): Set<string> {
	const s = plan.shots;
	return new Set([...s.add, ...s.overwrite, ...s.revive, ...s.fill]);
}

/**
 * Every row decoded to the shell's type, or the whole restore refused before
 * its first write: the plan counted them all, so a row dropped here would be
 * one the report promised.
 */
export function decodeRows<T>(rows: unknown, what: string, decode: (row: unknown) => T | null): T[] {
	return (Array.isArray(rows) ? rows : []).map((row) => {
		const out = decode(row);
		if (out === null) {
			const id = typeof row === 'object' && row !== null ? (row as { id?: unknown }).id : undefined;
			throw new Error(`A ${what} in this backup can't be read here (${String(id ?? '?')}). Nothing was changed.`);
		}
		return out;
	});
}

/** `local − remove + overwrite + add`, from the backup's rows. First of a repeated id wins. */
export function nextRows<T extends { id: string }>(
	local: readonly T[],
	backup: readonly T[],
	plan: StorePlan
): T[] {
	const theirs = new Map<string, T>();
	for (const r of backup) if (!theirs.has(r.id)) theirs.set(r.id, r);
	const remove = new Set(plan.remove);
	const overwrite = new Set(plan.overwrite);
	const kept = local
		.filter((r) => !remove.has(r.id))
		.map((r) => (overwrite.has(r.id) ? (theirs.get(r.id) ?? r) : r));
	const added = plan.add.map((id) => theirs.get(id)).filter((r): r is T => r !== undefined);
	return [...added, ...kept];
}

/**
 * The bags a restore writes, with the device's saved grinds kept on the ones
 * the plan names (review F7): their backup row came from an app from before
 * #488 and carries no `grinds`, which would otherwise erase them. The local
 * `legacyGrindPending` mark comes with them (save-boundaries follow-up 60), so
 * an old grind still waiting to be folded into those grinds still is.
 */
export function keepLocalGrinds(next: Bean[], local: readonly Bean[], keep: readonly string[]): Bean[] {
	if (keep.length === 0) return next;
	const ids = new Set(keep);
	const mine = new Map(local.map((b) => [b.id, b]));
	return next.map((b) => {
		const here = mine.get(b.id);
		if (!ids.has(b.id) || !here || b.grinds != null || here.grinds == null) return b;
		return here.legacyGrindPending ? { ...b, grinds: here.grinds, legacyGrindPending: true } : { ...b, grinds: here.grinds };
	});
}

/**
 * The bags a restore writes, each pointing at the photo this browser has for
 * it: the reference in the file is another device's, or another bag's, and is
 * never used. `put` names the bags whose photo this restore stored, under
 * their own key; `held` the keys there were before it, or null when they
 * couldn't be read. A bag from the backup whose photo isn't in it shows none,
 * also when an older one of its own is still here; if none is, its reference
 * stays set, so a later Merge can bring the photo.
 */
export function ownPhotoRefs(
	next: Bean[],
	plan: StorePlan,
	put: ReadonlySet<string>,
	held: ReadonlySet<string> | null
): Bean[] {
	const theirs = new Set([...plan.add, ...plan.overwrite]);
	return next.map((b) => {
		const own = refForBean(b.id);
		if (put.has(b.id)) return { ...b, imageRef: own };
		if (!theirs.has(b.id) || !b.imageRef) return b;
		return { ...b, imageRef: held && !held.has(own) ? own : null };
	});
}

// ── Applying ────────────────────────────────────────────────────────────────

/** Where a restore that stopped got to. */
export type RestoreStep =
	| 'marker'
	| 'tombstones'
	| 'photos'
	| 'recipes'
	| 'beans'
	| 'profiles'
	| 'shots'
	| 'settings';

/** How a restore ended. */
export type RestoreOutcome =
	| { kind: 'refused'; plan: RestorePlan }
	/** The device changed while the report was open: here are the new numbers. */
	| { kind: 'changed'; plan: RestorePlan }
	/** The plan asks for the user's yes, and none was given: nothing ran. */
	| { kind: 'unconfirmed'; plan: RestorePlan }
	/** A restore is running already. */
	| { kind: 'busy' }
	| {
			kind: 'done';
			plan: RestorePlan;
			curvesFailed: number;
			/** Step 8 timed out: settings, maintenance and Visualizer prefs weren't changed. */
			singletonsSkipped: boolean;
			/** What the settings line held for the user's OK. */
			settingsApplied: boolean;
			/** The marker couldn't be moved to `finishing`, so it was removed. */
			markerDropped: boolean;
			/** The backup's deleted shots didn't all land on this device's ledger (a full localStorage). */
			ledgerFailed: boolean;
			/** A declined merge kept the device ledger intact. */
			flowCalibrationKept: boolean;
	  }
	| { kind: 'stopped'; plan: RestorePlan; at: RestoreStep; landed: RestoreStep[] };

/** The settings-like lines, applied at step 8. Kept in `backup/index.ts`, beside the webhook rules. */
export interface SingletonSink {
	settings(settings: Record<string, unknown>, plan: RestorePlan['settings'], replace: boolean): boolean;
	maintenance(state: Record<string, unknown>): boolean;
	visualizerPrefs(prefs: Record<string, unknown>): boolean;
	/**
	 * The flow-calibration ledger (#673): stored and seeded into the core, or
	 * with `merge` (a merge into a ledger with rows, #697) merged into the
	 * core's and stored.
	 */
	flowCalibration(state: Record<string, unknown>, merge: boolean): FlowCalibrationRestoreResult | Promise<FlowCalibrationRestoreResult>;
}

export interface RestoreDeps {
	singletons: SingletonSink;
	locks?: LockManagerLike;
	/** Test seam: throw at a step, as a kill or a full disk would stop it there. */
	failAt?: RestoreStep;
	/** Test seam: the series writes of step 7, batched by default. */
	writeSeries?: (rows: readonly StoredShot[]) => Promise<void>;
	machineWaitMs?: number;
	now?: () => number;
}

/** Comparable: what the user saw against what would run now. */
function sameNumbers(a: RestorePlan, b: RestorePlan): boolean {
	return JSON.stringify(a) === JSON.stringify(b);
}

/**
 * Run a restore. With `expected`, the plan the user confirmed: if the device
 * changed since, nothing runs and the new plan comes back. Holds
 * `crema-restore` throughout.
 */
export async function runRestore(
	prepared: PreparedBackup,
	mode: WebMode,
	opts: { reviveDeleted?: boolean; expected?: RestorePlan | null },
	deps: RestoreDeps
): Promise<RestoreOutcome> {
	const locks = 'locks' in deps ? deps.locks : defaultLocks();
	if (locks) {
		let outcome: RestoreOutcome = { kind: 'busy' };
		let granted = false;
		try {
			await locks.request(RESTORE_LOCK, { mode: 'exclusive', ifAvailable: true }, async (lock) => {
				if (lock === null) return;
				granted = true;
				outcome = await holdingRestore(prepared, mode, opts, deps, locks);
			});
		} catch (e) {
			if (granted) throw e;
			// The request itself was refused (an opaque origin): run without.
			return runWithoutLocks(prepared, mode, opts, deps);
		}
		return outcome;
	}
	return runWithoutLocks(prepared, mode, opts, deps);
}

/** A restore running in this tab without Web Locks: one at a time, on a flag. */
let restoringNoLocks = false;

async function runWithoutLocks(
	prepared: PreparedBackup,
	mode: WebMode,
	opts: { reviveDeleted?: boolean; expected?: RestorePlan | null },
	deps: RestoreDeps
): Promise<RestoreOutcome> {
	if (restoringNoLocks) return { kind: 'busy' };
	restoringNoLocks = true;
	try {
		return await holdingRestore(prepared, mode, opts, deps, undefined);
	} finally {
		restoringNoLocks = false;
	}
}

/** Step 0's machine check: exclusive and never waiting, let go at once. */
async function machineFree(locks: LockManagerLike | undefined): Promise<boolean> {
	if (getMachineBusy().busy || shotIsOpen()) return false;
	if (!locks) return true;
	let free = false;
	try {
		await locks.request(MACHINE_BUSY_LOCK, { mode: 'exclusive', ifAvailable: true }, (lock) => {
			free = lock !== null;
		});
	} catch {
		free = true;
	}
	return free;
}

/** Step 8's wait: the busy lock, blocking, for at most `ms`; then `run` under it. */
async function underMachine(
	locks: LockManagerLike | undefined,
	ms: number,
	run: () => void | Promise<void>
): Promise<boolean> {
	if (!locks) {
		const until = Date.now() + ms;
		while (getMachineBusy().busy || shotIsOpen()) {
			if (Date.now() > until) return false;
			await new Promise((r) => setTimeout(r, 250));
		}
		await run();
		return true;
	}
	const abort = new AbortController();
	const timer = setTimeout(() => abort.abort(), ms);
	try {
		let ran = false;
		await locks.request(MACHINE_BUSY_LOCK, { mode: 'exclusive', signal: abort.signal }, async () => {
			// This lock says no shot holds it now, not that none will start;
			// one that does is refused the lock, and saved as any shot.
			if (shotIsOpen() || getMachineBusy().busy) return;
			await run();
			ran = true;
		});
		return ran;
	} catch {
		return false;
	} finally {
		clearTimeout(timer);
	}
}

async function holdingRestore(
	prepared: PreparedBackup,
	mode: WebMode,
	opts: { reviveDeleted?: boolean; expected?: RestorePlan | null },
	deps: RestoreDeps,
	locks: LockManagerLike | undefined
): Promise<RestoreOutcome> {
	// Step 0: re-plan from the device as it is now.
	const plan = await planNow(prepared, mode, opts.reviveDeleted ?? false, locks);
	if (plan.verdict === Verdict.Refused) return { kind: 'refused', plan };
	if (opts.expected && !sameNumbers(opts.expected, plan)) return { kind: 'changed', plan };
	// Only a plan the core calls `ok` runs without the user having seen it.
	if (!opts.expected && plan.verdict !== Verdict.Ok) return { kind: 'unconfirmed', plan };
	// Read again, and checked again: a file changed since the plan is refused here.
	const records = await readRecords(prepared, shotsTheRunWrites(plan));
	if (records.runs.length && !getHistorySource().mergeRuns) {
		throw new Error('Run history cannot be stored here. Nothing was changed.');
	}

	// Again: the backup's rows take a while to read.
	await refuseWhileRecipeWaits();
	// The bags' weights can be set: no shot waits to take from one after (X70).
	const settable = await bagsSettable(getBeanStore(), getHistoryStore());
	if (settable !== 'set') throw new Error(`${BAG_NOT_SET[settable]} Nothing was changed.`);
	if (!(await machineFree(locks))) {
		return {
			kind: 'refused',
			plan: {
				...plan,
				verdict: Verdict.Refused,
				refusals: [{ code: PlanCode.MachineBusy, confirm: true } as PlanNote]
			}
		};
	}
	markRestoringHere(true);
	const resumeDeletes = getHistorySource().pauseDeletes();
	try {
		return await applyPlan(prepared, plan, records, deps, locks);
	} finally {
		resumeDeletes();
		markRestoringHere(false);
	}
}

async function applyPlan(
	prepared: PreparedBackup,
	plan: RestorePlan,
	records: BackupRecords,
	deps: RestoreDeps,
	locks: LockManagerLike | undefined
): Promise<RestoreOutcome> {
	const landed: RestoreStep[] = [];
	const now = deps.now ?? Date.now;
	const replace = plan.mode === CoreMode.Replace;
	const step = async (name: RestoreStep, run: () => boolean | Promise<boolean>): Promise<boolean> => {
		if (deps.failAt === name) return false;
		const ok = await run();
		if (ok) landed.push(name);
		return ok;
	};
	const stopped = (at: RestoreStep): RestoreOutcome => ({ kind: 'stopped', plan, at, landed });

	// 1. The marker, with what this restore will owe to delete.
	if (
		!(await step('marker', () =>
			beginMarker(
				replace ? 'replace' : 'merge',
				prepared.name,
				{ shots: plan.shots.remove, photos: plan.photos.remove },
				now(),
				plan.beans.add,
				prepared.identity
			)
		))
	) {
		return stopped('marker');
	}

	// 2. Tombstones the backup brings back: no remote DELETE may follow.
	if (
		!(await step('tombstones', () => {
			for (const id of plan.tombstones.cancel) {
				dequeueEntry('shot', id, 'delete');
				cancelUnboundTombstone(id);
			}
			return true;
		}))
	) {
		return stopped('tombstones');
	}

	// 3. Photos first, so a bean never points at one that isn't there.
	const photosPut = new Set<string>();
	let photosHeld: Set<string> | null = null;
	if (
		!(await step('photos', async () => {
			const images = getBeanImageStore();
			photosHeld = await images.keys().then((keys) => new Set(keys), () => null);
			for (const beanId of plan.photos.put) {
				try {
					const bytes = await prepared.photo(beanId);
					if (!bytes) continue;
					await images.put(refForBean(beanId), new Blob([bytes as BlobPart]));
					photosPut.add(beanId);
				} catch {
					return false;
				}
			}
			return true;
		}))
	) {
		return stopped('photos');
	}

	// 4. Methods, then recipes, which name them.
	if (
		!(await step('recipes', () => {
			const methods = getCustomMethodStore();
			const recipes = getRecipeStore();
			const a = methods.restore(nextRows(methods.everything, records.customMethods, plan.customMethods));
			const meta =
				plan.recipeMeta.action === PlanAction.Apply
					? { defaults: plan.recipeMeta.defaults, hidden: plan.recipeMeta.hiddenBuiltins, pins: plan.recipeMeta.builtinPins }
					: null;
			const b = recipes.restore(nextRows(recipes.ownRecipes, records.recipes, plan.recipes), meta);
			return a && b;
		}))
	) {
		return stopped('recipes');
	}

	// 5. Roasters, grinders, containers and beans, one blob, and the active bean and
	// grinder. Then the library migration, so bags from an older app get
	// their saved grinds.
	if (
		!(await step('beans', async () => {
			const beans = getBeanStore();
			const next = () =>
				ownPhotoRefs(
					keepLocalGrinds(nextRows(beans.allBeans, records.beans, plan.beans), beans.allBeans, plan.beansKeepGrinds),
					plan.beans,
					photosPut,
					photosHeld
				);
			let ok = false;
			// All the weights there are, in history.db first where it holds them.
			const set = await setBags(beans, () => bagsOf(next()), () => {
				ok = beans.restoreLibrary(
					next(),
					nextRows(beans.allRoasters, records.roasters, plan.roasters),
					plan.clearActiveBean,
					nextRows(beans.allGrinders, records.grinders, plan.grinders),
					plan.clearActiveGrinder,
					nextRows(beans.allContainers, records.containers, plan.containers)
				);
			}, getHistoryStore(), true);
			if (set !== 'set') return false;
			// The settings grinder the restore brings, when it applies them
			// (step 8): an older backup's grinder becomes the active one.
			const common = records.settings?.common as { grinderModel?: unknown } | undefined;
			const restoredModel =
				plan.settings.common === PlanAction.Apply && typeof common?.grinderModel === 'string'
					? common.grinderModel
					: undefined;
			if (ok) runGrinderMigration(beans, restoredModel);
			return ok;
		}))
	) {
		return stopped('beans');
	}

	// 6. Profiles, and their pins and hidden built-ins.
	if (
		!(await step('profiles', () => {
			const profiles = getProfileStore();
			const a = profiles.restoreCustom(nextRows(profiles.customProfiles, records.profiles, plan.profiles));
			const b =
				plan.profileMeta.action === PlanAction.Apply
					? profiles.restoreMeta(plan.profileMeta.pinned, plan.profileMeta.hiddenBuiltins)
					: true;
			return a && b;
		}))
	) {
		return stopped('profiles');
	}

	// 7. Series, then rows, with nothing deleted.
	let curvesFailed = 0;
	let ledgerFailed = false;
	if (
		!(await step('shots', async () => {
			// The P3 store computes it again after the series land, over
			// whatever this tab recorded or edited meanwhile; the SQLite store
			// merges, then removes only what it held when the restore began
			// (M3). Either way the restore's own rows change only the ids the
			// plan names, and no id the backup holds is ever removed.
			const history = getHistorySource();
			if (records.runs.length) {
				if (!history.mergeRuns) return false;
				await history.mergeRuns(records.runs);
			}
			// The bags restored above say which shots are one coffee.
			if (history.kind === 'sqlite' && !(await historyLiveSent())) return false;
			const r = await history.restoreShots({
				plan: plan.shots,
				backup: records.shots,
				backupIds: backupShotIds(prepared),
				replace,
				marks: records.marks,
				writeSeries: deps.writeSeries
			});
			curvesFailed = r.curvesFailed;
			if (!r.stored) return false;
			// A shot Free up space removed is back: pulls may take it again (#437 N5).
			const written = shotsTheRunWrites(plan);
			releaseRemoteOut(
				records.shots.filter((s) => written.has(s.id) && !!s.visualizerId).map((s) => s.visualizerId as string)
			);
			// The deleted-shots ledger (#944, X28), with the history: the backup's
			// entries are added to this device's, in either mode. No machine
			// write, so not behind step 8's wait, which may skip. Best-effort, as
			// every ledger write is: one that didn't land is a warning, and the
			// restore goes on (#956 review).
			if (records.deletedShots && plan.deletedShots === PlanAction.Apply) {
				ledgerFailed = !restoreDeletedShots(records.deletedShots, now());
			}
			return true;
		}))
	) {
		return stopped('shots');
	}

	// 8. Settings, maintenance, Visualizer prefs: never mid-shot or mid-flash,
	// as a settings push writes to the machine. At most two minutes.
	let settingsApplied = false;
	let singletonsOk = true;
	const wantsSingletons =
		(records.settings && plan.settings.common === PlanAction.Apply) ||
		(records.maintenance && plan.maintenance === PlanAction.Apply) ||
		(records.visualizerPrefs && plan.visualizerPrefs === PlanAction.Apply) ||
		(records.flowCalibration && plan.flowCalibration === PlanAction.Apply);
	let singletonsSkipped = false;
	let flowCalibrationKept = false;
	if (wantsSingletons) {
		if (deps.failAt === 'settings') return stopped('settings');
		const ran = await underMachine(locks, deps.machineWaitMs ?? MACHINE_WAIT_MS, async () => {
			if (records.settings && plan.settings.common === PlanAction.Apply) {
				singletonsOk = deps.singletons.settings(records.settings, plan.settings, replace) && singletonsOk;
				settingsApplied = true;
			}
			if (records.maintenance && plan.maintenance === PlanAction.Apply) {
				singletonsOk = deps.singletons.maintenance(records.maintenance) && singletonsOk;
			}
			if (records.visualizerPrefs && plan.visualizerPrefs === PlanAction.Apply) {
				singletonsOk = deps.singletons.visualizerPrefs(records.visualizerPrefs) && singletonsOk;
			}
			if (records.flowCalibration && plan.flowCalibration === PlanAction.Apply) {
				const result = await deps.singletons.flowCalibration(records.flowCalibration, plan.flowCalibrationMerge ?? false);
				flowCalibrationKept = result === 'kept';
				singletonsOk = result !== 'failed' && singletonsOk;
			}
		});
		singletonsSkipped = !ran;
		if (ran && !singletonsOk) return stopped('settings');
		if (ran) landed.push('settings');
	}

	// 9. Finishing: the deletes wait their hour. A marker left at `applying`
	// would say "didn't finish" at every boot, so a failed write tries again,
	// then goes: its deletes are lost, which only leaves old curves on disk.
	let markerDropped = false;
	if (!finishMarker(now()) && !finishMarker(now())) {
		dropMarker();
		markerDropped = true;
	}
	return { kind: 'done', plan, curvesFailed, singletonsSkipped, settingsApplied, markerDropped, ledgerFailed, flowCalibrationKept };
}
