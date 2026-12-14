package coffee.crema.saver

import android.app.Application
import android.content.ContentProvider
import android.content.ContentValues
import android.content.Intent
import android.content.pm.ProviderInfo
import android.database.Cursor
import android.database.MatrixCursor
import android.graphics.Bitmap
import android.graphics.Color
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract.Document
import android.os.SystemClock
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.getValue
import androidx.compose.material3.Text
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import coffee.crema.ui.MainUiState
import coffee.crema.ui.VmHarness
import coffee.crema.ui.components.CremaStepperStyle
import coffee.crema.ui.components.SaverOverlay
import coffee.crema.ui.components.SaverSettingsRows
import coffee.crema.ui.theme.CremaTheme
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.flowOf
import org.junit.After
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowContentResolver
import java.io.File
import java.io.FileNotFoundException
import kotlin.test.assertEquals

@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35], qualifiers = "w390dp-h844dp-port")
class SaverUiTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    @After fun end() = scope.cancel()

    @Test fun `phone settings expose actual sources after selecting photos`() = assertSourceControls(CremaStepperStyle.BareCompact)

    @Test @Config(qualifiers = "w1280dp-h800dp-land")
    fun `tablet settings expose actual sources after selecting photos`() = assertSourceControls(CremaStepperStyle.Bare)

    private fun assertSourceControls(style: CremaStepperStyle) {
        val controller = SaverController(RuntimeEnvironment.getApplication(), scope) { error(it) }
        compose.setContent {
            CremaTheme { Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
                SaverSettingsRows(controller, style)
            } }
        }
        VmHarness.idleUntil("saver loaded") { controller.state.value.ready && !controller.state.value.busy }
        compose.waitForIdle()
        compose.onNodeWithText("Photos").performClick()
        VmHarness.idleUntil("photos selected") { controller.state.value.prefs.background == SaverBackground.Photos && !controller.state.value.busy }
        compose.waitForIdle()
        compose.onNodeWithText("Choose folder").performScrollTo().assertIsDisplayed()
        compose.onNodeWithText("Picked from this device").performScrollTo().assertIsDisplayed()
        compose.onNodeWithText("Picked from Google Photos").performScrollTo().assertIsDisplayed()
        compose.onNodeWithText("Every").performScrollTo().assertIsDisplayed()
    }

    @Test @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun `manager selects multiple private copies and shows unavailable feedback`() {
        val app = RuntimeEnvironment.getApplication()
        val source = Bitmap.createBitmap(80, 60, Bitmap.Config.ARGB_8888)
        source.eraseColor(Color.BLUE)
        val paths = (0..2).map { index ->
            File(app.noBackupFilesDir, "saver/copied/device/${java.util.UUID.randomUUID()}.webp").apply {
                parentFile!!.mkdirs()
                if (index == 2) writeText("unavailable synthetic photo")
                else outputStream().use { source.compress(Bitmap.CompressFormat.WEBP_LOSSY, 85, it) }
            }
        }
        source.recycle()
        val controller = SaverController(app, scope) { error(it) }
        compose.setContent {
            CremaTheme { Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
                SaverSettingsRows(controller, CremaStepperStyle.BareCompact)
            } }
        }
        VmHarness.idleUntil("saver loaded") { controller.state.value.ready && !controller.state.value.busy }
        compose.waitForIdle()
        compose.onNodeWithText("Photos").performClick()
        VmHarness.idleUntil("photos selected") { controller.state.value.prefs.background == SaverBackground.Photos && !controller.state.value.busy }
        compose.waitForIdle()
        compose.onNodeWithText("Manage").performScrollTo().performClick()
        VmHarness.idleUntil("unavailable recorded") { controller.state.value.unavailable.size == 1 }
        compose.onNodeWithContentDescription("Photo 1").performClick()
        compose.onNodeWithContentDescription("Photo 2").performClick()
        compose.onNodeWithText("Remove 2").assertIsDisplayed().performClick()
        VmHarness.idleUntil("selected copies removed") { !controller.state.value.busy && controller.state.value.copies.size == 1 }
        assertEquals(1, paths.count { it.isFile })
        compose.onNodeWithText("Done").performClick()
    }

    @Test fun `overlay tap still dismisses and prior brightness is restored`() {
        val controller = SaverController(RuntimeEnvironment.getApplication(), scope) { error(it) }
        val visible = mutableStateOf(true)
        val clock = MutableStateFlow(SystemClock.elapsedRealtime())
        val window = compose.activity.window
        compose.runOnIdle { window.attributes = window.attributes.apply { screenBrightness = 0.42f } }
        compose.setContent { CremaTheme {
            if (visible.value) SaverOverlay(controller, MainUiState(), flowOf(null), clock, window, onWake = { visible.value = false }, onLeave = {})
        } }
        VmHarness.idleUntil("saver loaded") { controller.state.value.ready && !controller.state.value.busy }
        compose.waitForIdle()
        compose.runOnIdle { controller.update { it.copy(background = SaverBackground.Black, nightOn = false) } }
        VmHarness.idleUntil("black selected") { controller.state.value.prefs.background == SaverBackground.Black && !controller.state.value.busy }
        compose.waitForIdle()
        compose.waitUntil(5_000) { window.attributes.screenBrightness == 0.05f }
        compose.onNode(hasClickAction()).performClick()
        compose.waitForIdle()
        VmHarness.idleUntil("dismiss and restore brightness") { !visible.value && window.attributes.screenBrightness == 0.42f }
        assertEquals(0.42f, window.attributes.screenBrightness)
    }

    @Test @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun `revoked one-photo folder drops the visible frame without waiting for rotation or relisting`() {
        val app = RuntimeEnvironment.getApplication()
        val original = File(app.cacheDir, "synthetic-saver-image.png")
        val image = Bitmap.createBitmap(160, 120, Bitmap.Config.ARGB_8888)
        image.eraseColor(Color.BLUE)
        original.outputStream().use { image.compress(Bitmap.CompressFormat.PNG, 100, it) }
        image.recycle()
        val provider = SinglePhotoProvider(original)
        provider.attachInfo(app, ProviderInfo().apply { authority = "test.documents" })
        ShadowContentResolver.registerProviderInternal("test.documents", provider)
        val tree = Uri.parse("content://test.documents/tree/folder")
        val controller = SaverController(app, scope) { error(it) }
        VmHarness.idleUntil("saver loaded") { controller.state.value.ready && !controller.state.value.busy }
        controller.chooseFolder(controller.pickerToken(), tree)
        VmHarness.idleUntil("folder selected") { !controller.state.value.busy && controller.state.value.folder is FolderListing.Ready }
        compose.setContent {
            CremaTheme {
                val library by controller.state.collectAsStateWithLifecycle()
                SaverPhotoBackground(controller, library, fit = true, intervalMs = 300_000, reduceMotion = true) { visible ->
                    Text(if (visible) "Photo visible" else "Clock fallback")
                }
            }
        }
        VmHarness.idleUntil("one folder photo visible") {
            compose.onAllNodesWithText("Photo visible").fetchSemanticsNodes().isNotEmpty()
        }
        // Revocation deliberately has no document-provider change notification.
        // Neither a 5-minute slide nor a 15-minute re-list may be required.
        val priorLists = provider.listCount
        val cache = File(app.cacheDir, "saver/folder")
        check(cache.listFiles()?.any { it.extension == "webp" } == true)
        app.contentResolver.releasePersistableUriPermission(tree, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        VmHarness.idleUntil("one-photo frame invalidated by grant check", timeoutMs = 7_000) {
            compose.onAllNodesWithText("Clock fallback").fetchSemanticsNodes().isNotEmpty()
        }
        compose.onNodeWithText("Clock fallback").assertIsDisplayed()
        VmHarness.idleUntil("revoked derivative cleared") { cache.listFiles().isNullOrEmpty() }
        assertEquals(priorLists, provider.listCount)
        assertEquals(true, original.exists())
    }

    private class SinglePhotoProvider(private val original: File) : ContentProvider() {
        var listCount = 0
        override fun onCreate() = true
        override fun getType(uri: Uri) = if (uri.lastPathSegment == "sample") "image/png" else Document.MIME_TYPE_DIR
        override fun query(uri: Uri, projection: Array<out String>?, selection: String?, selectionArgs: Array<out String>?, sortOrder: String?): Cursor {
            return if (uri.lastPathSegment == "children") {
                listCount++
                MatrixCursor(arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_MIME_TYPE, Document.COLUMN_LAST_MODIFIED))
                    .apply { addRow(arrayOf<Any>("sample", "image/png", 1L)) }
            } else MatrixCursor(arrayOf(Document.COLUMN_DISPLAY_NAME)).apply { addRow(arrayOf("Synthetic folder")) }
        }
        override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
            if (mode != "r") throw FileNotFoundException("Read only")
            return ParcelFileDescriptor.open(original, ParcelFileDescriptor.MODE_READ_ONLY)
        }
        override fun insert(uri: Uri, values: ContentValues?): Uri? = error("Read only")
        override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<out String>?): Int = error("Read only")
        override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?): Int = error("Read only")
    }

}
