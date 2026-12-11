/**
 * A step kind's tile icon in the one editor (designs/recipes `K.STEP`): the
 * machine kinds and the hand kinds, and a question mark for a step from a
 * newer Crema.
 */
import type { Component } from 'svelte';
import ArrowLineDownIcon from 'phosphor-svelte/lib/ArrowLineDownIcon';
import ArrowsClockwiseIcon from 'phosphor-svelte/lib/ArrowsClockwiseIcon';
import CoffeeIcon from 'phosphor-svelte/lib/CoffeeIcon';
import CookingPotIcon from 'phosphor-svelte/lib/CookingPotIcon';
import DropIcon from 'phosphor-svelte/lib/DropIcon';
import FunnelIcon from 'phosphor-svelte/lib/FunnelIcon';
import HourglassIcon from 'phosphor-svelte/lib/HourglassIcon';
import InfoIcon from 'phosphor-svelte/lib/InfoIcon';
import PlantIcon from 'phosphor-svelte/lib/PlantIcon';
import PlusIcon from 'phosphor-svelte/lib/PlusIcon';
import QuestionIcon from 'phosphor-svelte/lib/QuestionIcon';
import WindIcon from 'phosphor-svelte/lib/WindIcon';
import { StepKindName } from '#lib/core/crema-core.js';

const ICONS: Record<StepKindName, Component> = {
	[StepKindName.Shot]: CoffeeIcon,
	[StepKindName.Steam]: WindIcon,
	[StepKindName.Water]: DropIcon,
	[StepKindName.Bloom]: PlantIcon,
	[StepKindName.Pour]: DropIcon,
	[StepKindName.Add]: PlusIcon,
	[StepKindName.Wait]: HourglassIcon,
	[StepKindName.Steep]: CookingPotIcon,
	[StepKindName.Stir]: ArrowsClockwiseIcon,
	[StepKindName.Press]: ArrowLineDownIcon,
	[StepKindName.Drawdown]: FunnelIcon,
	[StepKindName.Instruction]: InfoIcon
};

/** The icon for `kind`; absent = a step from a newer Crema. */
export function stepIcon(kind: StepKindName | undefined): Component {
	return kind ? ICONS[kind] : QuestionIcon;
}
