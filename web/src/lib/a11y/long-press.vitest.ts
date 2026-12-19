import '#lib/testing/dom-stubs.js';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { longPress } from './long-press';

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

function mountHold() {
	const el = document.createElement('button');
	const held = vi.fn();
	const tapped = vi.fn();
	const detach = longPress(held)(el) as () => void;
	el.addEventListener('click', tapped);
	const fire = (type: string, init: MouseEventInit = {}) => el.dispatchEvent(new MouseEvent(type, { button: 0, cancelable: true, ...init }));
	return { held, tapped, fire, detach };
}

it('a hold opens, and the click that ends it doesn\'t tap', () => {
	const { held, tapped, fire } = mountHold();
	fire('pointerdown');
	vi.advanceTimersByTime(500);
	expect(held).toHaveBeenCalledOnce();
	fire('contextmenu');
	fire('pointerup');
	fire('click');
	expect(held).toHaveBeenCalledOnce();
	expect(tapped).not.toHaveBeenCalled();
	fire('pointerdown');
	fire('pointerup');
	fire('click');
	expect(tapped, 'the next tap is a tap').toHaveBeenCalledOnce();
});

it('a tap and a scroll don\'t open it; the keyboard menu does', () => {
	const { held, fire, detach } = mountHold();
	fire('pointerdown');
	fire('pointerup');
	vi.advanceTimersByTime(1000);
	fire('pointerdown', { clientY: 0 });
	fire('pointermove', { clientY: 30 });
	vi.advanceTimersByTime(1000);
	expect(held).not.toHaveBeenCalled();
	fire('contextmenu');
	expect(held).toHaveBeenCalledOnce();
	detach();
	fire('contextmenu');
	expect(held).toHaveBeenCalledOnce();
});
