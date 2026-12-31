package coffee.crema.ui.components

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import coffee.crema.core.MqttSettings
import coffee.crema.mqtt.MqttCore
import coffee.crema.mqtt.MqttFoundBroker
import coffee.crema.mqtt.MqttLinkStatus
import coffee.crema.mqtt.MqttSetup
import coffee.crema.mqtt.MqttSetupState
import coffee.crema.mqtt.MqttSetupStep
import coffee.crema.mqtt.MqttShellSettings
import coffee.crema.mqtt.MqttSignIn
import coffee.crema.mqtt.MqttStatusLine
import coffee.crema.mqtt.MqttTone
import coffee.crema.mqtt.mqttStatusLine
import coffee.crema.ui.MainUiState
import coffee.crema.ui.MainViewModel
import coffee.crema.ui.remoteHubLabel
import coffee.crema.ui.shareText
import coffee.crema.ui.theme.CremaTheme
import coffee.crema.ui.theme.JetBrainsMono
import kotlinx.coroutines.delay

/*
 * Settings › Sharing › Home automation (#827): the page and its setup sheet,
 * one set for both shells. [group] is the shell's own titled card.
 */

internal const val HOME_AUTOMATION_SUB =
    "Publish the DE1 to your own MQTT broker. Works with Home Assistant, openHAB, Node-RED, ioBroker, Homey, Homebridge and anything else that speaks MQTT."

private const val DISCOVERY_SUB =
    "The DE1 appears in Home Assistant by itself, with the entity names the DE1 dashboard card expects. Off: plain topics, for openHAB, Node-RED or your own YAML."

private const val COMMANDS_WENT_OFF = "Commands are off for this broker. Turn them on again if you want them here."

internal const val TAG_MQTT_MASTER = "mqtt-master"
internal const val TAG_MQTT_COMMANDS = "mqtt-commands"
internal const val TAG_MQTT_DISCOVERY = "mqtt-discovery"
internal const val TAG_MQTT_PASSWORD = "mqtt-password"

@Composable
internal fun HomeAutomationPage(vm: MainViewModel, ui: MainUiState, group: @Composable (title: String, content: @Composable () -> Unit) -> Unit) {
    if (ui.mirror != null) {
        val hub = ui.remoteHubLabel()
        group("Home automation") {
            CremaSettingsRow(
                "Set this up on $hub",
                "This device is a remote of $hub, and only the device that holds the DE1 publishes it. One DE1 is one device in your hub: change the MQTT settings there.",
                last = true,
            )
        }
        return
    }
    val s by vm.mqtt.settings.collectAsStateWithLifecycle()
    val sheet by vm.mqttSetup.state.collectAsStateWithLifecycle()
    val setUp = s.host.isNotBlank()

    MqttHero(vm, s, rememberMqttLine(vm, s), setUp)
    if (setUp) group("Broker") {
        CremaSettingsRow("Broker", "${s.host}, port ${s.port}.") {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                if (s.foundHere && !LocalSettingsRowDense.current) CremaSettingsPill("Found on this network")
                CremaButton(onClick = { vm.openMqttSetup() }, variant = CremaButtonVariant.Outlined, label = "Change")
            }
        }
        CremaSettingsRow("Sign-in", signInLine(s)) {
            CremaButton(
                onClick = { vm.openMqttSetup(MqttSetupStep.SignIn) },
                variant = CremaButtonVariant.Outlined,
                label = if (s.signIn == MqttSignIn.Generated) "Show setup" else "Change",
            )
        }
        CremaSettingsRow("Encryption", encryptionLine(s), stacked = LocalSettingsRowDense.current) {
            // Another encryption is another way to reach the broker: confirmed in the sheet before the password goes there.
            EncryptionChoice(s.tls) { if (it != s.tls) vm.openMqttSetup(tls = it) }
        }
        LockLine("The password is sealed by this device’s Android Keystore. It never goes into backups, logs, Bluetooth captures or to your other devices.")
    }
    group("What is published") {
        PublishedRows(s.publish) { change -> vm.mqtt.update { it.copy(publish = change(it.publish)) } }
    }
    group("Commands from your hub") {
        CremaSettingsRow(
            "Allow commands from your hub",
            "Wake and sleep the DE1, and pick one of your favorite profiles or recipes, never mid-shot. A recipe it picks waits for you to start it. Nothing that pours: shots, steam, water and flush stay at the machine.",
            last = true,
        ) {
            CommandsSwitch(vm, s)
        }
    }
    Box(Modifier.padding(horizontal = if (LocalSettingsRowDense.current) 20.dp else 4.dp)) {
        Small("Works while Crema is open, or while it keeps the DE1 connected in the background (Machine › Keep connected in the background, on charge).")
    }

    sheet?.let { MqttSetupSheet(vm, vm.mqttSetup, it, s) }
}

