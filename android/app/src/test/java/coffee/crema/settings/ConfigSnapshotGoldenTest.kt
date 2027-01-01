package coffee.crema.settings

import coffee.crema.ble.proxy.Golden
import coffee.crema.core.HotWaterBasis
import coffee.crema.core.HotWaterMode
import coffee.crema.core.HotWaterTarget
import coffee.crema.core.TimeToReadyView
import coffee.crema.core.TtrSource
import coffee.crema.core.TtrStatus
import coffee.crema.ui.effective
import coffee.crema.ui.GrinderDeviceUi
import coffee.crema.ui.MainUiState
import coffee.crema.ui.timeToReadyAt
import coffee.crema.ui.timeToReadyAtWallMs
import coffee.crema.ui.coreJson
import coffee.crema.ui.knownOnRemote
import coffee.crema.ui.runStartPolicy
import coffee.crema.ui.sheetSteam
import kotlinx.serialization.SerializationException
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The v4 config snapshot (relay v4 R3/R3b, spec §4.9, AC-42), pinned by
 * `config-snapshot/schema.json`. There are no unit fields and no
 * `settingsSchema`, and the fields every v4 hub sends are required: a
 * snapshot missing one fails to decode, and the remote drops it.
 */
class ConfigSnapshotGoldenTest {

