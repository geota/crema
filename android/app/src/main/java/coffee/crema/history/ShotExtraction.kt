package coffee.crema.history

import coffee.crema.core.ExtractionFacts
import coffee.crema.core.ShotExtraction
import coffee.crema.core.ShotExtractionInput
import coffee.crema.core.shotExtractionJson
import kotlinx.serialization.json.Json

/*
 * A shot's TDS and extraction (#767), through the core's `shot_extraction`:
 * the range, the warning, the reason there is no extraction, and what Save
 * stores are its rules, on both shells (web: `#lib/history/extraction.ts`).
 */

private val extractionJson = Json { ignoreUnknownKeys = true }

/** A stored `Float` as the number it was written as: 18.1, not 18.100000381. */
private fun Float?.exact(): Double? = this?.toString()?.toDoubleOrNull()

/**
 * The TDS and extraction of [shown] (the row with its draft applied) against
 * [stored]. [tdsText] is the field as typed; null, the TDS isn't edited. An
 * estimated yield is never passed on: it isn't what a scale weighed.
 */
fun shotExtraction(stored: ShotMeta, shown: ShotMeta, tdsText: String?): ShotExtraction {
    val input = ShotExtractionInput(
        stored = ExtractionFacts(
            tds = stored.tds.exact(),
            extractionYield = stored.extractionYield.exact(),
            dose = stored.doseG.exact(),
            yieldG = stored.yieldG.exact(),
        ),
        dose = shown.doseG.exact(),
        yieldG = shown.yieldG.exact(),
        tdsText = tdsText,
        brewMethod = stored.brewMethod,
    )
    return shotExtraction(input)
}

/** Whether the core refuses [text] as a TDS, whatever the shot. */
fun tdsRefused(text: String): Boolean =
    shotExtraction(ShotExtractionInput(stored = ExtractionFacts(), tdsText = text)).refused != null

private fun shotExtraction(input: ShotExtractionInput): ShotExtraction {
    val out = shotExtractionJson(extractionJson.encodeToString(ShotExtractionInput.serializer(), input))
    return extractionJson.decodeFromString(ShotExtraction.serializer(), out)
}