/** The hero's words now, with a clock while it counts down to a retry. */
@Composable
private fun rememberMqttLine(vm: MainViewModel, s: MqttShellSettings): MqttStatusLine {
    val status by vm.mqtt.link.status.collectAsStateWithLifecycle()
    val waiting by vm.mqtt.waiting.collectAsStateWithLifecycle()
    val last by vm.mqtt.link.lastCommand.collectAsStateWithLifecycle()
    val lost by vm.mqtt.passwordLost.collectAsStateWithLifecycle()
    var now by remember { mutableStateOf(System.currentTimeMillis()) }
    LaunchedEffect(status) {
        while (status is MqttLinkStatus.Retrying) {
            now = System.currentTimeMillis()
            delay(1000)
        }
    }
    val time = android.text.format.DateFormat.getTimeFormat(LocalContext.current)
    return mqttStatusLine(s, status, waiting, last, lost, now) { time.format(java.util.Date(it)) }
}

@Composable
private fun MqttHero(vm: MainViewModel, s: MqttShellSettings, line: MqttStatusLine, setUp: Boolean) {
    val dense = LocalSettingsRowDense.current
    val waiting by vm.mqtt.waiting.collectAsStateWithLifecycle()
    val tone = toneColor(line.tone)
    val words: @Composable (Modifier) -> Unit = { modifier ->
        Row(modifier, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            Box(Modifier.size(10.dp).background(tone, CircleShape))
            StatusWords(line)
        }
    }
    val actions: @Composable () -> Unit = {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            if (!setUp) {
                CremaButton(onClick = { vm.openMqttSetup() }, label = "Set up")
            } else {
                // While it waits for the DE1 or a password, trying the broker does nothing.
                if (s.enabled && waiting == null) CremaButton(onClick = vm.mqtt::reconnect, variant = CremaButtonVariant.Outlined, icon = "plugs-connected", label = "Test")
                CremaSwitch(
                    s.enabled,
                    // Off takes the entities out of Home Assistant (spec, "Turning it off").
                    { on -> vm.mqtt.update(remove = !on) { it.copy(enabled = on) } },
                    Modifier.testTag(TAG_MQTT_MASTER),
                )
            }
        }
    }
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        CremaCard(
            Modifier.fillMaxWidth().padding(horizontal = if (dense) 16.dp else 0.dp, vertical = if (dense) 8.dp else 0.dp),
            shape = MaterialTheme.shapes.large,
            border = BorderStroke(1.dp, if (line.tone == MqttTone.Idle) MaterialTheme.colorScheme.outlineVariant else tone.copy(alpha = 0.35f)),
        ) {
            if (dense) {
                Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    words(Modifier.fillMaxWidth())
                    Box(Modifier.align(Alignment.End)) { actions() }
                }
            } else {
                Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 18.dp), verticalAlignment = Alignment.CenterVertically) {
                    words(Modifier.weight(1f).padding(end = 16.dp))
                    actions()
                }
            }
        }
        Box(Modifier.padding(horizontal = if (dense) 16.dp else 0.dp)) { CertificateQuestion(vm) }
    }
}

/**
 * "Compare the certificate", while the link waits for that answer; it closes
 * by itself when the link moves on. Trusting a changed certificate is never
 * the default button.
 */
