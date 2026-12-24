import JournalDomain
import GymDomain
import RoadmapDomain

// What a room holds from before the sign-in: its records by type, those made and deleted since, which no kind names, and
// what was typed and not saved.
struct SignedOutWork: Equatable {
  var counts: [String: Int] = [:]
  var deleted = 0
  var unsaved = 0
}

// The sign-in question (23d–23j, Roadmap · iOS 10.7), one for every room due: what the phone holds by kind, sets inside
// their workouts, what was typed and not saved, and what the account holds. Settings, movement names, proposals, a
// roadmap's own records and Coach's messages go unnamed; a room holding only those counts changes. An answer reaches only
// what its question named, so the work no answer covers, which joins the account either way, is named beside it.
struct AdoptionQuestion: Equatable {
  // The rooms the question names, in the order it names them, each with what the account holds of it.
  static let rooms: [(room: AppModel.Room, held: String)] = [
    (.gym, String(localized: "training", comment: "What the account already has, in the sign-in question")),
    (.journal, String(localized: "journal pages", comment: "What the account already has, in the sign-in question")),
    (.roadmap, String(localized: "roadmaps", comment: "What the account already has, in the sign-in question")),
  ]
  // The kinds the question names, in the order it names them, each counted in its own words.
  static let named: [(type: String, counted: (Int) -> String)] = [
    (Session.type, { String(localized: "\($0) workouts", locale: .app) }),
    (Routine.type, { String(localized: "\($0) routines", locale: .app) }),
    (WeighIn.type, { String(localized: "\($0) weigh-ins", locale: .app) }),
    (Exercise.type, { String(localized: "\($0) movements", locale: .app) }),
    (Note.type, { String(localized: "\($0) notes", locale: .app) }),
    (Page.type, { String(localized: "\($0) journal pages", locale: .app) }),
    (RoadmapEntry.type, { String(localized: "\($0) roadmaps", locale: .app) }),
    (RoadmapDomain.CoachThread.type, { String(localized: "\($0) conversations", locale: .app) }),
  ]
  let phrase: String
  let kinds: Int
  let single: Bool
  let account: String
  // What joins the account whatever is answered, in its own words; none where nothing does.
  let joins: String?

  // `asked` holds the work of each room the answer applies to, so every one is named; `joining` that of the others.
  init(asked: [AppModel.Room: SignedOutWork], joining: [AppModel.Room: SignedOutWork] = [:]) {
    let parts = Self.rooms.compactMap { asked[$0.room] }.flatMap(Self.parts(of:))
    phrase = Self.joined(parts.map(\.said))
    kinds = parts.count
    single = parts.count == 1 && parts[0].count == 1
    account = Self.joined(Self.rooms.filter { asked[$0.room] != nil }.map(\.held))

    let unasked = Self.rooms.compactMap { joining[$0.room] }.flatMap(Self.parts(of:)).filter { $0.count > 0 }.map(\.said)
    joins = unasked.isEmpty ? nil : String(localized: "Either way, \(Self.joined(unasked)) will join your account.",
                                           comment: "Under the sign-in question, the work it does not ask about: Either way, 1 routine will join your account.")
  }

  // A room's work in the words the question counts it by.
  static func parts(of work: SignedOutWork) -> [(count: Int, said: String)] {
    let held = named.compactMap { type, counted in work.counts[type].flatMap { $0 > 0 ? (count: $0, said: counted($0)) : nil } }
    let changes = work.counts.filter { $0.key != JournalState.type }.values.reduce(work.deleted, +)
    let unnamed = held.isEmpty && (changes > 0 || work.unsaved == 0)
      ? [(count: changes, said: String(localized: "\(changes) changes", locale: .app))] : []
    let unsaved = work.unsaved > 0 ? [(count: work.unsaved, said: String(localized: "\(work.unsaved) unsaved changes", locale: .app))] : []
    return held + unnamed + unsaved
  }

  var title: String { String(localized: "Add to your account?") }
  var message: String { said(question) }
  var question: String {
    single
      ? String(localized: "This phone has \(phrase) from before you signed in. Your account already has \(account). Add it, or discard it from this phone.",
               comment: "The sign-in question about one thing: 1 routine; training")
      : String(localized: "This phone has \(phrase) from before you signed in. Your account already has \(account). Add them, or discard them from this phone.",
               comment: "The sign-in question about several things: 2 routines and 1 journal page; training and journal pages")
  }
  var discardTitle: String {
    kinds < 3 ? String(localized: "Discard \(phrase)?", comment: "Discard 1 routine and 1 journal page?") : String(localized: "Discard all of it?")
  }
  var discardMessage: String { said(discarded) }
  var discarded: String {
    if kinds >= 3 { return String(localized: "\(phrase) are deleted from this phone. You can’t undo this.", comment: "2 workouts, 1 routine and 3 journal pages are deleted…") }
    return single ? String(localized: "It is deleted from this phone. You can’t undo this.") : String(localized: "They are deleted from this phone. You can’t undo this.")
  }

  // A question with what joins either way in a paragraph of its own under it.
  func said(_ question: String) -> String { [question, joins].compactMap { $0 }.joined(separator: "\n\n") }

  // *a*, *a and b*, *a, b and c*.
  static func joined(_ parts: [String]) -> String {
    guard let last = parts.last, parts.count > 1 else { return parts.first ?? "" }
    let head = parts.dropLast().dropFirst().reduce(parts[0]) { list, next in
      String(localized: "\(list), \(next)", comment: "Joins a list's items before its last: 2 workouts, 1 routine")
    }
    return String(localized: "\(head) and \(last)", comment: "Joins a list's last item: 2 workouts and 1 routine")
  }
}
