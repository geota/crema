/**
 * `#lib/mqtt/commands.js` — a command from the hub, after the core's
 * `parse_mqtt_command` let it through (#828): power, through the core's
 * one-way headless wake or sleep (`WakeIfAsleep`, `SleepIfIdle`), which
 * checks the DE1 again when it writes. Never the power button's request,
 * whose Idle is Stop's write and would end a shot started since the parse
 * (#1294).
 *
 * Profile picks aren't offered (`MqttSettings.profilePicks` is off): an
 * upload can be deferred or retried after commands go off, so they wait for
 * a core pick that carries its authority to the write.
 *
 * Each answers `null` when the command ran, or why it was refused.
 */
import type { MqttCommand } from '#lib/core/crema-core.js';

/** Refused where picks aren't offered; the core refuses them first. */
export const NO_PICKS = 'Crema doesn’t take profile picks from a hub';

/** What running a command needs from the app. */
export interface CommandTarget {
	/**
	 * The one-way wake (`true`) or sleep: `null` once written, or why not.
	 * `authorized` is checked again just before the write.
	 */
	hubPower(wake: boolean, authorized: () => boolean): Promise<string | null>;
}

/** Run `command`: `null` when it ran, or why it was refused. */
export async function runHubCommand(command: MqttCommand, target: CommandTarget, authorized: () => boolean): Promise<string | null> {
	try {
		switch (command.type) {
			case 'WakeIfAsleep':
				return await target.hubPower(true, authorized);
			case 'SleepIfIdle':
				return await target.hubPower(false, authorized);
			case 'SelectProfile':
				return NO_PICKS;
		}
	} catch {
		return "Couldn't reach the DE1";
	}
}
