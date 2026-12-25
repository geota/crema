/**
 * `#lib/mqtt/link.vitest` — the broker link (#828) against a fake client:
 * what it publishes on connect, Retain Handling 2 on its subscriptions, that
 * a retained command never runs, the hub's refusals, the retry ladder, a
 * wrong password, and the goodbye on Disconnect. The password goes to the
 * client and nowhere else.
 */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { MachineState, MqttReadiness, type MqttCommand, type MqttInputs, type MqttPinned } from '#lib/core/crema-core.js';
import { MqttLink, type MqttClientLike, type MqttConnectOptions, type MqttLinkClock, type MqttLinkHost } from './link.svelte.ts';
import { afterDropS } from './link-constants.ts';
import { DEFAULT_PUBLISH } from './settings.svelte.ts';

const ID = 'de1_test';
const PASSWORD = 'tq7m-kd2x-9fhw-p4cz-r8ne';

class FakeClient implements MqttClientLike {
	handlers = new Map<string, ((...args: never[]) => void)[]>();
	published: { topic: string; payload: string; qos: 0 | 1; retain: boolean }[] = [];
	subscribed: Record<string, { qos: 0 | 1; rh?: number }>[] = [];
	ended: boolean | null = null;
	on(event: string, cb: (...args: never[]) => void): this {
		this.handlers.set(event, [...(this.handlers.get(event) ?? []), cb]);
		return this;
	}
	emit(event: string, ...args: unknown[]): void {
		for (const cb of this.handlers.get(event) ?? []) (cb as (...a: unknown[]) => void)(...args);
	}
	publish(topic: string, payload: string, opts: { qos: 0 | 1; retain: boolean }): this {
		this.published.push({ topic, payload, ...opts });
		return this;
	}
	subscribe(topics: Record<string, { qos: 0 | 1; rh?: number }>): this {
		this.subscribed.push(topics);
		return this;
	}
	end(force?: boolean, _opts?: object, cb?: () => void): this {
		this.ended = force ?? false;
		cb?.();
		return this;
	}
	topics(): string[] {
		return this.published.map((p) => p.topic);
	}
}

function fakeClock(): MqttLinkClock & { advance(ms: number): void; nowMs: number } {
	let timers: { at: number; fn: () => void; every?: number; id: number }[] = [];
	let id = 0;
	const clock = {
		nowMs: 1_000_000,
		now: () => clock.nowMs,
		setTimeout: (fn: () => void, ms: number) => {
			timers.push({ at: clock.nowMs + ms, fn, id: ++id });
			return id;
		},
		clearTimeout: (h: unknown) => {
			timers = timers.filter((t) => t.id !== h);
		},
		setInterval: (fn: () => void, ms: number) => {
			timers.push({ at: clock.nowMs + ms, fn, every: ms, id: ++id });
			return id;
		},
		clearInterval: (h: unknown) => {
			timers = timers.filter((t) => t.id !== h);
		},
		advance(ms: number) {
			const end = clock.nowMs + ms;
			for (;;) {
				const next = timers.filter((t) => t.at <= end).sort((a, b) => a.at - b.at)[0];
				if (!next) break;
				clock.nowMs = next.at;
				if (next.every) next.at += next.every;
				else timers = timers.filter((t) => t !== next);
				next.fn();
			}
			clock.nowMs = end;
		}
	};
	return clock;
}

function inputs(state: MachineState, readiness: MqttReadiness, nowMs: number): MqttInputs {
	return { nowMs, connected: true, state, readiness, firmwareUpdate: false, scaleConnected: false, profile: 'Example Profile' };
}

interface Rig {
	link: MqttLink;
	clients: FakeClient[];
	opts: MqttConnectOptions[];
	clock: ReturnType<typeof fakeClock>;
	ran: MqttCommand[];
	logs: string[];
	host: MqttLinkHost & { de1: boolean; yielded: number; state: MachineState; readiness: MqttReadiness; refusal: string | null; pins: MqttPinned[]; recipes: MqttPinned[] };
}

