package coffee.crema.ui

import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import coffee.crema.ui.components.LeaveGuard
import coffee.crema.ui.components.LocalLeaveGuard
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.rememberNavController

/**
 * The app shell: the six rail destinations + two pushed editors from the
 * prototype's nav graph (`prototype/tablet/prototype.jsx`), plus a `debug` route
 * that hosts the Phase-0 readout so the live BLE path stays reachable during M0.
 *
 * Each rail screen renders its own [CremaNavigationRail] (the prototype pattern),
 * so this host only owns routing — not chrome. Connection state + the
 * connect/disconnect action are threaded down so the rail's DE1 / Scale pips are
 * live on every screen.
 *
 * @param machineConnected whether the DE1 link is READY (drives the rail pip).
 * @param scaleConnected whether the scale link is READY (drives the rail pip).
 * @param onRailConnect tap on a rail pip: `"machine"` / `"scale"` → connect or
 *   disconnect that device (the caller is permission-wrapped).
 * @param debugContent the Phase-0 readout, hosted at the `debug` route.
 * @param topBar an app-wide strip above every route (the remote status chip),
 *   given this host's `onNav`; empty draws nothing.
 */
@Composable
fun AppNavHost(
    machineConnected: Boolean,
    scaleConnected: Boolean,
    onRailConnect: (String) -> Unit,
    /** The live Brew dashboard (the start destination). Receives the nav-rail
     *  `onNav` from this host while the caller binds the ViewModel + connect. */
    brewContent: @Composable (onNav: (String) -> Unit) -> Unit,
    /** The live Profiles library, wired to the ViewModel by the caller. */
    /** Profiles; `filter` is its nav argument (`recipes` = the recipes only, [NavRestore.PROFILES_PATTERN]). */
    profilesContent: @Composable (onNav: (String) -> Unit, filter: String?) -> Unit,
    /** The live Beans library, wired to the ViewModel by the caller. */
    beansContent: @Composable (onNav: (String) -> Unit) -> Unit,
    /** The live History (shot log), wired to the ViewModel by the caller. */
    historyContent: @Composable (onNav: (String) -> Unit) -> Unit,
    /** The live Scale screen. Receives the nav-rail `onNav` from this host (it
     *  needs the nav controller) while the caller binds the ViewModel + connect. */
    scaleContent: @Composable (onNav: (String) -> Unit) -> Unit,
    /** The live Settings screen, wired to the ViewModel by the caller. */
    settingsContent: @Composable (onNav: (String) -> Unit) -> Unit,
    /** The bean editor (pushed `bean-edit` route); receives the host's back action. */
    beanEditContent: @Composable (onBack: () -> Unit) -> Unit,
    /** The profile editor (pushed `profile-edit` route); receives the host's back action. */
    profileEditContent: @Composable (onBack: () -> Unit) -> Unit,
    debugContent: @Composable () -> Unit,
    /** The route to reopen on first composition (the phone host's route when
     *  the window grows across the 840dp breakpoint); `brew` = start fresh. */
    initialRoute: String = "brew",
    /** Reports the current route so MainActivity can hand it to the phone host. */
    onRouteChange: (String) -> Unit = {},
    /** Dynamic owning tabs for [initialRoute]'s pushed routes ([NavRestore.owners]). */
    routeOwners: Map<String, String> = emptyMap(),
    topBar: @Composable (onNav: (String) -> Unit) -> Unit = {},
    /** A route the app asks for (the scale-button pill's "Set up"); opened
     *  once, then [onNavRequestHandled]. */
    navRequest: String? = null,
    onNavRequestHandled: () -> Unit = {},
    /** Drawn above the routes, inside the host's [LeaveGuard]: the sheets
     *  (an editor among them) a tab hosts over every route. */
    extra: @Composable () -> Unit = {},
) {
    val nav = rememberNavController()
    // Rail destinations replace one another (single-top, no back-stack buildup);
    // editors + debug are pushed on top and pop back. Full tab state-saving is a
    // later polish item.
    // Rail destinations: the standard bottom-nav pattern — single-top, save the
    // outgoing tab's state and pop back to the start so the back stack doesn't
    // grow as tabs are visited; pushed editors/debug just navigate normally.
    val railRoutes = setOf("brew", "profiles", "beans", "history", "scale", "settings")
    // Every way this host navigates (a tab, the remote status chip, a route
    // the app asks for) asks an open editor first (#684).
    val leaveGuard = remember { LeaveGuard() }
    val onNav: (String) -> Unit = { dest -> leaveGuard.leaveThen { navigateTo(nav, dest, railRoutes) } }
    val onBack: () -> Unit = { nav.popBackStack() }

    CompositionLocalProvider(LocalLeaveGuard provides leaveGuard) {
        Column(Modifier.fillMaxSize()) {
            topBar(onNav)
            Box(Modifier.weight(1f)) {
                NavHost(navController = nav, startDestination = "brew") {
                    // The hero dashboard, wired to live VM telemetry by the caller.
                    composable("brew") { brewContent(onNav) }
                    profilesDestination { filter -> profilesContent(onNav, filter) }
                    composable("beans") { beansContent(onNav) }
                    composable("history") { historyContent(onNav) }
                    // The fully-designed exemplar, wired to live VM state by the caller.
                    composable("scale") { scaleContent(onNav) }
                    composable("settings") { settingsContent(onNav) }
                    composable("profile-edit") { profileEditContent(onBack) }
                    composable("bean-edit") { beanEditContent(onBack) }
                    composable("debug") { debugContent() }
                }
            }
        }
        extra()
    }
    SyncNavRoute(nav, initialRoute, NavRestore.TABLET_ROUTES, onNav, onRouteChange, routeOwners)
    LaunchedEffect(navRequest) {
        navRequest?.let { onNav(it); onNavRequestHandled() }
    }
}

/** A tab replaces the last one; anything else is pushed. */
internal fun navigateTo(nav: androidx.navigation.NavHostController, dest: String, railRoutes: Set<String>) {
    nav.navigate(dest) {
        launchSingleTop = true
        if (NavRestore.baseRoute(dest) in railRoutes) {
            popUpTo(nav.graph.startDestinationId) { saveState = true }
            // A tab with arguments (`profiles?filter=recipes`) opens fresh on them.
            restoreState = NavRestore.restoresState(dest)
        }
    }
}