    /** A v4 hub's snapshot, every machine register known. */
    private val snapshot = ConfigSnapshot(
        activeProfileId = "019e5fb5-63b5-7333-a2ac-34c516215b2c", activeBeanId = "bean:s", activeBeanSummary = "S bag",
        activeBagName = "S bag", activeBagRoaster = "Example Roaster", activeBagGrind = coffee.crema.core.BagGrind("grinder:niche-zero", "Niche Zero", "2.1.3", starred = true),
        activeGrinderId = "grinder:niche-zero", activeGrinderName = "Niche Zero", activeGrinderScale = coffee.crema.beans.DEFAULT_GRIND_SCALE,
        stopOnWeight = true, autoTare = true, maxShotDurationS = 44f,
        qcSteamTimeS = 30f, qcSteamFlowMlS = 1.6f, qcSteamTempC = 150f, qcHotWaterTempC = 85f, qcHotWaterVolumeMl = 200f,
        qcFlushTimeS = 6f, qcFlushTempC = 93f, qcGrind = "15",
        qcHotWaterMode = HotWaterMode.Time, qcHotWaterTimeS = 45f, qcHotWaterTimeNoLimit = true, qcHotWaterRatio = 2.5f,
        hotWaterTarget = HotWaterTarget(
            mode = HotWaterMode.Time, timeS = 45f, basis = HotWaterBasis.NotApplicable,
            wireVolumeMl = 0f, wireTimeoutS = 45f,
        ),
        startPolicy = coffee.crema.core.StartPolicy.AppStart,
        recipeTaps = true,
        steamStepTaps = true,
        // #677: the hub's containers, for a remote's picker.
        containers = listOf(
            coffee.crema.core.Container(
                id = "container:jug", name = "Small jug", emptyG = 226f, capacityG = 350f, shape = coffee.crema.core.ContainerShape.Jug,
                usualScale = coffee.crema.core.UsualScale.Cup, usualContents = "milk", createdAt = 1, updatedAt = 1,
            ),
        ),
        // #671: the hub's time to ready, for a remote's phone card.
        timeToReady = TimeToReadyView(
            status = TtrStatus.Estimating, secs = 170u, readyAtMs = 1_170_000L, headC = 80f, targetC = 88f,
            progress = 0.5f, source = TtrSource.Blend, priorRows = 6u,
        ),
        // #747: the hub's weight estimate model, for a remote's estimate.
        retention = HUB_RETENTION,
        // #663: the hub's cup, its changes and what they resolve to.
        cup = coffee.crema.ui.RemoteFixture.hubCupWith(null, coffee.crema.core.CupChanges(dose = 20f, yield = 40f, brewTemp = 94f, preinf = 6f)),
        primaryName = "Old tablet",
        rev = 7,
        steamEco = true, steamTwoTap = true, fanThresholdC = 58f, waterRefillPointMm = 8f, heaterVoltage = 230,
        flowMultiplier = 1.1f, lineFrequencyHz = 50f, lineFrequencyOverride = 0f, cupWarmerTempC = 60,
        volumeStopWithScale = true, requireScale = true, preFlush = true, steamPurge = true, idleSleepMin = 60,
        // G3b: the hub's grinder, as a summary (grinder-ble §6.2).
        grinder = GrinderSnapshot(
            connected = true, model = "Motto 80", state = "Idle", follow = "Following", setting = "480",
            grindRpm = 700, feedRpm = 40, grinderId = "grinder:motto-80", grinderName = "Motto 80",
            lastGrindMs = 9800, lastGrindSetting = "480",
        ),
        // #667: the hub core's dose follow and its dose scale.
        doseFollow = coffee.crema.core.DoseFollowView(
            status = coffee.crema.core.DoseFollowStatus.Captured, doseG = 18.2f, liveG = 18.2f,
            scaleName = "Lunar", capturedAtMs = 1_796_000_000_000L, aboveRange = false,
        ),
        doseScale = DoseScaleSnapshot(connected = true, name = "Lunar"),
        // #853: the hub core's milk probe.
        milkProbe = coffee.crema.core.MilkProbeView(
            status = coffee.crema.core.MilkProbeStatus.Armed, source = coffee.crema.core.ProbeSource.DecentTemp,
            milkC = 42f, targetC = 60f, path = coffee.crema.core.MilkStopPath.App, firmwarePending = false,
        ),
        // #677: the containers on the hub's scales.
        vessels = VesselsSnapshot(
            cup = coffee.crema.core.RelayedVessel(
                container = coffee.crema.core.Container(
                    id = "container:jug", name = "Small jug", emptyG = 226f, capacityG = 350f,
                    shape = coffee.crema.core.ContainerShape.Jug, usualScale = coffee.crema.core.UsualScale.Cup, usualContents = "milk",
                    createdAt = 1, updatedAt = 1,
                ),
                otherNames = listOf("Mug"), unrecognised = false, anySaved = true, offsetG = -226f,
                measure = coffee.crema.core.MeasureView(
                    scale = coffee.crema.core.ScaleRole.Cup, contents = "milk", target = null, stepG = 150.5f, vesselTotalG = 150.5f, scaleZeroG = 0f, ledger = emptyList(),
                ),
            ),
        ),
        // #848: the hub core's steam from milk weight.
        steamMilk = SteamMilkSnapshot(
            view = coffee.crema.core.SteamMilkView(
                status = coffee.crema.core.SteamMilkStatus.Set, milkG = 142f, containerId = "container:s", seconds = 34f, flowMlS = 1.2f,
                appliedS = 34f, appliedMilkG = 142f,
                note = coffee.crema.core.SteamMilkNote(milkG = 142f, containerId = "container:s", seconds = 34f),
            ),
            jug = "Small jug", appliedAtWallMs = 1_796_000_000_000L,
        ),
        // #678 item 5: the hub's schedule, shown read-only on a remote.
        machineSchedule = coffee.crema.core.MachineSchedule(
            enabled = true,
            wakes = listOf(coffee.crema.core.WakeTime(hour = 7u, minute = 0u, days = listOf(1u, 2u, 3u, 4u, 5u), enabled = true)),
            sleeps = listOf(coffee.crema.core.SleepTime(hour = 22u, minute = 0u, days = emptyList(), enabled = true)),
        ),
        // #859: the core's recipe fields, as its own golden has them.
        recipeMenu = RECIPE_FIELDS["recipeMenu"],
        recipeRun = RECIPE_FIELDS["recipeRun"],
        lastRun = RECIPE_FIELDS["lastRun"],
        pickLock = RECIPE_FIELDS["pickLock"],
    )

    /** #747: the hub's weight estimate model rides the snapshot; an older hub's has none. */
    @Test
    fun `the hub's weight estimate model reaches a remote`() {
        val decoded = coreJson.decodeFromString(ConfigSnapshot.serializer(), Golden.require("config-snapshot/schema.json"))
        kotlin.test.assertEquals(HUB_RETENTION, decoded.retention)
        val older = coreJson.parseToJsonElement(Golden.require("config-snapshot/schema.json")).jsonObject - "retention"
        kotlin.test.assertNull(coreJson.decodeFromString(ConfigSnapshot.serializer(), JsonObject(older).toString()).retention)
    }

