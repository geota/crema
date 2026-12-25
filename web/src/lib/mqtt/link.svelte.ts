/**
 * `#lib/mqtt/link.js` — this tab's connection to the user's MQTT broker
 * (#828, spec "Where it lives › Web"). The core says what to publish and what
 * a received message asks; this owns the socket, the timers and the retries.
 *
 *  - MQTT 5 over WebSocket (`mqtt.js`, loaded on first use). The will marks
 *    Crema offline when the tab goes; a Disconnect says so itself.
 *  - On connect: `online`, the discovery set (or its removal with discovery
 *    off), then the subscriptions. The command topics are subscribed with
 *    Retain Handling 2, so the broker doesn't replay a stored command, and
 *    every message's retain flag goes to the core, which never runs a
 *    retained one either way.
 *  - Every second the core's `mqtt_publications` diff: the state (throttled),
 *    the live numbers when opted in, a finished shot once, a machine error
 *    once.
 *  - A lost or refused connection retries after 2 s, doubling to 60 s. A
 *    wrong password keeps retrying at that pace, so a broker isn't hammered.
 *  - Every Crema uses the same client id for a DE1, so the broker keeps one
 *    of them connected (#1351). A session another one took over isn't opened
 *    again from here while this tab doesn't have the DE1.
 *
 * The password is passed to the client and nowhere else: never to the core,
 * never to a log line (`mqtt.js`'s own logging is off).
 */
import {
	haDiscovery,
	haDiscoveryRemoval,
	mqttClientId,
	mqttCommandRefused,
	mqttOnline,
	mqttPublications,
	mqttSubscriptions,
	mqttWill,
	parseMqttCommand
} from '#lib/wasm/de1_wasm.js';
import { afterDropS, mqttLink } from './link-constants.ts';
import type {
	MqttCompletedShot,
	MqttCommand,
	MqttInbound,
	MqttInputs,
	MqttMachine,
	MqttMemory,
	MqttMenus,
	MqttPublished,
	MqttSettings,
	Publication
} from '#lib/core/crema-core.js';

/** The part of an `mqtt.js` client the link uses. */
export interface MqttClientLike {
	on(event: 'connect', cb: () => void): unknown;
	on(event: 'message', cb: (topic: string, payload: Uint8Array, packet: { retain?: boolean }) => void): unknown;
	on(event: 'error', cb: (error: Error & { code?: number }) => void): unknown;
	on(event: 'disconnect', cb: (packet: { reasonCode?: number }) => void): unknown;
	on(event: 'close', cb: () => void): unknown;
	publish(topic: string, payload: string, opts: { qos: 0 | 1; retain: boolean }): unknown;
	subscribe(topics: Record<string, { qos: 0 | 1; rh?: number }>): unknown;
	end(force?: boolean, opts?: object, cb?: () => void): unknown;
}

/** The connect options the link sets. */
export interface MqttConnectOptions {
	protocolVersion: 5;
	clientId: string;
	username?: string;
	password?: string;
	clean: true;
	keepalive: number;
	reconnectPeriod: 0;
	connectTimeout: number;
	queueQoSZero: false;
	resubscribe: false;
	timerVariant: 'native';
	log: () => void;
	will: { topic: string; payload: string; qos: 0 | 1; retain: boolean };
	properties: { maximumPacketSize: number };
}

/** Open a client (production: `mqtt.connect`, loaded on demand). */
export type MqttConnect = (url: string, opts: MqttConnectOptions) => Promise<MqttClientLike>;

/** What the link needs from the app. */
export interface MqttLinkHost {
	/** The machine and Crema now. */
	inputs(nowMs: number): MqttInputs;
	/** The device's model, firmware and Crema's version. */
	machine(): MqttMachine;
	/** The pinned profiles and recipes, in the order Brew lists them: the only ones a hub can pick. */
	menus(): MqttMenus;
	/**
	 * Run a command the core let through.
	 * `null` when it ran, or why it was refused.
	 */
	run(command: MqttCommand): Promise<string | null>;
	/** This tab is connected to the DE1 the topics name. */
	hasDe1(): boolean;
	/** Another Crema has the DE1 and took the session: the link is off, and stays off until it is started again. */
	takenOver(): void;
	/** A line for the event log. Never a username or password. */
	log(line: string): void;
	/** Whether this browser denied local-network access (Chrome's prompt). */
	localNetworkDenied?(): Promise<boolean>;
}

