import ConstructShared
import SwiftUI

/// The page of one thing, read-only: its summary, open items with due marks (done ones crossed out), decisions,
/// questions, metrics, the people who work on it, related things and where it was learned. A linked thing calls
/// `open`; `back` goes back. It shows the page it is given and reads nothing itself.
struct ThingPageScreen: View {
    let page: ThingPage
    let open: (String) -> Void
    let back: () -> Void

    var body: some View {
        VStack(spacing: ConstructTheme.Space.none) {
            SyncNoticeRow()
            backBar
            // Each page has a scroll of its own: a page opened from another starts at its top.
            ScrollView {
                LazyVStack(alignment: .leading, spacing: ConstructTheme.Space.none) {
                    ThingHeader(page: page)
                    details
                    commitments(title: "Actions", items: page.actions)
                    commitments(title: "Promises", items: page.promises)
                    commitments(title: "Follow-ups", items: page.followUps)
                    notes
                    people
                }
            }
            .id(page.id)
            .accessibilityIdentifier("thing-page")
        }
        .background(ConstructTheme.color(.background))
    }

    private var backBar: some View {
        HStack {
            Button(action: back) {
                Label(ThingPageText.back, systemImage: "chevron.left")
                    .font(.system(size: ConstructTheme.TextSize.body))
                    .foregroundColor(ConstructTheme.color(.linkForeground))
                    .frame(minHeight: ConstructTheme.ControlSize.touch)
            }
            .accessibilityIdentifier("thing-back")
            Spacer()
        }
        .padding(.horizontal, ConstructTheme.Space.large)
    }

    @ViewBuilder private var details: some View {
        if !page.rows.isEmpty {
            ThingSection(title: "Details") {
                ForEach(Array(page.rows.enumerated()), id: \.offset) { _, row in
                    ThingLine(label: row.label, value: row.value)
                }
            }
        }
    }

    @ViewBuilder private func commitments(title: String, items: [PageCommitment]) -> some View {
        if !items.isEmpty {
            ThingSection(title: title) {
                ForEach(items, id: \.id) { ThingCommitmentRow(item: $0, todayYear: Int(page.todayYear)) }
            }
        }
    }

    @ViewBuilder private var notes: some View {
        if !page.decisions.isEmpty {
            ThingSection(title: "Decisions") {
                ForEach(page.decisions, id: \.id) {
                    ThingLine(label: MemoryText.day($0.date, withYear: false), value: $0.text)
                }
            }
        }
        if !page.questions.isEmpty {
            ThingSection(title: "Questions") {
                ForEach(page.questions, id: \.id) { question in
                    ThingLine(label: ThingPageText.question(question), value: question.text)
                    if !question.answer.isEmpty { ThingNote(text: question.answer) }
                }
            }
        }
        if !page.metrics.isEmpty {
            ThingSection(title: "Metrics") {
                ForEach(page.metrics, id: \.id) { metric in
                    ThingLine(label: metric.label, value: metric.value)
                    if !metric.note.isEmpty { ThingNote(text: metric.note) }
                }
            }
        }
    }

    @ViewBuilder private var people: some View {
        if !page.working.isEmpty {
            ThingSection(title: "Who is working on what") {
                ForEach(page.working, id: \.id) { ThingLink(name: $0.name, detail: $0.what, id: $0.id, open: open) }
            }
        }
        if !page.related.isEmpty {
            ThingSection(title: "Related") {
                ForEach(page.related, id: \.id) { related in
                    let kind = ThingPageText.kind(related.kind, space: related.space)
                    ThingLink(name: related.name, detail: kind, id: related.id, open: open)
                }
            }
        }
        if !page.learnedFrom.isEmpty {
            ThingSection(title: "Learned from") {
                ForEach(Array(page.learnedFrom.enumerated()), id: \.offset) { _, item in
                    ThingNote(text: ThingPageText.learned(item))
                }
            }
        }
    }
}

/// The kind, the name, the status, the summary, what is overdue or soon, and when the thing last changed.
private struct ThingHeader: View {
    let page: ThingPage

