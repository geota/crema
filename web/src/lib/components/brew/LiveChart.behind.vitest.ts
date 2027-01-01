/** The earlier shot behind the lines: in its own pass, out of the data and the y scale. */
import '#lib/testing/dom-stubs.js';
import { afterEach, expect, it, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import type { BehindShot } from '#lib/core/crema-core.js';
import type { TelemetrySample } from '#lib/state/index.js';

const made = vi.hoisted(() => ({ charts: [] as any[] }));
vi.mock('uplot', async (importOriginal) => {
	const { default: Real } = (await importOriginal()) as { default: typeof import('uplot') };
	return {
		default: class extends Real {
			constructor(opts: uPlot.Options, data: uPlot.AlignedData, el: HTMLElement) {
				super(opts, data, el);
				made.charts.push(this);
			}
		}
	};
});
const { default: LiveChart } = await import('./LiveChart.svelte');

let page: ReturnType<typeof mount> | null = null;
afterEach(() => {
	if (page) unmount(page);
	page = null;
	made.charts.length = 0;
});

const series = Array.from({ length: 50 }, (_, i) => ({ elapsed: i * 250, pressure: 6, flow: 2, weight: i / 2, temp: 92 })) as unknown as TelemetrySample[];
/** Far over the live shot's top, and three times as long. */
const behind = {
	id: 'a',
	points: Array.from({ length: 40 }, (_, i) => ({ tMs: i * 1000, pressure: 14, flow: 13, weight: i === 20 ? undefined : 150 }))
} as unknown as BehindShot;

async function chartOf(behind: BehindShot | null, showWeight = true) {
	page = mount(LiveChart, { target: document.body, props: { series, behind, showWeight } });
	flushSync();
	await tick();
	// The time axis eases to its length.
	const chart = made.charts.at(-1);
	await vi.waitFor(() => expect(chart.scales.x.max).toBe(behind ? 40 : 20), 10_000);
	return chart;
}

function strokes(chart: any) {
	const calls: string[] = [];
	const ctx = new Proxy({} as Record<string, unknown>, {
		get: (_t, key) => () => void calls.push(String(key)),
		set: () => true
	});
	const fake = { ctx, bbox: { left: 0, top: 0, width: 10, height: 10 }, valToPos: (v: number) => v };
	for (const plugin of chart.hooks.drawClear ?? []) plugin(fake);
	return { lines: calls.filter((c) => c === 'stroke').length, starts: calls.filter((c) => c === 'moveTo').length, clipped: calls.includes('clip') };
}

it('leaves the live data and its y scale as they are, and counts only for the time axis', async () => {
	const alone = await chartOf(null);
	const y = { min: alone.scales.y.min, max: alone.scales.y.max };
	const data = JSON.stringify(alone.data);
	expect(strokes(alone).lines).toBe(0);
	unmount(page!);
	const both = await chartOf(behind);
	expect({ min: both.scales.y.min, max: both.scales.y.max }).toEqual(y);
	expect(JSON.stringify(both.data)).toBe(data);
});

it('draws pressure, flow and weight inside the plot, each with its own toggle', async () => {
	const chart = await chartOf(behind);
	// The weight has a gap: its line starts twice.
	expect(strokes(chart)).toEqual({ lines: 3, starts: 4, clipped: true });
	unmount(page!);
	expect(strokes(await chartOf(behind, false))).toEqual({ lines: 2, starts: 2, clipped: true });
});
