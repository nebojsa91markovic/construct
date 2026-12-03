package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.model.MemoryFact
import cf.construct.mobile.core.model.MemoryFacts
import cf.construct.mobile.core.model.MemoryLink
import kotlinx.datetime.TimeZone
import kotlinx.datetime.toLocalDateTime
import kotlinx.serialization.json.JsonObject
import kotlin.time.Instant

/** What an open item is: an action the person does, a promise they made, or something to follow up. */
enum class CommitmentKind { ACTION, PROMISE, FOLLOW_UP }

/** An open or done item of a thing, with how its due day stands. A done item has no tone: it is crossed out. */
data class PageCommitment(
    val id: String,
    val kind: CommitmentKind,
    val text: String,
    /** The due day as `YYYY-MM-DD`, or null. */
    val due: String? = null,
    val tone: DueTone? = null,
    /** Days from today to [due]: negative when it is past. */
    val dueInDays: Int? = null,
    val done: Boolean = false,
)

data class PageDecision(
    val id: String,
    val text: String,
    /** The day it was decided (`YYYY-MM-DD`); the day it was stored when the profile has no date. */
    val date: String,
)

data class PageQuestion(
    val id: String,
    val text: String,
    /** The day it was asked (`YYYY-MM-DD`). */
    val askedAt: String,
    /** The answer, or the empty text while the question is open. */
    val answer: String,
)

data class PageMetric(
    val id: String,
    val label: String,
    val value: String,
    val note: String,
)

/** A person who works on the thing, with what they do on it. */
data class PageWorking(
    val id: String,
    val name: String,
    val what: String,
)

/** A linked thing that has a page of its own. */
data class PageRelated(
    val id: String,
    val kind: String,
    val space: MemorySpace,
    val name: String,
)

data class PageRow(
    val label: String,
    val value: String,
)

data class PageLearned(
    val tool: String,
    val count: Long,
)

/** What the page of one thing shows. The page is read-only: nothing on it changes the profile. */
data class ThingPage(
    val id: String,
    val kind: String,
    val space: MemorySpace,
    val name: String,
    val status: String,
    val summary: String,
    val overdue: Int,
    val dueSoon: Int,
    /** When the thing, or something it owns, last changed, in words. */
    val changed: Ago?,
    /** The year of today, so a day of another year is written with its year. */
    val todayYear: Int,
    val rows: List<PageRow>,
    val actions: List<PageCommitment>,
    val promises: List<PageCommitment>,
    val followUps: List<PageCommitment>,
    val decisions: List<PageDecision>,
    val questions: List<PageQuestion>,
    val metrics: List<PageMetric>,
    val working: List<PageWorking>,
    val related: List<PageRelated>,
    val learnedFrom: List<PageLearned>,
)

private const val WORKS_ON = "works_on"
private const val MEMBER_OF = "member_of"

// `profession` is shown as the status line of a person, so it is no row.
private val shownFields = setOf("name", "status", "summary", "description", "space", "profession")

/** The things linked to [thing]: the people who work on it, and the other linked things. */
private fun neighbours(
    thing: MemoryFact,
    links: List<MemoryLink>,
    byId: Map<String, MemoryFact>,
): Pair<List<PageWorking>, List<PageRelated>> {
    val working = mutableListOf<PageWorking>()
    val related = LinkedHashMap<String, PageRelated>()
    for (link in links) {
        val outgoing = link.from == thing.factId
        val other = if (outgoing || link.to == thing.factId) byId[if (outgoing) link.to else link.from] else null
        if (other == null || other.factId == thing.factId) continue
        val fields = link.fields as? JsonObject
        if (link.link == WORKS_ON && !outgoing && other.entityKind == "person") {
            val what = fields.text("task").ifEmpty { fields.text("role") }
            working += PageWorking(other.factId, other.displayText(), what)
        } else if (other.isThing()) {
            val space = other.spaceOfThing()
            val name = other.displayText()
            related[other.factId] = PageRelated(other.factId, other.entityKind, space, name)
        }
    }
    return working.sortedBy { it.name.lowercase() } to related.values.sortedBy { it.name.lowercase() }
}

