/**
 * DE1 `ReadFromMMR` replies for tests that drive a real core: the register's
 * 24-bit address at bytes 1..4, the little-endian value at 4..8.
 */

/** A reply carrying `value` for the register at `address` (e.g. `0x80381c`). */
export function mmrReply(address: number, value: number): Uint8Array {
	const packet = new Uint8Array(20);
	packet.set([(address >> 16) & 0xff, (address >> 8) & 0xff, address & 0xff], 1);
	new DataView(packet.buffer).setUint32(4, value >>> 0, true);
	return packet;
}

/** The `GhcInfo` register's address (MMR `0x80381C`). */
export const GHC_INFO = 0x80381c;

/**
 * `GhcInfo` read as `value` — 0 (no GHC) for a machine that takes app starts
 * (the core's start policy, #653), 3 for one that starts only from its group
 * head.
 */
export function ghcInfoReply(value: number): Uint8Array {
	return mmrReply(GHC_INFO, value);
}
