package coffee.crema.ui

import coffee.crema.core.ShotStep
import coffee.crema.core.StepUnits
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.Json

/** The chart-line key of the step lines on History's graph, off by default. */
const val STEP_LINES = "steps"

private val stepsJson = Json { ignoreUnknownKeys = true }

/** The units the core words a shot's steps in. */
internal fun stepUnitsJson(ui: MainUiState): String =
    stepsJson.encodeToString(StepUnits.serializer(), StepUnits(weight = ui.weightUnit, pressure = ui.pressureUnit))

/** The core's `ShotStep` array. */
internal fun decodeSteps(raw: String): List<ShotStep> = stepsJson.decodeFromString(ListSerializer(ShotStep.serializer()), raw)
