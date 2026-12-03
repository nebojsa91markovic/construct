import ConstructShared
import Foundation

/// The words of a thing's page, as the Android page words them.
enum ThingPageText {
    static let back = "Back"

    /// The mark under an item: "Done" for a done one, its due words otherwise, none with no day.
    static func mark(_ item: PageCommitment, todayYear: Int) -> String? {
        if item.done { return "Done" }
        guard let due = item.due else { return nil }
        let days = item.dueInDays?.intValue ?? 0
        return MemoryText.dueMark(due: due, days: days, tone: item.tone, todayYear: todayYear)
    }

    /// "2 overdue · 1 due soon", or nil when nothing is overdue or soon.
    static func dueCounts(overdue: Int, dueSoon: Int) -> String? {
        let parts = [overdue > 0 ? "\(overdue) overdue" : nil, dueSoon > 0 ? "\(dueSoon) due soon" : nil]
        let text = parts.compactMap { $0 }.joined(separator: " · ")
        return text.isEmpty ? nil : text
    }

    /// The kind as the title of a page: a person is a colleague at work.
    static func kind(_ kind: String, space: MemorySpace) -> String {
        switch kind {
        case "project": return "Project"
        case "product": return "Product"
        case "activity": return "Activity"
        case "team": return "Team"
        case "competitor": return "Competitor"
        case "person": return space == .work ? "Colleague" : "Person"
        case "customer": return "Customer"
        case "partner": return "Partner"
        default: return kind
        }
    }

    /// Where a tool taught the profile a thing: "editor · 3 times".
    static func learned(_ item: PageLearned) -> String {
        "\(item.tool) · \(item.count == 1 ? "once" : "\(item.count) times")"
    }

    /// Whether a question is still open or has an answer; the screen draws the answer itself.
    static func question(_ item: PageQuestion) -> String {
        item.answer.isEmpty ? "Open" : "Answered"
    }
}
