import { describe, expect, it } from 'vitest';

import { ButtonAction, ScaleRole, StopReason } from '#lib/core/crema-core.js';
import { applyEvent, INITIAL_SNAPSHOT } from './ui-state.svelte';

type CoreEvent = Parameters<typeof applyEvent>[1];

function press(action: ButtonAction, done: boolean): CoreEvent {
	return {
		type: 'ScaleButtonAction',
		content: {
			role: ScaleRole.Cup,
			button: 2,
			long: false,
			action,
			outcome: done
				? { kind: 'Done' }
				: { kind: 'Refused', details: { reason: { kind: 'Asleep' } } },
			message: 'Shot stopped'
		}
	} as CoreEvent;
}

/**
 * A press of the scale's button that stops the shot (#672) is the Last shot
 * card's stop reason, as a leg's `StopTriggered` is; the stored shot keeps it
 * as a manual stop plus `stopByScaleButton`.
 */
describe('scale-button stop on the Last shot card', () => {
	it('records ScaleButton for a stop that landed mid-shot', () => {
		let s = applyEvent(INITIAL_SNAPSHOT, { type: 'ShotStarted' } as CoreEvent);
		s = applyEvent(s, press(ButtonAction.StartStopShot, true));
		expect(s.lastStopReason).toBe(StopReason.ScaleButton);
	});

	it('also for Stop what is running', () => {
		let s = applyEvent(INITIAL_SNAPSHOT, { type: 'ShotStarted' } as CoreEvent);
		s = applyEvent(s, press(ButtonAction.StopRunning, true));
		expect(s.lastStopReason).toBe(StopReason.ScaleButton);
	});

	it('not for a refused press, another action, or outside a shot', () => {
		let s = applyEvent(INITIAL_SNAPSHOT, { type: 'ShotStarted' } as CoreEvent);
		s = applyEvent(s, press(ButtonAction.StartStopShot, false));
		expect(s.lastStopReason).toBeNull();
		s = applyEvent(s, press(ButtonAction.Tare, true));
		expect(s.lastStopReason).toBeNull();
		expect(applyEvent(INITIAL_SNAPSHOT, press(ButtonAction.StartStopShot, true)).lastStopReason).toBeNull();
	});
});

describe('the Last shot card', () => {
	it('says the scale button stopped it', async () => {
		await import('#lib/testing/dom-stubs.js');
		const { flushSync, mount, unmount } = await import('svelte');
		const LastShotCard = (await import('#lib/components/brew/LastShotCard.svelte')).default;
		const target = document.createElement('div');
		document.body.appendChild(target);
		const shot = { duration: 28_000, yieldOut: 36, peakPressure: 9, peakTemp: 93, completedAt: 0 };
		const card = mount(LastShotCard, {
			target,
			props: { shot, dose: 18, stopReason: StopReason.ScaleButton }
		});
		flushSync();
		expect(target.textContent).toContain('Scale button');
		unmount(card);
		target.remove();
	});
});
