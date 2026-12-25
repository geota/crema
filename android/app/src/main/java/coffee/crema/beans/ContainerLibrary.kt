package coffee.crema.beans

import coffee.crema.core.Container
import coffee.crema.core.ContainerDraft
import coffee.crema.core.ContainerEdit
import coffee.crema.core.ContainerRow
import coffee.crema.core.ScaleRole
import coffee.crema.core.addContainerJson
import coffee.crema.core.closeWarningJson
import coffee.crema.core.containerRowsJson
import coffee.crema.core.deleteContainerJson
import coffee.crema.core.editContainerJson
import coffee.crema.ui.coreJson
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/*
 * The containers whose empty weight the user stores (#670), over the core
 * (`de1_domain::container`, `de1_app::vessel_readout`). The shell keeps the
 * rows in [BeanLibrary], tombstones included; what makes a container valid,
 * its defaults, its edits and its words are the core's.
 */

private val containerList = ListSerializer(Container.serializer())

/** The core's word for a weight unit setting ("g" / "oz"). */
internal fun wireWeightUnit(unit: String): String = if (unit == "oz") "ounces" else "grams"

/** [containers] as `set_containers` takes them. */
fun containersJson(containers: List<Container>): String = coreJson.encodeToString(containerList, containers)

/** A new container from the sheet, or the reason it can't be saved. */
fun addContainer(draft: ContainerDraft, nowMs: Long): ContainerEdit =
    coreJson.decodeFromString(ContainerEdit.serializer(), addContainerJson(coreJson.encodeToString(ContainerDraft.serializer(), draft), nowMs))

/** [existing] with the sheet's fields, or the reason it can't be saved. */
fun editContainer(existing: Container, draft: ContainerDraft, nowMs: Long): ContainerEdit =
    coreJson.decodeFromString(
        ContainerEdit.serializer(),
        editContainerJson(coreJson.encodeToString(Container.serializer(), existing), coreJson.encodeToString(ContainerDraft.serializer(), draft), nowMs),
    )

/** [existing]'s tombstone. */
fun deleteContainer(existing: Container, nowMs: Long): Container =
    coreJson.decodeFromString(Container.serializer(), deleteContainerJson(coreJson.encodeToString(Container.serializer(), existing), nowMs))

/** The live containers as rows: all of them, or those looked for on [role]'s scale. */
fun containerRows(containers: List<Container>, weightUnit: String, role: ScaleRole? = null): List<ContainerRow> {
    if (containers.isEmpty()) return emptyList()
    val input = buildJsonObject {
        put("containers", coreJson.encodeToJsonElement(containerList, containers))
        role?.let { put("scale", it.string) }
        put("unit", wireWeightUnit(weightUnit))
    }
    return coreJson.decodeFromString(ListSerializer(ContainerRow.serializer()), containerRowsJson(input.toString()))
}

/** "Close to Mug: Crema may mix them up", or null. Saving is allowed. */
fun closeWarning(container: Container, library: List<Container>): String? {
    val input = buildJsonObject {
        put("container", coreJson.encodeToJsonElement(Container.serializer(), container))
        put("library", coreJson.encodeToJsonElement(containerList, library))
    }
    return closeWarningJson(input.toString())
}
