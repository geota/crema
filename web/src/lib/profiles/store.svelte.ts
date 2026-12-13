/**
 * `#lib/profiles/store` — the profile library store.
 *
 * Backs the `/profiles` library grid and the editor. Two sources merge into
 * one reactive list:
 *
 *  1. **Built-in profiles** — *real*. Pulled from the wasm core via the
 *     `#lib/core` facade's `builtinProfiles()` and adapted with
 *     `fromCoreProfile`. Read-only: the built-in corpus is fixed at compile
 *     time in the Rust core. Editing a built-in duplicates it to a custom
 *     profile.
 *  2. **Custom profiles** — *real persistence*. Created / edited by the user
 *     and stored in `localStorage`. Crema's web shell is a static, client-only
 *     PWA — there is no server — so `localStorage` is the right store. It also
 *     records **overrides** for built-ins: a built-in's pin / last-used state
 *     is user data, so it persists separately keyed by the built-in id.
 *
 * Everything — create, edit, save, delete, pin — survives a reload.
 *
 * The store is a Svelte 5 `$state` class; obtain the singleton with
 * {@link getProfileStore}. It loads lazily on first use: built-ins arrive
 * asynchronously (the wasm core load), custom profiles synchronously from
 * `localStorage`.
 */

import { SvelteSet } from 'svelte/reactivity';

import { loadCore } from '#lib/core/index.js';
import { refreshStopTargetsProjection } from '#lib/state/ui-state.svelte.js';
import { onShotFinished, shotIsOpen } from '#lib/restore/tab-safety.js';
import {
	followOtherTabs,
	isIdOrNull,
	isJsonObject,
	readJson,
	readStore,
	writeJson,
	writeJsonChecked
} from '#lib/utils/storage.js';
import {
	builtinCremaProfiles,
	toCoreProfile,
	type CremaProfile
} from './model';
import { withDerivedBrewTemp, withRatioYield } from './fingerprint';
import { profilesToExport } from './profile-file';

/** localStorage key for the user's custom profiles (a `CremaProfile[]`). */
const CUSTOM_KEY = 'crema.profiles.custom.v1';

/**
 * localStorage key for per-built-in overrides — a map of built-in profile
 * UUID → `{ pinned, lastUsed }`. Built-ins themselves are not stored (they
 * come from the core); only the user-owned bits of their state are.
 */
const OVERRIDES_KEY = 'crema.profiles.builtinOverrides.v1';

/** localStorage key for the id of the profile marked "active" on Brew. */
const ACTIVE_KEY = 'crema.profiles.activeId.v1';

/**
 * One-shot migration: pre-2026-05 custom profiles were minted with a
 * `custom:<uuid>` id prefix; the editor since switched to bare UUIDs but
 * never migrated the persisted records. Strip the prefix on load so the
 * `/profiles/{uuid}/edit` route + every store lookup work with a plain
 * UUID. Idempotent (a profile whose id is already a bare UUID is returned
 * unchanged) and lossless (the underlying UUID is preserved).
 */
function stripLegacyIdPrefix(profiles: CremaProfile[]): CremaProfile[] {
	return profiles.map((p) =>
		p.id.startsWith('custom:') ? { ...p, id: p.id.slice('custom:'.length) } : p
	);
}

/** Same migration applied to the persisted active-profile id. */
function stripLegacyIdPrefixOnId(id: string | null): string | null {
	if (id == null) return null;
	return id.startsWith('custom:') ? id.slice('custom:'.length) : id;
}

/**
 * localStorage key for the set of built-in ids the user has chosen to
 * hide from the library. Built-ins are compiled into the wasm binary
 * and can't be truly deleted (the PWA has no server to persist a
 * deletion against); a hide-list lets users tidy up the grid without
 * losing the ability to restore later.
 */
const HIDDEN_BUILTINS_KEY = 'crema.profiles.hiddenBuiltins.v1';

