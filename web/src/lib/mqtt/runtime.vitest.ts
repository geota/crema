/**
 * `#lib/mqtt/runtime.vitest` — the link stays bound to the DE1 it was started
 * for (#828 security review): when the tab connects another DE1, the first
 * one's topics read it disconnected and refuse commands, and the link
 * restarts under the new DE1's id.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MachineState, MmrRegister, ShotDisposition } from '#lib/core/crema-core.js';
import { INITIAL_SNAPSHOT, type UiSnapshot } from '#lib/state/ui-state.svelte.js';
import type { CremaApp } from '#lib/state/index.js';
import { blankProfile, getProfileStore } from '#lib/profiles/index.js';
import type { MqttClientLike, MqttConnectOptions } from './link.svelte.ts';
import { MqttRuntime } from './runtime.svelte.ts';
import { DEFAULT_MQTT_SETTINGS, DEFAULT_PUBLISH, type MqttSettingsStore } from './settings.svelte.ts';
import { createPasswordVault, type PasswordVault } from './credentials.ts';
import type { MqttCompletedShot } from '#lib/core/crema-core.js';

/** A shot this tab recorded, finished at `completedAtMs`. */
const finished = (id: string, completedAtMs = Date.now()): MqttCompletedShot => ({
	id,
	effects: { disposition: ShotDisposition.Record, recordedHere: true, replay: false },
	completedAtMs,
	yieldG: 36,
	stopEstimated: false,
	stopByScaleButton: false
});

/** The settings store, as one tab sees it: `set` is a change from any tab. */
class FakeSettings {
	listeners = new Set<() => void>();
	constructor(public current: MqttSettingsStore['current']) {}
	onChange(l: () => void): () => void {
		this.listeners.add(l);
		return () => this.listeners.delete(l);
	}
	set(change: Partial<MqttSettingsStore['current']>): void {
		this.current = { ...this.current, ...change };
		for (const l of this.listeners) l();
	}
}

