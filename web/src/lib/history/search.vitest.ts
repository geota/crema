/**
 * History search + "same coffee" grouping (dye2 audit #8, #9): the text
 * search (the core's rule, #644) reaches the bean, roaster, grinder and
 * people fields and the effective tags, and every bag of one coffee shares a key.
 */
import { describe, expect, it } from 'vitest';
import type { StoredShot } from './model';
import { coffeeKey, historySearch, recentNames, shotCoffee } from './search';

function shot(over: Partial<StoredShot> = {}): StoredShot {
	return {
		formatVersion: 3,
		id: over.id ?? 'shot:1',
		completedAt: 1_700_000_000_000,
		profileName: 'Adaptive v3',
		metadata: {},
		record: { duration: 27_000, samples: [] },
		...over
	};
}

describe('historySearch (the core rule, #644)', () => {
	const s = shot({
		bean: { beanId: 'b1', name: 'Café Kenya AA', roasterName: 'Sey', grinder: 'Niche Zero' },
		grinderModel: 'EG-1',
		metadata: { barista: 'Ana', drinker: 'Bengt', notes: 'syrupy' }
	});
	const tagged = shot({ id: 'shot:2', bean: { beanId: 'b2', name: 'Other' }, tags: ['Dial-in'] });
	const live = { beans: [{ beanId: 'b1', name: 'Café Kenya AA', roaster: 'Sey', tags: ['Floral'] }], methods: [] } as never;
	const hits = (text: string) => {
		const m = historySearch([s, tagged], text, live);
		return m === null ? null : [...m];
	};

	it('matches the bag, roaster, grinders and people, folding case and accents', () => {
		expect(hits('cafe')).toEqual(['shot:1']);
		expect(hits('SEY')).toEqual(['shot:1']);
		expect(hits('niche')).toEqual(['shot:1']);
		expect(hits('eg-1')).toEqual(['shot:1']);
		expect(hits('ana')).toEqual(['shot:1']);
		expect(hits(' bengt ')).toEqual(['shot:1']);
		expect(hits('syrup')).toEqual(['shot:1']);
		expect(hits('ethiopia')).toEqual([]);
	});

	it('under 3 characters is no search', () => {
		expect(hits('ca')).toBeNull();
		expect(hits('')).toBeNull();
	});

	it('reaches the effective tags: the row\'s own, else its live bag\'s', () => {
		expect(hits('dial')).toEqual(['shot:2']);
		expect(hits('floral')).toEqual(['shot:1']);
	});

	it('matches the legacy flat bean label on rows without a snapshot', () => {
		const legacy = shot({ id: 'shot:3', metadata: { beans: 'Onyx · Geometry' } });
		expect([...(historySearch([legacy], 'geometry', live) ?? [])]).toEqual(['shot:3']);
	});
});

describe('coffeeKey', () => {
	it('folds case and whitespace and keeps roasters apart', () => {
		expect(coffeeKey('  Kenya   AA ', 'Sey')).toBe(coffeeKey('kenya aa', ' sey'));
		expect(coffeeKey('Kenya AA', 'Sey')).not.toBe(coffeeKey('Kenya AA', 'Onyx'));
		expect(coffeeKey('', 'Sey')).toBeNull();
	});
});

describe('shotCoffee', () => {
	const none = () => null;

	it('groups two bags of one coffee under one key', () => {
		const a = shot({ id: 'a', bean: { beanId: 'bag-1', name: 'Kenya AA', roasterName: 'Sey' } });
		const b = shot({ id: 'b', bean: { beanId: 'bag-2', name: 'kenya aa', roasterName: 'SEY' } });
		expect(shotCoffee(a, none)?.key).toBe(shotCoffee(b, none)?.key);
	});

	it('prefers the live bag, so a renamed bag keeps its older shots', () => {
		const old = shot({ bean: { beanId: 'bag-1', name: 'Kenia', roasterName: 'Sey' } });
		const live = (id: string) => (id === 'bag-1' ? { name: 'Kenya AA', roaster: 'Sey' } : null);
		expect(shotCoffee(old, live)).toEqual({ key: 'sey|kenya aa', name: 'Kenya AA', roaster: 'Sey' });
	});

	it('is null for a beanless shot', () => {
		expect(shotCoffee(shot(), none)).toBeNull();
	});
});

describe('recentNames', () => {
	it('lists names newest first, once each', () => {
		const shots = [
			shot({ id: '1', completedAt: 1, metadata: { barista: 'Ana' } }),
			shot({ id: '2', completedAt: 3, metadata: { barista: 'ana ' } }),
			shot({ id: '3', completedAt: 2, metadata: { barista: 'Ben' } }),
			shot({ id: '4', completedAt: 4, metadata: { drinker: 'Cy' } })
		];
		expect(recentNames(shots, 'barista')).toEqual(['ana', 'Ben']);
		expect(recentNames(shots, 'drinker')).toEqual(['Cy']);
	});
});