    var body: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.extraSmall) {
            Text(ThingPageText.kind(page.kind, space: page.space))
                .font(.system(size: ConstructTheme.TextSize.caption))
                .foregroundColor(ConstructTheme.color(.mutedForeground))
            Text(page.name)
                .font(.system(size: ConstructTheme.TextSize.heading, weight: .semibold))
                .foregroundColor(ConstructTheme.color(.foreground))
                .accessibilityAddTraits(.isHeader)
            if !page.status.isEmpty { ThingNote(text: page.status) }
            if !page.summary.isEmpty {
                Text(page.summary)
                    .font(.system(size: ConstructTheme.TextSize.body))
                    .foregroundColor(ConstructTheme.color(.foreground))
            }
            if let counts = ThingPageText.dueCounts(overdue: Int(page.overdue), dueSoon: Int(page.dueSoon)) {
                Text(counts)
                    .font(.system(size: ConstructTheme.TextSize.secondary))
                    .foregroundColor(ConstructTheme.color(.destructive))
            }
            if let changed = page.changed { ThingNote(text: "Changed \(MemoryText.ago(changed))") }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(ConstructTheme.Space.large)
        .accessibilityElement(children: .contain)
        Divider()
    }
}

/// A titled block of the page, with a line under it.
private struct ThingSection<Content: View>: View {
    let title: String
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.extraSmall) {
            Text(title)
                .font(.system(size: ConstructTheme.TextSize.body, weight: .semibold))
                .foregroundColor(ConstructTheme.color(.foreground))
                .accessibilityAddTraits(.isHeader)
            content
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, ConstructTheme.Space.large)
        .padding(.vertical, ConstructTheme.Space.medium)
        Divider()
    }
}

/// An open or done item with its mark: a done one is crossed out, an overdue one is marked in red.
private struct ThingCommitmentRow: View {
    let item: PageCommitment
    let todayYear: Int

    var body: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.none) {
            Text(item.text)
                .font(.system(size: ConstructTheme.TextSize.body))
                .strikethrough(item.done)
                .foregroundColor(ConstructTheme.color(item.done ? .mutedForeground : .foreground))
            if let mark = ThingPageText.mark(item, todayYear: todayYear) {
                Text(mark)
                    .font(.system(size: ConstructTheme.TextSize.secondary))
                    .foregroundColor(ConstructTheme.color(item.tone == .overdue ? .destructive : .mutedForeground))
            }
        }
        .padding(.vertical, ConstructTheme.Space.extraSmall)
        .accessibilityElement(children: .combine)
    }
}

/// A label and its value side by side.
private struct ThingLine: View {
    let label: String
    let value: String

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: ConstructTheme.Space.medium) {
            Text(label)
                .font(.system(size: ConstructTheme.TextSize.secondary))
                .foregroundColor(ConstructTheme.color(.mutedForeground))
                .frame(maxWidth: .infinity, alignment: .leading)
            Text(value)
                .font(.system(size: ConstructTheme.TextSize.secondary))
                .foregroundColor(ConstructTheme.color(.foreground))
                .frame(maxWidth: .infinity, alignment: .leading)
                .layoutPriority(1)
        }
        .padding(.vertical, ConstructTheme.Space.extraSmall)
        .accessibilityElement(children: .combine)
    }
}

private struct ThingNote: View {
    let text: String

    var body: some View {
        Text(text)
            .font(.system(size: ConstructTheme.TextSize.secondary))
            .foregroundColor(ConstructTheme.color(.mutedForeground))
    }
}

/// A linked thing: its name, with what it is or does, and a tap that opens its page.
private struct ThingLink: View {
    let name: String
    let detail: String
    let id: String
    let open: (String) -> Void

    var body: some View {
        Button { open(id) } label: {
            VStack(alignment: .leading, spacing: ConstructTheme.Space.none) {
                Text(name)
                    .font(.system(size: ConstructTheme.TextSize.body))
                    .foregroundColor(ConstructTheme.color(.linkForeground))
                if !detail.isEmpty { ThingNote(text: detail) }
            }
            .frame(maxWidth: .infinity, minHeight: ConstructTheme.ControlSize.touch, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("thing-link")
    }
}
