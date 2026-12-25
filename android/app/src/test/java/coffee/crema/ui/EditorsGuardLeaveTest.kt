package coffee.crema.ui

import coffee.crema.MainSources
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/**
 * The editor contract's Android guard (#602, #609): every editor screen
 * (`*Edit*Screen.kt`, `*Editor.kt`) leaves through the shared
 * `confirmLeave()` (`ui/components/UnsavedChanges.kt`), so a new editor
 * without the unsaved-changes guard fails here. `EditorLeaveGuardTest`
 * drives each one.
 */
class EditorsGuardLeaveTest {

    /** Editor-named files that aren't editors of their own, and why. */
    private val notEditors = mapOf(
        "coffee/crema/ui/beans/BagGrindsEditor.kt" to "the bag editor's grind rows: part of its draft",
    )

    /** Editors that live in a file the name rule doesn't catch. */
    private val alsoEditors = listOf(
        "coffee/crema/ui/screens/BeansScreen.kt", // the tablet's RoasterDialog
        "coffee/crema/ui/brewlog/CustomMethodUi.kt", // the brewing-method sheet and screen (#684)
        "coffee/crema/ui/brewlog/LogBrewSheet.kt", // the Log-brew sheet and screen (#684)
        "coffee/crema/ui/phone/PhoneHistoryScreen.kt", // the shot detail's unsaved edits (X43)
    )

    private val editorName = Regex("""(^|/)[^/]*(Edit[^/]*Screen|Editor)\.kt$""")

    @Test
    fun `every editor screen leaves through confirmLeave`() {
        val files = MainSources.kotlinFiles().toMap()
        val editors = files.keys.filter { editorName.containsMatchIn(it) && it !in notEditors } + alsoEditors
        assertTrue(editors.size >= 7, "the editors are found: $editors")
        val unguarded = editors.filterNot { path ->
            val text = files[path] ?: error("$path is gone: update this list")
            "confirmLeave" in text
        }
        assertEquals(
            emptyList(), unguarded,
            "route the editor's Back, back arrow and Cancel through rememberConfirmLeave() (ui/components/UnsavedChanges.kt)",
        )
    }

    @Test
    fun `the exceptions still exist`() {
        val files = MainSources.kotlinFiles().toMap()
        for (path in notEditors.keys + alsoEditors) assertTrue(path in files, "$path is gone: update this list")
    }
}