/** The user-owned, persisted slice of a built-in profile's state. */
interface BuiltinOverride {
	/** Whether the user pinned this built-in to favorites. */
	pinned: boolean;
	/** A human "last used" label, or null. */
	lastUsed: string | null;
}

/** A store's value, or `fallback` for any outcome that isn't a loaded value. */
function storedOr<T>(key: string, fallback: T, what: string, valid: (v: unknown) => boolean): T {
	const read = readStore<T>(key, { what, valid });
	return read.kind === 'loaded' ? read.value : fallback;
}

/**
 * The reactive profile library. One instance per app — {@link getProfileStore}.
 */
export class ProfileStore {
	/** The built-in profiles, adapted from the core. Empty until loaded. */
	private builtins = $state.raw<CremaProfile[]>([]);
	/** The user's custom profiles, from localStorage. */
	private custom = $state.raw<CremaProfile[]>(
		stripLegacyIdPrefix(storedOr<CremaProfile[]>(CUSTOM_KEY, [], 'custom profiles', Array.isArray))
	);
	/** Per-built-in user overrides (pin / last-used). */
	private overrides = $state.raw<Record<string, BuiltinOverride>>(
		storedOr<Record<string, BuiltinOverride>>(OVERRIDES_KEY, {}, 'profile settings', isJsonObject)
	);
	/**
	 * The set of built-in ids the user has hidden from the library.
	 * Persisted to localStorage. A hidden built-in is excluded from
	 * `all` but is still in `builtins` — restoring it is just removing
	 * the id from this set. `SvelteSet` so add/delete mutate in place
	 * and stay reactive — no per-toggle full-set allocation.
	 */
	private hiddenBuiltins = new SvelteSet<string>(
		storedOr<string[]>(HIDDEN_BUILTINS_KEY, [], 'hidden profiles list', Array.isArray)
	);
	/** The id of the profile marked active on the Brew dashboard. */
	activeId = $state<string | null>(stripLegacyIdPrefixOnId(readJson<string | null>(ACTIVE_KEY, null, { valid: isIdOrNull })));
	/**
	 * Optional hook fired from {@link setActive} after the activeId
	 * mutation, passing the resolved {@link CremaProfile} (or `null` if
	 * the profile was deactivated / not found). The orchestrator
	 * registers this at boot to eagerly upload the activated profile to
	 * the DE1 — fire-and-forget, fingerprint-gated. Keeping the wiring
	 * here means every `setActive` call site (BrewDashboard, ProfileEditor,
	 * ShotDetail, profiles page, library delete-self) gets the upload
	 * for free without needing a direct `CremaApp` reference.
	 */
	onActivate?: (profile: CremaProfile | null) => void;
	/**
	 * Optional hook fired from {@link delete} after a profile is removed,
	 * passing its id. The orchestrator registers this at boot to clear any
	 * bean linked-profile references (the bean store can't be imported here
	 * — `#lib/bean/activate.js` imports this module, so a static import would
	 * cycle).
	 */
	onDeleted?: (id: string) => void;
	/** Whether the built-in load has finished (drives the grid's loading state). */
	loaded = $state(false);

	/**
	 * The in-flight (or settled) built-in load promise — the atomic guard so the
	 * async load runs exactly once. Storing the `Promise` itself, rather than a
	 * boolean, closes the race where two synchronous callers both observe a
	 * not-yet-started load: the first caller assigns it, every later caller sees
	 * the same promise and awaits it.
	 */
	private loadPromise: Promise<void> | undefined;

	/**
	 * The full visible library — built-ins (with user overrides folded
	 * in, minus those the user has hidden) followed by custom profiles.
	 * Reactive: any mutation re-renders the grid.
	 */
	get all(): CremaProfile[] {
		const builtins = this.builtins
			.filter((b) => !this.hiddenBuiltins.has(b.id))
			.map((b) => this.applyOverrides(b));
		return [...builtins, ...this.custom];
	}

