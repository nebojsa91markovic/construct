package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.construct.Construct
import cf.construct.mobile.core.construct.FakeConstruct
import cf.construct.mobile.core.database.SyncRecord
import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.MemoryFacts
import cf.construct.mobile.core.model.MemoryLearned
import cf.construct.mobile.core.model.MemoryLink
import cf.construct.mobile.core.model.Outcome
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlin.time.Instant

@OptIn(ExperimentalCoroutinesApi::class)
class ThingPageTest {
    private val now = Instant.parse("2026-01-10T08:00:00Z")

    private fun fact(
        id: String,
        kind: String,
        owner: String? = null,
        storedAt: String = "2026-01-10T07:00:00Z",
        space: String? = "work",
        build: kotlinx.serialization.json.JsonObjectBuilder.() -> Unit,
    ) = MemoryFact(id, kind, kind, buildJsonObject(build), storedAt, space = space, owner = owner)

    private fun item(
        id: String,
        text: String,
        due: String? = null,
        done: Boolean = false,
        kind: String = "action",
        storedAt: String = "2026-01-10T07:00:00Z",
    ) = fact(id, "commitment", "p1", storedAt) {
        put("text", text)
        put("kind", kind)
        if (due != null) put("due", due)
        put("done", done)
    }

    private fun link(
        from: String,
        to: String,
        link: String = "works_on",
        build: kotlinx.serialization.json.JsonObjectBuilder.() -> Unit = {},
    ) = MemoryLink(from, link, to, buildJsonObject(build))

    private val facts =
        listOf(
            fact("p1", "project") {
                put("name", "Glasshouse beta")
                put("status", "Active")
                put("summary", "A browser for the web pages Construct reads.")
                put("owner_team", "Platform")
            },
            fact("p2", "project") { put("name", "Q1 roadmap") },
            fact("c1", "person") {
                put("name", "Priya Shah")
                put("profession", "Product designer")
            },
            fact("c2", "person") { put("name", "Aaron Lee") },
            fact("t1", "team") { put("name", "Platform") },
            item("a1", "Send the script", due = "2026-01-08"),
            item("a2", "Review the first-run flow", due = "2026-01-12"),
            item("a3", "Plan the launch", due = "2026-01-31"),
            item("a4", "Write the notes"),
            item("a5", "Book the room", due = "2026-01-02", done = true, storedAt = "2026-01-09T07:00:00Z"),
            item("m1", "Call the vendor back", due = "2026-01-10", kind = "promise"),
            item("f1", "Ask legal about the licence", kind = "follow-up"),
            fact("d1", "decision", "p1") {
                put("text", "Ship on Android first")
                put("date", "2026-01-03")
            },
            fact("d2", "decision", "p1", storedAt = "2026-01-09T10:00:00Z") { put("text", "Drop the beta badge") },
            fact("q1", "question", "p1") {
                put("text", "Who signs off the release?")
                put("asked_at", "2026-01-04")
            },
            fact("q2", "question", "p1") {
                put("text", "Is the licence cleared?")
                put("asked_at", "2026-01-02")
                put("answer", "Yes, on 5 Jan")
            },
            fact("x1", "metric", "p1") {
                put("label", "Weekly users")
                put("value", "1 200")
                put("note", "Up from 900")
            },
        )

    private val links =
        listOf(
            link("c1", "p1") {
                put("task", "Design the onboarding")
                put("since", "2025-11-23")
            },
            link("c2", "p1") { put("role", "Engineer") },
            link("p1", "p2", "related_to"),
            link("c1", "t1", "member_of"),
        )

    private class Pushed(
        scope: TestScope,
        initial: MemoryFacts,
        private val fake: FakeConstruct = FakeConstruct(scope.backgroundScope),
    ) : Construct by fake {
        val facts = MutableStateFlow<Outcome<MemoryFacts>>(Outcome.Ok(initial))
        override val memoryFacts: Flow<Outcome<MemoryFacts>> = facts
    }

