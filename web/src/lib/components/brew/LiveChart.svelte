<script lang="ts">
	import { liveChartSummary } from '#lib/a11y/chart-summary.js';
	/**
	 * `LiveChart` — the 4-channel telemetry chart.
	 *
	 * ## Two axes, one scale
	 *
	 * The four channels share **one** uPlot y-scale so the two axes stay locked
	 * exactly 10× apart:
	 *
	 * - pressure (bar) and flow (ml/s) plot at their raw value;
	 * - temperature (°C) and weight (g) plot at value ÷ 10.
	 *
	 * The **left** axis labels the scale as-is (≈ 1–10, bar / ml·s); the
	 * **right** axis labels the same ticks ×10 (≈ 10–100, °C / g). The scale's
	 * `range` callback grows the top from 10 to whatever the data needs, so a
	 * mid-shot flow or pressure spike to 11–13 simply lifts both axes together.
	 *
	 * uPlot's left axis draws the horizontal grid; a small draw-hook plugin adds
	 * the solid faded now-marker and a per-channel end-dot. The x-axis renders
	 * the dashed vertical grid and round-numbered elapsed-second labels.
	 *
	 * The chart fills its container — a `ResizeObserver` feeds the panel's live
	 * width *and* height into `uplot.setSize()`.
	 */
	import { untrack } from 'svelte';
	import uPlot from 'uplot';
	import { smoothPressure as wasmSmoothPressure } from '#lib/wasm/de1_wasm.js';
	import 'uplot/dist/uPlot.min.css';
	import type { TelemetrySample } from '#lib/state/index.js';
	import type { BehindPoint, BehindShot } from '#lib/core/crema-core.js';
	import { sampleCurve, type ProfileSegment } from '#lib/profiles/index.js';
	import { theme } from '#lib/theme.svelte.js';
	import { cssVar, yRange, sharedAxes } from '#lib/components/charts/chartHelpers.js';

	let {
		compact = false,
		series,
		behind = null,
		goalSegments,
		showPressure = true,
		showResistance = false,
		showFlow = true,
		showVolume = false,
		showHeadTemp = false,
		showMixTemp = false,
		showWeight = true,
		showWeightFlow = false,
		smoothPressure = true,
		pinnedTimeSec = null,
		stopMarkSec = null,
		onPin
	}: {
		/** Tighter axis gutters, for the phone's chart card. */
		compact?: boolean;
		/** The buffered shot-telemetry series, oldest first. */
		series: readonly TelemetrySample[];
		/**
		 * An earlier shot, drawn wide and faint under the lines: its pressure,
		 * flow and weight, each with its own toggle. No part of the data: only
		 * its length counts, for the time axis.
		 */
		behind?: BehindShot | null;
		/**
		 * The active profile's segments — the goal line is the pressure target
		 * curve sampled from these. `undefined` when no profile is active, in
		 * which case the goal series is omitted.
		 */
		goalSegments?: readonly ProfileSegment[];
		/** Plot the pressure line. */
		showPressure?: boolean;
		/** Plot the puck-resistance secondary line (paired with pressure). */
		showResistance?: boolean;
		/** Plot the flow line. */
		showFlow?: boolean;
		/** Plot the dispensed-volume secondary line (paired with flow). */
		showVolume?: boolean;
		/** Plot the head-temperature line. */
		showHeadTemp?: boolean;
		/** Plot the mix-temperature secondary line (paired with head temp). */
		showMixTemp?: boolean;
		/** Plot the scale-weight line. */
		showWeight?: boolean;
		/** Plot the scale-flow secondary line in g/s (paired with weight). */
		showWeightFlow?: boolean;
		/** Smooth the pressure curve (the core's rolling mean, X8). */
		smoothPressure?: boolean;
		/**
		 * Elapsed-time (seconds) of a pinned moment, drawn as a copper
		 * vertical marker over the live curves. `null` = no pin. The
		 * dashboard owns the state; the chart only renders the marker and
		 * fires {@link onPin} on click.
		 */
		pinnedTimeSec?: number | null;
		/**
		 * Elapsed time (seconds) where a press of the scale's own button
		 * stopped the shot (`scale-buttons.md`): a dashed copper line with a
		 * small "stop · scale" tag. `null` = none.
		 */
		stopMarkSec?: number | null;
		/**
		 * Click-on-chart handler: fires with the elapsed-time (seconds) the
		 * user clicked, clamped to `[0, last-sample]`. Wire to the
		 * dashboard's pin state.
		 */
		onPin?: (timeSec: number) => void;
	} = $props();

	/** The default x-window, seconds, before any telemetry has arrived. */
	const BASE_WINDOW_SEC = 60;

	/**
	 * The pressure-goal line, sampled from the active profile's segments. Only
	 * pressure-priority segments contribute a target; a flow-priority segment
	 * holds the previous pressure target (the DE1 has no pressure goal there).
	 * Returns `null` when no profile is active so the goal series is dropped.
	 */
	const goalCurve = $derived.by(() => {
		if (!goalSegments || goalSegments.length === 0) return null;
		// Sample only the pressure target: a flow-priority segment damps to the
		// last pressure value so the goal line holds flat through it.
		let lastPressure = 0;
		const pressureSegments = goalSegments.map((s) => {
			if (s.mode === 'pressure') {
				lastPressure = s.target;
				return s;
			}
			return { ...s, target: lastPressure };
		});
		return sampleCurve(pressureSegments);
	});

	/**
	 * The goal pressure at elapsed time `t`, linearly interpolated.
	 *
	 * `cursor` is a monotonic walk position (review #38): `toData` calls
	 * this with strictly ascending `t`, so instead of re-scanning the
	 * whole curve per sample — O(samples × curve points) per redraw at
	 * up to 25 Hz — the cursor resumes where the previous sample left
	 * off, making the goal column O(samples + curve points).
	 */
	function goalAt(t: number, cursor: { i: number }): number | null {
		const c = goalCurve;
		if (!c || c.time.length === 0) return null;
		if (t <= c.time[0]) return c.value[0];
		const last = c.time.length - 1;
		if (t >= c.time[last]) return c.value[last];
		let i = Math.max(1, cursor.i);
		while (i <= last && c.time[i] < t) i++;
		cursor.i = i;
		const span = c.time[i] - c.time[i - 1];
		const u = span === 0 ? 0 : (t - c.time[i - 1]) / span;
		return c.value[i - 1] + u * (c.value[i] - c.value[i - 1]);
	}

	/**
	 * The pressure column, smoothed by the core when `smoothPressure` is on
	 * (X8, #630: `de1_domain::smooth_pressure`, a trailing mean over five
	 * samples, the line Android's chart draws too). `NaN` marks a gap.
	 */
	function pressureColumn(samples: readonly TelemetrySample[]): (number | null)[] {
		const raw = samples.map((s) => (s.pressure == null ? null : s.pressure));
		if (!smoothPressure) return raw;
		const out = wasmSmoothPressure(Float64Array.from(raw, (v) => (v == null ? NaN : v)));
		return Array.from(out, (v) => (Number.isFinite(v) ? v : null));
	}

	/**
	 * Build the [x, pressure, flow, temp, weight, goal] column arrays uPlot
	 * wants. Pressure and flow keep their raw value; temperature and weight are
	 * divided by 10 so they ride the shared scale (and read back ×10 on the
	 * right axis). Pressure is smoothed when `smoothPressure` is on; the flow
	 * column is fed all-`null` when `showFlow` is off, hiding the channel.
	 */
	function toData(samples: readonly TelemetrySample[]): uPlot.AlignedData {
		const smoothed = showPressure ? pressureColumn(samples) : null;
		const xs: number[] = [];
		const pressure: (number | null)[] = [];
		const flow: (number | null)[] = [];
		const temp: (number | null)[] = [];
		const weight: (number | null)[] = [];
		const goal: (number | null)[] = [];
		const setPressure: (number | null)[] = [];
		const setFlow: (number | null)[] = [];
		const setTemp: (number | null)[] = [];
		// Secondary channels — paired siblings of the primaries above. Each
		// gated on its toggle; an off toggle fills the column with null so
		// uPlot draws nothing.
		const resistance: (number | null)[] = [];
		const volume: (number | null)[] = [];
		const mixTemp: (number | null)[] = [];
		const weightFlow: (number | null)[] = [];
		const goalCursor = { i: 1 };
		for (let i = 0; i < samples.length; i++) {
			const s = samples[i];
			const t = s.elapsed / 1000;
			xs.push(t);
			pressure.push(smoothed ? smoothed[i] : null);
			flow.push(showFlow ? (s.flow ?? null) : null);
			temp.push(showHeadTemp ? (s.temp == null ? null : s.temp / 10) : null);
			weight.push(showWeight ? (s.weight == null ? null : s.weight / 10) : null);
			goal.push(goalAt(t, goalCursor));
			// Live setpoint dashed overlay — what the firmware was aiming for
			// at each AC half-cycle. Distinct from `goal` (profile-derived)
			// because the DE1 interpolates / ramps / clamps internally per
			// frame logic. Same scale-divisor pattern as the measured channels
			// (temp /10; pressure/flow native). Historical shots stored
			// before these fields existed have them as `undefined`; coerce to
			// null so uPlot draws a gap rather than throwing. Each setpoint
			// follows its primary channel's toggle.
			setPressure.push(showPressure ? (s.setGroupPressure ?? null) : null);
			setFlow.push(showFlow ? (s.setGroupFlow ?? null) : null);
			setTemp.push(
				showHeadTemp ? (s.setHeadTemp == null ? null : s.setHeadTemp / 10) : null
			);
			// Secondary lines — each rides the shared y scale:
			// • resistance: the chart-scale depends on which variant
			//   the sample carries.
			//   - Weight-based (`resistanceWeight`, scale-derived): rides
			//     native. Raw values typically span 1–10 because the
			//     scale-flow denominator (g/s, after puck retention) is
			//     smaller than the pump-flow denominator (ml/s), so the
			//     squared term lands larger. Multiplying ×5 would clamp
			//     to 10 across the whole pour and erase the signal.
			//   - Flow-based (`resistance`, DE1-flow): ×5 then clamp 10 —
			//     raw values are typically 0.1–2 (occasional channeling
			//     spike to 5), which would crowd the bottom of the
			//     chart. The chart shows the SHAPE; the card reads the
			//     raw value. See the Quick Sheet's "Resistance ×5"
			//     sub-label (which only applies to flow mode).
			// • volume / mix divide by 10 like their primary's scale (60 ml →
			//   6 on plot; 90 °C → 9 on plot);
			// • weight flow rides native (g/s ≈ ml/s).
			// Resistance auto-switch: prefer the scale-derived
			// `resistanceWeight` (truer signal during the pour —
			// measures what exits the puck) and fall back to the
			// DE1-flow `resistance` when no scale was paired for
			// that sample. Legacy shots and pre-scale samples ride
			// the fallback transparently.
			const rRaw =
				s.resistanceWeight != null
					? s.resistanceWeight
					: s.resistance != null
						? s.resistance * 5
						: null;
			resistance.push(
				showResistance && rRaw != null ? Math.min(10, Math.max(0, rRaw)) : null
			);
			const v = s.dispensedVolume;
			volume.push(showVolume && v != null ? v / 10 : null);
			mixTemp.push(showMixTemp && s.mixTemp != null ? s.mixTemp / 10 : null);
			const wf = s.weightFlow;
			weightFlow.push(showWeightFlow && wf != null ? wf : null);
		}
		return [
			xs,
			pressure,
			flow,
			temp,
			weight,
			goal,
			setPressure,
			setFlow,
			setTemp,
			resistance,
			volume,
			mixTemp,
			weightFlow
		];
	}

	/** The four channel end-dots: [data column, colour var, radius]. */
	const DOTS: readonly [number, string, number][] = [
		[1, '--tel-pressure', 4],
		[2, '--tel-flow', 3],
		[3, '--tel-temp', 3],
		[4, '--tel-weight', 3]
	];

	/**
	 * Closure-accessible mirror of `pinnedTimeSec` for the marker plugin's
	 * draw hook, which runs inside the uPlot instance (no Svelte reactivity).
	 * Updated by the effect below; a change kicks `chart.redraw()` so the
	 * pin marker repaints without rebuilding the chart.
	 */
	let pluginPinnedT: number | null = null;
	/** The same mirror for `stopMarkSec` (the scale-button stop mark). */
	let pluginStopMarkT: number | null = null;

	/** How wide and how faint the shot behind is drawn. */
	const BEHIND_WIDTH = 8;
	const BEHIND_ALPHA = 0.27;
	/** The shot behind, for the draw hook: each line's points in seconds and scale units. */
	let pluginBehind: [line: 'pressure' | 'flow' | 'weight', points: [number, number | null][]][] = [];

	/**
	 * uPlot draw plugin: the shot behind, under the grid and every line, and
	 * inside the plot. The scales are the live data's: what is over their top
	 * is cut off.
	 */
	function behindPlugin(colors: Record<'pressure' | 'flow' | 'weight', string>): uPlot.Plugin {
		return {
			hooks: {
				drawClear: (u: uPlot) => {
					if (pluginBehind.length === 0) return;
					const { ctx, bbox } = u;
					ctx.save();
					ctx.beginPath();
					ctx.rect(bbox.left, bbox.top, bbox.width, bbox.height);
					ctx.clip();
					ctx.setLineDash([]);
					ctx.lineWidth = BEHIND_WIDTH * devicePixelRatio;
					ctx.lineJoin = ctx.lineCap = 'round';
					ctx.globalAlpha = BEHIND_ALPHA;
					for (const [line, points] of pluginBehind) {
						ctx.strokeStyle = colors[line];
						ctx.beginPath();
						let pen = false;
						for (const [t, v] of points) {
							if (v !== null) ctx[pen ? 'lineTo' : 'moveTo'](u.valToPos(t, 'x', true), u.valToPos(v, 'y', true));
							pen = v !== null;
						}
						ctx.stroke();
					}
					ctx.restore();
				}
			}
		};
	}

	/** uPlot draw plugin: the now-marker, the pin-marker, per-channel end-dots.
	 * Colours are passed in pre-resolved (see `buildOpts`) so the draw hook,
	 * which runs on every redraw, never calls `getComputedStyle`. */
	function markerPlugin(
		copperColor: string,
		bgPageColor: string,
		dotColors: readonly [number, string, number][],
		monoFont: string
	): uPlot.Plugin {
		return {
			hooks: {
				draw: (u: uPlot) => {
					const n = u.data[0].length;
					if (n === 0) return;
					const ctx = u.ctx;
					const nowT = u.data[0][n - 1] as number;
					const cx = u.valToPos(nowT, 'x', true);
					const top = u.bbox.top;
					const bot = u.bbox.top + u.bbox.height;

					ctx.save();
					// Now-marker: a solid, slightly faded vertical line. uPlot
					// leaves the dashed x-grid's line-dash set on the context, so
					// reset it explicitly or the marker comes out dotted.
					ctx.setLineDash([]);
					ctx.beginPath();
					ctx.strokeStyle = copperColor;
					ctx.globalAlpha = 0.7;
					ctx.lineWidth = 1.5 * devicePixelRatio;
					ctx.moveTo(cx, top);
					ctx.lineTo(cx, bot);
					ctx.stroke();
					ctx.globalAlpha = 1;

					// One end-dot per channel, sitting on the now-marker. Every
					// channel rides the shared 'y' scale.
					for (const [col, color, r] of dotColors) {
						const v = u.data[col][n - 1];
						if (v == null) continue;
						const cy = u.valToPos(v as number, 'y', true);
						ctx.beginPath();
						ctx.fillStyle = color;
						ctx.arc(cx, cy, r * devicePixelRatio, 0, Math.PI * 2);
						ctx.fill();
					}

					// Scale-button stop mark: a dashed line and a small tag.
					if (pluginStopMarkT !== null) {
						const sx = u.valToPos(pluginStopMarkT, 'x', true);
						const dpr = devicePixelRatio;
						ctx.beginPath();
						ctx.setLineDash([4 * dpr, 5 * dpr]);
						ctx.strokeStyle = copperColor;
						ctx.lineWidth = 1.5 * dpr;
						ctx.moveTo(sx, top);
						ctx.lineTo(sx, bot);
						ctx.stroke();
						ctx.setLineDash([]);
						const tag = 'stop · scale';
						ctx.font = `${11 * dpr}px ${monoFont}`;
						const w = ctx.measureText(tag).width + 12 * dpr;
						const h = 18 * dpr;
						const tx = Math.min(Math.max(sx - w / 2, u.bbox.left), u.bbox.left + u.bbox.width - w);
						ctx.fillStyle = bgPageColor;
						ctx.fillRect(tx, top + 2 * dpr, w, h);
						ctx.fillStyle = copperColor;
						ctx.textAlign = 'center';
						ctx.textBaseline = 'middle';
						ctx.fillText(tag, tx + w / 2, top + 2 * dpr + h / 2);
					}

					// Pin-marker: a brighter vertical line at the pinned moment,
					// with the same per-channel dots so the user sees the values
					// the cards are showing. Only drawn when set.
					if (pluginPinnedT !== null) {
						const px = u.valToPos(pluginPinnedT, 'x', true);
						ctx.beginPath();
						ctx.strokeStyle = copperColor;
						ctx.lineWidth = 2 * devicePixelRatio;
						ctx.moveTo(px, top);
						ctx.lineTo(px, bot);
						ctx.stroke();
						// Locate the nearest sample column for the dots.
						const xs = u.data[0] as readonly number[];
						let bestI = 0;
						let bestD = Math.abs(xs[0] - pluginPinnedT);
						for (let i = 1; i < xs.length; i++) {
							const d = Math.abs(xs[i] - pluginPinnedT);
							if (d < bestD) {
								bestD = d;
								bestI = i;
							}
						}
						for (const [col, color, r] of dotColors) {
							const v = u.data[col][bestI];
							if (v == null) continue;
							const cy = u.valToPos(v as number, 'y', true);
							ctx.beginPath();
							ctx.fillStyle = color;
							ctx.arc(px, cy, (r + 1) * devicePixelRatio, 0, Math.PI * 2);
							ctx.fill();
							// White ring to distinguish from the now-dot.
							ctx.beginPath();
							ctx.strokeStyle = bgPageColor;
							ctx.lineWidth = 1.5 * devicePixelRatio;
							ctx.arc(px, cy, (r + 1) * devicePixelRatio, 0, Math.PI * 2);
							ctx.stroke();
						}
					}
					ctx.restore();
				}
			}
		};
	}

	// `bind:this` target read inside the create `$effect` — `$state` so the
	// effect re-runs once the element is attached. `chart` / `resizeObs` are
	// purely imperative handles, so they stay plain `let`.
	let plotEl = $state<HTMLDivElement>();
	let chart: uPlot | null = null;
	let resizeObs: ResizeObserver | null = null;

	// X-window tween: the live x-scale eases to its next 10 s step over ~300 ms
	// (reaprime-style) rather than snapping. uPlot has no scale animation, so we
	// drive it — the x `range` callback reports `xMaxAnim`, and a rAF loop eases it
	// toward `xMaxTarget` via `setScale`. Plain `let` (imperative handles read in
	// the range cb + rAF, never in markup).
	let xMaxAnim = 30;
	let xMaxTarget = 30;
	let xMaxRaf: number | null = null;

	/** Ease `xMaxAnim` → `xMaxTarget` over 300 ms (easeOutCubic), redrawing via
	 *  `setScale` each frame; restarts cleanly if the target moves mid-tween. */
	function tweenXMax(): void {
		if (xMaxRaf != null) cancelAnimationFrame(xMaxRaf);
		const from = xMaxAnim;
		const start = performance.now();
		const frame = (now: number): void => {
			const t = Math.min(1, (now - start) / 300);
			xMaxAnim = from + (xMaxTarget - from) * (1 - Math.pow(1 - t, 3));
			chart?.setScale('x', { min: 0, max: xMaxAnim });
			if (t < 1) {
				xMaxRaf = requestAnimationFrame(frame);
			} else {
				xMaxAnim = xMaxTarget;
				xMaxRaf = null;
			}
		};
		xMaxRaf = requestAnimationFrame(frame);
	}

	function buildOpts(w: number, h: number): uPlot.Options {
		// Canvas strokes can't resolve `var()` — resolve every chart token to a
		// concrete colour here, at build time. uPlot calls each series `stroke`
		// and the marker plugin's `draw` hook on every frame (the data effect
		// fires at ~25 Hz), so resolving `var()` per draw meant ~18
		// `getComputedStyle` calls × ~25 fps on the most latency-sensitive
		// screen. The theme-flip `$effect` below rebuilds the chart, so these
		// cached values refresh when the theme changes.
		const gridColor = cssVar('--chart-grid');
		const labelColor = cssVar('--chart-axis-label');
		const telPressure = cssVar('--tel-pressure');
		const telFlow = cssVar('--tel-flow');
		const telTemp = cssVar('--tel-temp');
		const telWeight = cssVar('--tel-weight');
		const telPressure2 = cssVar('--tel-pressure-2');
		const telFlow2 = cssVar('--tel-flow-2');
		const telTemp2 = cssVar('--tel-temp-2');
		const telWeight2 = cssVar('--tel-weight-2');
		const copperColor = cssVar('--copper-500');
		const bgPageColor = cssVar('--bg-page');
		// The stop mark's tag font (`cssVar`'s fallback is a colour, not a font).
		const monoVar = cssVar('--font-mono');
		const monoFont = monoVar === '#888' ? 'monospace' : monoVar;
		// Per-channel end-dot colours, resolved from the DOTS layout and handed
		// to the marker plugin so its draw hook never touches `getComputedStyle`.
		const dotColors = DOTS.map(
			([col, token, r]) => [col, cssVar(token), r] as [number, string, number]
		);
		return {
			width: w,
			height: h,
			padding: [8, 4, 4, 4],
			cursor: { show: false },
			legend: { show: false },
			scales: {
				x: { time: false, range: () => [0, xMaxAnim] },
				y: { range: yRange }
			},
			axes: sharedAxes({ gridColor, labelColor, baseWindowSec: BASE_WINDOW_SEC, compact }),
			series: [
				{},
				{
					scale: 'y',
					stroke: telPressure,
					width: 2.6,
					points: { show: false }
				},
				{
					scale: 'y',
					stroke: telFlow,
					width: 2.2,
					points: { show: false }
				},
				{
					scale: 'y',
					stroke: telTemp,
					width: 2.2,
					points: { show: false }
				},
				{
					scale: 'y',
					stroke: telWeight,
					width: 2.2,
					points: { show: false }
				},
				{
					scale: 'y',
					stroke: labelColor,
					width: 1.5,
					dash: [4, 4],
					points: { show: false }
				},
				// Live setpoint overlays — color-keyed to each measured curve,
				// dashed to read as "target". Width 1.2 to read as background
				// (the solid measured curves stay primary). Setpoints come
				// straight from `ShotSample.set_*` per Telemetry event.
				{
					scale: 'y',
					stroke: telPressure,
					width: 1.2,
					dash: [3, 3],
					alpha: 0.6,
					points: { show: false }
				},
				{
					scale: 'y',
					stroke: telFlow,
					width: 1.2,
					dash: [3, 3],
					alpha: 0.6,
					points: { show: false }
				},
				{
					scale: 'y',
					stroke: telTemp,
					width: 1.2,
					dash: [3, 3],
					alpha: 0.6,
					points: { show: false }
				},
				// Secondary channel lines — paired siblings of the four
				// primaries above. Solid 1.5 px stroke; dash is reserved for
				// the goal/setpoint lines. Colour tokens follow the Palette B
				// "bold siblings" set in `tokens.css`.
				{
					scale: 'y',
					stroke: telPressure2,
					width: 1.5,
					points: { show: false }
				},
				{
					scale: 'y',
					stroke: telFlow2,
					width: 1.5,
					points: { show: false }
				},
				{
					scale: 'y',
					stroke: telTemp2,
					width: 1.5,
					points: { show: false }
				},
				{
					scale: 'y',
					stroke: telWeight2,
					width: 1.5,
					points: { show: false }
				}
			],
			plugins: [behindPlugin({ pressure: telPressure, flow: telFlow, weight: telWeight }), markerPlugin(copperColor, bgPageColor, dotColors, monoFont)]
		};
	}

	// Create the chart once on mount. The whole opts + initial-data construction
	// is `untrack`ed: `toData` transitively reads `series`,
	// `showFlow` and `smoothPressure`, so without `untrack` toggling any of
	// those settings (or switching profile) would tear down and rebuild the
	// entire uPlot instance. Creation must depend on nothing reactive — the
	// `$derived` data + `setData` effect below own every live update instead.
	$effect(() => {
		// Read the `bind:this` target tracked so the effect runs once the
		// element is attached; everything after is `untrack`ed.
		const el = plotEl;
		if (!el) return;
		let onChartClick: ((e: MouseEvent) => void) | null = null;
		let pinDragStart: ((e: PointerEvent) => void) | null = null;
		let pinDragMove: ((e: PointerEvent) => void) | null = null;
		let pinDragEnd: ((e: PointerEvent) => void) | null = null;
		let pinDragActive = false;
		untrack(() => {
			const w = Math.max(1, el.clientWidth);
			const h = Math.max(1, el.clientHeight);
			chart = new uPlot(buildOpts(w, h), toData(series), el);

			// Click + drag to pin: the user can either single-click anywhere
			// on the chart to drop a pin, or click-drag to slide an existing
			// pin to a different moment. Both flows feed `onPin(timeSec)` —
			// the dashboard just owns the state and re-routes it to the
			// readouts. Bound to the wrapping container (`el`) rather than
			// uPlot's `chart.over` because uPlot suppresses pointer events
			// on `.u-over` when `cursor.show: false` (which this chart sets).
			// `chart.bbox` is in canvas pixels — divide by devicePixelRatio
			// to land in CSS coords that `posToVal` accepts.
			const tFromClientX = (clientX: number): number | null => {
				if (!chart) return null;
				const rect = el.getBoundingClientRect();
				const padLeftCss = chart.bbox.left / devicePixelRatio;
				const localX = clientX - rect.left - padLeftCss;
				if (localX < 0) return null;
				const t = chart.posToVal(localX, 'x');
				return Number.isFinite(t) ? Math.max(0, t) : null;
			};
			onChartClick = (e: MouseEvent): void => {
				if (!onPin) return;
				const t = tFromClientX(e.clientX);
				if (t !== null) onPin(t);
			};
			el.addEventListener('click', onChartClick);

			// Drag tracking — when a pointer is held down on the chart, every
			// pointermove updates the pin. Captures the pointer so the drag
			// continues if the user wanders outside the chart bounds; releases
			// on pointerup / pointercancel.
			pinDragMove = (e: PointerEvent): void => {
				if (!pinDragActive || !onPin) return;
				const t = tFromClientX(e.clientX);
				if (t !== null) onPin(t);
			};
			pinDragEnd = (e: PointerEvent): void => {
				pinDragActive = false;
				try {
					el.releasePointerCapture(e.pointerId);
				} catch {
					// pointer wasn't actually captured (e.g. drag began outside);
					// the no-op release is harmless.
				}
			};
			pinDragStart = (e: PointerEvent): void => {
				if (e.button !== 0) return; // primary button only
				pinDragActive = true;
				try {
					el.setPointerCapture(e.pointerId);
				} catch {
					// Pointer capture isn't critical — drag still works without it,
					// just doesn't continue past the chart bounds.
				}
			};
			el.addEventListener('pointerdown', pinDragStart);
			el.addEventListener('pointermove', pinDragMove);
			el.addEventListener('pointerup', pinDragEnd);
			el.addEventListener('pointercancel', pinDragEnd);

			// Track the panel's live width AND height so the chart fills it and
			// follows the Quick Sheet docking in / out.
			resizeObs = new ResizeObserver((entries) => {
				const cr = entries[0].contentRect;
				chart?.setSize({
					width: Math.max(1, cr.width),
					height: Math.max(1, cr.height)
				});
			});
			resizeObs.observe(el);
		});

		return () => {
			resizeObs?.disconnect();
			resizeObs = null;
			if (el && onChartClick) el.removeEventListener('click', onChartClick);
			if (el && pinDragStart) el.removeEventListener('pointerdown', pinDragStart);
			if (el && pinDragMove) el.removeEventListener('pointermove', pinDragMove);
			if (el && pinDragEnd) {
				el.removeEventListener('pointerup', pinDragEnd);
				el.removeEventListener('pointercancel', pinDragEnd);
			}
			chart?.destroy();
			chart = null;
		};
	});

	// Push the latest `pinnedTimeSec` into the plugin closure + redraw —
	// avoids rebuilding the chart on every pin move.
	$effect(() => {
		pluginPinnedT = pinnedTimeSec ?? null;
		chart?.redraw();
	});
	$effect(() => {
		pluginStopMarkT = stopMarkSec ?? null;
		chart?.redraw();
	});

	const behindLines = $derived.by(() => {
		const points = behind?.points ?? [];
		if (points.length === 0) return [];
		const line = (id: (typeof pluginBehind)[number][0], of: (p: BehindPoint) => number | null): (typeof pluginBehind)[number] => [id, points.map((p) => [p.tMs / 1000, of(p)])];
		return [
			showPressure && line('pressure', (p) => p.pressure),
			showFlow && line('flow', (p) => p.flow),
			showWeight && line('weight', (p) => (p.weight == null ? null : p.weight / 10))
		].filter((l) => l !== false);
	});
	$effect(() => {
		pluginBehind = behindLines;
		chart?.redraw();
	});

	/**
	 * The plotted column data — re-derives whenever the buffered series or any
	 * telemetry-display setting (`showFlow`,
	 * `smoothPressure`) changes. Kept as a `$derived` so the `setData` effect
	 * below depends only on this value, never on the chart-creation path.
	 */
	const data = $derived(toData(series));

	// Push new telemetry into the existing chart instance. `setData` re-runs the
	// y `range` callback (y auto-grows with the data). The x-window is owned by the
	// tween: each new 10 s step eases in over 300 ms via `tweenXMax()`.
	$effect(() => {
		chart?.setData(data);
		const lastSec = series.length ? series[series.length - 1].elapsed / 1000 : 0;
		const behindSec = (behind?.points.at(-1)?.tMs ?? 0) / 1000;
		const target = Math.max(10, Math.ceil(Math.max(lastSec, behindSec) / 10) * 10);
		if (target !== xMaxTarget) {
			xMaxTarget = target;
			tweenXMax();
		}
	});

	// Cancel any in-flight x-window tween when the chart unmounts.
	$effect(() => () => {
		if (xMaxRaf != null) cancelAnimationFrame(xMaxRaf);
	});

	// Repaint on theme flip. Axis/grid colours are baked into `buildOpts` at
	// creation, so a `redraw()` alone won't refresh them — rebuild the instance
	// in place against the new tokens. `series` etc. are read untracked so this
	// effect depends only on `theme.current`.
	$effect(() => {
		theme.current;
		untrack(() => {
			const el = plotEl;
			if (!el || !chart) return;
			const w = Math.max(1, el.clientWidth);
			const h = Math.max(1, el.clientHeight);
			chart.destroy();
			chart = new uPlot(buildOpts(w, h), data, el);
		});
	});
</script>

<div
	class="livechart"
	bind:this={plotEl}
	role="img"
	aria-label={liveChartSummary(series)}
></div>

<style>
	.livechart {
		width: 100%;
		height: 100%;
	}
	/* uPlot injects its own canvas; keep it from overflowing the panel. */
	.livechart :global(.u-wrap) {
		margin: 0 auto;
	}
</style>
