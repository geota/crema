/**
 * The Forget dialog (#618) and the "Require scale to start" recovery (#637)
 * come from the core on web, as on Android; the shared conformance vectors
 * pin the words, these the web wiring.
 */
import { beforeAll, describe, expect, it } from 'vitest';
import { initTestWasm } from '#lib/testing/test-init.js';
import { ForgetKind, ScaleRecovery } from '#lib/core/crema-core.js';
import { forgetDeviceText, scaleRequiredNotice } from './device-copy';

beforeAll(async () => {
	await initTestWasm();
});

describe('device copy from the core', () => {
	it('names the device in the Forget dialog', () => {
		expect(forgetDeviceText(ForgetKind.De1)).toMatchObject({ title: 'Forget this DE1?', confirmLabel: 'Forget DE1' });
		expect(forgetDeviceText(ForgetKind.Scale).title).toBe('Forget this scale?');
	});

	it('reconnects a remembered scale it can, else offers Connect', () => {
		expect(scaleRequiredNotice(true).recovery).toBe(ScaleRecovery.ReconnectRemembered);
		expect(scaleRequiredNotice(false).recovery).toBe(ScaleRecovery.OfferConnect);
	});
});
