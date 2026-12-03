import ConstructShared
import SwiftUI

/// The Memory screen: Work and Personal, the tabs of the kinds with their counts, a search by name and the things as
/// rows. It shows the state it is given and loads nothing itself.
struct MemoryScreen: View {
    @ObservedObject var state: FlowState<MemoryState>
    let actions: MemoryActions

    var body: some View {
        MemoryContent(state: state.value, actions: actions)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(ConstructTheme.color(.background))
    }
}

/// Draws one `MemoryState`. A failed read shows its reason above what is on screen; the computer being off and the
/// time of the last sync are told by the notice that is the first row of the page.
struct MemoryContent: View {
    let state: MemoryState
    let actions: MemoryActions

    /// What the page shows for a state: the choice the body makes, apart from the drawing.
    enum Layout: Equatable {
        case loading
        /// A first read that failed has nothing to show but its reason.
        case firstReadFailed
        case nothingLearned
        case page
        /// A thing the person opened: its page takes the place of the list.
        case thing(ThingPage)
    }

    static func layout(for state: MemoryState) -> Layout {
        if let page = state.page {
            return .thing(page)
        } else if state.loading && state.facts.isEmpty && state.failure == nil {
            return .loading
        } else if state.failure != nil && state.facts.isEmpty {
            return .firstReadFailed
        } else if state.nothingLearned {
            return .nothingLearned
        }
        return .page
    }

    var body: some View {
        switch Self.layout(for: state) {
        case .loading: SyncNoticePage { ProgressView() }
        case .firstReadFailed: SyncNoticePage { failure }
        case .nothingLearned: SyncNoticePage { message(MemoryText.nothingLearned) }
        case .page: page
        case .thing(let thing): ThingPageScreen(page: thing, open: actions.open, back: actions.back)
        }
    }

    private var page: some View {
        VStack(spacing: ConstructTheme.Space.none) {
            SyncNoticeRow()
            if state.failure != nil {
                failure
            }
            spaces
            if let kind = state.kind {
                tabs(kind)
                MemorySearchField(
                    placeholder: MemoryText.searchHint(kind, space: state.space),
                    heldText: state.search,
                    search: actions.search
                )
                rows
            } else {
                message(MemoryText.emptySpace(state.space))
            }
        }
    }

    private var failure: some View {
        HStack {
            Text(state.failure ?? "")
                .font(.system(size: ConstructTheme.TextSize.secondary))
                .foregroundColor(ConstructTheme.color(.destructive))
                .frame(maxWidth: .infinity, alignment: .leading)
            Button(MemoryText.tryAgain, action: actions.refresh)
                .font(.system(size: ConstructTheme.TextSize.secondary, weight: .semibold))
                .foregroundColor(ConstructTheme.color(.linkForeground))
                .frame(minHeight: ConstructTheme.ControlSize.touch)
                .accessibilityIdentifier("memory-try-again")
        }
        .padding(.horizontal, ConstructTheme.Space.large)
        .accessibilityIdentifier("memory-failure")
    }

    private var spaces: some View {
        Picker("Space", selection: Binding(get: { state.space }, set: actions.chooseSpace)) {
            Text(MemoryText.space(.work)).tag(MemorySpace.work)
            Text(MemoryText.space(.personal)).tag(MemorySpace.personal)
        }
        .pickerStyle(.segmented)
        .padding(.horizontal, ConstructTheme.Space.large)
        .padding(.vertical, ConstructTheme.Space.small)
        .accessibilityIdentifier("memory-space")
    }

    private func tabs(_ kind: String) -> some View {
        ScrollViewReader { proxy in
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: ConstructTheme.Space.large) {
                    ForEach(state.tabs, id: \.kind) { tab in
                        MemoryTabButton(
                            title: "\(MemoryText.tab(tab.kind, space: state.space)) \(tab.count)",
                            selected: tab.kind == kind
                        ) { actions.chooseKind(tab.kind) }
                        .id(tab.kind)
                    }
                }
                .padding(.horizontal, ConstructTheme.Space.large)
            }
            .onChange(of: kind) { proxy.scrollTo($0, anchor: .center) }
        }
        .accessibilityIdentifier("memory-tabs")
    }

    @ViewBuilder private var rows: some View {
        if state.rows.isEmpty {
            message(MemoryText.noMatch(state.search))
        } else {
            List(state.rows, id: \.id) { row in
                Button { actions.open(row.id) } label: { MemoryRowView(row: row).contentShape(Rectangle()) }
                    .buttonStyle(.plain)
                    .listRowBackground(ConstructTheme.color(.surface))
            }
            .listStyle(.plain)
            .accessibilityIdentifier("memory-rows")
        }
    }

    private func message(_ text: String) -> some View {
        Text(text)
            .font(.system(size: ConstructTheme.TextSize.body))
            .foregroundColor(ConstructTheme.color(.mutedForeground))
            .multilineTextAlignment(.center)
            .padding(ConstructTheme.Space.extraLarge)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .accessibilityIdentifier("memory-message")
    }
}