	/**
	 * Only the built-in profiles the user has hidden — drives the
	 * Profiles page's "Hidden" filter pill. Same override-folding as
	 * `all` so a hidden-then-pinned-then-hidden round-trip preserves
	 * the user's earlier pin state.
	 */
	get hiddenBuiltinProfiles(): CremaProfile[] {
		return this.builtins
			.filter((b) => this.hiddenBuiltins.has(b.id))
			.map((b) => this.applyOverrides(b));
	}

	/**
	 * What "Export all profiles" writes, in order (#634): the core's
	 * `profiles_to_export` over the library, overrides folded in. Hidden
	 * built-ins are left out; Android exports the same set.
	 */
	get exportable(): CremaProfile[] {
		const byId = new Map([...this.builtins.map((b) => this.applyOverrides(b)), ...this.custom].map((p) => [p.id, p]));
		const ids = profilesToExport(
			this.builtins.map((b) => b.id),
			this.custom.map((p) => p.id),
			[...this.hiddenBuiltins]
		);
		return ids.flatMap((id) => byId.get(id) ?? []);
	}

	/** How many built-ins the user has hidden — gates the filter pill. */
	get hiddenBuiltinCount(): number {
		return this.hiddenBuiltins.size;
	}

	/** Check whether a specific built-in is currently hidden. */
	isHidden(id: string): boolean {
		return this.hiddenBuiltins.has(id);
	}

	/** Internal: fold per-built-in `pinned`/`lastUsed` overrides onto a base profile. */
	private applyOverrides(base: CremaProfile): CremaProfile {
		const ov = this.overrides[base.id];
		return ov ? { ...base, pinned: ov.pinned, lastUsed: ov.lastUsed } : base;
	}

	constructor() {
		// After the field initializers ran `stripLegacyIdPrefix*` over the
		// raw localStorage data, persist the migrated values so subsequent
		// loads observe clean ids. The writes are no-ops when nothing was
		// migrated (`writeJson` doesn't diff, but the cost is one
		// `JSON.stringify` once per app boot — negligible).
		writeJson(CUSTOM_KEY, this.custom);
		writeJson(ACTIVE_KEY, this.activeId);
		// Another tab's profiles, pins and hidden list are taken, not written
		// back over (#333). Not the active id: it's what this tab's machine
		// runs. Its content is, and goes to the machine as a local save's does.
		followOtherTabs(CUSTOM_KEY, Array.isArray, (v) => {
			const before = this.activeContent();
			const custom = stripLegacyIdPrefix(v as CremaProfile[]);
			this.custom = this.loaded ? custom.map(withDerivedBrewTemp) : custom;
			this.activeChangedElsewhere(before);
		});
		followOtherTabs(OVERRIDES_KEY, isJsonObject, (v) => {
			const before = this.activeContent();
			this.overrides = v as Record<string, BuiltinOverride>;
			this.activeChangedElsewhere(before);
		});
		followOtherTabs(HIDDEN_BUILTINS_KEY, Array.isArray, (v) => {
			const next = new Set(v as string[]);
			for (const id of [...this.hiddenBuiltins]) if (!next.has(id)) this.hiddenBuiltins.delete(id);
			for (const id of next) this.hiddenBuiltins.add(id);
		});
	}

	/**
	 * The active profile as the machine sees it, to tell whether an adopt
	 * changed it. Not its pin or last-used stamp: another tab pinning it, or
	 * activating the same built-in, changes nothing it runs (#380 fix check).
	 * The core keeps this tab's yield dot across a push of the same profile
	 * id (`DESIGN.md` §3.10).
	 */
	private activeContent(): string | undefined {
		const id = this.activeId;
		if (id == null) return undefined;
		const p = this.get(id);
		if (!p) return undefined;
		const { pinned: _pinned, lastUsed: _lastUsed, ...runs } = p;
		return JSON.stringify(runs);
	}