    /** #671: a remote shows the hub's time to ready from the snapshot (its own
     *  read-only core never runs the tracker), and an older hub's has none. */
    @Test
    fun `the hub's time to ready reaches a remote's screens`() {
        val decoded = coreJson.decodeFromString(ConfigSnapshot.serializer(), Golden.require("config-snapshot/schema.json"))
        val remote = MainUiState(mirror = MirroredSettings().applied(decoded, null, null)).effective()
        kotlin.test.assertEquals(snapshot.timeToReady, remote.timeToReady)
        kotlin.test.assertEquals("Heating · ready in 2:50", coffee.crema.ui.timeToReadyCopy(remote.timeToReady)?.phone)
        val older = MainUiState(mirror = MirroredSettings().applied(snapshot.copy(timeToReady = null), null, null)).effective()
        kotlin.test.assertNull(older.timeToReady)
    }

    /** #1486: "Group still warming" is the hub's, each degree of it, in the remote's own unit; an older hub's Ready has none. */
    @Test
    fun `a remote shows the hub's still warming group`() {
        fun view(head: Float) = TimeToReadyView(status = TtrStatus.Ready, headC = head, targetC = 88f, priorRows = 0u, warmedUpInS = 33u, stillWarming = true)
        fun sent(view: TimeToReadyView) = coreJson.decodeFromString(
            ConfigSnapshot.serializer(),
            coreJson.encodeToString(ConfigSnapshot.serializer(), snapshot.copy(timeToReady = MainUiState(timeToReady = view, timeToReadyFromWallMs = 0L).timeToReadyAt(60_000))),
        )
        fun line(m: MirroredSettings, unit: String): String {
            val shown = kotlin.test.assertNotNull(MainUiState(mirror = m).effective().timeToReady)
            return coffee.crema.ui.ttrWarmed(shown, kotlin.test.assertNotNull(coffee.crema.ui.timeToReadyCopy(shown)), unit)
        }
        val first = MirroredSettings().applied(sent(view(77.7f)), null, null)
        kotlin.test.assertEquals("Group still warming · 78° → 88°", line(first, "C"))
        kotlin.test.assertEquals("Group still warming · 172° → 190°", line(first, "F"))
        val next = first.applied(sent(view(78.8f)), null, null)
        kotlin.test.assertEquals("Group still warming · 79° → 88°", line(next, "C"))
        kotlin.test.assertEquals("Warmed up in 0:33", line(next.applied(sent(view(78.8f).copy(stillWarming = null)), null, null), "C"))
    }

    /** #1485: the hub sends the seconds left as it sends them; the remote counts from when it gets them, whatever its clock says. */
    @Test
    fun `a remote counts the hub's time to ready on its own clock`() {
        val hubNow = 5_000_000L
        val hub = MainUiState(timeToReady = snapshot.timeToReady, timeToReadyFromWallMs = hubNow)
        val sent = snapshot.copy(timeToReady = hub.timeToReadyAt(hubNow + 20_000))
        kotlin.test.assertEquals(150u, sent.timeToReady?.secs)
        // The remote's clock is an hour behind.
        val got = hubNow - 3_600_000
        val first = MirroredSettings().applied(sent, null, null, nowWallMs = got)
        fun secs(m: MirroredSettings, at: Long) = MainUiState(mirror = m).effective().timeToReadyAt(at)?.secs
        kotlin.test.assertEquals(150u, secs(first, got))
        kotlin.test.assertEquals(140u, secs(first, got + 10_000))
        kotlin.test.assertEquals(got + 150_000, MainUiState(mirror = first).effective().timeToReadyAtWallMs)
        // Another setting changes: the same view comes again, late, and the countdown runs on undisturbed.
        val again = first.applied(snapshot.copy(rev = 8, timeToReady = hub.timeToReadyAt(hubNow + 30_000)), null, null, nowWallMs = got + 13_000)
        kotlin.test.assertEquals(137u, secs(again, got + 13_000))
        // A new view replaces it.
        val next = again.applied(
            snapshot.copy(rev = 9, timeToReady = snapshot.timeToReady?.copy(secs = 120u, readyAtMs = 1_160_000L)), null, null, nowWallMs = got + 40_000,
        )
        kotlin.test.assertEquals(120u, secs(next, got + 40_000))
    }