const BROKER = 'ws://192.168.1.10:1884';
const PASSWORD = 'tq7m-kd2x-9fhw-p4cz-r8ne';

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
	let settings: FakeSettings;
	let runtime: MqttRuntime;
	let detach: () => void;
	let vault: PasswordVault;
	let linkId: string | null;

	beforeEach(async () => {
		vi.useFakeTimers();
		clients = [];
		opts = [];
		powered = [];
		authority = [];
		snap = de1(1234);
		linkId = 'link-a';
		settings = new FakeSettings({ ...DEFAULT_MQTT_SETTINGS, enabled: true, url: BROKER, publish: { ...DEFAULT_PUBLISH, commands: true } });
		sessionStorage.clear();
		localStorage.clear();
		vault = createPasswordVault({ wrap: async (p) => p, unwrap: async (p) => p });
		await vault.save(PASSWORD, false, `${BROKER}/`);
		runtime = new MqttRuntime(
			async (_url, o) => {
				opts.push(o);
				const c = new FakeClient();
				clients.push(c);
				return c;
			},
			() => settings as unknown as MqttSettingsStore,
			{ load: (b) => vault.load(b), peek: () => vault.peek(), save: (p, r, b) => vault.save(p, r, b), forget: () => vault.forget() }
		);
		const app = {
			state: {
				get current() {
					return snap;
				},
				log: () => {}
			},
			firmware: { running: false, holdsLink: false },
			de1LinkId: () => linkId,
			// As the app's: nothing is asked once the authority has ended.
			hubPower: async (wake: boolean, authorized: () => boolean) => {
				authority.push(authorized);
				if (!authorized()) return 'Commands are off in Crema';
				powered.push(wake);
				return null;
			}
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
		expect(opts[0].clientId).toBe('crema-1234');
		expect(c.lastState('1234')).toMatchObject({ connected: true });
		await command(c, '1234');
		expect(powered).toEqual([true]);
	});

	it('picks the custom profile of a name it shares with a pinned built-in', async () => {
		const profiles = getProfileStore();
		await profiles.ensureLoaded();
		const [builtin, active] = profiles.all.filter((p) => p.source === 'builtin');
		if (!builtin.pinned) profiles.togglePin(builtin.id);
		profiles.save({ ...blankProfile(), id: 'profile:own', name: builtin.name, pinned: true });
		profiles.setActive(active.id);
		const c = await linked(1);
		c.emit('message', 'crema/1234/profile/set', new TextEncoder().encode(builtin.name), { retain: false });
		await vi.advanceTimersByTimeAsync(0);
		expect(profiles.activeId).toBe('profile:own');
		expect(powered).toEqual([]);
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
		expect(opts[1].clientId).toBe('crema-5678');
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
		settings.current = { ...settings.current, publish: { ...settings.current.publish, commands: false } };
		expect(second()).toBe(false);
	});

	it('connects with the password confirmed for this broker, and never sends it to another (#1295 review)', async () => {
		await linked(1);
		expect(opts[0].password).toBe(PASSWORD);
		// The address changes (in any tab): the old password stays behind.
		settings.set({ url: 'ws://192.168.1.99:1884' });
		await vi.advanceTimersByTimeAsync(0);
		expect(runtime.waiting).toBe('password');
		expect(opts).toHaveLength(1);
		// Connect confirms the sign-in for the new broker.
		await vault.save(PASSWORD, false, 'ws://192.168.1.99:1884/');
		await runtime.apply(false, true);
		expect(opts).toHaveLength(2);
		expect(opts[1].password).toBe(PASSWORD);
	});

	it('refuses every command while settings are being applied, and once commands go off in any tab (#1295 review)', async () => {
		const c = await linked(1);
		// A remembered password still unwrapping while a change applies.
		let release: () => void = () => {};
		const slow = new Promise<void>((r) => (release = r));
		const load = vault.load;
		vault.load = async (b) => {
			await slow;
			return load(b);
		};
		settings.set({ publish: { ...settings.current.publish, includeNames: false } });
		await command(c, '1234');
		expect(powered).toEqual([]);
		release();
		vault.load = load;
		const next = await linked(2);
		await command(next, '1234');
		expect(powered).toEqual([true]);
		// Commands turned off: refused at once.
		settings.set({ publish: { ...settings.current.publish, commands: false } });
		await command(next, '1234');
		expect(powered).toEqual([true]);
	});

	it("takes a serial-less DE1's id from this tab's own link, never another tab's (#1295 review)", async () => {
		await linked(1);
		detach();
		// Two tabs, each connected to its own DE1 without a serial, and the
		// shared last-device record naming a third.
		localStorage.setItem('crema.ble.lastDevices.v1', JSON.stringify({ de1: { id: 'link-shared', name: 'DE1' } }));
		snap = de1(0);
		const ids: string[] = [];
		for (const tab of ['link-a', 'link-b']) {
			const n = clients.length;
			const r = new MqttRuntime(
				async (_url, o) => {
					opts.push(o);
					const c = new FakeClient();
					clients.push(c);
					return c;
				},
				() => settings as unknown as MqttSettingsStore,
				vault
			);
			const off = r.attach({
				state: { current: snap, log: () => {} },
				firmware: { running: false, holdsLink: false },
				de1LinkId: () => tab,
				hubPower: async () => null
			} as unknown as CremaApp);
			await vi.waitFor(() => expect(clients.length).toBe(n + 1));
			ids.push(opts.at(-1)!.clientId);
			off();
		}
		expect(ids[0]).not.toBe(ids[1]);
		expect(ids.join()).not.toContain('shared');
		detach = () => {};
	});

	it("never sends one broker's shot to the next (#1295 review)", async () => {
		const c = await linked(1);
		runtime.noteShot(finished('first-broker-shot'));
		await vi.advanceTimersByTimeAsync(1500);
		expect(c.published.some((p) => p.payload.includes('first-broker-shot'))).toBe(true);
		// Another broker, same DE1.
		await vault.save(PASSWORD, false, 'ws://192.168.1.99:1884/');
		settings.set({ url: 'ws://192.168.1.99:1884' });
		const next = await linked(2);
		await vi.advanceTimersByTimeAsync(1500);
		expect(next.published.some((p) => p.payload.includes('first-broker-shot'))).toBe(false);
		expect(next.lastState('1234')).toMatchObject({ last_shot: null });
	});

	it('publishes only a shot that finished while connected, for the bound DE1 (#1295 review)', async () => {
		// Off: a shot made now is never announced later.
		settings.set({ enabled: false });
		await vi.advanceTimersByTimeAsync(0);
		runtime.noteShot(finished('off-shot'));
		settings.set({ enabled: true });
		const c = await linked(2);
		await vi.advanceTimersByTimeAsync(1500);
		expect(c.published.some((p) => p.payload.includes('off-shot'))).toBe(false);
		// Connected and bound: announced.
		runtime.noteShot(finished('live-shot'));
		await vi.advanceTimersByTimeAsync(1500);
		expect(c.published.some((p) => p.payload.includes('live-shot'))).toBe(true);
		// Another DE1: the cache goes with the old one.
		snap = de1(5678);
		await vi.advanceTimersByTimeAsync(3500);
		const next = await linked(3);
		await vi.advanceTimersByTimeAsync(1500);
		expect(next.published.some((p) => p.payload.includes('live-shot'))).toBe(false);
	});

	it('publishes a shot now or never: one that ended while the broker was away is dropped (#827)', async () => {
		const shots = () => clients.flatMap((c) => c.published.filter((p) => p.topic.endsWith('/shot')).map((p) => (JSON.parse(p.payload) as { id: string }).id));
		const c = await linked(1);
		const first = Date.now();
		runtime.noteShot(finished('connected'));
		// At once, and once.
		expect(shots()).toEqual(['connected']);
		await vi.advanceTimersByTimeAsync(3000);
		c.emit('close');
		const away = Date.now();
		runtime.noteShot(finished('broker-away'));
		await vi.advanceTimersByTimeAsync(5000);
		await linked(2);
		// Heard of only once the broker is back, as a recipe's shot can be.
		runtime.noteShot(finished('ended-while-away', away));
		await vi.advanceTimersByTimeAsync(3000);
		expect(shots()).toEqual(['connected']);
		expect(clients.at(-1)!.lastState('1234')).toMatchObject({ last_shot: { ended_at: new Date(first).toISOString() } });
	});

	it('takes its entities out of Home Assistant on erase, and stays off the broker', async () => {
		const c = await linked(1);
		const configs = () => c.published.filter((p) => p.topic.startsWith('homeassistant/'));
		expect(configs().at(-1)?.payload).not.toBe('');
		await runtime.erase();
		expect(configs().at(-1)?.payload).toBe('');
		expect(c.ended).toBe(true);
		settings.set({ topicPrefix: 'other' } as never);
		await vi.advanceTimersByTimeAsync(60_000);
		expect(clients).toHaveLength(1);
	});

	it('erases at once while the broker is away', async () => {
		const c = await linked(1);
		c.emit('close');
		await runtime.erase();
		await vi.advanceTimersByTimeAsync(60_000);
		expect(clients).toHaveLength(1);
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

	describe('another Crema has the DE1 and took the session (#1351)', () => {
		async function takenOver(): Promise<FakeClient> {
			const c = await linked(1);
			snap = { ...INITIAL_SNAPSHOT, de1State: 'idle' };
			c.emit('disconnect', { reasonCode: 0x8e });
			c.emit('close');
			await vi.advanceTimersByTimeAsync(0);
			expect(runtime.waiting).toBe('takenOver');
			return c;
		}

		it('waits for the DE1, then publishes again', async () => {
			await takenOver();
			await vi.advanceTimersByTimeAsync(600_000);
			expect(clients).toHaveLength(1);
			snap = de1(1234);
			await vi.advanceTimersByTimeAsync(3_000);
			const next = await linked(2);
			expect(runtime.waiting).toBeNull();
			expect(opts[1].clientId).toBe('crema-1234');
			expect(next.lastState('1234')).toMatchObject({ connected: true });
		});

		it('connects for no settings change and no Reconnect, and keeps the change', async () => {
			await takenOver();
			settings.set({ publish: { ...settings.current.publish, includeNames: false } });
			await runtime.apply(false, true);
			// Through a wait of another kind, too.
			settings.set({ url: 'nonsense' });
			await vi.advanceTimersByTimeAsync(0);
			expect(runtime.waiting).toBe('address');
			await vault.save(PASSWORD, false, 'ws://192.168.1.99:1884/');
			settings.set({ url: 'ws://192.168.1.99:1884' });
			await vi.advanceTimersByTimeAsync(5_000);
			expect(runtime.waiting).toBe('takenOver');
			expect(clients).toHaveLength(1);
			snap = de1(1234);
			await vi.advanceTimersByTimeAsync(3_000);
			await linked(2);
		});

		it("leaves the other's entities alone when turned off, and stays off the broker when turned on", async () => {
			const c = await takenOver();
			c.published = [];
			settings.set({ enabled: false });
			await vi.advanceTimersByTimeAsync(0);
			expect(runtime.waiting).toBeNull();
			settings.set({ enabled: true });
			await vi.advanceTimersByTimeAsync(5_000);
			expect(runtime.waiting).toBe('takenOver');
			expect(c.published).toEqual([]);
			expect(clients).toHaveLength(1);
		});

		it('gives a tab with the DE1 its session back', async () => {
			const c = await linked(1);
			c.emit('disconnect', { reasonCode: 0x8e });
			c.emit('close');
			await vi.advanceTimersByTimeAsync(2_000);
			await linked(2);
			expect(runtime.waiting).toBeNull();
		});

		it("ends a command's authority at once", async () => {
			const c = await linked(1);
			await command(c, '1234');
			const [first] = authority;
			c.emit('disconnect', { reasonCode: 0x8e });
			expect(first()).toBe(false);
			await command(c, '1234');
			expect(powered).toEqual([true]);
		});
	});
});
