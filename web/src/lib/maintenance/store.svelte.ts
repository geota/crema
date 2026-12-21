/**
 * `#lib/maintenance/store` — the water-accumulation & maintenance store.
 *
 * The DE1 has **no** cumulative water-volume counter — but the legacy de1app
 * derives one by integrating group flow over time (`de1_de1.tcl:570-628`:
 * `volume += GroupFlow × Δt`, with sanity clamps). Crema's web shell does the
 * same in the core (`Event::Telemetry.counted_ml`, espresso and hot water
 * only); the orchestrator adds each sample's count via
 * {@link MaintenanceStore.addCountedMl}, and the running litre total is
 * persisted to `localStorage`.
 *
 * From that one persisted counter plus user-set intervals the store derives
 * the three maintenance readouts the Settings → Water section shows: the
 * water-filter capacity (%), the litres since the last descale, and the hours
 * since the last clean cycle. "Mark complete" resets the relevant counter.
 *
 * ## Naming: Clean (formerly "Backflush")
 *
 * Pre-rename the third tracker was called "Backflush". The DE1 firmware's
 * `MachineState::Clean` *is* the cycle the espresso world informally calls a
 * "backflush" (blind basket + cleaning tablet, pressure pulses puck-side);
 * legacy TCL never uses the word "backflush" at all, and reaprime calls the
 * button "Clean", so the run-cycle action and the tracker share
 * vocabulary with the firmware state.
 *
 * Persistence key bumped `crema.maintenance.v1` → `crema.maintenance.v2` with
 * a one-shot migration from the v1 key on first load — Crema is pre-prod, but
 * the migration is one line and avoids a confused "filter counter reset" on
 * the next session, so we keep it.
 *
 * Like the profile / history / settings stores this is a Svelte 5 `$state`
 * class over the shared `#lib/utils/storage.js` helpers and a single versioned
 * key; obtain the singleton with {@link getMaintenanceStore}.
 */

import type {
	MaintenanceAction,
	MaintenanceState,
	MaintenanceReadout
} from '#lib/core/crema-core.js';
import {
	followOtherTabs,
	isJsonObject,
	readJson,
	readStore,
	writeJsonChecked
} from '#lib/utils/storage.js';
import {
	defaultMaintenanceState as wasmDefaultMaintenanceState,
	maintenanceApply as wasmMaintenanceApply,
	maintenanceReadout as wasmMaintenanceReadout
} from '#lib/wasm/de1_wasm.js';

/** localStorage key for the maintenance counters ({@link MaintenanceState}). */
const MAINTENANCE_KEY = 'crema.maintenance.v2';
/**
 * Previous key (before the Backflush→Clean rename). Read once on first load
 * to migrate the prior persisted state forward; thereafter only the v2 key is
 * read or written.
 */
const MAINTENANCE_KEY_V1 = 'crema.maintenance.v1';

// `MaintenanceState` and `MaintenanceReadout` are the typeshare-generated
// types from `#lib/core/crema-core` (the Rust `de1_domain::maintenance` shapes)
// — imported above, not re-declared here, so the field set has one source.

/**
 * The default maintenance state — a fresh install, from the core
 * (`MaintenanceState::default_at`, shared with Android): the stamps at now,
 * no water counted, a 50 L filter, a 120 L descale interval, a 48 h clean.
 */
function defaultState(): MaintenanceState {
	return JSON.parse(wasmDefaultMaintenanceState(Date.now())) as MaintenanceState;
}

/**
 * Shape of the v1 persisted state — same fields as v2 but with the
 * pre-rename keys (`backflushAtMs`, `backflushIntervalHours`). Used once at
 * load time to migrate a pre-rename install forward.
 */
interface MaintenanceStateV1 {
	totalLitres?: number;
	filterBaselineLitres?: number;
	descaleBaselineLitres?: number;
	backflushAtMs?: number;
	filterAtMs?: number;
	descaleAtMs?: number;
	filterCapacityLitres?: number;
	descaleIntervalLitres?: number;
	backflushIntervalHours?: number;
}

/**
 * Read the persisted state, applying the one-shot v1→v2 Backflush→Clean key
 * rename if no v2 record exists but a v1 record does. Returns a partial state
 * suitable for spreading over {@link defaultState}.
 */
