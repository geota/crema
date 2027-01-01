package coffee.crema.visualizer

import coffee.crema.history.StoredShot
import coffee.crema.history.effectiveGrindSetting
import coffee.crema.history.beanLabel
import coffee.crema.history.putStepFacts
import coffee.crema.history.stepFactsOf
import coffee.crema.core.exportCremaJsonl
import coffee.crema.core.importCremaJsonl
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/*
 * Flat Android `StoredShot` → the Rust wire `de1_domain::StoredShot` JSON —
 * the shape `export_v2_json_shot` (FFI) consumes and the web shell persists
 * natively (`formatVersion: 3`, nested `record.samples` of `TimedSample`).
 *
 * Android's history store still carries its own flat shape (the tracked
 * StoredShot-migration debt); this assembler is the explicit bridge so the
 * Visualizer payload comes out of the SAME core exporter as the web's —
 * identical wire bytes, no shell-side v2 mirror. When the store migrates to
 * the wire shape, this file deletes.
 */

/** The shot's canonical final weight for de-dup matching (web `shotFinalWeight`):
 *  final sample weight, then peak sample weight, then the journal yield. */
fun shotFinalWeight(shot: StoredShot): Float? {
    val weights = shot.samples.mapNotNull { it.weight }
    return weights.lastOrNull() ?: weights.maxOrNull() ?: shot.yieldG
}

/**
 * [s] as the core's shape holds it ([wireShotJson]'s sample): a frame not
 * known is frame 0, and an overlay channel at 0 is no signal (null). A backup
 * writes every sample so, and so do history rows in the core's shape (#1262):
 * a curve read back is checked against this.
 */
fun wireSample(s: coffee.crema.ui.TelemetrySample): coffee.crema.ui.TelemetrySample = s.copy(
    frameNumber = s.frameNumber ?: 0,
    weight = s.weight?.takeIf { it != 0f },
    weightFlow = s.weightFlow?.takeIf { it != 0f },
    resistance = s.resistance?.takeIf { it != 0f },
    resistanceWeight = s.resistanceWeight?.takeIf { it != 0f },
)

/** Assemble the Rust wire `StoredShot` JSON for [shot]. Its grinder is the
 *  shot's own [StoredShot.grinderModel]: none is none, never the Settings
 *  grinder (REVIEW-FINAL S3).
 *
 *  [forBackup] preserves the locally-held identity fields the Visualizer UPLOAD
 *  path intentionally nulls (the server assigns `visualizerId`; the upload omits
 *  the per-shot grind) so a whole-app backup round-trips them (issue 01). Leave
 *  it false for the upload path. */
