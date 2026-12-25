/** The words of a recipe's Steam step (#856), as drawn and shared with Android. */
import { describe, expect, it } from 'vitest';
import { SteamNotSet, SteamTimeSource, type SteamStepTime, type SteamStepView } from '#lib/core/crema-core.js';
import { cupSteamLine, stepCard, stepEditLine, stepReason, type StepCardFacts, type SteamStepDetail } from './copy.js';

const oat = { milkG: 130, milk: 'oat', milkFinishC: 55 } as SteamStepDetail;
const forTime = { steamS: 12, milkFinishC: 60 } as SteamStepDetail;
const time = (source: SteamTimeSource, over: Partial<SteamStepTime> = {}): SteamStepTime => ({ seconds: 28, source, finishC: 55, ...over });
const step = (t: SteamStepTime, over: Partial<SteamStepView> = {}): SteamStepView => ({ stepId: 's', milkG: 128, onDe1: true, time: t, ...over });
const facts = (over: Partial<StepCardFacts> = {}): StepCardFacts => ({ jug: 'Small jug', scale: true, fromMilk: true, heater: null, flowMlS: 1.2, weight: 'g', temp: 'C', ...over });
const { Weighed, Planned, Typed, Step, Machine } = SteamTimeSource;

describe('the runner’s card', () => {
	const none = { milkG: undefined };
	it.each([
		['pouring', step(time(Planned), none), oat, facts(), 'weigh', 'Add 130 g milk', 'Small jug'],
		['a cold heater', step(time(Planned), none), oat, facts({ heater: { c: 136, targetC: 148 } }), 'weigh', 'Add 130 g milk', 'Small jug · steam heater at 136 of 148 °C'],
		['weighed', step(time(Weighed)), oat, facts(), 'set', 'Steam set · 28 s', '128 g milk in Small jug'],
		['not on the DE1 yet', step(time(Weighed), { onDe1: false }), oat, facts(), 'time', 'Steam for 28 s', '128 g milk in Small jug'],
		['over 120 s', step(time(Weighed, { seconds: 120, neededS: 125 }), { milkG: 520 }), oat, facts(), 'set', 'Steam set · 120 s', '520 g milk needs 125 s. 120 s is the most.'],
		['no scale', step(time(Planned), none), oat, facts({ scale: false }), 'set', 'Steam set · 28 s', 'No scale, so it’s set for the recipe’s 130 g milk.'],
		['steam from milk off', step(time(Planned), none), oat, facts({ fromMilk: false }), 'set', 'Steam set · 28 s', 'Steam from milk weight is off, so it’s set for the recipe’s 130 g milk.'],
		['no scale, not on the DE1 yet', step(time(Planned), { ...none, onDe1: false }), oat, facts({ scale: false }), 'time', 'Steam for 28 s', 'No scale, so this is for the recipe’s 130 g milk.'],
		['from milk off, not on the DE1 yet', step(time(Planned), { ...none, onDe1: false }), oat, facts({ fromMilk: false }), 'time', 'Steam for 28 s', 'Steam from milk weight is off, so this is for the recipe’s 130 g milk.'],
		['too little', step(time(Machine, { notSet: SteamNotSet.TooLittle }), { milkG: 30 }), oat, facts(), 'notSet', 'Steam time not set', '30 g milk is too little. It stops at 28 s, the machine’s time.'],
		['over the jug', step(time(Step, { notSet: SteamNotSet.OverCapacity }), { milkG: 400 }), oat, facts(), 'notSet', 'Steam time not set', '400 g is more than Small jug holds. It stops at 28 s, this recipe’s time.'],
		['steam off', step(time(Machine, { notSet: SteamNotSet.SteamOff }), none), oat, facts(), 'notSet', 'Steam time not set', 'Steam is off.'],
		['other milk set', step(time(Planned), { ...none, setMilkG: 150 }), oat, facts(), 'weigh', 'Add 150 g milk', 'Small jug'],
		['other milk set, no scale', step(time(Planned), { ...none, setMilkG: 150 }), oat, facts({ scale: false }), 'set', 'Steam set · 28 s', 'No scale, so it’s set for this cup’s 150 g milk.'],
		['a time set', step(time(Typed, { seconds: 25 }), { ...none, setS: 25 }), oat, facts(), 'time', 'Steam for 25 s', 'Set for this cup.'],
		['for a time', step(time(Step, { seconds: 12 }), none), forTime, facts(), 'time', 'Steam for 12 s', 'The recipe’s time.']
	] as const)('%s', (_, s, d, f, kind, title, sub) => {
		expect(stepCard(s, d, f)).toMatchObject({ kind, title, sub });
	});

	it('asks for the wand only once the milk is in, and for a calibration when that is missing', () => {
		expect(stepCard(step(time(Weighed)), oat, facts()).ready).toBe(true);
		expect(stepCard(step(time(Machine, { notSet: SteamNotSet.TooLittle })), oat, facts()).ready).toBe(false);
		expect(stepCard(step(time(Machine, { notSet: SteamNotSet.NotCalibrated })), oat, facts())).toMatchObject({ ready: true, calibrate: true });
	});
});

describe('the Steam card’s line for this cup', () => {
	const none = { milkG: undefined };
	const plain = { milkFinishC: 60 } as SteamStepDetail;
	it.each([
		['the recipe’s milk', step(time(Planned), none), oat, 'Flat white’s 130 g milk · 28 s', null],
		['milk weighed', step(time(Weighed)), oat, '128 g milk · 28 s', null],
		['other milk', step(time(Planned), { ...none, setMilkG: 150 }), oat, '150 g milk for this cup · Flat white’s 130 g milk', 'Flat white’s 130 g milk'],
		['a time on a step by milk', step(time(Typed), { ...none, setS: 25 }), oat, '25 s for this cup · Flat white’s 130 g milk', 'Flat white’s 130 g milk'],
		['the recipe’s time', step(time(Step, { seconds: 12 }), none), forTime, 'Flat white’s 12 s', null],
		['another time', step(time(Typed), { ...none, setS: 25 }), forTime, '25 s for this cup · Flat white’s 12 s', 'Flat white’s 12 s'],
		['the machine’s time', step(time(Machine), none), plain, 'The machine’s time · 28 s', null]
	] as const)('%s', (_, s, d, text, backTo) => {
		expect(cupSteamLine(s, d, 'Flat white', 'g')).toEqual({ text, backTo });
	});
});

describe('the editor', () => {
	it('says where a step’s time comes from', () => {
		expect(stepEditLine(oat, time(Planned), 'Small jug', 'C')).toBe('Oat · Small jug · ≈ 28 s from your calibration');
		expect(stepEditLine(oat, time(Machine, { seconds: 12 }), null, 'C')).toBe('Oat · 12 s, the machine’s');
		expect(stepEditLine({ ...oat, finishC: 58, steamTempC: 150 }, null, null, 'C')).toBe('Oat · finish ≈ 58 °C · heater 150 °C');
	});

	it('says why the milk sets no time', () => {
		const why = (t: Partial<SteamStepTime>) => stepReason(oat, time(Machine, t), null, 1.2, 'g')?.text;
		expect(why({})).toBeUndefined();
		expect(why({ notSet: SteamNotSet.NotCalibrated })).toBe('Not calibrated, so the milk can’t set the time yet. It steams for this time instead.');
		expect(why({ notSet: SteamNotSet.FlowNotCalibrated })).toBe('1.2 ml/s isn’t calibrated. It steams for this time instead.');
		expect(why({ neededS: 125 })).toBe('130 g milk needs 125 s. 120 s is the most.');
	});
});