	/** An adopt changed the active profile, and this tab's push waits for its shot. */
	private activePushHeld = false;

	/**
	 * Another tab changed or deleted this tab's active profile (#380 review
	 * M2). Do what a local save or delete does: push it to the core and hand
	 * it to `onActivate`, which makes it the core's desired profile (its stop
	 * targets come from there, `DESIGN.md` §3.10) and uploads it when the core
	 * allows, or fall back to no profile. Never while a shot runs here: once
	 * it ends.
	 */
	private activeChangedElsewhere(before: string | undefined): void {
		if (this.activeId == null || this.activeContent() === before) return;
		if (shotIsOpen()) {
			if (this.activePushHeld) return;
			this.activePushHeld = true;
			const stop = onShotFinished(() => {
				stop();
				this.activePushHeld = false;
				this.pushAdoptedActive();
			});
			return;
		}
		this.pushAdoptedActive();
	}

	private pushAdoptedActive(): void {
		const id = this.activeId;
		if (id == null) return;
		const profile = this.get(id);
		if (!profile) {
			// Deleted in the other tab: as a local delete of the active one.
			if (this.loaded) {
				this.setActive(null);
			} else {
				this.activeId = null;
				writeJson(ACTIVE_KEY, null);
			}
			return;
		}
		void this.pushActiveProfileToCore();
		this.onActivate?.(profile);
	}

	/**
	 * Look up one profile by id, or `undefined` if it is not in the library.
	 * Hidden built-ins resolve too: hiding only takes a built-in out of the
	 * library list (like Android's `hiddenProfileIds` filter), so a bean's
	 * linked profile or the active id still finds it.
	 */
	get(id: string): CremaProfile | undefined {
		const builtin = this.builtins.find((b) => b.id === id);
		return builtin ? this.applyOverrides(builtin) : this.custom.find((p) => p.id === id);
	}

	/**
	 * Kick off the one-time built-in load. Safe to call repeatedly — only the
	 * first call does work; every call returns the same promise. Resolves once
	 * the built-ins are in `all`.
	 */
	ensureLoaded(): Promise<void> {
		if (!this.loadPromise) this.loadPromise = this._load();
		return this.loadPromise;
	}

	/** The actual one-time built-in load, memoized by {@link ensureLoaded}. */
	private async _load(): Promise<void> {
		try {
			// Ensure the wasm core is initialised, then adapt the whole built-in
			// corpus in ONE core call — a single JSON boundary crossing for all of
			// them, not one per profile. The segment↔step adapter lives in the
			// core (`de1_domain::crema_profile`).
			await loadCore();
			this.builtins = builtinCremaProfiles();
			// The top-level brew temp follows the first step (the dial's
			// anchor): re-derive it for customs saved before that rule.
			this.custom = this.custom.map(withDerivedBrewTemp);
		} catch {
			// If the wasm core fails to load the grid still works — it just
			// shows the custom profiles. A failure here is non-fatal.
			this.builtins = [];
		} finally {
			this.loaded = true;
			// Now that the library is hydrated, push the persisted active
			// profile into the core. The boot sequence in `createCremaApp`
			// pushes app-level settings, but the active profile can only
			// resolve once `builtins` and `custom` are both loaded.
			void this.pushActiveProfileToCore();
		}
	}

