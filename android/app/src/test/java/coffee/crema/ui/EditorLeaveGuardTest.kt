package coffee.crema.ui

import android.app.Application
import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.isToggleable
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextReplacement
import androidx.lifecycle.ViewModelStore
import coffee.crema.beans.BeanLibrary
import coffee.crema.beans.newBean
import coffee.crema.beans.newRoaster
import coffee.crema.profiles.CremaProfile
import coffee.crema.ui.brewlog.BrewLogOwner
import coffee.crema.ui.brewlog.LogBrewScreen
import coffee.crema.ui.brewlog.LogBrewSheet
import coffee.crema.ui.brewlog.MethodEditScreen
import coffee.crema.ui.brewlog.MethodEditSheet
import coffee.crema.ui.brewlog.MethodEditTarget
import coffee.crema.ui.brewlog.RecipeEditOwner
import coffee.crema.ui.brewlog.RecipeEditorScreen
import coffee.crema.ui.brewlog.RecipeEditorSheet
import coffee.crema.ui.components.LeaveGuard
import coffee.crema.ui.components.LocalLeaveGuard
import coffee.crema.ui.phone.PhoneBeanEditScreen
import coffee.crema.ui.phone.PhoneProfileEditScreen
import coffee.crema.ui.phone.PhoneRoasterEditScreen
import coffee.crema.ui.screens.BeanEditScreen
import coffee.crema.ui.screens.ProfileEditScreen
import coffee.crema.ui.screens.RoasterDialog
import coffee.crema.ui.theme.CremaTheme
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowDialog
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The editors' unsaved-changes guard (#609, #649), through the real view
 * model: change every text field and switch, then Cancel (or ×) asks
 * "Discard unsaved changes?"; keeping the edits leaves the editor open with
 * them; a dirty system Back asks too, and Discard leaves with every store as
 * it was. An editor with no changes leaves at once.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w1280dp-h800dp-land")
class EditorLeaveGuardTest {

    @Before fun openStoreSaves() = coffee.crema.persist.SafeFile.openAllForTest()

    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    private val store = ViewModelStore()

    @After
    fun tearDown() {
        VmHarness.end(store)
    }

    private val roaster = newRoaster("Onyx", 0L).copy(id = "roaster:r", city = "Rogers", country = "US", website = "https://onyx.example")
    private val bag = newBean("Guji", roaster.id, 6, "2026-11-01", 0L).copy(
        id = "bean:b", notes = "Fruity", tastingNotes = "Peach", url = "https://bag.example", bagSize = 250f, remaining = 200f,
    )

    private fun vm(): MainViewModel {
        val library = BeanLibrary(listOf(bag), listOf(roaster), activeBeanId = null)
        File(VmHarness.app().filesDir, "beanLibrary.json").writeText(coreJson.encodeToString(BeanLibrary.serializer(), library))
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitPrefsLoaded(vm)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idle()
        return vm
    }

    /** Times the editor under test left; [round] re-opens it fresh. */
    private var left = 0
    private var round by mutableIntStateOf(0)

    private fun show(content: @Composable (onBack: () -> Unit) -> Unit) {
        compose.setContent { CremaTheme { key(round) { content { left++ } } } }
        compose.waitForIdle()
    }

    private fun reopen() {
        round++
        compose.waitForIdle()
    }

    /** Type into every text field and flip every switch on screen. */
    private fun editEverything() {
        val fields = compose.onAllNodes(hasSetTextAction()).fetchSemanticsNodes().size
        assertTrue(fields > 0, "the editor has text fields")
        for (i in 0 until fields) {
            val node = compose.onAllNodes(hasSetTextAction())[i]
            runCatching { node.performScrollTo() }
            node.performTextReplacement("edited $i")
        }
        val switches = compose.onAllNodes(isToggleable()).fetchSemanticsNodes().size
        for (i in 0 until switches) {
            val node = compose.onAllNodes(isToggleable())[i]
            runCatching { node.performScrollTo() }
            node.performClick()
        }
        compose.waitForIdle()
    }

