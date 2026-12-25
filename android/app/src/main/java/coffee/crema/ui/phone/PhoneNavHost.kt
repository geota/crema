package coffee.crema.ui.phone

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.currentBackStackEntryAsState
import androidx.navigation.compose.rememberNavController
import coffee.crema.ble.De1BleManager
import coffee.crema.ble.ScaleBleManager
import coffee.crema.ui.BagEmptyDialog
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.NavRestore
import coffee.crema.ui.SyncNavRoute
import coffee.crema.ui.profilesDestination
import coffee.crema.ui.remoteStatus
import coffee.crema.ui.navigateTo
import coffee.crema.ui.components.LeaveGuard
import coffee.crema.ui.components.LocalLeaveGuard
import coffee.crema.ui.components.PhIcon
import coffee.crema.ui.phone.components.CremaBottomNav

/**
 * The handset shell (compact window class): a Scaffold whose bottomBar is the
 * 5-destination [CremaBottomNav], hosting the same routes as the tablet's
 * AppNavHost. The caller (MainActivity) wires each slot to the ViewModel, the
 * same pattern as the tablet host, so this file owns routing + chrome only.
 *
 * It also owns the **app-wide remote status** (issue 10): when this device is
 * a remote, a thin "Connected through <hub>" banner sits above every tab and
 * opens the (hoisted) Devices sheet — Settings/Profiles/Beans no longer look
 * local. The banner lives here, not per-screen, so it can't be missed on a tab.
 *
 * Route classes (mirrors the phone handoff's CremaPhoneNav.kt):
 *  • TOP-LEVEL (bottom bar visible): brew · scale · profiles · beans · history
 *    · settings. Settings is NOT a bottom-bar item — every top bar's gear
 *    navigates to it (its tab row shows no active tab).
 *  • PUSHED full-screen (bottom bar HIDDEN): profile-edit · bean-edit ·
 *    roaster-edit · log-brew · recipe-edit · debug.
 *  • list → detail inside history / settings is INTERNAL screen state (the
 *    bottom bar stays put).
 */