/** The names of what [thing] points at through links of kind [link], joined. */
private fun named(
    thing: MemoryFact,
    link: String,
    links: List<MemoryLink>,
    byId: Map<String, MemoryFact>,
): String =
    links
        .filter { it.link == link && it.from == thing.factId }
        .mapNotNull { byId[it.to] }
        .map { it.fields().text("name") }
        .filter { it.isNotEmpty() }
        .joinToString(", ")

private fun rowsOf(
    thing: MemoryFact,
    links: List<MemoryLink>,
    byId: Map<String, MemoryFact>,
): List<PageRow> {
    val fields =
        thing.fields()?.entries.orEmpty().filter { it.key !in shownFields }.mapNotNull { (key, value) ->
            val text = value.scalar()
            if (text.isEmpty()) null else PageRow(fieldName(key), text)
        }
    if (thing.entityKind != "person") return fields
    val team = named(thing, MEMBER_OF, links, byId)
    val works = named(thing, WORKS_ON, links, byId)
    return fields +
        listOfNotNull(
            team.takeIf { it.isNotEmpty() }?.let { PageRow("Team", it) },
            works.takeIf { it.isNotEmpty() }?.let { PageRow("Works on", it) },
        )
}

/** Builds the page of [thing] from the profile. */
internal fun thingPage(
    thing: MemoryFact,
    profile: MemoryFacts,
    now: Instant,
    zone: TimeZone,
): ThingPage {
    val facts = profile.facts
    val links = profile.links
    val learned = profile.learned
    val today = now.toLocalDateTime(zone).date
    val owned = facts.filter { it.owner == thing.factId && !it.isThing() }
    val urgent = urgency(owned.filter { it.entityKind == "commitment" }.mapNotNull { commitmentOf(it, today) })
    val stamps = owned.map { it.storedAt } + thing.storedAt
    val times = stamps.mapNotNull { runCatching { Instant.parse(it) }.getOrNull() }
    val changed = times.maxOrNull()
    val byId = facts.associateBy { it.factId }
    val (working, related) = neighbours(thing, links, byId)
    return ThingPage(
        id = thing.factId,
        kind = thing.entityKind,
        space = thing.spaceOfThing(),
        name = thing.displayText(),
        status = thing.fields().text("status").ifEmpty { thing.fields().text("profession") },
        summary = thing.summaryText(),
        overdue = urgent.count { !it.done && it.tone == DueTone.OVERDUE },
        dueSoon = urgent.count { !it.done && it.tone == DueTone.SOON },
        changed = changed?.let { ago(it, now, zone) },
        todayYear = today.year,
        rows = rowsOf(thing, links, byId),
        actions = urgent.filter { it.kind == CommitmentKind.ACTION },
        promises = urgent.filter { it.kind == CommitmentKind.PROMISE },
        followUps = urgent.filter { it.kind == CommitmentKind.FOLLOW_UP },
        decisions =
            owned
                .filter { it.entityKind == "decision" }
                .mapNotNull(::decisionOf)
                .sortedByDescending { it.date },
        questions =
            owned
                .filter { it.entityKind == "question" }
                .mapNotNull(::questionOf)
                .sortedWith(compareBy<PageQuestion> { it.answer.isNotEmpty() }.thenByDescending { it.askedAt }),
        metrics = owned.filter { it.entityKind == "metric" }.mapNotNull(::metricOf),
        working = working,
        related = related,
        learnedFrom = learned.filter { it.factId == thing.factId }.map { PageLearned(it.tool, it.count) },
    )
}

/** A key as a plain name: spaces for `_` and `-`, and a capital. */
internal fun fieldName(key: String): String {
    val spaced = key.replace(Regex("[_-]+"), " ").trim()
    return if (spaced.isEmpty()) key else spaced.replaceFirstChar { it.uppercase() }
}
