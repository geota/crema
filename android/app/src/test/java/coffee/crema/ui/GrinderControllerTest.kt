package coffee.crema.ui

import coffee.crema.ble.BleScanner
import coffee.crema.ble.FakeGrinder
import coffee.crema.ble.GrinderBleManager
import coffee.crema.core.CremaBridge
import coffee.crema.core.GrindScale
import coffee.crema.core.Grinder
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.serialization.json.Json
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

/**
 * The connected-grinder controller over a scripted Motto 80 and the real
 * core: a paired grinder connects with no setting (none unasked), the
 * remembered grinder's direct reconnect, the card's
 * status, the §6.1 link, the "can't see it" timeout, old firmware, and that
 * no log line carries the serial.
 */
class GrinderControllerTest {
    private val dispatcher = StandardTestDispatcher()
    private val scope = CoroutineScope(SupervisorJob() + dispatcher)
    private val ui = MutableStateFlow(MainUiState())
    private val live = MutableStateFlow(LiveTelemetry())
    private val log = CopyOnWriteArrayList<String>()
    private val notices = CopyOnWriteArrayList<String>()
    private val saves = AtomicInteger()

    @AfterTest
    fun tearDown() {
        scope.cancel()
    }

    /**
     * Virtual time (#709): every coroutine here (the manager, the lane, the
     * controller) runs on [dispatcher], and [until] and [pass] advance it, so
     * the reconnect backoff and the write timeout run deterministically and a
     * loaded machine can't time a wait out.
     */
    private fun until(what: String, timeoutMs: Long = 60_000, ok: () -> Boolean) {
        val s = dispatcher.scheduler
        val end = s.currentTime + timeoutMs
        s.runCurrent()
        while (!ok()) {
            check(s.currentTime < end) { "timed out waiting for $what: ${ui.value.connectedGrinder}" }
            s.advanceTimeBy(10)
            s.runCurrent()
        }
    }

    /** Let [ms] of virtual time pass. */
    private fun pass(ms: Long) {
        dispatcher.scheduler.advanceTimeBy(ms)
        dispatcher.scheduler.runCurrent()
    }

    private lateinit var bridge: CremaBridge
    private val links = CopyOnWriteArrayList<String?>()
    private val applied = CopyOnWriteArrayList<String>()

    /** What Brew has selected, to the core (the VM does this as the state changes). */
    private fun pushSelections() {
        val s = ui.value
        bridge.setShotSelections(
            Json.encodeToString(
                coffee.crema.core.ShotSelections.serializer(),
                coffee.crema.core.ShotSelections(
                    bean = s.activeBeanId?.let { coffee.crema.core.ShotBean(beanId = it, name = "Placeholder Blend") },
                    grinderId = s.activeGrinderId,
                    grind = s.qcGrind,
                ),
            ),
        )
    }
    private lateinit var lane: CoreLane
    private val withheld = java.util.concurrent.atomic.AtomicInteger()

