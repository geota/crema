/**
 * `#lib/history/model.js` — the shot-history record shape.
 *
 * The core does not persist finished shots — `Event::ShotCompleted` only
 * reports a duration and a sample count, nothing it stores. So the web shell
 * keeps its own history: when a shot completes, the orchestrator snapshots the
 * buffered `shotTelemetry` series (the same `TelemetrySample[]` the live chart
 * plots) plus a little derived metadata into a {@link StoredShot}, and the
 * {@link HistoryStore} persists it to `localStorage`.
 *
 * A stored shot is therefore *self-contained*: the History page can redraw it
 * from `series` alone — no device, no re-fetch — exactly as the live
 * `LiveChart` draws an in-progress one.
 *
 * Named to mirror Rust's `de1_domain::StoredShot`. The Rust `ShotRecord` is
 * the raw telemetry sub-struct; the persisted top-level entry is called
 * `StoredShot` on both halves of the split.
 */

import type { StepSkip } from '#lib/core/crema-core.js';
import type { Bean, Roaster } from '#lib/bean/index.js';
import type {
	HistoryStats,
	RustShotMetadata,
	RustStoredShot,
	ShotStatInput,
	TimedSample
} from '#lib/core/index.js';
import type {
	DoseSource,
	DoseWeighed,
	RunRef,
	ShotMachine as CoreShotMachine,
	ShotSummary
} from '#lib/core/crema-core.js';
import type {
	BrewHistoryStats,
	BrewSeries,
	BrewStatInput,
	PourAverages,
	RpmEditGrind
} from '#lib/core/crema-core.js';
import {
	peaksForShot as wasmPeaksForShot,
	pourAveragesForShot as wasmPourAveragesForShot,
	historyStats as wasmHistoryStats,
	brewHistoryStats as wasmBrewHistoryStats,
	ratioForMethod as wasmRatioForMethod,
	grindEditRpm,
	rpmEditGrindJson,
	splitVisualizerGrindJson,
	uploadRefusedNoSamples as wasmUploadRefusedNoSamples,
	uploadRefusedShot as wasmUploadRefusedShot
} from '#lib/wasm/de1_wasm.js';
import type { TelemetrySample } from '#lib/state/index.js';
import { filenameStamp } from '#lib/utils/download.js';
import { fromWire } from './telemetry-wire';

/**
 * A snapshot of the current bean at the moment a shot was pulled. Stored on
 * the {@link StoredShot} so a later change to the current bean cannot rewrite
 * history — days-off-roast is derived from `roastedOn` against the shot's own
 * `completedAt`. Optional: a shot recorded before this field existed (or with
 * no bean logged) simply has none.
 *
 * **Snapshot semantics.** Every field here is the bean's
 * *frozen-at-completion* value — the shot's content source of truth.
 * The bean library's live row (looked up via {@link beanId}) is used
 * ONLY as a link pointer (e.g. wiring `coffee_bag_id` on Visualizer —
 * the live `Bean.visualizerId` is the link, never snapshotted into
 * history). Reading live-bean content for the shot would retroactively
 * rewrite history — renaming a bag would silently rewrite every past
 * shot's display name, the exact failure mode Beanconqueror has, which
 * is why Crema picked snapshots.
 *
 * `visualizerId` is deliberately NOT carried here — Visualizer ids are
 * stable once assigned, so reading the live bean for the `coffee_bag_id`
 * link is correct (and is the one place upload-time live-bean lookup is
 * legitimate). Snapshotting it would leak the link into the snapshot
 * layer for no gain.
 *
 * `tags` ARE carried here — a frozen snapshot of the bean's tags at
 * shot-completion time (see the `tags` field below + {@link snapshotFromBean}),
 * distinct from the mutable {@link StoredShot.tags} on the shot row, which the
 * user can re-tag freely without rewriting this snapshot. The shot row's own
 * tag copy is taken in `app.svelte.ts`'s `ShotCompleted` handler.
 */
export interface ShotBean {
	/**
	 * FK back into the bean library, when the shot was pulled with a library
	 * bag selected. `null` or missing for shots pulled before the library
	 * existed, or imported from a `.shot` file. The History UI uses this to
	 * resolve a click-through to the bean detail; an archived / deleted bag
	 * falls back to the snapshot strings.
	 *
	 * Also the live-lookup key for {@link
	 * $lib/visualizer/shot-sync.resolveCoffeeBagId} (which reads the live
	 * `Bean.visualizerId` as the upload's `coffee_bag_id` link pointer)
	 * and for the /history tag-filter live-fallback.
	 */
	readonly beanId?: string | null;
	/** The bean / coffee name at the time of the shot (Visualizer `bean_type`). */
	readonly name: string;
	/** The roastery at the time of the shot (Visualizer `bean_brand`). */
	readonly roasterName?: string | null;
	/** ISO `yyyy-mm-dd` roast date when the shot was pulled, or `null`. */
	readonly roastedOn?: string | null;
	/** Roast level on the 1..10 scale when the shot was pulled, or `null`. */
	readonly roastLevel?: number | null;
	/** The bean's tags at shot-completion time. */
	readonly tags?: string[];
	/**
	 * The bean's free-form notes at shot-completion time. Optional —
	 * legacy snapshots without this field deserialise cleanly.
	 * Wires to Visualizer's `bean_notes` on shot upload.
	 */
	readonly notes?: string;
	/**
	 * The bag's legacy grinder click setting (e.g. `"2.5"`, `"40"`), on old
	 * rows only: a new snapshot never carries it (REVIEW-FINAL S2). The
	 * fallback for a row with no grind of its own ({@link effectiveGrindSetting}).
	 */
	readonly grinderSetting?: string;
	/**
	 * The bag's legacy grinder NAME (e.g. "Niche Zero"), on old rows only: a
	 * new snapshot never carries it (REVIEW-FINAL S2).
	 */
	readonly grinder?: string;
}

