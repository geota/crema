package coffee.crema.ui

/**
 * One relayed control as a secondary puts it on the wire. [fixture] names the
 * golden wire file `core/de1-relay-app/tests/golden/v4/control/<fixture>.json`, which holds
 * `Frame.Control(id = 1, method, args)` as encoded; [send] is the
 * [MainViewModel] call that produces it on a secondary, or null for a form
 * only older builds send, which a primary must still accept, or one whose
 * call needs stored data (a shot's text grind, pinned by its own test).
 *
 * The list is the characterisation of every method in
 * [coffee.crema.machine.MachineCommandCodec.METHODS] (every machine state the
 * UI requests, and both shapes where an argument is optional), shared by the
 * codec test ([ControlVerbGoldenTest]), the secondary's sender test
 * ([RelayedVerbSecondaryWireTest]) and the primary's dispatcher test
 * ([RelayedVerbPrimaryDispatchTest]).
 */
internal data class RelayedVerbSample(
    val fixture: String,
    val method: String,
    val args: String,
    val send: ((MainViewModel) -> Unit)?,
)

/** The tapped time a start's fixture carries (X61). */
internal const val TAPPED_SAMPLE_MS = 123_456L

/** [args] of [method] with a start's tapped time, a remote's reading of the
 *  hub's clock, as [TAPPED_SAMPLE_MS], and the time it replaced (null for
 *  anything that isn't a start). */
internal fun withSampleTap(method: String, args: String): Pair<String, Long?> = when {
    method == "startShot" -> TAPPED_SAMPLE_MS.toString() to args.toLongOrNull()
    method == "machineState" && args.substringBefore(',') in setOf("STEAM", "HOT_WATER") && ',' in args ->
        "${args.substringBefore(',')},$TAPPED_SAMPLE_MS" to args.substringAfter(',').toLongOrNull()
    else -> args to null
}

/** A built-in profile (core/de1-domain/profiles/builtin.json), so the primary
 *  can actually select it. */
internal const val SAMPLE_PROFILE_ID = "019e5fb5-63b5-7333-a2ac-34b9f4f0e604"

/** A grinder the primary owns (its library has it), so it can select it;
 *  the secondary owns a record of the same name. */
internal const val SAMPLE_CONTAINER_ID = "container:0190a1b2-0000-7000-8000-000000000001"
internal const val SAMPLE_GRINDER_ID = "grinder:niche-zero"
internal const val SAMPLE_GRINDER_NAME = "Niche Zero"

