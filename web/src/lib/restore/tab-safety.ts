/**
 * `#lib/restore/tab-safety` — keep a restore, a shot and a firmware flash
 * apart (restore-safety design, section 2).
 *
 * **The machine comes first.** This page holds the `crema-machine-busy` Web
 * Lock in shared mode while a shot or a firmware flash runs
 * ({@link MachineBusy}). Taking it never waits, as a shot needs no permission.
 * A restore takes it exclusive, without waiting, so a shot or flash refuses the
 * restore; and a flash that can't get it doesn't start.
 *
 * **Shots an older build kept** ({@link FROZEN_SHOTS_KEY}): Crema runs in one
 * tab (#1334), so nothing writes them any more, but v0.11.0 to v0.13.0 did,
 * when a restore in another tab had frozen the one with the shot. They are
 * recorded at the next start.
 */
/** Held by a restore from confirm to the end. */
export const RESTORE_LOCK = 'crema-restore';
/** Held shared while a shot or a flash runs; exclusive by a restore. */
export const MACHINE_BUSY_LOCK = 'crema-machine-busy';
/** localStorage key for the shots an older build kept: not a `crema.` key. */
export const FROZEN_SHOTS_KEY = 'crema-frozen-shots';

/** The slice of `LockManager` this module uses, so tests can stand one in. */
export interface LockManagerLike {
	request(
		name: string,
		options: { mode?: 'shared' | 'exclusive'; ifAvailable?: boolean; signal?: AbortSignal },
		callback: (lock: unknown) => unknown
	): Promise<unknown>;
	query?(): Promise<{ held?: { name?: string }[] }>;
}

function navigatorLocks(): LockManagerLike | undefined {
	return typeof navigator === 'undefined'
		? undefined
		: (navigator.locks as unknown as LockManagerLike | undefined);
}

// ── The machine ────────────────────────────────────────────────────────────

/**
 * This tab's shared hold on {@link MACHINE_BUSY_LOCK}, for as long as any
 * reason for it lasts: a shot, a flash, a flash starting. One lock for them
 * all, so handing over from one reason to the next never lets it go.
 */
export class MachineBusy {
	readonly #reasons = new Set<string>();
	#release: (() => void) | null = null;
	#acquiring: Promise<boolean> | null = null;
	/** A queued request after a refusal, so a restore that comes later sees us. */
	#retry: AbortController | null = null;

	constructor(private readonly locks: LockManagerLike | undefined = navigatorLocks()) {}

	/**
	 * Hold the lock for `reason`, without waiting. False when a restore holds it
	 * exclusive. True when there are no Web Locks: there's nothing to ask. With
	 * `retry`, a refused reason stays, and a request queues behind the restore,
	 * so a later restore still sees the shot.
	 */
	hold(reason: string, retry = false): Promise<boolean> {
		this.#reasons.add(reason);
		if (!this.locks || this.#release) return Promise.resolve(true);
		this.#acquiring ??= this.#acquire();
		return this.#acquiring.then((held) => {
			if (!held && !retry) this.#reasons.delete(reason);
			if (!held && retry && this.#reasons.has(reason)) this.#queueRetry();
			return held;
		});
	}