    private fun controller(fake: FakeGrinder, scanTimeoutMs: Long = 10_000): Pair<GrinderController, GrinderBleManager> {
        bridge = CremaBridge()
        lateinit var manager: GrinderBleManager
        lateinit var controller: GrinderController
        lane = CoreLane(
            scope = scope,
            currentLinks = { testLinks() },
            json = Json { ignoreUnknownKeys = true },
            log = { log += it },
            writeDe1 = { _, _, _, _, _, _ -> false },
            writeScale = {},
            writeGrinder = { manager.writeCommand(it) },
            mayWriteGrinderSettings = { ui.value.mayWriteGrinderSettings() },
            grinderWriteWithheld = { withheld.incrementAndGet(); bridge.grinderWriteWithheld() },
            profileWriteFailed = { "{}" },
            dispatcher = dispatcher,
        )
        manager = GrinderBleManager(
            transport = fake,
            bridge = bridge,
            onCoreOutput = lane::deliver,
            onStatus = { log += it },
            onIdentified = { m, caps -> controller.onIdentified(m, caps) },
            onMismatch = { controller.onMismatch() },
            nowMs = { fake.clock.get() },
            dispatcher = dispatcher,
        )
        controller = GrinderController(
            scope = scope,
            lane = lane,
            manager = manager,
            bleScanner = BleScanner(fake, { log += it }, dispatcher),
            transport = fake,
            uiState = { ui.value },
            updateUi = { t -> ui.update(t) },
            updateLive = { t -> live.update(t) },
            appendLog = { log += it },
            notify = { notices += it },
            persistPrefs = { saves.incrementAndGet() },
            addFromCatalogue = { id -> Grinder(id = "grinder:motto-80", name = "Motto 80", scale = GrindScale(0f, 999f, 1f, "μm"), presetId = id, updatedAt = 1L) },
            scanTimeoutMs = scanTimeoutMs,
            setCoreLink = { id -> links += id; lane.deliver(bridge.setGrinderLink(id)) },
            setCorePaused = { p -> lane.deliver(bridge.setGrinderFollowPaused(p)) },
            // Brew's grind, as the VM's SetGrind path keeps it, and on to the core.
            applyFollowGrind = { g ->
                applied += g
                ui.update { it.copy(qcGrind = g) }
                pushSelections()
            },
            nowMs = { fake.clock.get() },
            applyBag = { t, now ->
                lane.deliver(bridge.grinderApply(Json.encodeToString(coffee.crema.core.GrinderApplyTarget.serializer(), t), now.toULong()))
            },
            undoApply = { now -> lane.deliver(bridge.grinderApplyUndo(now.toULong())) },
            coreLiveSettings = { bridge.grinderLiveSettings() },
            applyRecipe = { p, now ->
                lane.deliver(bridge.grinderPickRecipe(coreJson.encodeToString(coffee.crema.core.RecipeGrinderPick.serializer(), p), now.toULong()))
            },
            setCoreRecipe = { id, model -> bridge.setBrewRecipe(id, model) },
        )
        controller.start()
        return controller to manager
    }

    /** The setting writes sent to the grinder so far, as "key=value". */
    private fun settingWrites(fake: FakeGrinder): List<String> {
        val text = fake.writes.joinToString("") { String(it, 8, it.size - 8, Charsets.UTF_8) }
        return Regex(""""geneSetting":\{"op":"set","data":\{"(\w+)":(-?\d+)\}""").findAll(text)
            .map { "${it.groupValues[1]}=${it.groupValues[2]}" }.toList()
    }

    /** A live Motto linked to [motto] with Brew on bag `bean:placeholder`, and the apply switch [on]. */
    private fun linkedForApply(on: Boolean): Pair<GrinderController, FakeGrinder> {
        val fake = FakeGrinder()
        val (c, _) = controller(fake)
        ui.update {
            it.copy(
                grinderDevice = it.grinderDevice.copy(
                    rememberedGrinderAddress = FakeGrinder.Handle.address,
                    rememberedGrinderName = FakeGrinder.NAME,
                ),
                grinders = rowViewOf(listOf(motto())),
                activeGrinderId = motto().id,
                activeBeanId = "bean:placeholder",
            )
        }
        pushSelections()
        lane.deliver(bridge.setGrinderApplyEnabled(on))
        c.hydrate()
        until("the handshake") { fake.writes.size == 4 }
        fake.send(FakeGrinder.base(), seq = 1)
        fake.send(FakeGrinder.period("IDLE", 3), seq = 2)
        until("linked") { ui.value.grinderLinkedId == motto().id && ui.value.connectedGrinder.status == GrinderLinkStatus.LIVE }
        until("the presets") { ui.value.connectedGrinder.presets != null }
        fake.clock.addAndGet(200)
        fake.send(FakeGrinder.period("IDLE", 3), seq = 3)
        pass(50)
        return c to fake
    }

    private fun applyTarget(rpm: Int) = coffee.crema.core.GrinderApplyTarget(
        beanId = "bean:placeholder",
        grinderId = motto().id,
        grinderName = "My Motto",
        settings = coffee.crema.core.GrinderSyncSettings(grindRpm = rpm.toUInt()),
    )