    /** #860: a remote's own core never reads the hub's GhcInfo. From an older hub, or with a policy this build doesn't know, it's unknown. */
    @Test
    fun `a remote reads from the hub whether its DE1 starts from the app`() {
        fun shown(json: String) = MainUiState(
            startPolicy = coffee.crema.core.StartPolicy.AppStart,
            mirror = MirroredSettings().applied(coffee.crema.ui.coreJson.decodeFromString(ConfigSnapshot.serializer(), json), null, null),
        ).effective()
        val sent = coffee.crema.ui.coreJson.encodeToString(ConfigSnapshot.serializer(), snapshot.copy(startPolicy = coffee.crema.core.StartPolicy.GroupHeadOnly))
        kotlin.test.assertEquals(coffee.crema.core.StartPolicy.GroupHeadOnly, shown(sent).runStartPolicy())
        kotlin.test.assertEquals(coffee.crema.core.StartPolicy.Unknown, shown(sent.replace("\"GroupHeadOnly\"", "\"Later\"")).runStartPolicy())
        val older = coffee.crema.ui.coreJson.encodeToString(ConfigSnapshot.serializer(), snapshot.copy(startPolicy = null))
        kotlin.test.assertEquals(coffee.crema.core.StartPolicy.Unknown, shown(older).runStartPolicy())
        // Only the runner: a remote never reads the hub's GhcInfo, so Settings and the Steam sheet keep to this device's own.
        val paired = MainUiState(mirror = MirroredSettings().applied(snapshot.copy(startPolicy = coffee.crema.core.StartPolicy.AppStart), null, null)).effective()
        kotlin.test.assertEquals("Not read", coffee.crema.ui.screens.ghcStatus(paired).first)
        kotlin.test.assertNull(paired.sheetSteam())
    }

    /** #678 item 5: a remote shows the hub's schedule read-only; a hub
     *  before #678 sends none, which is unknown ("Set on ‹hub›"), never Off. */
    @Test
    fun `the hub's schedule reaches a remote read-only, and an older hub's is unknown`() {
        val decoded = coreJson.decodeFromString(ConfigSnapshot.serializer(), Golden.require("config-snapshot/schema.json"))
        val remote = MainUiState(mirror = MirroredSettings().applied(decoded, null, null))
        kotlin.test.assertEquals(snapshot.machineSchedule, remote.effective().machineSchedule)
        assertTrue(remote.knownOnRemote(Setting.MACHINE_SCHEDULE))
        kotlin.test.assertEquals(
            "Wake 07:00 Mon, Tue, Wed, Thu, Fri \u00b7 sleep 22:00 every day \u00b7 set on Old tablet",
            coffee.crema.ui.components.remoteScheduleLine(remote.effective().machineSchedule, false, "Old tablet"),
        )
        // The golden without the field, as an older hub sends it.
        val full = coreJson.parseToJsonElement(Golden.require("config-snapshot/schema.json")).jsonObject
        val older = coreJson.decodeFromString(ConfigSnapshot.serializer(), JsonObject(full - "machineSchedule").toString())
        val olderRemote = MainUiState(mirror = MirroredSettings().applied(older, null, null))
        assertTrue(!olderRemote.knownOnRemote(Setting.MACHINE_SCHEDULE), "unknown, not Off")
        kotlin.test.assertEquals("Set on Old tablet", coffee.crema.ui.components.remoteScheduleLine(null, true, "Old tablet"))
    }

    @Test
    fun `the fixture is what a v4 hub sends`() {
        Golden.check("config-snapshot/schema.json", coreJson.encodeToString(ConfigSnapshot.serializer(), snapshot))
        val keys = coreJson.parseToJsonElement(Golden.require("config-snapshot/schema.json")).jsonObject.keys
        for (gone in listOf("settingsSchema", "weightUnit", "tempUnit", "pressureUnit", "volumeUnit")) {
            assertTrue(gone !in keys, "$gone is not sent")
        }
    }

    /** The hub's hot-water pour rides it too; an older hub sends none, and its run no lead. */
    @Test
    fun `the hub's water pour reaches a remote, and an older hub has none`() {
        val pour = coffee.crema.core.WaterPourView(targetG = 165f, addedG = 62f, source = coffee.crema.core.WaterPourSource.Scale)
        val sent = coreJson.encodeToString(ConfigSnapshot.serializer(), snapshot.copy(waterPour = coreJson.encodeToJsonElement(coffee.crema.core.WaterPourView.serializer(), pour)))
        val read = coffee.crema.ui.readHubRecipes(coreJson.decodeFromString(ConfigSnapshot.serializer(), sent))
        assertEquals(pour, read?.waterPour)
        assertEquals(coffee.crema.core.RunLead.Time, read?.recipeRun?.lead)

        val run = JsonObject(snapshot.recipeRun!!.jsonObject - "lead")
        val older = coffee.crema.ui.readHubRecipes(snapshot.copy(recipeRun = run))
        assertEquals("run:two", older?.recipeRun?.runId)
        assertEquals(null, older?.recipeRun?.lead)
        assertEquals(null, older?.waterPour)
    }