@Composable
private fun CertificateQuestion(vm: MainViewModel) {
    val status by vm.mqtt.link.status.collectAsStateWithLifecycle()
    val question = status as? MqttLinkStatus.Untrusted ?: return
    var open by remember(question) { mutableStateOf(false) }
    CremaButton(onClick = { open = true }, variant = CremaButtonVariant.Outlined, label = "Compare the certificate")
    if (!open) return
    val close = { open = false }
    val trust = {
        open = false
        vm.mqtt.trust(question)
    }
    val how = "Compare it with the fingerprint on the broker itself: openssl x509 -noout -fingerprint -sha256 -in your certificate file."
    val at = "${question.host}:${question.port}"
    val before = question.trusted
    if (before == null) {
        CremaConfirmDialog(
            title = "Trust this certificate?",
            body = "Android can’t vouch for the certificate $at shows. That is usual for a self-signed one. Nothing was sent yet. $how",
            confirmLabel = "Trust",
            cancelLabel = "Not now",
            onConfirm = trust,
            onDismiss = close,
            extra = { Fingerprint("SHA-256", question.fingerprint) },
        )
    } else {
        CremaConfirmDialog(
            title = "The certificate changed",
            body = "$at shows another certificate than the one you trusted. If you didn’t replace it, something else may be answering for your broker. Nothing was sent. $how",
            confirmLabel = "Don’t trust it",
            cancelLabel = "Trust the new one",
            onConfirm = close,
            onDismiss = close,
            onCancel = trust,
            extra = {
                Fingerprint("Trusted before (SHA-256)", before)
                Fingerprint("Now (SHA-256)", question.fingerprint)
            },
        )
    }
}

@Composable
private fun Fingerprint(label: String, fingerprint: String) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Small(label)
        SelectionContainer {
            // Four rows of eight pairs, to compare by eye.
            Text(
                fingerprint.split(':').chunked(8).joinToString("\n") { it.joinToString(":") },
                style = MaterialTheme.typography.bodyMedium.copy(fontFamily = JetBrainsMono),
                color = MaterialTheme.colorScheme.onSurface,
            )
        }
    }
}

@Composable
private fun StatusWords(line: MqttStatusLine) {
    Column(Modifier.semantics { liveRegion = LiveRegionMode.Polite }, verticalArrangement = Arrangement.spacedBy(3.dp)) {
        Text(line.title, style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.onSurface)
        line.detail?.let { Small(it) }
    }
}

@Composable
private fun toneColor(tone: MqttTone) = when (tone) {
    MqttTone.Ok -> CremaTheme.telemetry.success
    MqttTone.Bad -> MaterialTheme.colorScheme.error
    MqttTone.Idle -> MaterialTheme.colorScheme.onSurfaceVariant
}

private fun signInLine(s: MqttShellSettings): String = when (s.signIn) {
    MqttSignIn.Generated -> "User ${MqttShellSettings.GENERATED_USERNAME} with a password Crema made. Paste it into your broker once."
    MqttSignIn.Own -> "User ${s.username} with your own password."
    MqttSignIn.None -> "No sign-in: anyone on your network can use this broker."
}

private fun encryptionLine(s: MqttShellSettings): String {
    val trusted = s.trustedFingerprint
    return when {
        !s.tls -> "Not encrypted. Plain TCP only on your own network."
        trusted != null -> "TLS with the broker’s certificate you trusted (SHA-256 ${shortFingerprint(trusted)})."
        else -> "TLS. A certificate Android doesn’t trust is only used once you confirm its fingerprint."
    }
}

/** `4F:1A…9C`: enough to tell two apart in a line; the trust question shows it whole. */
internal fun shortFingerprint(fingerprint: String): String =
    if (fingerprint.length <= 11) fingerprint else "${fingerprint.take(5)}…${fingerprint.takeLast(2)}"

@Composable
private fun EncryptionChoice(tls: Boolean, onChange: (Boolean) -> Unit) = CremaSegmentedButton(
    options = listOf(SegOption("off", "Off"), SegOption("tls", "TLS")),
    value = if (tls) "tls" else "off",
    onChange = { onChange(it == "tls") },
)

