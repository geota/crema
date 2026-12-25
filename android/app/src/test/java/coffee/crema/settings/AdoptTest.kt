package coffee.crema.settings

import coffee.crema.core.CupChanges
import coffee.crema.ui.RemoteFixture
import coffee.crema.ui.MainUiState
import coffee.crema.ui.adopt
import coffee.crema.ui.adoptableChanges
import kotlin.test.Test
import kotlin.test.assertEquals

/** Remote → standalone adoption, pure (spec §7.5, AC-24). */
class AdoptTest {

    private val own = MainUiState(machineSettings = coffee.crema.ui.MachineSettingsUi(qcSteamTempC = 140f, stopOnWeight = false, steamEco = false), activeBeanId = "bean:p", qcGrind = "10", deviceSettings = coffee.crema.ui.DeviceSettingsUi(themeMode = "light"))
    private val cfg = v4Snapshot(own).copy(
        qcSteamTempC = 150f, stopOnWeight = true, steamEco = true, activeBeanId = "bean:s", qcGrind = "15",
        cup = RemoteFixture.hubCupWith(null, CupChanges(dose = 20f, yield = 40f, brewTemp = 94f)),
    )

    @Test
    fun `only adoptable settings the snapshot carries and that differ change`() {
        val changes = adoptableChanges(own, cfg)
        assertEquals(true, Setting.QC_STEAM_TEMP in changes && Setting.STEAM_ECO in changes && Setting.BREW_PARAMS in changes)
        assertEquals(emptySet(), changes.filter { !it.adoptable }.toSet())
        assertEquals(false, Setting.THEME_MODE in changes)
    }

    @Test
    fun `adopting takes the hub's values and keeps personal ones`() {
        val adopted = adopt(own, cfg, adoptableChanges(own, cfg), hasBean = { it == "bean:s" })
        assertEquals(150f, adopted.qcSteamTempC)
        assertEquals(true, adopted.stopOnWeight)
        assertEquals(true, adopted.steamEco)
        assertEquals("15", adopted.qcGrind)
        assertEquals("bean:s", adopted.activeBeanId)
        assertEquals(CupChanges(dose = 20f, yield = 40f, brewTemp = 94f), adopted.brewParams)
        assertEquals("light", adopted.themeMode)
    }

    @Test
    fun `a bean this library doesn't have is cleared`() {
        val adopted = adopt(own, cfg, adoptableChanges(own, cfg), hasBean = { false })
        assertEquals(null, adopted.activeBeanId)
    }

    /** Relay v4 R3b: a v4 snapshot carries every adoptable setting. */
    @Test
    fun `a v4 snapshot carries every adoptable setting`() {
        assertEquals(emptyList(), Setting.entries.filter { it.adoptable && !cfg.carries(it) })
    }
}