/**
 * Snapshot a live {@link Bean} (+ its resolved roaster) into the
 * {@link ShotBean} content shape. The ONE canonical helper used at both
 * shot-completion time (`app.svelte.ts`'s `ShotCompleted` handler) and
 * retroactive bean-rebind time (`HistoryStore.setBean`) so the snapshot
 * shape can never drift between the two call sites.
 *
 * Returns `null` when `bean` is null/undefined — the call sites then
 * persist `shot.bean = null` (a bean-less shot).
 *
 * `notes` is omitted from the literal when empty so the persisted record
 * stays minimal. The bag's legacy `grinderSetting` / `grinder` are never
 * copied (REVIEW-FINAL S2, the core's `ShotBean::snapshot_of`): a new row's
 * grind and grinder are its own `metadata.grinderSetting` and
 * `grinderId` / `grinderModel`, so the old-row fallbacks read nothing for it.
 */
export function snapshotFromBean(
	bean: Bean | null | undefined,
	roaster: Roaster | null | undefined
): ShotBean | null {
	if (!bean) return null;
	return {
		beanId: bean.id,
		name: bean.name.trim(),
		roasterName: roaster?.name.trim() ?? null,
		roastedOn: bean.roastedOn,
		roastLevel: bean.roastLevel,
		tags: [...bean.tags],
		...(bean.notes ? { notes: bean.notes } : {})
	};
}

/**
 * Mint a stable id for a stored shot. Routes through the Rust core's
 * UUID v7 minter (`newShotId` in wasm — see `de1_domain::new_shot_id`)
 * once the wasm bundle is loaded, so shot ids match the same
 * lexicographically-sortable, time-prefixed scheme as profile ids.
 * Falls back to `crypto.randomUUID` during boot / SSR / tests where
 * the wasm core hasn't initialised yet.
 */
export function shotId(): string {
	if (typeof window !== 'undefined') {
		const cached = (window as { __cremaWasmCore?: { newShotId?: () => string } })
			.__cremaWasmCore;
		if (cached?.newShotId) {
			try {
				return cached.newShotId();
			} catch {
				// Fall through to the crypto fallback below.
			}
		}
	}
	const rnd =
		typeof crypto !== 'undefined' && 'randomUUID' in crypto
			? crypto.randomUUID()
			: Math.random().toString(36).slice(2) + Date.now().toString(36);
	return `shot:${rnd}`;
}

/**
 * Summary peaks over a shot's telemetry — derived on demand by
 * {@link peaksOf}. Mirrors Rust's `ShotPeaks` (the canonical
 * derivation lives in `de1_domain::shot::ShotRecord::peaks`); the
 * shell calls it via wasm so every shell consumes the identical
 * numbers.
 */
export interface ShotPeaks {
	/** Peak scale weight reached during the shot, grams, or `null`. */
	readonly peakWeight: number | null;
	/** Final scale weight at shot end, grams, or `null` if no scale. */
	readonly finalWeight: number | null;
	/** Peak group pressure reached, bar. */
	readonly peakPressure: number;
	/** Peak group-head temperature reached, °C. */
	readonly peakTemp: number;
}

/**
 * Machine identity frozen at shot completion — see {@link StoredShot.machine}.
 * The generated core {@link CoreShotMachine} (optional, never `null`), widened
 * to accept the `null`s that rows persisted before the core type existed may
 * carry (serde reads a JSON `null` as `None`, so both shapes deserialise).
 * New rows are written in the core shape — see {@link toCoreShotMachine}.
 */
export type ShotMachine = {
	[K in keyof CoreShotMachine]: undefined extends CoreShotMachine[K]
		? CoreShotMachine[K] | null
		: CoreShotMachine[K];
};

/** Normalise a persisted {@link ShotMachine} to the core shape (drops `null`s and blanks). */
export function toCoreShotMachine(m: ShotMachine): CoreShotMachine {
	return {
		serialNumber: m.serialNumber,
		...(m.firmwareVersion ? { firmwareVersion: m.firmwareVersion } : {}),
		...(m.model ? { model: m.model } : {})
	};
}

/**
 * The shell-side `ShotMetadata` — mirrors Rust's `ShotMetadata`
 * camelCase wire shape so the shell and Rust hold the same record on
 * read and write.
 */
export interface ShotMetadata {
	/** Dry coffee dose, grams. */
	dose?: number | null;
	/**
	 * Where {@link dose} came from (#664): the dose scale, typed, or the
	 * profile. A shot-detail edit makes it `typed`. Absent on older shots,
	 * imports and manual logs.
	 */
	doseSource?: DoseSource | null;
	/**
	 * The dose scale's capture the shot locked at its start (#664), kept
	 * through a later edit ("18.4 g · typed (weighed 18.1 g)").
	 */
	doseWeighed?: DoseWeighed | null;
	/** Weight in the cup, grams. */
	yieldOut?: number | null;
	/** Bean / roaster description (legacy single-line "brand · type"). */
	beans?: string | null;
	/** Grinder setting used. */
	grinderSetting?: string | null;
	/** Free-form tasting notes. Editable. */
	notes?: string | null;
	/**
	 * Forward-looking dial-in plan — what to change on the *next* shot
	 * ("go finer, +2 drops"). Kept apart from `notes` (how this shot
	 * tasted) so the brew screen can surface it when the bag is next
	 * selected. Local workflow state: not uploaded to Visualizer. Editable.
	 */
	nextPlan?: string | null;
	/** Personal rating, 0..5. `0` means unrated. Editable. */
	rating?: number | null;
	/** Total dissolved solids in the beverage, percent. */
	tds?: number | null;
	/** Extraction yield, percent. */
	extractionYield?: number | null;
	/**
	 * Water in, grams — the pour total for filter / immersion brews.
	 * Distinct from `yieldOut` (beverage in the cup): a 15 g / 250 g V60
	 * speaks its ratio in water-in (1:16.7), an espresso in beverage-out.
	 * Absent on espresso rows. Editable on manual brew logs.
	 */
	waterG?: number | null;
	/**
	 * Who made the shot. Exported as de1app's `my_name` (Visualizer's
	 * `barista`) and decaid's `workflow.context.baristaName`. Editable.
	 */
	barista?: string | null;
	/**
	 * Who drank it. Exported as de1app's `drinker_name` and decaid's
	 * `workflow.context.drinkerName` (Visualizer has no field). Editable.
	 */
	drinker?: string | null;
	/**
	 * How the yield target was held (#658): `'ratio'` for a ratio target;
	 * absent for grams. The target itself is always grams (`yieldTarget`).
	 */
	yieldMode?: 'grams' | 'ratio' | null;
	/** The ratio (1:x) the yield target came from, in ratio mode only. */
	targetRatio?: number | null;
}

