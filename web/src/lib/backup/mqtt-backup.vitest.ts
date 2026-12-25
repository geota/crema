/**
 * The MQTT settings in a backup (#1296): this browser's own, never the
 * password; and a restore never turns MQTT or commands on, or connects.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { MmrRegister } from '#lib/core/crema-core.js';
import { INITIAL_SNAPSHOT } from '#lib/state/ui-state.svelte.js';
import type { CremaApp } from '#lib/state/index.js';
import { getMqttSettings, MQTT_SETTINGS_KEY, resetMqttSettingsForTest } from '#lib/mqtt/settings.svelte.js';
import { passwordVault, REMEMBERED_PASSWORD_KEY, SESSION_PASSWORD_KEY } from '#lib/mqtt/credentials.js';
import { MqttRuntime } from '#lib/mqtt/runtime.svelte.js';
import { getSettingsStore } from '#lib/settings/index.js';
import { unzipSync, strFromU8 } from 'fflate';
import { buildBackupFile, buildBackupJsonl, restoreBackup } from './index';

const PASSWORD = 'pw-placeholder-7f3k';
const BROKER = 'ws://broker.local:1884';

function fresh(): void {
	localStorage.clear();
	sessionStorage.clear();
	getSettingsStore().reset();
	resetMqttSettingsForTest();
}

/** A browser that publishes with commands on and a password of the user's own. */
async function setUp(url = BROKER): Promise<void> {
	await passwordVault.save(PASSWORD, false, `${url}/`);
	getMqttSettings().update({ enabled: true, url, signIn: 'own', username: 'placeholder-user' });
	getMqttSettings().update({ publish: { commands: true, live: true, baseTopic: 'kitchen' } });
}

/** The backup's settings line, as text and read. */
async function settingsLine(): Promise<{ text: string; mqtt?: Record<string, unknown> }> {
	const text = (await buildBackupJsonl())!.jsonl;
	const line = text.split('\n').find((l) => l.includes('"kind":"settings"'))!;
	return { text, mqtt: (JSON.parse(line) as { mqtt?: Record<string, unknown> }).mqtt };
}

/** A backup of `shell` with this `mqtt` object, and nothing else. */
const bundle = (mqtt: unknown, shell = 'web') =>
	[
		JSON.stringify({ kind: 'crema-backup/v1', createdAt: 1, beanCount: 0 }),
		JSON.stringify({ kind: 'settings', _shell: shell, common: { maxShotDurationS: 45 }, mqtt })
	].join('\n');

const MINE = { url: BROKER, signIn: 'own', username: 'placeholder-user', publish: { commands: true, live: true } };

describe('MQTT settings in a backup', () => {
	beforeEach(fresh);

	it('carries the settings, and what this browser decided stays out', async () => {
		await setUp();
		expect((await settingsLine()).mqtt).toEqual({
			url: BROKER,
			signIn: 'own',
			username: 'placeholder-user',
			publish: expect.objectContaining({ commands: true, live: true, baseTopic: 'kitchen' })
		});
	});

	it('is not there when MQTT was never set up', async () => {
		getSettingsStore().set('density', 'compact');
		expect((await settingsLine()).mqtt).toBeUndefined();
	});

	it('the file contains no password in any form', async () => {
		await setUp();
		// Also wrapped on this browser, as Remember keeps it.
		localStorage.setItem(REMEMBERED_PASSWORD_KEY, 'wrapped-placeholder-9d2c');
		const zip = new Uint8Array(await (await buildBackupFile('test'))!.file.arrayBuffer());
		const file = Object.entries(unzipSync(zip)).map(([name, bytes]) => `${name}\n${strFromU8(bytes)}`).join('\n');
		const forms = [PASSWORD, btoa(PASSWORD), encodeURIComponent(PASSWORD), 'wrapped-placeholder-9d2c', REMEMBERED_PASSWORD_KEY, SESSION_PASSWORD_KEY];
		for (const form of forms) expect(file, form).not.toContain(form);
		expect(file).toContain('placeholder-user');
	});

	it.each([
		[`ws://user:${PASSWORD}@broker.local:1884`, ''],
		[`wss://broker.example/mqtt?token=${PASSWORD}#${PASSWORD}`, 'wss://broker.example/mqtt']
	])('leaves a sign-in or a token in the address out: %s', async (url, kept) => {
		getMqttSettings().update({ url, publish: { live: true } });
		const { text, mqtt } = await settingsLine();
		expect(mqtt?.url).toBe(kept);
		expect(text).not.toContain(PASSWORD);
	});
});

