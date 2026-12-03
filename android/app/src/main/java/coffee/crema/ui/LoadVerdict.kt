package coffee.crema.ui

import coffee.crema.core.BrewPickLockInput
import coffee.crema.core.ProfileLoadInput
import coffee.crema.core.ProfileLoadVerdict
import coffee.crema.core.SaveLoadInput
import coffee.crema.core.SaveLoadPlan
import coffee.crema.core.SaveOrigin

/*
 * Whether an action loads a profile (#607): the core's `profile_load_verdict`
 * and `save_load_plan`, so no Android entry point picks its own default.
 * The lock's facts are required ([brewPickLockInput]); a failed core call
 * fails closed: no load.
 */

/** The refusal when the core call itself fails (never expected: the input is this app's own types). */
private const val LOAD_UNAVAILABLE = "Can’t load a profile right now"

/** Whether an explicit profile load (Profiles "Load", "Load profile only", "Load now") goes ahead under [lock]. */
fun profileLoadVerdict(lock: BrewPickLockInput): ProfileLoadVerdict = runCatching {
    coreJson.decodeFromString(
        ProfileLoadVerdict.serializer(),
        coffee.crema.core.profileLoadVerdictJson(coreJson.encodeToString(ProfileLoadInput.serializer(), ProfileLoadInput(lock))),
    )
}.getOrElse { ProfileLoadVerdict(load = false, message = LOAD_UNAVAILABLE) }

/** Whether a save from [origin] loads what it saved, under [lock]. */
fun saveLoadPlan(origin: SaveOrigin, lock: BrewPickLockInput): SaveLoadPlan = runCatching {
    coreJson.decodeFromString(
        SaveLoadPlan.serializer(),
        coffee.crema.core.saveLoadPlanJson(coreJson.encodeToString(SaveLoadInput.serializer(), SaveLoadInput(origin, lock))),
    )
}.getOrElse { SaveLoadPlan(load = false, offerLoadNow = true) }

/** [profileLoadVerdict] for the state on screen (on a remote, the hub's shot). */
fun MainUiState.profileLoadVerdict(): ProfileLoadVerdict = profileLoadVerdict(brewPickLockInput())

/** [saveLoadPlan] for the state on screen. */
fun MainUiState.saveLoadPlan(origin: SaveOrigin): SaveLoadPlan = saveLoadPlan(origin, brewPickLockInput())