/** Where to connect and as whom. */
export interface MqttLinkConfig {
	readonly url: string;
	readonly username?: string;
	readonly password?: string;
	readonly settings: MqttSettings;
	readonly machineId: string;
}

/** Why the link is waiting to retry. */
export type MqttRetryReason = 'unreachable' | 'wrongPassword' | 'blocked';

export type MqttLinkStatus =
	| { readonly kind: 'off' }
	| { readonly kind: 'connecting' }
	| { readonly kind: 'connected'; readonly entities: number }
	/** `inS`: the wait; `atMs`: when the next try starts, on the link's clock. */
	| { readonly kind: 'retrying'; readonly reason: MqttRetryReason; readonly inS: number; readonly atMs: number };

/** The last command from the hub, for the status line. */
export interface MqttLastCommand {
	readonly text: string;
	readonly atMs: number;
	readonly refused: boolean;
}

/** The clock and timers, replaceable in a test. */
export interface MqttLinkClock {
	now(): number;
	setTimeout(fn: () => void, ms: number): unknown;
	clearTimeout(handle: unknown): void;
	setInterval(fn: () => void, ms: number): unknown;
	clearInterval(handle: unknown): void;
}

const realClock: MqttLinkClock = {
	now: () => Date.now(),
	setTimeout: (fn, ms) => setTimeout(fn, ms),
	clearTimeout: (h) => clearTimeout(h as ReturnType<typeof setTimeout>),
	setInterval: (fn, ms) => setInterval(fn, ms),
	clearInterval: (h) => clearInterval(h as ReturnType<typeof setInterval>)
};

/** How often the core's diff runs while connected. */
const TICK_MS = 1000;
/** CONNACK codes for a bad username or password, or not authorised (3.1.1: 4, 5; 5: 0x86, 0x87). */
const AUTH_CODES = new Set([4, 5, 0x86, 0x87]);

function call<T>(fn: (json: string) => string, request: unknown): T {
	return JSON.parse(fn(JSON.stringify(request))) as T;
}

function words(e: unknown): string {
	return typeof e === 'string' ? e : e instanceof Error ? e.message : 'unknown error';
}

/** `memory` with only what was announced once (the shot, the error): the state goes out again. */
function announced(memory: MqttMemory): MqttMemory {
	return { shotId: memory.shotId, machineError: memory.machineError };
}

/** What the hub asked, in a few words. */
function commandText(command: MqttCommand): string {
	switch (command.type) {
		case 'WakeIfAsleep':
			return 'power ON';
		case 'SleepIfIdle':
			return 'power OFF';
		case 'SelectProfile':
			return 'profile pick';
		case 'ArmRecipe':
			return 'recipe pick';
	}
}

export class MqttLink {
	status = $state.raw<MqttLinkStatus>({ kind: 'off' });
	lastCommand = $state.raw<MqttLastCommand | null>(null);

	/**
	 * The broker session now up, or `null` with none: a command's authority
	 * lasts only while the session it came on does, so a drop and reconnect
	 * ends it too.
	 */
	get session(): number | null {
		return this.#connected ? this.#session : null;
	}

	readonly #connect: MqttConnect;
	readonly #host: MqttLinkHost;
	readonly #clock: MqttLinkClock;
	#config: MqttLinkConfig | null = null;
	#client: MqttClientLike | null = null;
	/** Bumped by every open and stop: a callback from an older client does nothing. */
	#generation = 0;
	#attempt = 0;
	#connected = false;
	#connectedAt = 0;
	/** Bumped at each connect: a session the broker link had. */
	#session = 0;
	#authRefused = false;
	#retryTimer: unknown = null;
	#tick: unknown = null;
	#memory: MqttMemory = {};
	/** The discovery request last published, to republish when it changes. */
	#discoveryKey = '';

