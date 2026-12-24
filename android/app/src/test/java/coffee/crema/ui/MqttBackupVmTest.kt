package coffee.crema.ui

import android.app.Application
import androidx.lifecycle.ViewModelStore
import coffee.crema.mqtt.MqttSecret
import coffee.crema.mqtt.MqttShellSettings
import coffee.crema.mqtt.MqttSignIn
import coffee.crema.mqtt.MqttTrust
import coffee.crema.mqtt.forBackup
import coffee.crema.mqtt.mqttSettingsFromBackup
import coffee.crema.mqtt.sealedWith
import coffee.crema.security.DeviceSecretBox
import coffee.crema.security.FakeKeystore
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import java.util.Base64
import java.util.zip.ZipInputStream
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The MQTT settings in a backup (#1296): this shell's own, never the
 * password; and a restore never turns MQTT or commands on, or connects.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class, sdk = [35])
class MqttBackupVmTest {
    private val store = ViewModelStore()
    private val password = "pw-placeholder-7f3k"

    @After fun clear() = VmHarness.end(store)

    private fun started(): MainViewModel {
        val vm = VmHarness.build(store)
        VmHarness.idle()
        VmHarness.awaitStartupLoaded(vm)
        return vm
    }

    private val mine = MqttShellSettings(
        enabled = true, host = "broker.local", tls = true, port = 8883, foundHere = true,
        trusted = MqttTrust("broker.local", 8883, "AA:BB"), signIn = MqttSignIn.Own, username = "placeholder-user",
        publish = MqttShellSettings.DEFAULT_PUBLISH.copy(commands = true, live = true, baseTopic = "kitchen"),
    )

    /**
     * A device publishing as [mine], commands on, with [kept] as its broker
     * password in `mqtt.json`. Robolectric has no Android keystore: a clear
     * one is read into memory, and a sealed one is held unopened.
     */
    private fun setUp(kept: String = password): MainViewModel {
        val files = VmHarness.app().filesDir
        File(files, "mqtt-settings.json").writeText(coreJson.encodeToString(MqttShellSettings.serializer(), mine))
        File(files, "mqtt.json").writeText(coreJson.encodeToString(MqttSecret.serializer(), MqttSecret(password = kept, broker = mine.broker)))
        val vm = started()
        VmHarness.idleUntil("the MQTT settings") { vm.mqtt.settings.value == mine }
        return vm
    }

    private fun members(zip: ByteArray): String = ZipInputStream(zip.inputStream()).use { z ->
        generateSequence { z.nextEntry }.joinToString("\n") { "${it.name}\n${z.readBytes().decodeToString()}" }
    }

    private fun bundle(mqtt: String, shell: String = "android") = listOf(
        """{"kind":"crema-backup/v1","createdAt":1,"beanCount":0}""",
        """{"kind":"settings","_shell":"$shell","common":{"maxShotDurationS":45},"mqtt":$mqtt}""",
    ).joinToString("\n").toByteArray()

    private val other = """{"enabled":true,"host":"other.local","port":1884,"signIn":"own","username":"u","password":"$password",""" +
        """"trusted":{"host":"other.local","port":1884,"fingerprint":"CC"},"foundHere":true,"publish":{"commands":true,"discovery":false}}"""

    @Test
    fun `the backup file has the settings, and no password in any form`() {
        val vm = setUp()
        assertEquals(password, VmHarness.onMain("the kept password") { vm.mqtt.keptPassword(mine.signIn, mine.broker) })
        val file = members(assertNotNull(VmHarness.backupBytes(vm)))
        val bytes = password.toByteArray()
        for (form in listOf(password, Base64.getEncoder().withoutPadding().encodeToString(bytes), bytes.joinToString("") { "%02x".format(it) })) {
            assertFalse(form in file, "the backup holds a form of the password")
        }
        val line = file.lines().first { "\"kind\":\"settings\"" in it }
        val mqtt = coreJson.parseToJsonElement(line).jsonObject["mqtt"]!!.jsonObject
        // Not whether it's on, the certificate trusted here or how it was found.
        assertEquals(setOf("host", "port", "tls", "signIn", "username", "publish"), mqtt.keys)
        assertEquals("broker.local", mqtt["host"]!!.jsonPrimitive.content)
    }

    @Test
    fun `nor the sealed password`() {
        val sealed = assertNotNull(MqttSecret(password = password).sealedWith(DeviceSecretBox.create(FakeKeystore())).password)
        val vm = setUp(sealed)
        assertTrue(sealed in File(VmHarness.app().filesDir, "mqtt.json").readText())
        val file = members(assertNotNull(VmHarness.backupBytes(vm)))
        assertTrue("placeholder-user" in file)
        assertFalse(sealed in file || sealed.substringAfter(':') in file)
    }

    @Test
    fun `a restore turns MQTT off, connects to nothing and turns no commands on`() {
        val vm = started()
        VmHarness.restore(vm, bundle(other), MainViewModel.RestoreMode.WIPE)
        val s = vm.mqtt.settings.value
        assertEquals("other.local" to 1884, s.host to s.port)
        assertEquals("u", s.username)
        assertFalse(s.enabled)
        assertFalse(s.publish.commands)
        assertFalse(s.publish.discovery)
        assertNull(s.trusted)
        assertFalse(s.foundHere)
        assertEquals(coffee.crema.mqtt.MqttLinkStatus.Off, vm.mqtt.link.status.value)
        assertNull(vm.mqtt.waiting.value)
    }

    @Test
    fun `its own backup comes back over a running MQTT, off`() {
        val vm = setUp()
        val backup = assertNotNull(VmHarness.backupBytes(vm))
        VmHarness.restore(vm, backup, MainViewModel.RestoreMode.WIPE)
        // The certificate this device trusted for this broker stays trusted, and commands were on here for it.
        assertEquals(mine.copy(enabled = false), vm.mqtt.settings.value)
        assertEquals(coffee.crema.mqtt.MqttLinkStatus.Off, vm.mqtt.link.status.value)
    }

    @Test
    fun `another app's settings, none, and a merge over ones set up here change nothing`() {
        val vm = setUp()
        VmHarness.restore(vm, bundle(other, shell = "web"), MainViewModel.RestoreMode.WIPE)
        VmHarness.restore(vm, bundle("null"), MainViewModel.RestoreMode.WIPE)
        assertEquals(45f, vm.ui.value.maxShotDurationS)
        assertEquals(mine, vm.mqtt.settings.value)
        VmHarness.restore(vm, bundle(other), MainViewModel.RestoreMode.MERGE)
        assertEquals(mine, vm.mqtt.settings.value)
    }

    @Test
    fun `a bad field reads as its default, and the rest as written`() {
        val read = mqttSettingsFromBackup(
            coreJson.parseToJsonElement(
                """{"host":"broker.local","port":"none","tls":7,"signIn":"magic","publish":{"live":"maybe","discovery":false}}""",
            ).jsonObject,
            coreJson,
        )
        assertEquals(MqttShellSettings(host = "broker.local", publish = MqttShellSettings.DEFAULT_PUBLISH.copy(discovery = false)), read)
        // A host with a sign-in in it is neither written nor read.
        assertNull(MqttShellSettings(host = "user:$password@broker.local").forBackup(coreJson))
        assertEquals("", mqttSettingsFromBackup(JsonObject(mapOf("host" to kotlinx.serialization.json.JsonPrimitive("user:$password@broker.local"))), coreJson).host)
        assertTrue(MqttShellSettings(enabled = true).forBackup(coreJson) == null, "never set up")
    }
}
