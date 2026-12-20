package coffee.crema.ui.phone

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.phone.components.*

/*
 * PhoneScaleScreen — Devices on the phone: Scale | Grinder | Milk probe tabs. The Scale tab
 * is direction C of scale-page-redesign.md (#988), shared with the tablet in
 * [coffee.crema.ui.components.ScaleTabContent]: one table of the assigned
 * scales, each row the instrument (weight, status, Tare), one Connect that
 * opens the Scales sheet, and a cog per scale for its settings sheet.
 */

@Composable
fun PhoneScaleScreen(
    vm: MainViewModel,
    onNav: (String) -> Unit,
    onConnect: (String) -> Unit,
) {
    val ui by vm.ui.collectAsStateWithLifecycle()

    Scaffold(
        topBar = {
            CremaPhoneTopBar(
                title = "Devices",
                actions = listOf(BarAction("gear-six") { onNav("settings") }),
            )
        },
        containerColor = MaterialTheme.colorScheme.background,
    ) { outer ->
      // Devices (#488): Scale | Grinder | Milk probe, underline tabs like Beans' Bags | Roasters.
      Column(Modifier.padding(outer).fillMaxSize()) {
        PhoneTabs(
            options = listOf("scale" to "Scale", "grinder" to "Grinder", "probe" to "Milk probe"),
            value = ui.devicesTab,
            onChange = vm::openDevicesTab,
        )
        if (ui.devicesTab == "grinder") {
            Column(
                Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = CremaEdge, vertical = 12.dp),
            ) {
                coffee.crema.ui.screens.DevicesGrinderContent(vm, ui, wide = false)
                Spacer(Modifier.height(24.dp))
            }
            return@Scaffold
        }
        if (ui.devicesTab == "probe") {
            coffee.crema.ui.components.MilkProbeCard(ui, onConnect, Modifier.padding(horizontal = CremaEdge, vertical = 12.dp))
            return@Scaffold
        }
        // Direction C (#988): the table of scales, each row the instrument.
        coffee.crema.ui.components.ScaleTabContent(
            vm = vm,
            ui = ui,
            wide = false,
            onConnect = onConnect,
            modifier = Modifier.fillMaxSize().padding(horizontal = CremaEdge).padding(top = 12.dp),
        )
      }
    }
}
