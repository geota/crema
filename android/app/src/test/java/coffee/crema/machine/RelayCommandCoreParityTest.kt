package coffee.crema.machine

import coffee.crema.core.MachineRequest
import coffee.crema.core.RelayRecipeStepAction
import coffee.crema.core.RelayBrewDoseSet
import coffee.crema.core.RelayShotStepSet
import coffee.crema.core.RelaySteamStepSet
import coffee.crema.core.ScaleRole
import coffee.crema.profiles.ProfileBounds
import coffee.crema.ui.CoreBounds
import coffee.crema.ui.HotWaterUi
import coffee.crema.ui.QcBounds
import kotlin.random.Random
import kotlin.test.Test
import kotlin.test.assertEquals

/**
 * PLAN 65: the codec and refusal rules moved into the core (`de1_relay_app`).
 * [Oracle] is this shell's implementation as it was before the move, kept
 * here as the reference: for every golden sample, the old test inputs and a
 * few thousand seeded random controls and commands, the core decodes, refuses
 * and encodes byte for byte as it did (the words a remote shows, Kotlin's
 * number parsing and printing, UTF-16 lengths, Kotlin's whitespace).
 *
 * Two inputs differ by design, both only from a peer's escaped JSON: a lone
 * surrogate crosses to the core as U+FFFD, and a refusal that quotes 32 UTF-16
 * units leaves out a surrogate pair cut in half instead of keeping its lone
 * high half.
 */
class RelayCommandCoreParityTest {

    private val random = Random(65)

    /** Characters the rules treat specially, and some that are just text. */
    private val palette: List<String> = listOf(
        "a", "b", "z", "A", "0", "1", "5", "9", ".", ",", ":", "-", "+", "e", "E", "x", "p", "d", "f",
        " ", "\t", "\n", "\r", "\u0000", "\u0001", "\u001C", "\u001F", "\u007F", "\u0085", " ",
        "­", "​", "‎", "‮", "⁦", " ", "　", "﻿", "⅓", "é", "😀",
        "󠀁", "copy:", "new:", "NaN", "Infinity", "0x1p3", "1e3", "IDLE", "true", "false",
    )

    private fun text(max: Int = 40): String = buildString {
        repeat(random.nextInt(max + 1)) { append(palette[random.nextInt(palette.size)]) }
    }

    private fun number(): Double = when (random.nextInt(6)) {
        0 -> Double.fromBits(random.nextLong())
        1 -> 0.0
        2 -> -0.0
        else -> random.nextDouble(-5.0, 120.0)
    }

    private fun float(): Float = when (random.nextInt(4)) {
        0 -> Float.fromBits(random.nextInt())
        1 -> 0f
        else -> random.nextDouble(-10.0, 600.0).toFloat()
    }

    /** The oracle's reason with a cut-in-half surrogate pair's high half
     *  dropped, as the core quotes it. */
    private fun asCoreQuotes(reason: String): String =
        if (reason.isNotEmpty() && reason.last().isHighSurrogate()) reason.dropLast(1) else reason

    private fun assertSameDecode(method: String, args: String) {
        val expected = when (val d = Oracle.decode(method, args)) {
            is MachineCommandCodec.Decoded.Invalid -> MachineCommandCodec.Decoded.Invalid(asCoreQuotes(d.reason))
            is MachineCommandCodec.Decoded.Valid -> d
        }
        assertEquals(expected, MachineCommandCodec.decode(method, args), "decode(${method.escaped()}, ${args.escaped()})")
    }

