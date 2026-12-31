/**
 * `#lib/stores/registry.js` — every store the web app keeps on a device, and
 * what each whole-app operation does with it.
 *
 * A store is a `localStorage` or `sessionStorage` key (most start `crema.`),
 * an IndexedDB database (`crema-…`), or an entry at the root of the origin
 * private file system. Each one says:
 *
 * - **backup** — the backup envelope sections it fills, or why it fills none;
 * - **restore** — the health key the restore plan reports it under, or none;
 * - **reset** — whether a factory reset removes it, or why it stays;
 * - **health** — whether its load records {@link storeHealth} (`readStore` or
 *   `noteStoreHealth` in `#lib/utils/storage`).
 *
 * The operations read their lists from here: the restore plan's health list
 * (`#lib/restore/engine`), the backup's "nothing to back up" check
 * (`#lib/backup/index`) and the factory reset's databases and private files
 * (`#lib/security/factory-reset`). The reset's prefix sweeps (`crema.` keys,
 * `crema-` databases) stay as they are, so a store missing here is still
 * erased.
 *
 * `registry.vitest.ts` scans the source: a store name the code uses that
 * isn't here fails it, and so does a name here the code no longer uses.
 *
 * Names are written out here rather than imported, so that any module can
 * read the registry without loading the stores (the reset must not).
 *
 * Where an operation misses a store, the entry says so in a comment starting
 * "Gap:" ("Possible gap" where that isn't settled). They're declared, not
 * fixed: the registry describes what the code does.
 *
 * Not listed, as they're made from a listed key: `<key>.corrupt`,
 * `<key>.corruptAt` and `<key>.skipped` (`#lib/utils/storage`), which the
 * reset's `crema.` sweep removes and no backup carries.
 */

/** Where a store lives. */
export type StoreKind = 'localStorage' | 'sessionStorage' | 'indexedDB' | 'privateFile';

/**
 * The sections of the backup envelope (`backupParts` in `#lib/backup/index`),
 * plus the shots, which are streamed after it, and the bean photos, which go in
 * as `images/<bean id>`.
 */
export type BackupSection =
	| 'runs'
	| 'profiles'
	| 'beans'
	| 'roasters'
	| 'grinders'
	| 'containers'
	| 'recipes'
	| 'customMethods'
	| 'settings'
	| 'profileMeta'
	| 'recipeMeta'
	| 'maintenance'
	| 'visualizerPrefs'
	| 'flowCalibration'
	| 'deletedShots'
	| 'shots'
	| 'photos';

/** What a backup does with a store. */
export type BackupRule = { readonly sections: readonly BackupSection[] } | { readonly not: string };

/**
 * The stores the restore plan's health list names, in the order the core
 * reads it: its first refusal names the first store that isn't `ok`.
 */
export const RESTORE_HEALTH_STORES = [
	'shots',
	'beans',
	'profiles',
	'recipes',
	'customMethods',
	'settings',
	'maintenance',
	'profileMeta',
	'recipeMeta',
	'flowCalibration'
] as const;
export type RestoreHealthStore = (typeof RESTORE_HEALTH_STORES)[number];

/**
 * Where a store reports in the restore plan's health list: under `store`,
 * read from its own key's {@link storeHealth} (`key`) or from the history
 * source's `rowsHealth()` (`historyRows`).
 */
export interface RestoreRule {
	readonly health: RestoreHealthStore;
	readonly from: 'key' | 'historyRows';
}

/** What a factory reset does with a store. */
export type ResetRule =
	| 'removed'
	/**
	 * Removed, except while one of the SQLite history's private files stays:
	 * the marker and pending journal must outlive every file they name (S10).
	 */
	| 'removedUnlessSqliteStays'
	| { readonly kept: string };

/**
 * When the factory reset removes a private file, in its order
 * (`#lib/security/factory-reset`, step 3):
 * - `first`: before the curve archive's writes stop;
 * - `afterArchiveWrites`: once they have;
 * - `afterSaverWrites`: once the screensaver's writes have stopped too;
 * - `sqlite`: the SQLite history's pools and anything else under its prefix;
 * - `sqliteLast`: the records that name it, only once all of those are gone;
 * - `tempFiles`: the temporary backup files, by prefix.
 */
