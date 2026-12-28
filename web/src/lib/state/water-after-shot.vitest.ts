/** Which DE1 the words say starts hot water right after a shot: the core's rule, over the registers read. */

import { beforeAll, expect, test } from 'vitest';
import { MmrRegister } from '#lib/core/index.js';
import { initTestWasm } from '#lib/testing/test-init.js';
import { MachineReadout } from './machine-readout.svelte';
import type { CremaUiState } from './ui-state.svelte';

beforeAll(initTestWasm);

const starts = (ghc?: number, firmware?: number, model = 1) =>
	new MachineReadout({
		current: { de1MachineInfo: { [MmrRegister.GhcInfo]: ghc, [MmrRegister.FirmwareVersion]: firmware, [MmrRegister.MachineModel]: model } }
	} as unknown as CremaUiState).waterStartsAfterShot;

test('a group head on 1359 or newer, and nothing else', () => {
	expect([1333, 1358, 1359, 1360, 1363].map((build) => starts(3, build))).toEqual([false, false, true, true, false]);
	// No group head controller, a Bengle, and nothing read yet.
	expect([starts(0, 1359), starts(3, 1359, 128), starts(), starts(3)]).toEqual([false, false, false, false]);
});
