import { describe, expect, it } from 'vitest';
import { prepareBackup, readRecords } from './engine';

// #668: a backup's container lines are read past until this shell has a
// container store (#670), never refused as an unknown record.
describe('container lines in a backup', () => {
	it('are read past, and the other records still read', async () => {
		const jsonl = [
			JSON.stringify({ kind: 'crema-backup/v1', createdAt: 1, profileCount: 0, beanCount: 0, roasterCount: 0, shotCount: 0, containerCount: 1 }),
			JSON.stringify({ kind: 'container', id: 'container:a', name: 'Jug', emptyG: 226, shape: 'jug', createdAt: 1, updatedAt: 1 }),
			JSON.stringify({ kind: 'grinder', id: 'grinder:a', name: 'Niche', updatedAt: 1 })
		].join('\n');
		const records = await readRecords(prepareBackup(jsonl, 'b'));
		expect(records.grinders).toHaveLength(1);
	});
});
