import Foundation
import CryptoKit

// What this phone keeps of a conversation beside the engine's records: the composer's draft, the drafts a signed-out start
// left, the signed-out onboarding answers of earlier versions, and the owner-wide setup marks. The conversation's messages
// are engine records (Coach §9.1), found by `conversation`, the engine thread the room is on. A draft names its photo;
// `CoachArchives` keeps the photo itself.
nonisolated struct CoachSaved: Codable, Equatable {
  var adoptedSources: [String]?
  var rejectedDrafts: [String]?
  var phoneDrafts: [CoachPhoneDraft]?
  var onboarding: [CoachOnboardingRecord]?
  var acceptedFirstMessage: Bool?
  var setupChoice: CoachSetupChoice?
  // The archive's key: the engine thread once a turn opened one, a local id before.
  var threadId = UUID().uuidString
  var conversation: String?
  var text = ""
  var photo: CoachAttachment?
  // Owner-wide setup and decision marks; each conversation keeps its own draft and onboarding answers.
  var carried: CoachSaved {
    var next = CoachSaved()
    next.acceptedFirstMessage = acceptedFirstMessage; next.adoptedSources = adoptedSources
    next.rejectedDrafts = rejectedDrafts; next.setupChoice = setupChoice
    return next
  }
  // It holds a message typed and not sent, in the field or set aside.
  var isUnsent: Bool { !text.isEmpty || photo != nil || !(phoneDrafts ?? []).isEmpty }
  var hasContent: Bool { isUnsent || conversation != nil || !(onboarding ?? []).isEmpty }
}

nonisolated struct CoachPhoneDraft: Codable, Equatable {
  let text: String
  let photo: CoachAttachment?
  var setupChoice: CoachSetupChoice?
}

// A question handed to Coach from elsewhere in the room, for the account it was asked under, or the seat signed out.
nonisolated struct CoachHandoff: Identifiable, Equatable {
  var id = UUID()
  let account: String?
  let question: String
  var send = false
}

nonisolated struct CoachArchive: Codable {
  struct Entry: Codable, Identifiable, Equatable {
    var saved: CoachSaved
    var updatedAt: Int64
    var id: String { saved.threadId }
    var headline: String {
      let text = saved.onboarding?.first?.request.question ?? saved.text
      return text.isEmpty ? String(localized: "Photo conversation") : String(text.prefix(160))
    }
    // Where a conversation held on this phone alone stands: an answer cut short, a draft, or what its signed-out answers created.
    enum Stance: Equatable { case interrupted, draft, created(routines: Int), conversation }
    var stance: Stance {
      if let record = saved.onboarding?.last, !record.finished { return .interrupted }
      if !saved.text.isEmpty || saved.photo != nil { return .draft }
      let routines = (saved.onboarding ?? []).flatMap(\.results).filter { $0.kind == "routine-created" }.count
      return routines > 0 ? .created(routines: routines) : .conversation
    }
    // What the row says of it.
    var state: String {
      switch stance {
      case .interrupted: String(localized: "Interrupted")
      case .draft: String(localized: "Draft")
      case .created(let routines): String(localized: "Created \(routines) routines", locale: .app)
      case .conversation: String(localized: "Conversation")
      }
    }
  }
  enum CodingKeys: String, CodingKey { case version, shared, entries }
  var version = 1
  // The entry on screen, or none: `select` is the one way to set it, and it is kept in a file of its own.
  private(set) var selected: String?
  var shared = CoachSaved()
  var entries: [Entry] = []

  // The photos its drafts name, in the field or set aside.
  var photos: Set<String> {
    Set(entries.flatMap { entry in [entry.saved.photo] + (entry.saved.phoneDrafts ?? []).map(\.photo) }.compactMap { $0?.id })
  }
  var unsent: Int { entries.count { $0.saved.isUnsent } }

  mutating func select(_ id: String?) { selected = entries.contains { $0.id == id } ? id : nil }
  // An entry whose content stands as it was stays as it is, its date with it: the owner's marks are read from `shared`.
  mutating func put(_ saved: CoachSaved, select: Bool, at: Int64) {
    if saved.acceptedFirstMessage == true { shared.acceptedFirstMessage = true }
    shared.adoptedSources = Self.union(shared.adoptedSources, saved.adoptedSources)
    shared.rejectedDrafts = Self.union(shared.rejectedDrafts, saved.rejectedDrafts)
    shared.setupChoice = saved.setupChoice ?? shared.setupChoice

    var previous = entries.first { $0.id == saved.threadId }?.saved
    previous?.acceptedFirstMessage = saved.acceptedFirstMessage
    previous?.adoptedSources = saved.adoptedSources
    previous?.rejectedDrafts = saved.rejectedDrafts
    if previous != saved {
      entries.removeAll { $0.id == saved.threadId }
      if saved.hasContent { entries.append(Entry(saved: saved, updatedAt: at)) }
      sort()
    }
    if select { self.select(saved.threadId) }
  }
  // A conversation as it stands now, the one on screen.
  mutating func keep(_ saved: CoachSaved) { put(saved, select: true, at: Int64(Date().timeIntervalSince1970 * 1000)) }
  mutating func remove(_ id: String) {
    entries.removeAll { $0.id == id }
    if selected == id { select(nil) }
  }
  // History's door: the conversation holds an entry and is selected, and takes the engine's id where the engine holds it.
  // Reading one changes nothing of this phone's, so an entry new here carries no date of its own, and History goes by what
  // was said in it.
  mutating func open(_ id: String, heldByEngine: Bool) -> CoachSaved {
    var opened = conversation(id)
    opened.threadId = id
    if heldByEngine { opened.conversation = id }
    put(opened, select: true, at: 0)
    return opened
  }
  // The conversations and marks of another owner, once.
  mutating func adopt(_ other: CoachArchive, from source: String) {
    guard shared.adoptedSources?.contains(source) != true else { return }
    let held = Set(entries.map(\.id))
    entries += other.entries.filter { !held.contains($0.id) }
    sort()
    if other.shared.acceptedFirstMessage == true { shared.acceptedFirstMessage = true }
    shared.rejectedDrafts = Self.union(shared.rejectedDrafts, other.shared.rejectedDrafts)
    shared.adoptedSources = Self.union(shared.adoptedSources, [source])
    shared.setupChoice = shared.setupChoice ?? other.shared.setupChoice
    if selected == nil { select(other.selected) }
  }
  private mutating func sort() {
    entries.sort { $0.updatedAt == $1.updatedAt ? $0.id > $1.id : $0.updatedAt > $1.updatedAt }
  }
  // Both sets of marks, as they were held where the other brings nothing new.
  static func union(_ held: [String]?, _ other: [String]?) -> [String]? {
    let brought = Set(other ?? []).subtracting(held ?? [])
    return brought.isEmpty ? held : (brought + (held ?? [])).sorted()
  }
  func conversation(_ id: String? = nil) -> CoachSaved {
    guard var saved = entries.first(where: { $0.id == (id ?? selected) })?.saved else { return shared.carried }
    saved.acceptedFirstMessage = saved.acceptedFirstMessage == true || shared.acceptedFirstMessage == true
    saved.adoptedSources = shared.adoptedSources
    saved.rejectedDrafts = Self.union(saved.rejectedDrafts, shared.rejectedDrafts)
    return saved
  }
}