/** `new`: a shot not stored yet, which takes its dose. `edit`: a stored one,
 * which takes or gives back the difference. `doseG`: the dose of a row without one. */
export interface DebitNow { kind: 'new' | 'edit'; doseG: number | null }

/**
 * One finished shot, persisted by the shell.
 *
 * Storage / wire shape — matches Rust's `de1_domain::StoredShot` field
 * for field (camelCase serde) so the same JSON round-trips through the
 * core's Crema JSONL exporter without translation. Pre-computed
 * derived metrics (peaks) are NOT stored here — derive them via
 * {@link peaksOf}. Chart-friendly flat samples come from
 * {@link flatSamplesOf}.
 *
 * Records persisted before this PR carried a denormalized shape
 * (`peakWeight` / `series` / top-level `dose`/`rating`/`notes`); the
 * history-store loader upcasts them in place on first read.
 */
export interface StoredShot {
	/** Schema version — `3` post-unification. */
	readonly formatVersion: number;
	/** Stable id — `shot:<uuid-v7>`. */
	readonly id: string;
	/** Unix epoch milliseconds the shot completed. */
	readonly completedAt: number;
	/** The active profile's name at the time of the shot, or `null`. */
	readonly profileName: string | null;
	/**
	 * The active profile, if known — full `Profile` JSON. Optional;
	 * shots recorded without a live profile only carry `profileName`.
	 */
	readonly profile?: unknown | null;
	/** Why the shot stopped, if an AutoStop drove it. */
	readonly stopReason?: unknown | null;
	/** The `Weight` stop was the core's estimate, the scale lost mid-shot
	 *  (core `StoredShot.stop_estimated`; older builds read it as `Weight`). */
	readonly stopEstimated?: boolean;
	/** A press of the scale's own button stopped the shot (core
	 *  `StoredShot.stop_by_scale_button`); stored as a manual stop
	 *  (`stopReason` null), which older builds read. */
	readonly stopByScaleButton?: boolean;
	/** The user stopped it from Crema (core `StoredShot.stop_by_user`). */
	readonly stopByUser?: boolean;
	/** The weight target that stopped it, grams (core `StoredShot.stop_target_g`). */
	readonly stopTargetG?: number;
	/** The step skips Crema sent (core `StoredShot.step_skips`). Absent on
	 *  shots from before they were recorded, empty when it sent none. */
	readonly stepSkips?: readonly StepSkip[];
	/** The first-step guard ran (core `StoredShot.first_step_guard`). */
	readonly firstStepGuard?: boolean;
	/** The cup weight estimated from the DE1's flow, grams, for a shot no
	 *  scale weighed (core `StoredShot.estimated_yield`). Never the yield:
	 *  `metadata.yieldOut` stays null and no upload sends it. */
	readonly estimatedYield?: number;
	/** The DE1's flow-calibration multiplier the shot ran with (core
	 *  `StoredShot.flow_multiplier`, #673). Absent when unknown and on shots
	 *  from before the field; never uploaded. */
	readonly flowMultiplier?: number;
	/** The weighed shots behind the learned retention that made
	 *  `estimatedYield` (core `StoredShot.estimate_model_shots`, #675).
	 *  Absent with the standard values. */
	readonly estimateModelShots?: number;
	/** Barista journal metadata (dose / yield / rating / notes …). */
	metadata: ShotMetadata;
	/**
	 * The recorded telemetry. `duration` is shot length in ms; `samples`
	 * is the wire-shape sample series the Rust core emits — flat
	 * `elapsed` (ms) + a nested DE1 `sample` + scale overlays.
	 */
	readonly record: {
		readonly duration: number;
		readonly samples: readonly TimedSample[];
	};
	/** Frozen-at-completion bean snapshot, or `null` if none was logged. */
	bean?: ShotBean | null;
	/**
	 * Equipment-level grinder model at completion time (e.g. "Niche
	 * Zero"). `null` means no grinder: the upload sends none (no settings
	 * fallback, REVIEW-FINAL S3). Editable post-completion.
	 */
	grinderModel?: string | null;
	/**
	 * The active grinder's id at shot start (#488, review F4): lookups use
	 * it, display uses the `grinderModel` snapshot. Absent on older rows,
	 * which are matched by name.
	 */
	grinderId?: string | null;
	/**
	 * The active profile's library id at shot start (save-boundaries F4):
	 * lookups use it, display uses `profileName`. Absent on older rows.
	 */
	profileId?: string | null;
	/** Shot-level free-form tags. Mutable. */
	tags?: string[];
	/** Yield target the user dialed in, grams (stop-on-weight target). */
	yieldTarget?: number | null;
	/** Brew water temperature the user dialed in, °C. */
	brewTempTarget?: number | null;
	/** Pre-infuse duration the user dialed in, seconds. */
	preinfuseTarget?: number | null;
	/** Whether stop-on-weight was armed for this shot. */
	stopOnWeight?: boolean;
	/** Whether auto-tare was armed for this shot. */
	autoTare?: boolean;
	/**
	 * Per-shot Visualizer privacy override — `'public' | 'unlisted' |
	 * 'private'`, or `null`/absent to inherit the settings default
	 * (`Settings.visualizerPrivacy`) at upload/patch time. Editable from
	 * the History detail's Sharing block.
	 */
	privacy?: 'public' | 'unlisted' | 'private' | null;
	/** Visualizer `shot.id` once uploaded; `null` until pushed. */
	visualizerId?: string | null;
	/**
	 * Decent account shot id once uploaded to decentespresso.com's shot
	 * history (geota/crema#84); `null`/absent until pushed. Core
	 * `StoredShot::decent_id` (so backups keep it); a legacy
	 * `uploaded:<ms>` placeholder marks an upload whose reply carried no id.
	 */
	decentId?: string | null;
	/**
	 * The Visualizer row's `updated_at` (unix s) when a pull last merged it:
	 * a pull skips a row at this version. Core `StoredShot::visualizer_updated_at`
	 * (so backups keep it); never uploaded.
	 */
	visualizerUpdatedAt?: number | null;
	/**
	 * The user pinned this shot (#311): its raw capture ignores the capture
	 * limit, and it is exempt from any cleanup. Core `StoredShot::pinned`;
	 * absent reads as not pinned, so old backups and rows are unchanged.
	 */
	pinned?: boolean;
	/**
	 * The shot to match for its coffee and profile. Core
	 * `StoredShot::match_mark`. The history store owns it: only a
	 * `markToMatch` write sets it, and a row written here never changes it.
	 */
	matchMark?: boolean;
	/**
	 * The DE1 this shot was pulled on, stamped at record time (#84). The
	 * Decent upload needs the serial (the server checks it belongs to the
	 * account); a shot recorded before this field falls back to the
	 * connected machine at upload time, which is then stamped here. Core
	 * `StoredShot::machine`.
	 */
	machine?: ShotMachine | null;
	/** Unix epoch ms when this shot was soft-deleted, or `null`. */
	deletedAt?: number | null;
	/**
	 * How this was brewed — a normalized method string (`"pourover"`,
	 * `"aeropress"`, `"espresso"` for a manually logged machine-free
	 * shot, …). Absent/`null` = machine espresso, so every pre-Brew-Log
	 * record is already valid (issue #10).
	 */
	brewMethod?: string | null;
	/**
	 * The display label snapshotted when the brew was saved with a custom
	 * method (`brewMethod` = `custom:<uuid>`) — shown when the method no
	 * longer resolves, so past brews keep their name. Mirrors the core's
	 * `StoredShot.brew_method_label`; absent for presets and free text.
	 */
	brewMethodLabel?: string | null;
	/** The guided-session recipe name, snapshot at completion. */
	recipeName?: string | null;
	/** Frozen link to the recipe run this row belongs to (core `RunRef`). */
	run?: RunRef;
	/** A light history row for a run with neither a shot nor a hand brew. Absent when false. */
	runOnly?: boolean;
	/**
	 * Weight-only guided-session telemetry. Absent for machine shots
	 * (their telemetry is `record.samples`) and manual logs (none at
	 * all). Downsampled to ≤200 samples before persisting.
	 */
	brewSeries?: BrewSeries | null;
	/**
	 * Grams this row actually took from its bag: less than the dose when the
	 * bag ran out, 0 when it was empty, untracked or never debited. What
	 * moving the shot off the bag credits back. Absent on a row from before
	 * the field and on a row with no bag. Core `StoredShot::bag_debit`.
	 */
	bagDebit?: number | null;
	/**
	 * This row takes from its bag when history.db stores it (X70). Only on its
	 * way there: the store reads it, and never keeps it. It is part of the row
	 * so that it is in every place a row waits. Sent again for a row that is
	 * stored it moves nothing, unless the bag or dose differs.
	 */
	debitNow?: DebitNow;
	/**
	 * The shot is a replay of a capture, not a live pull (#488 batch 6): it is
	 * recorded and marked in History, but never uploaded and never debits a
	 * bag. Core `StoredShot::replay`; absent when false.
	 */
	replay?: boolean;
	/**
	 * A remote's copy of the hub's shot (#488 follow-up 51): history only,
	 * never debited, so moving it to another bag moves nothing. Only Android
	 * remotes write it; the web keeps it on rows from an Android backup. Core
	 * `StoredShot::mirror_copy`; absent when false.
	 */
	mirrorCopy?: boolean;
	/**
	 * What a connected grinder reported for the shot (#488 phase 2): core
	 * `StoredShot::grinder_observed`, a `ShotGrinderObservation`. Kept as the
	 * object it came in, so a newer build's fields survive; absent = none.
	 */
	grinderObserved?: Record<string, unknown>;
	/** Grinding speed, rpm: core `StoredShot::grind_rpm`; absent = none. */
	grindRpm?: number;
}

