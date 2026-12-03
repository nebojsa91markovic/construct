package cf.construct.mobile.feature.memory

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.PrimaryScrollableTabRow
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import cf.construct.mobile.core.designsystem.Spacing

/**
 * Shows [state] and loads nothing: Work and Personal, the tabs of the kinds with their counts, a search by name
 * and the things as rows. A failed read shows its reason above what is already on screen, with a button that
 * calls [onRefresh]. The time of the last sync and the computer being off are told by the frame of the page.
 */
@Composable
fun MemoryScreen(
    state: MemoryState,
    onRefresh: () -> Unit,
    onSpace: (MemorySpace) -> Unit,
    onKind: (String) -> Unit,
    onSearch: (String) -> Unit,
    modifier: Modifier = Modifier,
    onOpen: (String) -> Unit = {},
    onBack: () -> Unit = {},
) {
    val page = state.page
    if (page != null) {
        ThingPageScreen(page, onOpen, onBack, modifier)
        return
    }
    Column(modifier.fillMaxSize()) {
        if (state.failure != null) {
            Row(
                Modifier.fillMaxWidth().padding(horizontal = Spacing.L.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(state.failure, Modifier.weight(1f), color = MaterialTheme.colorScheme.error)
                TextButton(onClick = onRefresh) { Text("Try again") }
            }
        }
        when {
            state.loading && state.facts.isEmpty() -> {
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
            }

            // A first read that failed has nothing to show but its reason, above.
            state.failure != null && state.facts.isEmpty() -> {
                Unit
            }

            state.nothingLearned -> {
                Message("Nothing is learned yet. What Construct learns about your work and life shows here.")
            }

            else -> {
                Content(state, onSpace, onKind, onSearch, onOpen)
            }
        }
    }
}

@Composable
private fun Content(
    state: MemoryState,
    onSpace: (MemorySpace) -> Unit,
    onKind: (String) -> Unit,
    onSearch: (String) -> Unit,
    onOpen: (String) -> Unit,
) {
    SingleChoiceSegmentedButtonRow(
        Modifier.fillMaxWidth().padding(horizontal = Spacing.L.dp, vertical = Spacing.S.dp),
    ) {
        val spaces = MemorySpace.entries
        spaces.forEachIndexed { index, space ->
            SegmentedButton(
                selected = state.space == space,
                onClick = { onSpace(space) },
                shape = SegmentedButtonDefaults.itemShape(index, spaces.size),
            ) { Text(spaceLabel(space)) }
        }
    }
    val kind = state.kind
    if (kind == null) {
        Message("Nothing in ${spaceLabel(state.space)} yet.")
        return
    }
    PrimaryScrollableTabRow(
        selectedTabIndex = state.tabs.indexOfFirst { it.kind == kind }.coerceAtLeast(0),
        edgePadding = Spacing.L.dp,
        containerColor = MaterialTheme.colorScheme.background,
    ) {
        state.tabs.forEach { tab ->
            Tab(
                selected = tab.kind == kind,
                onClick = { onKind(tab.kind) },
                text = { Text("${tabLabel(tab.kind, state.space)} ${tab.count}") },
            )
        }
    }
    OutlinedTextField(
        value = state.search,
        onValueChange = onSearch,
        modifier = Modifier.fillMaxWidth().padding(horizontal = Spacing.L.dp, vertical = Spacing.S.dp),
        placeholder = { Text(searchHint(kind, state.space)) },
        singleLine = true,
    )
    if (state.rows.isEmpty()) {
        Message("Nothing matches \"${state.search.trim()}\".")
        return
    }
    LazyColumn(Modifier.fillMaxSize()) {
        items(state.rows, key = { it.id }) { row ->
            ThingRow(row, onOpen)
            HorizontalDivider()
        }
    }
}

@Composable
private fun Message(text: String) {
    Box(Modifier.fillMaxSize().padding(Spacing.XL.dp), contentAlignment = Alignment.Center) {
        Text(text, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
private fun ThingRow(
    row: MemoryRow,
    onOpen: (String) -> Unit,
) {
    Column(
        Modifier
            .fillMaxWidth()
            .clickable { onOpen(row.id) }
            .padding(horizontal = Spacing.L.dp, vertical = Spacing.M.dp),
        verticalArrangement = Arrangement.spacedBy(Spacing.XS.dp),
    ) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Spacing.S.dp)) {
            Text(
                row.name,
                Modifier.weight(1f),
                style = MaterialTheme.typography.titleMedium,
                color = MaterialTheme.colorScheme.onBackground,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            row.changed?.let {
                Text(
                    agoText(it),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        if (row.status.isNotEmpty()) {
            Text(
                row.status,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        row.next?.let { next ->
            Text(
                "Next: ${nextText(next)}",
                style = MaterialTheme.typography.bodyMedium,
                color =
                    if (next.tone ==
                        DueTone.OVERDUE
                    ) {
                        MaterialTheme.colorScheme.error
                    } else {
                        MaterialTheme.colorScheme.onBackground
                    },
                maxLines = 3,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}
