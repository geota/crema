package coffee.crema.ui

import coffee.crema.core.CupChanges
import coffee.crema.core.DialInContext
import coffee.crema.core.DialInPlan
import coffee.crema.core.DialInProfile
import coffee.crema.core.DialInShot
import coffee.crema.core.DialInTarget
import coffee.crema.history.ShotMeta
import coffee.crema.history.effectiveGrindSetting

/*
 * "Start from this shot" (#610): the core's `dial_in_from_shot` plan, and the
 * one apply step that carries it out. The plan says what the shot sets up
 * (bag, grinder, profile, grind, and the dose, yield, temperature and
 * pre-infusion as next-shot overrides). It never changes a global setting: a
 * shot whose stop-on-weight or auto-tare differs from Settings gets a notice
 * in the message. The load goes through the core's `profile_load_verdict`
 * with Brew's lock facts ([brewPickLockInput]). A failed core call applies
 * nothing.
 */

/** The core's plan for [shot] against [live]. */
fun dialInPlan(shot: DialInShot, live: DialInContext): DialInPlan = runCatching {
    val input = kotlinx.serialization.json.buildJsonObject {
        put("shot", coreJson.encodeToJsonElement(DialInShot.serializer(), shot))
        put("live", coreJson.encodeToJsonElement(DialInContext.serializer(), live))
    }
    coreJson.decodeFromString(DialInPlan.serializer(), coffee.crema.core.dialInFromShotJson(input.toString()))
}.getOrElse {
    // Never expected: the input is this app's own data.
    DialInPlan(apply = false, overrides = CupChanges(), notices = emptyList(), message = "Couldn’t dial in from this shot")
}

/** The fields of this shot the plan reads; [dateLabel] is the message's date. */
fun ShotMeta.dialInShot(dateLabel: String): DialInShot = DialInShot(
    dateLabel = dateLabel,
    beanId = bean?.beanId,
    grinderId = grinderId,
    profileId = profileId,
    profileName = profileName,
    grind = effectiveGrindSetting,
    dose = doseG,
    yieldTarget = yieldTargetG,
    brewTemp = brewTempC,
    preinf = preinfuseTargetS,
    stopOnWeight = stopOnWeight,
    autoTare = autoTare,
)

/** What is live on screen (on a remote, the hub's), for the plan. [lock]: what keeps it from applying. */
fun MainUiState.dialInContext(lock: coffee.crema.core.BrewPickLockInput = brewPickLockInput()): DialInContext = DialInContext(
    beans = beans.map { DialInTarget(it.id, archived = it.archivedAt != null) },
    grinders = grinders.map { DialInTarget(it.id, archived = it.archivedAt != null || it.deletedAt != null) },
    profiles = profiles.map { DialInProfile(it.id, it.name) },
    activeBeanId = activeBeanId,
    activeGrinderId = activeGrinderId,
    stopOnWeight = stopOnWeight,
    autoTare = autoTare,
    lock = lock,
)

/** How Brew carries a plan out. There is no settings step: the plan never writes a global setting. */
interface DialInSteps {
    fun activateBean(id: String)
    fun activateGrinder(id: String)
    fun loadProfile(id: String)
    /** Brew's grind, as text. */
    fun setGrind(grind: String)
    /** The next-shot overrides, all at once (only called when one is set). */
    fun adjustBrew(overrides: CupChanges, profileId: String?)
    fun notify(message: String)
}

/** Carry out [plan]: the picks first, then the grind and the overrides on top. */
fun applyDialInPlan(plan: DialInPlan, steps: DialInSteps) {
    if (!plan.apply) {
        steps.notify(plan.message)
        return
    }
    plan.beanId?.let(steps::activateBean)
    plan.grinderId?.let(steps::activateGrinder)
    plan.profileId?.let(steps::loadProfile)
    plan.grind?.let(steps::setGrind)
    val o = plan.overrides
    if (o.dose != null || o.yield != null || o.brewTemp != null || o.preinf != null) steps.adjustBrew(o, plan.profileId)
    steps.notify(plan.message)
}
