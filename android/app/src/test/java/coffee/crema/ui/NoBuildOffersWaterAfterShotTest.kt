package coffee.crema.ui

import coffee.crema.core.CremaBridge
import coffee.crema.core.NotificationSource
import coffee.crema.core.RecipeRunView
import coffee.crema.core.WaterFollowSetting
import java.io.File
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.fail

/**
 * No kind of DE1 has passed its test of the hot water after a shot (#864), so
 * no build shows its row or lets it follow, whatever the setting says. The
 * web's twin is `no-water-after-shot.vitest.ts`.
 */
class NoBuildOffersWaterAfterShotTest {
    private fun mmr(address: Int, value: Int) = ByteArray(20).also {
        it[1] = (address shr 16).toByte(); it[2] = (address shr 8).toByte(); it[3] = address.toByte()
        it[4] = value.toByte(); it[5] = (value shr 8).toByte()
    }

    @Test
    fun `no DE1 gets the row or the water, with the setting on`() {
        val recipe = """{"doc":{"v":1,"id":"recipe:t","name":"Test","createdAt":1,"updatedAt":1,"steps":[
            {"id":"s_shot0001","kind":"shot","profile":{"type":"profile","id":"profile:latte","name":"Latte"},"doseG":18,"yieldTarget":{"mode":"grams","value":36}},
            {"id":"s_water001","kind":"water","amount":{"mode":"grams","value":109},"tempC":85}]}}"""
        // One that the app starts, and one that starts at its group head.
        for (groupHead in listOf(0, 3)) {
            val bridge = CremaBridge()
            bridge.setWaterFollow(true)
            bridge.onNotification(NotificationSource.DE1_MMR_READ, mmr(0x80000C, 1), 0uL)
            bridge.onNotification(NotificationSource.DE1_MMR_READ, mmr(0x800010, 1359), 0uL)
            bridge.onNotification(NotificationSource.DE1_MMR_READ, mmr(0x80381C, groupHead), 0uL)
            assertFalse(coreJson.decodeFromString(WaterFollowSetting.serializer(), bridge.waterFollowSettingJson()).shown, "$groupHead")
            assertNull(coreJson.decodeFromString(RecipeRunView.serializer(), bridge.recipeReadyViewJson(recipe)).waterFollow, "$groupHead")
        }
    }

    /** The core's one way past that is for a trial build, and there is none. */
    @Test
    fun `nothing in the app or its bridge can ask for it`() {
        val src = listOf("src", "app/src").map(::File).firstOrNull { File(it, "shipped").isDirectory }
            ?: fail("Can't find the app's sources from ${File(".").absolutePath}")
        val says = src.walkTopDown().filter { it.extension == "kt" && it.name != "NoBuildOffersWaterAfterShotTest.kt" }
            .filter { "MayTryUntestedWater" in it.readText() }.map { it.name }.toList()
        assertEquals(emptyList(), says)
        assertEquals(emptyList(), CremaBridge::class.java.methods.map { it.name }.filter { "UntestedWater" in it })
    }
}
