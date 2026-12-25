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
 *
 * The id is this tab's own: from the DE1 this tab's Bluetooth link is
 * connected to, never from what's stored. Changed settings apply at once,
 * and while they are being applied (a remembered password unwrapping) every
 * command is refused.
 */
import { MmrRegister, type MqttCompletedShot, type MqttLastShot, type MqttMachine } from '#lib/core/crema-core.js';
import { mqttMachineId } from '#lib/wasm/de1_wasm.js';
import type { CremaApp } from '#lib/state/index.js';
import { waterTankMl, waterTankPercent } from '#lib/state/ui-state.svelte.js';
import { getBeanStore } from '#lib/bean/store.svelte.js';
import { pickProfileForHub } from '#lib/brew/load-verdict.js';
import { armRecipeForHub } from '#lib/brew/hub-recipe.svelte.js';
import { getRecipeStore } from '#lib/brew/recipes.svelte.js';
import { bootedRecipeApp } from '#lib/state/app-boot.svelte.js';
import { getProfileStore } from '#lib/profiles/index.js';
import { getMaintenanceStore } from '#lib/maintenance/store.svelte.js';
import { decentModelName } from '#lib/decent/shot-record.js';
import { brokerUrlVerdict } from './broker-url.ts';
import { passwordVault, type PasswordVault } from './credentials.ts';
import { mqttInputs } from './inputs.ts';
import { connectMqtt, MqttLink, type MqttConnect, type MqttLinkHost } from './link.svelte.ts';
import { runHubCommand } from './commands.ts';
import { mqttLink } from './link-constants.ts';
import { getMqttSettings, WEB_USERNAME, type MqttSettingsStore } from './settings.svelte.ts';

/** Why the link isn't running although MQTT is on. */
export type MqttWaiting = 'password' | 'de1' | 'address' | 'takenOver' | null;

/** How often to check which DE1 is connected. */

/**
 * The DE1's id for the topics: its serial, else this browser's id for the
 * device this tab's link is connected to; `null` until the DE1 has said
 * which. Never another tab's DE1 (#1295 review).
 */