    private fun assertAsking(asking: Boolean) {
        if (asking) {
            compose.onNodeWithText("Discard unsaved changes?").assertExists()
            compose.onNodeWithText("Your edits haven’t been saved.").assertExists()
            compose.onNodeWithText("Discard").assertExists()
            compose.onAllNodesWithText("Cancel").onFirst().assertExists()
        } else compose.onNodeWithText("Discard unsaved changes?").assertDoesNotExist()
    }

    /** System Back, to the top window: a showing dialog, else the activity. */
    private fun back() {
        compose.runOnUiThread {
            val dialog = ShadowDialog.getShownDialogs().lastOrNull { it.isShowing }
            if (dialog != null) dialog.onBackPressed() else compose.activity.onBackPressedDispatcher.onBackPressed()
        }
        compose.waitForIdle()
    }

    /**
     * The dirty half: [cancel] asks, Back on the question keeps the edits,
     * then system Back asks again and Discard leaves.
     */
    private fun dirtyLeave(cancel: () -> Unit, discarded: () -> Unit) {
        editEverything()
        cancel()
        compose.waitForIdle()
        assertAsking(true)
        assertEquals(0, left, "a dirty Cancel doesn't leave")
        back()
        assertAsking(false)
        assertEquals(0, left, "keeping the edits stays in the editor")
        compose.onAllNodesWithText("edited 0").onFirst().assertExists()

        back()
        assertAsking(true)
        assertEquals(0, left, "a dirty Back doesn't leave")
        compose.onNodeWithText("Discard").performClick()
        compose.waitForIdle()
        assertAsking(false)
        discarded()
    }

    private fun clickCancel() = compose.onAllNodesWithText("Cancel").onFirst().performClick()

    // ── Bag ──────────────────────────────────────────────────────────────

    private fun bagUnchanged(vm: MainViewModel) {
        assertEquals(1, left, "Discard leaves")
        val own = VmHarness.ownState(vm)
        assertEquals(listOf(bag.id), own.beans.map { it.id })
        assertEquals(bag.name, own.beans.single().name)
        assertEquals(bag.notes, own.beans.single().notes)
        assertEquals(bag.favourite, own.beans.single().favourite)
        assertEquals(bag.decaf, own.beans.single().decaf)
        assertEquals(bag.archivedAt, own.beans.single().archivedAt)
        assertEquals(bag.updatedAt, own.beans.single().updatedAt, "the bag wasn't written")
        assertNull(own.activeBeanId, "Active stayed in the draft")
        assertEquals(listOf(roaster), own.roasters)
        assertTrue(own.grinders.isEmpty(), "no staged grinder was stored")
    }

    @Test
    fun `tablet bag editor asks before dropping edits`() {
        val vm = vm()
        vm.startEditBean(bag.id)
        show { BeanEditScreen(vm, onBack = it) }
        dirtyLeave(cancel = ::clickCancel) { bagUnchanged(vm) }

        reopen()
        clickCancel()
        compose.waitForIdle()
        assertAsking(false)
        assertEquals(2, left, "an unchanged bag leaves at once")
    }

    /**
     * #684: the tablet host's own ways out (a tab, the remote status chip, a
     * route the app asks for) go through the open editor's question: a dirty
     * editor asks, and only Discard lets the host navigate.
     */
    @Test
    fun `the tablet host asks an open editor before it navigates`() {
        val vm = vm()
        vm.startEditBean(bag.id)
        val guard = LeaveGuard()
        var navigated = 0
        show { onBack -> androidx.compose.runtime.CompositionLocalProvider(LocalLeaveGuard provides guard) { BeanEditScreen(vm, onBack = onBack) } }
        editEverything()
        compose.runOnUiThread { guard.leaveThen { navigated++ } }
        compose.waitForIdle()
        assertAsking(true)
        back()
        assertAsking(false)
        assertEquals(0, navigated, "keeping the edits stays put")
        assertEquals(0, left)
        compose.runOnUiThread { guard.leaveThen { navigated++ } }
        compose.waitForIdle()
        compose.onNodeWithText("Discard").performClick()
        compose.waitForIdle()
        assertEquals(1, navigated, "Discard, then the tab change")
        bagUnchanged(vm)

        // An unchanged editor lets the host go at once.
        vm.startEditBean(bag.id)
        reopen()
        compose.runOnUiThread { guard.leaveThen { navigated++ } }
        compose.waitForIdle()
        assertAsking(false)
        assertEquals(2, navigated)
        assertEquals(2, left)
    }

