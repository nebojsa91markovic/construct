package cf.construct.mobile.feature.memory

import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.util.Locale

private val tabLabels: Map<String, String> =
    mapOf(
        "project" to "Projects",
        "product" to "Products",
        "activity" to "Activities",
        "team" to "Teams",
        "competitor" to "Competitors",
        "customer" to "Customers",
        "partner" to "Partners",
        "identity" to "Identity",
        "role" to "Roles",
        "skill" to "Skills",
        "preference" to "Preferences",
    )

/** The label of a tab, as the computer's Memory page words it: a person is a colleague at work. */
internal fun tabLabel(
    kind: String,
    space: MemorySpace,
): String =
    when (kind) {
        "person" -> if (space == MemorySpace.WORK) "Colleagues" else "People"
        else -> tabLabels[kind] ?: kind
    }

internal fun spaceLabel(space: MemorySpace): String = if (space == MemorySpace.WORK) "Work" else "Personal"

/** The plural of a kind, in lower case, for "Search projects…". */
internal fun searchHint(
    kind: String,
    space: MemorySpace,
): String = "Search ${tabLabel(kind, space).lowercase(Locale.ENGLISH)}…"

/** "2 h ago", "Yesterday", "Last week". */
internal fun agoText(ago: Ago): String =
    when (ago.unit) {
        AgoUnit.NOW -> "Just now"
        AgoUnit.MINUTES -> "${ago.count} min ago"
        AgoUnit.HOURS -> "${ago.count} h ago"
        AgoUnit.YESTERDAY -> "Yesterday"
        AgoUnit.DAYS -> "${ago.count} days ago"
        AgoUnit.LAST_WEEK -> "Last week"
        AgoUnit.WEEKS -> "${ago.count} weeks ago"
        AgoUnit.DATE -> ago.date?.let(::dayText).orEmpty()
    }

/** A `YYYY-MM-DD` day as "23 Nov 2025". */
internal fun dayText(day: String): String =
    runCatching {
        LocalDate
            .parse(
                day,
            ).format(DateTimeFormatter.ofPattern("d MMM yyyy", Locale.ENGLISH))
    }.getOrDefault(day)

/** A day as "23 Nov", with the year when it is not the year of [today]'s: "23 Nov 2025". */
private fun shortDay(
    day: String,
    todayYear: Int,
): String =
    runCatching {
        val date = LocalDate.parse(day)
        date.format(DateTimeFormatter.ofPattern(if (date.year == todayYear) "d MMM" else "d MMM yyyy", Locale.ENGLISH))
    }.getOrDefault(day)

/** The next open item with its due mark: "Send the script · Overdue, was due 23 Nov". */
internal fun nextText(next: MemoryNext): String {
    val due = next.due ?: return next.text
    val days = next.dueInDays ?: 0
    // Today is the due day less the days between them.
    val todayYear = runCatching { LocalDate.parse(due).minusDays(days.toLong()).year }.getOrDefault(0)
    return "${next.text} · ${dueMarkText(due, days, next.tone, todayYear)}"
}

/** How a due day stands, in words: "Overdue, was due 23 Nov", "Due today", "Due in 2 days, 12 Jan", "Due 3 Feb". */
internal fun dueMarkText(
    due: String,
    days: Int,
    tone: DueTone?,
    todayYear: Int,
): String {
    val dayWords = shortDay(due, todayYear)
    return when {
        tone == DueTone.OVERDUE -> "Overdue · was due $dayWords"
        days == 0 -> "Due today"
        days == 1 -> "Due tomorrow"
        tone == DueTone.SOON -> "Due in $days days · $dayWords"
        else -> "Due $dayWords"
    }
}
