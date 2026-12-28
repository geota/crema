/** What a press on Brew's buttons may do (recipe-brew-page.md §4). */
import { afterEach, beforeEach, expect, test } from 'vitest';
import { DOUBLE_TAP_MS, PressGuard, START_HOLD_MS, type Control } from './press-guard.js';

const next = (step: string): Control => ({ id: `next|${step}`, starts: false, hand: true });
const start: Control = { id: 'startMachine|shot', starts: true, hand: false };
const stop: Control = { id: 'stop|water', starts: false, hand: false };

let now = 0;
let guard: PressGuard;
let button: HTMLButtonElement;
beforeEach(() => {
	now = 10_000;
	guard = new PressGuard(() => now);
	button = document.body.appendChild(document.createElement('button'));
});
afterEach(() => button.remove());

const down = (c: Control, pointerId = 1, on = button) => guard.down(c, { currentTarget: on, pointerId, pointerType: 'touch', isPrimary: pointerId === 1, button: 0 });
const up = (target: Element = button, pointerId = 1) => target.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, pointerId }));
/** A click; Safari's names no pointer. */
const click = (c: Control, detail = 1, pointerId?: number, on = button) => guard.take({ detail, pointerId, currentTarget: on }, c);
/** A whole tap, as the browser sends it. */
const tap = (c: Control) => (down(c), up(), click(c));

test('Next, then Next: a double tap is one, a later tap is the next step’s', () => {
	guard.shows(next('a'));
	expect(tap(next('a'))).toBe(true);
	guard.shows(next('b'));
	now += DOUBLE_TAP_MS - 100;
	expect(tap(next('b'))).toBe(false);
	now += DOUBLE_TAP_MS;
	expect(tap(next('b'))).toBe(true);
});

test('a double tap on Start leaves the first step alone; a later tap is its Next', () => {
	guard.shows(start);
	expect(tap(start)).toBe(true);
	guard.shows(next('a'));
	now += DOUBLE_TAP_MS - 100;
	expect(tap(next('a'))).toBe(false);
	now += DOUBLE_TAP_MS;
	expect(tap(next('a'))).toBe(true);
});

test('a double tap on Next before a machine step starts nothing; a fresh press later does', () => {
	guard.shows(next('a'));
	expect(tap(next('a'))).toBe(true);
	guard.shows(start);
	now += 150;
	expect(tap(start)).toBe(false);
	now += START_HOLD_MS - 151;
	expect(tap(start)).toBe(false);
	now += 1;
	expect(tap(start)).toBe(true);
});

test('early taps on a Start don’t put it off again', () => {
	guard.shows(next('a'));
	guard.shows(start);
	for (let i = 0; i < 4; i++) {
		now += 240;
		expect(tap(start)).toBe(false);
	}
	now += 40;
	expect(tap(start)).toBe(true);
});

test('a finger held while Start appears: the hold counts from its release', () => {
	guard.shows(next('a'));
	down(next('a'));
	guard.shows(start);
	now += 5_000;
	up();
	expect(click(start), 'pressed on Next, released on Start').toBe(false);
	now += START_HOLD_MS - 1;
	expect(tap(start)).toBe(false);
	now += 1;
	expect(tap(start)).toBe(true);
});

test('Stop never waits, and holds while the step changes under it', () => {
	guard.shows(start);
	guard.shows(stop);
	expect(tap(stop)).toBe(true);
	down(stop);
	guard.shows(stop); // the same flow, another step
	up();
	expect(click(stop)).toBe(true);
	// Pressed on Next, released on Stop: another button.
	down(next('a'));
	guard.shows(stop);
	up();
	expect(click(stop)).toBe(false);
});

test('released or dragged off, or with no press of its own, a click does nothing', () => {
	guard.shows(next('a'));
	down(next('a'));
	up(document.body);
	expect(click(next('a'))).toBe(false);
	expect(click(next('a')), 'a pointer click never seen to begin').toBe(false);
	down(next('a'));
	window.dispatchEvent(new PointerEvent('pointercancel', { pointerId: 1 }));
	expect(click(next('a'))).toBe(false);
	// A keyboard's or a screen reader's click has no pointer.
	expect(click(next('a'), 0)).toBe(true);
});