/**
 * A history row (#310 P4w, SPEC §4): a stored shot without its heavy parts
 * (samples, profile, brew series), with its {@link ShotSummary}. What the
 * history's lists hold; `history.loadShot(id)` gives the whole
 * {@link StoredShot} to whatever draws, sends or writes the curve.
 *
 * The heavy fields are gone from the type, not merely empty, so a row can't
 * be read as "a shot with no telemetry" by mistake: the compiler sends every
 * such reader to the summary or to `loadShot`.
 */
export type ShotRow = Omit<StoredShot, 'record' | 'profile' | 'brewSeries'> & {
	readonly record: { readonly duration: number };
	readonly summary: ShotSummary;
};

/** What a row and a whole shot both carry: every field but the heavy ones. */
export type ShotFields = Omit<StoredShot, 'record' | 'profile' | 'brewSeries'> & {
	readonly record: { readonly duration: number };
};

/** A row, or a whole shot: the helpers below read either. */
export type AnyShot = ShotRow | StoredShot;

/** Whether `shot` is a {@link ShotRow}: it carries a summary, not samples. */
export function isShotRow(shot: AnyShot): shot is ShotRow {
	return (shot as { summary?: unknown }).summary != null && !Array.isArray((shot.record as { samples?: unknown }).samples);
}