    /** #859: the core's recipe fields ride the snapshot under the names it
     *  gives them, value for value, and the core reads them back. */
    @Test
    fun `the hub's recipe fields are the core's, embedded as they are`() {
        assertEquals(setOf("recipeMenu", "recipeRun", "lastRun", "pickLock"), RECIPE_FIELDS.keys)
        val sent = coreJson.parseToJsonElement(Golden.require("config-snapshot/schema.json")).jsonObject
        assertEquals<Map<String, JsonElement>>(RECIPE_FIELDS, sent.filterKeys { it in RECIPE_FIELDS.keys })
        val read = readRecipes(JsonObject(sent))
        assertEquals(listOf("recipe:white"), read.recipeMenu?.map { it.id })
        assertEquals("run:two", read.recipeRun?.runId)
        assertEquals("run:one", read.lastRun?.id)
        assertEquals("Finish the current brew first", read.pickLock?.note)
    }

    /** #859: an older hub's snapshot has none of them, which is not "no
     *  recipes": the remote then has nothing to offer. */
    @Test
    fun `an older hub's snapshot has no recipe fields`() {
        val full = coreJson.parseToJsonElement(Golden.require("config-snapshot/schema.json")).jsonObject
        val old = coreJson.decodeFromString(ConfigSnapshot.serializer(), JsonObject(full - RECIPE_FIELDS.keys).toString())
        assertEquals(listOf(null, null, null, null), listOf(old.recipeMenu, old.recipeRun, old.lastRun, old.pickLock))
        assertEquals(coffee.crema.core.RecipeRelayFields(), readRecipes(JsonObject(full - RECIPE_FIELDS.keys)))
        // What this build's hub sends until it fills them: the older form.
        val unsent = coreJson.encodeToString(ConfigSnapshot.serializer(), old)
        assertEquals(full.keys - RECIPE_FIELDS.keys, coreJson.parseToJsonElement(unsent).jsonObject.keys)
    }

    /** #859: a step kind, phase or lock this build doesn't know never costs
     *  the remote the rest of the hub's snapshot. */
    @Test
    fun `a newer hub's recipe values don't fail the snapshot`() {
        val full = coreJson.parseToJsonElement(Golden.require("config-snapshot/schema.json")).jsonObject
        val newer = JsonObject(
            full + mapOf(
                "recipeRun" to coreJson.parseToJsonElement(full["recipeRun"].toString().replace("\"kind\":\"steam\"", "\"kind\":\"froth\"")),
                "lastRun" to JsonPrimitive("gone"),
                "pickLock" to coreJson.parseToJsonElement("""{"reason":"frothing","note":"Finish frothing first"}"""),
            ),
        )
        val decoded = coreJson.decodeFromString(ConfigSnapshot.serializer(), newer.toString())
        assertEquals(snapshot.copy(recipeRun = newer["recipeRun"], lastRun = newer["lastRun"], pickLock = newer["pickLock"]), decoded)
        val read = readRecipes(newer)
        assertEquals(listOf("unknown"), read.recipeRun?.steps?.filter { it.kind == null }?.map { it.glyph })
        assertEquals(3, read.recipeRun?.steps?.size)
        assertNull(read.lastRun)
        assertEquals("Finish frothing first", read.pickLock?.note)
    }

    private fun readRecipes(snapshot: JsonObject): coffee.crema.core.RecipeRelayFields =
        coreJson.decodeFromString(
            coffee.crema.core.RecipeRelayFields.serializer(),
            coffee.crema.core.recipeCall("recipe_relay_read", snapshot.toString()),
        )