	constructor(connect: MqttConnect, host: MqttLinkHost, clock: MqttLinkClock = realClock) {
		this.#connect = connect;
		this.#host = host;
		this.#clock = clock;
	}

	/** Connect with `config`, replacing any connection. */
	start(config: MqttLinkConfig): void {
		this.#close();
		this.#config = config;
		this.#attempt = 0;
		void this.#open();
	}

	/**
	 * Disconnect. Crema reads offline at once (the will only fires on a lost
	 * connection). `remove`: take the entities out of Home Assistant too
	 * (turning MQTT off), not just mark them unavailable.
	 */
	async stop(remove: boolean): Promise<void> {
		const client = this.#connected ? this.#client : null;
		const config = this.#config;
		// Kept from #close's forced end: it gets a goodbye first.
		if (client) this.#client = null;
		this.#close();
		this.#config = null;
		this.status = { kind: 'off' };
		if (!client || !config) return;
		const target = { settings: config.settings, machineId: config.machineId };
		try {
			if (remove && config.settings.discovery) {
				for (const p of call<Publication[]>(haDiscoveryRemoval, target)) this.#send(client, p);
			}
			this.#send(client, call<Publication>(mqttWill, target));
		} catch (e) {
			this.#host.log(`MQTT: couldn't say goodbye (${words(e)})`);
		}
		await new Promise<void>((resolve) => client.end(false, {}, resolve));
	}

	/** The broker session up now was up when a shot finished. */
	upSince(completedAtMs: number): boolean {
		return this.#connected && completedAtMs >= this.#connectedAt;
	}