function loadPersisted(): Partial<MaintenanceState> {
	const v2 = readStore<Partial<MaintenanceState>>(MAINTENANCE_KEY, {
		what: 'maintenance log',
		valid: isJsonObject
	});
	if (v2.kind === 'loaded') return v2.value;
	if (v2.kind === 'unavailable') return {};
	// Fallback: migrate the old key. Same fields except `backflush*` → `clean*`.
	const v1 = readJson<MaintenanceStateV1 | null>(MAINTENANCE_KEY_V1, null);
	if (v1 == null) return {};
	const migrated: Partial<MaintenanceState> = {
		totalLitres: v1.totalLitres,
		filterBaselineLitres: v1.filterBaselineLitres,
		descaleBaselineLitres: v1.descaleBaselineLitres,
		filterAtMs: v1.filterAtMs,
		descaleAtMs: v1.descaleAtMs,
		filterCapacityLitres: v1.filterCapacityLitres,
		descaleIntervalLitres: v1.descaleIntervalLitres,
		cleanAtMs: v1.backflushAtMs,
		cleanIntervalHours: v1.backflushIntervalHours
	};
	// Strip undefined fields so the spread over defaultState keeps the
	// fresh-install timestamps where the v1 record had nothing.
	for (const k of Object.keys(migrated) as (keyof MaintenanceState)[]) {
		if (migrated[k] === undefined) delete migrated[k];
	}
	return migrated;
}

/** The reactive water-accumulation & maintenance store — {@link getMaintenanceStore}. */
export class MaintenanceStore {
	/** The persisted state. Loaded from localStorage, defaults filling any gap. */
	private state = $state<MaintenanceState>({
		...defaultState(),
		...loadPersisted()
	});

	constructor() {
		// Another tab's counters are taken, so this tab's next shot adds to
		// them rather than putting old ones back (#333).
		followOtherTabs(MAINTENANCE_KEY, isJsonObject, (v) => {
			this.state = { ...defaultState(), ...(v as Partial<MaintenanceState>) };
		});
	}

	/** The current maintenance state. Reactive: a counter change re-renders readers. */
	get current(): MaintenanceState {
		return this.state;
	}

	/** Persist the maintenance state to localStorage. */
	private persist(): boolean {
		return writeJsonChecked(MAINTENANCE_KEY, this.state);
	}

	/**
	 * Replace the persisted maintenance state wholesale — a whole-app backup
	 * restore adopting the bundle's water counters. `MaintenanceState` is a
	 * shared core type, so a bundle from either shell applies directly;
	 * {@link defaultState} backfills any field the bundle omitted.
	 */
	/** Take `state` whole. Whether it was stored. */
	replaceAll(state: Partial<MaintenanceState>): boolean {
		this.state = { ...defaultState(), ...state };
		return this.persist();
	}

	/**
	 * Add one telemetry sample's counted water, ml — the core's `counted_ml`,
	 * which already applies the counting rule (espresso and hot water only),
	 * the gap cap and the per-sample clamp. A non-positive value is ignored.
	 */
	addCountedMl(ml: number): void {
		if (!Number.isFinite(ml) || ml <= 0) return;
		this.state = { ...this.state, totalLitres: this.state.totalLitres + ml / 1000 };
		this.persist();
	}

	/**
	 * The derived filter / descale / clean readouts for the UI. The
	 * derivation lives in the core (`de1_domain::maintenance_readout`)
	 * so the web + Android shells produce byte-identical readouts from
	 * the same persisted state.
	 */
	get readout(): MaintenanceReadout {
		const out = wasmMaintenanceReadout(JSON.stringify(this.state), Date.now());
		return JSON.parse(out) as MaintenanceReadout;
	}

	/** Mark the water filter cleaned — rebaseline its litre counter. */
	markFilterCleaned(): void {
		this.state = {
			...this.state,
			filterBaselineLitres: this.state.totalLitres,
			filterAtMs: Date.now()
		};
		this.persist();
	}

	/** Mark a descale done — rebaseline the descale litre counter. */
	markDescaled(): void {
		this.state = {
			...this.state,
			descaleBaselineLitres: this.state.totalLitres,
			descaleAtMs: Date.now()
		};
		this.persist();
	}

	/** Mark a clean cycle done — reset its hour counter. */
	markCleaned(): void {
		this.state = { ...this.state, cleanAtMs: Date.now() };
		this.persist();
	}

	/**
	 * Set the water-filter rated capacity, in litres. Drives the filter
	 * card's "% capacity left" readout and the replace-now threshold.
	 */
	setFilterCapacity(litres: number): void {
		if (!Number.isFinite(litres) || litres <= 0) return;
		this.state = { ...this.state, filterCapacityLitres: litres };
		this.persist();
	}

	/**
	 * Set the descale interval, in litres. The descale card flips to
	 * "Descale due" once `descaleSinceLitres` exceeds this value.
	 */
	setDescaleInterval(litres: number): void {
		if (!Number.isFinite(litres) || litres <= 0) return;
		this.state = { ...this.state, descaleIntervalLitres: litres };
		this.persist();
	}

