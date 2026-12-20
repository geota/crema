/**
 * `#lib/effect/errors.js` — the single source of truth for every typed failure
 * in the web app's async subsystems.
 *
 * Every async failure path in `web/src/lib/` maps to exactly one of these
 * `Data.TaggedError`s (see docs/53 §1.4). The list is intended to be closed:
 * new failure modes add a class here, and reviewers grep this file for
 * completeness. Tagged errors carry a `_tag` discriminant so they can be
 * matched with `Effect.catchTag` / `Match.tag` without `instanceof`.
 *
 * These are pure data declarations — no runtime is required to import them,
 * and they are tree-shakeable.
 */

import { Data } from 'effect';

// ── Networking / HTTP boundary ──────────────────────────────────────────

export class NetworkError extends Data.TaggedError('NetworkError')<{
	readonly cause: unknown;
	readonly url: string;
}> {}

export class HttpStatusError extends Data.TaggedError('HttpStatusError')<{
	readonly status: number;
	readonly url: string;
	readonly body?: string;
}> {}

export class ResponseDecodeError extends Data.TaggedError('ResponseDecodeError')<{
	readonly url: string;
	/** A `SchemaError` from `Schema.decodeUnknownEffect`, kept opaque at this boundary. */
	readonly cause: unknown;
}> {}

/**
 * A machine shot with no telemetry, refused before any request: Visualizer would
 * take it as `elapsed: 0`, and the row would count as uploaded. Terminal for the
 * queue. The row stays unsynced, so a later pass offers it again.
 */
export class ShotWithoutSeriesError extends Data.TaggedError('ShotWithoutSeriesError')<{
	readonly shotId: string;
}> {}

/**
 * A replay of a capture, refused before any request (#488 batch 6, core
 * `upload_refused_shot`): it is a copy of a shot the user already has, so it is
 * recorded in History but never uploaded. Terminal for the queue.
 */
export class ShotReplayError extends Data.TaggedError('ShotReplayError')<{
	readonly shotId: string;
}> {}

/** Why a replay has no upload: the words every upload path shows. */
export const REPLAY_NOT_UPLOADED = 'A replay is never uploaded.';

// ── OAuth / auth ────────────────────────────────────────────────────────

export class NotAuthenticatedError extends Data.TaggedError('NotAuthenticatedError')<{}> {}

export class TokenRefreshFailedError extends Data.TaggedError('TokenRefreshFailedError')<{
	readonly cause: unknown;
}> {}

export class OAuthStateMismatchError extends Data.TaggedError('OAuthStateMismatchError')<{
	readonly expected: string | null;
	readonly got: string | null;
}> {}

export class OAuthNotConfiguredError extends Data.TaggedError('OAuthNotConfiguredError')<{}> {}

// ── Visualizer domain errors ────────────────────────────────────────────

export class VisualizerPremiumGatedError extends Data.TaggedError('VisualizerPremiumGatedError')<{
	readonly endpoint: string;
}> {}

export class VisualizerNotFoundError extends Data.TaggedError('VisualizerNotFoundError')<{
	readonly visualizerId: string;
}> {}

// ── Profile upload (DE1 BLE) ────────────────────────────────────────────

export class NoActiveProfileError extends Data.TaggedError('NoActiveProfileError')<{}> {}

export class ProfileSyncFailedError extends Data.TaggedError('ProfileSyncFailedError')<{
	readonly reason: 'upload-failed' | 'timeout' | 'cancelled-by-newer';
}> {}

export class ProfileUploadTimeoutError extends Data.TaggedError('ProfileUploadTimeoutError')<{}> {}

// ── BLE connect sequence ────────────────────────────────────────────────

export class De1ConnectStepFailed extends Data.TaggedError('De1ConnectStepFailed')<{
	readonly step: string;
	readonly cause: unknown;
}> {}

export class ScaleConnectStepFailed extends Data.TaggedError('ScaleConnectStepFailed')<{
	readonly step: string;
	readonly cause: unknown;
}> {}

/** A step of the grinder connect program failed (`grinderConnectProgram`). */
export class GrinderConnectStepFailed extends Data.TaggedError('GrinderConnectStepFailed')<{
	readonly step: string;
	readonly cause: unknown;
}> {}

/** A step of the milk thermometer's connect program failed (`thermometerConnectProgram`). */
export class ThermometerConnectStepFailed extends Data.TaggedError('ThermometerConnectStepFailed')<{
	readonly step: string;
	readonly cause: unknown;
}> {}