	/**
	 * Push the currently active profile into the core as its active profile
	 * (beverage type, step weights). Its stop targets come from the core's
	 * desired profile, which the app sets on activation (`DESIGN.md` §3.10).
	 * Fire-and-forget.
	 */
	private async pushActiveProfileToCore(): Promise<void> {
		const core = await loadCore();
		const id = this.activeId;
		if (id == null) {
			// No active profile. The stop targets come from the core's desired
			// profile, which the app sets on activation (`DESIGN.md` §3.10).
			await core.setActiveProfile(undefined);
			await refreshStopTargetsProjection(core);
			return;
		}
		const p = this.get(id);
		if (!p) return;
		// The core latches the beverage type (a cleaning run must never be
		// recorded as a shot) and the per-step weight exits (issue 11) from
		// the active profile. Pushed on every activation — not only on
		// upload — because activation can skip the upload entirely: after a
		// page reload the DE1 still holds the profile and `syncActiveProfile`
		// / `ensureLoadedMatches` skip it on the fingerprint match.
		// A profile the core can't convert falls back to "no active profile"
		// (espresso, no exits).
		try {
			await core.setActiveProfile(JSON.stringify(toCoreProfile(p)));
		} catch {
			await core.setActiveProfile(undefined);
		}
		// Mirror the new picture into the snapshot: this path bypasses
		// `CremaApp`'s setters, so without it the stop-condition UI has no
		// projection to render at startup.
		await refreshStopTargetsProjection(core);
	}

	/** Persist the custom-profile list to localStorage. */
	private persistCustom(): void {
		writeJson(CUSTOM_KEY, this.custom);
	}

	/** Wipe all custom profiles (built-ins untouched) — for a "replace from
	 *  backup" restore, which writes the bundle's customs fresh after. */
	clearAllCustom(): void {
		this.custom = [];
		this.persistCustom();
	}

	/**
	 * The profile-organisation metadata for a whole-app backup:
	 *  - `pinned` / `hiddenBuiltins` — built-in profile ids (the user's pin +
	 *    archive choices). These are cross-shell: built-in ids match on Android,
	 *    so a backup carries them between devices/shells.
	 *  - `builtinOverrides` — the full per-built-in override map (pin + lastUsed),
	 *    a web-native superset Android ignores; web prefers it on restore so the
	 *    `lastUsed` timestamps survive a round-trip.
	 *
	 * Custom-profile pins are NOT here — they ride inside each custom profile's
	 * JSON (the `profiles` bundle lines), same as Android.
	 */
	backupMeta(): {
		pinned: string[];
		hiddenBuiltins: string[];
		builtinOverrides: Record<string, BuiltinOverride>;
	} {
		const pinned = Object.entries(this.overrides)
			.filter(([, ov]) => ov.pinned)
			.map(([id]) => id);
		return {
			pinned,
			hiddenBuiltins: Array.from(this.hiddenBuiltins),
			builtinOverrides: this.overrides
		};
	}

	/**
	 * Apply restored profile-organisation metadata. `replace` (a wipe restore)
	 * overwrites the pin / hidden sets wholesale; otherwise they union with the
	 * existing state (a lossless re-restore). Prefers the web-native
	 * `builtinOverrides` map when the bundle carries one (full fidelity); else
	 * reconstructs pins from the cross-shell `pinned` id list (an Android bundle).
	 * Existing `lastUsed` timestamps are preserved on merge.
	 */
	/** The custom profiles a restore leaves, in one write. Whether it was stored. */
	restoreCustom(next: CremaProfile[]): boolean {
		this.custom = next;
		return writeJsonChecked(CUSTOM_KEY, next);
	}

	/**
	 * A restore's pins and hidden built-ins, as the plan resolved them. A pin's
	 * `lastUsed` stays this device's. Whether both were stored.
	 */
	restoreMeta(pinned: readonly string[], hidden: readonly string[]): boolean {
		const pins = new Set(pinned);
		const next: Record<string, BuiltinOverride> = {};
		for (const [id, ov] of Object.entries(this.overrides)) next[id] = { ...ov, pinned: pins.has(id) };
		for (const id of pins) next[id] ??= { pinned: true, lastUsed: null };
		this.overrides = next;
		this.hiddenBuiltins.clear();
		for (const id of hidden) this.hiddenBuiltins.add(id);
		const a = writeJsonChecked(OVERRIDES_KEY, this.overrides);
		const b = writeJsonChecked(HIDDEN_BUILTINS_KEY, Array.from(this.hiddenBuiltins));
		return a && b;
	}