@Composable
private fun CommandsSwitch(vm: MainViewModel, s: MqttShellSettings) = CremaSwitch(
    s.publish.commands,
    { on -> vm.mqtt.update { it.copy(publish = it.publish.copy(commands = on)) } },
    Modifier.testTag(TAG_MQTT_COMMANDS),
)

@Composable
private fun PublishedRows(p: MqttSettings, publish: ((MqttSettings) -> MqttSettings) -> Unit) {
    CremaSettingsRow("Home Assistant discovery", DISCOVERY_SUB) {
        CremaSwitch(p.discovery, { on -> publish { it.copy(discovery = on) } }, Modifier.testTag(TAG_MQTT_DISCOVERY))
    }
    CremaSettingsRow("Live numbers during shots", "Pressure, flow and weight once a second. Off: state and shot results only.") {
        CremaSwitch(p.live, { on -> publish { it.copy(live = on) } })
    }
    CremaSettingsRow("Include bean and profile names") {
        CremaSwitch(p.includeNames, { on -> publish { it.copy(includeNames = on) } })
    }
    var topic by remember(p.baseTopic) { mutableStateOf(p.baseTopic) }
    val problem = remember(topic, p) { if (topic == p.baseTopic) null else MqttCore.check(p.copy(baseTopic = topic)) }
    val save = { if (problem == null && topic != p.baseTopic) publish { it.copy(baseTopic = topic) } }
    val focus = LocalFocusManager.current
    CremaSettingsRow("Base topic", problem ?: "Followed by the DE1’s id: ${topic.ifEmpty { "crema" }}/<id>/state.", last = true) {
        CremaTextField(
            value = topic,
            onValueChange = { topic = it },
            fieldName = "Base topic",
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done, autoCorrectEnabled = false),
            keyboardActions = KeyboardActions(onDone = { focus.clearFocus() }),
            // Saved once it is left, not at each letter: every change connects again.
            modifier = Modifier.width(if (LocalSettingsRowDense.current) 130.dp else 200.dp).onFocusChanged { if (!it.hasFocus) save() },
        )
    }
}

@Composable
private fun LockLine(text: String) {
    Row(
        Modifier.fillMaxWidth().padding(16.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        PhIcon("lock", sizeDp = 18, tint = CremaTheme.telemetry.success, contentDescription = null)
        Small(text)
    }
}

@Composable
private fun Small(text: String) = Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)

// ── The setup sheet ──────────────────────────────────────────────────────────

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun MqttSetupSheet(vm: MainViewModel, setup: MqttSetup, state: MqttSetupState, s: MqttShellSettings) {
    ModalBottomSheet(
        onDismissRequest = setup::close,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        sheetMaxWidth = BottomSheetDefaults.SheetMaxWidth,
        containerColor = MaterialTheme.colorScheme.surfaceContainerHigh,
    ) {
        MqttSetupContent(vm, setup, state, s)
    }
}

/** The sheet's one column: the step, then its buttons. */
@Composable
internal fun MqttSetupContent(vm: MainViewModel, setup: MqttSetup, state: MqttSetupState, s: MqttShellSettings) {
    Column(
        Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 24.dp).padding(bottom = 24.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Eyebrow("Step ${state.step.ordinal + 1} of ${MqttSetupStep.entries.size}")
            Text(
                when (state.step) {
                    MqttSetupStep.Find -> "Find your broker"
                    MqttSetupStep.SignIn -> "Sign in to the broker"
                    MqttSetupStep.Connect -> "Connect"
                },
                style = MaterialTheme.typography.headlineSmall,
                color = MaterialTheme.colorScheme.onSurface,
            )
        }
        when (state.step) {
            MqttSetupStep.Find -> FindStep(setup, state)
            MqttSetupStep.SignIn -> SignInStep(vm, setup, state)
            MqttSetupStep.Connect -> ConnectStep(vm, s, state.commandsWentOff)
        }
        state.problem?.let { Text(it, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error) }
        FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)) {
            when (state.step) {
                MqttSetupStep.Find -> {
                    CremaButton(onClick = setup::close, variant = CremaButtonVariant.Text, label = "Cancel")
                    if (state.nothingFound && !state.manual) CremaButton(onClick = setup::enterAddress, label = "Enter an address instead")
                    else CremaButton(onClick = setup::next, enabled = state.canNext, label = "Next")
                }
                MqttSetupStep.SignIn -> {
                    CremaButton(onClick = setup::back, variant = CremaButtonVariant.Text, label = "Back")
                    CremaButton(
                        onClick = setup::connect,
                        enabled = !state.busy,
                        label = if (state.signIn == MqttSignIn.Generated) "I’ve added it · Connect" else "Connect",
                    )
                }
                MqttSetupStep.Connect -> {
                    CremaButton(onClick = setup::back, variant = CremaButtonVariant.Text, label = "Back")
                    CremaButton(onClick = setup::close, label = "Done")
                }
            }
        }
    }
}

