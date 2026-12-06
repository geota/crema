package coffee.crema.ui

import coffee.crema.brew.CoreJson
import coffee.crema.core.BrewRecipe
import coffee.crema.core.BrewStep
import coffee.crema.core.BrewStepKind
import coffee.crema.core.StepAdvance
import coffee.crema.settings.AppPrefs
import coffee.crema.settings.toCommonSettings
import coffee.crema.settings.withCommonSettings
import coffee.crema.core.Bean
import coffee.crema.ui.brewlog.BrewCueDefaults
import coffee.crema.ui.brewlog.GuidedBeanRules
import coffee.crema.ui.brewlog.GuidedBrewSetup
import coffee.crema.ui.brewlog.GuidedSetupRules
import coffee.crema.ui.brewlog.RecipeEditDraft
import coffee.crema.ui.brewlog.RecipeEditOwner
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class GuidedBrewStateTest {
    private fun recipe(id: String, method: String = "pourover", name: String = "R $id", deleted: Long? = null) = BrewRecipe(
        id = id,
        name = name,
        method = method,
        doseG = 15f,
        waterG = 250f,
        tempC = 96f,
        steps = listOf(
            BrewStep(kind = BrewStepKind.Bloom, targetWaterG = 45f, durationS = 45, advance = StepAdvance.Auto),
            BrewStep(kind = BrewStepKind.Pour, targetWaterG = 250f, advance = StepAdvance.Auto),
            BrewStep(kind = BrewStepKind.Drawdown, advance = StepAdvance.Manual),
        ),
        notes = null,
        favourite = false,
        createdAt = 1,
        updatedAt = 1,
        deletedAt = deleted,
    )

    private val template: (String) -> BrewRecipe = { m -> recipe("tpl-$m", method = m, name = "$m classic") }

    // ── Cue defaults ────────────────────────────────────────────────────

    @Test fun unsetCuesReadTheCoreDefaultsAndExplicitChoicesWin() {
        // The default values themselves are the core's (pinned by core tests).
        var asked = 0
        val coreSound = { asked++; false }
        val coreHaptics = { asked++; true }
        assertFalse(BrewCueDefaults.soundOn(null, coreSound))
        assertTrue(BrewCueDefaults.hapticsOn(null, coreHaptics))
        assertEquals(2, asked)
        assertTrue(BrewCueDefaults.soundOn(true, coreSound))
        assertFalse(BrewCueDefaults.hapticsOn(false, coreHaptics))
        assertEquals(2, asked) // an explicit choice never asks the core
    }

    @Test fun untouchedCueSettingsStayUnsetThroughCommonSettings() {
        // A user who never toggled keeps null (→ today's defaults) across a
        // persist / restore round-trip; an explicit choice survives as-is.
        val fresh = AppPrefs()
        assertNull(fresh.toCommonSettings().brewCueSound)
        assertNull(fresh.toCommonSettings().brewCueHaptics)
        assertNull(AppPrefs().withCommonSettings(fresh.toCommonSettings()).brewCueSound)
        val chosen = AppPrefs(brewCueSound = true, brewCueHaptics = false)
        val back = AppPrefs().withCommonSettings(chosen.toCommonSettings())
        assertEquals(true, back.brewCueSound)
        assertEquals(false, back.brewCueHaptics)
    }

    // ── Setup selections ────────────────────────────────────────────────

    @Test fun blankSetupOpensOnTheLastUsedRecipe() {
        val saved = recipe("a", method = "aeropress")
        val s = GuidedSetupRules.resolve(GuidedBrewSetup(), listOf(saved), mapOf("aeropress" to "a"), "aeropress", template)
        assertEquals("aeropress", s.method)
        assertEquals(saved, s.recipe)
    }

    @Test fun blankSetupWithoutHistoryUsesTheTemplateAndKeepsItStable() {
        val s = GuidedSetupRules.resolve(GuidedBrewSetup(), emptyList(), emptyMap(), null, template)
        assertEquals("pourover", s.method)
        assertEquals("tpl-pourover", s.recipe?.id)
        // Resolving again (a recomposition / rotation) keeps the same object.
        assertSame(s, GuidedSetupRules.resolve(s, emptyList(), emptyMap(), null, template))
    }

    @Test fun anEditedRecipeReplacesTheStaleSelection() {
        val old = recipe("a")
        val edited = old.copy(name = "Renamed", updatedAt = 2)
        val s = GuidedBrewSetup(method = "pourover", recipe = old, methodChosen = true)
        val r = GuidedSetupRules.resolve(s, listOf(edited), mapOf("pourover" to "a"), null, template)
        assertEquals("Renamed", r.recipe?.name)
    }

    @Test fun aDeletedSelectionFallsBackToTheMethodDefault() {
        val s = GuidedBrewSetup(method = "pourover", recipe = recipe("a"), methodChosen = true)
        val r = GuidedSetupRules.resolve(s, listOf(recipe("a", deleted = 5)), emptyMap(), null, template)
        assertEquals("tpl-pourover", r.recipe?.id)
    }

    @Test fun theSetupOpensOnTheMostRecentMethodNotTheFirstPinned() {
        // Drift bug 10: a LinkedHashMap's first key is the first method ever
        // pinned; the setup must follow the most recent one instead.
        val pinned = linkedMapOf("pourover" to "p", "aeropress" to "a")
        val recipes = listOf(recipe("p"), recipe("a", method = "aeropress"))
        val s = GuidedSetupRules.resolve(GuidedBrewSetup(), recipes, pinned, "aeropress", template)
        assertEquals("aeropress", s.method)
        assertEquals("a", s.recipe?.id)
        assertEquals("pourover", GuidedSetupRules.initialMethod(null))
        assertEquals("pourover", GuidedSetupRules.initialMethod(" "))
    }

    @Test fun anUnchosenSetupFollowsTheMostRecentMethodAChosenOneStays() {
        // Opened before the prefs loaded → pourover; once the last method is
        // known the untouched setup follows it…
        val early = GuidedSetupRules.resolve(GuidedBrewSetup(), emptyList(), emptyMap(), null, template)
        assertEquals("pourover", early.method)
        val later = GuidedSetupRules.resolve(early, emptyList(), emptyMap(), "french_press", template)
        assertEquals("french_press", later.method)
        assertEquals("tpl-french_press", later.recipe?.id)
        // …but a method the user picked is never overridden.
        val picked = later.copy(method = "clever", recipe = null, methodChosen = true)
        assertEquals("clever", GuidedSetupRules.resolve(picked, emptyList(), emptyMap(), "aeropress", template).method)
    }

    @Test fun anEditedRecipeOnlyBecomesTheDefaultWhenTheMethodHasNone() {
        // Drift bug 11 (the rule web now shares).
        val noBuiltin: (String) -> String? = { null }
        assertTrue(coffee.crema.brew.RecipeLibraryRules.becomesDefaultOnSave("aeropress", mapOf("pourover" to "p"), noBuiltin))
        assertFalse(coffee.crema.brew.RecipeLibraryRules.becomesDefaultOnSave("pourover", mapOf("pourover" to "p"), noBuiltin))
    }

    // ── Recipe editor draft ─────────────────────────────────────────────

    @Test fun draftRoundTripsTheRecipeAndKeepsIdentity() {
        val base = recipe("a")
        val d = RecipeEditDraft.of(RecipeEditOwner.BREW, base, isNew = false)
        assertEquals("Edit recipe", d.heading)
        assertTrue(d.totalMatches(250f))
        val out = d.copy(name = "  Morning V60 ", water = 300.0).addStep().toRecipe()
        assertEquals("a", out.id)
        assertEquals("Morning V60", out.name)
        assertEquals(300f, out.waterG)
        assertEquals(4, out.steps!!.size)
        assertEquals(300f, out.steps!!.last().targetWaterG)
    }

    @Test fun notesRideTheDraftTrimmedAndBlankClears() {
        val base = recipe("a").copy(notes = "Inverted, two rinsed paper filters")
        val d = RecipeEditDraft.of(RecipeEditOwner.BREW, base, isNew = false)
        assertEquals("Inverted, two rinsed paper filters", d.notes)
        assertEquals("Sibarist Fast\nTWW", d.copy(notes = "  Sibarist Fast\nTWW \n").toRecipe().notes)
        assertNull(d.copy(notes = "  \n ").toRecipe().notes)
        // A method switch on a new recipe re-seeds the plan, not the typed notes.
        val creating = RecipeEditDraft.of(RecipeEditOwner.PROFILES, base, isNew = true)
            .copy(notes = "Hario 02 paper").withMethod("aeropress", template)
        assertEquals("Hario 02 paper", creating.toRecipe().notes)
    }

    @Test fun draftIsDirtyOnlyWhenItDiffersFromTheOpenedRecipe() {
        val d = RecipeEditDraft.of(RecipeEditOwner.BREW, recipe("a"), isNew = false)
        assertFalse(d.dirty)
        for (edited in listOf(
            d.copy(name = "Other"), d.copy(dose = 16.0), d.copy(water = 300.0), d.copy(temp = 93.0),
            d.copy(notes = "Paper"), d.withMethod("aeropress", template), d.addStep(), d.removeStep(0),
            d.updateStep(0) { it.copy(durationS = 30) },
        )) assertTrue(edited.toString(), edited.dirty)
        // Changing a field back is no change.
        assertFalse(d.copy(name = "Other").copy(name = d.name).dirty)
    }

    @Test fun blankNameKeepsTheOriginalAndZeroTempClears() {
        val out = RecipeEditDraft.of(RecipeEditOwner.PROFILES, recipe("a"), false).copy(name = " ", temp = 0.0).toRecipe()
        assertEquals("R a", out.name)
        assertNull(out.tempC)
    }

    @Test fun methodSwitchReseedsOnlyANewRecipe() {
        val base = recipe("a")
        val editing = RecipeEditDraft.of(RecipeEditOwner.BREW, base, isNew = false).withMethod("aeropress", template)
        assertEquals("aeropress", editing.method)
        assertEquals("R a", editing.name)
        val creating = RecipeEditDraft.of(RecipeEditOwner.PROFILES, base, isNew = true).withMethod("aeropress", template)
        assertEquals("aeropress classic", creating.name)
        assertEquals("New recipe", creating.heading)
    }

    @Test fun stepEditsAndPlannedTotal() {
        val d = RecipeEditDraft.of(RecipeEditOwner.BREW, recipe("a"), false)
            .updateStep(1) { it.copy(targetWaterG = 240f, advance = StepAdvance.Manual) }
        // The planned total is the core's; the draft hands it the edited recipe.
        var sent: BrewRecipe? = null
        val planned = d.plannedTotal { raw ->
            sent = CoreJson.decodeFromString(BrewRecipe.serializer(), raw)
            240f
        }
        assertEquals(240f, planned)
        assertEquals(240f, sent!!.steps!![1].targetWaterG)
        assertEquals(0f, d.plannedTotal { null })
        assertFalse(d.totalMatches(planned))
        assertEquals(StepAdvance.Manual, d.steps[1].advance)
        assertEquals(2, d.removeStep(0).steps.size)
    }

    @Test fun aLongSteepLetsTheScreenSleepEverythingElseHoldsIt() {
        val cold = recipe("c").copy(
            steps = listOf(
                BrewStep(kind = BrewStepKind.Pour, targetWaterG = 1000f, advance = StepAdvance.Auto),
                BrewStep(kind = BrewStepKind.Steep, durationS = 43_200, advance = StepAdvance.Manual),
            ),
        )
        assertTrue(GuidedSetupRules.holdsScreenOn(cold, 0))
        assertFalse(GuidedSetupRules.holdsScreenOn(cold, 1))
        assertTrue(GuidedSetupRules.holdsScreenOn(recipe("a"), 0)) // a 45 s bloom
        assertTrue(GuidedSetupRules.holdsScreenOn(null, 0))
        // #636: exactly 15 minutes releases it, as on web (the core's rule).
        val at = { s: Long -> recipe("t").copy(steps = listOf(BrewStep(kind = BrewStepKind.Steep, durationS = s, advance = StepAdvance.Manual))) }
        assertTrue(GuidedSetupRules.holdsScreenOn(at(899), 0))
        assertFalse(GuidedSetupRules.holdsScreenOn(at(900), 0))
    }

    // ── Bean pick (issue #10 feedback) ──────────────────────────────────

    private fun bag(id: String, remaining: Float? = 250f, archived: Long? = null, deleted: Long? = null) =
        Bean(
            id = id, name = id, metadata = kotlinx.serialization.json.JsonNull, createdAt = 0L, updatedAt = 0L,
            remaining = remaining, archivedAt = archived, deletedAt = deleted,
        )

    private val bags = listOf(bag("active"), bag("other"), bag("old", archived = 5), bag("tomb", deleted = 9))

    @Test fun aGuidedBrewDebitsTheActiveBagWhileItIsPickable() {
        assertEquals("active", GuidedBeanRules.brewBag(bags, "active"))
        assertNull(GuidedBeanRules.brewBag(bags, null))
        assertNull(GuidedBeanRules.brewBag(bags, "old")) // archived
        assertNull(GuidedBeanRules.brewBag(bags, "tomb")) // deleted
        assertNull(GuidedBeanRules.brewBag(bags, "gone"))
    }

    @Test fun overdrawWarnsOnlyWhenTheDoseExceedsWhatIsLeft() {
        assertTrue(GuidedBeanRules.overdraws(bag("b", remaining = 12f), 15.0))
        assertFalse(GuidedBeanRules.overdraws(bag("b", remaining = 12f), 12.0))
        assertFalse(GuidedBeanRules.overdraws(bag("b", remaining = 0f), 15.0)) // nothing recorded
        assertFalse(GuidedBeanRules.overdraws(bag("b", remaining = null), 15.0))
        assertFalse(GuidedBeanRules.overdraws(null, 15.0))
        assertEquals(
            "More than the 12 g left in this bag — saving floors the bag at zero.",
            GuidedBeanRules.overdrawNote(bag("b", remaining = 12f)),
        )
    }
}