test('a screen reader’s click waits out a new Start as a press does', () => {
	guard.shows(next('a'));
	guard.shows(start);
	expect(click(start, 0)).toBe(false);
	now += START_HOLD_MS;
	expect(click(start, 0)).toBe(true);
});

test('the focus leaving the last button never ends the press begun on this one', () => {
	const other = document.body.appendChild(document.createElement('button'));
	down(next('a'));
	// The browser blurs the old button after pointerdown on the new one.
	guard.blur({ currentTarget: other } as unknown as FocusEvent);
	up();
	expect(click(next('a'))).toBe(true);
	down(next('b'));
	guard.blur({ currentTarget: button } as unknown as FocusEvent);
	now += DOUBLE_TAP_MS;
	expect(click(next('b'))).toBe(false);
	other.remove();
});

test('a held key’s repeats press nothing, and Space acts on what it was pressed on', () => {
	const key = (init: KeyboardEventInit) => {
		const e = new KeyboardEvent('keydown', { ...init, cancelable: true });
		Object.defineProperty(e, 'currentTarget', { value: button });
		return e;
	};
	guard.shows(next('a'));
	const repeat = key({ key: 'Enter', repeat: true });
	guard.key(repeat, next('a'));
	expect(repeat.defaultPrevented).toBe(true);
	guard.key(key({ key: ' ' }), next('a'));
	expect(click(next('b'), 0)).toBe(false);
});

test.each([['the browser names the click’s pointer', true], ['it doesn’t', false]])('a finger held since Next holds Start back from every other finger: %s', (_, named) => {
	const id = named ? 2 : undefined;
	guard.shows(next('a'));
	down(next('a'), 1);
	guard.shows(start);
	now += 1_500;
	down(start, 2);
	up(button, 2);
	expect(click(start, 1, id), 'the first finger is still down').toBe(false);
	expect(click(start, 0), 'nor for a keyboard').toBe(false);
	up(document.body, 1);
	now += START_HOLD_MS - 1;
	down(start, 2);
	up(button, 2);
	expect(click(start, 1, id)).toBe(false);
	now += 1;
	down(start, 2);
	up(button, 2);
	expect(click(start, 1, id)).toBe(true);
});

test('another finger’s press, release or cancel leaves a Stop’s press alone', () => {
	const other = document.body.appendChild(document.createElement('button'));
	guard.shows(stop);
	down(stop, 1);
	down(next('a'), 2, other);
	up(other, 2);
	window.dispatchEvent(new PointerEvent('pointercancel', { pointerId: 3 }));
	up(button, 1);
	expect(click(stop, 1, 1)).toBe(true);
	// And with that finger down throughout.
	down(next('a'), 2, other);
	down(stop, 1);
	up(button, 1);
	expect(click(stop)).toBe(true);
	other.remove();
});

test('a release that never came holds Start back no longer than the next touch', () => {
	guard.shows(next('a'));
	down(next('a'));
	guard.shows(start);
	now += 5_000;
	expect(tap(start)).toBe(false);
	now += START_HOLD_MS;
	expect(tap(start)).toBe(true);
});

test('End where Pause was ignores the double tap’s second, and Stop there doesn’t', () => {
	const pause: Control = { id: 'pause', starts: false, hand: true };
	const end: Control = { id: 'end', starts: false, hand: false, ends: true };
	guard.places('pause,skip,end');
	expect(tap(pause)).toBe(true);
	now += 100; // the core's answer moves End along
	guard.places('end');
	now += DOUBLE_TAP_MS - 1;
	expect(tap(end)).toBe(false);
	expect(tap(stop)).toBe(true);
	now += DOUBLE_TAP_MS;
	expect(tap(end)).toBe(true);
});

test('a sheet that closed over the page leaves Start and End to a new press', () => {
	const end: Control = { id: 'end', starts: false, hand: false, ends: true };
	guard.shows(start);
	now += START_HOLD_MS;
	guard.uncovered();
	expect(tap(end)).toBe(false);
	now += START_HOLD_MS - 1;
	expect(tap(start)).toBe(false);
	now += START_HOLD_MS;
	expect(tap(start)).toBe(true);
	guard.uncovered();
	expect(tap(stop)).toBe(true);
});