@Composable
private fun FindStep(setup: MqttSetup, state: MqttSetupState) {
    if (state.found.isNotEmpty()) Column(Modifier.selectableGroup(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        state.found.forEach { b -> Choice(b.name, foundLine(b), b == state.picked, { setup.pick(b) }) }
    }
    Small(
        when {
            state.found.isNotEmpty() -> "Searching this Wi-Fi for brokers and Home Assistant… ${state.found.size} found."
            state.nothingFound -> "Nothing found on this Wi-Fi yet. Guest networks often hide other devices."
            else -> "Searching this Wi-Fi for brokers and Home Assistant…"
        },
    )
    if (state.manual) {
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            CremaTextField(
                value = state.host,
                onValueChange = setup::setHost,
                label = "Host name or address",
                fieldName = "Host name or address",
                placeholder = "homeassistant.local",
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, autoCorrectEnabled = false, imeAction = ImeAction.Next),
                modifier = Modifier.weight(1f),
            )
            CremaTextField(
                value = state.port,
                onValueChange = setup::setPort,
                label = "Port",
                fieldName = "Port",
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Done),
                modifier = Modifier.width(96.dp),
            )
        }
        if (state.host.isNotEmpty()) state.addressProblem?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error) }
    } else if (!state.nothingFound) {
        CremaButton(onClick = setup::enterAddress, variant = CremaButtonVariant.Text, label = "Enter an address instead")
    }
    // A listed broker that answers on one port only has nothing to choose.
    if (state.manual || (state.picked?.ports?.size ?: 0) > 1) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            Column(Modifier.weight(1f)) {
                Text("Encryption", style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.onSurface)
                Small(if (state.tls) "TLS: the password and everything else is encrypted." else "Off: the password crosses your network unencrypted. Only on your own network.")
            }
            EncryptionChoice(state.tls, setup::setTls)
        }
    }
}

private fun foundLine(b: MqttFoundBroker): String =
    if (b.announced) "${b.host}:${b.ports.first()} · announces an MQTT broker"
    else "${b.host} · a broker answers on ${b.ports.joinToString(" and ")}"

