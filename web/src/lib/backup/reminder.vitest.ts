/**
 * #487 part 2: when the backup reminder is due is the core's
 * `backup_reminder_due` (#619). Every vector in the shared file
 * (core/de1-domain/tests/fixtures/conformance/backup_reminder_due.json) goes
 * through the adapter the storage strip reads; the store keeps a dismissal
 * and follows backups in this tab and others.
 */
import { beforeEach, describe, expect, it } from 'vitest';
import { flushSync } from 'svelte';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import type { BackupReminderInput } from '#lib/core/crema-core.js';
import {
	BACKUP_REMINDER_DISMISSED_KEY,
	BackupReminder,
	backupReminderDue,
	backupReminderMessage
} from './reminder.svelte';
import { LAST_BACKUP_KEY, lastBackupAt, noteBackupMade } from './last-backup';

const DAY = 24 * 60 * 60_000;
const NOW = Date.UTC(2026, 10, 23, 12);
const shots = (newestDaysAgo: number, oldestDaysAgo = newestDaysAgo) => ({
	newest: NOW - newestDaysAgo * DAY,
	oldest: NOW - oldestDaysAgo * DAY
});

const VECTORS = (
	JSON.parse(
		readFileSync(
			resolve(process.cwd(), '../core/de1-domain/tests/fixtures/conformance/backup_reminder_due.json'),
			'utf8'
		)
	) as { cases: { name: string; input: BackupReminderInput; expected: boolean }[] }
).cases;

describe('backupReminderDue', () => {
	it('answers every vector as the core does', () => {
		expect(VECTORS.length).toBeGreaterThan(0);
		for (const v of VECTORS) expect(backupReminderDue(v.input), v.name).toBe(v.expected);
	});

	it('shows nothing when the core refuses the input', () => {
		expect(backupReminderDue({} as BackupReminderInput)).toBe(false);
	});
});

describe('the line', () => {
	it('says how long since the backup, or that there is none', () => {
		expect(backupReminderMessage(NOW - 15.5 * DAY, NOW)).toBe(
			'Your last backup was 15 days ago, and there are new shots since. They’re kept only in this browser until you back up.'
		);
		expect(backupReminderMessage(null, NOW)).toContain('Your shots aren’t backed up yet.');
	});
});

describe('BackupReminder', () => {
	beforeEach(() => localStorage.clear());

	it('a dismissal is kept, and read back by the next load', () => {
		const r = new BackupReminder(() => NOW);
		expect(r.dueFor(shots(1, 30))).toBe(true);
		r.dismiss();
		expect(r.dueFor(shots(1, 30))).toBe(false);
		expect(JSON.parse(localStorage.getItem(BACKUP_REMINDER_DISMISSED_KEY)!)).toBe(NOW);
		expect(new BackupReminder(() => NOW).dismissedAt).toBe(NOW);
	});

	it('a backup made in this tab ends it at once', () => {
		const r = new BackupReminder(() => NOW);
		const stop = r.start();
		try {
			expect(r.dueFor(shots(1, 30))).toBe(true);
			noteBackupMade(NOW);
			flushSync();
			expect(r.last).toBe(NOW);
			expect(lastBackupAt()).toBe(NOW);
			expect(r.dueFor(shots(1, 30))).toBe(false);
		} finally {
			stop();
		}
	});

	it('a backup made in another tab ends it too', () => {
		const r = new BackupReminder(() => NOW);
		const stop = r.start();
		try {
			localStorage.setItem(LAST_BACKUP_KEY, JSON.stringify(NOW));
			window.dispatchEvent(new StorageEvent('storage', { key: LAST_BACKUP_KEY, newValue: localStorage.getItem(LAST_BACKUP_KEY) }));
			expect(r.last).toBe(NOW);
			expect(r.dueFor(shots(1, 30))).toBe(false);
		} finally {
			stop();
		}
	});
});