    @Test
    fun aBagPicksSpeedGoesToTheLinkedGrinderWithANoteAndAnUndo() {
        val (c, fake) = linkedForApply(on = true)
        assertEquals(900u, c.liveSettingsFor(motto().id)?.grindRpm)
        assertNull(c.liveSettingsFor("grinder:other"), "another record's grinder is not this one")
        c.applyBagSettings(applyTarget(1200))
        fake.clock.addAndGet(200)
        fake.send(FakeGrinder.period("IDLE", 3), seq = 4)
        until("the write") { settingWrites(fake).isNotEmpty() }
        assertEquals(listOf("grindRpm=1200"), settingWrites(fake))
        fake.send(FakeGrinder.ok("grindRpm", 1200), seq = 5)
        for (i in 0 until 2) {
            fake.clock.addAndGet(200)
            fake.send(FakeGrinder.period("IDLE", 3, rpm = 1200), seq = 6 + i)
            pass(50)
        }
        until("applied") { ui.value.grinderApply?.status is coffee.crema.core.GrinderApplyStatus.Applied }
        val note = ui.value.grinderApplyNote()!!
        assertTrue("1200 rpm" in note.message, note.message)
        assertTrue(note.canUndo)
        // Another bag on Brew: the note is not this one's.
        assertNull(ui.value.copy(activeBeanId = "bean:other").grinderApplyNote())

        c.undoApply()
        fake.clock.addAndGet(200)
        fake.send(FakeGrinder.period("IDLE", 3, rpm = 1200), seq = 9)
        until("the Undo's write") { settingWrites(fake).size == 2 }
        assertEquals("grindRpm=900", settingWrites(fake).last())
    }

    /** Brew on recipe `recipe:‹slug›`, and what it stores: [rpm] for a [model], or no grinder settings. */
    private fun onRecipe(slug: String, rpm: Int? = null, model: String = "bookoo-motto-80"): Pair<String, String> {
        val id = "recipe:$slug"
        ui.update {
            it.copy(
                recipeRun = it.recipeRun.copy(booted = true),
                brewLibrary = it.brewLibrary.copy(docRecipes = listOf(DocRecipe(id, "Placeholder", null)), activeRecipeId = id),
            )
        }
        val settings = rpm?.let { """{"grinderModel":"$model","settings":{"grindRpm":$it}}""" }.orEmpty()
        return id to """{"v":1,"id":"$id","name":"Placeholder","steps":[],"grinderSettings":[$settings],"createdAt":1,"updatedAt":1}"""
    }

    private fun GrinderController.pick(r: Pair<String, String>) = applyRecipeSettings(r.first, r.second, coffee.crema.core.PickOrigin.Picker)

    /** #861: one submission per pick, its message apart from the bag's note, and Undo. */
    @Test
    fun aRecipePicksSpeedGoesToTheGrinderWithAMessageAndAnUndo() {
        val (c, fake) = linkedForApply(on = true)
        val recipe = onRecipe("one", rpm = 1200)
        c.pick(recipe)
        // At once, not at the grinder's next reading.
        until("the write") { settingWrites(fake).isNotEmpty() }
        c.pick(recipe)
        fake.send(FakeGrinder.ok("grindRpm", 1200), seq = 5)
        for (i in 0 until 2) {
            fake.clock.addAndGet(200)
            fake.send(FakeGrinder.period("IDLE", 3, rpm = 1200), seq = 6 + i)
            pass(50)
        }
        until("applied") { ui.value.grinderApply?.status is coffee.crema.core.GrinderApplyStatus.Applied }
        assertEquals(listOf("grindRpm=1200"), settingWrites(fake))
        val note = ui.value.recipeGrinderNote()!!
        assertEquals("My Motto set to 1200 rpm", note.message)
        assertTrue(note.canUndo)
        assertNull(ui.value.grinderApplyNote(), "Quick Controls' note is a bag's")
        // The bag filled nothing in: another one changes nothing here.
        assertEquals(note, ui.value.copy(activeBeanId = "bean:other").recipeGrinderNote())
        assertNull(ui.value.copy(activeGrinderId = "grinder:other").recipeGrinderNote())
        assertNull(ui.value.copy(brewLibrary = ui.value.brewLibrary.copy(activeRecipeId = null)).recipeGrinderNote())

        c.undoApply()
        fake.clock.addAndGet(200)
        fake.send(FakeGrinder.period("IDLE", 3, rpm = 1200), seq = 9)
        until("the Undo's write") { settingWrites(fake).size == 2 }
        assertEquals("grindRpm=900", settingWrites(fake).last())
    }

