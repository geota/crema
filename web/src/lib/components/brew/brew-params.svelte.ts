/**
 * `brew-params` — the Quick Sheet's local parameter model.
 *
 * Backing state for the Quick Sheet steppers / chips — a Svelte 5 `$state`
 * class, the web mirror of the design's `useParamsV2` hook in
 * `quick-controls-v2.jsx`. Mode flags + per-card values live here; the
 * orchestrator reads / pushes them through the relevant core setters when
 * the user mutates a control.
 *
 * Wiring status (kept here so changes stay coherent with the orchestrator):
 *   - `dose`, `yield`, `brewTemp`, `preinf` — this cup's values (#659,
 *     #662). The seed is the next cup as the core resolves it (`ResolvedCup`,
 *     with this cup's changes already in), and an edit goes to the core's cup
 *     setter for that one value ({@link CupAccess}); the core applies it to
 *     the desired profile, the SAW target and the hot-water ratio's basis
 *     (`DESIGN.md` §3.10). `brewTemp` is an absolute target: the core shifts
 *     every step by its difference from the profile's own brew temperature,
 *     inside the range {@link BrewParamState.brewTempBounds} reports.
 *   - the grind is not here: it is the bag's, not the profile's, and lives
 *     in `#lib/brew/grind-session` (#488), read through the core's
 *     `brew_grind_view`.
 *   - steam (`steamTime` / `steamFlow` / `steamTemp`), hot water
 *     (`waterTemp`; the hot-water dose lives in the settings store —
 *     `hotWaterDose()` — not here), flush (`flushTime` / `flushTemp`) —
 *     DE1 system settings, written live on edit via BLE (RMW for the
 *     steam+hot-water settings blob, standalone writes for steam flow /
 *     flush) — see `BrewDashboard.svelte`'s steam/water/flush `onWrite`
 *     cases. Persisted to local prefs and re-seeded on load, independent
 *     of any profile.
 *   - `stopOnWeight`, `autoTare` — behaviour toggles, persisted to local
 *     prefs and pushed to the core via `applyAutoTare` / the SAW gate in
 *     `startShot`.
 */

import { quickControlBounds } from '#lib/core/bounds.js';
import type { YieldMode, YieldTarget } from '#lib/core/crema-core.js';

/** The full mode-aware Quick Sheet parameter set — mirrors `DEFAULT_PARAMS_V2`. */
export interface BrewParams {
	/** Which of Dose / Grind the combined card is editing. */
	doseGrindMode: 'dose' | 'grind';
	/** Dose, grams in. */
	dose: number;
	/** Stop-on-weight yield target, grams. */
	yield: number;
	/** Which of Temp / Pre-infuse the Brew bucket is editing. */
	brewMode: 'temp' | 'preinf';
	/** Brew water temperature, °C. */
	brewTemp: number;
	/** Pre-infusion duration, seconds. */
	preinf: number;
	/** Which of Time / Flow / Temp the Steam bucket is editing. */
	steamMode: 'time' | 'flow' | 'temp';
	/** Steam duration, seconds. */
	steamTime: number;
	/** Steam flow rate, ml/s. */
	steamFlow: number;
	/** Steam boiler target temperature, °C. */
	steamTemp: number;
	/** Which of Temp / Amount the Hot Water card shows (view state: peeking
	 *  at Temp never changes the persisted hot-water mode). */
	waterMode: 'temp' | 'amount';
	/** Hot-water temperature, °C. */
	waterTemp: number;
	/** Which of Time / Temp the Flush bucket is editing. */
	flushMode: 'time' | 'temp';
	/** Group-flush duration, seconds. */
	flushTime: number;
	/** Group-flush target temperature, °C. */
	flushTemp: number;
	/** Stop the shot when the yield target is reached. */
	stopOnWeight: boolean;
	/** Tare the scale automatically at shot start. */
	autoTare: boolean;
}

/** The default parameter set — matches the design's `DEFAULT_PARAMS_V2`. */
export const DEFAULT_BREW_PARAMS: BrewParams = {
	doseGrindMode: 'dose',
	dose: 18.0,
	yield: 36.4,
	brewMode: 'temp',
	brewTemp: 93.0,
	preinf: 8,
	steamMode: 'time',
	steamTime: 12,
	steamFlow: 1.2,
	steamTemp: 148.0,
	waterMode: 'amount',
	waterTemp: 80,
	flushMode: 'time',
	flushTime: 4,
	flushTemp: 95.0,
	stopOnWeight: true,
	autoTare: true
};

/**
 * The brew-target subset a profile (or the Settings brew defaults) seeds — the
 * fields the active profile / D2 fallback owns. The remaining `BrewParams`
 * fields (mode toggles, steam, hot water) are pure UI defaults the seed never
 * touches.
 */
export type BrewParamSeed = Pick<BrewParams, 'dose' | 'yield' | 'brewTemp' | 'preinf'>;

/**
 * The four QC keys that genuinely affect the profile-upload bytes — dose,
 * yield, brew temp, pre-infusion. Drift italics in the Quick Sheet, the
 * profile-sync fingerprint, and the shot-start lazy re-upload all agree on
 * this set. Mode toggles (`doseGrindMode` etc.) are pure UI affordance;
 * steam / hot-water / flush fields the profile doesn't carry have no
 * "default" to drift from.
 */
