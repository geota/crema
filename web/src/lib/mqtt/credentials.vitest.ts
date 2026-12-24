/**
 * `#lib/mqtt/credentials.vitest` — the broker password (#828): this tab
 * session by default, wrapped on this browser with Remember, one place at a
 * time, and in the core's format when Crema makes it.
 */
import { beforeEach, describe, expect, it } from 'vitest';
import type { SecretBox } from '#lib/security/secret-box.js';
import { createPasswordVault, generateBrokerPassword, REMEMBERED_PASSWORD_KEY, SESSION_PASSWORD_KEY } from './credentials.ts';

/** A box that marks what it wrapped, so a test can tell. */
const box: SecretBox = {
	wrap: async (plain) => `sb1:${[...plain].reverse().join('')}`,
	unwrap: async (stored) => (stored.startsWith('sb1:') ? [...stored.slice(4)].reverse().join('') : stored)
};

describe('the password vault', () => {
	beforeEach(() => {
		localStorage.clear();
		sessionStorage.clear();
	});

	it('keeps it for this tab session by default', async () => {
		const vault = createPasswordVault(box);
		await vault.save('abcd-efgh', false, 'ws://broker.local:1884');
		expect(sessionStorage.getItem(SESSION_PASSWORD_KEY)).toContain('abcd-efgh');
		expect(localStorage.getItem(REMEMBERED_PASSWORD_KEY)).toBeNull();
		expect(await vault.load('ws://broker.local:1884')).toBe('abcd-efgh');
	});

	it('wraps it on this browser with Remember, and only there', async () => {
		const vault = createPasswordVault(box);
		await vault.save('abcd-efgh', false, 'ws://broker.local:1884');
		await vault.save('abcd-efgh', true, 'ws://broker.local:1884');
		expect(sessionStorage.getItem(SESSION_PASSWORD_KEY)).toBeNull();
		const stored = localStorage.getItem(REMEMBERED_PASSWORD_KEY);
		expect(stored).toMatch(/^sb1:/);
		expect(stored).not.toContain('abcd-efgh');
		expect(await vault.load('ws://broker.local:1884')).toBe('abcd-efgh');
	});

	it('gives the password only to the broker it was confirmed for (#1295 review)', async () => {
		for (const remember of [false, true]) {
			const vault = createPasswordVault(box);
			await vault.save('abcd-efgh', remember, 'ws://broker.local:1884');
			expect(await vault.load('ws://other.local:1884')).toBeNull();
			expect(await vault.load('ws://broker.local:1884')).toBe('abcd-efgh');
			// Made and shown, not yet confirmed for any broker: none gets it.
			await vault.save('wxyz-2345', remember, null);
			expect(await vault.load('ws://broker.local:1884')).toBeNull();
			expect(await vault.peek()).toEqual({ broker: null, password: 'wxyz-2345' });
			vault.forget();
		}
	});

	it('reads anything else kept there as nothing', async () => {
		const vault = createPasswordVault(box);
		sessionStorage.setItem(SESSION_PASSWORD_KEY, 'abcd-efgh');
		expect(await vault.peek()).toBeNull();
		sessionStorage.setItem(SESSION_PASSWORD_KEY, JSON.stringify({ broker: 7, password: 'abcd-efgh' }));
		expect(await vault.peek()).toBeNull();
	});

	it('stores nothing when the box cannot wrap', async () => {
		const vault = createPasswordVault({ ...box, wrap: async () => Promise.reject(new Error('no key')) });
		await expect(vault.save('abcd-efgh', true, 'ws://broker.local:1884')).rejects.toThrow('no key');
		expect(localStorage.getItem(REMEMBERED_PASSWORD_KEY)).toBeNull();
	});

	it('forgets it everywhere', async () => {
		const vault = createPasswordVault(box);
		await vault.save('abcd-efgh', true, 'ws://broker.local:1884');
		sessionStorage.setItem(SESSION_PASSWORD_KEY, 'x');
		vault.forget();
		expect(await vault.peek()).toBeNull();
	});
});

describe('generateBrokerPassword', () => {
	it("makes the core's format, and a new one each time", () => {
		const a = generateBrokerPassword();
		expect(a).toMatch(/^[2-9a-km-np-z]{4}(-[2-9a-km-np-z]{4}){4}$/);
		expect(generateBrokerPassword()).not.toBe(a);
	});
});
