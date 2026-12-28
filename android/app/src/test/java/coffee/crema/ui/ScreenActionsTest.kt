package coffee.crema.ui

import android.app.Application
import android.os.SystemClock
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsNode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isRoot
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.performSemanticsAction
import androidx.lifecycle.ViewModelStore
import coffee.crema.beans.BeanLibrary
import coffee.crema.beans.newBean
import coffee.crema.beans.newRoaster
import coffee.crema.core.CupField
import coffee.crema.core.NotificationSource
import coffee.crema.capture.ShotCaptureStore
import coffee.crema.history.StoredShot
import coffee.crema.persist.SafeFile
import coffee.crema.profiles.CremaProfile
import coffee.crema.ui.phone.PhoneBeansScreen
import coffee.crema.ui.phone.PhoneBrewScreen
import coffee.crema.ui.phone.PhoneHistoryScreen
import coffee.crema.ui.phone.PhoneProfilesScreen
import coffee.crema.ui.phone.PhoneRoasterEditScreen
import coffee.crema.ui.screens.BeansScreen
import coffee.crema.ui.screens.BrewScreen
import coffee.crema.ui.screens.HistoryScreen
import coffee.crema.ui.screens.ProfilesScreen
import coffee.crema.ui.theme.CremaTheme
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import kotlin.test.assertEquals
import kotlin.test.assertNotNull