    @Test
    fun `the golden samples and the old cases decode as they did`() {
        val cases = coffee.crema.ui.RELAYED_VERB_SAMPLES.map { it.method to it.args } + listOf(
            "machineState" to "", "machineState" to "espresso", "machineState" to "X".repeat(40),
            "setQcGrind" to "-1", "setQcGrind" to "20000", "setQcGrind" to "  ", "setQcGrind" to "a\nb",
            "setQcGrind" to "x".repeat(33), "setQcGrind" to "12" + " ".repeat(60_000) + "\u0001",
            "setQcGrind" to "12" + " ".repeat(60_000), "setQcGrind" to "1e3", "setQcGrind" to "\u001C",
            "setActiveGrinder" to "grinder:niche-zero", "setActiveGrinder" to "grinder:niche-zero\n",
            "setActiveGrinder" to "grinder:niche-zero\nNiche\nZero", "setActiveGrinder" to "\nNiche Zero",
            "adjustCup" to "18.0,36.0", "adjustCup" to "{}", "adjustCup" to "[]", "adjustCup" to """{"dose":"18"}""",
            "adjustCup" to """{"yield":36,"ratio":2}""", "adjustCup" to """{"preinf":-1}""", "quickAdjustBrew" to "18,36,93,8",
            "setStopOnWeight" to "yes", "setAutoTare" to "", "setActiveProfile" to "", "setActiveProfile" to "x".repeat(200),
            "setActiveRecipe" to "", "setActiveRecipe" to "recipe:a\nb", "setActiveRecipe" to "x".repeat(129), "setActiveRecipe" to "x".repeat(128),
            "recipeStep" to "", "recipeStep" to "run:r,s_a,next", "recipeStep" to "run:r,s_a,next,+1", "recipeStep" to "run:r,s_a,pause,1",
            "recipeStep" to "run:r,a,next,b,skip,007", "recipeStep" to "run:r,s_a,next,18446744073709551616", "recipeStep" to ",s_a,next,1",
            "endRecipe" to "run:r,1", "endRecipe" to "run:r,s_a,1", "endRecipe" to "run:r,a\nb,1", "endRecipe" to "run:r,s_a,18446744073709551615",
            "setActiveBean" to "a\u0000b", "startShot" to "x", "startShot" to "", "startShot" to "007", "startShot" to "18446744073709551616",
            "pickContainer" to "cup,container:a", "pickContainer" to "dose,", "pickContainer" to "cup", "pickContainer" to "", "pickContainer" to "Cup,a", "pickContainer" to "cup,a,b", "pickContainer" to "cup,a\nb",
            "machineState" to "STEAM", "machineState" to "HOT_WATER,", "machineState" to "ESPRESSO", "machineState" to "IDLE,1", "machineState" to "STEAM,1,2", "handoff" to "", "writeMmr" to "0x803828",
            "quickSave" to "x", "quickSave" to "new: ", "quickSave" to "copy:" + "n".repeat(129), "m".repeat(40) to "",
        )
        for ((method, args) in cases) assertSameDecode(method, args)
    }

    @Test
    fun `random controls decode as they did`() {
        val methods = Oracle.METHODS.toList()
        repeat(5_000) {
            val method = if (random.nextInt(5) == 0) text(40) else methods[random.nextInt(methods.size)]
            val args = when (method) {
                "adjustCup" -> if (random.nextInt(4) == 0) {
                    text(12)
                } else {
                    listOf("dose", "yield", "ratio", "brewTemp", "preinf", "steamS").filter { random.nextBoolean() }
                        .joinToString(",", "{", "}") { k -> "\"$k\":${random.nextDouble(-5.0, 120.0).toFloat()}" }
                }
                "recipeStep", "endRecipe", "setSteamStep", "setBrewDose", "setShotStep" -> List(random.nextInt(2, 5)) {
                    when (random.nextInt(3)) {
                        0 -> random.nextLong(0, 1_000_000).toString()
                        1 -> (Oracle.STEP_ACTIONS.keys + listOf("150g", "25s", "reset", "65536g", "g", "205", "200keep", "200scale", "65536", "keep", "scale", "dose:205", "dose:reset", "yield:400", "yield:reset", "ratio:225", "ratio:reset", "dose:65536", "yield:")).random(random)
                        else -> text(if (random.nextInt(20) == 0) 140 else 8)
                    }
                }.joinToString(",")
                "machineState" -> when (random.nextInt(3)) {
                    0 -> MachineRequest.entries.random(random).name
                    1 -> "${MachineRequest.entries.random(random).name},${if (random.nextBoolean()) random.nextLong(0, 1_000_000).toString() else text(6)}"
                    else -> text(40)
                }
                "pickContainer" -> "${listOf("cup", "dose", text(4)).random(random)},${text(if (random.nextInt(10) == 0) 140 else 40)}"
                "startShot" -> if (random.nextBoolean()) random.nextLong(0, 1_000_000).toString() else text(8)
                else -> text(if (random.nextInt(10) == 0) 140 else 40)
            }
            assertSameDecode(method, args)
        }
    }