    @Test
    fun aRecipesSettingsThatAreNotSentSayWhy() {
        val (c, fake) = linkedForApply(on = true)
        ui.update { it.copy(grinders = rowViewOf(listOf(motto(), motto().copy(id = "grinder:niche", presetId = "niche-zero"))), activeGrinderId = "grinder:niche") }
        c.pick(onRecipe("other", rpm = 1200))
        until("why") { ui.value.recipeGrinderNote() != null }
        assertEquals("Grinder settings not sent: they're for BOOKOO Motto 80", ui.value.recipeGrinderNote()?.message)
        // One without any ends that message and says nothing.
        c.pick(onRecipe("silent"))
        pass(50)
        assertNull(ui.value.recipeGrinderNote())
        assertEquals(emptyList(), settingWrites(fake))
        // Shown once: gone by itself, a rotation doesn't bring it back.
        c.pick(onRecipe("other", rpm = 1200))
        until("again") { ui.value.recipeGrinderNote() != null }
        c.consumeRecipeNote(ui.value.recipeGrinderNote()!!.seq)
        assertNull(ui.value.recipeGrinderNote())
    }

    /** Asked again just before the first frame: the switch, and Brew still on the pick. */
    @Test
    fun aQueuedSettingIsHeldBackOnceTheSwitchIsOffOrTheRecipeLeft() {
        val leave = listOf<(MainUiState) -> MainUiState>(
            { it.copy(grinderDevice = it.grinderDevice.copy(grinderApplySettings = false)) },
            { it.copy(brewLibrary = it.brewLibrary.copy(activeRecipeId = null)) },
        )
        val (c, fake) = linkedForApply(on = true)
        leave.forEachIndexed { i, change ->
            c.pick(onRecipe("held$i", rpm = 1200 + i))
            val was = ui.value
            ui.update(change)
            until("held back") { withheld.get() == i + 1 }
            assertEquals(emptyList(), settingWrites(fake))
            ui.value = was
        }
        // The core freed the grinder's request slot: the next pick goes.
        c.pick(onRecipe("next", rpm = 1300))
        until("the write") { settingWrites(fake) == listOf("grindRpm=1300") }
    }

    /** #1099 review: Brew's Save plan sees a speed changed on the linked
     *  grinder alone (the grind unchanged) as a change to save. */
    @Test
    fun aSpeedChangedOnTheGrinderAloneIsWorthSaving() {
        val (c, fake) = linkedForApply(on = false)
        val now = c.liveSettingsFor(motto().id)!!
        assertEquals(LinkedGrinderSettings(motto().id, now), ui.value.grinderLiveSettings)
        val bag = coffee.crema.core.Bean(
            id = "bean:placeholder", name = "Placeholder Blend", metadata = kotlinx.serialization.json.JsonNull,
            createdAt = 0L, updatedAt = 0L,
            grinds = listOf(coffee.crema.core.BagGrind(
                motto().id, motto().name, "450", starred = true,
                settings = Json.encodeToJsonElement(coffee.crema.core.GrinderSyncSettings.serializer(), now),
            )),
        )
        ui.update { it.copy(beans = rowViewOf(listOf(bag)), qcGrind = "450") }
        assertNull(ui.value.quickSavePlan().grind, "saved as the grinder is set")
        assertFalse(ui.value.quickSavePlan().enabled)
        fake.clock.addAndGet(200)
        fake.send(FakeGrinder.period("IDLE", 3, rpm = 1250), seq = 4)
        until("the new speed") { ui.value.grinderLiveSettings?.settings?.grindRpm == 1250u }
        val plan = ui.value.quickSavePlan()
        assertEquals("450", plan.grind)
        assertTrue(plan.enabled)
        // Another grinder record on Brew: not this grinder's settings.
        assertNull(ui.value.copy(activeGrinderId = "grinder:other").quickSaveInput().grinderSettings)
    }

    @Test
    fun withTheSwitchOffABagPickWritesNothing() {
        val (c, fake) = linkedForApply(on = false)
        c.applyBagSettings(applyTarget(1200))
        for (i in 0 until 3) {
            fake.clock.addAndGet(200)
            fake.send(FakeGrinder.period("IDLE", 3), seq = 4 + i)
            pass(50)
        }
        assertEquals(emptyList(), settingWrites(fake))
    }

    private fun motto() = Grinder(id = "grinder:motto", name = "My Motto", scale = GrindScale(0f, 999f, 1f, "μm"), presetId = "bookoo-motto-80", updatedAt = 1L)

