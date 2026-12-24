/**
 * `#lib/mqtt/settings.js` — this browser's MQTT settings (#828): whether it
 * publishes, the broker address, how it signs in, and what it publishes.
 *
 * Device-local, like the webhook URL: a broker on this Wi-Fi is this
 * browser's own business. A backup carries them for this shell only, and a
 * restore leaves MQTT off (#1296), as on Android. Never relayed. The password
 * is not here: `./credentials` keeps it.
 */
import type { MqttSettings } from '#lib/core/crema-core.js';
import { mqttSettingsCheck } from '#lib/wasm/de1_wasm.js';
import { brokerCarry } from './broker-carry.ts';
import { brokerUrlVerdict } from './broker-url.ts';
import { passwordVault } from './credentials.ts';
import { readStore, writeStore } from '#lib/utils/storage.js';

/** How this browser signs in to the broker (B4). */
export type MqttSignIn = 'generated' | 'own' | 'none';

/** The username a password Crema makes goes with, on web (the core's `USERNAME_WEB`). */
export const WEB_USERNAME = 'crema-web';

export interface MqttShellSettings {
	/** Publish while this tab is open (the Connect / Disconnect choice). */
	readonly enabled: boolean;
	/** The broker's WebSocket address (`./broker-url`). */
	readonly url: string;
	readonly signIn: MqttSignIn;
	/** The username for an own sign-in; `crema-web` for a generated one. */
	readonly username: string;
	/** Keep the password on this browser, wrapped (`./credentials`). */
	readonly remember: boolean;
	/** What the core publishes and whether commands run (B5: off). */
	readonly publish: MqttSettings;
}

/** The core's defaults (`MqttSettings::default`). */
export const DEFAULT_PUBLISH: MqttSettings = Object.freeze({
	baseTopic: 'crema',
	discovery: true,
	discoveryPrefix: 'homeassistant',
	entityPrefix: 'decent_de1_',
	live: false,
	commands: false,
	profilePicks: false,
	includeNames: true
});

export const DEFAULT_MQTT_SETTINGS: MqttShellSettings = Object.freeze({
	enabled: false,
	url: '',
	signIn: 'generated',
	username: '',
	remember: false,
	publish: DEFAULT_PUBLISH
});

/** The localStorage key. `crema.`-prefixed, so a factory reset removes it. */
export const MQTT_SETTINGS_KEY = 'crema.mqtt.v1';

const SIGN_INS: readonly MqttSignIn[] = ['generated', 'own', 'none'];

function bool(v: unknown, fallback: boolean): boolean {
	return typeof v === 'boolean' ? v : fallback;
}

function text(v: unknown, fallback: string, max: number): string {
	return typeof v === 'string' && v.length <= max ? v : fallback;
}

/** Why the core refuses `settings` (a bad base topic or prefix), or `null`. */
export function publishSettingsProblem(settings: MqttSettings): string | null {
	try {
		mqttSettingsCheck(JSON.stringify(settings));
		return null;
	} catch (e) {
		return typeof e === 'string' ? e : e instanceof Error ? e.message : 'Not valid';
	}
}

/** Any stored value, read field by field; anything unknown is the default. */
export function mqttSettingsOf(raw: unknown): MqttShellSettings {
	const d = DEFAULT_MQTT_SETTINGS;
	if (raw === null || typeof raw !== 'object' || Array.isArray(raw)) return d;
	const r = raw as Record<string, unknown>;
	const p = (r.publish !== null && typeof r.publish === 'object' && !Array.isArray(r.publish) ? r.publish : {}) as Record<string, unknown>;
	const dp = DEFAULT_PUBLISH;
	const publish: MqttSettings = {
		baseTopic: text(p.baseTopic, dp.baseTopic, 64),
		discovery: bool(p.discovery, dp.discovery),
		discoveryPrefix: text(p.discoveryPrefix, dp.discoveryPrefix, 64),
		entityPrefix: text(p.entityPrefix, dp.entityPrefix, 64),
		live: bool(p.live, dp.live),
		commands: bool(p.commands, dp.commands),
		// Not a choice: never read from what was stored.
		profilePicks: dp.profilePicks,
		includeNames: bool(p.includeNames, dp.includeNames)
	};
	return {
		enabled: bool(r.enabled, d.enabled),
		url: text(r.url, d.url, 2048),
		signIn: SIGN_INS.includes(r.signIn as MqttSignIn) ? (r.signIn as MqttSignIn) : d.signIn,
		username: text(r.username, d.username, 256),
		remember: bool(r.remember, d.remember),
		// A hand-edited topic the core refuses reads as the defaults.
		publish: publishSettingsProblem(publish) === null ? publish : dp
	};
}

/** What a backup carries (#1296), by name: a new field stays out until it is listed. */
export type MqttBackup = Pick<MqttShellSettings, 'url' | 'signIn' | 'username' | 'publish'>;

/**
 * The settings for a backup, or `null` when MQTT was never set up here.
 * Never the password, and nothing that is a decision for this browser:
 * whether MQTT is on, and whether the password is remembered.
 */
