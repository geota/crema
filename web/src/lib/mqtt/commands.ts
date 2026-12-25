/**
 * `#lib/mqtt/commands.js` — a command from the hub, after the core's
 * `parse_mqtt_command` let it through (#828): power, through the core's
 * one-way headless wake or sleep (`WakeIfAsleep`, `SleepIfIdle`), which
 * checks the DE1 again when it writes. Never the power button's request,
 * whose Idle is Stop's write and would end a shot started since the parse
 * (#1294).
 *
 * A profile pick needs its authority when it is made, as the core allows it
 * (`commit_pick`). It then stands, also when commands go off before its
 * upload (X69). It starts and arms nothing. A recipe pick arms the recipe,
 * in the turn its authority is asked, and starts nothing either (M5).
 *
 * Each answers `null` when the command ran, or why it was refused.
 */
import type { MqttCommand } from '#lib/core/crema-core.js';
import { mqttLink } from './link-constants.js';

/** What running a command needs from the app. */
export interface CommandTarget {
	/**
	 * The one-way wake (`true`) or sleep: `null` once written, or why not.
	 * `authorized` is checked again just before the write.
	 */
	hubPower(wake: boolean, authorized: () => boolean): Promise<string | null>;
	/** Pick this pinned profile on Brew: `null` once it is picked, or why not. */
	pickProfile(id: string): string | null;
	/**
	 * Arm this pinned recipe and show it on Brew: `null` once armed, or why
	 * not. `refusal` is asked in the turn of the arm.
	 */
	armRecipe(id: string, refusal: () => string | null): Promise<string | null>;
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
				// Asked and made in one turn: nothing waits between the two.
				return authorized() ? target.pickProfile(command.content.id) : mqttLink().commandsOff;
			case 'ArmRecipe':
				return await target.armRecipe(command.content.id, () => (authorized() ? null : mqttLink().commandsOff));
		}
	} catch {
		return "Couldn't reach the DE1";
	}
}
