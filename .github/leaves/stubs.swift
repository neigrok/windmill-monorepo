import Foundation
nonisolated struct LocalDay: Hashable, Comparable, Sendable { let n: Int; static func < (a: LocalDay, b: LocalDay) -> Bool { a.n < b.n } }
enum JournalScreen { static nonisolated let pageSpacing: CGFloat = 40; static nonisolated let canvasTop: CGFloat = 50 }