// The archives of this phone's seats. Each is read once and held from then on, and every read and write of one goes through
// here, so what the room, History, sign-in's move and a deletion see is one and the same. An owner's words are one file, the
// conversation on screen another, and each photo a draft names a third, under its id: so a letter writes the words alone, and
// moving between conversations the second alone. A photo is written before the words name it and removed after they stop.
final class CoachArchives {
  let directory: URL
  private var held: [String: CoachArchive] = [:]
  init(directory: URL = URL.applicationSupportDirectory.appending(path: "GymCoach", directoryHint: .isDirectory)) { self.directory = directory }

  private func path(_ account: String) -> URL {
    directory.appending(path: SHA256.hash(data: Data(account.utf8)).map { String(format: "%02x", $0) }.joined())
  }
  func words(_ account: String) -> URL { path(account).appendingPathExtension("json") }
  func selection(_ account: String) -> URL { path(account).appendingPathExtension("selected") }
  func photos(_ account: String) -> URL { path(account).appendingPathExtension("photos") }
  func photoFile(_ id: String, _ account: String) -> URL { photos(account).appending(path: id) }

  // An archive that cannot be read is not held, so the next ask reads it again.
  func archive(_ account: String) throws -> CoachArchive {
    if let archive = held[account] { return archive }

    let archive = try stored(account)
    held[account] = archive
    clearPhotos(account, except: archive.photos)
    return archive
  }
  func read(_ account: String) throws -> CoachSaved { try archive(account).conversation() }
  // The photo a draft names, none where its file is gone.
  func photo(_ id: String, account: String) throws -> Data? {
    let file = photoFile(id, account)
    return FileManager.default.fileExists(atPath: file.path) ? try Data(contentsOf: file) : nil
  }

