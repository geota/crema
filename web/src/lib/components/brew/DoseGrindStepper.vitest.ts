/**
 * Brew's grind field takes a typed text grind (#28, the core's text-grind
 * rule): "6 + a tooth" is not a number, so it becomes Brew's grind as typed;
 * it shows as typed with no chips, editing it starts from it, the first + or
 * − goes to the scale's start from blank, and a typed number replaces it.
 */
import '#lib/testing/dom-stubs.js';
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { initTestWasm } from '#lib/testing/test-init.js';
import WithAppContext from '#lib/testing/WithAppContext.svelte';
import { grindText, type Grinder } from '#lib/bean/grinder.js';
import { grindView } from '#lib/brew/grind-view.js';
import { getBrewGrind, resetBrewGrindForTest } from '#lib/brew/grind-session.svelte.js';
import DoseGrindStepper from './DoseGrindStepper.svelte';
import { BrewParamState } from './brew-params.svelte';
import { DoseFollowStatus, FollowStatus, type DoseFollowView } from '#lib/core/crema-core.js';
import { doseStepperView, type DoseStepperView } from '#lib/brew/dose-brew.js';
import { followDisplay, type FollowCell } from '#lib/grinder/follow.svelte.js';
import type { GrinderApplyNote } from '#lib/grinder/apply.js';

beforeAll(async () => {
	await initTestWasm();
});

const grinder: Grinder = {
	id: 'grinder:garage',
	name: 'Garage Grinder',
	scale: { min: 0, max: 20, step: 0.5, unit: '' },
	updatedAt: 1
};

let component: ReturnType<typeof mount> | null = null;

beforeEach(() => {
	localStorage.clear();
	resetBrewGrindForTest();
});

afterEach(() => {
	if (component) unmount(component);
	component = null;
	document.body.innerHTML = '';
});

/** The Dose | Grind card on its Grind side, showing Brew's grind as it is now. */
function render(follow: FollowCell | null = null, apply: GrinderApplyNote | null = null): HTMLElement {
	if (component) unmount(component);
	document.body.innerHTML = '';
	const params = new BrewParamState(() => ({ dose: 18, yield: 36, brewTemp: 93, preinf: 8 }));
	params.set('doseGrindMode', 'grind');
	const grind = { ...grindView({ bag: null, grinder, brewGrind: getBrewGrind().value }), follow, apply };
	const target = document.body.appendChild(document.createElement('div'));
	component = mount(WithAppContext, { target, props: { app: null, component: DoseGrindStepper, props: { params, grind } } });
	flushSync();
	return target;
}

/** Type `text` into the grind box and press Enter; answers what the box started with. */
async function typeGrind(root: HTMLElement, text: string): Promise<string> {
	root.querySelector<HTMLButtonElement>('.qcs-num-btn')!.click();
	flushSync();
	await tick();
	const input = root.querySelector<HTMLInputElement>('.qcs-num-input')!;
	const started = input.value;
	input.value = text;
	input.dispatchEvent(new Event('input', { bubbles: true }));
	input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
	flushSync();
	return started;
}

describe("Brew's grind field takes a text grind (#28)", () => {
	it('a typed "6 + a tooth" becomes Brew\'s grind as typed: no dial, no chips', async () => {
		getBrewGrind().set('6');
		let root = render();
		expect(root.querySelectorAll('.qchip').length, 'a number has chips').toBeGreaterThan(0);

		await typeGrind(root, '  6 + a tooth ');
		expect(getBrewGrind().value).toBe('6 + a tooth');

		root = render();
		expect(root.querySelector('.qcs-num-btn')!.textContent?.trim()).toBe('6 + a tooth');
		expect(root.querySelectorAll('.qchip').length, 'a text grind has no chips').toBe(0);
	});

	it('editing a text grind starts from it, and a typed number replaces it', async () => {
		getBrewGrind().set('6 + a tooth');
		const root = render();
		expect(await typeGrind(root, '7.5'), 'the edit started from the text').toBe('6 + a tooth');
		expect(getBrewGrind().value).toBe('7.5');
	});

	it("the first + from a text grind goes to the scale's start from blank", () => {
		getBrewGrind().set('6 + a tooth');
		const root = render();
		const start = grindView({ bag: null, grinder, brewGrind: '6 + a tooth' }).startFromBlank;
		root.querySelector<HTMLButtonElement>('[aria-label="Increase Grind"]')!.click();
		flushSync();
		expect(getBrewGrind().value).toBe(grindText(start, grinder.scale));
	});

	it('an emptied field is no edit', async () => {
		getBrewGrind().set('6 + a tooth');
		const root = render();
		await typeGrind(root, '   ');
		expect(getBrewGrind().value).toBe('6 + a tooth');
	});
});

