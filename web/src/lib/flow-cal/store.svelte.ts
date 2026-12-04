/**
 * `#lib/flow-cal/store` — the web shell's side of flow calibration (#674).
 *
 * The core decides everything (what to write and when, every state); this
 * store holds its latest {@link FlowCalView}, refreshes it on the core's
 * `FlowCalibrationChanged` (and on the machine events that move the chip),
 * saves the ledger on each change, and turns the user's taps into core
 * actions with their confirms and Undo toasts. The profile sheet's open
 * profile lives here too, so the Brew chip, Settings and shot detail open the
 * one sheet.
 */
import type { CoreOutput, Event, FlowCalProfileView, FlowCalView, RetentionView } from '#lib/core/crema-core.js';
import { confirmDialog } from '#lib/components/shared/confirm-dialog.svelte.js';
import { toast } from '#lib/components/shared/toast.svelte.js';
import { saveFlowCalibration, type FlowCalibrationCore } from '#lib/state/flow-calibration-store.js';
import { fill } from './copy';

/** The core calls this store makes. */
export interface FlowCalCore extends FlowCalibrationCore {
	flowCalView(): Promise<FlowCalView>;
	flowCalSetSwitch(on: boolean, nowMs: number): Promise<CoreOutput>;
	flowCalSetFixed(profileId: string, multiplier: number | null, nowMs: number): Promise<CoreOutput>;
	flowCalSetMachineDefault(multiplier: number, nowMs: number): Promise<CoreOutput>;
	flowCalRelearn(profileId: string, nowMs: number): Promise<CoreOutput>;
	flowCalUndo(profileId: string | null, nowMs: number): Promise<CoreOutput>;
	flowCalResolveAttention(keep: boolean, nowMs: number): Promise<CoreOutput>;
	flowCalDismissSuggestion(profileId: string): Promise<CoreOutput>;
	flowCalTryAgain(): Promise<CoreOutput>;
	flowCalShotLine(shotId: string, profileId: string | null): Promise<string>;
	retentionView(): Promise<RetentionView>;
	retentionUseDefaults(): Promise<CoreOutput>;
	retentionLearnAgain(): Promise<CoreOutput>;
	retentionShotSuffix(estimateModelShots: number | null): Promise<string>;
}

/** What the store needs from the app. */
export interface FlowCalHost {
	readonly core: FlowCalCore;
	/** Run a core output (its BLE commands and events). */
	apply(out: CoreOutput): void;
	/** A profile's display name. */
	nameOf(profileId: string): string;
	/** Whether a replay is running (its changes are never saved). */
	replaying(): boolean;
	/** Whether a scale is connected (the turn-on confirm says so). */
	scaleConnected(): boolean;
}

/** Events after which the view may have moved without a change event. */
const REFRESH_ON: ReadonlySet<Event['type']> = new Set([
	'FlowCalibrationChanged',
	'MmrValue',
	'MachineStateChanged',
	'ShotStarted',
	'ShotCompleted'
]);

export class FlowCalStore {
	/** The core's latest view, `null` before the first read. */
	view = $state<FlowCalView | null>(null);
	/** The weight estimate's model row (#675), `null` before the first read. */
	retention = $state<RetentionView | null>(null);
	/** The profile whose sheet is open, or `null`. */
	sheetProfileId = $state<string | null>(null);
	private host: FlowCalHost | null = null;

	/** Bind the store to the app's core (at boot). */
	bind(host: FlowCalHost): void {
		this.host = host;
		void this.refresh();
	}

	/** Read the view again. */
	async refresh(): Promise<void> {
		const host = this.host;
		if (!host) return;
		const before = this.view;
		try {
			this.view = await host.core.flowCalView();
		} catch {
			return;
		}
		this.announceAutoChanges(before, this.view);
		try {
			this.retention = await host.core.retentionView();
		} catch {
			// The row keeps its last state.
		}
	}

	/** A core event: refresh on the ones that can move the view, and save the
	 *  ledger on each change. */
	onEvent(event: Event): void {
		if (!REFRESH_ON.has(event.type)) return;
		if (event.type === 'MmrValue' && event.content.register !== 'CalibrationFlowMultiplier') return;
		void this.refresh();
		const host = this.host;
		if (host && event.type === 'FlowCalibrationChanged') {
			void saveFlowCalibration(host.core, { replaying: host.replaying() }).catch(() => undefined);
		}
	}

	/** Open a profile's sheet. */
	open(profileId: string): void {
		this.sheetProfileId = profileId;
	}

	/** Close the sheet. */
	close(): void {
		this.sheetProfileId = null;
	}

	private name(profileId: string): string {
		return this.host?.nameOf(profileId) ?? 'a profile';
	}

	/** A core text with its names and dates filled in. */
	text(raw: string): string {
		return fill(raw, (id) => this.name(id));
	}

	private profile(profileId: string): FlowCalProfileView | undefined {
		return this.view?.profiles.find((p) => p.profileId === profileId);
	}

	/** Run an action's output, then read the view again. */
	private async run(action: (core: FlowCalCore) => Promise<CoreOutput>): Promise<boolean> {
		const host = this.host;
		if (!host || this.view?.remote) return false;
		try {
			host.apply(await action(host.core));
		} catch {
			return false;
		}
		await this.refresh();
		return true;
	}

	/** The core's busy note while a write waits for an idle machine. */
	private busySuffix(): string {
		const note = this.view?.copy?.busyNote;
		return this.view?.applying != null && note ? ` ${note}` : '';
	}

