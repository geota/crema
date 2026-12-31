/**
 * The firmware build after a reconnect (X102), on the real core and connect
 * programs: the core trusts a build only from the link it came on, and sends
 * 16 built-in profiles with a guard step in front to a DE1 whose build it
 * doesn't know. So each reconnect reads it again. The reply comes on its own
 * time, and nothing waits for it: after the connect upload has begun, the
 * profile goes out a second time.
 */

import { beforeAll, expect, it, vi } from 'vitest';
import { Effect } from 'effect';
import type { AppRuntime } from '#lib/effect/runtime.js';
import type { CoreOutput, CremaCore } from '#lib/core/index.js';
import { WriteTarget, type ConnectSweepSettings } from '#lib/core/crema-core.js';
import { mmrReply } from '#lib/testing/mmr-replies.js';
import { initTestWasm } from '#lib/testing/test-init.js';
import type { De1Transport } from './de1-transport';

const FIRMWARE_VERSION = 0x800010;
const MACHINE_MODEL = 0x80000c;

beforeAll(async () => {
	await initTestWasm();
});

it.each([
	{ reply: 'before the settings sweep', late: false, sent: [6] },
	{ reply: 'after the connect upload', late: true, sent: [7, 6] }
])('a DE1 on 1358 ends a reconnect with Londonium as it is, its build read $reply', async ({ late, sent }) => {
	const { loadCore } = await import('#lib/core/index.js');
	const { getProfileStore } = await import('#lib/profiles/index.js');
	const { De1Manager } = await import('./de1');
	const { De1Uuids } = await import('./de1-uuids');
	const core: CremaCore = await loadCore();
	await core.reset();

	/** The step count of each profile the DE1 took, by its header. */
	const headers: number[] = [];
	/** The writes, each answered as the DE1 does, one at a time. */
	let writes = Promise.resolve();
	/** Keep the build's reply back until the test lets it go. */
	let holdBuild = false;
	let heldBuild: (() => Promise<CoreOutput>) | null = null;
	const answer = (target: WriteTarget, data: Uint8Array): Promise<CoreOutput> | null => {
		const at = performance.now();
		if (target === WriteTarget.De1MmrRequest) {
			const address = (data[1]! << 16) | (data[2]! << 8) | data[3]!;
			const value = address === FIRMWARE_VERSION ? 1358 : address === MACHINE_MODEL ? 3 : 0;
			const reply = () => core.onNotification('De1MmrRead', mmrReply(address, value), performance.now());
			if (holdBuild && address === FIRMWARE_VERSION) {
				heldBuild = reply;
				return null;
			}
			return reply();
		}
		if (target === WriteTarget.De1ProfileHeader) {
			headers.push(data[1]!);
			return core.onNotification('De1HeaderAck', data, at);
		}
		if (target === WriteTarget.De1ProfileFrame) return core.onNotification('De1FrameAck', data, at);
		return null;
	};
	const apply = (out: CoreOutput): void => {
		for (const command of out.commands) {
			if (command.type !== 'WriteCharacteristic') continue;
			const { target, data } = command.content;
			writes = writes.then(async () => {
				const reply = answer(target, new Uint8Array(data));
				if (reply !== null) apply(await reply);
			});
		}
	};
	const settled = async () => {
		for (let last; last !== writes; ) await (last = writes);
	};

	const states: string[] = [];
	const cbs: { ended?: () => void; reconnected?: () => void } = {};
	const device = {
		name: 'DE1',
		id: 'dev-A',
		connectionState: 'connected',
		disconnect: () => undefined,
		connectGatt: async () => undefined,
		startNotifications: async () => undefined,
		setSink: () => undefined,
		onDisconnected: () => undefined,
		onStateChanged: () => undefined,
		onLinkEnded: (l: () => void) => (cbs.ended = l),
		onReconnectAttempt: () => undefined,
		onReconnected: (l: () => void) => (cbs.reconnected = l),
		readCharacteristic: async (_service: string, characteristic: string) => {
			if (characteristic !== De1Uuids.STATE_INFO) throw new Error('not in this test');
			return new Uint8Array([2, 0]);
		},
		holdReconnect: () => undefined,
		releaseReconnect: () => true
	};
	const manager = new De1Manager(core, {
		onCoreOutput: apply,
		onStatus: () => undefined,
		onState: (s) => states.push(s),
		onDiagnostics: () => undefined
	}, { runPromiseExit: Effect.runPromiseExit } as unknown as AppRuntime);
	const profiles = getProfileStore();
	await profiles.ensureLoaded();
	const londonium = profiles.all.find((p) => p.name === 'Londonium')!;
	/** The app's part on `ready`. */
	const ready = async () => {
		await vi.waitFor(() => expect(states.at(-1)).toBe('ready'));
		await settled();
		apply(await core.connectSweep({} as ConnectSweepSettings, performance.now()));
		await settled();
		if (heldBuild !== null) {
			apply(await heldBuild());
			await settled();
		}
		// Past the settle of a just picked profile.
		apply(await core.onTick(performance.now() + 600));
		await settled();
	};

	apply((await core.setDesiredProfile(londonium, performance.now())).output);
	await (manager as unknown as { attach(d: De1Transport): Promise<void> }).attach(device as unknown as De1Transport);
	await ready();
	expect(headers, 'the first connect').toEqual([6]);

	headers.length = 0;
	holdBuild = late;
	cbs.ended!();
	cbs.reconnected!();
	expect(states.at(-1)).not.toBe('ready');
	await ready();
	expect(headers, 'after the reconnect').toEqual(sent);
	await manager.disconnect();
});