fun wireShotJson(shot: StoredShot, forBackup: Boolean = false): JsonObject {
    return buildJsonObject {
        put("formatVersion", 3)
        put("id", shot.id)
        put("completedAt", shot.completedAtMs)
        // `put(key, String?)` emits JsonNull for null; the old
        // `?.let { put } ?: put(JsonNull)` form silently overwrote a set value
        // with null (put returns the previous value, so the elvis always fired).
        put("profileName", shot.profileName)
        // Omitted when absent, as the core writes it (existing bytes unchanged).
        shot.profileId?.let { put("profileId", it) }
        // Embed the recipe (#12) so the uploaded shot round-trips through Visualizer
        // as a real, importable profile — not an empty stub. Absent for shots
        // captured before this field existed (older records ride without it).
        shot.profile?.let { put("profile", it) }
        put(
            "metadata",
            buildJsonObject {
                put("dose", shot.doseG)
                put("yieldOut", shot.yieldG)
                put("beans", shot.beanLabel)
                // Backup keeps the RAW per-shot dial only (materialising the bean
                // fallback would turn it into a per-shot value on restore); the
                // upload sends the effective grind — recorded/edited value, else
                // the bean's reference — the exact string History displays, so
                // the v2 export emits the grinder block Visualizer shows
                // (issue #16: grind edits must reach the uploaded copy).
                if (forBackup) {
                    put("grinderSetting", shot.grindSetting?.takeIf { it.isNotBlank() })
                } else {
                    put("grinderSetting", shot.effectiveGrindSetting)
                }
                put("notes", shot.notes)
                put("rating", shot.rating ?: 0)
                // Brew Log water-in (issue #10) — a backup must keep it.
                if (forBackup) shot.waterG?.let { put("waterG", it) }
                if (forBackup) shot.nextPlan?.let { put("nextPlan", it) }
                // Where the dose came from (#664): a backup keeps it.
                if (forBackup) shot.doseSource?.let { put("doseSource", it) }
                if (forBackup) shot.doseWeighed?.let { put("doseWeighed", it) }
                // Who made / drank it: the v2 export turns these into de1app's
                // my_name / drinker_name, the Decent record into baristaName /
                // drinkerName — so they ride the upload too, not just a backup.
                shot.barista?.let { put("barista", it) }
                shot.drinker?.let { put("drinker", it) }
                put("tds", shot.tds)
                put("extractionYield", shot.extractionYield)
            },
        )
        put(
            "record",
            buildJsonObject {
                put("duration", shot.durationMs)
                put(
                    "samples",
                    buildJsonArray {
                        shot.samples.forEach { s ->
                            add(
                                buildJsonObject {
                                    put("elapsed", s.elapsedMs)
                                    put(
                                        "sample",
                                        buildJsonObject {
                                            put("sampleTime", 0)
                                            put("groupPressure", s.pressure)
                                            put("groupFlow", s.flow)
                                            put("headTemp", s.headTemp)
                                            put("mixTemp", s.mixTemp)
                                            put("setHeadTemp", s.setHeadTemp)
                                            put("setMixTemp", s.setHeadTemp)
                                            put("setGroupPressure", s.setGroupPressure)
                                            put("setGroupFlow", s.setGroupFlow)
                                            put("frameNumber", s.frameNumber ?: 0)
                                            put("steamTemp", 0)
                                        },
                                    )
                                    // Overlay channels ride only when known —
                                    // the shell treats 0 / absent as "no signal".
                                    s.weight?.takeIf { it != 0f }?.let { put("scaleWeight", it) }
                                    s.weightFlow?.takeIf { it != 0f }?.let { put("scaleFlowWeight", it) }
                                    s.dispensedVolume.takeIf { it != 0f }?.let { put("dispensedVolume", it) }
                                    s.resistance?.takeIf { it != 0f }?.let { put("resistance", it) }
                                    s.resistanceWeight?.takeIf { it != 0f }?.let { put("resistanceWeight", it) }
                                },
                            )
                        }
                    },
                )
            },
        )
        put(
            "bean",
            // The bean snapshot (roaster / roast date / roast level) frozen at shot
            // time — issue 06. `put(key, value?)` emits JsonNull for null; do NOT use
            // `x?.let { put } ?: put(JsonNull)` (put returns the *previous* value, so
            // the elvis always overwrites with null).
            shot.bean?.let { b ->
                buildJsonObject {
                    put("beanId", b.beanId)
                    put("name", b.name)
                    put("roasterName", b.roasterName)
                    put("roastedOn", b.roastedOn)
                    put("roastLevel", b.roastLevel?.toInt())
                    put("tags", buildJsonArray { b.tags?.forEach { add(JsonPrimitive(it)) } })
                    // The bag's reference dial + grinder — Decent's grinder
                    // fallbacks, and preserved through a backup.
                    put("grinderSetting", b.grinderSetting)
                    put("grinder", b.grinder)
                    b.notes?.let { put("notes", it) }
                }
            } ?: JsonNull,
        )
        put("grinderModel", resolveGrinderModel(shot))
        // Omitted when absent, as the core writes it (#488).
        shot.grinderId?.let { put("grinderId", it) }
        put("tags", buildJsonArray { shot.tags.forEach { add(JsonPrimitive(it)) } })
        // The stop-at-weight target dialled for this shot (Decent's `targetYield`).
        put("yieldTarget", shot.yieldTargetG)
        if (forBackup && shot.brewTempC != null) put("brewTempTarget", shot.brewTempC) else put("brewTempTarget", JsonNull)
        // The as-run pre-infusion and the stop switches (F10, from the core);
        // the v2 exporter writes them to `metadata.crema`.
        put("preinfuseTarget", shot.preinfuseTargetS)
        put("stopOnWeight", shot.stopOnWeight)
        put("autoTare", shot.autoTare)
        shot.stopReason?.let { put("stopReason", it) }
        if (shot.stopEstimated) put("stopEstimated", true)
        if (shot.stopByScaleButton) put("stopByScaleButton", true)
        // Local only: backups carry them, uploads never do.
        if (forBackup) putStepFacts(shot.stepFacts)
        if (forBackup) shot.estimatedYieldG?.let { put("estimatedYield", it) }
        // Local only (#673): backups carry it, uploads never do.
        if (forBackup) shot.flowMultiplier?.let { put("flowMultiplier", it) }
        // Local only (#675), as the core writes it: omitted when absent.
        if (forBackup) shot.estimateModelShots?.let { put("estimateModelShots", it) }
        if (forBackup) shot.privacy?.let { put("privacy", it) }
        // Server-assigned on upload (rides as null); preserved for a backup so a
        // restore PATCHes the same Visualizer row instead of duplicating it.
        if (forBackup) put("visualizerId", shot.visualizerId) else put("visualizerId", JsonNull)
        put("deletedAt", JsonNull)
        // Decent (#84): the server id is local identity, like visualizerId —
        // kept for a backup, omitted from the upload. The machine is the
        // nested core `ShotMachine` built from the flat stamped fields.
        if (forBackup) shot.decentId?.let { put("decentId", it) }
        if (forBackup) shot.visualizerUpdatedAt?.let { put("visualizerUpdatedAt", it) }
        // Omitted when false, as the core does, so an unpinned row's bytes don't change.
        if (forBackup && shot.pinned) put("pinned", true)
        // Nor is the shot to match: this history's own, never uploaded.
        if (forBackup && shot.matchMark && shot.pinned) put("matchMark", true)
        // The replay mark (#488 batch 6), omitted when false as the core does.
        if (forBackup && shot.replay) put("replay", true)
        // The mirror-copy mark (#488 follow-up 51), omitted when false as the core does.
        if (forBackup && shot.mirrorCopy) put("mirrorCopy", true)
        // The grinder (#488 phase 2): the speed goes everywhere (the core's
        // Visualizer text appends it, "480 700rpm"); the observation is local
        // identity, backup only. Both omitted when absent, as the core does.
        shot.grindRpm?.let { put("grindRpm", it) }
        if (forBackup) shot.grinderObserved?.let { put("grinderObserved", it) }
        if (forBackup) shot.bagDebitG?.let { put("bagDebit", it) }
        // Brew Log fields (issue #10) — local-only rows, so backup only; the
        // core StoredShot carries them, and the restore inverts them below.
        if (forBackup) {
            shot.brewMethod?.let { put("brewMethod", it) }
            shot.brewMethodLabel?.let { put("brewMethodLabel", it) }
            shot.recipeName?.let { put("recipeName", it) }
            // The run link and the run-only mark (recipes-unified §4.1),
            // kept as the core wrote them; omitted when absent, as it does.
            shot.run?.let { put("run", it) }
            if (shot.runOnly) put("runOnly", true)
            shot.brewSeries?.let {
                put("brewSeries", backupJson.encodeToJsonElement(coffee.crema.core.BrewSeries.serializer(), it))
            }
        }
        shotMachineOf(shot)?.let { m ->
            put(
                "machine",
                buildJsonObject {
                    put("serialNumber", m.serialNumber)
                    m.firmwareVersion?.let { put("firmwareVersion", it) }
                    m.model?.let { put("model", it) }
                },
            )
        }
    }
}

