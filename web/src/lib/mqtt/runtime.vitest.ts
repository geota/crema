/**
 * `#lib/mqtt/runtime.vitest` — the link stays bound to the DE1 it was started
 * for (#828 security review): when the tab connects another DE1, the first
 * one's topics read it disconnected and refuse commands, and the link
 * restarts under the new DE1's id.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MachineState, MmrRegister } from '#lib/core/crema-core.js';
import { INITIAL_SNAPSHOT, type UiSnapshot } from '#lib/state/ui-state.svelte.js';
import type { CremaApp } from '#lib/state/index.js';
import type { MqttClientLike, MqttConnectOptions } from './link.svelte.ts';
import { MqttRuntime } from './runtime.svelte.ts';
import { DEFAULT_MQTT_SETTINGS, DEFAULT_PUBLISH, type MqttSettingsStore } from './settings.svelte.ts';
import type { PasswordVault } from './credentials.ts';

class FakeClient implements MqttClientLike {
	handlers = new Map<string, ((...args: never[]) => void)[]>();
	published: { topic: string; payload: string }[] = [];
	ended = false;
	on(event: string, cb: (...args: never[]) => void): this {
		this.handlers.set(event, [...(this.handlers.get(event) ?? []), cb]);
		return this;
	}
	emit(event: string, ...args: unknown[]): void {
		for (const cb of this.handlers.get(event) ?? []) (cb as (...a: unknown[]) => void)(...args);
	}
	publish(topic: string, payload: string): this {
		this.published.push({ topic, payload });
		return this;
	}
	subscribe(): this {
		return this;
	}
	end(_force?: boolean, _opts?: object, cb?: () => void): this {
		this.ended = true;
		cb?.();
		return this;
	}
	lastState(id: string): Record<string, unknown> | undefined {
		const p = this.published.filter((x) => x.topic === `crema/${id}/state`).at(-1);
		return p ? (JSON.parse(p.payload) as Record<string, unknown>) : undefined;
	}
}

function de1(serial: number): UiSnapshot {
	return {
		...INITIAL_SNAPSHOT,
		de1State: 'ready',
		machineStateName: MachineState.Sleep,
		de1MachineInfo: { [MmrRegister.SerialNumber]: serial }
	};
}

describe('MqttRuntime', () => {
	let clients: FakeClient[];
	let opts: MqttConnectOptions[];
	let snap: UiSnapshot;
	let powered: boolean[];
	let authority: (() => boolean)[];
	let settings: MqttSettingsStore;
	let runtime: MqttRuntime;
	let detach: () => void;

	beforeEach(() => {
		vi.useFakeTimers();
		clients = [];
		opts = [];
		powered = [];
		authority = [];
		snap = de1(1234);
		settings = {
			current: { ...DEFAULT_MQTT_SETTINGS, enabled: true, url: 'ws://192.168.1.10:1884', publish: { ...DEFAULT_PUBLISH, commands: true } }
		} as unknown as MqttSettingsStore;
		const vault: PasswordVault = { load: async () => 'tq7m-kd2x-9fhw-p4cz-r8ne', save: async () => {}, forget: () => {} };
		runtime = new MqttRuntime(
			async (_url, o) => {
				opts.push(o);
				const c = new FakeClient();
				clients.push(c);
				return c;
			},
			() => settings,
			vault
		);
		const app = {
			state: {
				get current() {
					return snap;
				},
				log: () => {}
			},
			firmware: { running: false, holdsLink: false },
			hubPower: async (wake: boolean, authorized: () => boolean) => (powered.push(wake), authority.push(authorized), null)
		} as unknown as CremaApp;
		detach = runtime.attach(app);
	});

	afterEach(() => {
		detach();
		vi.useRealTimers();
	});

	async function linked(n: number): Promise<FakeClient> {
		await vi.waitFor(() => expect(clients[n - 1]?.handlers.has('close')).toBe(true));
		const c = clients[n - 1];
		c.emit('connect');
		return c;
	}

	async function command(c: FakeClient, id: string): Promise<void> {
		c.emit('message', `crema/${id}/power/set`, new TextEncoder().encode('ON'), { retain: false });
		await vi.advanceTimersByTimeAsync(0);
	}

	it("runs the bound DE1's commands", async () => {
		const c = await linked(1);
		expect(opts[0].clientId).toBe('crema-web-1234');
		expect(c.lastState('1234')).toMatchObject({ connected: true });
		await command(c, '1234');
		expect(powered).toEqual([true]);
	});

	it("never drives another DE1 through the first one's topics", async () => {
		const c = await linked(1);
		snap = de1(5678);
		await vi.advanceTimersByTimeAsync(1000);
		// The first DE1's topics read it disconnected, and its ON is refused.
		expect(c.lastState('1234')).toMatchObject({ connected: false });
		await command(c, '1234');
		expect(powered).toEqual([]);
		const refusal = c.published.filter((p) => p.topic === 'crema/1234/event').at(-1);
		expect(JSON.parse(refusal!.payload)).toMatchObject({ type: 'command_refused' });
		// Then the link moves to the connected DE1's id.
		await vi.advanceTimersByTimeAsync(3000);
		const next = await linked(2);
		expect(opts[1].clientId).toBe('crema-web-5678');
		expect(c.ended).toBe(true);
		expect(next.lastState('5678')).toMatchObject({ connected: true });
		await command(next, '5678');
		expect(powered).toEqual([true]);
	});

	it("ends a command's authority when commands go off or the broker link drops", async () => {
		const c = await linked(1);
		await command(c, '1234');
		const [first] = authority;
		expect(first()).toBe(true);
		// The broker link drops: whatever this command still has queued is void,
		// even once the link is back.
		c.emit('close');
		expect(first()).toBe(false);
		await vi.advanceTimersByTimeAsync(2_000);
		const again = await linked(2);
		expect(first()).toBe(false);
		await command(again, '1234');
		const second = authority[1];
		expect(second()).toBe(true);
		// Commands turned off.
		(settings as { current: object }).current = { ...settings.current, publish: { ...settings.current.publish, commands: false } };
		expect(second()).toBe(false);
	});

	it('keeps the last id for availability while no DE1 is connected', async () => {
		const c = await linked(1);
		snap = { ...INITIAL_SNAPSHOT, de1State: 'idle' };
		await vi.advanceTimersByTimeAsync(4000);
		expect(clients).toHaveLength(1);
		expect(c.lastState('1234')).toMatchObject({ connected: false });
		await command(c, '1234');
		expect(powered).toEqual([]);
	});
});