    @Test
    fun `random commands are refused and encoded as they were`() {
        repeat(5_000) {
            val cmd: MachineCommand.Relayable = when (random.nextInt(15)) {
                0 -> MachineCommand.SetActiveProfile(text())
                1 -> MachineCommand.SetActiveBean(if (random.nextBoolean()) text() else null)
                11 -> MachineCommand.PickContainer(ScaleRole.entries.random(random), if (random.nextBoolean()) text(140) else null)
                2 -> MachineCommand.SetActiveGrinder(if (random.nextBoolean()) text() else null, if (random.nextBoolean()) text(140) else null)
                3 -> MachineCommand.SetQc(QcField.entries.random(random), float())
                4 -> MachineCommand.SetGrind(text())
                5 -> MachineCommand.AdjustCup(
                    coffee.crema.core.CupChanges(
                        dose = if (random.nextBoolean()) number().toFloat() else null,
                        yield = if (random.nextBoolean()) number().toFloat() else null,
                        ratio = if (random.nextInt(4) == 0) number().toFloat() else null,
                        brewTemp = if (random.nextBoolean()) number().toFloat() else null,
                        preinf = if (random.nextBoolean()) number().toFloat() else null,
                    ),
                )
                7 -> MachineCommand.SetActiveRecipe(text(140))
                8 -> MachineCommand.RecipeStep(text(), text(140), RelayRecipeStepAction.entries.random(random), random.nextLong().toULong())
                10 -> MachineCommand.SetSteamStep(
                    text(), text(140),
                    listOf(null, RelaySteamStepSet.MilkG(random.nextInt(65_536).toUShort()), RelaySteamStepSet.SteamS(random.nextInt(65_536).toUShort())).random(random),
                    random.nextLong().toULong(),
                )
                12 -> MachineCommand.SetBrewDose(
                    text(), text(140),
                    if (random.nextInt(4) == 0) null else RelayBrewDoseSet(random.nextInt(65_536).toUShort(), listOf(null, true, false).random(random)),
                    random.nextLong().toULong(),
                )
                13 -> MachineCommand.SetShotStep(
                    text(), text(140),
                    random.nextInt(65_536).toUShort().let { n ->
                        listOf(
                            RelayShotStepSet.Dose(n), RelayShotStepSet.Dose(null), RelayShotStepSet.Yield(n), RelayShotStepSet.Yield(null),
                            RelayShotStepSet.Ratio(n), RelayShotStepSet.KeepYield(true), RelayShotStepSet.KeepYield(false),
                            RelayShotStepSet.Reset,
                        ).random(random)
                    },
                    random.nextLong().toULong(),
                )
                9 -> MachineCommand.EndRecipe(text(), text(140), random.nextLong().toULong())
                6 -> (if (random.nextBoolean()) text(140) else null).let { MachineCommand.QuickSave(it, random.nextBoolean(), random.nextBoolean()) }
                else -> listOf(MachineCommand.SetStopOnWeight(random.nextBoolean()), MachineCommand.SetAutoTare(random.nextBoolean()), MachineCommand.Wake).random(random)
            }
            assertEquals(Oracle.refusal(cmd), cmd.refusal(), "refusal of $cmd")
            if (cmd is MachineCommand.AdjustCup) {
                // The core's JSON (#663): an accepted change decodes back to itself.
                if (cmd.refusal() == null) {
                    val wire = MachineCommandCodec.encode(cmd)!!
                    assertEquals(MachineCommandCodec.Decoded.Valid(cmd), MachineCommandCodec.decode(wire.method, wire.args), "round trip $cmd")
                }
            } else {
                assertEquals(Oracle.encode(cmd), MachineCommandCodec.encode(cmd), "encode $cmd")
            }
        }
        for (field in QcField.entries) {
            for (v in listOf(0f, -0f, Float.NaN, Float.POSITIVE_INFINITY, 1.2f, 148f, 120f, 61f, 501f, 265428.625f, Float.MIN_VALUE)) {
                assertEquals(Oracle.qcRefusal(field, v), field.refusal(v), "$field $v")
            }
        }
    }

    @Test
    fun `the method and state lists are the same`() {
        assertEquals(Oracle.METHODS, MachineCommandCodec.METHODS)
        assertEquals(Oracle.RELAYABLE_STATES, MachineCommandCodec.RELAYABLE_STATES)
    }

    @Test
    fun `a lone surrogate crosses as U+FFFD instead of failing`() {
        assertEquals(MachineCommandCodec.Decoded.Valid(MachineCommand.SetGrind("12�")), MachineCommandCodec.decode("setQcGrind", "12\uD800"))
        assertEquals(MachineCommandCodec.Decoded.Valid(MachineCommand.SetActiveProfile("a�b")), MachineCommandCodec.decode("setActiveProfile", "a\uDC00b"))
        assertEquals(null, MachineCommand.SetActiveBean("\uD800").refusal())
        assertEquals(MachineCommandCodec.Wire("setActiveBean", "�😀"), MachineCommandCodec.encode(MachineCommand.SetActiveBean("\uDC00😀")))
    }

    private fun String.escaped(): String = take(80).map { c ->
        if (c.code < 0x20 || c.code in 0x7F..0xA0 || c.isSurrogate() || Character.getType(c) == Character.FORMAT.toInt()) {
            "\\u%04X".format(c.code)
        } else {
            c.toString()
        }
    }.joinToString("", "\"", if (length > 80) "…\" ($length)" else "\"")