describe('restoring MQTT settings', () => {
	beforeEach(fresh);

	it('puts them back on a new browser with MQTT and commands off', async () => {
		await setUp();
		const { text } = await settingsLine();
		fresh();
		await restoreBackup(text, 'wipe');
		expect(getMqttSettings().current).toMatchObject({
			enabled: false,
			url: BROKER,
			signIn: 'own',
			username: 'placeholder-user',
			remember: false,
			publish: { commands: false, live: true, baseTopic: 'kitchen' }
		});
		expect(JSON.parse(localStorage.getItem(MQTT_SETTINGS_KEY)!)).toMatchObject({ enabled: false, publish: { commands: false } });
	});

	it('never connects, whatever the backup says, and stops the link that runs', async () => {
		await setUp();
		const connect = vi.fn(async () => {
			const client = { on: () => client, publish: () => client, subscribe: () => client, end: (_f?: boolean, _o?: object, cb?: () => void) => (cb?.(), client) };
			return client;
		});
		const runtime = new MqttRuntime(connect as never);
		const current = { ...INITIAL_SNAPSHOT, de1State: 'ready', de1MachineInfo: { [MmrRegister.SerialNumber]: 1234 } };
		const app = { state: { current, log: () => undefined }, firmware: {}, de1LinkId: () => 'link-a' } as unknown as CremaApp;
		const detach = runtime.attach(app);
		await runtime.apply();
		expect(connect).toHaveBeenCalledTimes(1);

		// The same broker and sign-in, so the kept password would do.
		await restoreBackup(bundle({ ...MINE, enabled: true }), 'wipe');
		await runtime.apply();
		expect(getMqttSettings().current.enabled).toBe(false);
		expect(runtime.link.status.kind).toBe('off');
		expect(connect).toHaveBeenCalledTimes(1);
		detach();
	});

	it('keeps commands on only for the broker they are on for here', async () => {
		await setUp();
		await restoreBackup(bundle(MINE), 'wipe');
		expect(getMqttSettings().current).toMatchObject({ enabled: false, publish: { commands: true } });

		await restoreBackup(bundle({ ...MINE, url: 'ws://other.local:1884' }), 'wipe');
		expect(getMqttSettings().current).toMatchObject({ url: 'ws://other.local:1884', publish: { commands: false } });

		// Off here, on in the backup, the same broker: still off.
		await restoreBackup(bundle({ ...MINE, url: 'ws://other.local:1884' }), 'wipe');
		expect(getMqttSettings().current.publish.commands).toBe(false);
	});

	it('forgets a password kept for another kind of sign-in, and no other', async () => {
		await setUp();
		await restoreBackup(bundle(MINE), 'wipe');
		expect(await passwordVault.load(`${BROKER}/`)).toBe(PASSWORD);
		await restoreBackup(bundle({ ...MINE, signIn: 'generated' }), 'wipe');
		expect(await passwordVault.peek()).toBeNull();
	});

	it("ignores another app's, and a backup without any", async () => {
		await setUp();
		const before = getMqttSettings().current;
		await restoreBackup(bundle({ ...MINE, url: 'ws://other.local:1884' }, 'android'), 'wipe');
		await restoreBackup(bundle(undefined), 'wipe');
		await restoreBackup(bundle('ws://other.local:1884'), 'wipe');
		expect(getSettingsStore().current.maxShotDurationS).toBe(45);
		expect(getMqttSettings().current).toEqual(before);
	});

	it('a merge keeps the ones set up here', async () => {
		await setUp();
		const before = getMqttSettings().current;
		await restoreBackup(bundle({ ...MINE, url: 'ws://other.local:1884' }), 'merge');
		expect(getMqttSettings().current).toEqual(before);
		fresh();
		await restoreBackup(bundle(MINE), 'merge');
		expect(getMqttSettings().current.url).toBe(BROKER);
	});

	it('reads a bad field as its default, and the rest', async () => {
		await restoreBackup(bundle({ url: BROKER, signIn: 'magic', username: 7, publish: { live: 'yes', discovery: false } }), 'wipe');
		expect(getMqttSettings().current).toMatchObject({ url: BROKER, signIn: 'generated', username: '', publish: { live: false, discovery: false } });
	});
});