/** The shot's stamped DE1 identity as the core `ShotMachine`, or null when none was stamped. */
fun shotMachineOf(shot: coffee.crema.history.ShotMeta): coffee.crema.core.ShotMachine? =
    shot.machineSerial?.takeIf { it.isNotBlank() }?.let {
        coffee.crema.core.ShotMachine(serialNumber = it, firmwareVersion = shot.machineFirmware, model = shot.machineModel)
    }

/**
 * Materialise a pulled remote shot as a local flat [StoredShot] stub — the
 * Android mirror of web `storedShotFromWire`. `wire` is the core's `WireShot`
 * JSON (`clock` already unix MS); `samplesJson` is the core's `TimedSample[]`
 * JSON from `samples_from_visualizer_detail` (empty → metadata-only stub).
 */
fun storedShotFromWire(wire: JsonObject, samplesJson: String?, json: kotlinx.serialization.json.Json): StoredShot? {
    fun str(k: String) = wire[k]?.let { (it as? kotlinx.serialization.json.JsonPrimitive)?.contentOrNull }
    fun num(k: String) = str(k)?.toDoubleOrNull()
    val vid = str("id") ?: return null
    val samples = samplesJson?.let { parseTimedSamples(it, json) } ?: emptyList()
    // The remote's bean / grinder journal fields → an unlinked ShotBean
    // snapshot (no beanId — the pull doesn't re-link the local library).
    // Issue #44: these used to be dropped, so a synced shot lost its bean.
    val wb = wire["bean"] as? JsonObject
    fun beanStr(k: String) = (wb?.get(k) as? JsonPrimitive)?.contentOrNull
    val beanName = beanStr("bean_type")
    val beanRoaster = beanStr("bean_brand")
    val bean = if (beanName != null || beanRoaster != null) {
        coffee.crema.core.ShotBean(
            beanId = null,
            // A brand-only remote still renders: it becomes the name and the
            // roaster slot stays empty (avoids a "Sey · Sey" label).
            name = beanName ?: beanRoaster.orEmpty(),
            roasterName = if (beanName != null) beanRoaster else null,
            roastedOn = beanStr("roast_date"),
            roastLevel = beanStr("roast_level")?.toIntOrNull()?.takeIf { it in 0..255 }?.toUByte(),
            grinderSetting = beanStr("grinder_setting"),
            grinder = beanStr("grinder_model"),
        )
    } else {
        null
    }
    return StoredShot(
        id = "${coffee.crema.history.PULLED_SHOT_ID_PREFIX}$vid",
        completedAtMs = num("clock")?.toLong() ?: 0L,
        durationMs = num("duration_ms")?.toLong() ?: 0L,
        yieldG = num("final_weight_g")?.toFloat(),
        doseG = null,
        peakPressure = samples.maxOfOrNull { it.pressure },
        peakTemp = samples.maxOfOrNull { it.headTemp },
        profileName = str("profile_title"),
        bean = bean,
        rating = num("rating")?.toInt()?.takeIf { it > 0 },
        notes = str("notes"),
        // Final review 06 #1: dropped before, so an edit wiped the remote one.
        barista = str("barista")?.trim()?.takeIf { it.isNotEmpty() },
        // The whole pulled series (F10): a re-upload must reproduce it.
        samples = samples,
        visualizerId = vid,
        // "480 700rpm" stays whole on the bean; the core read its speed off it.
        grindRpm = beanStr("grind_rpm")?.toIntOrNull()?.takeIf { it > 0 },
    )
}