    @Test
    fun aPairedGrinderConnectsWithNoSettingAndNoneConnectsUnasked() {
        val fake = FakeGrinder()
        val (c, m) = controller(fake)
        // Nothing paired: launch connects nothing (connecting is the user's).
        c.hydrate()
        pass(200)
        assertEquals(0, fake.connects)
        assertEquals(GrinderBleManager.State.IDLE, m.state.value)
        // The grinder the user paired: launch connects it, no setting to turn on.
        ui.update { it.copy(grinderDevice = it.grinderDevice.copy(rememberedGrinderAddress = FakeGrinder.Handle.address, rememberedGrinderName = FakeGrinder.NAME)) }
        c.hydrate()
        until("the handshake") { fake.writes.size == 4 }
        assertEquals(1, fake.connects)
    }

    @Test
    fun aRememberedGrinderReconnectsGoesLiveAndLinksItsOnlyRecord() {
        val fake = FakeGrinder()
        val (c, _) = controller(fake)
        ui.update {
            it.copy(
                grinderDevice = it.grinderDevice.copy(
                    rememberedGrinderAddress = FakeGrinder.Handle.address,
                    rememberedGrinderName = FakeGrinder.NAME,
                ),
                grinders = rowViewOf(listOf(motto())),
            )
        }
        c.hydrate()
        until("the handshake") { fake.writes.size == 4 }
        until("waiting") { ui.value.connectedGrinder.status == GrinderLinkStatus.WAITING }
        assertEquals("μm", ui.value.connectedGrinder.unit)
        fake.send(FakeGrinder.base(), seq = 1)
        fake.send(FakeGrinder.period("IDLE", 3), seq = 2)
        until("live") { ui.value.connectedGrinder.status == GrinderLinkStatus.LIVE && live.value.grinderReading != null }
        val g = ui.value.connectedGrinder
        assertEquals("1.3.11.1020", g.firmware)
        assertEquals("2355", g.serialTail)
        until("linked") { ui.value.grinderLinkedId == "grinder:motto" }
        assertEquals(FakeGrinder.Handle.address, ui.value.grinderLinkedAddress)
        assertTrue(notices.any { it == "Linked to your Motto 80" }, "$notices")
        assertEquals(motto().id, ui.value.copy(grinderDevice = ui.value.grinderDevice.copy(connectedGrinderAddress = FakeGrinder.Handle.address)).linkedGrinder()?.id)
        assertTrue(saves.get() > 0)
        assertTrue(log.none { it.contains(FakeGrinder.SERIAL) || it.contains(FakeGrinder.SSID) }, "a log line holds the serial or SSID: $log")
        c.disconnect()
        assertEquals(GrinderLinkStatus.OFF, ui.value.connectedGrinder.status)
        assertNull(live.value.grinderReading)
    }

    @Test
    fun theConfirmedFirmwareFillsTheWriteCommandsAndARefusedWriteIsLogged() {
        val fake = FakeGrinder()
        val (c, _) = controller(fake)
        ui.update { it.copy(grinderDevice = it.grinderDevice.copy(rememberedGrinderAddress = FakeGrinder.Handle.address, rememberedGrinderName = FakeGrinder.NAME)) }
        c.hydrate()
        until("the handshake") { fake.writes.size == 4 }
        until("waiting") { ui.value.connectedGrinder.status == GrinderLinkStatus.WAITING }
        // Identified before the firmware: nothing writable yet (#687).
        assertNull(ui.value.connectedGrinder.commands?.set_grind_rpm)
        fake.send(FakeGrinder.base(), seq = 1)
        fake.send(FakeGrinder.period("IDLE", 3), seq = 2)
        until("the commands") { ui.value.connectedGrinder.commands?.set_grind_rpm != null }
        val commands = ui.value.connectedGrinder.commands!!
        assertEquals(500u, commands.set_grind_rpm?.min)
        assertEquals(1_500u, commands.set_grind_rpm?.max)
        assertEquals(10.toUByte(), commands.select_preset)
        // A refused write reaches the log as the core words it.
        lane.deliver(
            """{"events":[{"type":"GrinderWriteFailed","content":{"write":{"type":"FeedRpm","content":{"rpm":65}},""" +
                """"error":{"type":"Unspecified"},"message":"The grinder refused the feeder speed (65 rpm): it gave no reason"}}],"commands":[]}""",
        )
        until("the log line") { log.any { it == "The grinder refused the feeder speed (65 rpm): it gave no reason" } }
        c.disconnect()
        assertNull(ui.value.connectedGrinder.commands, "a disconnect forgets them")
    }

