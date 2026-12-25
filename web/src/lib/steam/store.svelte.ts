/**
 * `#lib/steam/store` — the web shell's side of steam from milk weight (#848).
 *
 * The core weighs, computes and writes the steam time; this store holds its
 * latest {@link SteamMilkView}, keeps the connected DE1's points, saves the
 * calibration on each change, and turns the taps into core calls. The
 * calibration sheet's draft lives here too, so Brew's note, Quick Controls
 * and Settings open the one sheet.
 */
import { MmrRegister } from '#lib/core/crema-core.js';
import type { CalibrationPoint, CoreOutput, Event, SteamCalibration, SteamCalibrationSummary, SteamMilkView, SteamStepTime, SteamStopRecord } from '#lib/core/crema-core.js';
import { saveSteamCalibration, type SteamCalibrationCore } from './calibration-store.js';
import { newDraft, steamed, weighed, type SteamCalibrationDraft } from './draft.js';

/** The core calls this store makes. */
export interface SteamMilkCore extends SteamCalibrationCore {
	steamFromMilkView(): Promise<SteamMilkView>;
	steamCalibrationPoints(): Promise<SteamCalibration>;
	steamCalibrationSummary(milkG: number | null): Promise<SteamCalibrationSummary>;
	addSteamCalibrationPoint(point: CalibrationPoint): Promise<CoreOutput>;
	removeSteamCalibrationPoint(atMs: number): Promise<CoreOutput>;
	steamCalibrationPreview(point: CalibrationPoint, milkG: number): Promise<number | null>;
	steamStepPreview(stepJson: string): Promise<SteamStepTime | null>;
	steamStopSooner(): Promise<CoreOutput>;
	steamTopUp(): Promise<CoreOutput>;
	setSteamCalibrating(open: boolean): Promise<CoreOutput>;
}

/** What the store needs from the app. */
export interface SteamMilkHost {
	readonly core: SteamMilkCore;
	/** Run a core output (its BLE commands and events). */
	apply(out: CoreOutput): void;
	/** Whether a replay is running: its steams aren't this device's. */
	replaying(): boolean;
}

export class SteamMilkStore {
	/** The core's latest view, null before it has said anything. */
	view = $state.raw<SteamMilkView | null>(null);
	/** The connected DE1's calibration points, oldest first. */
	points = $state.raw<CalibrationPoint[]>([]);
	/** Its calibrated flows, with the example milk's time at each, and its recorded stops. */
	summary = $state.raw<SteamCalibrationSummary>({ flows: [], stops: 0 });
	/** The last steam this page recorded. */
	lastStop = $state.raw<SteamStopRecord | null>(null);
	/** What the calibration sheet holds; null while it is closed. */
	draft = $state.raw<SteamCalibrationDraft | null>(null);
	#host: SteamMilkHost | null = null;

	/** The milk an example time is for: the last one set for, else the newest point's. */
	readonly exampleMilkG = $derived(
		this.view?.appliedMilkG ?? this.points.reduce<CalibrationPoint | null>((a, p) => (a && a.atMs > p.atMs ? a : p), null)?.milkG ?? null
	);

	/** Bind the store to the app's core: at boot, and after a panic reset. */
	async bind(host: SteamMilkHost): Promise<void> {
		this.#host = host;
		this.lastStop = null;
		this.view = await host.core.steamFromMilkView();
		// A fresh core doesn't know the sheet is open.
		if (this.draft) host.apply(await host.core.setSteamCalibrating(true));
		await this.#refresh();
	}

	onEvent(event: Event): void {
		const host = this.#host;
		if (!host || host.replaying()) return;
		if (event.type === 'SteamFromMilk') {
			this.view = event.content.view;
			if (this.draft) this.draft = weighed(this.draft, this.view);
			// The example milk is the view's.
			void this.#refresh();
		} else if (event.type === 'MmrValue' && event.content.register === MmrRegister.SerialNumber) {
			// Which DE1 this is. The view may not change with it.
			void this.#refresh();
		} else if (event.type === 'SteamStopRecorded') {
			this.lastStop = event.content.record;
			void this.#refresh();
			if (this.draft) this.draft = steamed(this.draft, this.lastStop);
		} else if (event.type === 'SteamCalibrationChanged') {
			void this.#refresh();
			void saveSteamCalibration(host.core).catch(() => undefined);
		}
	}