function rig(): Rig {
	const clients: FakeClient[] = [];
	const opts: MqttConnectOptions[] = [];
	const clock = fakeClock();
	const ran: MqttCommand[] = [];
	const logs: string[] = [];
	const host = {
		state: MachineState.Sleep,
		readiness: MqttReadiness.Asleep,
		refusal: null as string | null,
		inputs: (now: number) => inputs(host.state, host.readiness, now),
		machine: () => ({ variant: 'PRO', firmware: '1352', cremaVersion: '0.0.5' }),
		pins: [{ id: 'p-1', name: 'Example Profile', custom: false }],
		recipes: [] as MqttPinned[],
		menus: () => ({ profiles: host.pins, recipes: host.recipes }),
		run: async (c: MqttCommand) => {
			ran.push(c);
			return host.refusal;
		},
		de1: true,
		hasDe1: () => host.de1,
		yielded: 0,
		takenOver: () => void (host.yielded += 1),
		log: (line: string) => logs.push(line)
	};
	const link = new MqttLink(
		async (_url, o) => {
			opts.push(o);
			const c = new FakeClient();
			clients.push(c);
			return c;
		},
		host,
		clock
	);
	return { link, clients, opts, clock, ran, logs, host };
}

const settings = { ...DEFAULT_PUBLISH, commands: true };

async function connected(r: Rig): Promise<FakeClient> {
	r.link.start({ url: 'ws://192.168.1.10:1884', username: 'crema-web', password: PASSWORD, settings, machineId: ID });
	const c = await opened(r, 1);
	c.emit('connect');
	return c;
}

/** Client number `n`, once the link listens to it. */
async function opened(r: Rig, n: number): Promise<FakeClient> {
	await vi.waitFor(() => expect(r.clients[n - 1]?.handlers.has('close')).toBe(true));
	return r.clients[n - 1];
}

async function message(c: FakeClient, topic: string, payload: string, retain: boolean): Promise<void> {
	c.emit('message', topic, new TextEncoder().encode(payload), { retain });
	await Promise.resolve();
	await Promise.resolve();
}

