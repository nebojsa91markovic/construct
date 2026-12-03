package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.model.MemoryFact

/** The two halves of the profile, as the computer's Memory page has them. A thing with no space counts as work. */
enum class MemorySpace { WORK, PERSONAL }

/** How a due day stands against today. */
enum class DueTone { OVERDUE, SOON, LATER }

/** The unit of [Ago]: how long ago a thing changed, in the words of the computer's page. */
enum class AgoUnit { NOW, MINUTES, HOURS, YESTERDAY, DAYS, LAST_WEEK, WEEKS, DATE }

/**
 * How long ago a thing changed. [count] belongs to minutes, hours, days and weeks, [date] (`YYYY-MM-DD`) to
 * [AgoUnit.DATE].
 */
data class Ago(
    val unit: AgoUnit,
    val count: Int = 0,
    val date: String? = null,
)

/** The earliest open item around a thing: an action, promise or follow-up, with its due day when it has one. */
data class MemoryNext(
    val text: String,
    /** The due day as `YYYY-MM-DD`, or null. */
    val due: String? = null,
    val tone: DueTone? = null,
    /** Days from today to [due]: negative when it is past. */
    val dueInDays: Int? = null,
)

/** A tab: one kind of thing of the chosen space, with how many things of it there are. */
data class MemoryTab(
    /** The kind by its registered name on the computer (`project`, `person`, ...). */
    val kind: String,
    val count: Int,
)

/** One row of the list: a thing, with what the row shows of it. */
data class MemoryRow(
    val id: String,
    val kind: String,
    val name: String,
    val status: String,
    val next: MemoryNext?,
    /** When the thing, or something it owns, last changed (RFC 3339), and the same as words. */
    val changedAt: String,
    val changed: Ago?,
)

/** Everything the Memory screen shows, in one immutable value. */
data class MemoryState(
    val loading: Boolean = true,
    /** Every thing of the copy, as the copy holds it. */
    val facts: List<MemoryFact> = emptyList(),
    /** Why the last load failed, or null. */
    val failure: String? = null,
    val space: MemorySpace = MemorySpace.WORK,
    /** The tabs of [space], in the order of the computer's page; a kind with no thing has none. */
    val tabs: List<MemoryTab> = emptyList(),
    /** The kind of the open tab, or null when [space] has no thing. */
    val kind: String? = null,
    val search: String = "",
    /** The things of the open tab whose name holds [search], in the order of their names. */
    val rows: List<MemoryRow> = emptyList(),
    /** Whether the copy was read without a failure and holds no thing at all: nothing is learned yet. */
    val nothingLearned: Boolean = false,
    /** The page of the thing the person opened, or null for the list. Read-only: it has no Forget and no edit. */
    val page: ThingPage? = null,
)
