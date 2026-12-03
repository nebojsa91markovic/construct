package cf.construct.mobile.feature.memory

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.key
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.Spacing

private const val LABEL_SHARE = 0.35f

/**
 * The page of one thing, read-only: its summary, open items with due marks (done ones crossed out), decisions,
 * questions, metrics, the people who work on it, related things and where it was learned. A linked thing calls
 * [onOpen]; [onBack] goes back.
 */
@Composable
fun ThingPageScreen(
    page: ThingPage,
    onOpen: (String) -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    // Each page has a list state of its own: a page opened from another starts at its top, and back finds the
    // page below where it was left.
    key(page.id) {
        LazyColumn(modifier.fillMaxSize()) {
            item { TextButton(onClick = onBack, Modifier.padding(horizontal = Spacing.S.dp)) { Text("‹ Back") } }
            item { Header(page) }
            itemSections(page)
            notesSections(page)
            peopleSections(page, onOpen)
        }
    }
}

/** The details and the three kinds of item. */
private fun LazyListScope.itemSections(page: ThingPage) {
    if (page.rows.isNotEmpty()) {
        item { Section("Details") { page.rows.forEach { Line(it.label, it.value) } } }
    }
    commitments("Actions", page.actions, page.todayYear)
    commitments("Promises", page.promises, page.todayYear)
    commitments("Follow-ups", page.followUps, page.todayYear)
}

/** Decisions, questions and metrics. */
private fun LazyListScope.notesSections(page: ThingPage) {
    if (page.decisions.isNotEmpty()) {
        item { Section("Decisions") { page.decisions.forEach { Line(dayText(it.date), it.text) } } }
    }
    if (page.questions.isNotEmpty()) {
        item {
            Section("Questions") {
                page.questions.forEach {
                    Line(if (it.answer.isEmpty()) "Open" else "Answered", it.text)
                    if (it.answer.isNotEmpty()) Body(it.answer)
                }
            }
        }
    }
    if (page.metrics.isNotEmpty()) {
        item {
            Section("Metrics") {
                page.metrics.forEach { metric ->
                    Line(metric.label, metric.value)
                    if (metric.note.isNotEmpty()) Body(metric.note)
                }
            }
        }
    }
}

/** The people, the related things and where it was learned. */
private fun LazyListScope.peopleSections(
    page: ThingPage,
    onOpen: (String) -> Unit,
) {
    if (page.working.isNotEmpty()) {
        item { Section("Who is working on what") { page.working.forEach { Link(it.name, it.what, it.id, onOpen) } } }
    }
    if (page.related.isNotEmpty()) {
        item {
            Section("Related") {
                page.related.forEach { Link(it.name, kindLabel(it.kind, it.space), it.id, onOpen) }
            }
        }
    }
    if (page.learnedFrom.isNotEmpty()) {
        item { Section("Learned from") { page.learnedFrom.forEach { Body(learnedText(it)) } } }
    }
}

private fun LazyListScope.commitments(
    title: String,
    items: List<PageCommitment>,
    todayYear: Int,
) {
    if (items.isEmpty()) return
    item {
        Section(title) {
            items.forEach { item ->
                Column(Modifier.fillMaxWidth().padding(vertical = Spacing.XS.dp)) {
                    Text(
                        item.text,
                        style = MaterialTheme.typography.bodyLarge,
                        color =
                            if (item.done) {
                                MaterialTheme.colorScheme.onSurfaceVariant
                            } else {
                                MaterialTheme.colorScheme.onBackground
                            },
                        textDecoration = if (item.done) TextDecoration.LineThrough else null,
                    )
                    commitmentMark(item, todayYear)?.let {
                        Text(
                            it,
                            style = MaterialTheme.typography.bodySmall,
                            color =
                                if (item.tone == DueTone.OVERDUE) {
                                    MaterialTheme.colorScheme.error
                                } else {
                                    MaterialTheme.colorScheme.onSurfaceVariant
                                },
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun Header(page: ThingPage) {
    Column(Modifier.fillMaxWidth().padding(Spacing.L.dp), verticalArrangement = Arrangement.spacedBy(Spacing.XS.dp)) {
        Text(
            kindLabel(page.kind, page.space),
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Text(page.name, style = MaterialTheme.typography.headlineSmall, color = MaterialTheme.colorScheme.onBackground)
        if (page.status.isNotEmpty()) Body(page.status)
        if (page.summary.isNotEmpty()) {
            Text(
                page.summary,
                style = MaterialTheme.typography.bodyLarge,
                color = MaterialTheme.colorScheme.onBackground,
            )
        }
        dueCountsText(page.overdue, page.dueSoon)?.let {
            Text(it, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error)
        }
        page.changed?.let { Body("Changed ${agoText(it)}") }
    }
    HorizontalDivider()
}

@Composable
private fun Section(
    title: String,
    content: @Composable () -> Unit,
) {
    Column(Modifier.fillMaxWidth().padding(horizontal = Spacing.L.dp, vertical = Spacing.M.dp)) {
        Text(title, style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.onBackground)
        content()
    }
    HorizontalDivider()
}

@Composable
private fun Line(
    label: String,
    value: String,
) {
    Row(
        Modifier.fillMaxWidth().padding(vertical = Spacing.XS.dp),
        horizontalArrangement = Arrangement.spacedBy(Spacing.M.dp),
    ) {
        Text(
            label,
            Modifier.weight(LABEL_SHARE),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Text(
            value,
            Modifier.weight(1f - LABEL_SHARE),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onBackground,
        )
    }
}

@Composable
private fun Body(text: String) {
    Text(text, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

@Composable
private fun Link(
    name: String,
    detail: String,
    id: String,
    onOpen: (String) -> Unit,
) {
    Column(Modifier.fillMaxWidth().clickable { onOpen(id) }.padding(vertical = Spacing.S.dp)) {
        Text(name, style = MaterialTheme.typography.bodyLarge, color = MaterialTheme.colorScheme.primary)
        if (detail.isNotEmpty()) Body(detail)
    }
}