    @Test
    fun noRecordOffersToAddOneAndAddingLinksIt() {
        val fake = FakeGrinder()
        val (c, _) = controller(fake)
        ui.update { it.copy(grinderDevice = it.grinderDevice.copy(rememberedGrinderAddress = FakeGrinder.Handle.address, rememberedGrinderName = FakeGrinder.NAME)) }
        c.hydrate()
        until("the handshake") { fake.writes.size == 4 }
        fake.send(FakeGrinder.period("IDLE", 3), seq = 2)
        until("the offer") { ui.value.connectedGrinder.offerAdd }
        c.addAndLink()
        assertEquals("grinder:motto-80", ui.value.grinderLinkedId)
        assertFalse(ui.value.connectedGrinder.offerAdd)
    }

    @Test
    fun aScanThatFindsNothingSaysCloseTheBookooApp() {
        val fake = FakeGrinder().apply { resolvesByAddress = false }
        val (c, m) = controller(fake, scanTimeoutMs = 100)
        c.connect()
        until("not found") { ui.value.connectedGrinder.status == GrinderLinkStatus.NOT_FOUND }
        assertEquals(GrinderMessages.notFound("Motto 80"), ui.value.connectedGrinder.message)
        assertEquals(GrinderBleManager.State.DISCONNECTED, m.state.value)
    }

    /** A scan for another grinder, asked for while the remembered one is linked. */
    private fun scanningForAnother(): Triple<GrinderController, GrinderBleManager, FakeGrinder> {
        val fake = FakeGrinder()
        val (c, m) = controller(fake)
        ui.update { it.copy(grinderDevice = it.grinderDevice.copy(rememberedGrinderAddress = FakeGrinder.Handle.address, rememberedGrinderName = FakeGrinder.NAME)) }
        c.hydrate()
        until("the link") { m.state.value == GrinderBleManager.State.READY }
        c.connect()
        pass(1_000)
        return Triple(c, m, fake)
    }

    /** #1100: the old link dropping during the scan moves the state on; the
     *  scan still ends at its timeout. */
    @Test
    fun aScanEndsAtItsTimeoutThoughTheOldLinkDropped() {
        val (_, m, fake) = scanningForAnother()
        fake.drop()
        until("the old one back") { m.state.value == GrinderBleManager.State.READY }
        pass(10_000)
        fake.advertising += FakeGrinder.Other
        pass(60_000)
        assertFalse(FakeGrinder.Other.address in fake.connectedTo)
        assertFalse(ui.value.connectedGrinder.status == GrinderLinkStatus.NOT_FOUND, "the old one is linked")
    }

    /** #1100: with no reconnect under way, the card says the scan found nothing. */
    @Test
    fun aScanWhoseOldLinkIsGoneStillSaysNotFound() {
        val (_, m, fake) = scanningForAnother()
        m.autoReconnectEnabled = false
        fake.drop()
        until("the drop") { m.state.value == GrinderBleManager.State.DISCONNECTED }
        until("not found") { ui.value.connectedGrinder.status == GrinderLinkStatus.NOT_FOUND }
        assertEquals(GrinderMessages.notFound("Motto 80"), ui.value.connectedGrinder.message)
    }

    @Test
    fun aScanFindsAnotherThoughTheOldLinkDropped() {
        val (_, m, fake) = scanningForAnother()
        fake.drop()
        pass(1_000)
        fake.advertising += FakeGrinder.Other
        until("the other") { m.state.value == GrinderBleManager.State.READY && m.connectedAddress == FakeGrinder.Other.address }
        pass(60_000)
        assertEquals(FakeGrinder.Other.address, m.connectedAddress)
    }

    @Test
    fun oldFirmwareShowsUpdateAndStops() {
        val fake = FakeGrinder()
        val (c, m) = controller(fake)
        ui.update { it.copy(grinderDevice = it.grinderDevice.copy(rememberedGrinderAddress = FakeGrinder.Handle.address, rememberedGrinderName = FakeGrinder.NAME)) }
        c.hydrate()
        until("the handshake") { fake.writes.size == 4 }
        fake.send(FakeGrinder.base(release = 102_040_416))
        until("update firmware") { ui.value.connectedGrinder.status == GrinderLinkStatus.UPDATE_FIRMWARE && m.isUserDisconnected }
        assertEquals(GrinderMessages.updateFirmware("1.2.19.0820"), ui.value.connectedGrinder.message)
    }