internal val RELAYED_VERB_SAMPLES: List<RelayedVerbSample> = listOf(
    // Machine control (MachineCommand.Control): forwarded, nothing applied locally.
    RelayedVerbSample("machineState.SLEEP", "machineState", "SLEEP") { it.sleep() },
    // Sent only while the machine sleeps: its own test.
    RelayedVerbSample("wake", "wake", "", send = null),
    RelayedVerbSample("machineState.IDLE", "machineState", "IDLE") { it.stopShot() },
    // X61: a start says when it was tapped, on the hub's clock. A remote's
    // own reading stands in for 123456 ([TAPPED_SAMPLE_MS]).
    RelayedVerbSample("machineState.STEAM", "machineState", "STEAM,$TAPPED_SAMPLE_MS") { it.steam() },
    RelayedVerbSample("machineState.HOT_WATER", "machineState", "HOT_WATER,$TAPPED_SAMPLE_MS") { it.hotWater() },
    RelayedVerbSample("machineState.FLUSH", "machineState", "FLUSH") { it.flush() },
    RelayedVerbSample("machineState.STEAM_RINSE", "machineState", "STEAM_RINSE") { it.startSteamRinse() },
    RelayedVerbSample("machineState.DESCALE", "machineState", "DESCALE") { it.startDescale() },
    RelayedVerbSample("machineState.CLEAN", "machineState", "CLEAN") { it.startClean() },
    RelayedVerbSample("startShot", "startShot", "$TAPPED_SAMPLE_MS") { it.startShot() },
    RelayedVerbSample("cancelMaintenance", "cancelMaintenance", "") { it.cancelMaintenance() },
    RelayedVerbSample("tareScale", "tareScale", "") { it.tareScale() },
    // #667: the hub's dose scale, tared from a remote.
    RelayedVerbSample("tareDoseScale", "tareDoseScale", "") { it.tareDoseScale() },
    // #677: the container on one of the hub's scales, or none.
    RelayedVerbSample("pickContainer", "pickContainer", "cup,$SAMPLE_CONTAINER_ID") { it.pickContainer(coffee.crema.core.ScaleRole.Cup, SAMPLE_CONTAINER_ID) },
    RelayedVerbSample("pickContainer.dose", "pickContainer", "dose,$SAMPLE_CONTAINER_ID") { it.pickContainer(coffee.crema.core.ScaleRole.Dose, SAMPLE_CONTAINER_ID) },
    RelayedVerbSample("pickContainer.none", "pickContainer", "cup,") { it.pickContainer(coffee.crema.core.ScaleRole.Cup, null) },
    // Session config (MachineCommand.Config): applied locally, reverted on refusal.
    RelayedVerbSample("setActiveProfile", "setActiveProfile", SAMPLE_PROFILE_ID) { it.setActiveProfile(SAMPLE_PROFILE_ID) },
    // #859: one of the hub's recipes. No screen sends it yet: the remote's
    // picker comes with the shell half.
    RelayedVerbSample("setActiveRecipe", "setActiveRecipe", "recipe:0190a1b2-0000-7000-8000-000000000001", send = null),
    // #860: taps on the hub's recipe run. No screen sends one yet.
    *listOf("next", "skip", "back", "redo", "done", "start", "startMachine", "edit").map {
        RelayedVerbSample("recipeStep.$it", "recipeStep", "run:0190a1b2-0000-7000-8000-000000000001,s_k3x9q2ab,$it,123456", send = null)
    }.toTypedArray(),
    RelayedVerbSample("endRecipe", "endRecipe", "run:0190a1b2-0000-7000-8000-000000000001,s_k3x9q2ab,123456", send = null),
    // #1207: the hub's Steam step for this cup.
    *listOf("milk" to "150g", "time" to "25s", "reset" to "reset").map { (name, value) ->
        RelayedVerbSample("setSteamStep.$name", "setSteamStep", "run:0190a1b2-0000-7000-8000-000000000001,s_k3x9q2ab,$value,123456", send = null)
    }.toTypedArray(),
    // #1215: the hand brew's dose of the hub's run.
    *listOf("dose" to "205", "keep" to "200keep", "scale" to "200scale", "reset" to "reset").map { (name, value) ->
        RelayedVerbSample("setBrewDose.$name", "setBrewDose", "run:0190a1b2-0000-7000-8000-000000000001,s_k3x9q2ab,$value,123456", send = null)
    }.toTypedArray(),
    // #1494: the shot of the hub's run, for this cup.
    *listOf("dose" to "dose:205", "doseReset" to "dose:reset", "yield" to "yield:400", "ratio" to "ratio:225", "keep" to "keep", "scale" to "scale", "reset" to "reset").map { (name, value) ->
        RelayedVerbSample("setShotStep.$name", "setShotStep", "run:0190a1b2-0000-7000-8000-000000000001,s_k3x9q2ab,$value,123456", send = null)
    }.toTypedArray(),
    RelayedVerbSample("setActiveBean", "setActiveBean", "bean-1") { it.setActiveBean("bean-1") },
    RelayedVerbSample("setActiveBean.none", "setActiveBean", "") { it.setActiveBean(null) },
    // #488: the grinder pick, relayed like the bag pick.
    // With the picked record's name, so the hub checks it is its same grinder (follow-up 19).
    RelayedVerbSample("setActiveGrinder", "setActiveGrinder", "$SAMPLE_GRINDER_ID\n$SAMPLE_GRINDER_NAME") { it.setActiveGrinder(SAMPLE_GRINDER_ID) },
    RelayedVerbSample("setActiveGrinder.none", "setActiveGrinder", "") { it.setActiveGrinder(null) },
    // #488 (review F8): Quick Controls' Save, which the hub runs on its own bag and profile.
    RelayedVerbSample("quickSave", "quickSave", "") { it.quickSave() },
    RelayedVerbSample("quickSave.profile", "quickSave", "profile") { it.quickSave(toProfile = true) },
    RelayedVerbSample("quickSave.copy", "quickSave", "copy:Blooming 2") { it.quickSave("Blooming 2") },
    RelayedVerbSample("quickSave.recipe", "quickSave", "recipe:V60 20 g") { it.quickSave("V60 20 g", toProfile = false) },
    RelayedVerbSample("quickSave.asNew", "quickSave", "new:Blooming 2") { it.quickSave("Blooming 2", asNew = true) },
    RelayedVerbSample("setStopOnWeight", "setStopOnWeight", "true") { it.setStopOnWeight(true) },
    RelayedVerbSample("setAutoTare", "setAutoTare", "false") { it.setAutoTare(false) },
    RelayedVerbSample("setQcGrind", "setQcGrind", "14.5") { it.setQcGrind(14.5f) },
    // #488 round 2: a text grind, as text end to end. A remote sends it from
    // "Start from this shot", which needs a stored shot: RemoteBagGrindTest.
    RelayedVerbSample("setQcGrind.text", "setQcGrind", "2.1.3", send = null),
    // This cup (#663): a remote relays only the values it changed, as the
    // core's `CupChanges`, and its ↺ as a clear (#751 review). Several values
    // at once come from "Start from this shot", which needs a stored shot.
    RelayedVerbSample("adjustCup.grams", "adjustCup", """{"dose":18.0,"yield":36.0,"brewTemp":93.0,"preinf":8.0}""", send = null),
    RelayedVerbSample("adjustCup.noPreinf", "adjustCup", """{"dose":18.0,"yield":36.0,"brewTemp":93.0}""", send = null),
    RelayedVerbSample("adjustCup.ratio", "adjustCup", """{"ratio":2.5}""") { it.setCupValue(coffee.crema.core.CupField.Ratio, 2.5) },
    RelayedVerbSample("adjustCup.doseOnly", "adjustCup", """{"dose":18.5}""") { it.setCupValue(coffee.crema.core.CupField.Dose, 18.5) },
    RelayedVerbSample("resetCup", "resetCup", "") { it.resetCup() },
    RelayedVerbSample("resetCup.yield", "resetCup", "yield") { it.setCupValue(coffee.crema.core.CupField.Yield, null) },
)