/// One tab: its name and count, with a line under the open one.
private struct MemoryTabButton: View {
    let title: String
    let selected: Bool
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            VStack(spacing: ConstructTheme.ControlSize.rowGap) {
                Text(title)
                    .font(.system(size: ConstructTheme.TextSize.body, weight: selected ? .semibold : .regular))
                    .foregroundColor(ConstructTheme.color(selected ? .foreground : .mutedForeground))
                    .frame(minHeight: ConstructTheme.ControlSize.touch - ConstructTheme.ControlSize.focusStroke)
                Rectangle()
                    .fill(selected ? ConstructTheme.color(.linkForeground) : Color.clear)
                    .frame(height: ConstructTheme.ControlSize.focusStroke)
            }
        }
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// A thing: its name and when it last changed, its status, and the next open item with its due mark.
private struct MemoryRowView: View {
    let row: MemoryRow

    var body: some View {
        VStack(alignment: .leading, spacing: ConstructTheme.Space.extraSmall) {
            HStack(alignment: .firstTextBaseline, spacing: ConstructTheme.Space.small) {
                Text(row.name)
                    .font(.system(size: ConstructTheme.TextSize.body, weight: .semibold))
                    .foregroundColor(ConstructTheme.color(.foreground))
                    .lineLimit(2)
                    .frame(maxWidth: .infinity, alignment: .leading)
                if let changed = row.changed {
                    Text(MemoryText.ago(changed))
                        .font(.system(size: ConstructTheme.TextSize.caption))
                        .foregroundColor(ConstructTheme.color(.mutedForeground))
                }
            }
            if !row.status.isEmpty {
                Text(row.status)
                    .font(.system(size: ConstructTheme.TextSize.secondary))
                    .foregroundColor(ConstructTheme.color(.mutedForeground))
            }
            if let next = row.next {
                Text("Next: \(MemoryText.next(next))")
                    .font(.system(size: ConstructTheme.TextSize.secondary))
                    .foregroundColor(ConstructTheme.color(next.tone == .overdue ? .destructive : .foreground))
                    .lineLimit(3)
            }
        }
        .padding(.vertical, ConstructTheme.Space.small)
        .accessibilityElement(children: .combine)
    }
}

/// The search box. It keeps the text it shows in its own state and passes each change to the holder, so a fast typist
/// or an input method never sees the text rewritten by the holder's state a tick later. The holder clears the search
/// when the space or the tab changes, and the box follows that.
private struct MemorySearchField: View {
    let placeholder: String
    let heldText: String
    let search: (String) -> Void
    @State private var text = ""

    var body: some View {
        HStack(spacing: ConstructTheme.Space.small) {
            Image(systemName: "magnifyingglass")
                .foregroundColor(ConstructTheme.color(.mutedForeground))
                .accessibilityHidden(true)
            TextField(placeholder, text: $text)
                .font(.system(size: ConstructTheme.TextSize.body))
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.search)
                .accessibilityIdentifier("memory-search")
        }
        .padding(.horizontal, ConstructTheme.Space.medium)
        .frame(minHeight: ConstructTheme.ControlSize.touch)
        .background(
            RoundedRectangle(cornerRadius: ConstructTheme.Radius.medium)
                .fill(ConstructTheme.color(.surface))
        )
        .overlay(
            RoundedRectangle(cornerRadius: ConstructTheme.Radius.medium)
                .stroke(ConstructTheme.color(.border), lineWidth: ConstructTheme.ControlSize.stroke)
        )
        .padding(.horizontal, ConstructTheme.Space.large)
        .padding(.vertical, ConstructTheme.Space.small)
        .onAppear { text = heldText }
        .onChange(of: text) { if $0 != heldText { search($0) } }
        .onChange(of: heldText) { if $0 != text && $0.isEmpty { text = "" } }
    }
}