@Composable
private fun SignInStep(vm: MainViewModel, setup: MqttSetup, state: MqttSetupState) {
    val context = LocalContext.current
    Column(Modifier.selectableGroup(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Choice(
            "Crema makes a password", "A long random password. You paste it into the broker once; nobody types it.",
            state.signIn == MqttSignIn.Generated, { setup.setSignIn(MqttSignIn.Generated) }, pill = "Recommended",
        ) {
            val made = state.made
            Surface(color = MaterialTheme.colorScheme.surfaceContainerLowest, shape = MaterialTheme.shapes.small) {
                SelectionContainer {
                    Text(
                        "${MqttShellSettings.GENERATED_USERNAME} · ${made ?: "…"}",
                        style = MaterialTheme.typography.bodyMedium.copy(fontFamily = JetBrainsMono),
                        color = MaterialTheme.colorScheme.onSurface,
                        modifier = Modifier.fillMaxWidth().padding(12.dp).testTag(TAG_MQTT_PASSWORD),
                    )
                }
            }
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                CremaButton(onClick = { made?.let(vm::copyBrokerPassword) }, enabled = made != null, variant = CremaButtonVariant.Outlined, icon = "copy", label = "Copy")
                CremaButton(
                    onClick = { made?.let { shareText(context, it, "Crema’s broker password", "Share the password") } },
                    enabled = made != null, variant = CremaButtonVariant.Outlined, icon = "share-network", label = "Share…",
                )
                CremaButton(onClick = setup::newPassword, variant = CremaButtonVariant.Text, label = "Make a new password")
            }
            Small("In Home Assistant: Settings › People › Users › Add user. Name ${MqttShellSettings.GENERATED_USERNAME}, paste the password, turn on “Can only log in from the local network”, leave Administrator off.")
            Small("Or add it to the Mosquitto add-on’s logins.")
        }
        Choice(
            "I already have a username and password", "For a broker you set up yourself.",
            state.signIn == MqttSignIn.Own, { setup.setSignIn(MqttSignIn.Own) },
        ) {
            CremaTextField(
                value = state.username, onValueChange = setup::setUsername, label = "Username", fieldName = "Username",
                keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Next), contentType = ContentType.Username,
            )
            CremaTextField(
                value = state.typed.orEmpty(), onValueChange = setup::setTyped, label = "Password", fieldName = "Password",
                placeholder = if (state.hasKept) "Leave empty to keep the one you have" else null,
                visualTransformation = PasswordVisualTransformation(),
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, autoCorrectEnabled = false, imeAction = ImeAction.Done),
                contentType = ContentType.Password,
            )
        }
        Choice(
            "No sign-in", "Only for a broker that allows anonymous clients on your own network.",
            state.signIn == MqttSignIn.None, { setup.setSignIn(MqttSignIn.None) },
        )
    }
    if (state.signIn != MqttSignIn.None) {
        if (!state.tls) Small("Without TLS the password crosses your network unencrypted.")
        LockLine("Sealed by this device’s Android Keystore. Never in backups, logs or Bluetooth captures, never sent to your other devices. A copy on the clipboard is cleared after a minute, or when you come back to Crema.")
    }
}

@Composable
private fun ConnectStep(vm: MainViewModel, s: MqttShellSettings, commandsWentOff: Boolean) {
    val line = rememberMqttLine(vm, s)
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
        Box(Modifier.size(10.dp).background(toneColor(line.tone), CircleShape))
        StatusWords(line)
    }
    CertificateQuestion(vm)
    Surface(color = MaterialTheme.colorScheme.surfaceContainer, shape = MaterialTheme.shapes.medium) {
        Column {
            CremaSettingsRow("Home Assistant discovery") {
                CremaSwitch(s.publish.discovery, { on -> vm.mqtt.update { it.copy(publish = it.publish.copy(discovery = on)) } })
            }
            CremaSettingsRow(
                "Let your hub wake and sleep the DE1 and pick profiles and recipes",
                when {
                    s.publish.commands -> "On: your hub can wake it, put it to sleep and pick a favorite profile or recipe, never mid-shot. A recipe it picks waits for you to start it."
                    commandsWentOff -> COMMANDS_WENT_OFF
                    else -> "Off until you turn it on."
                },
                last = true,
            ) { CommandsSwitch(vm, s) }
        }
    }
}

/** One radio choice; [content] shows under it while it is the one. */
@Composable
private fun Choice(title: String, sub: String, on: Boolean, onPick: () -> Unit, pill: String? = null, content: (@Composable () -> Unit)? = null) {
    Surface(
        color = MaterialTheme.colorScheme.surfaceContainer,
        shape = MaterialTheme.shapes.medium,
        border = BorderStroke(1.dp, if (on) MaterialTheme.colorScheme.primary.copy(alpha = 0.55f) else MaterialTheme.colorScheme.outlineVariant),
    ) {
        Column(Modifier.fillMaxWidth().padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(
                Modifier.fillMaxWidth().selectable(selected = on, role = Role.RadioButton, onClick = onPick),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                RadioButton(selected = on, onClick = null)
                Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.Center) {
                        Text(title, style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.onSurface)
                        pill?.let { CremaSettingsPill(it, copper = true) }
                    }
                    Small(sub)
                }
            }
            if (on) content?.invoke()
        }
    }
}