    /** #488 round 2: the hub's Brew grind is text ("2.1.3" too); an older hub's number reads as its digits. */
    @Test
    fun `the hub's grind is text, and an older hub's number reads as text`() {
        val full = coreJson.parseToJsonElement(Golden.require("config-snapshot/schema.json")).jsonObject
        assertTrue(full["qcGrind"].toString() == "\"15\"", "sent as text: ${full["qcGrind"]}")
        fun with(grind: kotlinx.serialization.json.JsonElement) =
            coreJson.decodeFromString(ConfigSnapshot.serializer(), JsonObject(full + ("qcGrind" to grind)).toString()).qcGrind
        kotlin.test.assertEquals("15", with(kotlinx.serialization.json.JsonPrimitive(15.0)))
        kotlin.test.assertEquals("14.5", with(kotlinx.serialization.json.JsonPrimitive(14.5)))
        kotlin.test.assertEquals("2.1.3", with(kotlinx.serialization.json.JsonPrimitive("2.1.3")))
        kotlin.test.assertNull(with(kotlinx.serialization.json.JsonNull))
    }

    /** #488 S8: the hub's active bag and its saved grind for the hub's
     *  grinder travel as display data (a remote's library isn't the hub's),
     *  the grind as text; a hub with none sends neither. */
    @Test
    fun `the hub's bag grind travels with the snapshot`() {
        val full = coreJson.parseToJsonElement(Golden.require("config-snapshot/schema.json")).jsonObject
        kotlin.test.assertEquals("\"S bag\"", full["activeBagName"].toString())
        kotlin.test.assertEquals("\"Example Roaster\"", full["activeBagRoaster"].toString())
        kotlin.test.assertEquals(
            """{"grinderId":"grinder:niche-zero","grinderName":"Niche Zero","grind":"2.1.3","starred":true}""",
            full["activeBagGrind"].toString(),
        )
        val none = coreJson.encodeToString(ConfigSnapshot.serializer(), snapshot.copy(activeBagName = null, activeBagRoaster = null, activeBagGrind = null))
        val keys = coreJson.parseToJsonElement(none).jsonObject.keys
        assertTrue("activeBagName" !in keys && "activeBagRoaster" !in keys && "activeBagGrind" !in keys, "$keys")
    }

    /** A snapshot without one of the fields every v4 hub sends (an older
     *  hub's, or a broken one) fails to decode: never applied with defaults. */
    @Test
    fun `a snapshot missing a required field fails to decode`() {
        val full = coreJson.parseToJsonElement(Golden.require("config-snapshot/schema.json")).jsonObject
        for (required in listOf("rev", "steamEco", "steamTwoTap", "fanThresholdC", "waterRefillPointMm", "lineFrequencyOverride",
            "volumeStopWithScale", "requireScale", "preFlush", "steamPurge", "idleSleepMin")) {
            val without = JsonObject(full - required).toString()
            assertFailsWith<SerializationException>(required) { coreJson.decodeFromString(ConfigSnapshot.serializer(), without) }
        }
    }

    @Test
    fun `a v4 snapshot carries every machine and session setting`() {
        val remote = MainUiState(mirror = MirroredSettings().applied(snapshot, null, null))
        val unknown = Setting.entries.filter { it.mirroredVia == MirrorSource.SNAPSHOT && !remote.knownOnRemote(it) }
        assertTrue(unknown.isEmpty(), "$unknown")
    }

    /** AC-HW24: the four hot-water dose fields and the hub's target round-trip;
     *  null they read as unknown ("Waiting for <hub>"), never as defaults. */
    @Test
    fun `hot-water dose fields round-trip, and null reads as unknown`() {
        val back = coreJson.decodeFromString(ConfigSnapshot.serializer(), coreJson.encodeToString(ConfigSnapshot.serializer(), snapshot))
        kotlin.test.assertEquals(snapshot, back)
        val unsent = snapshot.copy(
            qcHotWaterMode = null, qcHotWaterTimeS = null, qcHotWaterTimeNoLimit = null, qcHotWaterRatio = null, hotWaterTarget = null,
        )
        val remote = MainUiState(mirror = MirroredSettings().applied(unsent, null, null))
        val unknown = Setting.entries.filter { it.mirroredVia == MirrorSource.SNAPSHOT && !remote.knownOnRemote(it) }.toSet()
        kotlin.test.assertEquals(
            setOf(Setting.QC_HOT_WATER_MODE, Setting.QC_HOT_WATER_TIME, Setting.QC_HOT_WATER_TIME_NO_LIMIT, Setting.QC_HOT_WATER_RATIO),
            unknown,
        )
    }