export type BrewParamSeedKey = keyof BrewParamSeed;

/**
 * This cup in the core (#662): which values are this cup's (italics, ↺),
 * and the setters an edit, a ↺ and Reset go to. With it, the seed is the
 * resolved cup and the four seed keys are never local state.
 */
export interface CupAccess {
	/** The value comes from this cup, not the profile or the defaults. */
	fromCup(key: BrewParamSeedKey): boolean;
	/** Set (`value`) or clear (`null`, ↺) one value in the core's cup. */
	write(key: BrewParamSeedKey, value: number | null): void;
	/** Reset all of this cup's changes. */
	reset(): void;
	/** The level under this cup (the profile's, or the app defaults): Reset's target. */
	below(): BrewParamSeed;
	/** This cup's changes, as values (absent = the level below's). */
	changes(): Partial<BrewParamSeed>;
	/** How the next cup holds its yield: grams, or dose × ratio (the core's). */
	yieldTarget(): YieldTarget | null;
	/** The `g | 1:x` toggle: this cup's yield in `mode`, keeping the number. */
	setYieldMode(mode: YieldMode): void;
	/** Set (`x`) or clear (`null`, ↺) this cup's ratio, the `x` of 1:x. */
	writeRatio(x: number | null): void;
}

/**
 * The reactive Quick Sheet parameter store — a `$derived`-backed `BrewParams`.
 *
 * It is constructed with a *seed* getter (the active profile's targets, or the
 * Settings brew defaults when no profile is active). `current` is a `$derived`
 * mirror of that seed merged onto {@link DEFAULT_BREW_PARAMS}; a stepper edit
 * (`set` / `reset`) reassigns the `$derived` to a plain value, after which the
 * params are the component's own state. When the seed inputs genuinely change
 * — a different profile, an edited Settings default — the `$derived` re-runs
 * and re-seeds, exactly the reassignable-`$derived` pattern `ProfileEditor`'s
 * `draft` uses. This is why there is no hand-rolled "already seeded" sentinel:
 * the seed is a pure `$derived`, so it cannot go stale or stop tracking after
 * the first seed the way the old `lastSeededId`-gated `$effect` did.
 */
export class BrewParamState {
	/**
	 * The live parameter set. Starts as a `$derived` over the seed getter; a
	 * `set` / `reset` reassigns it (Svelte 5.25+ permits reassigning a
	 * `$derived`), after which it tracks the component, not the seed, until a
	 * seed input changes and the `$derived` body re-runs.
	 */
	current = $derived.by<BrewParams>(() => {
		const seed = this.seed();
		return {
			...DEFAULT_BREW_PARAMS,
			...this.qcSeed?.(),
			...seed
		};
	});

	/**
	 * @param seed A getter for the current brew-target seed. Read inside the
	 *   `current` `$derived`, so it must touch reactive state to track changes.
	 * @param onWrite Optional per-key write hook fired when {@link set} mutates
	 *   the given key — used by `BrewDashboard` to route steam / hot-water /
	 *   flush steppers through to the machine (RMW + Settings persistence).
	 * @param qcSeed Optional getter for the persisted steam / hot-water / flush
	 *   values (issue 14). Merged *under* the profile seed so the Quick Sheet
	 *   seeds those machine params from the user's last choice rather than the
	 *   hardcoded {@link DEFAULT_BREW_PARAMS}. Not part of the profile-drift
	 *   logic (`isOverridden` / `qcOverrides` stay on the four seed keys).
	 */
	constructor(
		private readonly seed: () => BrewParamSeed,
		private readonly onWrite?: <K extends keyof BrewParams>(
			key: K,
			value: BrewParams[K]
		) => void,
		private readonly qcSeed?: () => Partial<BrewParams>,
		/**
		 * Optional getter for the active profile's brew-temperature dial range
		 * (the core's `brewTempRange`), or `null` with no active profile.
		 */
		private readonly brewTempRange?: () => { min: number; max: number } | null,
		/**
		 * Optional getter for the active profile's pre-infusion dial (the core's
		 * `preinfusionDial`), or `null` with no active profile.
		 */
		private readonly preinfusionDial?: () => {
			min: number;
			max: number;
			adjustable: boolean;
		} | null,
		/** This cup in the core: with it, the four seed keys are the core's. */
		private readonly cup?: CupAccess
	) {}

	/** The value a seed key goes back to on ↺: the level under this cup. */
	private below(): BrewParamSeed {
		return this.cup?.below() ?? this.seed();
	}

	/**
	 * The pre-infusion dial's bounds and whether it applies: the core's range
	 * for the active profile (always holding its own value), else the
	 * stepper's range from the core's table. `adjustable` is false for a
	 * profile with no pre-infusion segment — there is nothing to rescale.
	 */
	preinfusionBounds(): { min: number; max: number; adjustable: boolean } {
		const r = quickControlBounds().preinfuseS;
		return this.preinfusionDial?.() ?? { min: r.min, max: r.max, adjustable: true };
	}