describe('the Grind cell in follow mode (spec grinder-ble §5.2)', () => {
	const calls: string[] = [];
	const cell = (status: FollowStatus, over: Partial<FollowCell> = {}): FollowCell => ({
		...followDisplay({
			view: { status, grinder_id: 'g:motto', grind: '480', moving: false, grind_rpm: 700 },
			staleSince: null,
			liveValue: '480',
			variableSpeed: true,
			nameOf: () => 'Motto 80'
		}),
		onPause: () => calls.push('pause'),
		onResume: () => calls.push('resume'),
		onUse: (id) => calls.push(`use ${id}`),
		onDevices: () => calls.push('devices'),
		...over
	});

	beforeEach(() => {
		calls.length = 0;
	});

	it("following: the grinder's value from grinder in the stepper's place, with no ± and no chips", () => {
		getBrewGrind().set('480');
		const root = render(cell(FollowStatus.Following));
		expect(root.querySelector('[aria-label="Increase Grind"]')).toBeNull();
		expect(root.querySelector('.qcs-num')!.textContent).toBe('480');
		expect(root.querySelector('.qcs-sub')!.textContent).toBe('from grinder · 700 rpm');
		const buttons = [...root.querySelectorAll<HTMLButtonElement>('.qchip')].map((b) => b.textContent?.trim());
		expect(buttons).toEqual(['Pause following', 'Devices']);
		root.querySelector<HTMLButtonElement>('.qchip')!.click();
		expect(calls).toEqual(['pause']);
	});

	it('paused: the stepper is back, with Resume on the line under the cell', () => {
		getBrewGrind().set('480');
		const root = render(cell(FollowStatus.Paused));
		expect(root.querySelector('[aria-label="Increase Grind"]')).not.toBeNull();
		expect(root.querySelector('[data-testid="grinder-line"] .qdg-line-text')!.textContent).toBe('Following paused');
		root.querySelector<HTMLButtonElement>('.qdg-follow-btn')!.click();
		expect(calls).toEqual(['resume']);
	});

	it('another grinder active: a "Use Motto 80" chip, never a switch', () => {
		const root = render(cell(FollowStatus.Suggest));
		const use = root.querySelector<HTMLButtonElement>('.qdg-follow-btn')!;
		expect(use.textContent?.trim()).toBe('Use Motto 80');
		expect(root.querySelector('[aria-label="Increase Grind"]')).not.toBeNull();
		use.click();
		expect(calls).toEqual(['use g:motto']);
	});

	it('nothing grinder-related: the label row and the stepper are as without a grinder', () => {
		getBrewGrind().set('6');
		const root = render(null);
		expect(root.querySelector('[data-testid="grinder-line"]')).toBeNull();
		expect(root.querySelector('[aria-label="Increase Grind"]')).not.toBeNull();
	});
});

describe("the Grind cell's grinder apply note (GW3)", () => {
	const note = (over: Partial<GrinderApplyNote>): GrinderApplyNote => ({
		message: 'Motto 80 set to 1200 rpm',
		pending: false,
		failed: false,
		onUndo: null,
		...over
	});

	it('applied: the core\'s words with Undo, which goes to the app', () => {
		const onUndo = vi.fn();
		const root = render(null, note({ onUndo }));
		expect(root.querySelector('[role="status"]')!.textContent).toBe('Motto 80 set to 1200 rpm');
		// Never in the label row: there is no room for it there, so it was cut to "Mot…".
		expect(root.querySelector('.qdg-label-row')!.textContent).not.toContain('Motto');
		root.querySelector<HTMLButtonElement>('.qdg-follow-btn')!.click();
		expect(onUndo).toHaveBeenCalledOnce();
	});

	it('pending: an ellipsis and no Undo; failed: a warning', () => {
		let root = render(null, note({ message: 'Setting Motto 80 to 1200 rpm', pending: true }));
		expect(root.querySelector('[role="status"]')!.textContent).toBe('Setting Motto 80 to 1200 rpm\u2026');
		expect(root.querySelector('.qdg-follow-btn')).toBeNull();
		root = render(null, note({ message: "Couldn't set Motto 80: it didn't answer", failed: true }));
		expect(root.querySelector('[role="status"]')!.classList.contains('qdg-warn')).toBe(true);
	});

	it("takes the follow note's place while shown", () => {
		const follow = {
			...followDisplay({
				view: { status: FollowStatus.Paused, grinderId: 'grinder:garage' } as never,
				staleSince: null,
				liveValue: null,
				variableSpeed: false,
				nameOf: () => 'Garage Grinder'
			}),
			onPause: vi.fn(),
			onResume: vi.fn(),
			onUse: vi.fn(),
			onDevices: vi.fn()
		};
		const root = render(follow, note({}));
		expect(root.querySelector('[data-testid="grinder-line"]')!.textContent).toContain('Motto 80 set to 1200 rpm');
		expect(root.querySelector('[data-testid="grinder-line"]')!.textContent).not.toContain('Resume');
	});
});