    /** The machine registers a hub may not have read yet stay unknown until it has. */
    @Test
    fun `unread machine registers are unknown`() {
        val unread = snapshot.copy(heaterVoltage = null, flowMultiplier = null, cupWarmerTempC = null)
        val remote = MainUiState(mirror = MirroredSettings().applied(unread, null, null))
        val unknown = Setting.entries.filter { it.mirroredVia == MirrorSource.SNAPSHOT && !remote.knownOnRemote(it) }.toSet()
        kotlin.test.assertEquals(setOf(Setting.HEATER_VOLTAGE, Setting.FLOW_MULTIPLIER, Setting.CUP_WARMER_TEMP), unknown)
    }

    /** G3b (grinder-ble §6.2): the grinder block carries summaries only, and
     *  never the serial, the Wi-Fi name or the Bluetooth address. */
    @Test
    fun `the hub's grinder block is a summary with nothing private`() {
        val full = coreJson.parseToJsonElement(Golden.require("config-snapshot/schema.json")).jsonObject
        val block = full["grinder"]!!.jsonObject
        kotlin.test.assertEquals(
            setOf("connected", "model", "state", "follow", "setting", "grindRpm", "feedRpm", "grinderId", "grinderName", "lastGrindMs", "lastGrindSetting"),
            block.keys,
        )
        // Built from a live hub state that knows the serial's tail and the address.
        val ui = MainUiState(
            grinderDevice = GrinderDeviceUi(
                connectedGrinderAddress = "AA:BB:CC:DD:EE:01",
                rememberedGrinderAddress = "AA:BB:CC:DD:EE:01",
                connectedGrinder = coffee.crema.ui.ConnectedGrinderUi(
                    status = coffee.crema.ui.GrinderLinkStatus.LIVE, model = "bookoo-motto-80", firmware = "1.3.11.1020", serialTail = "2355",
                ),
            ),
        )
        val built = coreJson.encodeToString(GrinderSnapshot.serializer(), coffee.crema.ui.grinderSnapshot(ui, null)!!)
        for (secret in listOf("2355", "AA:BB", "1.3.11")) assertTrue(secret !in built, "$secret in $built")
        // No grinder: no block, and an older hub's snapshot without one decodes.
        kotlin.test.assertNull(coffee.crema.ui.grinderSnapshot(MainUiState(), null))
        val old = coreJson.decodeFromString(ConfigSnapshot.serializer(), JsonObject(full - "grinder").toString())
        kotlin.test.assertNull(old.grinder)
    }

    /** grinder-ble §6.2: the grinder block on its own, in a `Frame.Grinder`
     *  between snapshots: the same block, numbered from the same counter. */
    @Test
    fun `the grinder update is the snapshot's block and a rev`() {
        val update = GrinderUpdate(rev = 8, grinder = snapshot.grinder)
        Golden.check("config-snapshot/grinder-update.json", coreJson.encodeToString(GrinderUpdate.serializer(), update))
        val fixture = coreJson.parseToJsonElement(Golden.require("config-snapshot/grinder-update.json")).jsonObject
        kotlin.test.assertEquals(setOf("rev", "grinder"), fixture.keys)
        val schema = coreJson.parseToJsonElement(Golden.require("config-snapshot/schema.json")).jsonObject
        kotlin.test.assertEquals(schema["grinder"], fixture["grinder"], "the snapshot's block, byte for byte")
        kotlin.test.assertEquals(update, coreJson.decodeFromString(GrinderUpdate.serializer(), fixture.toString()))
        // No grinder now: the block goes, and a remote clears its copy.
        kotlin.test.assertNull(coreJson.decodeFromString(GrinderUpdate.serializer(), """{"rev":9}""").grinder)
        // The rev is required, as a snapshot's is: without one it is dropped.
        assertFailsWith<SerializationException> { coreJson.decodeFromString(GrinderUpdate.serializer(), """{"grinder":null}""") }
    }

