package coffee.crema.ui

import coffee.crema.brew.CoreJson
import coffee.crema.core.BrewSample
import coffee.crema.core.BrewSeries
import coffee.crema.core.StageMark
import coffee.crema.core.StairSegment
import coffee.crema.history.downsampleBrewSeries
import coffee.crema.ui.brewlog.maxPlannedTarget
import coffee.crema.ui.brewlog.plannedStaircase
import kotlinx.serialization.builtins.ListSerializer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The saved hand brews' chart plumbing. The staircase rule is the core's
 * (`planned_staircase`, pinned by de1-domain tests); these cover the shell side — what is handed to the core
 * and how its answer is read — with the native calls stood in by fakes.
 */
class BrewStaircaseTest {
    private fun mark(t: Long, i: Long, target: Float? = null) = StageMark(elapsedMs = t, stepIndex = i, targetWaterG = target)

    private val marks = listOf(mark(0, 0, 45f), mark(45_000, 1, 150f), mark(75_000, 2))

    @Test fun staircaseSendsTheMarksAndDecodesTheCoresSegments() {
        var sentMarks: List<StageMark>? = null
        var sentEnd = -1L
        val segs = plannedStaircase(marks, 90_000) { raw, end ->
            sentMarks = CoreJson.decodeFromString(ListSerializer(StageMark.serializer()), raw)
            sentEnd = end
            """[{"t0Ms":0,"t1Ms":45000,"targetG":45.0},{"t0Ms":45000,"t1Ms":90000,"targetG":150.0}]"""
        }
        assertEquals(marks, sentMarks)
        assertEquals(90_000L, sentEnd)
        assertEquals(listOf(StairSegment(0, 45_000, 45f), StairSegment(45_000, 90_000, 150f)), segs)
    }

    @Test fun noMarksNeverCallsTheCore() {
        assertTrue(plannedStaircase(emptyList(), 60_000) { _, _ -> error("no call") }.isEmpty())
        assertEquals(0f, maxPlannedTarget(emptyList()) { error("no call") })
        assertEquals(150f, maxPlannedTarget(marks) { 150f })
    }

    @Test fun aSavedSeriesIsThinnedWithTheCorePickerKeepingEveryMark() {
        val samples = List(4500) { BrewSample(elapsedMs = it * 50L, weightG = it / 18f) }
        val series = BrewSeries(samples = samples, stageMarks = marks)
        var asked: Pair<UInt, UInt>? = null
        val thin = downsampleBrewSeries(series) { len, cap ->
            asked = len to cap
            listOf(0u, 2250u, 4499u)
        }
        assertEquals(4500u to 200u, asked)
        assertEquals(listOf(samples[0], samples[2250], samples[4499]), thin.samples)
        assertEquals(marks, thin.stageMarks)
        val short = BrewSeries(samples = samples.take(10), stageMarks = marks)
        assertSame(short, downsampleBrewSeries(short) { _, _ -> error("no call") })
    }
}
