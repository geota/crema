package coffee.crema.ui

import coffee.crema.core.CalibrationRefusal
import coffee.crema.core.MachineRequestDrop
import coffee.crema.core.MachineRequestRefusal
import coffee.crema.core.StartEnd
import coffee.crema.core.StartRefusal
import coffee.crema.core.ProfileUploadFailure
import kotlinx.serialization.DeserializationStrategy
import kotlinx.serialization.KSerializer
import kotlinx.serialization.SerializationException
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.descriptors.buildClassSerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonDecoder
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.modules.SerializersModule

// Declared before [coreJson]: top-level properties initialise in source order.
/** Decoders for the core enums tagged `kind` (see [coreJson]). */
internal val kindTaggedCoreEnums: SerializersModule = SerializersModule {
    polymorphicDefaultDeserializer(ProfileUploadFailure::class) { KindTagged(ProfileUploadFailure.serializer()) }
    polymorphicDefaultDeserializer(CalibrationRefusal::class) { KindTagged(CalibrationRefusal.serializer()) }
    polymorphicDefaultDeserializer(MachineRequestRefusal::class) { KindTagged(MachineRequestRefusal.serializer()) }
    polymorphicDefaultDeserializer(StartRefusal::class) { KindTagged(StartRefusal.serializer()) }
    polymorphicDefaultDeserializer(StartEnd::class) { KindTagged(StartEnd.serializer()) }
    polymorphicDefaultDeserializer(MachineRequestDrop::class) { KindTagged(MachineRequestDrop.serializer()) }
    polymorphicDefaultDeserializer(coffee.crema.core.ButtonOutcome::class) { KindTagged(coffee.crema.core.ButtonOutcome.serializer()) }
    polymorphicDefaultDeserializer(coffee.crema.core.ButtonRefusal::class) { KindTagged(coffee.crema.core.ButtonRefusal.serializer()) }
    polymorphicDefaultDeserializer(coffee.crema.core.ContainerEdit::class) { KindTagged(coffee.crema.core.ContainerEdit.serializer()) }
    // `YieldTarget` is tagged `mode` (`{"mode":"ratio","value":2}`, #659).
    polymorphicDefaultDeserializer(coffee.crema.core.YieldTarget::class) {
        KindTagged(coffee.crema.core.YieldTarget.serializer(), tag = "mode")
    }
}

/**
 * The JSON configuration the VM decodes every `CoreOutput` (and its other
 * payloads) with.
 *
 * coerceInputValues: an unknown enum string (e.g. an out-of-contract profile
 * `mode`/`metric` or a version-skewed peer frame) coerces to the property
 * default (null) rather than throwing — preserves the lenient profile decode
 * after the mode/ramp/metric/compare fields became typed enums.
 *
 * [kindTaggedCoreEnums]: some core enums are adjacently tagged with `kind` /
 * `details` (serde `tag = "kind"`), but the typeshare Kotlin for them is a
 * plain sealed class, which kotlinx decodes by a `type` discriminator. Every
 * output carrying `ProfileUploadFailed` or `CalibrationRefused` failed to
 * decode ("Class discriminator was missing") and was dropped whole, with the
 * writes it carried — a superseding upload's frames, the re-upload request,
 * the cold-maintenance outcome (found by the round-3 write-path work).
 */
internal val coreJson: Json = Json {
    ignoreUnknownKeys = true
    coerceInputValues = true
    serializersModule = kindTaggedCoreEnums
}

/**
 * Reached when a [sealed] value arrives without the `type` discriminator:
 * re-tags its [tag] (`kind`, or `mode` for `YieldTarget`) as `type` and
 * decodes it with the generated serializer (the variant payload stays under
 * its generated field name: `details`, or `value`).
 */
private class KindTagged<T : Any>(
    private val sealed: KSerializer<T>,
    private val tag: String = "kind",
) : DeserializationStrategy<T> {
    override val descriptor: SerialDescriptor =
        buildClassSerialDescriptor("KindTagged(${sealed.descriptor.serialName})")

    override fun deserialize(decoder: Decoder): T {
        val input = decoder as? JsonDecoder
            ?: throw SerializationException("${sealed.descriptor.serialName} decodes from JSON only")
        val tagged = input.decodeJsonElement().jsonObject
        val kind = tagged[tag]
            ?: throw SerializationException("${sealed.descriptor.serialName} has neither `type` nor `$tag`")
        return input.json.decodeFromJsonElement(sealed, JsonObject(tagged - tag + ("type" to kind)))
    }
}

/** A readable name for an upload failure in the event log (`Aborted`,
 *  `AckTimeout(awaiting=2)`, `Internal: …`) — the generated objects have no
 *  `toString`. */
internal fun uploadFailureLabel(reason: ProfileUploadFailure): String = when (reason) {
    is ProfileUploadFailure.Internal -> "Internal: ${reason.details.message}"
    else -> reason::class.simpleName ?: reason.toString()
}
