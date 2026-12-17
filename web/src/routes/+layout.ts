// The Crema shell is browser-only: it relies on wasm and Web Bluetooth, neither
// of which exists on the server. Disable SSR and prerendering globally so the
// whole app renders as a client-side SPA (adapter-static `fallback`).
export const ssr = false;
export const prerender = false;

// ─── Wasm pre-init ─────────────────────────────────────────────────────────
//
// The wasm core is async-init: `wasm.default()` (`init()`) returns a Promise
// that must resolve before any exported function — `profile_bounds_json`,
// `roast_band`, `bar_to_psi`, … — is callable. Awaiting the memoised
// `loadCore()` here means the core is ready before any route renders, so the
// synchronous wasm helpers a first paint may reach for (`newProfileId()`, the
// UUID-v7 minter, …) work. `loadCore()` is memoised, so the orchestrator's own
// `await createCremaApp()` in the layout component reuses the same Promise — no
// second wasm load.
//
// This await is NOT a module-eval-order guarantee for the rest of the app:
// page nodes evaluate concurrently with this layout, and ES module evaluation
// order is not gated by it (an earlier version of this comment claimed it was —
// it isn't). So any module that reads core-sourced data must resolve it
// *lazily* on first use, never at module scope — `de1-uuids.ts`,
// `profiles/bounds.ts`, `ble/scale.ts`, and `profiles/model.ts` all do. Calling
// a wasm export at module scope races this init and crashes first paint with
// `Cannot read properties of undefined (reading '__wbindgen_malloc'/'_free')`.
//
// Top-level await is an ES2022 feature; Vite + SvelteKit support it natively.
// Because `ssr = false`, this code only ever runs in the browser, which is
// the only environment where the wasm module exists at all.
//
// A failed load (the wasm fetch dropped, a corrupt cached copy, a browser that
// cannot instantiate it) must not reject this module or the `load`: SvelteKit's
// root error page re-runs the root layout, so a rejection here ends on Kit's
// unstyled fallback page. The failure is passed to the layout through `data`,
// which renders the "Failed to load the core" screen instead (review 03 P3-7).
import { loadCore } from '#lib/core/index.js';
import { recoverRecipeCaptureAtBoot } from '#lib/history/recipe-boot.js';
import { requireLocalRecipeWriterAdmission } from '#lib/history-db/recipe-capture.js';
import { decideBootAdmission, recipeBootPossible, releaseAppOwner, releaseOrdinaryAdmission, takeAppOwner, takeOrdinaryAdmission } from '#lib/state/boot-admission.js';
import { describeError } from '#lib/utils/error.js';
import { migrateLegacyBasicAuth } from '#lib/visualizer/migrate-basic-auth.js';
import type { LayoutLoad } from './$types';

// ─── One-shot Visualizer Basic-auth → OAuth migration ──────────────────
//
// Prior versions stored a Visualizer email + cleartext password in
// `crema.beans.sync.v1`. The 2026-05-24 cut moves to OAuth-only, so we
// strip those fields out of `localStorage` on every boot (idempotent
// no-op once clean). The Settings UI then shows the "Sign in with
// Visualizer" button as if it's first-run — the intended re-auth nudge.
// Credential cleanup is independent of the library/history writer admission
// and wasm startup; neither failure may leave the obsolete credentials behind.
migrateLegacyBasicAuth();

let coreError: string | null = null;
// Decided before any admission: the recipe boot must not hold ordinary
// admission, or its exclusive capture lease is never available (1c). From
// the marker, or the done-record when the marker is missing (#1059).
const admission = await decideBootAdmission();
// Until admission is taken, an ordinary library write throws rather than
// writing outside the fence.
if (admission === 'recipes') requireLocalRecipeWriterAdmission();
// One recipe tab per origin (1c): a second one shows that Crema is open in
// another tab, and writes nothing, recovery included.
let elsewhere = false;
try {
	if (admission === 'recipes') elsewhere = !(await takeAppOwner());
	// A capture a killed recipe page left is delivered first, on any page:
	// its backlog fences the admission below (#1040 review 2). A failure
	// leaves it fenced, and admission says so. A predicted ordinary page
	// whose recovery finds stage 2 anyway owns the recipe app before it
	// delivers, or leaves the backlog to the tab that does (#1059).
	if (!elsewhere) {
		const owner = admission === 'ordinary' && recipeBootPossible() ? takeAppOwner : undefined;
		const recovered = await recoverRecipeCaptureAtBoot({ owner }).catch((err: unknown) => {
			console.error('[Crema] Recipe capture recovery at startup failed:', err);
			return null;
		});
		if (recovered === 'elsewhere') elsewhere = true;
	}
	// On an ordinary boot, admission covers all ordinary local inputs and
	// synchronous library writes before any route or the orchestrator is
	// constructed. A predicted recipe boot takes none here; its facade
	// fallback takes it late. A page open elsewhere takes none: held for
	// its life, it would fence the owner's leases.
	if (admission === 'ordinary' && !elsewhere) await takeOrdinaryAdmission();
	await loadCore();
} catch (err) {
	// A page that cannot load keeps no other tab out (#1063 review 2.4).
	releaseOrdinaryAdmission();
	releaseAppOwner();
	coreError = describeError(err);
	console.error('[Crema] The wasm core failed to load:', err);
}

export const load: LayoutLoad = () => ({ coreError, admission, elsewhere });

import.meta.hot?.dispose(() => {
	releaseOrdinaryAdmission();
	releaseAppOwner();
});