/**
 * Inverse of [wireShotJson]: materialise a backup/core-shape `StoredShot` JSON
 * object (the shape the core backup exporter emits, the core's shot assembly
 * returns and the web shell persists natively — `formatVersion` /
 * `completedAt` / nested `record.samples`) back into Android's flat
 * [StoredShot] — for whole-app backup RESTORE (issue 01) and, since F10, for
 * every captured shot (`CremaBridge.takeStoredShot`): the one adapter from the
 * core shape to the flat model. Distinct
 * from [storedShotFromWire], which parses the Visualizer *detail* shape
 * (`clock` / `duration_ms`), not this. Peaks are re-derived from the samples
 * (the core stores none). Returns null only when `id` is absent.
 */
fun storedShotFromBackupJson(o: JsonObject, json: kotlinx.serialization.json.Json): StoredShot? {
    fun boolOf(k: String) = (o[k] as? JsonPrimitive)?.contentOrNull?.toBooleanStrictOrNull()
    fun str(k: String) = (o[k] as? JsonPrimitive)?.contentOrNull
    fun longOf(s: String?): Long? = s?.toLongOrNull() ?: s?.toDoubleOrNull()?.toLong()
    val id = str("id") ?: return null
    val meta = o["metadata"] as? JsonObject
    fun metaStr(k: String) = (meta?.get(k) as? JsonPrimitive)?.contentOrNull
    val record = o["record"] as? JsonObject
    val durationMs = longOf((record?.get("duration") as? JsonPrimitive)?.contentOrNull) ?: 0L
    val samples = record?.get("samples")?.let { parseTimedSamples(it.toString(), json) } ?: emptyList()
    // Decode the bean snapshot with the generated serializer (its wire keys match
    // what wireShotJson emits); fall back to null rather than dropping the shot.
    val bean = (o["bean"] as? JsonObject)?.let {
        runCatching { json.decodeFromString(coffee.crema.core.ShotBean.serializer(), it.toString()) }.getOrNull()
    }
    val machine = o["machine"] as? JsonObject
    fun machineStr(k: String) = (machine?.get(k) as? JsonPrimitive)?.contentOrNull?.takeIf { it.isNotBlank() }
    return StoredShot(
        id = id,
        completedAtMs = longOf(str("completedAt")) ?: 0L,
        durationMs = durationMs,
        yieldG = metaStr("yieldOut")?.toFloatOrNull(),
        doseG = metaStr("dose")?.toFloatOrNull(),
        // Text as stored (REVIEW-FINAL M1): "2.1.3" and "18 clicks" survive.
        grindSetting = coffee.crema.beans.grindTextOf(meta?.get("grinderSetting") as? JsonPrimitive),
        peakPressure = samples.maxOfOrNull { it.pressure },
        peakTemp = samples.maxOfOrNull { it.headTemp },
        profileName = str("profileName"),
        profileId = str("profileId")?.takeIf { it.isNotBlank() },
        bean = bean,
        rating = metaStr("rating")?.toIntOrNull()?.takeIf { it > 0 },
        notes = metaStr("notes"),
        // The whole series (F10): the core's record, or a backup's.
        samples = samples,
        privacy = str("privacy"),
        profile = o["profile"] as? JsonObject,
        tags = (o["tags"] as? kotlinx.serialization.json.JsonArray)
            ?.mapNotNull { (it as? JsonPrimitive)?.contentOrNull }
            .orEmpty(),
        preinfuseTargetS = str("preinfuseTarget")?.toFloatOrNull(),
        stopOnWeight = boolOf("stopOnWeight"),
        autoTare = boolOf("autoTare"),
        stopReason = str("stopReason")?.takeIf { it.isNotBlank() },
        stopEstimated = boolOf("stopEstimated") == true,
        stopByScaleButton = boolOf("stopByScaleButton") == true,
        stepFacts = stepFactsOf(o),
        estimatedYieldG = str("estimatedYield")?.toFloatOrNull()?.takeIf { it.isFinite() && it > 0f },
        flowMultiplier = str("flowMultiplier")?.toFloatOrNull()?.takeIf { it.isFinite() && it > 0f },
        estimateModelShots = str("estimateModelShots")?.toIntOrNull()?.takeIf { it > 0 },
        visualizerId = str("visualizerId"),
        yieldTargetG = str("yieldTarget")?.toFloatOrNull(),
        decentId = str("decentId")?.takeIf { it.isNotBlank() },
        visualizerUpdatedAt = str("visualizerUpdatedAt")?.toLongOrNull(),
        pinned = boolOf("pinned") == true,
        matchMark = boolOf("matchMark") == true,
        replay = boolOf("replay") == true,
        mirrorCopy = boolOf("mirrorCopy") == true,
        grinderObserved = o["grinderObserved"] as? JsonObject,
        grindRpm = str("grindRpm")?.toIntOrNull()?.takeIf { it > 0 },
        bagDebitG = str("bagDebit")?.toFloatOrNull(),
        machineSerial = machineStr("serialNumber"),
        machineFirmware = machineStr("serialNumber")?.let { machineStr("firmwareVersion") },
        machineModel = machineStr("serialNumber")?.let { machineStr("model") },
        brewMethod = str("brewMethod"),
        brewMethodLabel = str("brewMethodLabel")?.takeIf { it.isNotBlank() },
        recipeName = str("recipeName"),
        run = o["run"]?.takeIf { it !is JsonNull },
        runOnly = boolOf("runOnly") == true,
        nextPlan = metaStr("nextPlan"),
        doseSource = metaStr("doseSource")?.takeIf { it.isNotBlank() },
        doseWeighed = meta?.get("doseWeighed") as? JsonObject,
        barista = metaStr("barista")?.takeIf { it.isNotBlank() },
        grinderModel = str("grinderModel")?.takeIf { it.isNotBlank() },
        grinderId = str("grinderId")?.takeIf { it.isNotBlank() },
        drinker = metaStr("drinker")?.takeIf { it.isNotBlank() },
        waterG = metaStr("waterG")?.toFloatOrNull(),
        tds = metaStr("tds")?.toFloatOrNull(),
        extractionYield = metaStr("extractionYield")?.toFloatOrNull(),
        brewTempC = str("brewTempTarget")?.toFloatOrNull(),
        brewSeries = (o["brewSeries"] as? JsonObject)?.let {
            runCatching { json.decodeFromJsonElement(coffee.crema.core.BrewSeries.serializer(), it) }.getOrNull()
        },
    )
}