	/**
	 * The brew-temperature dial's bounds: the core's range for the active
	 * profile (no step may leave the core's temperature bounds after the
	 * shift), else the stepper's range from the core's table.
	 */
	brewTempBounds(): { min: number; max: number } {
		const r = quickControlBounds().brewTempC;
		return this.brewTempRange?.() ?? { min: r.min, max: r.max };
	}

	/**
	 * How far the brew-temperature dial sits from the profile's own brew
	 * temperature, °C (0 when not overridden) — the "+x.x °C from profile"
	 * hint.
	 */
	brewTempOffset(): number {
		return this.current.brewTemp - this.below().brewTemp;
	}

	/**
	 * How the next cup holds its yield (#662): the core's target, else grams
	 * at the current yield (no cup in the core, as in tests).
	 */
	yieldTarget(): YieldTarget {
		return this.cup?.yieldTarget() ?? { mode: 'grams', value: this.current.yield };
	}

	/** The `g | 1:x` toggle: this cup's yield in `mode`, keeping the number. */
	setYieldMode(mode: YieldMode): void {
		this.cup?.setYieldMode(mode);
	}

	/** Set this cup's ratio (the `x` of 1:x): the yield follows the dose. */
	setRatio(x: number): void {
		this.cup?.writeRatio(x);
	}

	/** Put one seed-tracking field back to the profile's value — a dial's Reset (↺). */
	resetKey(key: BrewParamSeedKey): void {
		if (this.cup) {
			this.cup.write(key, null);
			return;
		}
		this.set(key, this.seed()[key]);
	}

	/** Set one parameter — the steppers' `onChange`. */
	set<K extends keyof BrewParams>(key: K, value: BrewParams[K]): void {
		// Most keys are local-only UI; the machine-facing keys (steam
		// temp/time/flow, hot-water temp/volume, flush time/temp) route
		// through `onWrite` to push the value onto the DE1. Reassigning the
		// `$derived` overrides the seed with a local edit either way.
		this.current = { ...this.current, [key]: value };
		this.onWrite?.(key, value);
		if (this.cup && isSeedKey(key) && typeof value === 'number') {
			this.cup.write(key, value);
		}
	}

	/** Restore the params to the current seed — the sheet's "Reset" action.
	 *  The grind isn't a param: Reset leaves it (it is the bag's, not the profile's). */
	reset(): void {
		if (this.cup) {
			this.cup.reset();
			return;
		}
		this.current = { ...DEFAULT_BREW_PARAMS, ...this.qcSeed?.(), ...this.seed() };
	}

	/**
	 * Whether the live value for `key` differs from the active seed — the
	 * "drift" indicator the Quick Sheet steppers use to italicise +
	 * copper-tint an overridden field. Reads both `current` and `seed` so
	 * a re-seed (different profile, edited Settings default) re-renders
	 * the indicator without a manual reset.
	 *
	 * Numeric comparison uses strict equality — the stepper increments
	 * and seed values are both in canonical units, so the only drift
	 * source is a real user edit; no float-rounding fuzz is needed in
	 * practice.
	 */
	isOverridden(key: BrewParamSeedKey): boolean {
		if (this.cup) return this.cup.fromCup(key);
		return this.current[key] !== this.seed()[key];
	}

	/**
	 * The active seed value for `key` — the per-profile / per-settings
	 * default the current value would snap back to on Reset. Steppers
	 * read this to format the drift tooltip ("Overriding default 93 °C")
	 * in the user's pref unit; no component should imperatively cache
	 * the seed itself because the underlying `$derived` chain
	 * re-evaluates when the active profile or Settings default changes.
	 */
	seedOf(key: BrewParamSeedKey): number {
		return this.below()[key];
	}

	/**
	 * The current QC override snapshot — the four seed-tracking fields
	 * tagged with whether each one was edited away from the seed. Fed
	 * into `profileFingerprint` at shot start so the lazy re-upload
	 * triggers exactly when the user's intent diverges from what's on
	 * the DE1.
	 *
	 * Returns the *override*-only subset: a field whose `current` still
	 * matches the seed is left absent. The fingerprint helper then falls
	 * back to the profile's own value, which keeps two paths in
	 * agreement — a "dose stays at the profile's 18 g" hash equals a
	 * "dose dial untouched" hash.
	 */
	qcOverrides(): Partial<BrewParamSeed> {
		if (this.cup) return this.cup.changes();
		const cur = this.current;
		const seed = this.seed();
		const out: Partial<BrewParamSeed> = {};
		if (cur.dose !== seed.dose) out.dose = cur.dose;
		if (cur.yield !== seed.yield) out.yield = cur.yield;
		if (cur.brewTemp !== seed.brewTemp) out.brewTemp = cur.brewTemp;
		if (cur.preinf !== seed.preinf) out.preinf = cur.preinf;
		return out;
	}
}

/** The four keys that are this cup's values. */
function isSeedKey(key: keyof BrewParams): key is BrewParamSeedKey {
	return key === 'dose' || key === 'yield' || key === 'brewTemp' || key === 'preinf';
}
