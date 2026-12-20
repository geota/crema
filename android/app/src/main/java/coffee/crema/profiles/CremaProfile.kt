package coffee.crema.profiles

import coffee.crema.core.Compare
import coffee.crema.core.ExitMetric
import coffee.crema.core.Pump
import coffee.crema.core.Transition
import coffee.crema.core.brewRatio
import kotlin.math.roundToInt
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.JsonTransformingSerializer
import kotlinx.serialization.json.double
import kotlinx.serialization.json.intOrNull

/**
 * An `Int` that also DECODES from a float. Pre-2026-07 saves carry
 * `"volumeLimitMl": 100.0` (the field was modelled as a Float — issue #23),
 * and kotlinx's strict Int decode would reject those files outright, so a
 * float rounds to the nearest int on read. Encoding always writes a plain
 * integer, so re-saved profiles come out clean. The core's serde side is
 * float-tolerant the same way (`lenient_uint` in crema_profile.rs).
 */
object LenientIntSerializer : JsonTransformingSerializer<Int>(Int.serializer()) {
    override fun transformDeserialize(element: JsonElement): JsonElement {
        val p = element as? JsonPrimitive ?: return element
        p.intOrNull?.let { return element }
        return JsonPrimitive(p.double.roundToInt())
    }
}

/*
 * The shell-facing editable profile model — a thin Kotlin interface that mirrors
 * the JSON shape the core's `CremaProfile` serializes to (de1_domain::crema_profile,
 * serde `rename_all = "camelCase"`). The adapter LOGIC (segment↔step, built-ins,
 * defaults) lives once in the Rust core and crosses the FFI as JSON strings
 * (`builtinCremaProfiles()`, `blankCremaProfile()`, `cremaProfileToWire()`…);
 * each shell keeps only this matching data shape, exactly as the web shell does
 * in `$lib/profiles/model.ts`. See core/de1-domain/src/crema_profile.rs.
 *
 * Only the fields the Brew dashboard reads are declared here, and every field is
 * defaulted so a partial payload degrades gracefully — `Json { ignoreUnknownKeys
 * = true }` (the VM's decoder) drops the many fields we don't model yet (notes,
 * limiter, tempSensor, per-segment volume limits, …). The editor (M3) will grow
 * this model to the full round-trippable shape.
 */
@Serializable
data class CremaProfile(
    /** Stable UUID v7 (built-ins carry pre-generated ids). */
    val id: String = "",
    /** `"builtin"` (read-only) or `"custom"`. */
    val source: String = "builtin",
    /** Display name (the wire `Profile::title`). */
    val name: String = "",
    /** Roast level the recipe is tuned for — `"light"|"medium"|"dark"` or null. */
    val roast: String? = null,
    /** Custom user tags (plus a synthesised `"Built-in"` on import). */
    val tags: List<String> = emptyList(),
    /** Pinned to the Quick Controls favorites strip. */
    val pinned: Boolean = false,
    /** Dose target, grams. */
    val dose: Float = 18f,
    /** Yield target, grams (round-trips as the wire `target_weight`). In
     *  ratio mode the core keeps it at dose × [targetRatio]. */
    val yieldOut: Float = 36f,
    /** How the profile holds its yield (#658): `"grams"` (every built-in and
     *  new custom profile) or `"ratio"` (dose × [targetRatio]). */
    val yieldMode: String = "grams",
    /** The ratio (the x of 1:x) in ratio mode; 0 = none. */
    val targetRatio: Float = 0f,
    /** Brew temperature, °C — the first step's, kept derived by the core. */
    val brewTemp: Float = 93f,
    /** How many leading segments count as preinfusion. */
    val preinfuseStepCount: Int = 0,
    /** Whole-shot dispensed-volume limit, ml, 0 = no limit. */
    val maxTotalVolumeMl: Int = 0,
    /** Tank water temperature target, °C, 0 = unset (wire `tankTemperatureC`, an f32). */
    val tankTemperatureC: Float = 0f,
    /** Profile author — free text. */
    val author: String = "",
    /** Free-text tasting / recipe notes (wire `notes`). */
    val notes: String = "",
    /** Beverage kind — wire `beverage_type` (e.g. `"espresso"`); display-only here. */
    val beverageType: String? = null,
    /** The ordered pressure / flow segments (the phase track). */
    val segments: List<ProfileSegment> = emptyList(),
    /** The core's pre-infusion seconds (the total of the leading pre-infusion
     *  segments), filled from the full JSON when the library loads; not stored. */
    @kotlinx.serialization.Transient
    val preinfusionS: Float? = null,
) {
    /** Live yield-to-dose ratio target, the x in `1:x` (0 when dose is unset). */
    val ratio: Float get() = brewRatio(dose, yieldOut) ?: 0f

    /** Pre-infusion seconds, rounded: the core's total of the leading
     *  pre-infusion segments ([preinfusionS]); before the library filled it, the
     *  first segment's duration. */
    val preinfuseSeconds: Int get() = preinfusionS?.let { Math.round(it) }
        ?: segments.firstOrNull()?.time?.let { Math.round(it) } ?: 0
}