/**
 * How many machine samples `shot` has: counted for a whole shot, from the
 * summary for a row. `null` when a row's series couldn't be read: unknown,
 * which is neither "none" nor "some".
 */
export function sampleCountOf(shot: AnyShot): number | null {
	if (isShotRow(shot)) return shot.summary.sampleCount ?? null;
	return shot.record.samples.length;
}

/** How many samples a brew's scale series has. */
export function brewSampleCountOf(shot: AnyShot): number {
	if (isShotRow(shot)) return shot.summary.brewSampleCount;
	return shot.brewSeries?.samples.length ?? 0;
}

/** Whether `shot` has a machine curve: known to have samples. */
export function hasSamples(shot: AnyShot): boolean {
	return (sampleCountOf(shot) ?? 0) > 0;
}

/**
 * The row's method for display purposes: the stored method for brew
 * rows, `null` for machine espresso. A manually logged espresso
 * (`brewMethod: "espresso"`) also returns `"espresso"` — it renders
 * with the espresso mark but the "logged" provenance tag.
 */
export function methodOf(shot: Pick<StoredShot, 'brewMethod'>): string | null {
	const m = shot.brewMethod?.trim();
	return m ? m.toLowerCase() : null;
}

/**
 * Whether this row is a Brew Log entry of any kind — `brewMethod` set,
 * manual or guided (issue #10). Brew rows are local-only: they never reach
 * an upload path (Visualizer or the Decent account — auto, manual or
 * backlog), show no upload menu or cloud pip, and carry no DE1 machine
 * stamp. Mirrors Rust `StoredShot::is_brew_log` and Android `isBrewLog`:
 * any non-null `brewMethod` — including `""` from an old or foreign
 * record — makes a row a brew log.
 */
export function isBrewLog(shot: Pick<StoredShot, 'brewMethod'>): boolean {
	// Presence, not content: `brewMethod: ""` is still a brew (core rule).
	// Neither shell writes an empty method — saves normalize it to `null`.
	return shot.brewMethod != null;
}

/**
 * Whether no upload may take this row: a machine shot with no telemetry (core
 * `upload_refused_no_samples`). `sampleCount` overrides the stored series when
 * the caller still holds the full one.
 */
export function refusedNoSamples(shot: AnyShot, sampleCount: number | null = sampleCountOf(shot)): boolean {
	// Unknown (a series that couldn't be read) is not "none": the core is
	// asked about a count only when there is one.
	if (sampleCount == null) return false;
	return wasmUploadRefusedNoSamples(isBrewLog(shot), sampleCount);
}

/**
 * Whether every upload (Visualizer or the Decent account; automatic, manual or
 * a bulk sweep) must refuse this row (core `upload_refused_shot`): a replay
 * (#488 batch 6: recorded, never uploaded), or a machine shot with no
 * telemetry. `sampleCount` as {@link refusedNoSamples}.
 */
export function uploadRefused(shot: AnyShot, sampleCount: number | null = sampleCountOf(shot)): boolean {
	const replay = shot.replay === true;
	// Unknown (a series that couldn't be read) is not "none": a replay is
	// refused either way.
	if (sampleCount == null) return replay;
	return wasmUploadRefusedShot(isBrewLog(shot), sampleCount, replay);
}

/**
 * Whether this row was *manually logged*: a method was declared but no
 * telemetry of any kind was captured. Manual rows keep dose / water /
 * time / temp / method editable in the detail pane (user-entered facts,
 * not measurements) and never enter a Visualizer upload queue. Mirrors
 * Rust `StoredShot::is_manual_log`.
 */
export function isManualLog(shot: AnyShot): boolean {
	if (!isBrewLog(shot)) return false;
	// A row's counts are its summary's (#310 SPEC §4): an unknown count
	// (`null`, a series that couldn't be read) is not manual.
	if (isShotRow(shot)) return shot.summary.sampleCount === 0 && shot.summary.brewSampleCount === 0;
	return shot.record.samples.length === 0 && !shot.brewSeries;
}

/**
 * Whether the row reads "· logged": manually logged ({@link isManualLog})
 * and not a recipe run's. A run's hand brew with no scale has no telemetry
 * either, but it was made on the runner, not logged afterwards.
 */
export function isLoggedByHand(shot: AnyShot): boolean {
	return isManualLog(shot) && shot.run == null;
}

/**
 * Whether the row has any drawable telemetry — the DE1 sample series or
 * a guided-brew weight series. Drives the row sparkline / detail chart
 * slot: rows without either show the method mark instead.
 */
export function hasTelemetry(shot: AnyShot): boolean {
	return hasSamples(shot) || brewSampleCountOf(shot) > 0;
}

