<script lang="ts">
	/**
	 * The Crema app shell.
	 *
	 * Owns the three things every route depends on:
	 *
	 *  1. The shared `CremaApp` — the orchestrator wrapping one wasm core and
	 *     one BLE connection. Created **once here**, in `onMount`, and published
	 *     via Svelte context (`setCremaAppContext`) so every route shares the
	 *     same core + connection across navigation.
	 *  2. The Web-Bluetooth notice — Crema talks to the DE1 and scale over Web
	 *     Bluetooth, which is Chromium-only. An unsupported browser (Firefox /
	 *     Safari / iOS) still loads the whole app — everything that doesn't need a
	 *     machine works — and just gets a toast that connecting won't work here.
	 *  3. The chrome — the fixed `CremaSidebar` rail plus the page content area,
	 *     which is inset by the rail's 72px width.
	 */
	import { onMount, onDestroy, untrack } from 'svelte';
	import '../app.css';
	import { type CremaApp } from '#lib/state/index.js';
	import { bootedRecipeView, createBootedApp } from '#lib/state/app-boot.svelte.js';
	import { CremaSidebar } from '#lib/components/index.js';
	import DebugPanel from '#lib/shell/DebugPanel.svelte';
	import ReconnectStrip from '#lib/shell/ReconnectStrip.svelte';
	import RefusedStoresStrip from '#lib/shell/RefusedStoresStrip.svelte';
	import HistoryStorageStrip from '#lib/shell/HistoryStorageStrip.svelte';
	import RestoreFreezeOverlay from '#lib/shell/RestoreFreezeOverlay.svelte';
	import { freezeOverlay } from '#lib/restore/freeze-overlay.svelte.js';
	import {
		getMachineBusy,
		installRestoreListener,
		onShotFinished,
		reloadBlocked,
		restoreFrozen,
		shotIsOpen,
		type RestoreListener
	} from '#lib/restore/tab-safety.js';
	import { FLASH_HANDOVER, FLASH_RUNNING } from '#lib/firmware/firmware-update.svelte.js';
	import { commitFrozenShots } from '#lib/history/shot-persistence.js';
	import { checkRestoreMarker } from '#lib/restore/boot.js';
	import { sweepBackupTemp } from '#lib/backup/stream.js';
	import PhoneTopBar from '#lib/shell/PhoneTopBar.svelte';
	import PhoneTabBar from '#lib/shell/PhoneTabBar.svelte';
	import { showsPhoneTabs } from '#lib/shell/nav-items.js';
	import { page } from '$app/state';
	import ToastHost from '#lib/components/shared/ToastHost.svelte';
	import FlowCalSheet from '#lib/components/flow-cal/FlowCalSheet.svelte';
	import CalibrateSteamSheet from '#lib/components/steam/CalibrateSteamSheet.svelte';
	import ProbeFirstSheet from '#lib/components/steam/ProbeFirstSheet.svelte';
	import ScaleButtonPill from '#lib/components/scale/ScaleButtonPill.svelte';
	import { dismissToast, toast } from '#lib/components/shared/toast.svelte.js';
	import ConfirmDialog from '#lib/components/shared/ConfirmDialog.svelte';
	import { describeError } from '#lib/utils/error.js';
	import { installStorageNotices } from '#lib/shell/storage-notices.js';
	import { installVisualizerNotices } from '#lib/shell/visualizer-notices.js';
	import { startHistoryDb, stopHistoryDb } from '#lib/history-db/start.js';
	import { recipeChangesHeld, recipeChangesWaiting } from '#lib/history-db/recipe-capture.js';
	import { useStage2Seam } from '#lib/history-source/stage2.js';
	import {
		freezeCremaWrites,
		installResetListener,
		resetReportMessage,
		takeResetReport
	} from '#lib/security/reset-coordinator.js';
	import { setCremaAppContext, type CoreLoadState } from '#lib/shell/app-context.js';
	import { createAppRuntime, type AppRuntime } from '#lib/effect/runtime.js';
	import { createCremaServices, type CremaServices } from '#lib/effect/crema-services.js';
	import { DisplayIdleClock } from '#lib/shell/display-idle.js';
	import Screensaver from '#lib/shell/Screensaver.svelte';
	import { getScreensaver, saverBusyInput, tapSaver } from '#lib/saver/saver.svelte.js';
	import { getSaverPrefs } from '#lib/saver/prefs.svelte.js';
	import { getSaverPhotoLibrary, screenLongEdge } from '#lib/saver/photo-library.svelte.js';
	import { saverBeanLine, saverBusy, saverStatusLines } from '#lib/saver/rules.js';
	import { lastShotText, saverSnapshotOf, type SaverOverlayData } from '#lib/saver/overlay.js';
	import { getMaintenanceStore } from '#lib/maintenance/store.svelte.js';
	import { getBeanStore } from '#lib/bean/store.svelte.js';
	import { getBrewContext } from '#lib/state/brew-context.svelte.js';
	import { getScaleButtonFeedback } from '#lib/scale/button-feedback.svelte.js';
	import { MachineState } from '#lib/core/crema-core.js';
	import { afterNavigate } from '$app/navigation';
	import { setBagPromptMachine } from '#lib/bean/bag-empty-prompt.js';
	import FirmwareUpdateHost from '#lib/components/settings/FirmwareUpdateHost.svelte';
	import { retryPendingDecentUploads } from '#lib/decent/upload.js';
	import { getGuidedBrewStore } from '#lib/brew/session.svelte.js';
	import { getSettingsStore } from '#lib/settings/index.js';
	import { getMqttRuntime } from '#lib/mqtt/runtime.svelte.js';
	import { installServiceWorker, type Handle as ServiceWorkerHandle } from '#lib/pwa/register.js';
	import { canReloadNow, reloadInputsOf, type ReloadInputs } from '#lib/pwa/update-gate.js';
	import CoreLoadFailed from '#lib/shell/CoreLoadFailed.svelte';
	import OpenElsewhere from '#lib/shell/OpenElsewhere.svelte';
	import { OpenElsewhereError } from '#lib/state/boot-admission.js';
	import type { LayoutProps } from './$types';

	let { children, data }: LayoutProps = $props();
	/** Another tab has the app (#1334): this one shows so and builds nothing. */
	let elsewhere = $state(false);
	/** Settings opens these in a tab of their own, and they use nothing of the app. */
	const legalPage = $derived(page.route.id === '/privacy' || page.route.id === '/terms');

	/** The phone tab bar, hidden on the pushed editors (Android parity). */
	const tabBar = $derived(showsPhoneTabs(page.route.id));

	/** Web Bluetooth is Chromium-only — Firefox / Safari / iOS lack it. */
	const bluetoothSupported =
		typeof navigator !== 'undefined' && 'bluetooth' in navigator;

	const displayClock = new DisplayIdleClock();
	let displayVisible = $state(false);
	/** The web screensaver (SS3, #841). */
	const saver = getScreensaver();
	const saverPrefs = getSaverPrefs();
	afterNavigate(() => displayClock.activity());

	let app = $state<CremaApp | null>(null);
	let stopMqtt: (() => void) | null = null;
	let runtime = $state<AppRuntime | null>(null);
	let services = $state<CremaServices | null>(null);
	let loadState = $state<CoreLoadState>('loading');
	let loadError = $state('');

	// Publish the shared-app context — a getter so routes read live values as
	// the core loads and the BLE state changes.
	setCremaAppContext(() => ({ app, runtime, services, loadState, loadError }));

	// Upload-queue drain triggers, wired to network / visibility regains
	// (Option 3, T-16). `UploadQueue.armLifecycle` (fired in CremaApp) owns the
	// on-launch drain + 5-min foreground tick; these DOM listeners live at the
	// shell because they need the runtime handle and a destroy seam. Kept in
	// scope so `onDestroy` can detach them.
	let onOnline: (() => void) | null = null;
	let onVisibility: (() => void) | null = null;
	let onPageShow: ((e: PageTransitionEvent) => void) | null = null;
	// Unreadable stores kept aside / failed saves -> toasts (see storage-notices).
	let stopStorageNotices: (() => void) | null = null;
	let stopVisualizerNotices: (() => void) | null = null;
	// A factory reset in another tab freezes this one and reloads it.
	let stopResetListener: (() => void) | null = null;
	// The service worker (offline app shell + wasm precache) and its update
	// offer. Production only: the PWA plugin is build-only, so `vite dev` has
	// no sw.js to register.
	let serviceWorker: ServiceWorkerHandle | null = null;

	/**
	 * What a reload would interrupt right now — a pulling shot, a guided brew
	 * mid-session, a firmware transfer, or a DE1 that is doing anything but
	 * sitting idle. Read inside an `$effect` so every change re-evaluates a
	 * parked update offer.
	 */
	function reloadInputs(): ReloadInputs {
		// A recipe run on the core holds a reload as a live guided brew does.
		const recipeHolds = bootedRecipeView()?.holds;
		return reloadInputsOf(
			app?.state.current ?? null,
			recipeHolds?.reloadWaits ? 'running' : getGuidedBrewStore().phase,
			app?.firmware.running ?? false,
			recipeChangesWaiting()
		);
	}

	/** A flash runs, or holds the link for its power cycle. */
	function flashRunning(): boolean {
		return (app?.firmware.running ?? false) || (app?.firmware.holdsLink ?? false);
	}

	/** Whether a frozen tab's reload would interrupt the machine or lose a shot. */
	function machineRunning(): boolean {
		// What the inbox holds is written after the reload; only what this page
		// alone has would be lost, and a restore elsewhere mustn't wait on history.
		return reloadBlocked({ inputs: { ...reloadInputs(), recipeUnsaved: recipeChangesHeld() }, flash: flashRunning(), shotOpen: shotIsOpen() });
	}
	let stopShotFinished: (() => void) | null = null;

	// A restore in another tab freezes this one (see `#lib/restore/tab-safety`).
	let restoreListener: RestoreListener | null = null;

	onMount(async () => {
		if (data.coreError !== null) {
			// The writer admission or core load failed (see +layout.ts). Do
			// not start restore/reset listeners or construct local writers.
			loadState = 'failed';
			loadError = data.coreError;
			return;
		}
		if (data.elsewhere) {
			elsewhere = true;
			return;
		}
		// Another tab's reset: freeze, and the history store lets its pools go
		// before that tab removes them (S10).
		stopResetListener = installResetListener({
			freeze: () => {
				freezeCremaWrites();
				void stopHistoryDb();
			}
		});
		restoreListener = installRestoreListener({
			busy: machineRunning,
			onFrozen: () => freezeOverlay.show(),
			holdReload: () => freezeOverlay.unsaved !== null,
			onStuck: () => freezeOverlay.stuck()
		});
		stopShotFinished = onShotFinished(() => restoreListener?.idle());
		// Whether a restore runs elsewhere, before the shots a frozen tab kept
		// are recorded: a frozen boot would drop them.
		const bootChecked = restoreListener.checkAtBoot();
		// What a factory reset in this tab could not finish, told after its reload.
		const resetReport = takeResetReport();
		const resetNotice = resetReport && resetReportMessage(resetReport);
		if (resetNotice) toast.error(resetNotice, 0);

		stopStorageNotices = installStorageNotices();
		stopVisualizerNotices = installVisualizerNotices();
		if (import.meta.env.PROD) {
			serviceWorker = installServiceWorker({
				canReload: () => canReloadNow(reloadInputs()),
				// Pinned until acted on: a new build is never applied behind the
				// user's back, and the next launch picks it up regardless. A newer
				// build withdraws this toast and offers itself.
				offer: (apply) => {
					const id = toast.action(
						'Crema has been updated. Reload when you are ready.',
						'Reload',
						apply,
						0
					);
					return () => dismissToast(id);
				},
				// Tapped mid-shot (or mid-steam): not now; offered again once idle.
				onDeferred: () =>
					toast.info('The machine is busy — the update will be offered again once it is idle.', 6000)
			});
		}
		// Web Bluetooth is Chromium-only. The app still loads on Firefox / Safari /
		// iOS — history, beans, profiles and Visualizer sync all work without a
		// machine — but connecting to a DE1 or scale won't, so warn once on launch.
		if (!bluetoothSupported) {
			toast.error(
				"This browser doesn't support Web Bluetooth, so Crema can't connect to a " +
					'machine or scale. Use Chrome, Edge or Opera on desktop or Android.',
				12000
			);
		}
		// Mount the Effect runtime here, in onMount — never module scope — so
		// adapter-static's build-time evaluation never touches localStorage /
		// navigator / wasm (docs/53 D-03).
		runtime = createAppRuntime();
		// Bind the Promise-shaped service facade to the runtime here at the shell
		// and publish it via context (D-04): components call `services.*` instead
		// of crossing the Effect boundary by hand.
		services = createCremaServices(runtime);
		// Shots a frozen tab finished before it reloaded: recorded once this
		// boot knows it isn't frozen too.
		const bootRuntime = runtime;
		// On the recipe boot the library is admitted only once the app is up
		// (#1063 review 3): the frozen shots wait for it, or for the next boot.
		let appBooted: () => void = () => {};
		const booted = data.admission === 'recipes' ? new Promise<void>((resolve) => { appBooted = resolve; }) : null;
		void bootChecked.then(() => {
			if (restoreFrozen()) return;
			if (booted) void booted.then(() => commitFrozenShots(bootRuntime));
			else void commitFrozenShots(bootRuntime);
			// A restore this browser didn't finish, or deletes one still owes.
			void checkRestoreMarker();
			// Temporary backup files a closed tab left (#310 P2w).
			void sweepBackupTemp();
			// The SQLite history's owner and client (#310 W1): its stage, the
			// flip when it may run (W5), and on stage 2 the backup seam on it.
			startHistoryDb({ canReload: () => canReloadNow(reloadInputs()) });
			void useStage2Seam().catch(() => {});
		});
		// Keep the cached Visualizer Premium flag (it gates the edit sync's
		// Premium-only PATCH fields) fresh: re-probe at most once per 24 h.
		// Fire-and-forget; a no-op when signed out, and it never rejects.
		void services.beans.refreshPremiumIfStale();
		// Best-effort drain on reconnect / tab-refocus. Fire-and-forget (not
		// awaited); `drain` is offline-guarded + single-flight, so a spurious
		// trigger is cheap.
		const drainNow = (): void => {
			void services?.queue.drain();
		};
		// Decent auto-uploads that failed on the network (`retryShotIds`) are
		// retried on reconnect and once at launch — only once the core (wasm)
		// is up, since the upload builds its payload there. The catch keeps a
		// surprise from becoming an unhandled rejection.
		const retryDecent = (): void => {
			if (loadState !== 'ready') return;
			retryPendingDecentUploads().catch((e: unknown) =>
				console.warn('[Crema] Decent retry failed:', e)
			);
		};
		onOnline = () => {
			drainNow();
			retryDecent();
		};
		displayVisible = document.visibilityState === 'visible';
		onVisibility = () => {
			displayVisible = document.visibilityState === 'visible';
			if (!displayVisible) return;
			drainNow();
			// Back in view: a DE1 / scale whose auto-reconnect is sitting out a
			// backoff or the 60 s lurk (timers Chrome throttles in a hidden tab)
			// tries again now. Debounced per device; a no-op when connected.
			app?.kickReconnect('foreground');
		};
		// Restored from the back/forward cache: no visibilitychange fires.
		onPageShow = (e) => {
			if (e.persisted) {
				displayClock.activity();
				app?.kickReconnect('foreground');
			}
		};
		window.addEventListener('online', onOnline);
		document.addEventListener('visibilitychange', onVisibility);
		window.addEventListener('pageshow', onPageShow);
		try {
			// Thread the runtime into the orchestrator so its Visualizer side
			// effects (queue lifecycle, shot-completion upload) run on it.
			// The boot selector: the recipe app on the stage-2 history, else the old facade.
			app = await createBootedApp(runtime);
			loadState = 'ready';
			retryDecent();
			// Home automation (#828): publishes to the user's broker while this
			// tab is open, when it's set up.
			stopMqtt = getMqttRuntime().attach(app);
		} catch (err) {
			if (err instanceof OpenElsewhereError) elsewhere = true;
			loadState = 'failed';
			loadError = describeError(err);
		} finally { appBooted(); }
	});

	// Shared display policy: visible-only idle deadline plus the existing
	// brew, recipe and firmware holds. The clock owns the deadline timer.
	$effect(() => {
		const a = app;
		if (!a) {
			displayClock.configure(null, null, false);
			return;
		}
		// The old facade's guided brew, or the core's recipe run (`RunHolds.screen`).
		const runHoldsScreen = getGuidedBrewStore().wantsWakeLock || (bootedRecipeView()?.holds.screen ?? false);
		const prefs = getSettingsStore().current;
		const snap = a.state.current;
		displayClock.configure({
			settingOn: prefs.keepScreenOnBrew,
			shotRunning: snap.shotInProgress,
			machineState: snap.machineStateName ?? undefined,
			runHoldsScreen,
			firmwareFlashing: a.firmware.running,
			idleHoldsScreen: false
		}, prefs.keepScreenAwake, displayVisible, {
			afterMin: prefs.screensaverAfterMin,
			showing: saver.visible,
			// Read at the deadline, not tracked: the busy guard is retried.
			due: () => untrack(() => {
				if (saverIsBusy(a)) return false;
				saver.show();
				return true;
			})
		});
	});

	/** What keeps the idle saver away: the core's `saver_busy`, with a recipe
	 *  run's `RunHolds.saver` (hand-only runs included) or a live guided brew. */
	function saverIsBusy(a: CremaApp): boolean {
		return saverBusy(saverBusyInput(
			a.state.current,
			bootedRecipeView()?.holds.saver ?? false,
			getGuidedBrewStore().phase,
			flashRunning()
		));
	}

	// A recipe run, a shot or a flash that starts while the saver shows
	// takes it down, as Android's saver yields to them.
	$effect(() => {
		const a = app;
		if (!a || !saver.visible) return;
		if (saverIsBusy(a)) untrack(() => saver.hide());
	});

	// The saver gone, whatever took it down, restarts the display idle clock
	// (Android's `noteDisplayActivity`); the scale's button pill stays hidden
	// while it shows.
	let saverWasVisible = false;
	$effect(() => {
		const visible = saver.visible;
		untrack(() => {
			getScaleButtonFeedback().screensaverActive = visible;
			if (saverWasVisible && !visible) displayClock.activity();
			saverWasVisible = visible;
		});
	});

	/** The card's lines at a wall-clock time. */
	function saverOverlay(wallMs: number): SaverOverlayData {
		const a = app;
		if (!a) return { machine: [], bean: null, lastShot: null };
		const prefs = getSettingsStore().current;
		const snap = a.state.current;
		let maintenance = null;
		try {
			maintenance = getMaintenanceStore().readout;
		} catch {
			maintenance = null;
		}
		return {
			machine: saverStatusLines(saverSnapshotOf(snap, prefs.wakeMachineWithSaver, maintenance, wallMs), snap.timeToReady),
			bean: saverBeanLine(getBeanStore().activeBean, getBrewContext().dose, wallMs),
			lastShot: lastShotText(snap.completedShot, prefs.weightUnit, Date.now(), performance.now())
		};
	}

	/**
	 * A tap on the saver: it goes, and the DE1 wakes only when the core says
	 * so (the idle timer's own sleep, "Wake machine with screensaver" on, the
	 * link up; #1077). This is the saver's only machine command.
	 */
	function onSaverTap(): void {
		const a = app;
		tapSaver(saver, getSettingsStore().current.wakeMachineWithSaver, a?.state.current ?? null, () => {
			void a?.wakeMachine().catch(() => undefined);
		});
		displayClock.activity();
	}

	// The empty-bag prompt (#620) waits while the machine runs a shot, steam,
	// hot water or a flush, and shows again once it's free: the core's
	// `bag_prompt_shows`, fed from the snapshot.
	const bagPromptShotRunning = $derived(app?.state.current.shotInProgress ?? false);
	const bagPromptMachineState = $derived(app?.state.current.machineStateName ?? null);
	$effect(() => {
		const shotRunning = bagPromptShotRunning;
		const machineState = bagPromptMachineState;
		// Untracked: showing or hiding the dialog reads the dialog state.
		untrack(() => setBagPromptMachine(shotRunning, machineState));
	});

	// A parked update offer (the machine was busy when the build arrived) and
	// a parked engine-reset reload are retried whenever the inputs change —
	// reading them here is what subscribes.
	$effect(() => {
		if (data.coreError !== null) return;
		reloadInputs();
		serviceWorker?.onStateChange();
		app?.coreResetNotice.onStateChange();
	});

	// This tab's shared hold on the machine, for a shot or a flash: a restore
	// in any tab refuses while it's held. And a frozen tab's reload, once
	// neither runs.
	$effect(() => {
		if (data.coreError !== null) return;
		const busy = getMachineBusy();
		const flash = flashRunning();
		busy.set(FLASH_RUNNING, flash);
		// The flash shows as running: the controller's hand-over hold can go.
		if (flash) busy.release(FLASH_HANDOVER);
		if (!machineRunning()) restoreListener?.idle();
	});

	// Tear the runtime's fibers + finalizers down when the shell unmounts
	// (also fires on HMR), so a dev reload doesn't leak runtimes or listeners.
	onDestroy(() => {
		displayClock.dispose();
		stopStorageNotices?.();
		stopVisualizerNotices?.();
		stopResetListener?.();
		restoreListener?.stop();
		stopShotFinished?.();
		serviceWorker?.dispose();
		if (onOnline) window.removeEventListener('online', onOnline);
		if (onVisibility) document.removeEventListener('visibilitychange', onVisibility);
		if (onPageShow) window.removeEventListener('pageshow', onPageShow);
		// The app's own teardown: on the recipe boot its owner goes once its
		// queued input has finished (#1063 review 2.4).
		stopMqtt?.();
		app?.dispose();
		void runtime?.dispose();
	});
