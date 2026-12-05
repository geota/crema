/**
 * "Duplicate roaster" (#635) is the core's copy on web, as on Android: the
 * first free "(copy)" name, a new id, no merge link or Visualizer id.
 */
import { beforeAll, describe, expect, it } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { blankRoaster, duplicateRoaster } from './model';

beforeAll(async () => {
	await initTestWasm();
});

describe('duplicateRoaster (#635)', () => {
	it('names the first free copy and drops the links', () => {
		const src = {
			...blankRoaster('Sey', 'roaster:a'),
			canonicalRoasterId: 'roaster:b',
			visualizerId: 'vis-1',
			catalogueRoasterId: 'cat-1',
			city: 'Brooklyn'
		};
		const copy = duplicateRoaster(src, ['Sey', 'Sey (copy)'], 'roaster:copy', 5000);
		expect(copy).toMatchObject({
			id: 'roaster:copy',
			name: 'Sey (copy 2)',
			canonicalRoasterId: null,
			visualizerId: null,
			catalogueRoasterId: 'cat-1',
			city: 'Brooklyn',
			createdAt: 5000,
			updatedAt: 5000
		});
	});
});
