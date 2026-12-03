import ConstructShared
import Foundation

/// The words of the Memory page, as the computer's page and the Android page word them. The phone computes nothing:
/// the holder gives the tabs, the rows, the due tone and the days, and this words them.
enum MemoryText {
    static let nothingLearned = "Nothing is learned yet. What Construct learns about your work and life shows here."
    static let tryAgain = "Try again"

    static func space(_ space: MemorySpace) -> String {
        space == .work ? "Work" : "Personal"
    }

    private static let tabLabels: [String: String] = [
        "project": "Projects", "product": "Products", "activity": "Activities", "team": "Teams",
        "competitor": "Competitors", "customer": "Customers", "partner": "Partners",
        "identity": "Identity", "role": "Roles", "skill": "Skills", "preference": "Preferences"
    ]

    /// The label of a tab: a person is a colleague at work.
    static func tab(_ kind: String, space: MemorySpace) -> String {
        if kind == "person" { return space == .work ? "Colleagues" : "People" }
        return tabLabels[kind] ?? kind
    }

    static func searchHint(_ kind: String, space: MemorySpace) -> String {
        "Search \(tab(kind, space: space).lowercased())…"
    }

    static func emptySpace(_ space: MemorySpace) -> String {
        "Nothing in \(Self.space(space)) yet."
    }

    static func noMatch(_ search: String) -> String {
        "Nothing matches \"\(search.trimmingCharacters(in: .whitespacesAndNewlines))\"."
    }

    /// "2 h ago", "Yesterday", "Last week".
    static func ago(_ ago: Ago) -> String {
        switch ago.unit {
        case .now: return "Just now"
        case .minutes: return "\(ago.count) min ago"
        case .hours: return "\(ago.count) h ago"
        case .yesterday: return "Yesterday"
        case .days: return "\(ago.count) days ago"
        case .lastWeek: return "Last week"
        case .weeks: return "\(ago.count) weeks ago"
        case .date: return ago.date.map { day($0, withYear: true) } ?? ""
        }
    }

    /// The next open item with its due mark: "Send the script · Overdue · was due 23 Nov".
    static func next(_ next: MemoryNext) -> String {
        guard let due = next.due else { return next.text }
        let days = next.dueInDays?.intValue ?? 0
        // Today is the due day less the days between them; the year of today decides whether the year is shown.
        let todayYear = parse(due).flatMap { zone.date(byAdding: .day, value: -days, to: $0) }
            .map { zone.component(.year, from: $0) } ?? 0
        return "\(next.text) · \(dueMark(due: due, days: days, tone: next.tone, todayYear: todayYear))"
    }

    /// How a due day stands, in words: "Overdue · was due 23 Nov", "Due today", "Due in 2 days · 12 Jan", "Due 3 Feb".
    /// A day of a year other than [todayYear] is written with its year.
    static func dueMark(due: String, days: Int, tone: DueTone?, todayYear: Int) -> String {
        let year = parse(due).map { zone.component(.year, from: $0) != todayYear } ?? false
        let words = day(due, withYear: year)
        if tone == .overdue {
            return "Overdue · was due \(words)"
        } else if days == 0 {
            return "Due today"
        } else if days == 1 {
            return "Due tomorrow"
        } else if tone == .soon {
            return "Due in \(days) days · \(words)"
        }
        return "Due \(words)"
    }

    /// A `YYYY-MM-DD` day as "23 Nov" or "23 Nov 2025"; text that is no day stays as it is.
    static func day(_ text: String, withYear: Bool) -> String {
        guard let date = parse(text) else { return text }
        return (withYear ? yearFormat : shortFormat).string(from: date)
    }

    /// Days are plain calendar days, so they are read and worded in one fixed zone.
    private static let zone: Calendar = {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = .gmt
        return calendar
    }()

    private static func formatter(_ format: String) -> DateFormatter {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.timeZone = zone.timeZone
        formatter.dateFormat = format
        return formatter
    }

    private static let parser = formatter("yyyy-MM-dd")
    private static let yearFormat = formatter("d MMM yyyy")
    private static let shortFormat = formatter("d MMM")

    private static func parse(_ text: String) -> Date? {
        parser.date(from: text)
    }
}