export type FileResetStep = 'first' | 'afterArchiveWrites' | 'afterSaverWrites' | 'sqlite' | 'sqliteLast' | 'tempFiles';

interface StoreBase {
	/** The key, database or file name; with `prefix`, what every one of them starts with. */
	readonly name: string;
	/** `name` is a prefix: the store is every key or file that starts with it. */
	readonly prefix?: true;
	/** What it holds, briefly. */
	readonly what: string;
	readonly backup: BackupRule;
	/** The restore plan's health key it reports under, or null for none. */
	readonly restore: RestoreRule | null;
	readonly reset: ResetRule;
	/** Its load records {@link storeHealth}. */
	readonly health: boolean;
}

/** A web-storage key. */
export interface StorageEntry extends StoreBase {
	readonly kind: 'localStorage' | 'sessionStorage';
}

/** An IndexedDB database. */
export interface DatabaseEntry extends StoreBase {
	readonly kind: 'indexedDB';
	readonly health: false;
}

/** An entry at the root of the origin private file system. */
export interface FileEntry extends StoreBase {
	readonly kind: 'privateFile';
	readonly health: false;
	readonly resetStep: FileResetStep;
}

export type StoreEntry = StorageEntry | DatabaseEntry | FileEntry;

const DEVICE_LOCAL = 'device-local: not in the backup envelope';

/**
 * Every store, by kind. Within a kind the order matters where an operation
 * keeps it: the restore health list takes entries of one store in this order,
 * and the reset deletes databases and removes files in this order.
 */