describe('the Dose side with a dose scale (#666)', () => {
	function renderDose(dose: DoseStepperView | null, onDoseAction = vi.fn()) {
		if (component) unmount(component);
		document.body.innerHTML = '';
		const params = new BrewParamState(() => ({ dose: 18, yield: 36, brewTemp: 93, preinf: 8 }));
		params.set('doseGrindMode', 'dose');
		const target = document.body.appendChild(document.createElement('div'));
		component = mount(WithAppContext, {
			target,
			props: { app: null, component: DoseGrindStepper, props: { params, dose, onDoseAction } }
		});
		flushSync();
		return { target, onDoseAction };
	}
	const view = (follow: DoseFollowView | null) =>
		doseStepperView({ follow, doseName: 'Skale II', unit: 'g', ratio: '1:2.0' });
	const number = (t: HTMLElement) => t.querySelector('.qcs-num-btn')!;

	it("no dose scale: today's card", () => {
		const { target } = renderDose(null);
		expect(target.querySelector('[data-testid="dose-follow-line"]')).toBeNull();
		expect(target.querySelector('.qdg-badge')).toBeNull();
	});

	const cases: [DoseFollowStatus, Partial<DoseFollowView>, string, string | null][] = [
		[DoseFollowStatus.Off, { cupOfferG: 18.3 }, 'cup scale reads a steady 18.3 g', null],
		[DoseFollowStatus.Waiting, {}, 'Skale II · tare, then weigh', null],
		[DoseFollowStatus.Weighing, { liveG: 14.2 }, 'weighing… · 14.2 g · holds when steady', null],
		[DoseFollowStatus.Captured, { doseG: 18 }, 'Skale II · ratio 1:2.0', 'Weighed'],
		[DoseFollowStatus.Used, {}, 'used · weigh again', null],
		[DoseFollowStatus.Typed, { doseG: 18 }, 'the next steady weigh replaces it', 'Typed'],
		[DoseFollowStatus.Held, { doseG: 18.4 }, 'next shot: 18.4 g weighed', 'Weighed'],
		[DoseFollowStatus.Paused, {}, 'following paused for today', null],
		[DoseFollowStatus.Stale, {}, 'Skale II disconnected', null]
	];
	for (const [status, extra, line, badge] of cases) {
		it(`${status}: "${line}"`, () => {
			const { target } = renderDose(view({ status, ...extra }));
			expect(target.querySelector('[data-testid="dose-follow-line"]')!.textContent).toContain(line);
			expect(target.querySelector('.qdg-badge')?.textContent ?? null).toBe(badge);
			// The stepper keeps its own value, weighing or not: ± steps from it.
			expect(number(target).textContent?.trim()).toBe('18.0');
		});
	}

	it('the action goes to the page: Resume and the offer', () => {
		for (const [follow, kind] of [
			[{ status: DoseFollowStatus.Paused }, 'resume'],
			[{ status: DoseFollowStatus.Off, cupOfferG: 18.3 }, 'offer']
		] as const) {
			const { target, onDoseAction } = renderDose(view(follow as DoseFollowView));
			target.querySelector<HTMLButtonElement>('[data-testid="dose-follow-line"] button')!.click();
			expect(onDoseAction).toHaveBeenCalledWith(kind);
		}
	});
});