    @Test
    fun `tablet bag editor saves without asking`() {
        val vm = vm()
        vm.startEditBean(bag.id)
        show { BeanEditScreen(vm, onBack = it) }
        compose.onNode(hasSetTextAction() and androidx.compose.ui.test.hasText("Guji")).performTextReplacement("Guji 2")
        compose.onNodeWithText("Save").performClick()
        compose.waitForIdle()
        VmHarness.idle()
        assertAsking(false)
        assertEquals(1, left)
        assertEquals("Guji 2", VmHarness.ownState(vm).beans.single().name)
    }

    @Test
    fun `phone bag editor asks before dropping edits`() {
        val vm = vm()
        vm.startEditBean(bag.id)
        show { PhoneBeanEditScreen(vm, onBack = it) }
        dirtyLeave(cancel = ::clickCancel) { bagUnchanged(vm) }

        reopen()
        back()
        assertAsking(false)
        assertEquals(2, left, "an unchanged bag leaves at once")
    }

    // ── Roaster ──────────────────────────────────────────────────────────

    private fun roasterUnchanged(vm: MainViewModel) {
        assertEquals(1, left, "Discard leaves")
        assertEquals(listOf(roaster), VmHarness.ownState(vm).roasters)
    }

    @Test
    fun `phone roaster editor asks before dropping edits`() {
        val vm = vm()
        vm.startEditRoaster(roaster.id)
        show { PhoneRoasterEditScreen(vm, onBack = it) }
        dirtyLeave(cancel = ::clickCancel) { roasterUnchanged(vm) }

        reopen()
        clickCancel()
        compose.waitForIdle()
        assertAsking(false)
        assertEquals(2, left, "an unchanged roaster leaves at once")
    }

    @Test
    fun `tablet roaster dialog asks before dropping edits`() {
        val vm = vm()
        show { onBack ->
            RoasterDialog(
                initial = VmHarness.ownState(vm).roasters.single(),
                searchCatalogue = null,
                onSave = { f -> vm.updateRoaster(roaster.id, f.name, f.website, f.city, f.country, f.notes, f.catalogueRoasterId) },
                onDismiss = onBack,
            )
        }
        dirtyLeave(cancel = ::clickCancel) { roasterUnchanged(vm) }

        reopen()
        back()
        assertAsking(false)
        assertEquals(2, left, "an unchanged roaster closes at once")
    }

    // ── Profile ──────────────────────────────────────────────────────────

    /** A saved custom profile, open in the editor. */
    private fun customProfile(vm: MainViewModel): CremaProfile {
        val full = Json(coreJson) { encodeDefaults = true }
        val base = vm.ui.value.profiles.first()
        val json = full.encodeToString(CremaProfile.serializer(), base.copy(id = "mine", name = "Mine", notes = "Sweet", source = "custom"))
        runBlocking { VmHarness.library(vm).adoptCustomProfile(json) }
        VmHarness.idle()
        vm.startEditProfile("mine", coffee.crema.core.SaveOrigin.Library)
        VmHarness.idle()
        return vm.ui.value.profiles.single { it.id == "mine" }
    }

    private fun profileUnchanged(vm: MainViewModel, before: CremaProfile) {
        assertEquals(1, left, "Discard leaves")
        assertEquals(before, vm.ui.value.profiles.single { it.id == "mine" })
        assertNull(vm.ui.value.editingProfileId, "the editor closed")
    }

    @Test
    fun `tablet profile editor asks before dropping edits`() {
        val vm = vm()
        val before = customProfile(vm)
        show { ProfileEditScreen(vm, onBack = it) }
        dirtyLeave(cancel = { compose.onNodeWithText("Discard changes").performClick() }) { profileUnchanged(vm, before) }

        vm.startEditProfile("mine", coffee.crema.core.SaveOrigin.Library)
        reopen()
        compose.onNodeWithText("Discard changes").performClick()
        compose.waitForIdle()
        assertAsking(false)
        assertEquals(2, left, "an unchanged profile leaves at once")
    }