	/**
	 * Publish a shot that just finished, now or never: one that finished
	 * while the broker was away is dropped, also when it is heard of only
	 * once the broker is back.
	 */
	publishShot(shot: MqttCompletedShot): void {
		if (this.#client && this.#config && this.upSince(shot.completedAtMs)) this.#publishDiff(this.#client, this.#config, shot);
	}

	/** Drop the client and the timers without a word to the broker. */
	#close(): void {
		this.#generation++;
		this.#connected = false;
		if (this.#retryTimer !== null) this.#clock.clearTimeout(this.#retryTimer);
		if (this.#tick !== null) this.#clock.clearInterval(this.#tick);
		this.#retryTimer = null;
		this.#tick = null;
		const client = this.#client;
		this.#client = null;
		client?.end(true);
	}

	async #open(): Promise<void> {
		const config = this.#config;
		if (!config) return;
		const generation = ++this.#generation;
		this.status = { kind: 'connecting' };
		this.#authRefused = false;
		let client: MqttClientLike;
		try {
			const target = { settings: config.settings, machineId: config.machineId };
			const will = call<Publication>(mqttWill, target);
			client = await this.#connect(config.url, {
				protocolVersion: 5,
				clientId: mqttClientId(config.machineId),
				username: config.username,
				password: config.password,
				clean: true,
				keepalive: mqttLink().keepAliveS,
				reconnectPeriod: 0,
				connectTimeout: mqttLink().connectTimeoutS * 1000,
				queueQoSZero: false,
				resubscribe: false,
				// mqtt.js's worker timers need a blob: worker, which the CSP refuses.
				timerVariant: 'native',
				log: () => {},
				will: { topic: will.topic, payload: will.payload, qos: will.qos === 1 ? 1 : 0, retain: will.retain },
				// The broker drops anything bigger rather than send it here.
				properties: { maximumPacketSize: mqttLink().maxPacket }
			});
		} catch (e) {
			if (generation !== this.#generation) return;
			this.#host.log(`MQTT: couldn't start the client (${words(e)})`);
			this.#retry(generation, null);
			return;
		}
		if (generation !== this.#generation) {
			client.end(true);
			return;
		}
		this.#client = client;
		client.on('connect', () => {
			if (generation !== this.#generation) return;
			this.#connected = true;
			this.#session += 1;
			this.#connectedAt = this.#clock.now();
			this.#onConnected(client, config);
		});
		client.on('message', (topic, payload, packet) => {
			// None from a session that is over, whatever still comes.
			if (generation !== this.#generation || this.#client !== client) return;
			void this.#onMessage(client, config, topic, payload, packet.retain === true);
		});
		client.on('error', (error) => {
			if (generation !== this.#generation) return;
			if (typeof error.code === 'number' && AUTH_CODES.has(error.code)) this.#authRefused = true;
		});
		const dropped = (reason: number | null): void => {
			if (generation !== this.#generation || this.#client !== client) return;
			// Only a session that lasted starts the waits over: a broker that
			// keeps dropping Crema isn't asked again every 2 s.
			if (this.#connected && this.#clock.now() - this.#connectedAt >= mqttLink().stableSessionS * 1000) this.#attempt = 0;
			this.#connected = false;
			if (this.#tick !== null) this.#clock.clearInterval(this.#tick);
			this.#tick = null;
			this.#client = null;
			client.end(true);
			this.#retry(generation, reason);
		};
		// The broker says why it ends a session, then closes the socket.
		client.on('disconnect', (packet) => dropped(packet.reasonCode ?? null));
		client.on('close', () => dropped(null));
	}

	/** Connect again after a wait, or stay off when another Crema publishes. `reason`: the broker's, if it gave one. */
	#retry(generation: number, dropReason: number | null): void {
		const delay = afterDropS(dropReason, this.#host.hasDe1(), this.#attempt++);
		if (delay === null) {
			this.#config = null;
			this.status = { kind: 'off' };
			this.#host.log(`MQTT: ${mqttLink().anotherPublishes}`);
			this.#host.takenOver();
			return;
		}
		const reason: MqttRetryReason = this.#authRefused ? 'wrongPassword' : 'unreachable';
		const atMs = this.#clock.now() + delay * 1000;
		this.status = { kind: 'retrying', reason, inS: delay, atMs };
		this.#host.log(reason === 'wrongPassword' ? 'MQTT: the broker refused the sign-in' : `MQTT: can't reach the broker, retrying in ${delay} s`);
		if (reason === 'unreachable' && this.#host.localNetworkDenied) {
			void this.#host.localNetworkDenied().then((denied) => {
				if (denied && generation === this.#generation && this.status.kind === 'retrying') {
					this.status = { kind: 'retrying', reason: 'blocked', inS: delay, atMs };
				}
			}, () => undefined);
		}
		this.#retryTimer = this.#clock.setTimeout(() => {
			this.#retryTimer = null;
			if (generation === this.#generation) void this.#open();
		}, delay * 1000);
	}

	#onConnected(client: MqttClientLike, config: MqttLinkConfig): void {
		const target = { settings: config.settings, machineId: config.machineId };
		try {
			this.#send(client, call<Publication>(mqttOnline, target));
			const entities = this.#publishDiscovery(client, config);
			// Retain Handling 2: the broker sends nothing stored at subscribe.
			// A command topic's stored message would be a stale command; Home
			// Assistant's status needs none, as discovery was just published.
			const topics = call<string[]>(mqttSubscriptions, target);
			if (topics.length > 0) client.subscribe(Object.fromEntries(topics.map((t) => [t, { qos: 0 as const, rh: 2 }])));
			this.status = { kind: 'connected', entities };
			this.#host.log(`MQTT: connected, ${entities} entities published`);
		} catch (e) {
			this.#host.log(`MQTT: couldn't publish (${words(e)})`);
		}
		// The state goes out at once, then on the core's throttle. The shot
		// and the error already announced stay announced.
		this.#memory = announced(this.#memory);
		this.#publishDiff(client, config);
		this.#tick = this.#clock.setInterval(() => {
			if (this.#client === client && this.#connected) this.#publishDiff(client, config);
		}, TICK_MS);
	}

	/** The discovery set (or its removal with discovery off). The entity count. */
	#publishDiscovery(client: MqttClientLike, config: MqttLinkConfig): number {
		const request = {
			settings: config.settings,
			machineId: config.machineId,
			machine: this.#host.machine(),
			pinned: this.#host.menus()
		};
		this.#discoveryKey = JSON.stringify(request);
		const set = config.settings.discovery
			? call<Publication[]>(haDiscovery, request)
			: call<Publication[]>(haDiscoveryRemoval, { settings: config.settings, machineId: config.machineId });
		for (const p of set) this.#send(client, p);
		return set.filter((p) => p.payload.length > 0).length;
	}

