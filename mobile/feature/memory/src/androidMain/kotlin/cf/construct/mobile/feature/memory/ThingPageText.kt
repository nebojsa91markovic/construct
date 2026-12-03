package cf.construct.mobile.feature.memory

/** The mark under an item of a page: "Done" for a done one, its due words otherwise, none with no day. */
internal fun commitmentMark(
    item: PageCommitment,
    todayYear: Int,
): String? =
    when {
        item.done -> "Done"
        item.due == null -> null
        else -> dueMarkText(item.due, item.dueInDays ?: 0, item.tone, todayYear)
    }

/** "2 overdue · 1 due soon", or null when nothing is overdue or soon. */
internal fun dueCountsText(
    overdue: Int,
    dueSoon: Int,
): String? =
    listOfNotNull(
        overdue.takeIf { it > 0 }?.let { "$it overdue" },
        dueSoon.takeIf { it > 0 }?.let { "$it due soon" },
    ).joinToString(" · ").ifEmpty { null }

/** The kind as the title of a section's page: a person is a colleague at work. */
internal fun kindLabel(
    kind: String,
    space: MemorySpace,
): String =
    when (kind) {
        "project" -> "Project"
        "product" -> "Product"
        "activity" -> "Activity"
        "team" -> "Team"
        "competitor" -> "Competitor"
        "person" -> if (space == MemorySpace.WORK) "Colleague" else "Person"
        "customer" -> "Customer"
        "partner" -> "Partner"
        else -> kind
    }

/** Where a tool taught the profile a thing: "editor · 3 times". */
internal fun learnedText(item: PageLearned): String =
    "${item.tool} · ${if (item.count == 1L) "once" else "${item.count} times"}"