/**
 * Insertion-ordered bounded cache: a `Map` that evicts its least-recently-used
 * key once it passes `cap`, and re-inserts a key on `get` so hot entries stay
 * at the tail. Bounds the per-session pour-average / flat-sample memoisation so a long
 * browse of history can't grow these module-level Maps without limit (GEN5 —
 * `flatCache` could otherwise reach tens of MB and get the mobile tab killed).
 */
class BoundedCache<V> {
	private readonly map = new Map<string, V>();
	private readonly cap: number;
	constructor(cap: number) {
		this.cap = cap;
	}
	get(key: string): V | undefined {
		const v = this.map.get(key);
		if (v !== undefined) {
			// Re-insert to mark most-recently-used (Map keeps insertion order).
			this.map.delete(key);
			this.map.set(key, v);
		}
		return v;
	}
	set(key: string, value: V): void {
		if (this.map.has(key)) {
			this.map.delete(key);
		} else if (this.map.size >= this.cap) {
			const oldest = this.map.keys().next().value;
			if (oldest !== undefined) this.map.delete(oldest);
		}
		this.map.set(key, value);
	}
}

/** A summary's peaks. */
function peaksOfSummary(summary: ShotSummary): ShotPeaks {
	return {
		peakWeight: summary.peakWeight ?? null,
		finalWeight: summary.finalWeight ?? null,
		peakPressure: summary.peakPressure,
		peakTemp: summary.peakTemp
	};
}

/**
 * A shot's peaks. A row's are in its summary, worked out by the core when
 * the row was saved (#310 SPEC §4), so a list reads them with no wasm call
 * and no cache. A whole shot's come from the core (`ShotRecord::peaks`).
 *
 * Zero-shaped (all `null` / `0`) when the wasm call fails — defensive only;
 * the core's parser is infallible for the wire-shape inputs the shell stores.
 */
export function peaksOf(shot: AnyShot): ShotPeaks {
	if (isShotRow(shot)) return peaksOfSummary(shot.summary);
	try {
		return JSON.parse(wasmPeaksForShot(JSON.stringify(shot))) as ShotPeaks;
	} catch {
		return { peakWeight: null, finalWeight: null, peakPressure: 0, peakTemp: 0 };
	}
}

const pourAveragesCache = new BoundedCache<PourAverages | null>(64);
/**
 * The pour's averages (pressure, flow, head temperature), from the first flow
 * to the last — derived on display by the core (`de1_domain::pour_averages`,
 * #299), like {@link peaksOf}; nothing is stored. `null` when the shot's
 * samples hold no pour (no telemetry, an import without it), so the detail
 * shows nothing rather than zeros.
 */
export function pourAveragesOf(shot: StoredShot): PourAverages | null {
	const key = `${shot.id}:${shot.record.samples.length}`;
	const cached = pourAveragesCache.get(key);
	if (cached !== undefined) return cached;
	try {
		const averages = JSON.parse(wasmPourAveragesForShot(JSON.stringify(shot))) as PourAverages | null;
		pourAveragesCache.set(key, averages);
		return averages;
	} catch {
		return null;
	}
}

/**
 * The yield (grams in the cup) to DISPLAY for a stored shot. Prefers the
 * recorded settled weight — `metadata.yieldOut`, the core
 * `ShotMetricsAccumulator`'s post-drip "cup at rest" value — over the
 * sample-derived peak, because crema's drip-compensated stop-at-weight halts
 * the pump early so the last recorded sample is the mid-drip stop-moment
 * weight, not the settled weight (geota/crema#64). Keeps the app's own yield
 * in agreement with what the exporter reports to Visualizer (which reads the
 * same `yieldOut` as `drink_weight`) and with Android (which already displays
 * the settled `yieldG`). Falls back to the peak for older shots that predate
 * persisting `yieldOut`. Pass a precomputed `peaks` to avoid a redundant wasm
 * call at a site that already has it.
 */
/**
 * The flow-estimated cup weight of a shot no scale weighed, grams, or `null`
 * when the shot has a measured yield (or no estimate). Shown marked as an
 * estimate, never in place of {@link yieldOf} in sums or ratios.
 */
export function estimatedYieldOf(shot: AnyShot, peaks?: ShotPeaks): number | null {
	if (yieldOf(shot, peaks) != null) return null;
	const est = shot.estimatedYield;
	return est != null && Number.isFinite(est) && est > 0 ? est : null;
}

/**
 * The shot-detail line for the flow multiplier the shot ran with (#673):
 * `Flow ×1.06`, or `Flow —` when the shot recorded the field as unknown;
 * `null` (no line) on a shot that didn't record it.
 */
export function flowMultiplierLine(shot: { readonly flowMultiplier?: number | null }): string | null {
	const c = shot.flowMultiplier;
	if (c === undefined) return null;
	return c != null && Number.isFinite(c) && c > 0 ? `Flow ×${c.toFixed(2)}` : 'Flow —';
}

export function yieldOf(shot: AnyShot, peaks?: ShotPeaks): number | null {
	const settled = shot.metadata?.yieldOut;
	if (settled != null && settled > 0) return settled;
	const p = peaks ?? peaksOf(shot);
	return p.finalWeight ?? p.peakWeight ?? null;
}

/**
 * The History page's stat strip over a (filter/range-scoped) set of
 * shots — one core derivation shared with Android (review #41,
 * `de1_domain::history_stats`). Ships a light 5-field projection per
 * row over the wasm boundary, with the weights derived via the cached
 * {@link peaksOf}. `null` when the wasm call rejects (never in
 * practice — the projection is built typed).
 */
export function statsOf(shots: readonly AnyShot[]): HistoryStats | null {
	const rows: ShotStatInput[] = shots.map((s) => {
		const p = peaksOf(s);
		return {
			durationMs: s.record.duration,
			finalWeightG: p.finalWeight ?? undefined,
			peakWeightG: p.peakWeight ?? undefined,
			doseG: s.metadata.dose ?? undefined,
			rating: s.metadata.rating ?? undefined
		};
	});
	try {
		return JSON.parse(wasmHistoryStats(JSON.stringify(rows))) as HistoryStats;
	} catch {
		return null;
	}
}