    private fun TestScope.holder(
        all: List<MemoryFact> = facts,
        learned: List<MemoryLearned> = listOf(MemoryLearned("p1", "editor", 3), MemoryLearned("p1", "browser", 1)),
    ): Pair<MemoryHolder, Pushed> {
        val pushed = Pushed(this, MemoryFacts(all, 1, links, learned))
        val holder =
            MemoryHolder(
                pushed,
                backgroundScope,
                { SyncRecord(zone = "UTC") },
                { now },
                UnconfinedTestDispatcher(testScheduler),
            )
        runCurrent()
        return holder to pushed
    }

    @Test
    fun theListHasNoPageUntilAThingIsOpened() =
        runTest {
            val (holder, _) = holder()

            assertNull(holder.state.value.page)
            holder.back()
            assertNull(holder.state.value.page)
        }

    @Test
    fun aProjectPageHasItsSummaryAndFields() =
        runTest {
            val (holder, _) = holder()

            holder.openThing("p1")

            val page = assertNotNull(holder.state.value.page)
            assertEquals("Glasshouse beta", page.name)
            assertEquals("project", page.kind)
            assertEquals("Active", page.status)
            assertEquals("A browser for the web pages Construct reads.", page.summary)
            assertEquals(listOf(PageRow("Owner team", "Platform")), page.rows)
            assertEquals(Ago(AgoUnit.HOURS, 1), page.changed)
        }

    @Test
    fun openItemsComeInTheirKindsWithTheEarliestDueDayFirstAndDoneLast() =
        runTest {
            val (holder, _) = holder()

            holder.openThing("p1")

            val page = assertNotNull(holder.state.value.page)
            assertEquals(
                listOf(
                    "Send the script",
                    "Review the first-run flow",
                    "Plan the launch",
                    "Write the notes",
                    "Book the room",
                ),
                page.actions.map { it.text },
            )
            assertEquals(listOf("Call the vendor back"), page.promises.map { it.text })
            assertEquals(listOf("Ask legal about the licence"), page.followUps.map { it.text })
        }

    @Test
    fun dueMarksSayOverdueSoonLaterAndDone() =
        runTest {
            val (holder, _) = holder()

            holder.openThing("p1")

            val page = assertNotNull(holder.state.value.page)
            val byText = (page.actions + page.promises).associateBy { it.text }
            assertEquals(DueTone.OVERDUE, byText.getValue("Send the script").tone)
            assertEquals(-2, byText.getValue("Send the script").dueInDays)
            assertEquals(DueTone.SOON, byText.getValue("Review the first-run flow").tone)
            assertEquals(DueTone.SOON, byText.getValue("Call the vendor back").tone)
            assertEquals(0, byText.getValue("Call the vendor back").dueInDays)
            assertEquals(DueTone.LATER, byText.getValue("Plan the launch").tone)
            assertNull(byText.getValue("Write the notes").tone)
            val done = byText.getValue("Book the room")
            assertTrue(done.done)
            // A done item is crossed out, not marked overdue, though its day is past.
            assertNull(done.tone)
            assertEquals(1, assertNotNull(holder.state.value.page).overdue)
            assertEquals(2, assertNotNull(holder.state.value.page).dueSoon)
        }

    @Test
    fun decisionsAreNewestFirstAndAnOpenQuestionComesBeforeAnAnsweredOne() =
        runTest {
            val (holder, _) = holder()

            holder.openThing("p1")

            val page = assertNotNull(holder.state.value.page)
            // The one with no date takes the day it was stored.
            assertEquals(listOf("Drop the beta badge", "Ship on Android first"), page.decisions.map { it.text })
            assertEquals("2026-01-09", page.decisions.first().date)
            assertEquals(
                listOf("Who signs off the release?", "Is the licence cleared?"),
                page.questions.map { it.text },
            )
            assertEquals("Yes, on 5 Jan", page.questions.last().answer)
            assertEquals(listOf(PageMetric("x1", "Weekly users", "1 200", "Up from 900")), page.metrics)
        }

    @Test
    fun peopleWhoWorkOnAThingShowWhatTheyDo() =
        runTest {
            val (holder, _) = holder()

            holder.openThing("p1")

            val page = assertNotNull(holder.state.value.page)
            assertEquals(
                listOf(
                    PageWorking("c2", "Aaron Lee", "Engineer"),
                    PageWorking("c1", "Priya Shah", "Design the onboarding"),
                ),
                page.working,
            )
            assertEquals(listOf("Q1 roadmap"), page.related.map { it.name })
            assertEquals(listOf(PageLearned("editor", 3), PageLearned("browser", 1)), page.learnedFrom)
        }