</script>

<svelte:window
	onpointerdown={() => displayClock.activity()}
	onpointerup={() => displayClock.activity()}
	onpointermove={(e) => { if (e.buttons !== 0) displayClock.activity(); }}
	ontouchmove={() => displayClock.activity()}
	onkeydown={() => displayClock.activity()}
	onwheel={() => displayClock.activity()}
/>

<svelte:head>
	<title>Crema</title>
</svelte:head>

<!-- The app loads on every browser; the Web-Bluetooth notice is a toast (see
     onMount), and the connect actions guard themselves on unsupported browsers. -->
{#if data.coreError !== null}
	<!-- No core, no app: the routes and chrome all depend on it. -->
	<CoreLoadFailed message={data.coreError} />
{:else if elsewhere || data.elsewhere}
	{#if legalPage}{@render children()}{:else}<OpenElsewhere />{/if}
{:else if data.admission === 'recipes' && loadState === 'failed'}
	<!-- The recipe boot failed: no writer is admitted, so nothing that reads
	     or writes the stores renders. A lost or unopenable history still
	     shows its recovery choices (the daily copy, Start empty), or a
	     reload would only fail again (#1063 review 2.1). -->
	<HistoryStorageStrip />
	<CoreLoadFailed message={loadError} />
{:else if data.admission === 'recipes' && loadState !== 'ready'}
	<!-- The recipe boot recovers and is admitted before any screen reads the
	     stores (#1063 review 1): Brew's bean library migrates on first use. -->
	<p class="t-body-sm boot-wait" role="status">Opening Crema…</p>
{:else}
	<CremaSidebar {app} />
	<!-- Phone width (≤ 600 px) swaps the rail for a top bar + bottom tabs; both
	     are display: none above 600 px, the rail below it. -->
	<PhoneTopBar {app} />
	<DebugPanel {app} />
	<!-- The one <main> landmark for every screen (cohort review 07 #13): pages
	     render their own content inside it, never a nested <main>. -->
	<main class={['shell-content', { 'has-tabs': tabBar }]}>
		<ReconnectStrip {app} />
		<RefusedStoresStrip canReload={() => canReloadNow(reloadInputs())} />
		<HistoryStorageStrip />
		{@render children?.()}
	</main>
	{#if tabBar}
		<PhoneTabBar />
	{/if}
	<!-- App-wide in-app dialog + toast hosts (FD4) — replace native
	     confirm/alert/prompt. Single instances, driven by the shared stores. -->
	<ConfirmDialog />
	<ToastHost overTabBar={tabBar} />
	<!-- The profile flow sheet (#674): opened from Settings, the Brew chip
	     and shot detail. -->
	<FlowCalSheet />
	<!-- Calibrate steam (#848): opened from Brew's note, Quick Controls and
	     Settings. -->
	<CalibrateSteamSheet {app} />
	<!-- May a milk probe stop steam? Asked once (#857). -->
	<ProbeFirstSheet {app} />
	<!-- What a press of the scale's own button did (scale-buttons.md). -->
	<ScaleButtonPill />
	<!-- The firmware-update flow (alpha) — app-wide so a running flash or its
	     power-cycle step stays visible on every page. -->
	<FirmwareUpdateHost {app} />
	<RestoreFreezeOverlay onSaved={() => restoreListener?.idle()} />
	{#if saver.visible && saver.shownAt !== null}
		<Screensaver
			prefs={saverPrefs.current}
			shownAt={saver.shownAt}
			idleMs={() => displayClock.idleMs()}
			overlay={saverOverlay}
			photos={saverPrefs.current.background === 'photos' ? getSaverPhotoLibrary() : null}
			edge={screenLongEdge()}
			onTap={onSaverTap}
		/>
	{/if}
{/if}

<style>
	.boot-wait {
		padding: 2rem;
		color: var(--fg-3);
	}
	/* The content area clears the fixed side rail (--sidebar-w wide). */
	.shell-content {
		padding-left: var(--sidebar-w);
		/* A landscape phone's notch can sit on either side. 0 elsewhere. */
		padding-right: env(safe-area-inset-right, 0px);
		min-height: 100vh;
	}
	/* Phone width: no rail; the content clears the fixed top bar and tab bar
	   instead. Full-height screens (`.qcontain`: Brew, History, Settings,
	   Scale) fill what the bars leave and scroll inside it; the others scroll
	   the window. The `.qcontain` height lives in Brew's route CSS, so these
	   rules also make it the same whether or not Brew was visited first. */
	@media (max-width: 600px) {
		.shell-content {
			padding-top: var(--ptop-clear);
			padding-bottom: env(safe-area-inset-bottom, 0px);
			min-height: 100dvh;
		}
		.shell-content.has-tabs {
			padding-bottom: var(--ptab-clear);
		}
		.shell-content:has(:global(.qcontain)) {
			display: flex;
			flex-direction: column;
			height: 100dvh;
		}
		.shell-content :global(.qcontain) {
			flex: 1 1 auto;
			height: auto;
			min-height: 0;
		}
	}
</style>
