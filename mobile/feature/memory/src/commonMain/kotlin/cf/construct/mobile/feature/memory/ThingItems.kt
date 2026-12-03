package cf.construct.mobile.feature.memory

import cf.construct.mobile.core.model.MemoryFact
import kotlinx.datetime.LocalDate
import kotlinx.datetime.daysUntil

internal fun commitmentKind(text: String) =
    when (text) {
        "promise" -> CommitmentKind.PROMISE
        "follow-up" -> CommitmentKind.FOLLOW_UP
        else -> CommitmentKind.ACTION
    }

internal fun toneOf(
    days: Int?,
    done: Boolean,
): DueTone? =
    when {
        done || days == null -> null
        days < 0 -> DueTone.OVERDUE
        days <= DUE_SOON -> DueTone.SOON
        else -> DueTone.LATER
    }

internal fun commitmentOf(
    fact: MemoryFact,
    today: LocalDate,
): Pair<PageCommitment, String>? {
    val fields = fact.fields()
    // A commitment with only a `title` shows in the list, so it shows here too.
    val text = fields.text("text").ifEmpty { fields.text("title") }
    if (text.isEmpty()) return null
    val due = day(fields.text("due"))
    val done = fact.isDone()
    val days = due?.let { today.daysUntil(it) }
    val kind = commitmentKind(fields.text("kind"))
    return PageCommitment(fact.factId, kind, text, due?.toString(), toneOf(days, done), days, done) to fact.storedAt
}

/** Open items first, the earliest due day first (one with no day after), then the done ones, the newest first. */
internal fun urgency(items: List<Pair<PageCommitment, String>>): List<PageCommitment> {
    val open = items.filter { !it.first.done }.sortedWith(compareBy(nullsLast()) { it.first.due })
    val done = items.filter { it.first.done }.sortedByDescending { it.second }
    return (open + done).map { it.first }
}
