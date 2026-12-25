/**
 * The app's handling of the core's scale-button events (#672): a
 * `ScaleButtonAction` logs, pills (with the model the scale identified as)
 * and pulses; a
 * `ScaleButtonPressed` lights its row and re-reads capabilities that don't
 * list buttons yet (a Decent Scale reports them after its first press).
 */
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { getSettingsStore } from '#lib/settings/index.js';
import { ButtonAction, ButtonKind, ScaleRole, type ButtonRefusal, type Event as CoreEvent } from '#lib/core/crema-core.js';
import { getScaleButtonFeedback } from './button-feedback.svelte.js';

beforeAll(async () => {
	await initTestWasm();
});

const fb = getScaleButtonFeedback();

async function makeApp() {
	const { CremaApp } = await import('#lib/state/app.svelte.js');
	const calls: string[] = [];
	const caps = { buttons: { kind: ButtonKind.OSquare, long_press: false }, modes: [] };
	const core = new Proxy(
		{},
		{
			get: (_t, key) => {
				if (key === 'setScaleButtons') return () => undefined;
				if (key === 'scaleCapabilities')
					return async () => {
						calls.push('caps');
						return caps;
					};
				return async () => ({ events: [], commands: [] });
			}
		}
	);
	const app = new CremaApp(core as never, null);
	const apply = (events: CoreEvent[]) =>
		(app as unknown as { applyCoreOutput(o: unknown): void }).applyCoreOutput({ events, commands: [] });
	return { app, apply, calls };
}

beforeEach(() => {
	localStorage.clear();
	getSettingsStore().reset();
	fb.resetForTest();
});
afterEach(() => fb.resetForTest());

describe('scale-button events in the app', () => {
	it('an action logs, pills with the model’s first nudge, and pulses', async () => {
		const { app, apply } = await makeApp();
		app.state.patch({
			scaleModel: 'Decent Scale',
			scaleCapabilities: { buttons: { kind: ButtonKind.OSquare, long_press: false } } as never
		});
		apply([
			{
				type: 'ScaleButtonAction',
				content: {
					role: ScaleRole.Cup,
					button: 2,
					long: false,
					action: ButtonAction.Nothing,
					outcome: { kind: 'Unmapped' },
					message: '[] does nothing yet'
				}
			}
		]);
		expect(fb.pill).toMatchObject({ title: '[] does nothing yet', sub: '[] button' });
		expect(fb.pill?.action?.label).toBe('Set up');
		expect(fb.pulse).toBe(1);
		expect(app.state.current.eventLog[0]?.text).toBe(
			'Scale button 2 → Nothing, not set up: [] does nothing yet'
		);
	});

	it('the pref off: logged, no pill', async () => {
		const { app, apply } = await makeApp();
		getSettingsStore().set('showButtonFeedback', false);
		apply([
			{
				type: 'ScaleButtonAction',
				content: {
					role: ScaleRole.Cup,
					button: 1,
					long: false,
					action: ButtonAction.Tare,
					outcome: { kind: 'Done' },
					message: 'Tared'
				}
			}
		]);
		expect(fb.pill).toBeNull();
		expect(app.state.current.eventLog[0]?.text).toContain('Tare, done');
	});

	it('a refused Next step says why in the refused pill, and on a running flow shows none', async () => {
		const { apply } = await makeApp();
		const press = (reason: ButtonRefusal, message?: string): CoreEvent => ({
			type: 'ScaleButtonAction',
			content: {
				role: ScaleRole.Cup,
				button: 2,
				long: false,
				action: ButtonAction.NextStep,
				outcome: { kind: 'Refused', details: { reason } },
				message
			}
		});
		apply([press({ kind: 'StepRunning' })]);
		expect(fb.pill).toBeNull();
		const message = 'Press Steam on the machine, or Skip on screen';
		apply([press({ kind: 'Step', details: { message } }, message)]);
		expect(fb.pill).toMatchObject({ title: message, tone: 'refused' });
	});

	it('a press lights its row and re-reads capabilities without buttons', async () => {
		const { app, apply, calls } = await makeApp();
		app.state.patch({ scaleCapabilities: { modes: [] } as never });
		apply([{ type: 'ScaleButtonPressed', content: { button: 1 } }]);
		expect(fb.found).toBe(1);
		await vi.waitFor(() => expect(app.state.current.scaleCapabilities?.buttons?.kind).toBe(ButtonKind.OSquare));
		expect(calls).toContain('caps');
	});
});