  // One act over the archive, with the photos it brings: changed in place and each file written once, the words last. An act
  // this phone refuses part of leaves the archive as it was.
  @discardableResult func change<Value>(_ account: String, bringing photos: [String: Data] = [:],
                                        _ act: (inout CoachArchive) throws -> Value) throws -> Value {
    let before = try archive(account)
    var next = before
    let value = try act(&next)

    let brought = photos.filter { next.photos.subtracting(before.photos).contains($0.key) }
    do {
      for (id, data) in brought { try write(data, to: photoFile(id, account)) }
      if next.selected != before.selected { try select(next.selected, account: account) }
      if next.entries != before.entries || next.shared != before.shared { try write(JSONEncoder().encode(next), to: words(account)) }
    } catch {
      try? select(before.selected, account: account)
      clearPhotos(account, except: before.photos)
      throw error
    }

    held[account] = next
    if next.photos != before.photos { clearPhotos(account, except: next.photos) }
    return value
  }
  // A conversation kept as it stands now and selected, with the photo its draft was just given, in place of the entry it was
  // kept under before.
  func write(_ saved: CoachSaved, photo: Data? = nil, account: String, replacing previous: String? = nil) throws {
    let brought = saved.photo.flatMap { attachment in photo.map { [attachment.id: $0] } } ?? [:]
    try change(account, bringing: brought) { archive in
      if let previous, previous != saved.threadId { archive.remove(previous) }
      archive.keep(saved)
    }
  }
  // The photos are copied before the account's words name them, and the source goes last, so a move cut short is made again whole.
  func adopt(from source: String, account: String, discard: Bool) throws {
    if !discard, FileManager.default.fileExists(atPath: words(source).path) {
      let local = try archive(source)
      let photos = try local.photos.reduce(into: [String: Data]()) { $0[$1] = try photo($1, account: source) }
      try change(account, bringing: photos) { $0.adopt(local, from: source) }
    }
    try delete(source)
  }
  func delete(_ account: String) throws {
    held[account] = nil
    try remove(words(account))
    try remove(selection(account))
    try remove(photos(account))
  }

  private func stored(_ account: String) throws -> CoachArchive {
    guard FileManager.default.fileExists(atPath: words(account).path) else { return CoachArchive() }
    let data = try Data(contentsOf: words(account))
    let object = try JSONSerialization.jsonObject(with: data) as? [String: Any]
    guard object?["version"] != nil else {
      var archive = CoachArchive()
      archive.put(try JSONDecoder().decode(CoachSaved.self, from: data), select: true, at: 0)
      try select(archive.selected, account: account)
      try write(JSONEncoder().encode(archive), to: words(account))
      return archive
    }

    // A selection naming no conversation of the archive reads as nothing selected.
    var archive = try JSONDecoder().decode(CoachArchive.self, from: data)
    guard archive.version == 1, Set(archive.entries.map(\.id)).count == archive.entries.count else { throw CocoaError(.fileReadCorruptFile) }
    archive.select(try? String(contentsOf: selection(account), encoding: .utf8))
    return archive
  }
  private func select(_ id: String?, account: String) throws {
    if let id { try write(Data(id.utf8), to: selection(account)) } else { try remove(selection(account)) }
  }
  // The photos no draft names go. One that stays behind goes at the next read.
  private func clearPhotos(_ account: String, except named: Set<String>) {
    let files = (try? FileManager.default.contentsOfDirectory(at: photos(account), includingPropertiesForKeys: nil)) ?? []
    for file in files where !named.contains(file.lastPathComponent) { try? remove(file) }
  }
  private func write(_ data: Data, to file: URL) throws {
    var folder = file.deletingLastPathComponent(), written = file, excluded = URLResourceValues()
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    excluded.isExcludedFromBackup = true
    try folder.setResourceValues(excluded)
    try data.write(to: written, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    try written.setResourceValues(excluded)
  }
  private func remove(_ file: URL) throws {
    if FileManager.default.fileExists(atPath: file.path) { try FileManager.default.removeItem(at: file) }
  }
}

// The signed-out conversations' move to the account the person signs in to: owed from the sign-in on, across launches, and
// made by `GymBinding` as the gym's seat becomes that account's.
struct CoachAdoption {
  static let source = "coachAdoptionSource", account = "coachAdoptionAccount", discard = "coachAdoptionDiscard"
  let phone: UserDefaults
  let archives: CoachArchives

  func owe(from source: String, to account: String) {
    phone.set(source, forKey: Self.source)
    phone.set(account, forKey: Self.account)
    phone.set(false, forKey: Self.discard)
  }
  // How many conversations wait to move.
  func owed() throws -> Int {
    guard let source = phone.string(forKey: Self.source) else { return 0 }
    return try archives.archive(source).entries.count
  }
  // The person's answer, kept before the seat changes, so the move follows it whenever it is made.
  func answer(discard: Bool) { phone.set(discard, forKey: Self.discard) }
  // The move, once the gym is the account's. A gym still signed out took no answer, so a Discard given before is given up: it
  // never reaches what the person says to Coach after it.
  func settle(for account: String?) throws {
    guard let source = phone.string(forKey: Self.source) else { return }
    guard let account else { answer(discard: false); return }
    guard phone.string(forKey: Self.account) == account else { return }
    try archives.adopt(from: source, account: account, discard: phone.bool(forKey: Self.discard))
    forget()
  }
  func forget() { for key in [Self.source, Self.account, Self.discard] { phone.removeObject(forKey: key) } }
}
