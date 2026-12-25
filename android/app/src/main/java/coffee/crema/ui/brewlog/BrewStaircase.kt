package coffee.crema.ui.brewlog

import coffee.crema.brew.CoreJson
import coffee.crema.core.StageMark
import coffee.crema.core.StairSegment
import coffee.crema.core.maxPlannedTargetJson
import coffee.crema.core.plannedStaircaseJson
import kotlinx.serialization.builtins.ListSerializer

/*
 * The "planned vs poured" overlay's geometry (issue #10, spec §5 "Brew
 * charts"). Each StageMark carries the step's cumulative planned water
 * target, snapshotted at the boundary (null for timed steps and older
 * records); drawn over the weight curve as a dashed staircase it shows the
 * recipe's plan beside what was actually poured. The segment rule is the
 * core's (`de1_domain::planned_staircase`, shared with the web); the canvas
 * only draws the segments. The FFI calls are injectable so JVM unit tests
 * (no native lib) can stand in for the core.
 */

private val MarksSerializer = ListSerializer(StageMark.serializer())
private val SegmentsSerializer = ListSerializer(StairSegment.serializer())

/**
 * The planned-water staircase for [marks], ending at [endMs] (the end of the
 * series) — the core's `planned_staircase`: each run
 * spans a mark to the next at the latest target so far; nothing before the
 * first target; empty when no mark carries one.
 */
fun plannedStaircase(
    marks: List<StageMark>,
    endMs: Long,
    core: (String, Long) -> String = ::plannedStaircaseJson,
): List<StairSegment> {
    if (marks.isEmpty()) return emptyList()
    return CoreJson.decodeFromString(SegmentsSerializer, core(CoreJson.encodeToString(MarksSerializer, marks), endMs))
}

/** The largest planned target among [marks], or 0 — core `max_planned_target`. */
fun maxPlannedTarget(marks: List<StageMark>, core: (String) -> Float = ::maxPlannedTargetJson): Float {
    if (marks.isEmpty()) return 0f
    return core(CoreJson.encodeToString(MarksSerializer, marks))
}