describe('MqttLink', () => {
	let r: Rig;
	beforeEach(() => {
		r = rig();
	});

	it('connects as MQTT 5 with a will, native timers and no logging', async () => {
		await connected(r);
		const o = r.opts[0];
		expect(o.protocolVersion).toBe(5);
		expect(o.timerVariant).toBe('native');
		expect(o.reconnectPeriod).toBe(0);
		expect(o.clientId).toBe(`crema-${ID}`);
		expect(o.username).toBe('crema-web');
		expect(o.password).toBe(PASSWORD);
		expect(o.will).toMatchObject({ topic: `crema/${ID}/availability`, payload: 'offline', retain: true });
	});

	it('announces itself, then subscribes with Retain Handling 2', async () => {
		const c = await connected(r);
		expect(c.published[0]).toMatchObject({ topic: `crema/${ID}/availability`, payload: 'online', retain: true });
		expect(c.topics().some((t) => t.startsWith('homeassistant/'))).toBe(true);
		expect(c.topics()).toContain(`crema/${ID}/state`);
		expect(c.subscribed).toHaveLength(1);
		const subs = c.subscribed[0];
		expect(Object.keys(subs).sort()).toEqual([`crema/${ID}/power/set`, `crema/${ID}/profile/set`, `crema/${ID}/recipe/set`, 'homeassistant/status'].sort());
		for (const opt of Object.values(subs)) expect(opt.rh).toBe(2);
		expect(r.link.status).toMatchObject({ kind: 'connected' });
	});

	it('never runs a retained command', async () => {
		const c = await connected(r);
		await message(c, `crema/${ID}/power/set`, 'ON', true);
		expect(r.ran).toEqual([]);
		await message(c, `crema/${ID}/power/set`, 'ON', false);
		expect(r.ran).toEqual([{ type: 'WakeIfAsleep' }]);
		expect(r.link.lastCommand).toMatchObject({ text: 'power ON', refused: false });
	});

	it('publishes the hub gate\'s refusal as a command_refused event', async () => {
		r.host.refusal = "The DE1 isn't ready for a wake";
		const c = await connected(r);
		c.published = [];
		await message(c, `crema/${ID}/power/set`, 'ON', false);
		expect(r.ran).toEqual([{ type: 'WakeIfAsleep' }]);
		const event = c.published.find((p) => p.topic === `crema/${ID}/event`);
		expect(event).toBeDefined();
		expect(JSON.parse(event!.payload)).toMatchObject({ type: 'command_refused', command: 'power/set', reason: "The DE1 isn't ready for a wake" });
		expect(r.link.lastCommand?.refused).toBe(true);
	});

	it('offers the pinned profiles, again when they change, and runs a pick of one', async () => {
		r.host.state = MachineState.Idle;
		r.host.readiness = MqttReadiness.Ready;
		const c = await connected(r);
		const options = () => c.published.filter((p) => p.topic.endsWith('/profile_select/config')).map((p) => JSON.parse(p.payload).options);
		expect(options()).toEqual([['Example Profile']]);
		r.host.pins = [...r.host.pins, { id: 'p-2', name: 'Other Profile', custom: false }];
		r.clock.advance(1_000);
		expect(options().at(-1)).toEqual(['Example Profile', 'Other Profile']);
		c.published = [];
		await message(c, `crema/${ID}/profile/set`, 'Other Profile', false);
		await message(c, `crema/${ID}/profile/set`, 'Other Profile', true);
		expect(r.ran).toEqual([{ type: 'SelectProfile', content: { id: 'p-2' } }]);
		await message(c, `crema/${ID}/profile/set`, 'Unpinned', false);
		expect(r.ran).toHaveLength(1);
		expect(c.published.map((p) => JSON.parse(p.payload))).toMatchObject([{ type: 'command_refused', command: 'profile/set' }]);
	});

	it('offers the pinned recipes, arms one by its name, and says a refusal on both event topics', async () => {
		const c = await connected(r);
		c.published = [];
		r.host.recipes = [{ id: 'recipe:white', name: 'Placeholder White', custom: true }];
		r.clock.advance(1000);
		expect(c.published.some((p) => p.topic.includes('/select/') && p.payload.includes('Placeholder White'))).toBe(true);
		await message(c, `crema/${ID}/recipe/set`, 'Placeholder White', false);
		expect(r.ran).toEqual([{ type: 'ArmRecipe', content: { id: 'recipe:white' } }]);
		expect(r.link.lastCommand).toMatchObject({ text: 'recipe pick', refused: false });
		r.host.refusal = 'Finish steaming first';
		c.published = [];
		await message(c, `crema/${ID}/recipe/set`, 'Placeholder White', false);
		expect(c.published.filter((p) => p.topic.includes('/event')).map((p) => [p.topic, JSON.parse(p.payload).type])).toEqual(
			expect.arrayContaining([
				[`crema/${ID}/event`, 'command_refused'],
				[`crema/${ID}/event/recipe`, 'recipe_refused']
			])
		);
	});

	it("publishes the core's refusal without running anything", async () => {
		r.host.state = MachineState.Espresso;
		r.host.readiness = MqttReadiness.Brewing;
		const c = await connected(r);
		c.published = [];
		await message(c, `crema/${ID}/power/set`, 'OFF', false);
		expect(r.ran).toEqual([]);
		expect(c.published.map((p) => JSON.parse(p.payload).type)).toEqual(['command_refused']);
	});

	it('hands the core the bytes as received: broken UTF-8 and long payloads are refused', async () => {
		r.host.state = MachineState.Sleep;
		r.host.readiness = MqttReadiness.Asleep;
		const c = await connected(r);
		c.published = [];
		c.emit('message', `crema/${ID}/power/set`, new Uint8Array([0x4f, 0xff, 0x4e]), { retain: false });
		c.emit('message', `crema/${ID}/power/set`, new TextEncoder().encode(`ON${' '.repeat(10_000)}`), { retain: false });
		await vi.waitFor(() => expect(c.published).toHaveLength(2));
		expect(r.ran).toEqual([]);
		expect(c.published.map((p) => JSON.parse(p.payload).reason)).toEqual(["The message isn't valid UTF-8", 'The message is too long']);
	});

	it('retries from 2 s, doubling to 60 s', async () => {
		expect([0, 1, 2, 3, 4, 5, 6, 20].map((n) => afterDropS(null, false, n))).toEqual([2, 4, 8, 16, 32, 60, 60, 60]);
		await connected(r);
		r.clients[0].emit('close');
		expect(r.link.status).toMatchObject({ kind: 'retrying', reason: 'unreachable', inS: 2 });
		r.clock.advance(2000);
		(await opened(r, 2)).emit('close');
		expect(r.link.status).toMatchObject({ kind: 'retrying', reason: 'unreachable', inS: 4 });
	});

	it('stays off a session another Crema took over, unless this tab has the DE1 (#1351)', async () => {
		const c = await connected(r);
		c.emit('disconnect', { reasonCode: 0x8e });
		c.emit('close');
		expect(r.link.status).toMatchObject({ kind: 'retrying', inS: 2 });
		r.clock.advance(2_000);
		const second = await opened(r, 2);
		second.emit('connect');
		r.host.de1 = false;
		// Any other end is retried, with the DE1 or without.
		second.emit('disconnect', { reasonCode: 0x8b });
		second.emit('close');
		expect(r.link.status).toMatchObject({ kind: 'retrying' });
		r.clock.advance(4_000);
		const third = await opened(r, 3);
		third.emit('connect');
		third.emit('disconnect', { reasonCode: 0x8e });
		expect(r.host.yielded).toBe(1);
		expect(r.link.status).toEqual({ kind: 'off' });
		expect(r.link.session).toBeNull();
		third.published = [];
		third.emit('close');
		r.clock.advance(600_000);
		expect(r.clients).toHaveLength(3);
		expect(third.published).toEqual([]);
	});

	it('runs no command from a session that was taken over (#1351)', async () => {
		const c = await connected(r);
		c.emit('disconnect', { reasonCode: 0x8e });
		// Before the socket has closed, and after.
		await message(c, `crema/${ID}/power/set`, 'ON', false);
		c.emit('close');
		await message(c, `crema/${ID}/power/set`, 'ON', false);
		expect(r.ran).toEqual([]);
	});

	it('starts the waits over only after a session that lasted a minute', async () => {
		await connected(r);
		r.clock.advance(5_000);
		r.clients[0].emit('close');
		expect(r.link.status).toMatchObject({ kind: 'retrying', inS: 2 });
		r.clock.advance(2_000);
		const second = await opened(r, 2);
		second.emit('connect');
		r.clock.advance(59_999);
		second.emit('close');
		expect(r.link.status).toMatchObject({ kind: 'retrying', inS: 4 });
		r.clock.advance(4_000);
		const third = await opened(r, 3);
		third.emit('connect');
		r.clock.advance(60_000);
		third.emit('close');
		expect(r.link.status).toMatchObject({ kind: 'retrying', inS: 2 });
	});

	it('says when the broker refuses the sign-in, and keeps retrying', async () => {
		r.link.start({ url: 'ws://192.168.1.10:1884', username: 'crema-web', password: PASSWORD, settings, machineId: ID });
		await opened(r, 1);
		r.clients[0].emit('error', Object.assign(new Error('Connection refused: Not authorized'), { code: 0x87 }));
		r.clients[0].emit('close');
		expect(r.link.status).toMatchObject({ kind: 'retrying', reason: 'wrongPassword', inS: 2 });
		r.clock.advance(2000);
		await opened(r, 2);
	});

	it('says goodbye on Disconnect, and takes the entities out when turned off', async () => {
		const c = await connected(r);
		c.published = [];
		await r.link.stop(true);
		const removal = c.published.filter((p) => p.topic.startsWith('homeassistant/'));
		expect(removal.length).toBeGreaterThan(0);
		expect(removal.every((p) => p.payload === '' && p.retain)).toBe(true);
		expect(c.published.at(-1)).toMatchObject({ topic: `crema/${ID}/availability`, payload: 'offline', retain: true });
		expect(c.ended).toBe(false);
		expect(r.link.status).toEqual({ kind: 'off' });
		// Nothing more after a stop.
		r.clock.advance(120_000);
		expect(r.clients).toHaveLength(1);
	});

	it('never writes the password to a log line', async () => {
		const c = await connected(r);
		await message(c, `crema/${ID}/power/set`, 'ON', true);
		await message(c, `crema/${ID}/power/set`, 'ON', false);
		r.host.refusal = 'Not now';
		await message(c, `crema/${ID}/power/set`, 'ON', false);
		c.emit('error', Object.assign(new Error('Not authorized'), { code: 0x86 }));
		c.emit('close');
		await r.link.stop(false);
		expect(r.logs.length).toBeGreaterThan(0);
		for (const line of r.logs) expect(line).not.toContain(PASSWORD);
	});
});
