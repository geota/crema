/**
 * The core's `Command::Stop` reaches the DE1: Idle (`0x02`) on the
 * requested-state characteristic, ahead of the queue when the transport can,
 * and nothing once a `CancelStop` made the guard refuse.
 */

import { beforeAll, describe, expect, it, vi } from 'vitest';
import type { CremaCore } from '#lib/core/index.js';
import { MachineState, WriteTarget } from '#lib/core/crema-core.js';
import { initTestWasm } from '#lib/testing/test-init.js';
import { de1WriteTargetUuid } from '#lib/wasm/de1_wasm.js';
import { De1Manager, STOP_BYTE } from './de1';
import type { De1Transport } from './de1-transport';

type Written = { uuid: string; data: number[]; urgent: boolean };

function manager(device: object): De1Manager {
	const m = new De1Manager({} as CremaCore, {
		onCoreOutput: () => undefined,
		onStatus: () => undefined,
		onState: () => undefined,
		onDiagnostics: () => undefined
	});
	(m as unknown as { device: unknown }).device = device;
	return m;
}

beforeAll(async () => {
	await initTestWasm();
});

describe('De1Manager.writeStop', () => {
	it("writes the byte the core's own Idle request carries", async () => {
		const { loadCore } = await import('#lib/core/index.js');
		const core = await loadCore();
		core.reset();
		// To a sleeping machine the core's Idle is a wake, a plain write of its Idle byte.
		await core.onNotification('De1State', new Uint8Array([0, 0]), performance.now());
		const out = await core.requestMachineState(MachineState.Idle);
		const idle = out.commands.find(
			(c) => c.type === 'WriteCharacteristic' && c.content.target === WriteTarget.De1RequestedState
		);
		expect(idle?.type === 'WriteCharacteristic' && idle.content.data).toEqual([STOP_BYTE]);
	});

	it('writes Idle to the requested-state characteristic on the urgent lane', async () => {
		const written: Written[] = [];
		const m = manager({
			write: async () => undefined,
			writeUrgent: async (_s: string, uuid: string, data: Uint8Array, guard: () => boolean) => {
				if (!guard()) return false;
				written.push({ uuid, data: [...data], urgent: true });
				return true;
			}
		});
		await expect(m.writeStop(() => true)).resolves.toBe(true);
		expect(written).toEqual([
			{ uuid: de1WriteTargetUuid(WriteTarget.De1RequestedState), data: [STOP_BYTE], urgent: true }
		]);
	});

	it("gives the core the DE1's acknowledgement, on the same link only (#864)", async () => {
		const stopWritten = vi.fn(async () => ({ events: [], commands: [] }));
		const m = manager({
			write: async () => undefined,
			writeUrgent: async (...[, , , , acknowledged]: Parameters<NonNullable<De1Transport['writeUrgent']>>) => {
				acknowledged?.(1234);
				return true;
			}
		});
		(m as unknown as { core: unknown }).core = { stopWritten };
		await m.writeStop(() => true);
		expect(stopWritten).toHaveBeenCalledExactlyOnceWith(1234);
		const late = manager({
			write: async () => undefined,
			writeUrgent: async (...[, , , , acknowledged]: Parameters<NonNullable<De1Transport['writeUrgent']>>) => {
				(late as unknown as { device: unknown }).device = {};
				acknowledged?.(1234);
				return true;
			}
		});
		(late as unknown as { core: unknown }).core = { stopWritten };
		await late.writeStop(() => true);
		expect(stopWritten).toHaveBeenCalledTimes(1);
	});

	it('writes nothing once the guard refuses', async () => {
		const written: Written[] = [];
		const m = manager({
			write: async () => undefined,
			writeUrgent: async (_s: string, uuid: string, data: Uint8Array, guard: () => boolean) => {
				if (!guard()) return false;
				written.push({ uuid, data: [...data], urgent: true });
				return true;
			}
		});
		await expect(m.writeStop(() => false)).resolves.toBe(false);
		expect(written).toEqual([]);
	});

	it('still stops through a transport with no urgent lane', async () => {
		const written: Written[] = [];
		const m = manager({
			write: async (_s: string, uuid: string, data: Uint8Array) => {
				written.push({ uuid, data: [...data], urgent: false });
			}
		});
		await expect(m.writeStop(() => true)).resolves.toBe(true);
		expect(written.map((w) => w.data)).toEqual([[STOP_BYTE]]);
	});
});