    @Test
    fun aRemoteNeverConnects() {
        val fake = FakeGrinder()
        val (c, _) = controller(fake)
        ui.update { it.copy(multiDevice = it.multiDevice.copy(proxyRole = "secondary"), grinderDevice = it.grinderDevice.copy(rememberedGrinderAddress = FakeGrinder.Handle.address, rememberedGrinderName = FakeGrinder.NAME)) }
        c.hydrate()
        c.connect()
        pass(200)
        assertEquals(0, fake.connects)
    }

    /** Review #552 M1: a DE1 flash never connects a grinder the user hasn't paired. */
    @Test
    fun aFirmwareFlashConnectsNoGrinderUnpairedAndBringsBackAPairedOne() {
        val fake = FakeGrinder()
        val (c, m) = controller(fake)
        c.hydrate()
        c.onFirmwareFlash(true)
        c.onFirmwareFlash(false)
        pass(300)
        assertEquals(0, fake.connects)
        assertEquals(0, fake.writes.size)
        assertEquals(GrinderBleManager.State.IDLE, m.state.value)
        assertTrue(log.none { it.startsWith("Grinder:") }, "no pause lines for an unwanted grinder: $log")
        // A paired grinder: the same flash pauses it and brings it back.
        ui.update { it.copy(grinderDevice = it.grinderDevice.copy(rememberedGrinderAddress = FakeGrinder.Handle.address, rememberedGrinderName = FakeGrinder.NAME)) }
        c.hydrate()
        until("connected") { fake.writes.size == 4 }
        c.onFirmwareFlash(true)
        until("paused") { m.state.value == GrinderBleManager.State.DISCONNECTED }
        c.onFirmwareFlash(false)
        until("back") { fake.writes.size == 8 }
    }

    /** Web #551 parity: three reconnects in a row with no reading stop auto-reconnect. */
    @Test
    fun aGrinderThatStopsSendingDataStopsReconnectingAfterThree() {
        val fake = FakeGrinder()
        val (c, m) = controller(fake)
        ui.update { it.copy(grinderDevice = it.grinderDevice.copy(rememberedGrinderAddress = FakeGrinder.Handle.address, rememberedGrinderName = FakeGrinder.NAME)) }
        c.hydrate()
        until("the handshake") { fake.writes.size == 4 }
        fake.send(FakeGrinder.period("IDLE", 3), seq = 2)
        until("live") { ui.value.connectedGrinder.status == GrinderLinkStatus.LIVE }
        // It goes quiet: silence, then every reconnect handshakes but never reads.
        fake.clock.addAndGet(6_000)
        lane.deliver(bridge.onTick(fake.clock.get().toULong()))
        for (n in 1..NO_DATA_GIVE_UP) {
            until("handshake ${n + 1}") { fake.writes.size == 4 * (n + 1) }
            until("ready ${n + 1}") { m.state.value == GrinderBleManager.State.READY }
            fake.clock.addAndGet(6_000)
            lane.deliver(bridge.onTick(fake.clock.get().toULong()))
            if (n < NO_DATA_GIVE_UP) until("reconnecting ${n + 1}") { m.state.value != GrinderBleManager.State.READY }
        }
        until("stopped") { ui.value.connectedGrinder.status == GrinderLinkStatus.NO_DATA && m.isUserDisconnected }
        assertEquals(GrinderMessages.NO_DATA, ui.value.connectedGrinder.message)
        val writes = fake.writes.size
        pass(3_000)
        assertEquals(writes, fake.writes.size, "no more reconnects")
        // Reconnect starts over.
        c.reconnect()
        until("reconnected") { fake.writes.size == writes + 4 }
    }

    /** A first connect that never answers stops at once (no reconnect loop). */
    @Test
    fun aFirstConnectThatNeverAnswersStops() {
        val fake = FakeGrinder()
        val (c, m) = controller(fake)
        ui.update { it.copy(grinderDevice = it.grinderDevice.copy(rememberedGrinderAddress = FakeGrinder.Handle.address, rememberedGrinderName = FakeGrinder.NAME)) }
        c.hydrate()
        until("the handshake") { fake.writes.size == 4 }
        fake.clock.addAndGet(6_000)
        lane.deliver(bridge.onTick(fake.clock.get().toULong()))
        until("stopped") { m.isUserDisconnected && ui.value.connectedGrinder.status == GrinderLinkStatus.NO_ANSWER }
        assertTrue(ui.value.connectedGrinder.message!!.startsWith("The grinder didn't answer."))
    }