@Composable
fun PhoneNavHost(
    vm: MainViewModel,
    onConnect: (String) -> Unit,
    brewContent: @Composable (onNav: (String) -> Unit) -> Unit,
    scaleContent: @Composable (onNav: (String) -> Unit) -> Unit,
    /** Profiles; `filter` is its nav argument (`recipes` = the recipes only, [NavRestore.PROFILES_PATTERN]). */
    profilesContent: @Composable (onNav: (String) -> Unit, filter: String?) -> Unit,
    beansContent: @Composable (onNav: (String) -> Unit) -> Unit,
    historyContent: @Composable (onNav: (String) -> Unit) -> Unit,
    settingsContent: @Composable (onNav: (String) -> Unit) -> Unit,
    profileEditContent: @Composable (onBack: () -> Unit) -> Unit,
    beanEditContent: @Composable (onBack: () -> Unit) -> Unit,
    roasterEditContent: @Composable (onBack: () -> Unit) -> Unit,
    /** The Brew Log form (issue #10) — pushed full-screen, bottom bar hidden. */
    logBrewContent: @Composable (onBack: () -> Unit) -> Unit,
    /** The guided-brew recipe editor (issue #10 Phase 2) — pushed full-screen. */
    recipeEditContent: @Composable (onBack: () -> Unit) -> Unit,
    debugContent: @Composable () -> Unit,
    /** The route to reopen on first composition (the tablet host's route when
     *  the window shrinks across the 840dp breakpoint); `brew` = start fresh. */
    initialRoute: String = "brew",
    /** Reports the current route so MainActivity can hand it to the tablet host. */
    onRouteChange: (String) -> Unit = {},
    /** Dynamic owning tabs for [initialRoute]'s pushed routes ([NavRestore.owners]). */
    routeOwners: Map<String, String> = emptyMap(),
    /** The pushed add / edit brewing-method dialog (issue #10 feedback). */
    methodEditContent: @Composable (onBack: () -> Unit) -> Unit = {},
    /** The open method dialog's session token (null = none) — the route follows it. */
    methodEditSession: Long? = null,
    /** A route the app asks for (the scale-button pill's "Set up"); opened
     *  once, then [onNavRequestHandled]. */
    navRequest: String? = null,
    onNavRequestHandled: () -> Unit = {},
) {
    val nav = rememberNavController()
    val tabRoutes = setOf("brew", "scale", "profiles", "beans", "history", "settings")

    val backStack by nav.currentBackStackEntryAsState()
    val route = backStack?.destination?.route?.let(NavRestore::baseRoute) ?: "brew"
    val showBottomBar = route in tabRoutes
    // Settings is a top-level destination but not a tab; nothing highlights.
    val activeTab = if (route == "settings") "" else route

    val ui by vm.ui.collectAsStateWithLifecycle()
    val secondary = ui.multiDevice.proxyRole == "secondary"
    var devicesOpen by rememberDevicesSheetOpen(ui)

    // Like the tablet, all ways out of an open editor ask before navigating.
    val leaveGuard = remember { LeaveGuard() }
    val onNav: (String) -> Unit = { dest -> leaveGuard.leaveThen { navigateTo(nav, dest, tabRoutes) } }
    val onBack: () -> Unit = { nav.popBackStack() }

    CompositionLocalProvider(LocalLeaveGuard provides leaveGuard) {
        BagEmptyDialog(ui, vm, onNav)

        Scaffold(
            containerColor = MaterialTheme.colorScheme.background,
            // Each screen's own TopAppBar consumes the status-bar inset; consuming
            // it here too would double the top spacing. The NavigationBar handles
            // the bottom system inset itself.
            contentWindowInsets = WindowInsets(0.dp),
            bottomBar = {
                if (showBottomBar) {
                    CremaBottomNav(active = activeTab, onNav = onNav)
                }
            },
        ) { inner ->
            Column(Modifier.padding(inner).fillMaxSize()) {
                // App-wide authority banner (issue 10). It takes the status-bar inset
                // (so it sits below the system bar); the content Box below then
                // CONSUMES that inset so each screen's own TopAppBar doesn't re-pad
                // and leave a gap under the banner.
                if (secondary) {
                    RemoteBanner(
                        status = ui.remoteStatus().orEmpty(),
                        onClick = { devicesOpen = true },
                        modifier = Modifier.windowInsetsPadding(WindowInsets.statusBars),
                    )
                }
                Box(
                    Modifier
                        .weight(1f)
                        .then(if (secondary) Modifier.consumeWindowInsets(WindowInsets.statusBars) else Modifier),
                ) {
                    NavHost(
                        navController = nav,
                        startDestination = "brew",
                    ) {
                        // ── Top-level destinations (bottom bar visible) ──────────────
                        composable("brew") { brewContent(onNav) }
                        composable("scale") { scaleContent(onNav) }
                        profilesDestination { filter -> profilesContent(onNav, filter) }
                        composable("beans") { beansContent(onNav) }
                        composable("history") { historyContent(onNav) }
                        composable("settings") { settingsContent(onNav) }

                        // ── Pushed editors (full-screen; bottom bar hidden) ──────────
                        composable("profile-edit") { profileEditContent(onBack) }
                        composable("bean-edit") { beanEditContent(onBack) }
                        composable("roaster-edit") { roasterEditContent(onBack) }
                        composable(NavRestore.LOG_BREW) { logBrewContent(onBack) }
                        composable(NavRestore.RECIPE_EDIT) { recipeEditContent(onBack) }
                        composable(NavRestore.METHOD_EDIT) { methodEditContent(onBack) }
                        composable("debug") { debugContent() }
                    }
                    SyncNavRoute(nav, initialRoute, NavRestore.PHONE_ROUTES, onNav, onRouteChange, routeOwners)
                    LaunchedEffect(navRequest) {
                        navRequest?.let { onNav(it); onNavRequestHandled() }
                    }
                    // This is a nested editor, not a request to leave its parent.
                    // The brewing-method dialog opens from inside other pushed
                    // routes (the log form, the recipe editor) and from tabs; it
                    // follows the VM-held draft — pushed once per open session.
                    LaunchedEffect(methodEditSession) {
                        if (methodEditSession != null && nav.currentBackStackEntry?.destination?.route != NavRestore.METHOD_EDIT) {
                            nav.navigate(NavRestore.METHOD_EDIT) { launchSingleTop = true }
                        }
                    }
                }
            }
        }
    }

    // One app-wide Devices sheet, opened by the banner from any tab (the Brew
    // screen keeps its own bluetooth-icon sheet). Stop / Connect directly live here too.
    if (devicesOpen) {
        PhoneDevicesSheet(
            ui = ui,
            connected = ui.bleState == De1BleManager.State.READY,
            scaleConnected = ui.scaleState == ScaleBleManager.State.READY,
            onConnect = onConnect,
            onForgetDe1 = vm::forgetDe1,
            onForgetScale = vm::forgetScale,
            onForgetDoseScale = vm::forgetDoseScale,
            onMirrorFrom = { host, port -> vm.switchToSecondary(host, port); devicesOpen = false },
            onStopMirroring = { vm.switchToNormal(); devicesOpen = false },
            onConnectDirectly = { vm.connectDirectly(); devicesOpen = false },
            onPairAgain = { vm.pairAgain(); devicesOpen = false },
            onAllowLocalNetwork = vm::requestLocalNetwork,
            onRetry = vm::retryReconnectNow,
            onDismiss = { devicesOpen = false },
            grinder = remember(vm) { vm.grinderDeviceHooks() },
        )
    }
}

/**
 * The thin remote status bar shown on every tab while this device is a remote
 * (issue 10) — brand-accent tinted so it reads as an authority state, not an
 * error. [status] is [remoteStatus]: "Connected through <hub>", "Reconnecting
 * to <hub>…" or "<hub> isn't connected to the machine". Taps through to the
 * Devices sheet (Stop / Connect directly).
 */
@Composable
private fun RemoteBanner(
    status: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Surface(
        onClick = onClick,
        color = MaterialTheme.colorScheme.secondaryContainer,
        contentColor = MaterialTheme.colorScheme.onSecondaryContainer,
        modifier = modifier.fillMaxWidth(),
    ) {
        Row(
            Modifier.fillMaxWidth().height(34.dp).padding(horizontal = 16.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            PhIcon("bluetooth", sizeDp = 15)
            Text(
                status,
                style = MaterialTheme.typography.labelMedium.copy(fontWeight = FontWeight.SemiBold, fontSize = 12.5.sp),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            Text(
                "Manage",
                style = MaterialTheme.typography.labelMedium.copy(fontSize = 12.sp),
                color = MaterialTheme.colorScheme.onSecondaryContainer.copy(alpha = 0.7f),
            )
            PhIcon("caret-right", sizeDp = 14)
        }
    }
}
