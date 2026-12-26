import { describe, expect, it } from 'vitest';
import { blankBean, type Bean } from '#lib/bean/index.js';
import { beanOverdraws, openingBeanId } from './bean-pick';

const bag = (id: string, over: Partial<Bean> = {}): Bean => ({
	...blankBean(),
	id,
	name: id,
	remaining: 250,
	...over
});

describe('beanOverdraws', () => {
	it('warns only when the dose exceeds what is left', () => {
		expect(beanOverdraws(bag('b', { remaining: 12 }), 15)).toBe(true);
		expect(beanOverdraws(bag('b', { remaining: 12 }), 12)).toBe(false);
		expect(beanOverdraws(bag('b', { remaining: 250 }), 15)).toBe(false);
	});

	it('stays quiet without a bag, a dose, or a recorded remaining weight', () => {
		expect(beanOverdraws(null, 15)).toBe(false);
		expect(beanOverdraws(bag('b', { remaining: 12 }), 0)).toBe(false);
		expect(beanOverdraws(bag('b', { remaining: 0 }), 15)).toBe(false);
	});
});

describe('openingBeanId', () => {
	it('opens on the bag the prefill names, No bean too', () => {
		expect(openingBeanId({ beanId: 'other' }, 'active')).toBe('other');
		expect(openingBeanId({ beanId: null }, 'active')).toBeNull();
	});

	it('opens on the active bag when the prefill names none', () => {
		expect(openingBeanId(undefined, 'active')).toBe('active');
		expect(openingBeanId({ method: 'v60' }, 'active')).toBe('active');
	});
});
