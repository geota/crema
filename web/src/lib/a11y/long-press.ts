/**
 * `longPress` — an attachment that runs `onLongPress` when the element is held
 * for half a second, right-clicked, or asked for its context menu from the
 * keyboard (Shift+F10). The click that ends a hold is swallowed, so a
 * tappable readout doesn't also act on it.
 */
import type { Attachment } from 'svelte/attachments';

const HOLD_MS = 500;
/** A finger that moves this far is scrolling, not holding. */
const MOVE_PX = 10;

export function longPress(onLongPress: (() => void) | null | undefined): Attachment<HTMLElement> {
	return (el) => {
		if (!onLongPress) return;
		let timer: ReturnType<typeof setTimeout> | undefined;
		let from: { x: number; y: number } | null = null;
		let held = false;
		const cancel = () => {
			clearTimeout(timer);
			timer = undefined;
			from = null;
		};
		const down = (e: PointerEvent) => {
			held = false;
			if (e.button !== 0) return;
			cancel();
			from = { x: e.clientX, y: e.clientY };
			timer = setTimeout(() => {
				cancel();
				held = true;
				onLongPress();
			}, HOLD_MS);
		};
		const move = (e: PointerEvent) => {
			if (from && Math.hypot(e.clientX - from.x, e.clientY - from.y) > MOVE_PX) cancel();
		};
		const click = (e: MouseEvent) => {
			if (!held) return;
			held = false;
			e.preventDefault();
			e.stopImmediatePropagation();
		};
		const menu = (e: Event) => {
			e.preventDefault();
			// A touch hold raises this too, around the same time as the timer.
			if (held) return;
			cancel();
			onLongPress();
		};
		const listeners = [
			['pointerdown', down],
			['pointermove', move],
			['pointerup', cancel],
			['pointercancel', cancel],
			['pointerleave', cancel],
			['contextmenu', menu]
		] as const;
		for (const [type, fn] of listeners) el.addEventListener(type, fn as EventListener);
		el.addEventListener('click', click, { capture: true });
		el.style.setProperty('-webkit-touch-callout', 'none');
		el.style.userSelect = 'none';
		return () => {
			cancel();
			for (const [type, fn] of listeners) el.removeEventListener(type, fn as EventListener);
			el.removeEventListener('click', click, { capture: true });
		};
	};
}
