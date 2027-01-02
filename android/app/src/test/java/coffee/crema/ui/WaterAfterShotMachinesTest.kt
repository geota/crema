package coffee.crema.ui

import coffee.crema.BuildConfig
import coffee.crema.core.CremaBridge
import coffee.crema.core.NotificationSource
import coffee.crema.core.RecipeRunView
import coffee.crema.core.WaterFollowSetting
import java.io.File
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertTrue
import kotlin.test.fail

/**
 * A DE1 that Crema can start hasn't passed its test of the hot water after a
 * shot (#864), so no build but the nightly shows its row or lets it follow
 * there, whatever the setting says. One started at its group head has it in
 * every build. The nightly may try the rest: it tells the core so once, from a
 * fact of the build, which nothing stored can change. The web's twin is
 * `water-after-shot-machines.vitest.ts`; the web has no such build.
 */
class WaterAfterShotMachinesWaterAfterShotTest {
    private fun mmr(address: Int, value: Int) = ByteArray(20).also {
        it[1] = (address shr 16).toByte(); it[2] = (address shr 8).toByte(); it[3] = address.toByte()
        it[4] = value.toByte(); it[5] = (value shr 8).toByte()
    }

    @Test
    fun `unless a build may try more, only a DE1 started at its group head gets the row and the water`() {
        val recipe = """{"doc":{"v":1,"id":"recipe:t","name":"Test","createdAt":1,"updatedAt":1,"steps":[
            {"id":"s_shot0001","kind":"shot","profile":{"type":"profile","id":"profile:latte","name":"Latte"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}},
            {"id":"s_water001","kind":"water","amount":{"mode":"grams","value":109},"tempC":85}]}}"""
        // One that the app starts, and one that starts at its group head.
        for ((groupHead, offered) in listOf(0 to false, 3 to true)) {
            val bridge = CremaBridge()
            bridge.setWaterFollow(true)
            bridge.onNotification(NotificationSource.DE1_MMR_READ, mmr(0x80000C, 1), 0uL)
            bridge.onNotification(NotificationSource.DE1_MMR_READ, mmr(0x800010, 1359), 0uL)
            bridge.onNotification(NotificationSource.DE1_MMR_READ, mmr(0x80381C, groupHead), 0uL)
            assertEquals(offered, coreJson.decodeFromString(WaterFollowSetting.serializer(), bridge.waterFollowSettingJson()).shown, "$groupHead")
            assertEquals(offered, coreJson.decodeFromString(RecipeRunView.serializer(), bridge.recipeReadyViewJson(recipe)).waterFollow != null, "$groupHead")
        }
    }

    private val app: File = listOf(".", "app").map(::File).firstOrNull { File(it, "src/shipped").isDirectory }
        ?: fail("Can't find the app module from ${File(".").absolutePath}")

    @Test
    fun `this build may not`() {
        assertFalse(BuildConfig.MAY_TRY_UNTESTED_WATER)
    }

    @Test
    fun `the nightly build type alone sets it`() {
        val gradle = File(app, "build.gradle.kts").readText()
        val field = Regex("""buildConfigField\("boolean", "MAY_TRY_UNTESTED_WATER", "(\w+)"\)""")
        assertEquals(listOf("false", "true"), field.findAll(gradle).map { it.groupValues[1] }.toList())
        assertEquals(2, Regex("MAY_TRY_UNTESTED_WATER").findAll(gradle).count(), "set in no other way")
        val on = gradle.indexOf(""""MAY_TRY_UNTESTED_WATER", "true"""")
        assertTrue(gradle.indexOf("create(\"nightly\")") in 0 until on, "after nightly begins")
        assertTrue(on < gradle.indexOf("sourceSets {"), "and before the build types end")
        assertFalse("create(" in gradle.substring(gradle.indexOf("create(\"nightly\")") + 1, on), "in no later build type")
    }

    @Test
    fun `the app tells the core once, only from that fact`() {
        // The generated bindings declare it; the app's own code calls it.
        val calls = File(app, "src").walkTopDown()
            .filter { it.extension == "kt" && "src${File.separator}test" !in it.path }
            .flatMap { f -> f.readLines().filter { "setMayTryUntestedWater(" in it && "fun " !in it }.map { f.name to it.trim() } }
            .toList()
        assertEquals(
            listOf("MainViewModel.kt" to "if (coffee.crema.BuildConfig.MAY_TRY_UNTESTED_WATER) bridge.setMayTryUntestedWater(true)"),
            calls,
        )
    }
}