export function de1MachineId(app: CremaApp): string | null {
	const snap = app.state.current;
	if (snap.de1State !== 'ready') return null;
	const info = snap.de1MachineInfo;
	// Not read yet: wait, so the id doesn't change once it is.
	if (!(MmrRegister.SerialNumber in info)) return null;
	const serial = info[MmrRegister.SerialNumber];
	const ble = app.de1LinkId();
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
	/**
	 * Another Crema has the DE1 and publishes it (#1351): this tab connects to
	 * the broker again only once it has a DE1, whatever is changed meanwhile.
	 */
	#yielded = false;
	/** The config the link runs with, to restart only on a change. */
	#running = '';
	#applying: Promise<void> = Promise.resolve();
	/** Applies queued or running: every command is refused meanwhile. */
	#pending = 0;
	/** Whether MQTT was on at the last settings change: turning it off removes the entities. */
	#wasEnabled = false;
	#unsubscribe: (() => void) | null = null;

	constructor(connect: MqttConnect = connectMqtt, settings: () => MqttSettingsStore = getMqttSettings, vault: PasswordVault = passwordVault) {
		this.#settings = settings;
		this.#vault = vault;
		this.link = new MqttLink(connect, this.#host());
	}

	/** Start publishing for `app` when the settings say so. Returns the detach. */
	attach(app: CremaApp): () => void {
		this.#app = app;
		this.#wasEnabled = this.#settings().current.enabled;
		// Every change, from this tab or another, applies at once. Turning
		// MQTT off (anywhere) takes the entities out of Home Assistant.
		this.#unsubscribe = this.#settings().onChange(() => {
			const enabled = this.#settings().current.enabled;
			const remove = this.#wasEnabled && !enabled;
			this.#wasEnabled = enabled;
			void this.apply(remove);
		});
		void this.apply();
		return () => {
			this.#unsubscribe?.();
			this.#unsubscribe = null;
			this.#app = null;
			this.#stopPolling();
			void this.link.stop(false);
			this.#running = '';
			this.#forgetShots();
		};
	}

	/** Erase all data: off for good, and, when connected, the entities out of Home Assistant. */
	async erase(): Promise<void> {
		this.#unsubscribe?.();
		this.#unsubscribe = null;
		this.#app = null;
		await this.apply(true);
	}

	/**
	 * A shot this tab finished whose webhook fires: the `shot` topic and the
	 * state's last shot. Only one that finished while the link is connected,
	 * for the DE1 it publishes: a shot from while MQTT was off, or from
	 * another DE1, is never announced later (#1295 review), nor one heard of
	 * only once the broker is back.
	 */
	noteShot(shot: MqttCompletedShot): void {
		const app = this.#app;
		if (!app || !this.link.upSince(shot.completedAtMs) || !this.#bound(app)) return;
		this.#lastShot = { yieldG: shot.yieldG, durationS: shot.durationS, profile: shot.profile, endedAt: new Date(shot.completedAtMs).toISOString() };
		this.link.publishShot(shot);
	}

	#forgetShots(): void {
		this.#lastShot = null;
	}

	/**
	 * Bring the link in line with the settings: start, restart or stop it.
	 * `remove`: when stopping, take the entities out of Home Assistant too.
	 * `restart`: connect again even if nothing it compares changed (Connect
	 * with a new password).
	 */
	apply(remove = false, restart = false): Promise<void> {
		this.#pending += 1;
		this.#applying = this.#applying
			.then(() => this.#apply(remove, restart))
			.catch(() => undefined)
			.finally(() => (this.#pending -= 1));
		return this.#applying;
	}

	async #apply(remove: boolean, restart: boolean): Promise<void> {
		const s = this.#settings().current;
		const app = this.#app;
		if (!app || !s.enabled) {
			this.waiting = null;
			this.#stopPolling();
			if (this.#running !== '' || this.link.status.kind !== 'off') await this.link.stop(remove);
			this.#running = '';
			this.#forgetShots();
			return;
		}
		const verdict = brokerUrlVerdict(s.url);
		if (!verdict.ok) return this.#wait('address');
		// Only the password confirmed for this broker: a new address gets
		// none until Connect confirms the sign-in for it.
		const password = s.signIn === 'none' ? null : await this.#vault.load(verdict.url);
		if (s.signIn !== 'none' && !password) return this.#wait('password');
		// The connected DE1's id; with none connected, the last one's, for its
		// availability only (`#bound` keeps its commands and numbers out).
		const machineId = de1MachineId(app) ?? this.#machineId;
		this.#pollForId();
		if (!machineId) return this.#wait('de1');
		if (de1MachineId(app) !== null) this.#yielded = false;
		if (this.#yielded) return this.#wait('takenOver');
		if (machineId !== this.#machineId) {
			this.#machine = null;
			this.#forgetShots();
		}
		this.#machineId = machineId;
		this.waiting = null;
		const username = s.signIn === 'generated' ? WEB_USERNAME : s.signIn === 'own' ? s.username : undefined;
		// Compared without the password, so it never sits in a string we keep.
		const key = JSON.stringify({ url: verdict.url, signIn: s.signIn, username, publish: s.publish, machineId });
		if (key === this.#running && !restart && this.link.status.kind !== 'off') return;
		// A new broker connection starts with no shots: one made for the
		// last broker (or connection) is never sent to this one (#1295 review).
		if (key !== this.#running || restart) this.#forgetShots();
		this.#running = key;
		this.link.start({ url: verdict.url, username, password: password ?? undefined, settings: s.publish, machineId });
	}

	async #wait(why: Exclude<MqttWaiting, null>): Promise<void> {
		this.waiting = why;
		if (this.link.status.kind !== 'off') await this.link.stop(false);
		this.#running = '';
		this.#forgetShots();
	}

	/** Restart under the connected DE1's id once it differs from the link's, or once this tab has a DE1 again. */
	#pollForId(): void {
		if (this.#idPoll !== null) return;
		this.#idPoll = setInterval(() => {
			const id = this.#app ? de1MachineId(this.#app) : null;
			if (id !== null && (id !== this.#machineId || this.#yielded)) void this.apply();
		}, mqttLink().idPollMs);
	}

	/**
	 * Whether a command taken now may still run or be written: commands
	 * still on (as any tab last set them), no settings change being applied,
	 * the same link config and broker session, and the same DE1 (spec,
	 * Commands: nothing from MQTT outlives the switch or the link). The one
	 * check every command meets, at execution.
	 */
	#authority(app: CremaApp): () => boolean {
		const running = this.#running;
		const session = this.link.session;
		return () =>
			session !== null &&
			this.#pending === 0 &&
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
					recipe: bootedRecipeApp()?.recipeStatus() ?? null,
					descaleDue: readout ? !readout.descaleOk : null,
					filterDue: readout ? !readout.filterOk : null,
					lastShot: this.#lastShot,
					tank: { ml: waterTankMl(snap.waterLevel), pct: waterTankPercent(snap.waterLevel), mm: snap.waterLevel }
				});
			},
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
			menus: () => ({
				profiles: getProfileStore()
					.all.filter((p) => p.pinned)
					.map((p) => ({ id: p.id, name: p.name, custom: p.source === 'custom' })),
				// The stored recipes are the user's own: no built-in needs the DE1.
				recipes: bootedRecipeApp() ? getRecipeStore().hubMenu.map((r) => ({ id: r.id, name: r.name, custom: true })) : []
			}),
			hasDe1: () => this.#app !== null && this.#bound(this.#app),
			takenOver: () => {
				this.#yielded = true;
				void this.apply();
			},
			run: async (command) => {
				const app = this.#app;
				if (!app) return "Crema isn't ready";
				// Never drive a DE1 other than the one these topics name.
				if (!this.#bound(app)) return "The DE1 isn't connected";
				return runHubCommand(
					command,
					{ hubPower: (wake, authorized) => app.hubPower(wake, authorized), pickProfile: pickProfileForHub, armRecipe: armRecipeForHub },
					this.#authority(app)
				);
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