    /** #667: the dose follow on its own, in a `Frame.DoseFollow` between
     *  snapshots: the snapshot's view and dose scale, and a rev. */
    @Test
    fun `the dose follow update is the snapshot's view and a rev`() {
        val update = DoseFollowUpdate(rev = 9, doseFollow = snapshot.doseFollow, doseScale = snapshot.doseScale)
        Golden.check("config-snapshot/dose-follow-update.json", coreJson.encodeToString(DoseFollowUpdate.serializer(), update))
        val fixture = coreJson.parseToJsonElement(Golden.require("config-snapshot/dose-follow-update.json")).jsonObject
        kotlin.test.assertEquals(setOf("rev", "doseFollow", "doseScale"), fixture.keys)
        val schema = coreJson.parseToJsonElement(Golden.require("config-snapshot/schema.json")).jsonObject
        kotlin.test.assertEquals(schema["doseFollow"], fixture["doseFollow"], "the snapshot's view, byte for byte")
        kotlin.test.assertEquals(update, coreJson.decodeFromString(DoseFollowUpdate.serializer(), fixture.toString()))
        // The rev is required, as a snapshot's is.
        assertFailsWith<SerializationException> { coreJson.decodeFromString(DoseFollowUpdate.serializer(), """{"doseFollow":null}""") }
    }

    /** #853: the milk probe on its own, in a `Frame.MilkProbe` between
     *  snapshots, and a snapshot from a hub that has none. */
    @Test
    fun `the milk probe update is the snapshot's view and a rev`() {
        val update = MilkProbeUpdate(rev = 10, milkProbe = snapshot.milkProbe)
        val text = coreJson.encodeToString(MilkProbeUpdate.serializer(), update)
        Golden.check("config-snapshot/milk-probe-update.json", text)
        // The core's frame fixture carries the same document.
        val frame = coreJson.parseToJsonElement(Golden.require("frames/milkProbe.json")).jsonObject
        kotlin.test.assertEquals(text, (frame["json"] as kotlinx.serialization.json.JsonPrimitive).content)
        val schema = coreJson.parseToJsonElement(Golden.require("config-snapshot/schema.json")).jsonObject
        kotlin.test.assertEquals(schema["milkProbe"], coreJson.parseToJsonElement(text).jsonObject["milkProbe"])
        val old = coreJson.decodeFromString(ConfigSnapshot.serializer(), JsonObject(schema - "milkProbe").toString())
        kotlin.test.assertNull(old.milkProbe)
        assertFailsWith<SerializationException> { coreJson.decodeFromString(MilkProbeUpdate.serializer(), """{"milkProbe":null}""") }
    }

    /** #677: the containers on their own, in a `Frame.Vessels` between
     *  snapshots, and a snapshot from a hub that sends none. */
    @Test
    fun `the containers update is the snapshot's containers and a rev`() {
        val update = VesselsUpdate(rev = 11, vessels = snapshot.vessels)
        val text = coreJson.encodeToString(VesselsUpdate.serializer(), update)
        Golden.check("config-snapshot/vessels-update.json", text)
        val frame = coreJson.parseToJsonElement(Golden.require("frames/vessels.json")).jsonObject
        kotlin.test.assertEquals(text, (frame["json"] as kotlinx.serialization.json.JsonPrimitive).content)
        val schema = coreJson.parseToJsonElement(Golden.require("config-snapshot/schema.json")).jsonObject
        kotlin.test.assertEquals(schema["vessels"], coreJson.parseToJsonElement(text).jsonObject["vessels"])
        val old = coreJson.decodeFromString(ConfigSnapshot.serializer(), JsonObject(schema - "vessels").toString())
        kotlin.test.assertNull(old.vessels)
        assertFailsWith<SerializationException> { coreJson.decodeFromString(VesselsUpdate.serializer(), """{"vessels":null}""") }
    }

    companion object {
        /** `recipe_relay_fields` as the core's test pins it (#859). */
        private val RECIPE_FIELDS: JsonObject by lazy {
            coreJson.parseToJsonElement(Golden.require("config-snapshot/recipe-fields.json")).jsonObject
        }

        /** A hub that learned 9 g from 12 weighed shots (#747). */
        val HUB_RETENTION = coffee.crema.core.RetentionView(
            machine = coffee.crema.core.FlowCalMachine.Ready, useDefaults = false,
            fit = coffee.crema.core.RetentionFit(baseG = 9f, shots = 12u, maeFit = 1.1f, maeDefault = 2.4f, adopted = true),
            baseInUseG = 9f, row = "Learned from 12 weighed shots.", button = "Use defaults", buttonEnabled = true,
            useDefaultsToast = "Weight estimate uses the defaults.",
        )
    }
}