	#publishDiff(client: MqttClientLike, config: MqttLinkConfig, completedShot?: MqttCompletedShot): void {
		try {
			if (config.settings.discovery) {
				const key = JSON.stringify({
					settings: config.settings,
					machineId: config.machineId,
					machine: this.#host.machine(),
					pinned: this.#host.menus()
				});
				// The DE1's model or firmware changed, or what a hub can pick did.
				if (key !== this.#discoveryKey) {
					const entities = this.#publishDiscovery(client, config);
					if (this.status.kind === 'connected') this.status = { kind: 'connected', entities };
				}
			}
			const out = call<MqttPublished>(mqttPublications, {
				settings: config.settings,
				machineId: config.machineId,
				memory: this.#memory,
				inputs: { ...this.#host.inputs(this.#clock.now()), completedShot }
			});
			this.#memory = out.memory;
			for (const p of out.publications) this.#send(client, p);
		} catch (e) {
			this.#host.log(`MQTT: couldn't publish (${words(e)})`);
		}
	}

	async #onMessage(client: MqttClientLike, config: MqttLinkConfig, topic: string, payload: Uint8Array, retained: boolean): Promise<void> {
		// The bytes as received, undecoded: the core alone decodes them,
		// strictly. Past its cap only the length matters, so at most one byte
		// more crosses the bridge, for the core to refuse unread.
		const bytes = Array.from(payload.subarray(0, mqttLink().maxPayload + 1));
		let inbound: MqttInbound;
		try {
			inbound = call<MqttInbound>(parseMqttCommand, {
				settings: config.settings,
				machineId: config.machineId,
				inputs: this.#host.inputs(this.#clock.now()),
				pinned: this.#host.menus(),
				topic,
				payload: bytes,
				retained
			});
		} catch (e) {
			this.#host.log(`MQTT: couldn't read a message (${words(e)})`);
			return;
		}
		switch (inbound.type) {
			case 'Run': {
				const what = commandText(inbound.content.command);
				const refusal = await this.#host.run(inbound.content.command);
				if (refusal === null) {
					this.lastCommand = { text: what, atMs: this.#clock.now(), refused: false };
					this.#host.log(`MQTT: ${what} from your hub`);
					return;
				}
				this.lastCommand = { text: `${what} refused: ${refusal}`, atMs: this.#clock.now(), refused: true };
				this.#host.log(`MQTT: refused ${what} (${refusal})`);
				try {
					const said = call<Publication[]>(mqttCommandRefused, {
						settings: config.settings,
						machineId: config.machineId,
						topic,
						reason: refusal
					});
					if (this.#client === client) for (const p of said) this.#send(client, p);
				} catch (e) {
					this.#host.log(`MQTT: couldn't publish (${words(e)})`);
				}
				return;
			}
			case 'Refused':
				this.lastCommand = { text: `refused: ${inbound.content.reason}`, atMs: this.#clock.now(), refused: true };
				this.#host.log(`MQTT: refused a command (${inbound.content.reason})`);
				for (const p of inbound.content.publications) this.#send(client, p);
				return;
			case 'Ignored':
				this.#host.log(`MQTT: ${inbound.content.reason}`);
				return;
			case 'HomeAssistantOnline':
				// Home Assistant restarted: announce again, and the state with it.
				try {
					this.#publishDiscovery(client, config);
					this.#memory = announced(this.#memory);
					this.#publishDiff(client, config);
				} catch (e) {
					this.#host.log(`MQTT: couldn't publish (${words(e)})`);
				}
				return;
			case 'Unchanged':
			case 'NotOurs':
				return;
		}
	}

	#send(client: MqttClientLike, p: Publication): void {
		client.publish(p.topic, p.payload, { qos: p.qos === 1 ? 1 : 0, retain: p.retain });
	}
}

/** The production client: `mqtt.js`, loaded the first time it's needed. */
export const connectMqtt: MqttConnect = async (url, opts) => {
	const { connect } = await import('mqtt');
	return connect(url, opts) as unknown as MqttClientLike;
};