    /** G3: a linked grinder is handed to the core; its steady dial then sets
     *  Brew's grind, the stepper locks, Pause gives it back, and a bag pick
     *  onto it says "set the collar to …". */
    @Test
    fun aLinkedGrinderFollowsAndPauses() {
        val fake = FakeGrinder()
        val (c, _) = controller(fake)
        ui.update {
            it.copy(
                grinderDevice = it.grinderDevice.copy(
                    rememberedGrinderAddress = FakeGrinder.Handle.address,
                    rememberedGrinderName = FakeGrinder.NAME,
                    grinderLinkedAddress = FakeGrinder.Handle.address,
                    grinderLinkedId = "grinder:motto",
                ),
                grinders = rowViewOf(listOf(motto())),
                activeGrinderId = "grinder:motto",
                qcGrind = "500",
            )
        }
        pushSelections()
        c.hydrate()
        assertEquals("grinder:motto", links.last(), "the link is the core's")
        until("the handshake") { fake.writes.size == 4 }
        var t = fake.clock.get()
        repeat(6) {
            t += 200
            fake.send(FakeGrinder.period("IDLE", 3, gap = 480), seq = 2, atMs = t)
        }
        until("Brew follows") { applied.lastOrNull() == "480" && ui.value.qcGrind == "480" }
        until("following") { ui.value.grinderFollow.status == coffee.crema.core.FollowStatus.Following }
        // The core trusts a link only on the connection it was set on: it is
        // set again once this connection is ready, though unchanged.
        assertEquals(listOf("grinder:motto", "grinder:motto"), links.toList(), "set at launch, then on the connection")
        assertEquals(false, ui.value.gate(coffee.crema.settings.Setting.QC_GRIND).editable, "the collar sets it")
        assertEquals("from grinder \u00b7 900 rpm", ui.value.grindFollowNote())
        // Paused: the stepper is back and the collar no longer moves Brew's grind.
        c.pauseFollowing(true)
        until("paused") { ui.value.grinderFollow.status == coffee.crema.core.FollowStatus.Paused }
        assertEquals(true, ui.value.gate(coffee.crema.settings.Setting.QC_GRIND).editable)
        repeat(6) {
            t += 200
            fake.send(FakeGrinder.period("IDLE", 3, gap = 490), seq = 3, atMs = t)
        }
        pass(200)
        assertEquals("480", ui.value.qcGrind)
        c.pauseFollowing(false)
        until("resumed") { ui.value.qcGrind == "490" }
        // A switch to remote drops the link from the core; back, it returns (review #555).
        ui.update { it.copy(multiDevice = it.multiDevice.copy(proxyRole = "secondary")) }
        c.syncCoreLink()
        assertEquals(null, links.last())
        ui.update { it.copy(multiDevice = it.multiDevice.copy(proxyRole = "normal")) }
        c.syncCoreLink()
        assertEquals("grinder:motto", links.last())
    }

    /** G3: a connected grinder whose record isn't active is a suggestion only. */
    @Test
    fun anotherActiveGrinderGetsTheUseChip() {
        val fake = FakeGrinder()
        val (c, _) = controller(fake)
        val niche = Grinder(id = "grinder:niche", name = "Niche", scale = GrindScale(0f, 50f, 1f, ""), updatedAt = 1L)
        ui.update {
            it.copy(
                grinderDevice = it.grinderDevice.copy(
                    rememberedGrinderAddress = FakeGrinder.Handle.address,
                    rememberedGrinderName = FakeGrinder.NAME,
                    grinderLinkedAddress = FakeGrinder.Handle.address,
                    grinderLinkedId = "grinder:motto",
                ),
                grinders = rowViewOf(listOf(motto(), niche)),
                activeGrinderId = "grinder:niche",
                qcGrind = "14",
            )
        }
        pushSelections()
        c.hydrate()
        until("the handshake") { fake.writes.size == 4 }
        var t = fake.clock.get()
        repeat(6) {
            t += 200
            fake.send(FakeGrinder.period("IDLE", 3), seq = 2, atMs = t)
        }
        until("the chip") { ui.value.followSuggestion()?.id == "grinder:motto" }
        assertEquals("14", ui.value.qcGrind, "never switched or followed on its own")
        assertEquals(emptyList(), applied.toList())
    }
}
