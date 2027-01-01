import { StepTint } from '#lib/core/crema-core.js';

/** The colour of what ended a step: its line's on the chart, or the text's own. */
export function stepTint(tint: StepTint): string | undefined {
	switch (tint) {
		case StepTint.Pressure:
			return 'var(--tel-pressure)';
		case StepTint.Flow:
			return 'var(--tel-flow)';
		case StepTint.Weight:
			return 'var(--tel-weight)';
		case StepTint.Plain:
			return undefined;
	}
}
