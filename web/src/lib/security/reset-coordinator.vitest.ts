import { beforeEach, describe, expect, it, vi } from 'vitest';
import { IDBFactory } from 'fake-indexeddb';
import {
	RESET_REPORT_KEY,
	cremaWritesFrozen,
	freezeCremaWrites,
	resetCoordinatorForTest,
	resetReportMessage,
	stashResetReport,
	takeResetReport,
	wipeAndReport
} from './reset-coordinator';

/**
 * Final review 05 N-3 + 06 #12: while a factory reset runs, the page
 * may not write Crema data back.
 */

class FakeStorageProto {
	data = new Map<string, string>();
	setItem(key: string, value: string): void {
		this.data.set(key, value);
	}
}

beforeEach(() => {
	resetCoordinatorForTest();
	sessionStorage.clear();
});

describe('freezeCremaWrites', () => {
	it('drops crema.* storage writes and refuses crema-* databases, nothing else', async () => {
		const proto = new FakeStorageProto();
		const idb = new IDBFactory();
		proto.setItem('crema.settings.v1', 'before');

		freezeCremaWrites({ storageProto: proto, indexedDB: idb });
		freezeCremaWrites({ storageProto: proto, indexedDB: idb }); // idempotent

		proto.setItem('crema.settings.v1', 'after');
		proto.setItem('other.app', 'kept');
		expect(proto.data.get('crema.settings.v1')).toBe('before');
		expect(proto.data.get('other.app')).toBe('kept');
		expect(() => idb.open('crema-captures', 1)).toThrow(/resetting/);
		const other = idb.open('unrelated', 1);
		await new Promise<void>((resolve) => {
			other.onsuccess = () => {
				other.result.close();
				resolve();
			};
		});
		// A delete still works: the wipe itself runs after the freeze.
		expect(idb.deleteDatabase('crema-captures')).toBeDefined();
		expect(cremaWritesFrozen()).toBe(true);
	});
});

describe('reset report', () => {
	it('survives the reload once and names what to do', () => {
		expect(takeResetReport()).toBeNull();
		stashResetReport({ databasesFailed: ['crema-captures'], revokeFailures: 0 });
		const report = takeResetReport();
		expect(report).toEqual({ databasesFailed: ['crema-captures'], revokeFailures: 0 });
		expect(sessionStorage.getItem(RESET_REPORT_KEY)).toBeNull();
		expect(resetReportMessage(report!)).toMatch(/another tab/);
		expect(resetReportMessage({ databasesFailed: [], revokeFailures: 1 })).toMatch(/revoke/);
		expect(resetReportMessage({ databasesFailed: [], revokeFailures: 0 })).toBeNull();
	});

	it('keeps what the wipe returns', async () => {
		await wipeAndReport(async () => ({ databasesFailed: ['crema-captures'], revokeFailures: 1, databasesDeleted: [] }));
		expect(takeResetReport()).toEqual({ databasesFailed: ['crema-captures'], revokeFailures: 1 });
	});

	it('a wipe that throws is told after the reload, not passed off as done (#428)', async () => {
		const logged = vi.spyOn(console, 'error').mockImplementation(() => {});
		await expect(
			wipeAndReport(async () => {
				throw new Error('quota');
			})
		).resolves.toBeUndefined();
		expect(logged).toHaveBeenCalled();
		logged.mockRestore();
		const report = takeResetReport();
		expect(report).toEqual({ databasesFailed: [], revokeFailures: 0, failed: true });
		expect(resetReportMessage(report!)).toMatch(/stopped before it finished/);
		// Failed outranks the other notices, and only `true` counts.
		expect(resetReportMessage({ databasesFailed: ['crema-captures'], revokeFailures: 1, failed: true })).toMatch(
			/stopped/
		);
		sessionStorage.setItem(RESET_REPORT_KEY, '{"databasesFailed":[],"revokeFailures":0,"failed":"yes"}');
		expect(takeResetReport()).toEqual({ databasesFailed: [], revokeFailures: 0 });
	});
});

// Last on purpose: freezes the real globals (this file's own jsdom).
describe('freeze on the real stores', () => {
	it('a store write after the freeze leaves no trace and a database open fails', async () => {
		const realIdb = (globalThis as { indexedDB?: IDBFactory }).indexedDB;
		const idb = new IDBFactory();
		(globalThis as { indexedDB?: IDBFactory }).indexedDB = idb;
		try {
			localStorage.clear();
			freezeCremaWrites({ indexedDB: idb });
			const { getSettingsStore } = await import('#lib/settings/index.js');
			getSettingsStore().set('density', 'compact' as never);
			expect(Object.keys({ ...localStorage }).filter((k) => k.startsWith('crema.'))).toEqual([]);
			stashResetReport({ databasesFailed: [], revokeFailures: 0 });
			expect(sessionStorage.getItem(RESET_REPORT_KEY)).not.toBeNull();
			const { getCaptureStore } = await import('#lib/capture/store.js');
			await expect(getCaptureStore().put('shot-1', [])).rejects.toBeDefined();
			expect((await idb.databases()).map((d) => d.name)).toEqual([]);
		} finally {
			(globalThis as { indexedDB?: IDBFactory }).indexedDB = realIdb;
		}
	});
});
