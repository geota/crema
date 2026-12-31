/**
 * The backup's "nothing to back up" check against the store registry: a device
 * holding only one section's data backs up, for every section the check
 * counts, and a fresh install has nothing to back up.
 */
import { beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { blankBean, blankRoaster, getBeanStore } from '#lib/bean/index.js';
import { ContainerShape } from '#lib/bean/container.js';
import { getHistoryStore, type StoredShot } from '#lib/history/index.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { blankProfile } from '#lib/profiles/model.js';
import { getSettingsStore } from '#lib/settings/index.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { getCustomMethodStore } from '#lib/brew/custom-methods.svelte.js';
import { getMaintenanceStore, maintenanceIsFresh } from '#lib/maintenance/index.js';
import { updateSyncConfig, visualizerSyncPrefs } from '#lib/visualizer/sync-config.js';
import { deletedShots, recordDeletedShots, resetDeletedShotsForTest } from '#lib/history/deleted-shots.js';
import {
	flowCalibrationForBackup,
	flowCalibrationRowCount,
	resetFlowCalibrationStoreForTest
} from '#lib/state/flow-calibration-store.js';
import { BrewMethodStyle } from '#lib/core/crema-core.js';
import { backupHolds, buildBackupJsonl, nothingToBackUp, type HeldForBackup } from '#lib/backup/index.js';
import { backupSections, type BackupSection } from './registry';

beforeAll(async () => {
	await initTestWasm();
});

function resetAll(): void {
	getBeanStore().clearAll();
	getHistoryStore().clearAllShots();
	getProfileStore().clearAllCustom();
	getProfileStore().restoreMeta([], []);
	getSettingsStore().reset();
	getRecipeStore().applyBackup([], null, true);
	getCustomMethodStore().applyBackup([], true);
	getMaintenanceStore().replaceAll({});
	localStorage.clear();
	resetDeletedShotsForTest();
	resetFlowCalibrationStoreForTest();
}

function shot(id: string): StoredShot {
	return {
		formatVersion: 3,
		id,
		completedAt: 1_700_000_000_000,
		profileName: 'Placeholder profile',
		profile: null,
		stopReason: null,
		metadata: {
			dose: 18,
			yieldOut: 36,
			beans: null,
			grinderSetting: null,
			notes: '',
			rating: null,
			tds: null,
			extractionYield: null
		},
		record: { duration: 30_000, samples: [] },
		bean: null
	} as StoredShot;
}

/**
 * How to put one section's data, and nothing else, on the device; and whether
 * the check counts it. `seed: null` where the section can't be seeded alone
 * here: the check's own rule is tested below for those.
 */
const SECTIONS: Record<BackupSection, { counted: boolean; seed: (() => void) | null; seeded?: () => boolean }> = {
	profiles: {
		counted: true,
		seed: () => getProfileStore().save({ ...blankProfile(), name: 'Placeholder profile' })
	},
	profileMeta: {
		counted: true,
		seed: () => void getProfileStore().restoreMeta([], ['builtin:placeholder'])
	},
	beans: {
		counted: true,
		seed: () => getBeanStore().bulkAdd([{ ...blankBean('bean:placeholder'), name: 'Placeholder bag' }], [])
	},
	roasters: {
		counted: true,
		seed: () => getBeanStore().bulkAdd([], [blankRoaster('Placeholder Roaster', 'roaster:placeholder')])
	},
	grinders: {
		counted: true,
		seed: () => void getBeanStore().addGrinder('Placeholder grinder')
	},
	containers: {
		counted: true,
		seed: () => void getBeanStore().addContainer({ name: 'Placeholder jug', emptyG: 226, shape: ContainerShape.Jug })
	},
	recipes: {
		counted: true,
		seed: () => {
			const recipes = getRecipeStore();
			recipes.saveEdit(recipes.duplicate('builtin:hoffmann-ultimate-v60')!);
		}
	},
	recipeMeta: {
		counted: true,
		seed: () => getRecipeStore().hide('builtin:kasuya-4-6')
	},
	customMethods: {
		counted: true,
		seed: () =>
			void getCustomMethodStore().create({
				style: BrewMethodStyle.Percolation,
				icon: null,
				seedDoseG: null,
				seedWaterG: null,
				seedTempC: null,
				label: 'Placeholder brewer'
			})
	},
	settings: {
		counted: true,
		// A web extra: the settings' reset (between tests) takes it back.
		seed: () => getSettingsStore().set('density', 'compact')
	},
	shots: {
		counted: true,
		seed: () => getHistoryStore().insertPulled(shot('shot:placeholder'))
	},
	// SQLite history only: the check's rule is tested below.
	runs: { counted: true, seed: null },
	maintenance: {
		counted: true,
		seed: () => getMaintenanceStore().addCountedMl(5_000),
		seeded: () => (getMaintenanceStore().current.totalLitres ?? 0) > 0
	},
	visualizerPrefs: {
		counted: true,
		// Notes are off by default.
		seed: () => void updateSyncConfig({ includeNotes: true }),
		seeded: () => visualizerSyncPrefs().includeNotes === true
	},
	flowCalibration: {
		counted: true,
		seed: () =>
			localStorage.setItem(
				'crema.flow-calibration.v1',
				JSON.stringify({ machines: { '1790': { rows: [{ shotId: 'shot:placeholder' }], nextSeq: 1, checks: {} } } })
			),
		seeded: () => flowCalibrationForBackup() != null
	},
	deletedShots: {
		counted: true,
		seed: () => recordDeletedShots([{ completedAt: 1_700_000_000_500, beanName: 'Placeholder bag' }], 1),
		seeded: () => deletedShots().length > 0
	},
	// A photo is a bag's: the bag counts.
	photos: { counted: false, seed: null }
};

/** Nothing held, as the check reads it. */
const NOTHING: HeldForBackup = {
	customProfiles: [],
	beans: [],
	roasters: [],
	grinders: () => [],
	containers: () => [],
	shots: 0,
	runs: undefined,
	recipes: [],
	customMethods: [],
	profileMeta: { pinned: [], hiddenBuiltins: [] },
	recipeMeta: { defaults: {}, hiddenBuiltins: [], builtinPins: {} },
	settings: () => getSettingsStore().current,
	mqtt: () => null,
	headlines: () => null,
	maintenance: () => getMaintenanceStore().current,
	visualizerPrefs: visualizerSyncPrefs,
	flowCalibrationRows: () => 0,
	deletedShots: () => []
};

describe('nothing to back up, section by section', () => {
	beforeEach(resetAll);

	it('a fresh device has nothing to back up', async () => {
		expect(nothingToBackUp(NOTHING)).toBe(true);
		expect(await buildBackupJsonl()).toBeNull();
	});

	for (const section of backupSections()) {
		const { counted, seed, seeded } = SECTIONS[section];
		if (!seed) continue;
		it(`a device with only ${section} ${counted ? 'backs up' : 'has nothing to back up'}`, async () => {
			seed();
			if (seeded) expect(seeded(), `${section} seeded`).toBe(true);
			const built = await buildBackupJsonl();
			if (counted) expect(built, section).not.toBeNull();
			else expect(built, section).toBeNull();
		});
	}

	it('runs count on their own', () => {
		expect(backupHolds('runs', { ...NOTHING, runs: ['placeholder-run'] })).toBe(true);
		expect(nothingToBackUp({ ...NOTHING, runs: ['placeholder-run'] })).toBe(false);
		expect(nothingToBackUp({ ...NOTHING, runs: [] })).toBe(true);
	});

	it('maintenance counts once it differs from a fresh install', () => {
		const store = getMaintenanceStore();
		expect(maintenanceIsFresh(store.current)).toBe(true);
		expect(backupHolds('maintenance', NOTHING)).toBe(false);
		// A task marked done moves one stamp off the fresh install's moment.
		const stamps = { ...store.current, cleanAtMs: store.current.cleanAtMs - 60_000 };
		expect(backupHolds('maintenance', { ...NOTHING, maintenance: () => stamps })).toBe(true);
		store.setCleanInterval(24);
		expect(backupHolds('maintenance', NOTHING)).toBe(true);
	});

	it('the Visualizer preferences count once they differ from the defaults', () => {
		updateSyncConfig({ autoUpload: true, includeNotes: false });
		expect(backupHolds('visualizerPrefs', NOTHING)).toBe(false);
		updateSyncConfig({ privacy: 'private' });
		expect(backupHolds('visualizerPrefs', NOTHING)).toBe(true);
	});

	it('the flow ledger and the deleted shots count once they have entries', () => {
		expect(backupHolds('flowCalibration', { ...NOTHING, flowCalibrationRows: () => 1 })).toBe(true);
		expect(backupHolds('deletedShots', { ...NOTHING, deletedShots: () => [{}] })).toBe(true);
		localStorage.setItem(
			'crema.flow-calibration.v1',
			JSON.stringify({ machines: { '1790': { rows: [], nextSeq: 1, checks: {} } } })
		);
		expect(nothingToBackUp({ ...NOTHING, flowCalibrationRows: flowCalibrationRowCount })).toBe(true);
	});

	it('no section the check counts goes uncounted, and none it skips is counted', () => {
		for (const section of backupSections()) {
			expect(backupHolds(section, NOTHING), section).toBe(false);
		}
		expect(
			backupSections()
				.filter((s) => !SECTIONS[s].counted)
				.sort()
		).toEqual(['photos']);
	});
});