    @Test
    fun `phone profile editor asks before dropping edits`() {
        val vm = vm()
        val before = customProfile(vm)
        show { PhoneProfileEditScreen(vm, onBack = it) }
        dirtyLeave(cancel = ::clickCancel) { profileUnchanged(vm, before) }

        vm.startEditProfile("mine", coffee.crema.core.SaveOrigin.Library)
        reopen()
        back()
        assertAsking(false)
        assertEquals(2, left, "an unchanged profile leaves at once")
    }

    /**
     * #684: Duplicate copies the profile as saved (web's Duplicate is from the
     * list). With edits it asks first; Discard drops them, then the copy opens.
     */
    @Test
    fun `duplicate asks before dropping a profile's edits`() {
        val vm = vm()
        val before = customProfile(vm)
        show { ProfileEditScreen(vm, onBack = it) }
        editEverything()
        compose.onNodeWithText("Duplicate").performClick()
        compose.waitForIdle()
        assertAsking(true)
        assertEquals("mine", vm.ui.value.editingProfileId, "no copy before an answer")
        back()
        assertAsking(false)
        assertEquals("mine", vm.ui.value.editingProfileId, "keeping the edits stays on the profile")
        compose.onAllNodesWithText("edited 0").onFirst().assertExists()
        compose.onNodeWithText("Duplicate").performClick()
        compose.waitForIdle()
        compose.onNodeWithText("Discard").performClick()
        compose.waitForIdle()
        val copy = checkNotNull(vm.ui.value.draftProfile) { "the copy opened" }
        assertEquals(copy.id, vm.ui.value.editingProfileId)
        assertEquals(before.notes, copy.notes, "a copy of the profile as saved")
        assertEquals(before, vm.ui.value.profiles.single { it.id == "mine" }, "the original wasn't written")
        assertEquals(0, left)
    }

    @Test
    fun `duplicate with no edits opens the copy at once`() {
        val vm = vm()
        customProfile(vm)
        show { ProfileEditScreen(vm, onBack = it) }
        compose.onNodeWithText("Duplicate").performClick()
        compose.waitForIdle()
        assertAsking(false)
        assertTrue(vm.ui.value.editingProfileId != "mine", "the copy opened")
    }

    @Test
    fun `discarding a new profile adds nothing`() {
        val vm = vm()
        val ids = vm.ui.value.profiles.map { it.id }
        vm.startNewProfile(coffee.crema.core.SaveOrigin.Library)
        VmHarness.idle()
        show { ProfileEditScreen(vm, onBack = it) }
        dirtyLeave(cancel = { compose.onNodeWithText("Discard changes").performClick() }) {
            assertEquals(ids, vm.ui.value.profiles.map { it.id })
            assertNull(vm.ui.value.draftProfile)
        }
    }

    // ── Recipe ───────────────────────────────────────────────────────────

    private fun openRecipe(vm: MainViewModel): List<coffee.crema.core.BrewRecipe> {
        vm.openRecipeEdit(RecipeEditOwner.PROFILES, VmHarness.ownState(vm).builtinRecipes.first())
        VmHarness.idle()
        return VmHarness.ownState(vm).brewRecipes
    }

    private fun recipeUnchanged(vm: MainViewModel, before: List<coffee.crema.core.BrewRecipe>) {
        assertNull(vm.recipeEdit.value, "Discard closes the editor")
        assertEquals(before, VmHarness.ownState(vm).brewRecipes)
    }

    @Test
    fun `tablet recipe sheet asks before dropping edits`() {
        val vm = vm()
        val before = openRecipe(vm)
        show { RecipeEditorSheet(vm, owner = RecipeEditOwner.PROFILES) }
        editEverything()
        // A tap on the scrim doesn't drop a dirty recipe, nor ask.
        compose.onNodeWithTag("recipe-editor-scrim").performClick()
        compose.waitForIdle()
        assertAsking(false)
        compose.onNodeWithTag("recipe-editor-sheet").assertExists()
        dirtyLeave(cancel = { compose.onNodeWithContentDescription("Close").performClick() }) { recipeUnchanged(vm, before) }

        openRecipe(vm)
        compose.waitForIdle()
        compose.onNodeWithTag("recipe-editor-scrim").performClick()
        compose.waitForIdle()
        assertAsking(false)
        assertNull(vm.recipeEdit.value, "an unchanged recipe closes on a scrim tap")
    }

