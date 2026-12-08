/**
 * #704: the `.crema.zip` member names come from the core. Backups already
 * written hold these names, so they are pinned here as well as in the core.
 */
import { describe, expect, it } from 'vitest';
import { archiveLayout, photoBeanId, photoMember } from './layout';

describe('the .crema.zip layout', () => {
	it('is the core’s member names', () => {
		expect(archiveLayout()).toEqual({
			libraryJsonlMember: 'crema.jsonl',
			backupJsonlMember: 'backup.jsonl',
			imagesDir: 'images/',
			photoHeadBytes: 16
		});
	});

	it('names a bag photo images/<bean id>, and reads the id back', () => {
		expect(photoMember('bean-1')).toBe('images/bean-1');
		expect(photoBeanId('images/bean-1')).toBe('bean-1');
		expect(photoBeanId('backup.jsonl')).toBeNull();
	});
});