	/** The custom profiles, as stored: a restore plans against these. */
	get customProfiles(): readonly CremaProfile[] {
		return this.custom;
	}

	applyBackupMeta(
		meta: {
			pinned?: string[];
			hiddenBuiltins?: string[];
			builtinOverrides?: Record<string, BuiltinOverride>;
		},
		replace: boolean
	): void {
		const base: Record<string, BuiltinOverride> = replace ? {} : { ...this.overrides };
		if (meta.builtinOverrides && typeof meta.builtinOverrides === 'object') {
			for (const [id, ov] of Object.entries(meta.builtinOverrides)) {
				base[id] = { pinned: !!ov?.pinned, lastUsed: ov?.lastUsed ?? base[id]?.lastUsed ?? null };
			}
		} else if (Array.isArray(meta.pinned)) {
			for (const id of meta.pinned) {
				base[id] = { pinned: true, lastUsed: base[id]?.lastUsed ?? null };
			}
		}
		this.overrides = base;
		this.persistOverrides();

		if (replace) this.hiddenBuiltins.clear();
		for (const id of meta.hiddenBuiltins ?? []) this.hiddenBuiltins.add(id);
		this.persistHiddenBuiltins();
	}

	/** Persist the per-built-in overrides to localStorage. */
	private persistOverrides(): void {
		writeJson(OVERRIDES_KEY, this.overrides);
	}

	/**
	 * Insert or update a custom profile and persist. A built-in id never
	 * reaches here — the editor duplicates a built-in to a custom profile
	 * before saving, so every saved profile is `source: 'custom'`.
	 */
	save(saved: CremaProfile): void {
		// The top-level brew temp always shows the first step's temperature,
		// and a ratio profile's grams follow its dose (#662).
		const profile = withRatioYield(withDerivedBrewTemp(saved));
		const idx = this.custom.findIndex((p) => p.id === profile.id);
		if (idx >= 0) {
			this.custom = [
				...this.custom.slice(0, idx),
				profile,
				...this.custom.slice(idx + 1)
			];
		} else {
			this.custom = [...this.custom, profile];
		}
		this.persistCustom();
		// If this save edited the active profile, propagate any changes to
		// its recipe targets (yield / max volume) into the core right
		// away — the next shot picks them up without needing a re-activate.
		if (this.activeId === profile.id) void this.pushActiveProfileToCore();
	}

	/**
	 * Delete a profile by id and persist.
	 *
	 * - Custom profiles are removed from the custom list and gone for
	 *   good (re-import the file to bring them back).
	 * - Built-ins are added to the hidden-builtins set (they stay
	 *   compiled into the wasm binary; this just hides them from
	 *   `all`). Restore via {@link unhideAllBuiltins}.
	 *
	 * Either way, the active-id is cleared if it pointed at the
	 * removed profile.
	 */
	delete(id: string): void {
		const profile = this.get(id);
		if (profile?.source === 'builtin') {
			this.hiddenBuiltins.add(id);
			this.persistHiddenBuiltins();
		} else {
			this.custom = this.custom.filter((p) => p.id !== id);
			this.persistCustom();
			// Custom profiles are gone for good — clear bean links so the
			// auto-load never chases a tombstone. (Hidden BUILT-INS keep
			// their links: the profile still exists and loads fine.)
			this.onDeleted?.(id);
		}
		if (this.activeId === id) {
			// GEN10: defer the full re-point (core push + onActivate upload) until
			// the wasm-backed library has loaded — calling `setActive(null)` mid-load
			// can race the boot that seeds `activeId`. Before then just clear the
			// pointer so a deleted profile can't linger as active.
			if (this.loaded) {
				this.setActive(null);
			} else {
				this.activeId = null;
				writeJson(ACTIVE_KEY, null);
			}
		}
	}