/**
 * The method-aware stat strip (issue #10) — {@link statsOf}'s Brew Log
 * sibling. Adds water-in + method per row so the core can apply the
 * mixed-set scoping rules (`de1_domain::brew_history_stats`): count /
 * beans-used / rating span every row; weight / ratio / time scope to
 * espresso rows in a mixed set (the strip tags those tiles "esp") or to
 * the single method the whole set belongs to.
 */
export function brewStatsOf(shots: readonly AnyShot[]): BrewHistoryStats | null {
	const rows: BrewStatInput[] = shots.map((s) => {
		const p = peaksOf(s);
		return {
			durationMs: s.record.duration,
			finalWeightG: s.metadata.yieldOut ?? p.finalWeight ?? undefined,
			peakWeightG: p.peakWeight ?? undefined,
			doseG: s.metadata.dose ?? undefined,
			waterG: s.metadata.waterG ?? undefined,
			rating: s.metadata.rating ?? undefined,
			brewMethod: s.brewMethod ?? undefined
		};
	});
	try {
		return JSON.parse(wasmBrewHistoryStats(JSON.stringify(rows))) as BrewHistoryStats;
	} catch {
		return null;
	}
}

/**
 * Flatten the wire-shape sample series into the chart-friendly
 * {@link TelemetrySample} shape the live + history charts consume.
 *
 * Two responsibilities, kept separate:
 *  - **Cell-by-cell projection** — `fromWire` in `./telemetry-wire`
 *    handles each sample as a pure inverse of `toWire`.
 *  - **Resistance fallback** — when a stored sample has no resistance
 *    signal, compute it from the per-sample pressure / flow²
 *    (the de1app/DSx P/F² formula) so the history chart can still
 *    show a resistance trace for shots recorded before the field
 *    was carried on the wire. This is NOT inverse of `toWire`; it's
 *    a chart-side enrichment.
 *
 * Cheap (per-sample object spread); cached per shot id + record-length.
 */
// Flat samples are memory-heavy (full per-sample arrays) but cheap to recompute,
// so cap tighter than peaks — a generous viewport's worth.
const flatCache = new BoundedCache<TelemetrySample[]>(128);
export function flatSamplesOf(shot: StoredShot): TelemetrySample[] {
	const key = `${shot.id}:${shot.record.samples.length}`;
	const cached = flatCache.get(key);
	if (cached) return cached;
	const out: TelemetrySample[] = shot.record.samples.map((t) => {
		const sample = fromWire(t);
		// Chart-side enrichment: derive resistance from pressure / flow²
		// when no per-sample signal is recorded — legacy shots and any
		// pulled remote that didn't carry the resistance channel.
		if (sample.resistance === null && t.sample.groupFlow > 0.05) {
			return {
				...sample,
				resistance: t.sample.groupPressure / (t.sample.groupFlow * t.sample.groupFlow)
			};
		}
		return sample;
	});
	flatCache.set(key, out);
	return out;
}

/**
 * The grind THIS shot was pulled at, as a raw setting string (issue #16):
 * the shot's own `metadata.grinderSetting` (set by the History grind
 * stepper, or carried by an import), else the frozen bean snapshot's
 * reference setting; `null` when neither. ONE precedence shared by the
 * history rows/detail ({@link grindLabel}) and the Visualizer wire
 * (upload + PATCH) — what the app displays is exactly what syncs.
 * Mirrors Android `StoredShot.effectiveGrindSetting`.
 */
export function effectiveGrindSetting(shot: Pick<StoredShot, 'metadata' | 'bean'>): string | null {
	// Optional-chained: rows mid-import (and test fixtures) can lack the
	// metadata object entirely before the loader upcast runs.
	const own = shot.metadata?.grinderSetting?.trim();
	if (own) return own;
	const snap = shot.bean?.grinderSetting?.trim();
	return snap || null;
}

/** The speed a grind text ends in ("15 1200rpm" → 1200), or `null`: the core's split of a Visualizer grind. */
export function trailingSpeed(text: string): number | null {
	return (JSON.parse(splitVisualizerGrindJson(text)) as { grindRpm: number | null }).grindRpm ?? null;
}

/** Whether `text` already ends in `rpm` ("15 1200rpm"). */
function endsInSpeed(text: string, rpm: number): boolean {
	return trailingSpeed(text) === rpm;
}

/**
 * The grind a shot keeps when its speed is edited to `rpm` (REVIEW-557 M1,
 * the core's `rpm_edit_grind`): the effective grind (a pulled shot's may live
 * on its bean snapshot) with its trailing speed replaced or dropped; the
 * stored grind as it is when that changes nothing. `clearBeanGrind`: the
 * snapshot held only the speed being cleared and goes too, so it doesn't come
 * back (REVIEW-555 recheck).
 */
export function rpmEditGrind(
	shot: Pick<StoredShot, 'metadata' | 'bean'>,
	rpm: number | null
): { grinderSetting: string | null; clearBeanGrind: boolean } {
	const edit = JSON.parse(
		rpmEditGrindJson(shot.metadata?.grinderSetting ?? undefined, shot.bean?.grinderSetting ?? undefined, rpm ?? undefined)
	) as RpmEditGrind;
	return { grinderSetting: edit.grinderSetting ?? null, clearBeanGrind: edit.clearBeanGrind };
}

/**
 * The speed a shot keeps when its grind is edited to `grind` (REVIEW-557 M1,
 * the core's `grind_edit_rpm`): one typed in the grind ("15 1300rpm") wins,
 * else the one it had.
 */