	/** Undo the newest change of `profileId` (`null`: the machine default). */
	async undo(profileId: string | null): Promise<void> {
		await this.run((core) => core.flowCalUndo(profileId, Date.now()));
	}

	/** Turn Auto on (after the §9.6.4 confirm) or off. */
	async setSwitch(on: boolean): Promise<void> {
		const view = this.view;
		if (!view) return;
		if (on) {
			const ok = await confirmDialog({
				title: 'Turn on auto flow calibration?',
				message: this.text(view.copy?.turnOnBody ?? ''),
				confirmLabel: 'Turn on'
			});
			if (!ok) return;
			await this.run((core) => core.flowCalSetSwitch(true, Date.now()));
			return;
		}
		if (await this.run((core) => core.flowCalSetSwitch(false, Date.now()))) {
			const toastText = (this.view ?? view).copy?.switchOffToast;
			if (toastText) toast.info(toastText);
		}
	}

	/** Set `profileId`'s Fixed value (`null`: back to Auto or the machine default). */
	async setFixed(profileId: string, multiplier: number | null): Promise<void> {
		const ok = await this.run((core) => core.flowCalSetFixed(profileId, multiplier, Date.now()));
		if (!ok || multiplier == null) return;
		const raw = this.profile(profileId)?.copy?.fixedToast;
		if (!raw) return;
		toast.action(this.text(raw) + this.busySuffix(), 'Undo', () => void this.undo(profileId));
	}

	/** Set the machine default (the caller ran its type-to-confirm). */
	async setMachineDefault(multiplier: number): Promise<boolean> {
		return this.run((core) => core.flowCalSetMachineDefault(multiplier, Date.now()));
	}

	/** Relearn `profileId` (after the §9.6.5 confirm). */
	async relearn(profileId: string): Promise<void> {
		const copy = this.profile(profileId)?.copy;
		const ok = await confirmDialog({
			title: this.text(copy?.relearnTitle ?? 'Relearn?'),
			message: this.text(copy?.relearnBody ?? ''),
			confirmLabel: 'Relearn'
		});
		if (!ok) return;
		if (await this.run((core) => core.flowCalRelearn(profileId, Date.now()))) {
			const raw = this.profile(profileId)?.copy?.relearnToast;
			if (raw) {
				toast.action(this.text(raw) + this.busySuffix(), 'Undo', () => void this.undo(profileId));
			}
		}
	}

	/** Keep the DE1's changed value, or put Crema's back. */
	async resolveAttention(keep: boolean): Promise<void> {
		await this.run((core) => core.flowCalResolveAttention(keep, Date.now()));
	}

	/** Hide `profileId`'s suggestion card. */
	async dismissSuggestion(profileId: string): Promise<void> {
		await this.run((core) => core.flowCalDismissSuggestion(profileId));
	}

	/** What the shot line adds for a stored shot (read-only), names filled. */
	async shotLine(shotId: string, profileId: string | null): Promise<string> {
		try {
			return this.text((await this.host?.core.flowCalShotLine(shotId, profileId)) ?? '');
		} catch {
			return '';
		}
	}

	/** Try a write that didn't take again. */
	async tryAgain(): Promise<void> {
		await this.run((core) => core.flowCalTryAgain());
	}

	/** Run a retention action's output, then read the views again. */
	private async runRetention(action: (core: FlowCalCore) => Promise<CoreOutput>): Promise<boolean> {
		const host = this.host;
		if (!host || !this.retention?.buttonEnabled) return false;
		try {
			host.apply(await action(host.core));
		} catch {
			return false;
		}
		await this.refresh();
		return true;
	}

	/** "Use defaults" (#675): the estimate takes the standard values and
	 *  stops learning; the toast's Undo learns again. */
	async useRetentionDefaults(): Promise<void> {
		const toastText = this.retention?.useDefaultsToast;
		if (await this.runRetention((core) => core.retentionUseDefaults())) {
			if (toastText) toast.action(toastText, 'Undo', () => void this.learnRetentionAgain());
		}
	}

	/** "Learn again" (#675), and Undo of "Use defaults". */
	async learnRetentionAgain(): Promise<void> {
		await this.runRetention((core) => core.retentionLearnAgain());
	}

	/** What a stored shot's estimate line adds for its model (#675). */
	async estimateSuffix(estimateModelShots: number | null | undefined): Promise<string> {
		if (estimateModelShots == null) return '';
		try {
			return (await this.host?.core.retentionShotSuffix(estimateModelShots)) ?? '';
		} catch {
			return '';
		}
	}

	/**
	 * §9.6.3: a toast with Undo for each Auto change since the last view (a
	 * batch the core applied between shots); the core writes its text.
	 */
	private announceAutoChanges(before: FlowCalView | null, after: FlowCalView | null): void {
		if (!before || !after) return;
		for (const p of after.profiles) {
			const raw = p.copy?.autoToast;
			if (!raw) continue;
			const prev = before.profiles.find((x) => x.profileId === p.profileId);
			if (prev && sameEntry(prev.history.at(-1), p.history.at(-1))) continue;
			toast.action(this.text(raw), 'Undo', () => void this.undo(p.profileId), 12_000);
		}
	}
}

function sameEntry(a: unknown, b: unknown): boolean {
	return JSON.stringify(a) === JSON.stringify(b);
}

let store: FlowCalStore | null = null;

/** The app-wide flow-calibration store. */
export function getFlowCalStore(): FlowCalStore {
	store ??= new FlowCalStore();
	return store;
}
