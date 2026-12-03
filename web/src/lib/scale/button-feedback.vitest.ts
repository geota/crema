/**
 * Scale-button feedback (`scale-buttons.md` § Feedback, #672): the pill on
 * each outcome — Done, Refused (with Wake when the DE1 sleeps), Unmapped with
 * "Set up" once per model — nothing without a sentence, nothing with "Show
 * what a press did" off or on the screensaver; the rail pulse and the chart
 * mark either way; press-to-find; and the activity log line.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { ButtonAction, ButtonKind, type ButtonOutcome } from '#lib/core/crema-core.js';
import {
	FIND_MS,
	NUDGED_KEY,
	PILL_ACTION_MS,
	PILL_MS,
	getScaleButtonFeedback,
	type ButtonActionContext,
	type ButtonActionEvent
} from './button-feedback.svelte.js';
import { buttonActionLogLine } from './button-actions.js';
import ScaleButtonPill from '#lib/components/scale/ScaleButtonPill.svelte';

const fb = getScaleButtonFeedback();
const DONE: ButtonOutcome = { kind: 'Done' };
const UNMAPPED: ButtonOutcome = { kind: 'Unmapped' };
const ASLEEP: ButtonOutcome = { kind: 'Refused', details: { reason: { kind: 'Asleep' } } };
const MID_SHOT: ButtonOutcome = { kind: 'Refused', details: { reason: { kind: 'MidShot' } } };

function ctx(over: Partial<ButtonActionContext> = {}): ButtonActionContext {
	return {
		model: 'Skale II',
		layout: { kind: ButtonKind.CircleSquare, long_press: false },
		showPill: true,
		shotInProgress: false,
		shotElapsedSec: null,
		onSetUp: vi.fn(),
		onWake: vi.fn(),
		...over
	};
}

function press(over: Partial<ButtonActionEvent> = {}): ButtonActionEvent {
	return { button: 1, long: false, action: ButtonAction.Tare, outcome: DONE, message: 'Tared', ...over };
}

beforeEach(() => {
	vi.useFakeTimers();
	localStorage.clear();
	fb.resetForTest();
});
afterEach(() => {
	fb.resetForTest();
	vi.useRealTimers();
});

describe('the pill', () => {
	it('Done: the core’s sentence for 2.5 s, no button', () => {
		fb.action(press(), ctx());
		expect(fb.pill).toMatchObject({ title: 'Tared', sub: 'circle button', tone: 'done', shape: 'circle' });
		expect(fb.pill?.action).toBeUndefined();
		expect(fb.pill?.durationMs).toBe(PILL_MS);
		vi.advanceTimersByTime(PILL_MS - 1);
		expect(fb.pill).not.toBeNull();
		vi.advanceTimersByTime(1);
		expect(fb.pill).toBeNull();
	});

	it('Refused: the reason, and "The DE1 is asleep" offers Wake for 6 s', () => {
		fb.action(press({ outcome: MID_SHOT, message: 'Can’t tare while a shot pours' }), ctx());
		expect(fb.pill).toMatchObject({ tone: 'refused', title: 'Can’t tare while a shot pours' });
		expect(fb.pill?.action).toBeUndefined();

		const c = ctx();
		fb.action(
			press({ button: 2, action: ButtonAction.StartStopShot, outcome: ASLEEP, message: 'The DE1 is asleep' }),
			c
		);
		expect(fb.pill).toMatchObject({ tone: 'refused', title: 'The DE1 is asleep', sub: 'square button' });
		expect(fb.pill?.action?.label).toBe('Wake');
		expect(fb.pill?.durationMs).toBe(PILL_ACTION_MS);
		fb.pill?.action?.run();
		expect(c.onWake).toHaveBeenCalledOnce();
	});

	it('Unmapped: "Set up" on the first press of each model only', () => {
		const square = press({ button: 2, action: ButtonAction.Nothing, outcome: UNMAPPED, message: 'Square does nothing yet' });
		const c = ctx();
		fb.action(square, c);
		expect(fb.pill).toMatchObject({ tone: 'unmapped', title: 'Square does nothing yet' });
		expect(fb.pill?.action?.label).toBe('Set up');
		fb.pill?.action?.run();
		expect(c.onSetUp).toHaveBeenCalledOnce();
		expect(JSON.parse(localStorage.getItem(NUDGED_KEY)!)).toEqual(['Skale II']);

		fb.action(square, ctx());
		expect(fb.pill?.title).toBe('Square does nothing yet');
		expect(fb.pill?.action).toBeUndefined();

		// Another model gets its own first nudge.
		fb.action(
			{ ...square, message: '[] does nothing yet' },
			ctx({ model: 'Decent Scale', layout: { kind: ButtonKind.OSquare, long_press: false } })
		);
		expect(fb.pill).toMatchObject({ sub: '[] button' });
		expect(fb.pill?.action?.label).toBe('Set up');
	});

	it('storage that throws still shows the pill', () => {
		const get = vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
			throw new Error('denied');
		});
		const set = vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
			throw new Error('denied');
		});
		fb.action(press({ button: 2, action: ButtonAction.Nothing, outcome: UNMAPPED, message: 'Square does nothing yet' }), ctx());
		expect(fb.pill?.action?.label).toBe('Set up');
		get.mockRestore();
		set.mockRestore();
	});

	it('no sentence shows nothing (a stored Nothing)', () => {
		fb.action(press({ button: 2, action: ButtonAction.Nothing, message: null }), ctx());
		expect(fb.pill).toBeNull();
		fb.action(press({ message: undefined }), ctx());
		expect(fb.pill).toBeNull();
	});

	it('"Show what a press did" off hides the pill, not the pulse or the mark', () => {
		fb.action(
			press({ button: 2, action: ButtonAction.StartStopShot, message: 'Shot stopped' }),
			ctx({ showPill: false, shotInProgress: true, shotElapsedSec: 27.5 })
		);
		expect(fb.pill).toBeNull();
		expect(fb.pulse).toBe(1);
		expect(fb.stopMarkSec).toBe(27.5);
	});

	it('the screensaver shows no pill and spends no nudge', () => {
		fb.screensaverActive = true;
		fb.action(press(), ctx());
		fb.action(press({ button: 2, action: ButtonAction.Nothing, outcome: UNMAPPED, message: 'Square does nothing yet' }), ctx());
		expect(fb.pill).toBeNull();
		expect(fb.pulse).toBe(2);
		expect(localStorage.getItem(NUDGED_KEY)).toBeNull();
	});

	it('the newest replaces the last, and the old timer leaves it alone', () => {
		fb.action(press(), ctx());
		vi.advanceTimersByTime(2_000);
		fb.action(press({ button: 2, action: ButtonAction.StartStopShot, message: 'Shot started' }), ctx());
		expect(fb.pill?.title).toBe('Shot started');
		vi.advanceTimersByTime(600);
		expect(fb.pill?.title).toBe('Shot started');
		vi.advanceTimersByTime(PILL_MS);
		expect(fb.pill).toBeNull();
	});

	it('renders as a status with its action button', () => {
		const target = document.body.appendChild(document.createElement('div'));
		const cmp = mount(ScaleButtonPill, { target });
		try {
			const c = ctx();
			fb.action(press({ button: 2, action: ButtonAction.StartStopShot, outcome: ASLEEP, message: 'The DE1 is asleep' }), c);
			flushSync();
			const region = target.querySelector('[role="status"]')!;
			expect(region.textContent).toContain('The DE1 is asleep');
			expect(region.textContent).toContain('square button');
			const wake = region.querySelector<HTMLButtonElement>('button')!;
			expect(wake.textContent).toBe('Wake');
			wake.click();
			flushSync();
			expect(c.onWake).toHaveBeenCalledOnce();
			expect(fb.pill).toBeNull();
		} finally {
			unmount(cmp);
			target.remove();
		}
	});
});

describe('the chart mark', () => {
	it('marks a stop by Start / stop shot or Stop what’s running mid-shot, and clears on the next shot', () => {
		fb.action(
			press({ button: 2, action: ButtonAction.StopRunning, message: 'Shot stopped' }),
			ctx({ shotInProgress: true, shotElapsedSec: 31.2 })
		);
		expect(fb.stopMarkSec).toBe(31.2);
		fb.shotStarted();
		expect(fb.stopMarkSec).toBeNull();
	});

	it('no mark for a start, a refusal or another action', () => {
		fb.action(press({ button: 2, action: ButtonAction.StartStopShot, message: 'Shot started' }), ctx({ shotElapsedSec: 0 }));
		fb.action(
			press({ button: 2, action: ButtonAction.StartStopShot, outcome: MID_SHOT }),
			ctx({ shotInProgress: true, shotElapsedSec: 5 })
		);
		fb.action(press(), ctx({ shotInProgress: true, shotElapsedSec: 5 }));
		expect(fb.stopMarkSec).toBeNull();
	});
});

describe('press-to-find', () => {
	it('lights the pressed button briefly', () => {
		fb.pressed(2);
		expect(fb.found).toBe(2);
		vi.advanceTimersByTime(FIND_MS);
		expect(fb.found).toBeNull();
	});
});

describe('the activity log line', () => {
	it('names the press, the action and the outcome', () => {
		expect(buttonActionLogLine(press())).toBe('Scale button 1 → Tare, done: Tared');
		expect(
			buttonActionLogLine(press({ button: 2, long: true, action: ButtonAction.StartStopShot, outcome: ASLEEP, message: 'The DE1 is asleep' }))
		).toBe('Scale button 2 (long) → Start / stop shot, refused (Asleep): The DE1 is asleep');
		expect(buttonActionLogLine(press({ button: 2, action: ButtonAction.Nothing, outcome: UNMAPPED, message: null }))).toBe(
			'Scale button 2 → Nothing, not set up'
		);
	});
});