    /** This shell's codec and refusal rules before PLAN 65, verbatim but for
     *  names, and for X61's tapped starts (`startShot <ms>`, `STEAM,<ms>`,
     *  `HOT_WATER,<ms>`, no ESPRESSO). */
    private object Oracle {
        /** The recipe taps' words; they came with the core's codec (#860), the rest before it. */
        val STEP_ACTIONS = mapOf(
            "next" to RelayRecipeStepAction.NEXT, "skip" to RelayRecipeStepAction.SKIP, "back" to RelayRecipeStepAction.BACK,
            "redo" to RelayRecipeStepAction.REDO, "done" to RelayRecipeStepAction.DONE, "start" to RelayRecipeStepAction.START,
            "startMachine" to RelayRecipeStepAction.START_MACHINE,
            "edit" to RelayRecipeStepAction.EDIT,
        )

        fun encode(cmd: MachineCommand.Relayable, tappedMs: ULong = 0u): MachineCommandCodec.Wire? = when (cmd) {
            MachineCommand.StartShot -> MachineCommandCodec.Wire(START_SHOT, "$tappedMs")
            MachineCommand.StartSteam, MachineCommand.StartHotWater ->
                MachineCommandCodec.Wire(MACHINE_STATE, "${(cmd as MachineCommand.StateRequest).request.name},$tappedMs")
            is MachineCommand.StateRequest -> MachineCommandCodec.Wire(MACHINE_STATE, cmd.request.name)
            MachineCommand.Wake -> MachineCommandCodec.Wire(WAKE, "")
            MachineCommand.CancelMaintenance -> MachineCommandCodec.Wire(CANCEL_MAINTENANCE, "")
            MachineCommand.TareScale -> MachineCommandCodec.Wire(TARE_SCALE, "")
            MachineCommand.TareDoseScale -> MachineCommandCodec.Wire(TARE_DOSE_SCALE, "")
            is MachineCommand.PickContainer -> MachineCommandCodec.Wire(PICK_CONTAINER, "${cmd.role.string},${cmd.containerId.orEmpty()}")
            is MachineCommand.SetActiveProfile -> MachineCommandCodec.Wire(SET_ACTIVE_PROFILE, cmd.id)
            is MachineCommand.SetActiveRecipe -> MachineCommandCodec.Wire(SET_ACTIVE_RECIPE, cmd.id)
            is MachineCommand.RecipeStep ->
                MachineCommandCodec.Wire(RECIPE_STEP, "${cmd.run},${cmd.step},${STEP_ACTIONS.entries.single { it.value == cmd.action }.key},${cmd.tappedMs}")
            is MachineCommand.SetSteamStep -> MachineCommandCodec.Wire(
                SET_STEAM_STEP,
                "${cmd.run},${cmd.step},${when (val s = cmd.set) {
                    null -> "reset"
                    is RelaySteamStepSet.MilkG -> "${s.grams}g"
                    is RelaySteamStepSet.SteamS -> "${s.seconds}s"
                }},${cmd.tappedMs}",
            )
            is MachineCommand.SetBrewDose -> MachineCommandCodec.Wire(
                SET_BREW_DOSE,
                "${cmd.run},${cmd.step},${cmd.set?.let { "${it.tenthsG}${when (it.keepWater) { null -> ""; true -> "keep"; false -> "scale" }}" } ?: "reset"},${cmd.tappedMs}",
            )
            is MachineCommand.SetShotStep -> MachineCommandCodec.Wire(
                SET_SHOT_STEP,
                "${cmd.run},${cmd.step},${when (val s = cmd.set) {
                    is RelayShotStepSet.Dose -> "dose:${s.tenthsG ?: "reset"}"
                    is RelayShotStepSet.Yield -> "yield:${s.tenthsG ?: "reset"}"
                    is RelayShotStepSet.Ratio -> "ratio:${s.hundredths}"
                    is RelayShotStepSet.KeepYield -> if (s.keep) "keep" else "scale"
                    RelayShotStepSet.Reset -> "reset"
                }},${cmd.tappedMs}",
            )
            is MachineCommand.EndRecipe -> MachineCommandCodec.Wire(END_RECIPE, "${cmd.run},${cmd.step},${cmd.tappedMs}")
            is MachineCommand.SetActiveBean -> MachineCommandCodec.Wire(SET_ACTIVE_BEAN, cmd.id.orEmpty())
            is MachineCommand.SetActiveGrinder ->
                MachineCommandCodec.Wire(SET_ACTIVE_GRINDER, cmd.id?.let { id -> cmd.name?.let { "$id$GRINDER_NAME$it" } ?: id }.orEmpty())
            is MachineCommand.QuickSave -> MachineCommandCodec.Wire(
                QUICK_SAVE,
                when {
                    cmd.copyName == null -> if (cmd.toProfile) "profile" else ""
                    cmd.asNew -> "$SAVE_AS_NEW${cmd.copyName}"
                    cmd.toProfile -> "$SAVE_COPY${cmd.copyName}"
                    else -> "recipe:${cmd.copyName}"
                },
            )
            is MachineCommand.SetStopOnWeight -> MachineCommandCodec.Wire(SET_STOP_ON_WEIGHT, cmd.on.toString())
            is MachineCommand.SetAutoTare -> MachineCommandCodec.Wire(SET_AUTO_TARE, cmd.on.toString())
            is MachineCommand.SetQc -> null
            is MachineCommand.SetGrind -> MachineCommandCodec.Wire(SET_QC_GRIND, cmd.grind)
            is MachineCommand.AdjustCup -> error("compared by round trip")
            is MachineCommand.ResetCup -> MachineCommandCodec.Wire(RESET_CUP, cmd.field?.string ?: "")
        }

        fun decode(method: String, args: String): MachineCommandCodec.Decoded {
            val command = parse(method, args) ?: return MachineCommandCodec.Decoded.Invalid(parseRefusal(method, args))
            val tapped = when (method) {
                START_SHOT -> args.tapped()
                MACHINE_STATE -> args.substringAfter(',', "").tapped()
                else -> null
            }
            return refusal(command)?.let { MachineCommandCodec.Decoded.Invalid(it) } ?: MachineCommandCodec.Decoded.Valid(command, tapped)
        }

        val METHODS: Set<String> = setOf(
            START_SHOT, MACHINE_STATE, WAKE, CANCEL_MAINTENANCE, TARE_SCALE, TARE_DOSE_SCALE, PICK_CONTAINER, SET_ACTIVE_PROFILE, SET_ACTIVE_RECIPE, RECIPE_STEP, END_RECIPE, SET_STEAM_STEP, SET_BREW_DOSE, SET_SHOT_STEP,
            SET_ACTIVE_BEAN, SET_STOP_ON_WEIGHT, SET_AUTO_TARE, ADJUST_CUP, RESET_CUP,
            SET_ACTIVE_GRINDER, QUICK_SAVE, SET_QC_GRIND,
        )

        private val stateRequests: Map<String, MachineCommand.Relayable> = buildMap {
            for (cmd in listOf(
                MachineCommand.Stop, MachineCommand.Sleep,
                MachineCommand.StartFlush, MachineCommand.StartSteamRinse, MachineCommand.StartDescale,
                MachineCommand.StartClean,
            )) put(cmd.request.name, cmd)
        }

        /** X61: the starts that carry their tapped time, `<state>,<ms>`. */
        private val tappedStates: Map<String, MachineCommand.Relayable> =
            listOf(MachineCommand.StartSteam, MachineCommand.StartHotWater).associateBy { it.request.name }

        val RELAYABLE_STATES: Set<String> get() = stateRequests.keys + tappedStates.keys

        private fun String.tapped(): ULong? = takeIf { t -> t.isNotEmpty() && t.all { it in '0'..'9' } }?.toULongOrNull()

        fun refusal(cmd: MachineCommand.Relayable): String? = when (cmd) {
            is MachineCommand.SetActiveProfile -> idRefusal(cmd.id)
            is MachineCommand.SetActiveRecipe -> idRefusal(cmd.id)
            is MachineCommand.RecipeStep -> tapRefusal(cmd.run, cmd.step)
            is MachineCommand.EndRecipe -> tapRefusal(cmd.run, cmd.step)
            is MachineCommand.SetSteamStep -> tapRefusal(cmd.run, cmd.step)
            is MachineCommand.SetBrewDose -> tapRefusal(cmd.run, cmd.step)
            is MachineCommand.SetShotStep -> tapRefusal(cmd.run, cmd.step)
            is MachineCommand.SetActiveBean -> cmd.id?.let(::idRefusal)
            is MachineCommand.PickContainer -> cmd.containerId?.let(::idRefusal)
            is MachineCommand.SetActiveGrinder -> when {
                cmd.id == null -> null
                cmd.name == null -> idRefusal(cmd.id) ?: "a grinder pick needs its name"
                else -> idRefusal(cmd.id) ?: nameRefusal(cmd.name)
            }
            is MachineCommand.SetQc -> qcRefusal(cmd.field, cmd.value)
            is MachineCommand.SetGrind -> {
                val text = cmd.grind.trim()
                val number = coffee.crema.beans.grindNumber(text)
                when {
                    text.isEmpty() -> "a grind is required"
                    text.length > MAX_GRIND_LENGTH || cmd.grind.any { it.isISOControl() || Character.getType(it) == Character.FORMAT.toInt() } -> "malformed grind"
                    number != null && !number.within(0.0..MAX_GRIND) -> "grind out of range: $text"
                    else -> null
                }
            }
            is MachineCommand.AdjustCup -> {
                val q = CoreBounds.qc
                val c = cmd.changes
                fun Float?.ok(range: ClosedFloatingPointRange<Double>) = this == null || toDouble().within(range)
                val inRange =  c.dose.ok(q.doseG.min.toDouble()..q.doseG.max.toDouble()) &&
                    (c.yield == 0f || c.yield.ok( q.overrideYieldG.min.toDouble()..CoreBounds.editor.yieldG.max.toDouble())) &&
                    c.ratio.ok(q.ratio.min.toDouble()..q.ratio.max.toDouble()) &&
                    c.brewTemp.ok(0.0..ProfileBounds.INSTANCE.maxTemperatureC.toDouble()) &&
                    c.preinf.ok(0.0..MAX_PREINF_S)
                when {
                    c == coffee.crema.core.CupChanges() -> "a cup change needs a value"
                    c.yield != null && c.ratio != null -> "a yield in grams and as a ratio together"
                    inRange -> null
                    else -> "cup change out of range"
                }
            }
            is MachineCommand.QuickSave -> when {
                cmd.copyName == null -> if (cmd.asNew) "Save as new needs a name" else null
                cmd.copyName.isBlank() -> "a copy needs a name"
                cmd.copyName.length > MAX_NAME_LENGTH || cmd.copyName.any { it.isISOControl() } -> "malformed name"
                else -> null
            }
            else -> null
        }

        private fun tapRefusal(run: String, step: String): String? =
            if (',' in run) "malformed id" else idRefusal(run) ?: idRefusal(step)

        /** The last fields from the right, the run from the left: the rest is the step. */
        private fun recipeTap(method: String, args: String): MachineCommand.Relayable? {
            val f = args.split(',')
            val tail = if (method == END_RECIPE) 1 else 2
            if (f.size < 2 + tail) return null
            val at = f.last().takeIf { t -> t.isNotEmpty() && t.all { it in '0'..'9' } }?.toULongOrNull() ?: return null
            val step = f.subList(1, f.size - tail).joinToString(",")
            if (method == SET_STEAM_STEP) {
                val value = f[f.size - 2]
                val n = value.dropLast(1).takeIf { t -> t.isNotEmpty() && t.all { it in '0'..'9' } }?.toUShortOrNull()
                return when {
                    value == "reset" -> MachineCommand.SetSteamStep(f[0], step, null, at)
                    n != null && value.last() == 'g' -> MachineCommand.SetSteamStep(f[0], step, RelaySteamStepSet.MilkG(n), at)
                    n != null && value.last() == 's' -> MachineCommand.SetSteamStep(f[0], step, RelaySteamStepSet.SteamS(n), at)
                    else -> null
                }
            }
            if (method == SET_BREW_DOSE) {
                val value = f[f.size - 2]
                if (value == "reset") return MachineCommand.SetBrewDose(f[0], step, null, at)
                val keep = if (value.endsWith("keep")) true else if (value.endsWith("scale")) false else null
                val n = value.removeSuffix("keep").removeSuffix("scale").takeIf { t -> t.isNotEmpty() && t.all { it in '0'..'9' } }?.toUShortOrNull()
                return n?.let { MachineCommand.SetBrewDose(f[0], step, RelayBrewDoseSet(it, keep), at) }
            }
            if (method == SET_SHOT_STEP) {
                val value = f[f.size - 2]
                val n = value.substringAfter(':', "").takeIf { t -> t.isNotEmpty() && t.all { it in '0'..'9' } }?.toUShortOrNull()
                val set = when {
                    value == "keep" -> RelayShotStepSet.KeepYield(true)
                    value == "scale" -> RelayShotStepSet.KeepYield(false)
                    value == "reset" -> RelayShotStepSet.Reset
                    value == "dose:reset" -> RelayShotStepSet.Dose(null)
                    value == "yield:reset" -> RelayShotStepSet.Yield(null)
                    n == null -> null
                    value.startsWith("dose:") -> RelayShotStepSet.Dose(n)
                    value.startsWith("yield:") -> RelayShotStepSet.Yield(n)
                    value.startsWith("ratio:") -> RelayShotStepSet.Ratio(n)
                    else -> null
                }
                return set?.let { MachineCommand.SetShotStep(f[0], step, it, at) }
            }
            return if (method == END_RECIPE) MachineCommand.EndRecipe(f[0], step, at)
            else STEP_ACTIONS[f[f.size - 2]]?.let { MachineCommand.RecipeStep(f[0], step, it, at) }
        }

        fun qcRefusal(field: QcField, value: Float): String? {
            if (field == QcField.STEAM_TEMP && value == 0f) return null
            val (label, range) = when (field) {
                QcField.STEAM_TIME -> "steam time" to CoreBounds.qc.steamTimeS.let { it.min.toDouble()..it.max.toDouble() }
                QcField.STEAM_FLOW -> "steam flow" to CoreBounds.qc.steamFlowMlS.let { it.min.toDouble()..it.max.toDouble() }
                QcField.STEAM_TEMP -> "steam temperature" to CoreBounds.qc.steamTempC.let { it.min.toDouble()..it.max.toDouble() }
                QcField.HOT_WATER_TEMP -> "hot-water temperature" to QcBounds.WATER_TEMP_MIN_C..QcBounds.WATER_TEMP_MAX_C
                QcField.HOT_WATER_VOLUME -> "hot-water volume" to HotWaterUi.bounds.volumeMl.let { it.min.toDouble()..it.max.toDouble() }
                QcField.FLUSH_TIME -> "flush time" to CoreBounds.qc.flushTimeS.let { it.min.toDouble()..it.max.toDouble() }
                QcField.FLUSH_TEMP -> "flush temperature" to CoreBounds.qc.flushTempC.let { it.min.toDouble()..it.max.toDouble() }
            }
            return if (value.toDouble().within(range)) null else "$label out of range: $value"
        }

        private fun parse(method: String, args: String): MachineCommand.Relayable? = when (method) {
            START_SHOT -> MachineCommand.StartShot.takeIf { args.tapped() != null }
            WAKE -> MachineCommand.Wake.takeIf { args.isEmpty() }
            CANCEL_MAINTENANCE -> MachineCommand.CancelMaintenance.takeIf { args.isEmpty() }
            TARE_SCALE -> MachineCommand.TareScale.takeIf { args.isEmpty() }
            TARE_DOSE_SCALE -> MachineCommand.TareDoseScale.takeIf { args.isEmpty() }
            PICK_CONTAINER -> if (',' !in args) null else ScaleRole.entries.firstOrNull { it.string == args.substringBefore(',') }
                ?.let { MachineCommand.PickContainer(it, args.substringAfter(',').ifEmpty { null }) }
            RESET_CUP -> if (args.isEmpty()) {
                MachineCommand.ResetCup()
            } else {
                coffee.crema.core.CupField.entries.firstOrNull { it.string == args }?.let { MachineCommand.ResetCup(it) }
            }
            MACHINE_STATE -> if (',' in args) {
                tappedStates[args.substringBefore(',')]?.takeIf { args.substringAfter(',').tapped() != null }
            } else {
                stateRequests[args]
            }
            SET_ACTIVE_PROFILE -> MachineCommand.SetActiveProfile(args)
            SET_ACTIVE_RECIPE -> MachineCommand.SetActiveRecipe(args)
            RECIPE_STEP, END_RECIPE, SET_STEAM_STEP, SET_BREW_DOSE, SET_SHOT_STEP -> recipeTap(method, args)
            SET_ACTIVE_BEAN -> MachineCommand.SetActiveBean(args.ifEmpty { null })
            SET_ACTIVE_GRINDER -> {
                val cut = args.indexOf(GRINDER_NAME)
                when {
                    args.isEmpty() -> MachineCommand.SetActiveGrinder(null, null)
                    cut < 0 -> MachineCommand.SetActiveGrinder(args, null)
                    else -> MachineCommand.SetActiveGrinder(args.substring(0, cut), args.substring(cut + 1))
                }
            }
            SET_QC_GRIND -> MachineCommand.SetGrind(args)
            QUICK_SAVE -> when {
                args.isEmpty() -> MachineCommand.QuickSave(copyName = null, asNew = false)
                args == "profile" -> MachineCommand.QuickSave(copyName = null, asNew = false, toProfile = true)
                args.startsWith(SAVE_COPY) -> MachineCommand.QuickSave(args.removePrefix(SAVE_COPY), asNew = false)
                args.startsWith("recipe:") -> MachineCommand.QuickSave(args.removePrefix("recipe:"), asNew = false, toProfile = false)
                args.startsWith(SAVE_AS_NEW) -> MachineCommand.QuickSave(args.removePrefix(SAVE_AS_NEW), asNew = true)
                else -> null
            }
            SET_STOP_ON_WEIGHT -> flag(args)?.let { MachineCommand.SetStopOnWeight(it) }
            SET_AUTO_TARE -> flag(args)?.let { MachineCommand.SetAutoTare(it) }
            ADJUST_CUP -> adjustCup(args)
            else -> null
        }

        private fun parseRefusal(method: String, args: String): String = when {
            method == START_SHOT && args.isEmpty() -> START_WITHOUT_TIME
            method == START_SHOT -> "startShot takes <tapped ms>"
            method == MACHINE_STATE && args in tappedStates -> START_WITHOUT_TIME
            method == MACHINE_STATE -> "machine state not relayable: ${args.take(32)}"
            method == SET_STOP_ON_WEIGHT || method == SET_AUTO_TARE -> "$method needs true or false"
            method == ADJUST_CUP -> "adjustCup needs this cup's changes as JSON"
            method == PICK_CONTAINER -> "pickContainer takes <cup|dose>,<container id or nothing>"
            method == RESET_CUP -> "resetCup takes nothing or a cup value"
            method == RECIPE_STEP -> "recipeStep takes <run>,<step>,<action>,<tapped ms>"
            method == END_RECIPE -> "endRecipe takes <run>,<step>,<tapped ms>"
            method == SET_STEAM_STEP -> "setSteamStep takes <run>,<step>,<grams>g|<seconds>s|reset,<tapped ms>"
            method == SET_BREW_DOSE -> "setBrewDose takes <run>,<step>,<tenths of a gram>[keep|scale]|reset,<tapped ms>"
            method == SET_SHOT_STEP -> "setShotStep takes <run>,<step>,dose:<tenths of a gram>|yield:<tenths of a gram>|ratio:<hundredths>|dose:reset|yield:reset|keep|scale|reset,<tapped ms>"
            method == QUICK_SAVE -> "quickSave takes nothing, profile, copy:<name>, recipe:<name> or new:<name>"
            method in METHODS -> "$method takes no arguments"
            else -> "unknown relayed control: ${method.take(32)}"
        }

        private fun flag(args: String): Boolean? = when (args) {
            "true" -> true
            "false" -> false
            else -> null
        }

        private val lenient = kotlinx.serialization.json.Json { ignoreUnknownKeys = true }

        /** A `CupChanges` JSON object; unknown keys ignored. */
        private fun adjustCup(args: String): MachineCommand.AdjustCup? = runCatching {
            val o = lenient.parseToJsonElement(args) as kotlinx.serialization.json.JsonObject
            // Numbers only, as the core reads them: a quoted number is malformed.
            require(o.values.all { it is kotlinx.serialization.json.JsonNull || (it is kotlinx.serialization.json.JsonPrimitive && !it.isString) })
            MachineCommand.AdjustCup(lenient.decodeFromString(coffee.crema.core.CupChanges.serializer(), args))
        }.getOrNull()

        private fun idRefusal(id: String): String? = when {
            id.isEmpty() -> "an id is required"
            id.length > MAX_ID_LENGTH || id.any { it.isISOControl() } -> "malformed id"
            else -> null
        }

        private fun nameRefusal(name: String): String? = when {
            name.isBlank() -> "a name is required"
            name.length > MAX_NAME_LENGTH || name.any { it.isISOControl() } -> "malformed name"
            else -> null
        }

        private fun Double.within(range: ClosedFloatingPointRange<Double>): Boolean = isFinite() && this in range

        private const val START_SHOT = "startShot"
        private const val START_WITHOUT_TIME = "Update Crema on this device to start the machine from it"
        private const val MACHINE_STATE = "machineState"
        private const val WAKE = "wake"
        private const val CANCEL_MAINTENANCE = "cancelMaintenance"
        private const val TARE_SCALE = "tareScale"
        private const val TARE_DOSE_SCALE = "tareDoseScale"
        private const val PICK_CONTAINER = "pickContainer"
        private const val SET_ACTIVE_PROFILE = "setActiveProfile"
        private const val RECIPE_STEP = "recipeStep"
        private const val END_RECIPE = "endRecipe"
        private const val SET_STEAM_STEP = "setSteamStep"
        private const val SET_BREW_DOSE = "setBrewDose"
        private const val SET_SHOT_STEP = "setShotStep"
        private const val SET_ACTIVE_RECIPE = "setActiveRecipe"
        private const val SET_ACTIVE_BEAN = "setActiveBean"
        private const val SET_STOP_ON_WEIGHT = "setStopOnWeight"
        private const val SET_AUTO_TARE = "setAutoTare"
        private const val ADJUST_CUP = "adjustCup"
        private const val RESET_CUP = "resetCup"
        private const val SET_ACTIVE_GRINDER = "setActiveGrinder"
        private const val QUICK_SAVE = "quickSave"
        private const val SET_QC_GRIND = "setQcGrind"
        private const val GRINDER_NAME = '\n'
        private const val SAVE_COPY = "copy:"
        private const val SAVE_AS_NEW = "new:"
        private const val MAX_ID_LENGTH = 128
        private const val MAX_NAME_LENGTH = 128
        private const val MAX_PREINF_S = 300.0
        private const val MAX_GRIND = 10_000.0
        private const val MAX_GRIND_LENGTH = 32
    }
}
