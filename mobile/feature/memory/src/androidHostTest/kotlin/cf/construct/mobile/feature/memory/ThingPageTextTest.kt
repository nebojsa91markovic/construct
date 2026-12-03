package cf.construct.mobile.feature.memory

import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

class ThingPageTextTest {
    private fun item(
        due: String?,
        days: Int?,
        tone: DueTone?,
        done: Boolean = false,
    ) = PageCommitment("i", CommitmentKind.ACTION, "Send", due, tone, days, done)

    @Test
    fun marksSayOverdueTodayTomorrowSoonAndLater() {
        assertEquals("Overdue · was due 8 Jan", commitmentMark(item("2026-01-08", -2, DueTone.OVERDUE), 2026))
        assertEquals("Due today", commitmentMark(item("2026-01-10", 0, DueTone.SOON), 2026))
        assertEquals("Due tomorrow", commitmentMark(item("2026-01-11", 1, DueTone.SOON), 2026))
        assertEquals("Due in 2 days · 12 Jan", commitmentMark(item("2026-01-12", 2, DueTone.SOON), 2026))
        assertEquals("Due 31 Jan", commitmentMark(item("2026-01-31", 21, DueTone.LATER), 2026))
        assertEquals("Due 3 Feb 2027", commitmentMark(item("2027-02-03", 400, DueTone.LATER), 2026))
    }

    @Test
    fun aDoneItemIsMarkedDoneAndAnItemWithNoDayHasNoMark() {
        assertEquals("Done", commitmentMark(item("2026-01-02", -8, null, done = true), 2026))
        assertNull(commitmentMark(item(null, null, null), 2026))
    }

    @Test
    fun countsAreWrittenOnlyWhenThereAreSome() {
        assertEquals("1 overdue · 2 due soon", dueCountsText(1, 2))
        assertEquals("2 due soon", dueCountsText(0, 2))
        assertNull(dueCountsText(0, 0))
    }

    @Test
    fun aPersonIsAColleagueAtWork() {
        assertEquals("Colleague", kindLabel("person", MemorySpace.WORK))
        assertEquals("Person", kindLabel("person", MemorySpace.PERSONAL))
    }
}