	/**
	 * Set the clean cycle interval, in whole hours. The clean card flips
	 * to "Clean due" once `cleanSinceHours` exceeds this value.
	 */
	setCleanInterval(hours: number): void {
		if (!Number.isFinite(hours) || hours <= 0) return;
		this.state = { ...this.state, cleanIntervalHours: hours };
		this.persist();
	}

	/**
	 * Arm / disarm one reminder (additive optional field: absent = enabled).
	 * A disabled reminder is never "due" — the core readout forces its `*_ok`
	 * true, so the due banners stay silent with no shell special-casing.
	 */
	setFilterEnabled(on: boolean): void {
		this.state = { ...this.state, filterEnabled: on };
		this.persist();
	}

	setDescaleEnabled(on: boolean): void {
		this.state = { ...this.state, descaleEnabled: on };
		this.persist();
	}

	setCleanEnabled(on: boolean): void {
		this.state = { ...this.state, cleanEnabled: on };
		this.persist();
	}

	/** Apply one core edit (`de1_domain::maintenance_apply`, shared with Android). */
	private apply(action: MaintenanceAction): void {
		const out = wasmMaintenanceApply(JSON.stringify(this.state), JSON.stringify(action), Date.now());
		this.state = JSON.parse(out) as MaintenanceState;
		this.persist();
	}

	/**
	 * A shot recorded here whose dose was ground (`ShotEffects.debit`): one
	 * more shot for the shower screen, and the dose to its grinder's burrs.
	 */
	recordShot(grinderId: string | null, doseG: number | null): void {
		this.apply({
			type: 'shotRecorded',
			content: { grinderId: grinderId ?? undefined, doseG: doseG ?? undefined }
		});
	}

	/** Mark the shower screen and gasket cleaned — reset its shot and day counts. */
	markScreenCleaned(): void {
		this.apply({ type: 'screenCleaned' });
	}

	/** Set the shower-screen intervals (shots, days; the core clamps them). */
	setScreenInterval(shots: number, days: number): void {
		if (!Number.isFinite(shots) || !Number.isFinite(days)) return;
		this.apply({ type: 'screenInterval', content: { shots: Math.round(shots), days: Math.round(days) } });
	}

	setScreenEnabled(on: boolean): void {
		this.apply({ type: 'screenReminder', content: { enabled: on } });
	}

	/** Mark a grinder's burrs replaced — rebaseline its kilogram counter. */
	markBurrsReplaced(grinderId: string): void {
		this.apply({ type: 'burrsReplaced', content: { grinderId } });
	}

	/** Set a grinder's burr life, kg (the core clamps it). */
	setBurrInterval(grinderId: string, kg: number): void {
		if (!Number.isFinite(kg)) return;
		this.apply({ type: 'burrInterval', content: { grinderId, kg } });
	}

	setBurrEnabled(grinderId: string, on: boolean): void {
		this.apply({ type: 'burrReminder', content: { grinderId, enabled: on } });
	}
}

/** The "last done" stamps, which a fresh install sets to the moment it loads. */
const STAMPS = ['cleanAtMs', 'filterAtMs', 'descaleAtMs', 'screenAtMs'] as const;

/**
 * Whether `state` is still as a fresh install leaves it ({@link defaultState}):
 * no water or shots counted, no burrs, the default intervals and reminders. Its
 * stamps aren't compared with the default's, as a fresh install stamps them at
 * its own "now", but they must all be that one moment: a task marked done since
 * moves one.
 */
export function maintenanceIsFresh(state: MaintenanceState): boolean {
	const stamps = STAMPS.map((k) => state[k]).filter((v) => v !== undefined);
	if (new Set(stamps).size > 1) return false;
	const fresh = defaultState() as unknown as Record<string, unknown>;
	const cur = state as unknown as Record<string, unknown>;
	// An empty list is as absent: the core leaves `burrs` out when empty.
	const norm = (v: unknown) => (Array.isArray(v) && v.length === 0 ? undefined : v);
	const keys = new Set([...Object.keys(fresh), ...Object.keys(cur)]);
	for (const k of STAMPS) keys.delete(k);
	return [...keys].every((k) => JSON.stringify(norm(cur[k])) === JSON.stringify(norm(fresh[k])));
}

/** The process-wide singleton — one maintenance store shared by every route. */
let store: MaintenanceStore | undefined;

/** Get the shared {@link MaintenanceStore}, creating it on first call. */
export function getMaintenanceStore(): MaintenanceStore {
	if (!store) store = new MaintenanceStore();
	return store;
}
