/**
 * `#lib/testing/fake-cup` — an app-shaped fake of this cup for component tests
 * (#662): `resolvedCup` read from reactive state, and the cup setters writing
 * it the way the core would for a grams profile (a value equal to the level
 * below is dropped). NOT a test file. The real rule is the core's; tests that
 * need it use a real core (`shot-start-overrides.vitest.ts`).
 */
import { vi } from 'vitest';
import { CupField, Level, type ResolvedCup } from '#lib/core/crema-core.js';
import { brewTempRange, preinfusionDial, getProfileStore } from '#lib/profiles/index.js';
import { getSettingsStore } from '#lib/settings/index.js';
import { ReactiveBox } from './reactive-box.svelte';

type Changes = Partial<Record<CupField, number>>;

/** The next cup for the active profile (or the defaults) with `changes`. */
function resolve(changes: Changes): ResolvedCup {
	const profiles = getProfileStore();
	const p = profiles.activeId ? profiles.get(profiles.activeId) : undefined;
	const d = getSettingsStore().current;
	const below = p
		? {
				dose: p.dose,
				yield: p.yieldOut,
				brewTemp: brewTempRange(p).anchor,
				preinf: preinfusionDial(p).seconds
			}
		: {
				dose: d.defaultDoseG,
				yield: d.defaultDoseG * d.defaultRatio,
				brewTemp: d.defaultBrewTempC,
				preinf: d.defaultPreinfusionS
			};
	const level = p ? Level.Profile : Level.Default;
	const pick = (field: CupField, fallback: number) =>
		changes[field] !== undefined
			? { value: changes[field]!, from: Level.Cup }
			: { value: fallback, from: level };
	const yieldG = pick(CupField.Yield, below.yield);
	return {
		dose: pick(CupField.Dose, below.dose),
		yieldG,
		yieldTarget: { mode: 'grams', value: yieldG.value },
		brewTemp: pick(CupField.BrewTemp, below.brewTemp),
		preinf: pick(CupField.Preinf, below.preinf)
	};
}

/** An app-shaped fake with this cup; spread `extra` over it. */
export function fakeCupApp<T extends object>(extra: T) {
	const changes = new ReactiveBox<Changes>({});
	const app = {
		get resolvedCup(): ResolvedCup {
			return resolve(changes.value);
		},
		refreshCup: vi.fn(async () => {}),
		setCupGrind: vi.fn(),
		// Nothing of this cup is a recipe's.
		recipeToSave: () => null,
		recipeDoneSave: () => null,
		cupIsRecipes: () => false,
		recipeEditorOpened: vi.fn(async () => {}),
		offerCupUndo: vi.fn(),
		// Brew's weight tile (#666): one scale, today's tile.
		weightChip: () => 'Scale',
		setCupValue: vi.fn(async (field: CupField, value: number | null) => {
			const next = { ...changes.value };
			if (value === null) delete next[field];
			else next[field] = value;
			changes.value = next;
		}),
		resetCup: vi.fn(async () => {
			changes.value = {};
		}),
		undoCupEnd: vi.fn(async (): Promise<boolean> => false),
		cupSaved: vi.fn(async () => {
			changes.value = {};
		}),
		// No grinder connected: Save stores no grinder settings (GW3).
		grinderSettingsFor: () => null,
		grinderApplyFor: null,
		...extra
	};
	return app;
}
