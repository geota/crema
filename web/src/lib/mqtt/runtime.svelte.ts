/**
 * `#lib/mqtt/runtime.js` — this tab's MQTT, wired to the app (#828): it
 * reads the settings and the password, works out the DE1's id, and starts or
 * stops the {@link MqttLink}. Only while the tab is open; and never when this
 * browser is a remote of a hub (the web has no remote mode yet: when it gets
 * one, `attach` must not be called for it).
 *
 * The link is bound to the DE1 it was started for. While a different DE1 is
 * connected (or none), its topics read the machine as disconnected and its
 * commands are refused, and the link restarts under the connected DE1's id
 * within a few seconds. With no DE1 connected it keeps the last id, so Home
 * Assistant sees Crema online and the DE1 disconnected.
 */
import { MmrRegister, type MqttCompletedShot, type MqttLastShot, type MqttMachine, type MqttPinnedProfile } from '#lib/core/crema-core.js';
import { mqttMachineId } from '#lib/wasm/de1_wasm.js';
import type { CremaApp } from '#lib/state/index.js';
import { waterTankMl, waterTankPercent } from '#lib/state/ui-state.svelte.js';
import { getBeanStore } from '#lib/bean/store.svelte.js';
import { getMaintenanceStore } from '#lib/maintenance/store.svelte.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { decentModelName } from '#lib/decent/shot-record.js';
import { readLastDevices } from '#lib/ble/launch-reconnect.js';
import { brokerUrlVerdict } from './broker-url.ts';
import { passwordVault, type PasswordVault } from './credentials.ts';
import { mqttInputs } from './inputs.ts';
import { connectMqtt, MqttLink, type MqttConnect, type MqttLinkHost } from './link.svelte.ts';
import { runHubCommand } from './commands.ts';
import { getMqttSettings, WEB_USERNAME, type MqttSettingsStore } from './settings.svelte.ts';

/** Why the link isn't running although MQTT is on. */
export type MqttWaiting = 'password' | 'de1' | 'address' | null;

/** How often to check which DE1 is connected. */
const ID_POLL_MS = 3000;

/** The DE1's id for the topics: its serial, else this browser's id for it; `null` until the DE1 has said which. */
export function de1MachineId(app: CremaApp): string | null {
	const snap = app.state.current;
	if (snap.de1State !== 'ready') return null;
	const info = snap.de1MachineInfo;
	// Not read yet: wait, so the id doesn't change once it is.
	if (!(MmrRegister.SerialNumber in info)) return null;
	const serial = info[MmrRegister.SerialNumber];
	const ble = readLastDevices().de1?.id ?? null;
	const request = { serial: serial != null && serial > 0 ? String(serial) : null, bleAddress: ble };
	try {
		return JSON.parse(mqttMachineId(JSON.stringify(request))) as string;
	} catch {
		return null;
	}
}

export class MqttRuntime {
	readonly link: MqttLink;
	waiting = $state<MqttWaiting>(null);

	readonly #settings: () => MqttSettingsStore;
	readonly #vault: PasswordVault;
	#app: CremaApp | null = null;
	/** The id the link runs with: the DE1 it was started for. */
	#machineId: string | null = null;
	#idPoll: ReturnType<typeof setInterval> | null = null;
	#lastShot: MqttLastShot | null = null;
	#machine: MqttMachine | null = null;
	#completedShot: MqttCompletedShot | null = null;
	/** The config the link runs with, to restart only on a change. */
	#running = '';
	#applying: Promise<void> = Promise.resolve();