export const STORES: readonly StoreEntry[] = [
	// ── localStorage: the user's data, as backed up ──────────────────────────
	{
		kind: 'localStorage',
		name: 'crema.profiles.custom.v1',
		what: 'custom profiles',
		backup: { sections: ['profiles'] },
		restore: { health: 'profiles', from: 'key' },
		reset: 'removed',
		health: true
	},
	{
		kind: 'localStorage',
		name: 'crema.profiles.builtinOverrides.v1',
		what: 'favorites and last-used of the built-in profiles',
		backup: { sections: ['profileMeta'] },
		restore: { health: 'profileMeta', from: 'key' },
		reset: 'removed',
		health: true
	},
	{
		kind: 'localStorage',
		name: 'crema.profiles.hiddenBuiltins.v1',
		what: 'hidden built-in profiles',
		backup: { sections: ['profileMeta'] },
		restore: { health: 'profileMeta', from: 'key' },
		reset: 'removed',
		health: true
	},
	{
		kind: 'localStorage',
		name: 'crema.beans.v1',
		what: 'the bean library: bags, roasters, grinders, containers',
		backup: { sections: ['beans', 'roasters', 'grinders', 'containers'] },
		restore: { health: 'beans', from: 'key' },
		reset: 'removed',
		health: true
	},
	{
		kind: 'localStorage',
		name: 'crema.recipes.v1',
		what: 'the recipe library; its last-used times pick the per-method defaults',
		backup: { sections: ['recipes', 'recipeMeta'] },
		restore: { health: 'recipes', from: 'key' },
		reset: 'removed',
		health: true
	},
	{
		kind: 'localStorage',
		name: 'crema.recipes.builtinLastUsed.v1',
		what: "the built-in recipes' last-used times",
		backup: { sections: ['recipeMeta'] },
		restore: { health: 'recipeMeta', from: 'key' },
		reset: 'removed',
		health: true
	},
	{
		kind: 'localStorage',
		name: 'crema.recipes.builtinPins.v1',
		what: 'the built-in recipes that are favorites, with their order',
		backup: { sections: ['recipeMeta'] },
		restore: { health: 'recipeMeta', from: 'key' },
		reset: 'removed',
		health: true
	},
	{
		kind: 'localStorage',
		name: 'crema.brewRecipes.hiddenBuiltins.v1',
		what: 'hidden built-in recipes',
		backup: { sections: ['recipeMeta'] },
		restore: { health: 'recipeMeta', from: 'key' },
		reset: 'removed',
		health: true
	},
	{
		kind: 'localStorage',
		name: 'crema.brewMethods.custom.v1',
		what: 'custom brew methods',
		backup: { sections: ['customMethods'] },
		restore: { health: 'customMethods', from: 'key' },
		reset: 'removed',
		health: true
	},
	{
		kind: 'localStorage',
		name: 'crema.settings.v1',
		what: 'the app settings',
		backup: { sections: ['settings'] },
		restore: { health: 'settings', from: 'key' },
		reset: 'removed',
		health: true
	},
	{
		kind: 'localStorage',
		name: 'crema.maintenance.v2',
		what: 'maintenance counters',
		backup: { sections: ['maintenance'] },
		restore: { health: 'maintenance', from: 'key' },
		reset: 'removed',
		health: true
	},
	{
		kind: 'localStorage',
		name: 'crema.visualizer.sync.v1',
		what: 'Visualizer sync preferences and log',
		backup: { sections: ['visualizerPrefs'] },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.flow-calibration.v1',
		what: 'the flow-calibration ledger (#673)',
		backup: { sections: ['flowCalibration'] },
		restore: { health: 'flowCalibration', from: 'key' },
		reset: 'removed',
		health: true
	},
	{
		kind: 'localStorage',
		name: 'crema.history.deletedShot:',
		prefix: true,
		what: 'the deleted-shots ledger, one key per shot (#944)',
		backup: { sections: ['deletedShots'] },
		// The plan gets `deletedShotsUnavailable` from the ledger's read instead.
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.history.deletedShots.v1',
		what: 'the deleted-shots ledger as one list, moved to the per-shot keys when read',
		backup: { sections: ['deletedShots'] },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.history.v2',
		what: 'the legacy history blob (rows, curves apart)',
		backup: { sections: ['shots'] },
		// On the legacy backend the history source's `rowsHealth()` is this
		// key's health: reported under `shots` through `crema-history`'s entry.
		restore: null,
		reset: 'removed',
		health: true
	},

	// ── localStorage: older keys, read once and moved ────────────────────────
	{
		kind: 'localStorage',
		name: 'crema.bean.current.v1',
		what: 'the single bean from before the library',
		backup: { not: 'moved into crema.beans.v1 at load' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.brewRecipes.v1',
		what: 'the recipe library before crema.recipes.v1',
		backup: { not: 'moved into crema.recipes.v1 at load' },
		restore: null,
		reset: 'removed',
		// Only when the library's move refuses it, so the refusal names it.
		health: true
	},
	{
		kind: 'localStorage',
		name: 'crema.brewRecipes.lastUsed.v1',
		what: 'the recipe pointers before crema.recipes.v1',
		backup: { not: 'moved into crema.recipes.v1 at load' },
		restore: null,
		reset: 'removed',
		// As crema.brewRecipes.v1.
		health: true
	},
	{
		kind: 'localStorage',
		name: 'crema.maintenance.v1',
		what: 'maintenance counters before the backflush → clean rename',
		backup: { not: 'moved into crema.maintenance.v2 at load' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.beans.sync.v1',
		what: "the bean sync's bookkeeping; the old home of the sync settings",
		backup: { not: 'sync bookkeeping; its settings moved into crema.visualizer.sync.v1' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.visualizer.baristaPending.v1',
		what: 'Visualizer barista edits before crema.visualizer.pendingEdits.v1',
		backup: { not: 'moved into crema.visualizer.pendingEdits.v1' },
		restore: null,
		reset: 'removed',
		health: false
	},

	// ── localStorage: this device's state ────────────────────────────────────
	{
		kind: 'localStorage',
		name: 'crema.profiles.activeId.v1',
		what: 'the active profile',
		backup: { not: DEVICE_LOCAL },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.profiles.activeRecipeId.v1',
		what: 'the active recipe',
		backup: { not: DEVICE_LOCAL },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.beans.activeBeanId.v1',
		what: 'the active bag',
		backup: { not: DEVICE_LOCAL },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.grinders.activeId.v1',
		what: 'the active grinder',
		backup: { not: DEVICE_LOCAL },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.beans.firstUploads.v1',
		what: "bags' first Visualizer uploads, a local receipt",
		backup: { not: 'a local receipt, never copied into a portable backup' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.brew.grind.v1',
		what: "Brew's grind for the next shot",
		backup: { not: 'per-device session state' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.brewlog.lastMethod.v1',
		what: 'the last method logged',
		backup: { not: DEVICE_LOCAL },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.brewlog.methodOffers.v1',
		what: 'which method offers were shown',
		backup: { not: DEVICE_LOCAL },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.recipes.migrationNotice.v1',
		what: "the recipe move's one-time notice",
		backup: { not: 'a one-time notice' },
		restore: null,
		reset: 'removed',
		health: true
	},
	{
		kind: 'localStorage',
		name: 'crema.captures.keep.v1',
		what: 'how many raw captures this device keeps (#311)',
		backup: { not: 'device-local, like the captures' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.country.v1',
		what: 'the detected country, cached',
		backup: { not: 'a cache' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.ble.lastDevices.v1',
		what: 'the last-connected Bluetooth devices',
		backup: { not: "the browser's Bluetooth ids are per origin and profile" },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.ble.doseScaleFill.v1',
		what: '"Fill Brew\'s dose" (#666)',
		backup: { not: DEVICE_LOCAL },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.ble.doseCupTare.v1',
		what: '"Tare a dosing cup" (#1526)',
		backup: { not: DEVICE_LOCAL },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.ble.doseAvoidAuto.v1',
		what: '"Avoid Auto when dosing"',
		backup: { not: DEVICE_LOCAL },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.grinder.links.v1',
		what: 'which grinder record a connected grinder is',
		backup: { not: "keyed by the browser's Bluetooth id" },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.scaleButtons.nudged',
		what: 'scale models already told about their buttons',
		backup: { not: DEVICE_LOCAL },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.firmware.flashMarker.v2',
		what: 'a firmware flash awaiting its check',
		backup: { not: 'about the machine this device flashed' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.hotWater',
		what: "the hot-water dose's downgrade marker",
		backup: { not: 'a device-local copy of what the settings carry' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.saver.appearance.v1',
		what: "the screensaver's look, weather place and headline feeds",
		// The headlines only, in the settings line (#1368); the rest is device-local (D1).
		backup: { sections: ['settings'] },
		restore: null,
		reset: 'removed',
		health: true
	},
	{
		kind: 'localStorage',
		name: 'crema.saver.weather.v1',
		what: "the screensaver's last weather reading (#1368)",
		backup: { not: "device-local, with the place's rounded position (D4)" },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.saver.headlines.v1',
		what: "the screensaver's last headlines (#1368)",
		backup: { not: 'read again from their feeds' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.mqtt.v1',
		what: 'the home automation settings',
		// A web backup's own part of the settings line; the password isn't in it (#1296).
		backup: { sections: ['settings'] },
		restore: null,
		reset: 'removed',
		health: true
	},
	{
		kind: 'localStorage',
		name: 'crema.mqtt.remembered.v1',
		what: 'the MQTT broker password, wrapped',
		backup: { not: 'a credential' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.steam-calibration.v1',
		what: 'the steam calibration and recorded stops (#848)',
		backup: { not: 'device-local: no backup carries it' },
		restore: null,
		reset: 'removed',
		health: true
	},
	{
		kind: 'localStorage',
		name: 'crema.milk-stop.v1',
		what: 'whether a milk probe may stop steam (#857)',
		backup: { not: "device-local, like the probe's pairing" },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.saw-model.v1',
		what: "the core's learned SAW drip model",
		backup: { not: 'a learned model' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.warmup-model.v1',
		what: "the core's learned warm-ups (#671)",
		backup: { not: 'device-local: the backup never carries it' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.milk-lead.v1',
		what: "the milk thermometers' learned leads (#854)",
		backup: { not: "keyed by the browser's thermometer ids" },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.cup.v1',
		what: 'this cup, until it ends (#662)',
		backup: { not: 'device-local: the backup never carries it' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.storage.gettingFullSeen',
		what: 'the storage-getting-full notice, seen',
		backup: { not: DEVICE_LOCAL },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.backup.last.v1',
		what: 'when this device last made a backup',
		backup: { not: "this device's own reminder" },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.backup.reminderDismissed.v1',
		what: 'the backup reminder, dismissed',
		backup: { not: "this device's own reminder" },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.stolenSerials.v1',
		what: "Decent's stolen-serial list, cached",
		backup: { not: 'a cache' },
		restore: null,
		reset: 'removed',
		health: false
	},

	// ── localStorage: the history's and the restore's bookkeeping ────────────
	{
		kind: 'localStorage',
		name: 'crema.history.store',
		what: "the history store's marker: the rows moved to crema-history",
		backup: { not: "about this device's store" },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.history.pending',
		what: "the pending journal: new shots the store couldn't take yet",
		// Possible gap, not verified: they merge into the store at the next
		// boot. Whether a backup made before that carries them depends on the
		// history source's walk, not on this key.
		backup: { not: 'rows waiting for the store' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.history.archiveTombstone:',
		prefix: true,
		what: 'curve-archive deletes still owed, one key per shot',
		backup: { not: "about this device's curve archive" },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.history.archiveCheck',
		what: "the curve archive's check, in progress",
		backup: { not: "about this device's curve archive" },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.history.archiveCheckedOn',
		what: "the curve archive's last check",
		backup: { not: "about this device's curve archive" },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.history.sqlite',
		what: "the SQLite history's marker",
		backup: { not: "about this device's store" },
		restore: null,
		reset: 'removedUnlessSqliteStays',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.history.sqlite.pending.',
		prefix: true,
		what: "the SQLite history's pending journal, one key per shot",
		// Possible gap, not verified: as crema.history.pending.
		backup: { not: 'rows waiting for the store' },
		restore: null,
		reset: 'removedUnlessSqliteStays',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.history.sqlite.edit.',
		prefix: true,
		what: 'edits of stored shots waiting for the SQLite history, one key per shot',
		backup: { not: 'edits waiting for the store' },
		restore: null,
		reset: 'removedUnlessSqliteStays',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.restore.pending',
		what: "a restore's marker and the deletes it owes",
		backup: { not: "about this device's restore" },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		// Written by v0.11.0 to v0.13.0 only, not as a `crema.` key.
		name: 'crema-frozen-shots',
		what: 'shots an older build finished during a restore',
		// Possible gap, not verified: as crema.history.pending.
		backup: { not: 'rows waiting for the store: the next start commits them' },
		restore: null,
		// Removed by name: the `crema.` sweep doesn't reach it.
		reset: 'removed',
		health: false
	},

	// ── localStorage: accounts and the services' queues ──────────────────────
	{
		kind: 'localStorage',
		name: 'crema.decent.v1',
		what: 'the Decent account, its token wrapped',
		backup: { not: 'a credential' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.visualizer.tokens.v1',
		what: 'the Visualizer OAuth tokens, wrapped',
		backup: { not: 'a credential' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.secretBox.keyed.v1',
		what: 'the secret box has a key',
		backup: { not: "about this device's key, which never leaves it" },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.visualizer.uploadQueue.v1',
		what: 'the Visualizer upload queue',
		backup: { not: "this device's uploads" },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.visualizer.uploadMarks.v1',
		what: 'Visualizer upload marks',
		backup: { not: "this device's uploads" },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.visualizer.rowFailures.v1',
		what: 'Visualizer rows that keep failing',
		backup: { not: "this device's uploads" },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.visualizer.pace.v1',
		what: "the Visualizer requests' pace",
		backup: { not: "this device's uploads" },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'localStorage',
		name: 'crema.visualizer.pendingEdits.v1',
		what: 'shot edits waiting to reach Visualizer',
		backup: { not: "this device's uploads" },
		restore: null,
		reset: 'removed',
		health: false
	},

	// ── sessionStorage ───────────────────────────────────────────────────────
	{
		kind: 'sessionStorage',
		name: 'crema.viewMemory.v1',
		what: 'where each view was left',
		backup: { not: 'this tab only' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'sessionStorage',
		name: 'crema.drive.token.v1',
		what: 'the Google Drive session token',
		backup: { not: 'a credential' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'sessionStorage',
		name: 'crema.mqtt.session.v1',
		what: 'the MQTT broker password for this tab',
		backup: { not: 'a credential' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'sessionStorage',
		name: 'crema.visualizer.oauth.pkce.v1',
		what: "the Visualizer OAuth handshake's verifier",
		backup: { not: 'a credential' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'sessionStorage',
		name: 'crema.visualizer.oauth.state.v1',
		what: "the Visualizer OAuth handshake's state",
		backup: { not: 'a credential' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'sessionStorage',
		name: 'crema.visualizer.oauth.return.v1',
		what: 'where the Visualizer OAuth handshake returns to',
		backup: { not: 'this tab only' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'sessionStorage',
		name: 'crema.visualizer.oauth.just-connected.v1',
		what: 'Visualizer just connected',
		backup: { not: 'this tab only' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'sessionStorage',
		name: 'crema.recipesReload.v1',
		what: 'that Crema reloaded by itself for recipes, so it does so once',
		backup: { not: 'this tab only' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'sessionStorage',
		// Not a `crema.` key, so the reset's sweep leaves it.
		name: 'crema-reset-report',
		what: "a factory reset's report, for after the reload",
		backup: { not: 'this tab only' },
		restore: null,
		reset: { kept: 'written after the wipe for the notice after the reload, which removes it' },
		health: false
	},

	// ── IndexedDB, in the order the reset deletes them ───────────────────────
	{
		kind: 'indexedDB',
		name: 'crema-captures',
		what: 'per-shot raw captures (#311)',
		backup: { not: 'device-local: not in backups' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'indexedDB',
		name: 'crema-history-series',
		what: "the legacy backend's shot curves",
		backup: { sections: ['shots'] },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'indexedDB',
		name: 'crema-bean-images',
		what: 'bean bag photos',
		backup: { sections: ['photos'] },
		// The plan gets the photos held (`photos`, `beansMissingPhoto`), not a health.
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'indexedDB',
		name: 'crema-keys',
		what: "the secret box's key",
		backup: { not: 'the key never leaves this device' },
		restore: null,
		reset: 'removed',
		health: false
	},
	{
		kind: 'indexedDB',
		name: 'crema-history',
		what: 'the history: rows and their details (P3w)',
		backup: { sections: ['shots'] },
		// The history source's `rowsHealth()`, whichever backend holds the rows.
		restore: { health: 'shots', from: 'historyRows' },
		reset: 'removed',
		health: false
	},
	{
		kind: 'indexedDB',
		name: 'crema-saver',
		what: "the screensaver folder's handle",
		backup: { not: 'device-local, never in a backup (D1)' },
		restore: null,
		reset: 'removed',
		health: false
	},

	// ── Origin private files, in the order the reset removes them ────────────
	{
		kind: 'privateFile',
		name: 'crema-history-snapshot',
		what: "the history's daily rows snapshots",
		backup: { not: "a copy of this device's rows, for its own recovery" },
		restore: null,
		reset: 'removed',
		health: false,
		resetStep: 'first'
	},
	{
		kind: 'privateFile',
		name: 'crema-history-curves',
		what: 'the curve archive: every curve a second time (#420)',
		backup: { not: "a copy of this device's curves, for its own recovery" },
		restore: null,
		reset: 'removed',
		health: false,
		resetStep: 'afterArchiveWrites'
	},
	{
		kind: 'privateFile',
		name: 'crema-recipe-capture.v1.json',
		what: "the local recipe capture's journal (#1033 D)",
		// A backup waits while a capture is pending, rather than carry it.
		backup: { not: 'a capture in flight' },
		restore: null,
		reset: 'removed',
		health: false,
		resetStep: 'afterSaverWrites'
	},
	{
		kind: 'privateFile',
		name: 'crema-recipe-inbox.v1.json',
		what: "the local recipe capture's inbox (#1033 D)",
		backup: { not: 'a capture in flight' },
		restore: null,
		reset: 'removed',
		health: false,
		resetStep: 'afterSaverWrites'
	},
	{
		kind: 'privateFile',
		name: 'crema-recipe-refused.v1.json',
		what: "the local recipe capture's refused entries",
		backup: { not: 'a capture in flight' },
		restore: null,
		reset: 'removed',
		health: false,
		resetStep: 'afterSaverWrites'
	},
	{
		kind: 'privateFile',
		name: 'crema-saver',
		what: "the screensaver's copied photos and decode cache (#841)",
		backup: { not: 'device-local, never in a backup (D1)' },
		restore: null,
		reset: 'removed',
		health: false,
		resetStep: 'afterSaverWrites'
	},
	{
		kind: 'privateFile',
		name: '.crema-history-index',
		what: "the SQLite history's crema-index pool (stage 1)",
		backup: { not: 'an index of the rows crema-history holds' },
		restore: null,
		reset: 'removed',
		health: false,
		resetStep: 'sqlite'
	},
	{
		kind: 'privateFile',
		name: '.crema-history-db',
		what: "the SQLite history's crema-db pool (stage 2)",
		backup: { sections: ['shots', 'runs'] },
		restore: null,
		reset: 'removed',
		health: false,
		resetStep: 'sqlite'
	},
	{
		kind: 'privateFile',
		name: '.crema-history-',
		prefix: true,
		what: "every other SQLite history entry: the pools' repair generations",
		backup: { not: 'repair generations of the pools' },
		restore: null,
		reset: 'removed',
		health: false,
		resetStep: 'sqlite'
	},
	{
		kind: 'privateFile',
		name: '.crema-history-at-',
		prefix: true,
		what: 'the names that say which folder and file is the SQLite history (#1343)',
		backup: { not: "about this device's store" },
		restore: null,
		reset: 'removed',
		health: false,
		resetStep: 'sqliteLast'
	},
	{
		kind: 'privateFile',
		name: '.crema-history-done.json',
		what: "the SQLite history's done-record (M8)",
		backup: { not: "about this device's store" },
		restore: null,
		reset: 'removed',
		health: false,
		resetStep: 'sqliteLast'
	},
	{
		kind: 'privateFile',
		name: 'crema-backup-tmp-',
		prefix: true,
		what: 'temporary backup files, while a backup is built',
		backup: { not: 'a backup being built' },
		restore: null,
		reset: 'removed',
		health: false,
		resetStep: 'tempFiles'
	}
];

/** Every backup section some store fills, in the order the registry first names them. */
export function backupSections(stores: readonly StoreEntry[] = STORES): BackupSection[] {
	const out: BackupSection[] = [];
	for (const s of stores) {
		if (!('sections' in s.backup)) continue;
		for (const section of s.backup.sections) if (!out.includes(section)) out.push(section);
	}
	return out;
}

/** One line of the restore plan's health list. */
export interface RestoreHealthLine {
	readonly store: RestoreHealthStore;
	readonly from: RestoreRule['from'];
	/** The key or database whose health it is. */
	readonly name: string;
}

/**
 * The restore plan's health list: the {@link RESTORE_HEALTH_STORES} in order,
 * and within one store its entries in registry order.
 */
export function restoreHealthLines(stores: readonly StoreEntry[] = STORES): RestoreHealthLine[] {
	const out: RestoreHealthLine[] = [];
	for (const store of RESTORE_HEALTH_STORES) {
		for (const s of stores) {
			if (s.restore?.health === store) out.push({ store, from: s.restore.from, name: s.name });
		}
	}
	return out;
}

/** The IndexedDB databases a factory reset deletes, in its order. */
export function resetDatabases(stores: readonly StoreEntry[] = STORES): string[] {
	return stores.filter((s) => s.kind === 'indexedDB' && s.reset === 'removed').map((s) => s.name);
}

/** Whether `key` is `s`'s, or one of its keys when `s` is a prefix. */
export function namedBy(s: StoreEntry, key: string): boolean {
	return s.prefix ? key.startsWith(s.name) : key === s.name;
}

/**
 * The web-storage keys of `kind` a factory reset removes by name: the ones
 * outside its `crema.` sweep.
 */
export function resetKeysOutsideSweep(
	kind: StorageEntry['kind'],
	sweepPrefix: string,
	stores: readonly StoreEntry[] = STORES
): string[] {
	return stores
		.filter((s) => s.kind === kind && s.reset === 'removed' && !s.prefix && !s.name.startsWith(sweepPrefix))
		.map((s) => s.name);
}

/** Whether a factory reset keeps `key` while a SQLite history file stays (S10). */
export function keptWhileSqliteStays(key: string, stores: readonly StoreEntry[] = STORES): boolean {
	return stores.some((s) => s.reset === 'removedUnlessSqliteStays' && namedBy(s, key));
}

/** The named private files a factory reset removes at `step`, in its order (prefixes apart). */
export function resetFiles(step: FileResetStep, stores: readonly StoreEntry[] = STORES): string[] {
	return stores
		.filter((s): s is FileEntry => s.kind === 'privateFile' && s.resetStep === step && s.reset === 'removed' && !s.prefix)
		.map((s) => s.name);
}