/** The history export: [shots] as the core's Crema `crema/v1` JSONL (F10) —
 *  what web's History import reads, and [shotsFromCremaJsonl] reads back. */
fun shotHistoryJsonl(shots: List<StoredShot>, exportedAtMs: Long, version: String): String {
    val envelope = buildJsonObject {
        put("shots", JsonArray(shots.map { wireShotJson(it, forBackup = true) }))
    }
    return exportCremaJsonl(envelope.toString(), exportedAtMs, version)
}

/** The shots of a Crema `crema/v1` JSONL — either shell's history export —
 *  parsed by the core; empty when [text] is not one. */
fun shotsFromCremaJsonl(text: String, json: kotlinx.serialization.json.Json): List<StoredShot> {
    val header = text.lineSequence().firstOrNull { it.isNotBlank() }.orEmpty()
    if (!header.contains("\"crema/v1\"")) return emptyList()
    return runCatching {
        val plan = json.parseToJsonElement(importCremaJsonl(text)).jsonObject
        (plan["shots"] as? JsonArray).orEmpty().mapNotNull { imported ->
            (imported.jsonObject["storedShot"] as? JsonObject)?.let { storedShotFromBackupJson(it, json) }
        }
    }.getOrElse { emptyList() }
}

/** Encoder for the backup-only brew series (drops nulls-as-defaults like the stores). */
private val backupJson = kotlinx.serialization.json.Json { ignoreUnknownKeys = true }

