/**
 * Settings › Sharing › Home automation (#828): a password Crema makes is
 * kept in this tab session and shown masked; the address field refuses what a
 * browser can't open; "No sign-in" forgets the password; and the settings
 * saved on this browser never hold it.
 */

import '#lib/testing/dom-stubs.js';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import { getMqttSettings, MQTT_SETTINGS_KEY, resetMqttSettingsForTest } from '#lib/mqtt/settings.svelte.js';
import { SESSION_PASSWORD_KEY, REMEMBERED_PASSWORD_KEY } from '#lib/mqtt/credentials.js';
import HomeAutomationSection from './HomeAutomationSection.svelte';

describe('HomeAutomationSection', () => {
	let component: ReturnType<typeof mount> | null = null;

	beforeAll(async () => {
		await initTestWasm();
	});

	beforeEach(() => {
		localStorage.clear();
		sessionStorage.clear();
		resetMqttSettingsForTest();
	});

	afterEach(() => {
		if (component) unmount(component);
		component = null;
		document.body.innerHTML = '';
	});

	async function render(): Promise<void> {
		component = mount(HomeAutomationSection, { target: document.body });
		flushSync();
		await vi.waitFor(() => expect(sessionStorage.getItem(SESSION_PASSWORD_KEY)).not.toBeNull());
		await tick();
	}

	function button(label: string): HTMLButtonElement {
		const b = [...document.querySelectorAll('button')].find((x) => x.textContent?.trim() === label);
		if (!b) throw new Error(`no ${label} button`);
		return b;
	}

	/** The password kept in this tab session. */
	function kept(): string {
		return (JSON.parse(sessionStorage.getItem(SESSION_PASSWORD_KEY)!) as { password: string }).password;
	}

	function pwText(): string {
		return document.querySelector('.ha-pw-text')?.textContent?.trim() ?? '';
	}

	it('makes a password for this tab and shows it masked until asked', async () => {
		await render();
		const password = kept();
		expect(password).toMatch(/^[a-z0-9]{4}(-[a-z0-9]{4})+$/);
		expect(localStorage.getItem(REMEMBERED_PASSWORD_KEY)).toBeNull();
		expect(pwText()).toContain('crema-web');
		expect(pwText()).not.toContain(password);
		button('Show').click();
		flushSync();
		expect(pwText()).toContain(password);
	});

	it('connects only to an address a browser can open', async () => {
		await render();
		expect(button('Connect').disabled).toBe(true);
		const input = document.querySelector<HTMLInputElement>('input[aria-label="Broker address"]')!;
		input.value = 'mqtt://192.168.1.10:1883';
		input.dispatchEvent(new Event('input'));
		flushSync();
		expect(button('Connect').disabled).toBe(true);
		expect(document.querySelector('.ha-err')?.textContent).toBeTruthy();
		input.value = 'ws://192.168.1.10:1884';
		input.dispatchEvent(new Event('input'));
		flushSync();
		expect(button('Connect').disabled).toBe(false);
	});

	it('keeps a made password for no broker until Connect, then for that broker only (#1295 review)', async () => {
		await render();
		expect(JSON.parse(sessionStorage.getItem(SESSION_PASSWORD_KEY)!)).toMatchObject({ broker: null });
		const input = document.querySelector<HTMLInputElement>('input[aria-label="Broker address"]')!;
		input.value = 'ws://192.168.1.10:1884';
		input.dispatchEvent(new Event('input'));
		input.dispatchEvent(new Event('change'));
		flushSync();
		// Typing saves nothing and connects nothing.
		expect(localStorage.getItem(MQTT_SETTINGS_KEY) ?? '').not.toContain('192.168.1.10');
		button('Connect').click();
		await vi.waitFor(() => expect(JSON.parse(sessionStorage.getItem(SESSION_PASSWORD_KEY)!)).toMatchObject({ broker: 'ws://192.168.1.10:1884/' }));
		await vi.waitFor(() => expect(localStorage.getItem(MQTT_SETTINGS_KEY)).toContain('192.168.1.10'));
		// A new address is a draft again: Connect shows, the password stays with the old broker.
		input.value = 'ws://192.168.1.99:1884';
		input.dispatchEvent(new Event('input'));
		flushSync();
		expect(button('Connect').disabled).toBe(false);
		expect(JSON.parse(sessionStorage.getItem(SESSION_PASSWORD_KEY)!)).toMatchObject({ broker: 'ws://192.168.1.10:1884/' });
		getMqttSettings().update({ enabled: false });
	});

	it('forgets the password for no sign-in, and never saves it with the settings', async () => {
		await render();
		const password = kept();
		const none = [...document.querySelectorAll<HTMLInputElement>('input[name="mqtt-signin"]')][2];
		none.click();
		await vi.waitFor(() => expect(sessionStorage.getItem(SESSION_PASSWORD_KEY)).toBeNull());
		const saved = localStorage.getItem(MQTT_SETTINGS_KEY) ?? '';
		expect(saved).toContain('"signIn":"none"');
		expect(saved).not.toContain(password);
	});
});
