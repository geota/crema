/**
 * #614: the old Visualizer `autoSync` switch gated nothing and is gone. A
 * config saved before still carries it: it reads without it, and the prefs a
 * backup carries no longer name it.
 */
import { beforeEach, describe, expect, it } from 'vitest';
import { readSyncConfig, visualizerSyncPrefs } from './sync-config';

beforeEach(() => localStorage.clear());

describe('the retired autoSync', () => {
	it('an old saved config drops it and keeps everything else', () => {
		localStorage.setItem(
			'crema.visualizer.sync.v1',
			JSON.stringify({ autoSync: false, autoUpload: false, privacy: 'private' })
		);
		const c = readSyncConfig();
		expect('autoSync' in c).toBe(false);
		expect(c.autoUpload).toBe(false);
		expect(c.privacy).toBe('private');
	});

	it('a backup no longer carries it', () => {
		expect('autoSync' in visualizerSyncPrefs()).toBe(false);
	});
});
