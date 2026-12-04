/**
 * `#lib/brew/dial-in-plan.js` — "Start from this shot" (#610): the core's
 * `dial_in_from_shot` plan, and the one apply step that carries it out.
 *
 * The plan says what the shot sets up: the bag, grinder and profile to pick,
 * the grind, and the next-shot (Quick Controls) overrides. It never changes a
 * global setting: a shot whose stop-on-weight or auto-tare differs from
 * Settings gets a notice in the message, and Settings stays. The load goes
 * through the core's `profile_load_verdict` with Brew's lock facts, so while
 * a shot (or its start) or a guided brew runs, nothing is applied.
 *
 * A core call that fails applies nothing: no dial-in on a guess.
 */
import type {
	BrewOverrides,
	BrewPickLockInput,
	DialInContext,
	DialInPlan,
	DialInShot,
	Grinder
} from '#lib/core/crema-core.js';
import { dialInFromShotJson } from '#lib/wasm/de1_wasm.js';
import { effectiveGrindSetting, type AnyShot } from '#lib/history/index.js';
import type { Bean } from '#lib/bean/index.js';
import type { CremaProfile } from '#lib/profiles/index.js';

export type { DialInPlan };

/** The fields of `shot` the plan reads; `dateLabel` is the message's date. */
export function dialInShot(shot: AnyShot, dateLabel: string): DialInShot {
	return {
		dateLabel,
		beanId: shot.bean?.beanId ?? undefined,
		grinderId: shot.grinderId ?? undefined,
		profileId: shot.profileId ?? undefined,
		profileName: shot.profileName ?? undefined,
		grind: effectiveGrindSetting(shot) ?? undefined,
		dose: shot.metadata?.dose ?? undefined,
		yieldTarget: shot.yieldTarget ?? undefined,
		brewTemp: shot.brewTempTarget ?? undefined,
		preinf: shot.preinfuseTarget ?? undefined,
		stopOnWeight: shot.stopOnWeight ?? undefined,
		autoTare: shot.autoTare ?? undefined
	};
}

/** What is live, for the plan. */
export interface DialInLive {
	beans: readonly Pick<Bean, 'id' | 'archivedAt'>[];
	grinders: readonly Pick<Grinder, 'id' | 'archivedAt' | 'deletedAt'>[];
	profiles: readonly Pick<CremaProfile, 'id' | 'name'>[];
	activeBeanId: string | null;
	activeGrinderId: string | null;
	stopOnWeight: boolean;
	autoTare: boolean;
	lock: BrewPickLockInput;
}

/** The core's context from what is live. */
export function dialInContext(live: DialInLive): DialInContext {
	return {
		beans: live.beans.map((b) => ({ id: b.id, archived: b.archivedAt != null })),
		grinders: live.grinders.map((g) => ({
			id: g.id,
			archived: g.archivedAt != null || g.deletedAt != null
		})),
		profiles: live.profiles.map((p) => ({ id: p.id, name: p.name })),
		activeBeanId: live.activeBeanId ?? undefined,
		activeGrinderId: live.activeGrinderId ?? undefined,
		stopOnWeight: live.stopOnWeight,
		autoTare: live.autoTare,
		lock: live.lock
	};
}

/** The core's plan for `shot` against `live`. */
export function dialInPlan(shot: DialInShot, live: DialInContext): DialInPlan {
	try {
		return JSON.parse(dialInFromShotJson(JSON.stringify({ shot, live }))) as DialInPlan;
	} catch {
		// Never expected: the input is this app's own data.
		return { apply: false, overrides: {}, notices: [], message: "Couldn't dial in from this shot" };
	}
}

/**
 * How Brew carries a plan out. There is no settings step: the plan never
 * writes a global setting.
 */
export interface DialInSteps {
	/** Make the bag active (it re-seeds the grind; awaited so the shot's grind lands last). */
	activateBean(id: string): Promise<void>;
	/** Make the grinder active. */
	activateGrinder(id: string): void;
	/** Load the profile. */
	loadProfile(id: string): void;
	/** Let the picks' re-seeds flush before the shot's values go on top. */
	settle(): Promise<void>;
	/** Brew's grind, as text. */
	setGrind(grind: string): void;
	/** One next-shot override. (A ratio isn't one of Brew's own yet: #662.) */
	setOverride(key: Exclude<keyof BrewOverrides, 'ratio'>, value: number): void;
	/** The plan's message; `warn` when it carries a notice or was refused. */
	notify(message: string, warn: boolean): void;
}

/** The overrides in the order Brew sets them. */
const OVERRIDE_KEYS = ['dose', 'yield', 'brewTemp', 'preinf'] as const satisfies readonly (keyof BrewOverrides)[];

/** Carry out `plan`: the picks first, then the grind and the overrides on top. */
export async function applyDialInPlan(plan: DialInPlan, steps: DialInSteps): Promise<void> {
	if (!plan.apply) {
		steps.notify(plan.message, true);
		return;
	}
	if (plan.beanId) await steps.activateBean(plan.beanId);
	if (plan.grinderId) steps.activateGrinder(plan.grinderId);
	if (plan.profileId) steps.loadProfile(plan.profileId);
	await steps.settle();
	if (plan.grind) steps.setGrind(plan.grind);
	for (const key of OVERRIDE_KEYS) {
		const value = plan.overrides[key];
		if (value != null) steps.setOverride(key, value);
	}
	steps.notify(plan.message, plan.notices.length > 0);
}