	/** A tap changed the recipe run: which Steam step is next, if any. */
	async runChanged(): Promise<void> {
		const host = this.#host;
		if (!host || host.replaying()) return;
		const { step } = await host.core.steamFromMilkView();
		if (this.view && JSON.stringify(step) !== JSON.stringify(this.view.step)) this.view = { ...this.view, step };
	}

	async #refresh(): Promise<void> {
		const core = this.#host?.core;
		const points = (await core?.steamCalibrationPoints().catch(() => null))?.points;
		if (!core || !points) return;
		if (JSON.stringify(points) !== JSON.stringify(this.points)) this.points = points;
		const summary = await core.steamCalibrationSummary(this.exampleMilkG).catch(() => null);
		if (summary && JSON.stringify(summary) !== JSON.stringify(this.summary)) this.summary = summary;
	}

	async #run(action: (core: SteamMilkCore) => Promise<CoreOutput>): Promise<void> {
		if (this.#host) this.#host.apply(await action(this.#host.core));
	}

	/** −5 s: end the running steam 5 s sooner. */
	stopSooner = (): Promise<void> => this.#run((core) => core.steamStopSooner());
	/** Top up: the next steam runs 5 s. */
	topUp = (): Promise<void> => this.#run((core) => core.steamTopUp());

	/** Open the calibration sheet: the DE1's timer goes to 120 s meanwhile. */
	openSheet = async (): Promise<void> => {
		if (this.draft) return;
		this.draft = weighed(newDraft(Date.now()), this.view);
		await this.#run((core) => core.setSteamCalibrating(true));
	};
	/**
	 * The DE1's link came up or went: the points shown are the connected DE1's,
	 * so they go with it. Disconnect also ends the core's calibration timer,
	 * which a dropped link doesn't: with the sheet still open, ask for it again.
	 */
	async linkChanged(up: boolean): Promise<void> {
		if (up && this.draft && !this.view?.calibrating) await this.#run((core) => core.setSteamCalibrating(true));
		await this.#refresh();
	}
	closeSheet = async (): Promise<void> => {
		if (!this.draft) return;
		this.draft = null;
		await this.#run((core) => core.setSteamCalibrating(false));
	};

	/** Save `point` to the connected DE1. Why the core refused it, else null. */
	async addPoint(point: CalibrationPoint): Promise<string | null> {
		try {
			await this.#run((core) => core.addSteamCalibrationPoint(point));
		} catch (e) {
			return e instanceof Error ? e.message : String(e);
		}
		// A DE1 whose serial reads 0 changes without an event.
		await this.#refresh();
		return null;
	}

	/** Remove the connected DE1's point made at `atMs`. */
	async removePoint(atMs: number): Promise<void> {
		await this.#run((core) => core.removeSteamCalibrationPoint(atMs));
		await this.#refresh();
	}

	/** Seconds `milkG` would steam with `point` saved, or null. */
	async preview(point: CalibrationPoint, milkG: number): Promise<number | null> {
		return (await this.#host?.core.steamCalibrationPreview(point, milkG)) ?? null;
	}

	/** What a recipe's Steam step (as stored) would steam for on this DE1, or null (#856). */
	async stepPreview(stepJson: string): Promise<SteamStepTime | null> {
		return (await this.#host?.core.steamStepPreview(stepJson).catch(() => null)) ?? null;
	}
}

let store: SteamMilkStore | null = null;
/** The one store. */
export function getSteamMilkStore(): SteamMilkStore {
	return (store ??= new SteamMilkStore());
}