export function mqttForBackup(s: MqttShellSettings = getMqttSettings().current): MqttBackup | null {
	const d = DEFAULT_MQTT_SETTINGS;
	const backup: MqttBackup = {
		// An address the page would refuse can hold a sign-in, and a query a token: left out.
		url: brokerUrlVerdict(s.url).ok ? s.url.trim().split(/[?#]/)[0] : '',
		signIn: s.signIn,
		username: s.username,
		publish: s.publish
	};
	const unset =
		backup.url === d.url &&
		backup.signIn === d.signIn &&
		backup.username === d.username &&
		(Object.keys(d.publish) as (keyof MqttSettings)[]).every((k) => backup.publish[k] === d.publish[k]);
	return unset ? null : backup;
}

/**
 * `next` after `was`, with commands off when it names another broker or
 * stops signing in: they were allowed for the one before (#827).
 */
function commandsForBroker(was: MqttShellSettings, next: MqttShellSettings): MqttShellSettings {
	if (!next.publish.commands || (was.url === next.url && was.signIn === next.signIn)) return next;
	if (brokerCarry(was.url, next.url, was.signIn !== 'none', next.signIn !== 'none').commands) return next;
	return { ...next, publish: { ...next.publish, commands: false } };
}

/**
 * This browser's MQTT settings, reactive. One value for every tab: a change
 * in one tab reaches the others at once (the `storage` event), so turning
 * commands off in any tab turns them off in the tab that runs MQTT.
 *
 * It fails closed: MQTT or commands turned off here stay off in this tab
 * even when the save fails, whatever the stored record still says, until the
 * user turns them on here (#1295 review).
 */
export class MqttSettingsStore {
	current = $state.raw<MqttShellSettings>(DEFAULT_MQTT_SETTINGS);

	/** Turned off here, but the record may still say on: the save failed. */
	#heldOff = { enabled: false, commands: false };

	readonly #listeners = new Set<() => void>();

	constructor() {
		this.current = this.#read();
		if (typeof window !== 'undefined') {
			// Another tab saved them (or cleared storage: `key` null).
			window.addEventListener('storage', (e) => {
				if (e.key !== null && e.key !== MQTT_SETTINGS_KEY) return;
				this.current = this.#read();
				this.#notify();
			});
		}
	}

	#read(): MqttShellSettings {
		const read = readStore<unknown>(MQTT_SETTINGS_KEY, { what: 'home automation settings' });
		const stored = mqttSettingsOf(read.kind === 'loaded' ? read.value : null);
		return {
			...stored,
			enabled: stored.enabled && !this.#heldOff.enabled,
			publish: { ...stored.publish, commands: stored.publish.commands && !this.#heldOff.commands }
		};
	}

	/** Hear every change, this tab's and other tabs'. Returns the unsubscribe. */
	onChange(listener: () => void): () => void {
		this.#listeners.add(listener);
		return () => this.#listeners.delete(listener);
	}

	#notify(): void {
		for (const l of this.#listeners) l();
	}

	/**
	 * Change some fields and save. Field-level: the change goes over the
	 * record as stored now, never over this tab's copy, so an edit here can't
	 * put back a field another tab just changed (commands turned off in one
	 * tab stay off when another saves a different field, #1295 review).
	 * False when the save failed.
	 */
	update(change: Partial<Omit<MqttShellSettings, 'publish'>> & { publish?: Partial<MqttSettings> }): boolean {
		const stored = this.#read();
		const asked = mqttSettingsOf({
			...stored,
			...change,
			publish: { ...stored.publish, ...change.publish }
		});
		const next = commandsForBroker(stored, asked);
		this.current = next;
		const saved = writeStore(MQTT_SETTINGS_KEY, next) === 'ok';
		// Saved: the record says it. Not saved: what is off here stays off,
		// and only this change turning it on lifts that.
		const held = (was: boolean, set: boolean | undefined): boolean => !saved && (set === undefined ? was : !set);
		this.#heldOff = {
			enabled: held(this.#heldOff.enabled, change.enabled),
			commands: held(this.#heldOff.commands, next === asked ? change.publish?.commands : false)
		};
		this.#notify();
		return saved;
	}

	/**
	 * A backup's settings, over this browser's (#1296): MQTT goes off and
	 * nothing connects, and commands stay on only if they are on here for the
	 * same broker, so a restore turns neither on. A password kept for another
	 * kind of sign-in is forgotten, as on the page. False when the save failed.
	 */
	restore(raw: unknown): boolean {
		const was = this.#read();
		const { url, signIn, username, publish } = mqttSettingsOf(raw);
		const saved = this.update({
			enabled: false,
			url,
			signIn,
			username,
			publish: { ...publish, commands: publish.commands && was.publish.commands }
		});
		if (signIn !== was.signIn) passwordVault.forget();
		return saved;
	}
}

let store: MqttSettingsStore | null = null;

/** The one store for this tab. */
export function getMqttSettings(): MqttSettingsStore {
	store ??= new MqttSettingsStore();
	return store;
}

/** Test seam: forget the store so the next read loads again. */
export function resetMqttSettingsForTest(): void {
	store = null;
}