    @Test
    fun aColleaguePageHasWhatTheyDoTheirTeamAndTheProjectsTheyWorkOn() =
        runTest {
            val (holder, _) = holder()

            holder.openThing("c1")

            val page = assertNotNull(holder.state.value.page)
            assertEquals("Priya Shah", page.name)
            assertEquals("Product designer", page.status)
            assertEquals(listOf(PageRow("Team", "Platform"), PageRow("Works on", "Glasshouse beta")), page.rows)
            assertEquals(listOf("Glasshouse beta", "Platform"), page.related.map { it.name })
            assertTrue(page.working.isEmpty())
        }

    @Test
    fun aLinkedThingOpensItsOwnPageAndBackReturnsOneAtATime() =
        runTest {
            val (holder, _) = holder()

            holder.openThing("p1")
            holder.openThing("c1")
            assertEquals(
                "Priya Shah",
                holder.state.value.page
                    ?.name,
            )

            holder.back()
            assertEquals(
                "Glasshouse beta",
                holder.state.value.page
                    ?.name,
            )
            holder.back()
            assertNull(holder.state.value.page)
            holder.back()
            assertNull(holder.state.value.page)
        }

    @Test
    fun anIdThatIsNoThingOpensNoPage() =
        runTest {
            val (holder, _) = holder()

            holder.openThing("a1")
            holder.openThing("nothing")

            assertNull(holder.state.value.page)
        }

    @Test
    fun theListKeepsItsTabAndSearchUnderAPage() =
        runTest {
            val (holder, _) = holder()
            holder.chooseKind("person")
            holder.search("pri")

            holder.openThing("c1")
            holder.back()

            assertEquals("person", holder.state.value.kind)
            assertEquals("pri", holder.state.value.search)
        }

    @Test
    fun aPageChangesWithTheCopyAndClosesWhenItsThingIsForgotten() =
        runTest {
            val (holder, pushed) = holder()
            holder.openThing("p1")

            pushed.facts.value = Outcome.Ok(MemoryFacts(facts.filter { it.factId != "a4" }, 2, links, emptyList()))
            runCurrent()
            val page = assertNotNull(holder.state.value.page)
            assertFalse(page.actions.any { it.text == "Write the notes" })
            assertTrue(page.learnedFrom.isEmpty())

            pushed.facts.value = Outcome.Ok(MemoryFacts(facts.filter { it.factId != "p1" }, 3, links, emptyList()))
            runCurrent()
            assertNull(holder.state.value.page)
        }

    @Test
    fun aThingWithNothingOwnedHasEmptySections() =
        runTest {
            val (holder, _) = holder()

            holder.openThing("p2")

            val page = assertNotNull(holder.state.value.page)
            assertTrue(page.actions.isEmpty() && page.decisions.isEmpty() && page.questions.isEmpty())
            assertEquals(listOf("Glasshouse beta"), page.related.map { it.name })
        }

    @Test
    fun aRowOpensTheThingItNames() =
        runTest {
            val (holder, _) = holder()
            holder.openThing("p1")
            val page = assertNotNull(holder.state.value.page)

            holder.openThing(page.working.first().id)
            assertEquals(
                "Aaron Lee",
                holder.state.value.page
                    ?.name,
            )
            holder.back()
            holder.openThing(page.related.first().id)
            assertEquals(
                "Q1 roadmap",
                holder.state.value.page
                    ?.name,
            )
        }

    @Test
    fun anItemIsDoneOnlyWhenDoneIsTheJsonTrue() =
        runTest {
            val text =
                fact("a8", "commitment", "p2") {
                    put("text", "Sent in writing")
                    put("done", "true")
                }
            val titled =
                fact("a9", "commitment", "p2") {
                    put("title", "Only a title")
                    put("done", true)
                }
            val (holder, _) = holder(facts + text + titled)

            holder.openThing("p2")

            val actions = assertNotNull(holder.state.value.page).actions
            assertEquals(listOf("Sent in writing", "Only a title"), actions.map { it.text })
            assertEquals(listOf(false, true), actions.map { it.done })
        }
}
