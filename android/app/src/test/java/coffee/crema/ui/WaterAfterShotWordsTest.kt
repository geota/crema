package coffee.crema.ui

import coffee.crema.core.MmrRegister
import coffee.crema.core.StartPolicy
import coffee.crema.ui.screens.ghcStatus
import kotlin.test.Test
import kotlin.test.assertEquals

/** Settings says when hot water starts without the press at the group head: on firmware 1359 or newer. */
class WaterAfterShotWordsTest {
    private fun words(build: UInt, ghc: UInt = 3u, policy: StartPolicy = StartPolicy.GroupHeadOnly) = ghcStatus(
        MainUiState(
            startPolicy = policy,
            de1Device = De1DeviceUi(de1MachineInfo = mapOf(MmrRegister.GhcInfo to ghc, MmrRegister.FirmwareVersion to build, MmrRegister.MachineModel to 1u)),
        ),
    ).second

    @Test
    fun onlyAGroupHeadOn1359OrNewerHasTheException() {
        val press = "Shots, steam, water and flush start at the group head: a tap in Crema lights the button there, then press it (a UL safety limit, set by the firmware)."
        val exception = " Hot water is the exception: for 5 seconds after a shot, a tap in Crema starts it at once."
        for (build in listOf(1333u, 1358u, 1363u)) assertEquals(press, words(build), "$build")
        for (build in listOf(1359u, 1360u)) assertEquals(press + exception, words(build), "$build")
        assertEquals("No group head controller is fitted to this machine.", words(1359u, ghc = 0u, policy = StartPolicy.AppStart))
    }
}