    // ── Brewing method (#684) ────────────────────────────────────────────

    private fun openMethod(vm: MainViewModel) {
        vm.openNewMethod(MethodEditTarget.MANAGE)
        VmHarness.idle()
    }

    private fun methodUnchanged(vm: MainViewModel) {
        assertNull(vm.methodEdit.value, "Discard closes the method editor")
        assertTrue(VmHarness.ownState(vm).customMethods.isEmpty(), "no method was added")
    }

    @Test
    fun `tablet method sheet asks before dropping edits`() {
        val vm = vm()
        openMethod(vm)
        show { MethodEditSheet(vm) }
        editEverything()
        compose.onNodeWithTag("method-edit-scrim").performClick()
        compose.waitForIdle()
        assertAsking(false)
        compose.onNodeWithTag("method-edit-sheet").assertExists()
        dirtyLeave(cancel = { compose.onNodeWithContentDescription("Close").performClick() }) { methodUnchanged(vm) }

        openMethod(vm)
        compose.waitForIdle()
        compose.onNodeWithTag("method-edit-scrim").performClick()
        compose.waitForIdle()
        assertAsking(false)
        assertNull(vm.methodEdit.value, "an unchanged method closes on a scrim tap")
    }

    @Test
    fun `phone method editor asks before dropping edits`() {
        val vm = vm()
        openMethod(vm)
        show { MethodEditScreen(vm, onBack = it) }
        dirtyLeave(cancel = ::clickCancel) { methodUnchanged(vm) }

        openMethod(vm)
        reopen()
        back()
        assertAsking(false)
        assertNull(vm.methodEdit.value, "an unchanged method closes at once")
    }

    // ── Log a brew (#684) ────────────────────────────────────────────────

    private fun openLog(vm: MainViewModel): Int {
        vm.openLogBrew(BrewLogOwner.HISTORY)
        VmHarness.idle()
        return VmHarness.rows(vm).size
    }

    private fun logUnchanged(vm: MainViewModel, rows: Int) {
        assertNull(vm.logBrew.value, "Discard closes the form")
        assertEquals(rows, VmHarness.rows(vm).size, "no brew was logged")
    }

    @Test
    fun `tablet log-brew sheet asks before dropping edits`() {
        val vm = vm()
        val rows = openLog(vm)
        show { LogBrewSheet(vm, owner = BrewLogOwner.HISTORY) }
        editEverything()
        compose.onNodeWithTag("logbrew-scrim").performClick()
        compose.waitForIdle()
        assertAsking(false)
        compose.onNodeWithTag("logbrew-body", useUnmergedTree = true).assertExists()
        dirtyLeave(cancel = ::clickCancel) { logUnchanged(vm, rows) }

        openLog(vm)
        compose.waitForIdle()
        compose.onNodeWithTag("logbrew-scrim").performClick()
        compose.waitForIdle()
        assertAsking(false)
        assertNull(vm.logBrew.value, "an unchanged form closes on a scrim tap")
    }

    @Test
    fun `phone log-brew form asks before dropping edits`() {
        val vm = vm()
        val rows = openLog(vm)
        show { LogBrewScreen(vm, onBack = it) }
        dirtyLeave(cancel = ::clickCancel) { logUnchanged(vm, rows) }

        openLog(vm)
        reopen()
        back()
        assertAsking(false)
        assertNull(vm.logBrew.value, "an unchanged form closes at once")
    }

    @Test
    fun `phone recipe editor asks before dropping edits`() {
        val vm = vm()
        val before = openRecipe(vm)
        show { RecipeEditorScreen(vm, onBack = it) }
        dirtyLeave(cancel = ::clickCancel) { recipeUnchanged(vm, before) }

        openRecipe(vm)
        reopen()
        back()
        assertAsking(false)
        assertNull(vm.recipeEdit.value, "an unchanged recipe closes at once")
    }
}
