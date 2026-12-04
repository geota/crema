/**
 * The profile flow sheet (#674, §9.6.1): each state shows its copy, the
 * attention and "didn't take" cards offer their choices, history shows newest
 * first with one Undo, and the sheet is read-only during a shot and on a
 * remote.
 */
import { afterEach, describe, expect, it, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import {
	FlowCalMachine,
	FlowCalMode,
	FlowCalSource,
	type FlowCalProfileView,
	type FlowCalView
} from '#lib/core/crema-core.js';
import { getFlowCalStore } from '#lib/flow-cal/store.svelte.js';
import FlowCalSheet from './FlowCalSheet.svelte';

let cmp: ReturnType<typeof mount> | null = null;
afterEach(() => {
	if (cmp) unmount(cmp);
	cmp = null;
	document.body.innerHTML = '';
	getFlowCalStore().close();
	getFlowCalStore().view = null;
});

function profile(over: Partial<FlowCalProfileView> = {}): FlowCalProfileView {
	return {
		profileId: 'a',
		mode: FlowCalMode.Auto,
		value: 1120,
		status: { type: 'settled' },
		pendingShots: 0,
		unusuallyHigh: false,
		aboveCap: false,
		history: [],
		...over
	};
}

function render(view: Partial<FlowCalView>, p: FlowCalProfileView = profile()): HTMLElement {
	const store = getFlowCalStore();
	store.view = {
		machine: FlowCalMachine.Ready,
		remote: false,
		switchOn: true,
		managed: true,
		machineDefault: 1000,
		machineHistory: [],
		cap: 2000,
		fixedMin: 500,
		fixedMax: 2000,
		defaultMin: 350,
		readBack: 1120,
		inShot: false,
		activeProfileId: 'a',
		profiles: [p],
		...view
	};
	store.open(p.profileId);
	const target = document.createElement('div');
	document.body.appendChild(target);
	cmp = mount(FlowCalSheet, { target });
	flushSync();
	return target;
}

function buttons(el: HTMLElement): string[] {
	return [...el.querySelectorAll('button')].map((b) => b.textContent?.trim() ?? '');
}

describe('FlowCalSheet', () => {
	it('shows the read-back, the state and Auto | Fixed', () => {
		const el = render({});
		expect(el.textContent).toContain('Flow calibration');
		expect(el.textContent).toContain('×1.12');
		expect(el.querySelector('[data-testid="flow-cal-sheet-status"]')?.textContent).toContain('Auto · settled');
		expect(buttons(el)).toEqual(expect.arrayContaining(['Auto', 'Fixed', 'Relearn']));
		expect(el.textContent).toContain('Belongs to this DE1. Not part of the profile.');
	});

	it('offers the machine default with the switch off', () => {
		const el = render(
			{ switchOn: false },
			profile({ mode: FlowCalMode.Default, value: 1000, status: { type: 'machineDefault' } })
		);
		expect(buttons(el)).toContain('Machine default ×1.00');
		expect(buttons(el)).not.toContain('Relearn');
		expect(el.textContent).toContain('Turn on Auto flow calibration in Settings');
	});

	it('offers Use and Keep for an outside change', () => {
		const el = render(
			{ attention: { profileId: 'a', reads: 2000, expects: 1120 } },
			profile({ status: { type: 'attention', content: { reads: 2000, expects: 1120 } } })
		);
		const card = el.querySelector('[data-testid="flow-cal-attention"]');
		expect(card?.textContent).toContain('The DE1 reads ×2.00.');
		expect(card?.textContent).toContain('expects ×1.12.');
		expect(buttons(el)).toEqual(expect.arrayContaining(['Use ×1.12', 'Keep ×2.00']));
	});

	it('names the machine default on Keep for a default profile', () => {
		const el = render(
			{ switchOn: false, attention: { profileId: 'a', reads: 2000, expects: 1000 } },
			profile({ mode: FlowCalMode.Default, status: { type: 'attention', content: { reads: 2000 } } })
		);
		expect(buttons(el)).toContain('Keep ×2.00 as machine default');
	});

	it('offers Try again when a write and its retry did not take', () => {
		const tryAgain = vi.spyOn(getFlowCalStore(), 'tryAgain').mockResolvedValue();
		const el = render(
			{ notApplied: { profileId: 'a', wanted: 1400, reads: 1000 } },
			profile({ mode: FlowCalMode.Fixed, value: 1400, status: { type: 'notApplied', content: { wanted: 1400, reads: 1000 } } })
		);
		const card = el.querySelector('[data-testid="flow-cal-not-applied"]');
		expect(card?.textContent).toContain("Crema couldn't get ×1.40 onto the machine. It still reads ×1.00.");
		const btn = [...el.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Try again');
		btn?.click();
		expect(tryAgain).toHaveBeenCalledOnce();
	});

	it('lists history newest first, with Undo only on the newest', () => {
		const el = render(
			{},
			profile({
				history: [
					{ slot: 'fixed' as never, old: undefined, new: 1500, source: FlowCalSource.Fixed, shots: 0 },
					{ slot: 'fixed' as never, old: 1500, new: undefined, source: FlowCalSource.Fixed, shots: 0 }
				]
			})
		);
		const items = [...el.querySelectorAll('.fc-history li')];
		expect(items[0]?.textContent).toContain('×1.50 → none');
		expect(items[1]?.textContent).toContain('none → ×1.50');
		expect(buttons(el).filter((b) => b === 'Undo')).toHaveLength(1);
	});

	it('is read-only during a shot and on a remote', () => {
		let el = render({ inShot: true });
		expect(el.querySelector('[data-testid="flow-cal-locked"]')?.textContent).toContain(
			"Can't change during a shot."
		);
		expect([...el.querySelectorAll('.fc-segment button')].every((b) => (b as HTMLButtonElement).disabled)).toBe(true);
		if (cmp) unmount(cmp);
		document.body.innerHTML = '';
		el = render({ remote: true });
		expect(el.querySelector('[data-testid="flow-cal-locked"]')?.textContent).toContain('Change on the hub.');
	});
});