	constructor(connect: MqttConnect = connectMqtt, settings: () => MqttSettingsStore = getMqttSettings, vault: PasswordVault = passwordVault) {
		this.#settings = settings;
		this.#vault = vault;
		this.link = new MqttLink(connect, this.#host());
	}

	/** Start publishing for `app` when the settings say so. Returns the detach. */
	attach(app: CremaApp): () => void {
		this.#app = app;
		void this.apply();
		return () => {
			this.#app = null;
			this.#stopPolling();
			void this.link.stop(false);
			this.#running = '';
		};
	}

	/** A shot this tab finished whose webhook fires: the `shot` topic and the state's last shot. */
	noteShot(shot: MqttCompletedShot): void {
		this.#completedShot = shot;
		this.#lastShot = { yieldG: shot.yieldG, durationS: shot.durationS, profile: shot.profile, endedAt: shot.endedAt };
	}

	/**
	 * Bring the link in line with the settings: start, restart or stop it.
	 * `remove`: when stopping, take the entities out of Home Assistant too.
	 */
	apply(remove = false): Promise<void> {
		this.#applying = this.#applying.then(() => this.#apply(remove)).catch(() => undefined);
		return this.#applying;
	}

	async #apply(remove: boolean): Promise<void> {
		const s = this.#settings().current;
		const app = this.#app;
		if (!app || !s.enabled) {
			this.waiting = null;
			this.#stopPolling();
			if (this.#running !== '' || this.link.status.kind !== 'off') await this.link.stop(remove);
			this.#running = '';
			return;
		}
		const verdict = brokerUrlVerdict(s.url);
		if (!verdict.ok) return this.#wait('address');
		const password = s.signIn === 'none' ? null : await this.#vault.load();
		if (s.signIn !== 'none' && !password) return this.#wait('password');
		// The connected DE1's id; with none connected, the last one's, for its
		// availability only (`#bound` keeps its commands and numbers out).
		const machineId = de1MachineId(app) ?? this.#machineId;
		this.#pollForId();
		if (!machineId) return this.#wait('de1');
		if (machineId !== this.#machineId) this.#machine = null;
		this.#machineId = machineId;
		this.waiting = null;
		const username = s.signIn === 'generated' ? WEB_USERNAME : s.signIn === 'own' ? s.username : undefined;
		// Compared without the password, so it never sits in a string we keep.
		const key = JSON.stringify({ url: verdict.url, signIn: s.signIn, username, remember: s.remember, publish: s.publish, machineId });
		if (key === this.#running && this.link.status.kind !== 'off') return;
		this.#running = key;
		this.link.start({ url: verdict.url, username, password: password ?? undefined, settings: s.publish, machineId });
	}

	async #wait(why: Exclude<MqttWaiting, null>): Promise<void> {
		this.waiting = why;
		if (this.link.status.kind !== 'off') await this.link.stop(false);
		this.#running = '';
	}

	/** Restart under the connected DE1's id once it differs from the link's. */
	#pollForId(): void {
		if (this.#idPoll !== null) return;
		this.#idPoll = setInterval(() => {
			const id = this.#app ? de1MachineId(this.#app) : null;
			if (id !== null && id !== this.#machineId) void this.apply();
		}, ID_POLL_MS);
	}

	/**
	 * Whether a command taken now may still be written: commands still on,
	 * the same link config and broker session, and the same DE1 (spec,
	 * Commands: nothing from MQTT outlives the switch or the link).
	 */
	#authority(app: CremaApp): () => boolean {
		const running = this.#running;
		const session = this.link.session;
		return () =>
			session !== null &&
			this.#app === app &&
			this.#running === running &&
			this.link.session === session &&
			this.#settings().current.enabled &&
			this.#settings().current.publish.commands &&
			this.#bound(app);
	}

	/** The connected DE1 is the one the link runs for. */
	#bound(app: CremaApp): boolean {
		return this.#machineId !== null && de1MachineId(app) === this.#machineId;
	}

	#stopPolling(): void {
		if (this.#idPoll !== null) clearInterval(this.#idPoll);
		this.#idPoll = null;
	}

	#host(): MqttLinkHost {
		return {
			inputs: (nowMs) => {
				const app = this.#app;
				if (!app) throw new Error('not attached');
				// Another DE1, or none: this machine's topics read it disconnected.
				const snap = this.#bound(app) ? app.state.current : { ...app.state.current, de1State: 'idle' as const };
				let readout = null;
				try {
					readout = getMaintenanceStore().readout;
				} catch {
					readout = null;
				}
				return mqttInputs(snap, {
					nowMs,
					firmwareUpdate: app.firmware.running || app.firmware.holdsLink,
					bean: getBeanStore().activeBean?.name ?? null,
					descaleDue: readout ? !readout.descaleOk : null,
					filterDue: readout ? !readout.filterOk : null,
					lastShot: this.#lastShot,
					completedShot: this.#completedShot,
					tank: { ml: waterTankMl(snap.waterLevel), pct: waterTankPercent(snap.waterLevel), mm: snap.waterLevel }
				});
			},
			pinned: (): MqttPinnedProfile[] =>
				getProfileStore()
					.all.filter((p) => p.pinned)
					.map((p) => ({ id: p.id, name: p.name })),
			machine: (): MqttMachine => {
				// The bound DE1's model and firmware, kept while it's away so
				// the device in Home Assistant doesn't change under it.
				const app = this.#app;
				if (!app || !this.#bound(app)) return this.#machine ?? { cremaVersion: __APP_VERSION__ };
				const snap = app.state.current;
				const model = decentModelName(snap.de1MachineInfo[MmrRegister.MachineModel]);
				this.#machine = {
					variant: model?.startsWith('DE1') ? model.slice(3) || undefined : undefined,
					firmware: snap.de1Firmware ?? undefined,
					cremaVersion: __APP_VERSION__
				};
				return this.#machine;
			},
			run: async (command) => {
				const app = this.#app;
				if (!app) return "Crema isn't ready";
				// Never drive a DE1 other than the one these topics name.
				if (!this.#bound(app)) return "The DE1 isn't connected";
				return runHubCommand(command, app, undefined, this.#authority(app));
			},
			log: (line) => this.#app?.state.log(line),
			localNetworkDenied: async () => {
				try {
					const status = await navigator.permissions.query({ name: 'local-network-access' as PermissionName });
					return status.state === 'denied';
				} catch {
					return false;
				}
			}
		};
	}
}

let runtime: MqttRuntime | null = null;

/** The tab's one runtime. */
export function getMqttRuntime(): MqttRuntime {
	runtime ??= new MqttRuntime();
	return runtime;
}
