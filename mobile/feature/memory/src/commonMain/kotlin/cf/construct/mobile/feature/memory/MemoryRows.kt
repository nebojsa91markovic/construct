package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.model.MemoryFact
import kotlinx.datetime.LocalDate
import kotlinx.datetime.TimeZone
import kotlinx.datetime.daysUntil
import kotlinx.datetime.toLocalDateTime
import kotlin.time.Instant

/**
 * The kinds of the old four-category facts. A computer that sends no linked profile gives only these (the copy keeps
 * them as things, see `legacyFact`), so the page lists them, last, rather than turn that person's profile into
 * "nothing is learned yet". A computer with the linked profile sends none.
 */
internal val LEGACY_KINDS: List<String> = listOf("identity", "role", "skill", "preference")

/** The tabs of each space, in the order of the computer's Memory page, by the kind each one lists. */
internal val tabKinds: Map<MemorySpace, List<String>> =
    mapOf(
        MemorySpace.WORK to
            listOf("project", "product", "activity", "team", "competitor", "person", "customer", "partner") +
            LEGACY_KINDS,
        MemorySpace.PERSONAL to listOf("person", "project", "activity"),
    )

private val thingKinds: Set<String> = tabKinds.getValue(MemorySpace.WORK).toSet()

/** A day is due soon when it falls today or in the next two days. */
internal const val DUE_SOON = 2
private const val MINUTES_PER_HOUR = 60
private const val HOURS_PER_DAY = 24
private const val DAYS_PER_WEEK = 7
private const val TWO_WEEKS = 14
private const val TWO_MONTHS = 60

internal fun MemoryFact.isThing(): Boolean = entityKind in thingKinds

internal fun MemoryFact.spaceOfThing(): MemorySpace =
    if (space ==
        "personal"
    ) {
        MemorySpace.PERSONAL
    } else {
        MemorySpace.WORK
    }

private fun MemoryFact.text(key: String): String = fields().text(key)

/** The things of the copy that a tab can list, with the things each one owns. */
internal class Book(
    facts: List<MemoryFact>,
) {
    val things: List<MemoryFact> = facts.filter { it.isThing() }
    private val owned: Map<String, List<MemoryFact>> =
        facts.filter { !it.isThing() && it.owner != null }.groupBy { it.owner.orEmpty() }

    fun tabs(space: MemorySpace): List<MemoryTab> =
        tabKinds.getValue(space).mapNotNull { kind ->
            val count = things.count { it.entityKind == kind && it.spaceOfThing() == space }
            if (count == 0) null else MemoryTab(kind, count)
        }

    /** The things of one tab whose name holds [search] (any case), by name. */
    fun things(
        space: MemorySpace,
        kind: String,
        search: String,
    ): List<MemoryFact> {
        val wanted = search.trim().lowercase()
        return things
            .filter { it.entityKind == kind && it.spaceOfThing() == space }
            .filter { wanted.isEmpty() || it.displayText().lowercase().contains(wanted) }
            .sortedBy { it.displayText().lowercase() }
    }

    fun row(
        thing: MemoryFact,
        now: Instant,
        zone: TimeZone,
    ): MemoryRow {
        val things = owned[thing.factId].orEmpty()
        val changed = (things.map { it.storedAt } + thing.storedAt).mapNotNull { parse(it) }.maxOrNull()
        val today = now.toLocalDateTime(zone).date
        return MemoryRow(
            id = thing.factId,
            kind = thing.entityKind,
            name = thing.displayText(),
            // A person has no status: what they do is the line under their name.
            status = thing.text("status").ifEmpty { thing.text("profession") },
            next = next(things, today),
            changedAt = (changed?.toString() ?: thing.storedAt),
            changed = changed?.let { ago(it, now, zone) },
        )
    }

    private fun next(
        entries: List<MemoryFact>,
        today: LocalDate,
    ): MemoryNext? {
        val open =
            entries
                .filter { it.entityKind == "commitment" && !it.isDone() }
                .mapNotNull { fact ->
                    val text = fact.text("text").ifEmpty { fact.text("title") }
                    if (text.isEmpty()) null else text to day(fact.text("due"))
                }
        // The earliest due day first; one with no day after those that have one.
        val first = open.minWithOrNull(compareBy(nullsLast()) { it.second }) ?: return null
        val due = first.second
        val days = due?.let { today.daysUntil(it) }
        return MemoryNext(first.first, due?.toString(), toneOf(days, done = false), days)
    }
}

private fun parse(time: String): Instant? = runCatching { Instant.parse(time) }.getOrNull()

/** How long ago [time] was, in the steps of the computer's page. */
internal fun ago(
    time: Instant,
    now: Instant,
    zone: TimeZone,
): Ago {
    val minutes = (now - time).inWholeMinutes.coerceAtLeast(0).toInt()
    return when {
        minutes < 1 -> {
            Ago(AgoUnit.NOW)
        }

        minutes < MINUTES_PER_HOUR -> {
            Ago(AgoUnit.MINUTES, minutes)
        }

        minutes < HOURS_PER_DAY * MINUTES_PER_HOUR -> {
            Ago(AgoUnit.HOURS, minutes / MINUTES_PER_HOUR)
        }

        else -> {
            val days = time.toLocalDateTime(zone).date.daysUntil(now.toLocalDateTime(zone).date)
            when {
                days <= 1 -> Ago(AgoUnit.YESTERDAY)
                days < DAYS_PER_WEEK -> Ago(AgoUnit.DAYS, days)
                days < TWO_WEEKS -> Ago(AgoUnit.LAST_WEEK)
                days < TWO_MONTHS -> Ago(AgoUnit.WEEKS, days / DAYS_PER_WEEK)
                else -> Ago(AgoUnit.DATE, date = time.toLocalDateTime(zone).date.toString())
            }
        }
    }
}