	/** `reason` has ended; the lock goes with the last one. */
	release(reason: string): void {
		this.#reasons.delete(reason);
		if (this.#reasons.size > 0) return;
		this.#retry?.abort();
		this.#retry = null;
		if (!this.#release) return;
		this.#release();
		this.#release = null;
	}

	/** Hold or release for `reason`, as a flag changes; a refused hold retries. */
	set(reason: string, on: boolean): void {
		if (on) void this.hold(reason, true);
		else this.release(reason);
	}

	#queueRetry(): void {
		if (this.#retry || !this.locks) return;
		const retry = new AbortController();
		this.#retry = retry;
		this.locks
			.request(MACHINE_BUSY_LOCK, { mode: 'shared', signal: retry.signal }, () => {
				if (this.#retry !== retry || this.#reasons.size === 0 || this.#release) return undefined;
				this.#retry = null;
				return new Promise<void>((released) => {
					this.#release = released;
				});
			})
			.catch(() => {
				if (this.#retry === retry) this.#retry = null;
			});
	}

	/** Whether this tab has a shot or a flash running, Web Locks or not. */
	get busy(): boolean {
		return this.#reasons.size > 0;
	}

	/** Whether this tab holds the lock. */
	get held(): boolean {
		return this.#release !== null;
	}

	#acquire(): Promise<boolean> {
		return new Promise<boolean>((resolve) => {
			this.locks!
				.request(MACHINE_BUSY_LOCK, { mode: 'shared', ifAvailable: true }, (lock) => {
					if (lock === null) {
						resolve(false);
						return undefined;
					}
					// A queued retry got there first: one shared hold is enough.
					if (this.#release) {
						resolve(true);
						return undefined;
					}
					return new Promise<void>((released) => {
						this.#release = released;
						resolve(true);
						// Every reason may have ended while this was granted.
						if (this.#reasons.size === 0) this.release('');
					});
				})
				// A refused request (an opaque origin): nothing to hold, nothing to refuse.
				.catch(() => resolve(true));
		}).finally(() => {
			this.#acquiring = null;
		});
	}
}

let machineBusy: MachineBusy | null = null;

/** This tab's {@link MachineBusy}. */
export function getMachineBusy(): MachineBusy {
	machineBusy ??= new MachineBusy();
	return machineBusy;
}

// ── The shot ───────────────────────────────────────────────────────────────

let shotOpen = false;
let linkDownTimer: ReturnType<typeof setTimeout> | null = null;
/** The link-down grace let a shot's hold go: the shot may still be running. */
let shotLapsed = false;

/** How long a shot's hold outlives a lost link: a reconnect within it can still finish the shot. */
export const SHOT_LINK_GRACE_MS = 120_000;
let shotLinkGraceMs = SHOT_LINK_GRACE_MS;

function clearLinkDownTimer(): void {
	if (linkDownTimer) clearTimeout(linkDownTimer);
	linkDownTimer = null;
}

/** A shot has started: a restore waits until it's recorded, not until the machine stops. */
export function shotStarted(): void {
	clearLinkDownTimer();
	shotLapsed = false;
	shotOpen = true;
	getMachineBusy().set(SHOT, true);
}

/**
 * The DE1 link went down (`true`) or came back (`false`). A shot's hold stays
 * while a reconnect could still finish it, then goes after
 * {@link SHOT_LINK_GRACE_MS}, so a DE1 switched off mid-shot can't refuse a
 * restore for good.
 */
export function shotLinkDown(down: boolean): void {
	if (!down) {
		clearLinkDownTimer();
		return;
	}
	if (!shotOpen || linkDownTimer) return;
	linkDownTimer = setTimeout(() => {
		linkDownTimer = null;
		shotFinished();
		shotLapsed = true;
	}, shotLinkGraceMs);
}

/**
 * The machine reports Espresso. After an outage longer than the grace, the
 * shot it let go is still pulling: hold again for its tail.
 */
export function machineInEspresso(): void {
	if (shotLapsed && !shotOpen) shotStarted();
}

/**
 * The core's session has ended with the shot unfinished: a user Disconnect,
 * or a core reset or stop. No `ShotCompleted` will come for it.
 */
export function shotAbandoned(): void {
	shotLapsed = false;
	if (shotOpen) shotFinished();
}

/**
 * The shot's completion has been committed. With a scale, that's
 * up to 3 s after the machine went Idle: the drip settle.
 */
export function shotFinished(): void {
	clearLinkDownTimer();
	shotOpen = false;
	getMachineBusy().set(SHOT, false);
}

/** Whether a shot has started and its completion isn't committed yet. */
export function shotIsOpen(): boolean {
	return shotOpen;
}

/** {@link MachineBusy} reason for a shot, from `ShotStarted` to its commit. */
export const SHOT = 'shot';

/** What a flash says when a restore holds the machine. */
export const FLASH_REFUSED_FOR_RESTORE = 'A restore is running. Start the update once it has finished.';

let restoringHere = false;

/** Whether a restore is applying: sync waits for it. */
export function restoringInThisTab(): boolean {
	return restoringHere;
}

/** A restore starts or ends. */
export function markRestoringHere(on: boolean): void {
	restoringHere = on;
}

/** Test seam: forget this module's state. */
export function resetTabSafetyForTest(busy: MachineBusy | null = null, linkGraceMs = SHOT_LINK_GRACE_MS): void {
	shotLinkGraceMs = linkGraceMs;
	restoringHere = false;
	machineBusy = busy;
	shotOpen = false;
	clearLinkDownTimer();
	shotLapsed = false;
}

// ── Shots an older build kept ──────────────────────────────────────────────

/** A shot an older build kept for the next start. */
export interface FrozenShot {
	/** The core's assembled shot. */
	captured: Record<string, unknown>;
	/** The bag it came out of, when the shot was live and had one. */
	beanId: string | null;
	/** The dose to debit, when it was live. */
	dose: number | null;
	/** Live, not a replay: a replay debits nothing. */
	live: boolean;
}

function defaultStorage(): Storage | undefined {
	return typeof localStorage === 'undefined' ? undefined : localStorage;
}

const idOf = (shot: FrozenShot): unknown => shot.captured.id;

function readFrozen(storage: Storage): FrozenShot[] {
	const raw = storage.getItem(FROZEN_SHOTS_KEY);
	if (raw == null) return [];
	const parsed: unknown = JSON.parse(raw);
	return Array.isArray(parsed) ? (parsed as FrozenShot[]) : [];
}

/** The shots an older build kept. They stay until {@link dropFrozenShots}. */
export function peekFrozenShots(storage: Storage | undefined = defaultStorage()): FrozenShot[] {
	try {
		return storage ? readFrozen(storage) : [];
	} catch {
		return [];
	}
}

/** Forget the kept shots with these ids, once they're recorded. */
export function dropFrozenShots(ids: readonly unknown[], storage: Storage | undefined = defaultStorage()): void {
	try {
		if (!storage) return;
		const left = readFrozen(storage).filter((s) => !ids.includes(idOf(s)));
		if (left.length === 0) storage.removeItem(FROZEN_SHOTS_KEY);
		else storage.setItem(FROZEN_SHOTS_KEY, JSON.stringify(left));
	} catch {
		// They stay, and the next boot tries again; history skips ids it has.
	}
}