export function grindEditSpeed(grind: string | null, had: number | null): number | null {
	return grindEditRpm(grind ?? undefined, had ?? undefined) ?? null;
}

/** `shot` with `grindRpm` set to `rpm`, or without it for `null`. */
function withSpeed<T extends { grindRpm?: number }>(shot: T, rpm: number | null): T {
	const { grindRpm: _old, ...rest } = shot;
	return (rpm != null ? { ...rest, grindRpm: rpm } : rest) as T;
}

/**
 * A History grind edit (REVIEW-557 M1): the grind as typed, and the speed it
 * names ("15 1300rpm") or the one the shot had.
 */
export function editShotGrind<T extends Pick<StoredShot, 'metadata' | 'grindRpm'>>(
	shot: T,
	grinderSetting: string | null
): T {
	const next = withSpeed(shot, grindEditSpeed(grinderSetting, shot.grindRpm ?? null));
	return { ...next, metadata: { ...shot.metadata, grinderSetting } };
}

/**
 * A History speed edit (REVIEW-557 M1): the speed, and the effective grind with
 * its trailing speed following it ({@link rpmEditGrind}).
 */
export function editShotRpm<T extends Pick<StoredShot, 'metadata' | 'bean' | 'grindRpm'>>(
	shot: T,
	rpm: number | null
): T {
	const next = withSpeed(shot, rpm);
	const { grinderSetting, clearBeanGrind } = rpmEditGrind(shot, rpm);
	const edited = { ...next, metadata: { ...shot.metadata, grinderSetting } };
	if (!clearBeanGrind || !shot.bean) return edited;
	const { grinderSetting: _cleared, ...bean } = shot.bean;
	return { ...edited, bean };
}

/**
 * "Grind N" display form of {@link effectiveGrindSetting}, with the shot's
 * speed when it has one ("Grind 480 · 700 rpm"; a text that already ends in
 * it, "15 1200rpm", shows as it is), or `null`.
 */
export function grindLabel(shot: Pick<StoredShot, 'metadata' | 'bean' | 'grindRpm'>): string | null {
	const setting = effectiveGrindSetting(shot);
	const rpm = shot.grindRpm ?? null;
	const speed = rpm != null && !(setting && endsInSpeed(setting, rpm)) ? `${rpm} rpm` : null;
	if (setting) return speed ? `Grind ${setting} · ${speed}` : `Grind ${setting}`;
	return speed ? `Grind ${speed}` : null;
}

/** The fields of a shot's grinder observation the History detail reads (core `ShotGrinderObservation`). */
interface ObservationFields {
	readonly source?: string;
	readonly setting?: string;
	readonly grindRpm?: number;
	readonly feedRpm?: number;
	readonly grindMs?: number;
}

/**
 * What the connected grinder reported for `shot` (spec grinder-ble §7), for
 * the History detail: "480 μm · 700 rpm · feed 50 · 9.8 s grind · from Motto
 * 80", or "… · reading at shot start" when no grind was detected; `edited`
 * when the shot's grind differs from the grinder's ("Edited (grinder said
 * 480)"; derived, never stored: `same` is the core's `same_grind`). `null`
 * for a shot with no observation.
 */
export function grinderObservationText(
	shot: Pick<StoredShot, 'metadata' | 'grinderObserved' | 'grinderModel'>,
	format: (grind: string) => string,
	same: (a: string, b: string) => boolean
): { readonly line: string; readonly edited: string | null } | null {
	const o = shot.grinderObserved as ObservationFields | undefined;
	if (!o || typeof o !== 'object') return null;
	const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
	const said = typeof o.setting === 'string' && o.setting.trim() !== '' ? o.setting.trim() : null;
	const parts: string[] = [];
	if (said) parts.push(format(said));
	const rpm = num(o.grindRpm);
	if (rpm != null) parts.push(`${rpm} rpm`);
	const feed = num(o.feedRpm);
	if (feed != null) parts.push(`feed ${feed}`);
	const ms = num(o.grindMs);
	if (ms != null) parts.push(`${(ms / 1000).toFixed(1)} s grind`);
	else if (o.source === 'AtShotStart') parts.push('reading at shot start');
	const from = shot.grinderModel?.trim();
	if (from) parts.push(`from ${from}`);
	if (parts.length === 0) return null;
	const grind = shot.metadata?.grinderSetting?.trim() || null;
	const edited = said && !(grind && same(grind, said)) ? `Edited (grinder said ${format(said)})` : null;
	return { line: parts.join(' · '), edited };
}

/**
 * The method-aware `1:N` label — the core's `ratio_for_method` (espresso:
 * yield ÷ dose; filter: water-in ÷ dose, yield fallback), the same rule
 * Android's `methodRatioLabel` calls. No dose means no ratio (`1:—`) for
 * every method: an 18 g espresso default would invent a number.
 */
export function ratioLabel(record: AnyShot): string {
	const dose = record.metadata.dose;
	const water = record.metadata.waterG;
	const r = wasmRatioForMethod(
		methodOf(record) ?? undefined,
		dose != null && dose > 0 ? dose : undefined,
		water != null && water > 0 ? water : undefined,
		yieldOf(record) ?? undefined
	);
	return r == null || !Number.isFinite(r) ? '1:—' : `1:${r.toFixed(1)}`;
}


/** A timestamped `.shot.json` filename for a v2-JSON-exported shot. */
export function shotFilename(record: Pick<StoredShot, 'completedAt'>): string {
	const d = new Date(record.completedAt);
	const seconds = String(d.getSeconds()).padStart(2, '0');
	return `${filenameStamp(d)}${seconds}.shot.json`;
}