/** Parse the core's `TimedSample[]` JSON into flat [TelemetrySample]s. */
fun parseTimedSamples(samplesJson: String, json: kotlinx.serialization.json.Json): List<coffee.crema.ui.TelemetrySample> =
    runCatching {
        json.parseToJsonElement(samplesJson).let { it as kotlinx.serialization.json.JsonArray }.mapNotNull { el ->
            val o = el as? JsonObject ?: return@mapNotNull null
            fun p(k: String) = (o[k] as? kotlinx.serialization.json.JsonPrimitive)?.contentOrNull?.toFloatOrNull()
            val sample = o["sample"] as? JsonObject ?: return@mapNotNull null
            fun sp(k: String) = (sample[k] as? kotlinx.serialization.json.JsonPrimitive)?.contentOrNull?.toFloatOrNull()
            coffee.crema.ui.TelemetrySample(
                elapsedMs = p("elapsed")?.toLong() ?: 0L,
                pressure = sp("groupPressure") ?: 0f,
                flow = sp("groupFlow") ?: 0f,
                headTemp = sp("headTemp") ?: 0f,
                mixTemp = sp("mixTemp") ?: 0f,
                weight = p("scaleWeight")?.takeIf { it != 0f },
                weightFlow = p("scaleFlowWeight")?.takeIf { it != 0f },
                dispensedVolume = p("dispensedVolume") ?: 0f,
                resistance = p("resistance")?.takeIf { it != 0f },
                resistanceWeight = p("resistanceWeight")?.takeIf { it != 0f },
                setHeadTemp = sp("setHeadTemp") ?: 0f,
                setGroupPressure = sp("setGroupPressure") ?: 0f,
                setGroupFlow = sp("setGroupFlow") ?: 0f,
                // DE1 frames count from 0, so 0 is the first frame, not "unknown".
                frameNumber = sp("frameNumber")?.toInt(),
            )
        }
    }.getOrDefault(emptyList())