	/** Persist the hidden-builtins set to localStorage. */
	private persistHiddenBuiltins(): void {
		writeJson(HIDDEN_BUILTINS_KEY, Array.from(this.hiddenBuiltins));
	}

	/**
	 * Restore a single hidden built-in to the library — drops it from
	 * the hide-set. The user-facing action behind the eye-icon button
	 * the card shows while in the "Hidden" filter view.
	 */
	unhideBuiltin(id: string): void {
		if (!this.hiddenBuiltins.delete(id)) return;
		this.persistHiddenBuiltins();
	}

	/**
	 * Toggle a profile's pinned state and persist. A custom profile is updated
	 * in place; a built-in is pinned via the overrides map (built-ins are
	 * read-only, but pinning is the user's own state).
	 */
	togglePin(id: string): void {
		const base = this.builtins.find((b) => b.id === id);
		if (base) {
			const current = this.overrides[id] ?? {
				pinned: base.pinned,
				lastUsed: base.lastUsed
			};
			this.overrides = {
				...this.overrides,
				[id]: { ...current, pinned: !current.pinned }
			};
			this.persistOverrides();
		} else {
			const p = this.custom.find((c) => c.id === id);
			if (p) this.save({ ...p, pinned: !p.pinned });
		}
	}

	/**
	 * Store the active profile's key only: no core push, no `onActivate`, no
	 * last-used stamp. For the core's own `StoreSelection` (recipes-unified
	 * §3.6): the core already holds the prepared profile, so this must never
	 * come back to it as a pick (#1057).
	 */
	storeActiveId(id: string): void {
		if (this.activeId === id) return;
		this.activeId = id;
		writeJson(ACTIVE_KEY, id);
	}

	/**
	 * Mark a profile "active" — the one shown on the Brew dashboard header.
	 * Persists the id and stamps a real last-used timestamp on the profile.
	 *
	 * `lastUsed` holds an ISO-8601 instant; {@link relativeLastUsed} formats it
	 * relatively for display. (Legacy records may hold the old `'just now'`
	 * label — the formatter falls back gracefully.)
	 *
	 * Also fires the optional {@link onActivate} hook (registered by the
	 * orchestrator at boot) so the activated profile is eagerly uploaded
	 * to the DE1 — fire-and-forget, fingerprint-gated against re-upload
	 * of the same bytes.
	 */
	setActive(id: string | null): void {
		this.activeId = id;
		writeJson(ACTIVE_KEY, id);
		// Push the new active profile's recipe targets to the core so SAW
		// + SAV arming consult the right values on the next shot — works
		// for Crema-tap and GHC-tap starts alike (the core latches the
		// values and reads them on `ShotEvent::Started`).
		void this.pushActiveProfileToCore();
		// Eager DE1 upload via the orchestrator's registered hook. The
		// hook is fingerprint-gated, so reactivating the same profile
		// costs one cheap compare; failures surface through the existing
		// upload-progress / log surface.
		this.onActivate?.(id == null ? null : (this.get(id) ?? null));
		if (id == null) return;
		// Stamp the current instant as the last-used timestamp (ISO-8601).
		const stamp = new Date().toISOString();
		const base = this.builtins.find((b) => b.id === id);
		if (base) {
			const current = this.overrides[id] ?? {
				pinned: base.pinned,
				lastUsed: base.lastUsed
			};
			this.overrides = {
				...this.overrides,
				[id]: { ...current, lastUsed: stamp }
			};
			this.persistOverrides();
		} else {
			const p = this.custom.find((c) => c.id === id);
			if (p) this.save({ ...p, lastUsed: stamp });
		}
	}
}

/** The process-wide singleton — one library shared by every route. */
let store: ProfileStore | undefined;

/** Get the shared {@link ProfileStore}, creating it on first call. */
export function getProfileStore(): ProfileStore {
	if (!store) store = new ProfileStore();
	return store;
}