/**
 * What each layout offers on a shot, a bag, a roaster, a profile, a recipe and
 * in Quick Controls, read off the drawn screen and held against
 * `core/conformance/actions/` (#601; the format is in its README). Web's half
 * is `screen-actions.vitest.ts`.
 *
 * A control added to one layout fails here until the file says where it is on
 * the others, or why it isn't.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class ScreenActionsTest {
    @get:Rule val compose = createComposeRule()
    private val store = ViewModelStore()

    @Before fun open() = SafeFile.openAllForTest()

    @After fun close() = VmHarness.end(store)

    @Test
    @Config(qualifiers = "w411dp-h2400dp-xhdpi")
    fun `the phone offers what the files say`() = check(phone = true)

    @Test
    @Config(qualifiers = "w1280dp-h2400dp-mdpi")
    fun `the tablet offers what the files say`() = check(phone = false)

    private lateinit var vm: MainViewModel
    private var screen by mutableStateOf<(@Composable () -> Unit)?>(null)

    private fun check(phone: Boolean) {
        seed()
        compose.setContent { CremaTheme { key(screen) { screen?.invoke() } } }
        val beans: (String, String) -> Unit = { tab, find ->
            val state = BeansViewState().apply { this.tab = tab; showDuplicates = true }
            show("beans/query" to find) {
                if (phone) PhoneBeansScreen(vm, {}, {}, state) else BeansScreen(vm, {}, {}, state)
            }
        }
        val library: (String, String) -> Unit = { filter, find ->
            show("profiles/query" to find, "profiles/filter" to filter) {
                if (phone) PhoneProfilesScreen(vm, {}, {}) else ProfilesScreen(vm, {}, {})
            }
        }
        val read = mapOf(
            "bag" to card("Example Bag") { beans("bags", it) } + opened("Example Bag") { beans("bags", it) },
            "roaster" to card("Example Roaster") { beans("roasters", it) } + card("Example Twin") { beans("roasters", it) } +
                if (phone) {
                    vm.startEditRoaster("roaster:a")
                    show { PhoneRoasterEditScreen(vm) {} }
                    controls() - setOf("Save", "Cancel", "Name", "City", "Country / region", "Website", "Notes") // the editor's own
                } else emptySet(),
            "profile" to card(BUILTIN) { library("all", it) } + card("Example Profile") { library("all", it) },
            "recipe" to card("Example Recipe") { library("recipes", it) } + card(builtinRecipe()) { library("recipes", it) },
            "step-recipe" to card("Example Steps") { library("recipes", it) },
            "shot" to shot(phone),
            "quick-controls" to quickControls(phone),
        )
        val layout = if (phone) "androidPhone" else "androidWide"
        val differs = read.flatMap { (name, shown) ->
            val listed = listed(name, layout)
            (shown - listed).map { "$name.json doesn't list “$it”" } + (listed - shown).map { "$name.json lists “$it”, which isn't shown" }
        }
        assertEquals(emptyList(), differs, "$layout: see core/conformance/actions/README.md")
    }

    private fun listed(name: String, layout: String): Set<String> =
        Json.parseToJsonElement(File("../../core/conformance/actions/$name.json").readText()).jsonObject["actions"]!!.jsonArray
            .mapNotNull { it.jsonObject["shown"]!!.jsonObject[layout] }
            .flatMap { if (it is JsonArray) it.toList() else listOf(it) }
            .map { it.jsonPrimitive.content }.toSet()

    // ── What is on screen ────────────────────────────────────────────────

    /** Every named control in the newest window: its first text, else its icon, with “×2” when two share it. */
    private fun controls(from: String? = null): Set<String> {
        settle()
        val out = mutableListOf<List<String>>()
        fun walk(n: SemanticsNode) {
            val c = n.config
            if (SemanticsActions.OnClick in c || SemanticsActions.SetText in c) {
                out += c.getOrNull(SemanticsProperties.Text).orEmpty().map { it.text } + c.getOrNull(SemanticsProperties.ContentDescription).orEmpty()
            }
            n.children.forEach(::walk)
        }
        walk(compose.onAllNodes(isRoot()).fetchSemanticsNodes().last())
        val start = if (from == null) 0 else out.indexOfFirst { from in it }.also { check(it >= 0) { "no “$from” in $out" } }
        // A row that names its object is the object; else the control's own label.
        return out.drop(start).mapNotNull { l -> l.firstOrNull { it.startsWith("Example ") } ?: l.firstOrNull() }
            .filterNot { it in CHROME || VALUE.containsMatchIn(it) }
            .groupingBy { it }.eachCount().map { (label, n) -> if (n > 1) "$label ×$n" else label }.toSet()
    }

    /** The one card [find] leaves in a list, and its menu: what the list shows with it and not without. */
    private fun card(name: String, list: (String) -> Unit): Set<String> {
        list("nothing has this name")
        val bare = controls()
        list(name)
        val card = controls() - bare
        val menus = compose.onAllNodes(hasContentDescription(MORE) and hasClickAction()).fetchSemanticsNodes().size
        check(menus <= 1) { "“$name” finds $menus cards" }
        return if (menus == 1) card + menu() else card
    }

    /** What the screen's (last) ⋮ opens. */
    private fun menu(): Set<String> {
        tap(hasContentDescription(MORE), last = true)
        return controls()
    }

    /** What a tap on [name]'s card opens. */
    private fun opened(name: String, list: (String) -> Unit): Set<String> {
        list(name)
        tap(hasText(name), last = true) // the first is the search field
        return controls()
    }

    private fun tap(what: SemanticsMatcher, last: Boolean = false) {
        val all = compose.onAllNodes(what and hasClickAction())
        all[if (last) all.fetchSemanticsNodes().size - 1 else 0].performSemanticsAction(SemanticsActions.OnClick)
        settle()
    }

    private fun show(vararg memory: Pair<String, String>, content: @Composable () -> Unit) {
        val lists = ListMemory(values = memory.toMap())
        compose.runOnIdle { screen = { CompositionLocalProvider(LocalListMemory provides lists) { content() } } }
        settle()
    }

    private fun settle() {
        compose.waitForIdle()
        VmHarness.idle()
        compose.waitForIdle()
    }

    // ── The screens a card doesn't cover ─────────────────────────────────

    private fun shot(phone: Boolean): Set<String> {
        VmHarness.onMain("open the shot") { vm.openShotInHistory("shot-a") }
        // A greyed-out row of a phone's sheet has no click to read, so nothing is
        // greyed: an edit to discard, and Decent linked to upload to (in seed).
        vm.editShot("shot-a") { it.copy(notes = "Sweet") }
        VmHarness.idleUntil("an upload target") { vm.ui.value.sharing.uploadTargets["shot-a"].orEmpty().any { it.enabled } }
        show { if (phone) PhoneHistoryScreen(vm, {}, {}) else HistoryScreen(vm, {}, {}) }
        return controls(from = "No bean") + menu()
    }

    private fun quickControls(phone: Boolean): Set<String> {
        fun read(): Set<String> {
            show { if (phone) PhoneBrewScreen(vm, {}, {}) else BrewScreen(vm, {}, {}) }
            tap(if (phone) hasContentDescription("sliders-horizontal") else hasText("Quick Controls") or hasContentDescription("Quick Controls"))
            return if (!phone) controls() else controls() + listOf("Chart", "Shot").flatMap { tap(hasText(it)); controls() }
        }
        vm.togglePinProfile("custom-a")
        vm.toggleBeanFavourite("bean:a")
        // An own profile with its dose changed, then an armed recipe with its yield changed.
        vm.setActiveProfile("custom-a")
        VmHarness.idle()
        vm.setCupValue(CupField.Dose, 20.5)
        VmHarness.settleCup(vm)
        val profile = read()
        screen = null
        settle()
        de1Idle()
        VmHarness.onMain("the arm") { vm.recipeRun.arm("recipe:b") }
        // The core puts the Shot step on the DE1 on a tick.
        VmHarness.idleUntil("the recipe's cup") {
            VmHarness.advance(250)
            VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onTick(SystemClock.elapsedRealtime().toULong()))
            VmHarness.onMain("the taps") { vm.recipeRun.inTurn {} }
            VmHarness.settleCup(vm)
            vm.ui.value.resolvedCup?.yieldG?.value == RECIPE_YIELD
        }
        vm.setCupValue(CupField.Yield, 41.0)
        VmHarness.onMain("the taps") { vm.recipeRun.inTurn {} }
        VmHarness.settleCup(vm)
        return profile + read()
    }

    private fun de1Idle() {
        val idle = byteArrayOf(2, 0)
        VmHarness.deliverCoreOutput(vm, VmHarness.bridge(vm).onNotification(NotificationSource.DE1_STATE, idle, SystemClock.elapsedRealtime().toULong()))
        VmHarness.settleCup(vm)
    }

    // ── One of each ──────────────────────────────────────────────────────

    private fun builtinRecipe() = vm.ui.value.builtinRecipes[1].name

    private fun seed() {
        val dir = VmHarness.app().filesDir
        val roaster = newRoaster("Example Roaster", 1L).copy(id = "roaster:a", website = "https://example.com")
        val twin = newRoaster("Example Twin", 1L).copy(id = "roaster:b", website = "https://example.org", canonicalRoasterId = "roaster:a")
        val bag = newBean("Example Bag", "roaster:a", null, null, 1L).copy(id = "bean:a", updatedAt = 1L)
        File(dir, "beanLibrary.json").writeText(coreJson.encodeToString(BeanLibrary.serializer(), BeanLibrary(listOf(bag), listOf(roaster, twin))))
        File(dir, "decent.json").writeText("""{"email":"user@example.com","token":"not-a-token"}""")
        vm = VmHarness.build(store)
        VmHarness.awaitStartupLoaded(vm)
        VmHarness.idleUntil("the recipe boot") { VmHarness.library(vm).recipeRouteReadyNow }
        val base = vm.ui.value.profiles.first { it.name == "Default" }
        val own = Json(coreJson) { encodeDefaults = true }
            .encodeToString(CremaProfile.serializer(), base.copy(id = "custom-a", name = "Example Profile", source = "custom"))
        runBlocking { VmHarness.library(vm).adoptCustomProfile(own) }
        vm.setActiveProfile(base.id) // not BUILTIN, whose card offers Load
        // A hand brew, and a recipe only the step editor shows: with two shots, its Save can still go to the profile (#1494).
        for (doc in listOf(
            """{"v":1,"id":"recipe:a","name":"Example Recipe","brew":{"method":"pourover","doseG":15,"water":{"mode":"grams","value":250}},"steps":[
                {"id":"s_pour0001","kind":"pour","target":{"mode":"total","g":250}}],"createdAt":1,"updatedAt":1}""",
            """{"v":1,"id":"recipe:b","name":"Example Steps","steps":[
                {"id":"s_shot0000","kind":"shot","profile":{"type":"profile","id":"${base.id}","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":37}},
                {"id":"s_shot0001","kind":"shot","profile":{"type":"profile","id":"${base.id}","name":"Example"},"doseG":18,"yieldTarget":{"mode":"grams","value":37}},
                {"id":"s_steam000","kind":"steam","steamS":40}],"createdAt":1,"updatedAt":1}""",
        )) assertNotNull(VmHarness.guidedBrew(vm).docEdits.store(doc))
        val shot = StoredShot(id = "shot-a", completedAtMs = 1_700_000_000_000, durationMs = 28_000, yieldG = 36f, doseG = 18f, profileName = "Example Profile", visualizerId = "v-1")
        ShotCaptureStore(VmHarness.app()).write("shot-a", "x\n")
        runBlocking { VmHarness.library(vm).historyStoreForTest.save(listOf(shot)) }
        VmHarness.idleUntil("the shot") { vm.ui.value.history["shot-a"] != null }
        VmHarness.idle()
    }

    private companion object {
        const val BUILTIN = "7g basket"
        const val MORE = "dots-three-vertical"
        const val RECIPE_YIELD = 37f

        /** The way out of a sheet or screen, and the ⋮ (its rows are read). */
        val CHROME = setOf(MORE, "Close sheet", "Drag handle", "x", "arrow-left")

        /** A stepper's parts and its presets: a value, not an action. */
        val VALUE = Regex("""^(—|[\d.:]+|minus|plus)$""")
    }
}