/*
 * One editable segment — the editor's segment shape. Only the fields the Brew
 * phase track reads are modelled (name, duration, early-exit metric); the wire
 * round-trip fields (mode/target/ramp/temp/limiter/…) are ignored for now.
 */
@Serializable
data class ProfileSegment(
    /** Stable id, unique within the profile (`s1`, `s2`, …). */
    val id: String = "",
    /** Human-readable segment name. */
    val name: String = "",
    /** Pressure- or flow-priority — `"pressure"` | `"flow"` (wire `Pump`). */
    val mode: Pump? = null,
    /** Target value — bar (pressure) or ml/s (flow), per [mode]. Drives the
     *  profile-card curve preview. */
    val target: Float = 0f,
    /** How the segment ramps to its target — `"smooth"` (cubic ease) | `"fast"`
     *  (near-vertical step). Drives the sampled curve shape (web `sampleCurve`). */
    val ramp: Transition? = null,
    /** Segment duration, seconds (float — the DE1 carries 0.1 s frames). */
    val time: Float = 0f,
    /** Target temperature, °C — drives the preview's stepped temperature line. */
    val temp: Float? = null,
    /** Which sensor the [temp] targets — `"coffee"` (group head) | `"water"` (mix). */
    val tempSensor: String? = null,
    /** Per-segment dispensed-volume limit, ml, or null = no limit. An integer
     *  (the wire carries whole ml, `u16` core-side); decodes leniently from the
     *  floats older saves carry — see [LenientIntSerializer]. */
    val volumeLimitMl: @Serializable(with = LenientIntSerializer::class) Int? = null,
    /** Structured early-exit condition `{metric, compare, threshold}`, or null. */
    val exit: SegmentExit? = null,
    /** Per-segment max limiter `{value, range}` on the non-priority quantity, or null. */
    val limiter: SegmentLimiter? = null,
    /** Per-step exit weight, grams, or null. Read-only here: the editor's Save
     *  keeps the stored one. */
    val weight: Float? = null,
)

/*
 * The early-exit condition's metric — all the phase track needs to draw the
 * exit notch + pick its channel icon/colour. The rest of the wire
 * `ExitCondition` (compare/value/…) is dropped by ignoreUnknownKeys.
 */
@Serializable
data class SegmentExit(
    /** `"pressure"` | `"flow"` — the only v2 wire exit metrics — or null. */
    val metric: ExitMetric? = null,
    /** `"over"` | `"under"` — exit when the metric rises above / falls below [threshold]. */
    val compare: Compare? = null,
    /** Threshold value — bar (pressure) or ml/s (flow), per [metric]. */
    val threshold: Float? = null,
)

/*
 * Per-segment limiter (the editor's "Max"): caps the NON-priority quantity —
 * ml/s on a pressure-priority segment, bar on a flow-priority one — within a
 * tolerance [range]. Wire shape `{value, range}` (literal field names). Distinct
 * from the per-segment `volumeLimitMl` and the whole-shot `maxTotalVolumeMl`.
 */
@Serializable
data class SegmentLimiter(
    val value: Float = 0f,
    val range: Float = 0.6f,
)
