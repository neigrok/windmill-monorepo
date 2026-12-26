import DomainKit
import DomainKitTesting
import Foundation
import GymDomain
import Observation
import SyncCore
import SyncSchema
import Synchronization
import Testing
import UIKit
@testable import Windmill

extension CoachTests {
  // What the next launch reads of an owner, from this phone's files alone.
  func stored(_ cache: CoachArchives, _ account: String) throws -> CoachArchive {
    try CoachArchives(directory: cache.directory).archive(account)
  }
  // The photos this phone keeps for an owner.
  func photoFiles(_ cache: CoachArchives, _ account: String) -> [String] {
    ((try? FileManager.default.contentsOfDirectory(atPath: cache.photos(account).path)) ?? []).sorted()
  }
  // A photo the composer takes, drawn in one colour.
  func chosenPhoto(_ colour: UIColor = .red) throws -> Data {
    let format = UIGraphicsImageRendererFormat(); format.scale = 1
    return try #require(UIGraphicsImageRenderer(size: CGSize(width: 40, height: 30), format: format).image { context in
      colour.setFill(); context.fill(CGRect(x: 0, y: 0, width: 40, height: 30))
    }.jpegData(compressionQuality: 1))
  }

  // An archive written before conversations were engine records still reads: its draft and setup marks stand, and the
  // request, thread and generation it carried are gone with the REST Coach.
  @Test func archiveMigrationKeepsLegacyConversationAndSetupWithoutEmptyRows() throws {
    let cache = store()
    defer { try? FileManager.default.removeItem(at: cache.directory) }
    var saved = CoachSaved()
    saved.threadId = "legacy"; saved.text = "An unsent question"
    saved.acceptedFirstMessage = true; saved.setupChoice = .describe
    saved.rejectedDrafts = ["declined"]
    try FileManager.default.createDirectory(at: cache.directory, withIntermediateDirectories: true)
    var legacy = try JSONSerialization.jsonObject(with: JSONEncoder().encode(saved)) as? [String: Any] ?? [:]
    legacy["request"] = ["thread": "legacy", "question": "An unsent question", "requestId": "r", "attachmentIds": []]
    legacy["thread"] = ["id": "legacy", "turns": [["position": 1, "from": "lifter", "text": "Old"]]]
    legacy["exchanges"] = []
    try JSONSerialization.data(withJSONObject: legacy).write(to: cache.words("owner"))
    let archive = try cache.archive("owner")
    #expect(archive.version == 1 && archive.selected == "legacy")
    #expect(archive.entries.map(\.id) == ["legacy"])
    let migrated = try #require(archive.entries.first?.saved)
    let encoder = JSONEncoder(); encoder.outputFormatting = [.sortedKeys]
    #expect(try encoder.encode(migrated) == encoder.encode(saved))
    #expect(migrated.conversation == nil)
    #expect(try stored(cache, "owner").entries == archive.entries && stored(cache, "owner").selected == "legacy")
    #expect(try cache.words("owner").resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup == true)
    try cache.write(saved.carried, account: "owner")
    #expect(try cache.archive("owner").entries.map(\.id) == ["legacy"])
    #expect(try cache.read("owner").acceptedFirstMessage == true)
  }

  // A fresh canvas keeps the conversation it leaves in the archive, with its draft, and never writes an empty row.
  @Test func freshEntriesKeepDraftsInHistoryWithoutEmptyRows() async throws {
    let (gym, _, _) = try await authed(.stalled), cache = gym.coachArchives
    defer { try? FileManager.default.removeItem(at: cache.directory) }
    let coach = CoachConversation(gym: gym)
    coach.activate()
    #expect(coach.fresh(door: "tab")); #expect(coach.fresh(door: "tab"))
    let owner = try #require(coach.owner)
    #expect(try cache.archive(owner).entries.isEmpty)
    coach.edit("My first draft")
    let first = coach.saved.threadId
    #expect(coach.fresh(door: "tab"))
    #expect(coach.saved.text.isEmpty && coach.saved.threadId != first)
    #expect(try cache.archive(owner).entries.map { [$0.id, $0.state, $0.headline] } == [[first, "Draft", "My first draft"]])
    #expect(coach.open(first) && coach.saved.text == "My first draft")
    #expect(coach.delete(first) && coach.saved.text == "My first draft" && coach.saved.threadId != first)
    #expect(try cache.archive(owner).entries.map(\.id) == [coach.saved.threadId])
  }

  // Sign-in's move takes the photos of the signed-out drafts along, in the field or set aside, and leaves nothing behind.
  @Test func adoptionKeepsSeparateConversationsThenDeleteClearsTheWholeOwner() throws {
    let cache = store()
    defer { try? FileManager.default.removeItem(at: cache.directory) }
    var first = CoachSaved(); first.threadId = "first"; first.text = "First draft"
    first.rejectedDrafts = ["rejected"]
    first.onboarding = [CoachOnboardingRecord(request: CoachOnboardingIn(requestId: "original-request", mode: "conversation", text: "First question"))]
    var second = CoachSaved(); second.threadId = "second"; second.text = "Second draft"
    second.photo = CoachAttachment(id: "photo", mediaType: "image/png", width: 1, height: 1, bytes: 1)
    var third = second; third.photo = CoachAttachment(id: "photo-set-aside", mediaType: "image/png", width: 1, height: 1, bytes: 1)
    third.threadId = "third"
    try cache.write(third, photo: Data([7]), account: "anonymous:phone")
    third.phoneDrafts = [CoachPhoneDraft(text: "Set aside", photo: third.photo)]; third.photo = nil
    try cache.write(third, account: "anonymous:phone")
    try cache.write(first, account: "anonymous:phone"); try cache.write(second, photo: Data([9]), account: "anonymous:phone")
    var existing = CoachSaved(); existing.threadId = "account-draft"; existing.text = "Account draft"
    try cache.write(existing, account: "account")
    try cache.adopt(from: "anonymous:phone", account: "account", discard: false)
    let archive = try cache.archive("account")
    #expect(Set(archive.entries.map(\.id)) == ["first", "second", "third", "account-draft"])
    #expect(archive.selected == "account-draft")
    #expect(archive.conversation("first").onboarding?.first?.id == "original-request")
    #expect(try cache.photo("photo", account: "account") == Data([9]) && cache.photo("photo-set-aside", account: "account") == Data([7]))
    #expect(archive.conversation("account-draft").rejectedDrafts == ["rejected"])
    #expect(try stored(cache, "account").entries == archive.entries)
    #expect(!FileManager.default.fileExists(atPath: cache.words("anonymous:phone").path))
    #expect(!FileManager.default.fileExists(atPath: cache.photos("anonymous:phone").path))
    try cache.write(second, photo: Data([9]), account: "anonymous:discard")
    try cache.adopt(from: "anonymous:discard", account: "other-account", discard: true)
    #expect(try cache.archive("other-account").entries.isEmpty)
    #expect(photoFiles(cache, "other-account").isEmpty && !FileManager.default.fileExists(atPath: cache.photos("anonymous:discard").path))
    try cache.delete("account")
    #expect(try FileManager.default.contentsOfDirectory(atPath: cache.directory.path).isEmpty)
  }

  // A move cut short is made again whole: the account's words refused, the signed-out draft and its photo stay where they
  // were; the source left behind after the move, the account's draft stays as it is by now.
  @Test func aMoveCutShortIsMadeAgainWhole() throws {
    let cache = store(), files = FileManager.default
    defer { try? files.removeItem(at: cache.directory) }
    var draft = CoachSaved(); draft.threadId = "draft"; draft.text = "What is this machine?"
    draft.photo = CoachAttachment(id: "photo", mediaType: "image/png", width: 1, height: 1, bytes: 1)
    try cache.write(draft, photo: Data([9]), account: "anonymous:phone")
    let signedOut = files.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? files.removeItem(at: signedOut) }
    try files.copyItem(at: cache.directory, to: signedOut)

    #expect(try cache.archive("account").entries.isEmpty)
    try files.createDirectory(at: cache.words("account"), withIntermediateDirectories: true)
    #expect(throws: (any Error).self) { try cache.adopt(from: "anonymous:phone", account: "account", discard: false) }
    #expect(try stored(cache, "anonymous:phone").entries.map(\.saved) == [draft] && cache.photo("photo", account: "anonymous:phone") == Data([9]))
    #expect(photoFiles(cache, "account").isEmpty)

    try files.removeItem(at: cache.words("account"))
    try cache.adopt(from: "anonymous:phone", account: "account", discard: false)
    draft.text = "What is this machine for?"
    try cache.write(draft, account: "account")

    for file in try files.contentsOfDirectory(atPath: signedOut.path) {
      try files.copyItem(at: signedOut.appending(path: file), to: cache.directory.appending(path: file))
    }
    let next = CoachArchives(directory: cache.directory)
    try next.adopt(from: "anonymous:phone", account: "account", discard: false)
    #expect(try stored(cache, "account").entries.map(\.saved.text) == ["What is this machine for?"])
    #expect(try next.photo("photo", account: "account") == Data([9]) && !files.fileExists(atPath: cache.photos("anonymous:phone").path))
  }

  // Each letter is on this phone when the field has it, and the photo beside it from when it is chosen until it goes: what the
  // next launch reads after any of them is what stood in the field.
  @Test func everyLetterAndItsPhotoAreOnThePhoneAtOnce() async throws {
    let (gym, _, _) = try await authed(.stalled), cache = gym.coachArchives
    defer { try? FileManager.default.removeItem(at: cache.directory) }
    let coach = CoachConversation(gym: gym)
    coach.activate()
    let owner = try #require(coach.owner)

    for typed in ["W", "Wh", "Wha", "Wh"] {
      coach.edit(typed)
      #expect(try stored(cache, owner).conversation().text == typed)
    }
    try coach.addPhoto(chosenPhoto())
    let chosen = try #require(coach.photo), first = try #require(coach.saved.photo)
    #expect(first.bytes == chosen.count && photoFiles(cache, owner) == [first.id])

    let next = CoachConversation(gym: relaunched(gym))
    next.activate()
    #expect(next.saved.text == "Wh" && next.saved.photo == first && next.photo == chosen)

    try coach.addPhoto(chosenPhoto(.blue))
    #expect(coach.saved.photo != first && coach.photo != chosen)
    #expect(photoFiles(cache, owner) == [try #require(coach.saved.photo).id])

    coach.removePhoto()
    #expect(coach.photo == nil && photoFiles(cache, owner).isEmpty)
    #expect(try stored(cache, owner).conversation().text == "Wh")
  }

  // A letter redraws the field and Send alone: nothing the conversation above them, its notice or its photo is drawn from
  // changes with it, until the question runs past its bound and the notice says so.
  @Test func aLetterChangesNothingTheConversationIsDrawnFrom() async throws {
    let (gym, _, _) = try await authed(.stalled)
    defer { try? FileManager.default.removeItem(at: gym.coachArchives.directory) }
    let turn = try #require(committed(try gym.runner.run(OpenTurn(question: "How heavy should I squat?"))))
    let coach = CoachConversation(gym: gym), tab = CoachTab(gym: gym, coach: coach)
    coach.activate()
    #expect(coach.open(turn.thread.description))
    try await settle { coach.messages.count == 2 }

    var redrawn: [String] = []
    for typed in ["A", "And", "And deadlifts?", String(repeating: "a", count: coach.textLimit + 1), String(repeating: "a", count: coach.textLimit + 2), "And deadlifts?"] {
      let changed = Mutex(false)
      withObservationTracking {
        _ = GymCoachThread(coach: coach, reader: TranscriptReader(), greets: tab.greets, notice: tab.notice, read: { _ in }, notes: {}, signIn: {}, recover: { _ in }).body
        _ = (coach.attachment, coach.photo, coach.threadId)
      } onChange: { changed.withLock { $0 = true } }
      coach.edit(typed)
      if changed.withLock({ $0 }) { redrawn.append("\(typed.count) letters") }
    }
    #expect(redrawn == ["\(coach.textLimit + 1) letters", "\(coach.textLimit + 2) letters", "14 letters"])
    #expect(coach.words == "And deadlifts?" && coach.saved.text == "And deadlifts?")
  }

  // The conversation on screen asks the engine for its own words alone. What was said in the others is asked for as History
  // opens, and it lists nothing until it can say the day of each.
  @Test func openingAConversationAsksForNoOthersWordsAndHistoryListsOnceItHasThem() async throws {
    let (gym, _, _) = try await authed(.stalled)
    defer { try? FileManager.default.removeItem(at: gym.coachArchives.directory) }
    let now = gym.dates.moment.now.ms, hour: Int64 = 3_600_000
    for (index, title) in ["Is my bench stalling?", "How heavy should I squat?", "Do I need a rest week?"].enumerated() {
      let seed = SeedConversation(id: ID(RecordID("conversation-\(index)")), title: title, at: Instant(ms: now - Int64(index + 1) * hour), calls: [],
                                  state: index == 1 ? .stopped : .completed)
      #expect(try gym.runner.run(seed).refusal == nil)
    }
    let coach = CoachConversation(gym: gym)
    coach.activate()
    #expect(coach.open("conversation-2"))
    try await settle { !coach.isReading }
    #expect(coach.messages.map(\.text) == ["Do I need a rest week?", "Here is what I found."])

    // The engine answers a view it already holds as it stands, so one asked for before would not begin here.
    let engine = try #require(gym.runtime?.gymEngine)
    #expect(try engine.records(Gym.scope, Gym.Types.message, .drawn).state == .loading)
    #expect(try engine.records(Gym.scope, Gym.Types.thread, .drawn).state == .loading)

    let history = CoachHistoryRead(gym: gym)
    #expect(history.answer == .reading)
    let listed = try await listed(history).map { conversations in
      CoachHistoryScreen(gym: gym, coach: coach).rows(conversations).map { [$0.title, $0.meta ?? ""] }
    }
    #expect(listed == [["Is my bench stalling?", ""], ["How heavy should I squat?", "Stopped"], ["Do I need a rest week?", ""]])
  }

  // A store that cannot be read is said on the page, never as no conversations, and the list comes once it can be read.
  @Test func aHistoryThatCannotBeReadSaysSoUntilItCan() async throws {
    let fault = GymStoreFault(), runtime = try GymModelTests().runtime(failing: fault)
    let gym = GymModel(runner: runtime.gymRunner, aiServices: .answered(on: []), runtime: runtime, coachArchives: store())
    defer { fault.point.withLock { $0 = nil }; gym.stop(); try? FileManager.default.removeItem(at: gym.coachArchives.directory) }
    let seed = SeedConversation(id: ID("conversation"), title: "Is my bench stalling?", at: gym.dates.moment.now, calls: [])
    #expect(try gym.runner.run(seed).refusal == nil)

    fault.point.withLock { $0 = .read }
    let history = CoachHistoryRead(gym: gym), screen = CoachHistoryScreen(gym: gym, coach: CoachConversation(gym: gym))
    try await settle { history.answer != .reading }
    #expect(history.answer == .unreadable)
    #expect(screen.message(beside: history.answer) == "Gym could not be read from this phone. Try again.")

    fault.point.withLock { $0 = nil }
    try await settle { history.answer != .unreadable }
    #expect(try await listed(history)?.map(\.thread.title) == ["Is my bench stalling?"])
    #expect(screen.message(beside: history.answer) == nil)
  }

  // What History lists once it is read, none where it cannot be.
  func listed(_ history: CoachHistoryRead) async throws -> [CoachHistoryRead.Conversation]? {
    try await settle { history.answer != .reading }
    guard case .read(let conversations) = history.answer else { return nil }
    return conversations
  }

  // A write this phone refuses loses nothing it holds: the words stay in the field and it says so, the photo it kept stays
  // the draft's, and the one it could not keep is not shown as kept.
  @Test func aRefusedWriteKeepsTheWordsInTheFieldAndThePhotoItHad() async throws {
    let (gym, _, _) = try await authed(.stalled), cache = gym.coachArchives
    defer { try? FileManager.default.removeItem(at: cache.directory) }
    let coach = CoachConversation(gym: gym)
    coach.activate()
    let owner = try #require(coach.owner)
    coach.edit("What is this")
    try coach.addPhoto(chosenPhoto())
    let kept = try #require(coach.saved.photo), photo = try #require(coach.photo), words = try Data(contentsOf: cache.words(owner))

    try FileManager.default.removeItem(at: cache.words(owner))
    try FileManager.default.createDirectory(at: cache.words(owner), withIntermediateDirectories: true)
    try coach.addPhoto(chosenPhoto(.blue))
    #expect(coach.saved.photo == kept && coach.photo == photo && coach.error == "Your draft couldn’t be saved. Try again.")
    coach.edit("What is this machine?")
    #expect(coach.saved.text == "What is this machine?" && coach.error == "Your draft couldn’t be saved. Try again.")
    coach.removePhoto()
    #expect(coach.saved.photo == kept && photoFiles(cache, owner) == [kept.id])

    try FileManager.default.removeItem(at: cache.words(owner))
    try words.write(to: cache.words(owner))
    let next = CoachConversation(gym: relaunched(gym))
    next.activate()
    #expect(next.saved.text == "What is this" && next.photo == photo)

    coach.edit("What is this machine for?")
    #expect(try stored(cache, owner).conversation().text == "What is this machine for?" && photoFiles(cache, owner) == [kept.id])
  }

  // An archive an earlier version wrote kept its photos among the words. Its words stand, its photos are not taken over: a
  // draft's is drawn as unavailable and holds the question back until it is removed, and the next letter writes words alone.
  @Test func anEarlierArchivesWordsStandAndItsPhotoIsUnavailable() async throws {
    let (gym, _, _) = try await authed(.stalled), cache = gym.coachArchives
    defer { try? FileManager.default.removeItem(at: cache.directory) }
    let owner = try #require(gym.account)
    let bytes = Data(#"{"version":1,"shared":{"threadId":"shared-id","text":""},"entries":[{"updatedAt":200,"saved":{"threadId":"local-draft","text":"What is this machine?","photo":{"id":"photo","mediaType":"image/png","width":4,"height":3,"bytes":3},"photoData":"AQID","phoneDrafts":[{"text":"Set aside","photo":{"id":"photo-set-aside","mediaType":"image/png","width":4,"height":3,"bytes":3},"photoData":"AQID"}],"onboarding":[{"request":{"requestId":"r1","mode":"conversation","text":"My program","image":{"mimeType":"image/png","data":"AQID"}},"photo":{"id":"photo-sent","mediaType":"image/png","width":4,"height":3,"bytes":3},"results":[],"stopped":false}]}}]}"#.utf8)
    try FileManager.default.createDirectory(at: cache.directory, withIntermediateDirectories: true)
    try bytes.write(to: cache.words(owner))
    try Data("local-draft".utf8).write(to: cache.selection(owner))

    let coach = CoachConversation(gym: gym)
    coach.activate()
    #expect(coach.draftReadable && coach.saved.text == "What is this machine?" && coach.saved.photo?.id == "photo" && coach.photo == nil)
    #expect(coach.saved.phoneDrafts?.map(\.text) == ["Set aside"] && coach.saved.onboarding?.map(\.request.question) == ["My program"])

    coach.send(from: .tab)
    #expect(!coach.asking && coach.saved.text == "What is this machine?" && coach.error == "That photo is unavailable. Remove it and choose it again.")
    coach.removePhoto()
    #expect(coach.saved.photo == nil && coach.saved.text == "What is this machine?")
    #expect(try !String(decoding: Data(contentsOf: cache.words(owner)), as: UTF8.self).contains("AQID"))
  }

  // The archive has one holder: two conversations of a seat each keep their letter, and after the seat's archive is deleted a
  // letter brings back nothing it held.
  @Test func twoConversationsOfASeatKeepBothTheirLettersAndADeletionStands() async throws {
    let (gym, _, _) = try await authed(.stalled), cache = gym.coachArchives
    defer { try? FileManager.default.removeItem(at: cache.directory) }
    let tab = CoachConversation(gym: gym), workout = CoachConversation(gym: gym)
    tab.activate(); workout.activate()
    let owner = try #require(tab.owner)

    tab.edit("Plan my week"); workout.edit("Swap this movement")
    try workout.addPhoto(chosenPhoto())
    tab.edit("Plan my week around Friday")
    #expect(try Set(stored(cache, owner).entries.map(\.saved.text)) == ["Plan my week around Friday", "Swap this movement"])
    #expect(photoFiles(cache, owner) == [try #require(workout.saved.photo).id])

    try cache.delete(owner)
    #expect(try FileManager.default.contentsOfDirectory(atPath: cache.directory.path).isEmpty)
    tab.edit("Plan my month")
    #expect(try stored(cache, owner).entries.map(\.saved.text) == ["Plan my month"] && photoFiles(cache, owner).isEmpty)
  }

  // A conversation deleted from History takes its draft's photo with it; the one on screen leaves its unsent draft in the
  // field, photo and all. A photo that stayed behind when the app ended between two writes goes at the next launch.
  @Test func aDeletedConversationLeavesNoPhotoAndAStrayOneGoesAtTheNextLaunch() async throws {
    let (gym, _, _) = try await authed(.stalled), cache = gym.coachArchives
    defer { try? FileManager.default.removeItem(at: cache.directory) }
    let coach = CoachConversation(gym: gym)
    coach.activate()
    let owner = try #require(coach.owner)
    try coach.addPhoto(chosenPhoto())
    let first = coach.saved.threadId
    #expect(coach.fresh(door: "tab"))
    try coach.addPhoto(chosenPhoto(.blue))
    let photo = try #require(coach.saved.photo), second = coach.saved.threadId
    #expect(photoFiles(cache, owner).count == 2)

    #expect(coach.delete(first) && photoFiles(cache, owner) == [photo.id])
    #expect(coach.delete(second) && coach.saved.threadId != second && coach.saved.photo == photo && coach.photo != nil)
    #expect(photoFiles(cache, owner) == [photo.id])

    try Data([1]).write(to: cache.photoFile("stray", owner))
    let next = CoachConversation(gym: relaunched(gym))
    next.activate()
    #expect(next.photo == coach.photo && photoFiles(cache, owner) == [photo.id])
  }

  @Test func unreadableArchiveBlocksComposingUntilReloaded() async throws {
    let (gym, _, _) = try await authed(.stalled), cache = gym.coachArchives
    defer { try? FileManager.default.removeItem(at: cache.directory) }
    let owner = try #require(gym.account)
    try FileManager.default.createDirectory(at: cache.directory, withIntermediateDirectories: true)
    try Data("corrupt".utf8).write(to: cache.words(owner))
    let coach = CoachConversation(gym: gym); coach.activate()
    #expect(!coach.draftReadable && !coach.canCompose && coach.error == CoachCopy.unreadableDraft)
    #expect(!coach.fresh(door: "tab") && !coach.open("anything"))
    try FileManager.default.removeItem(at: cache.words(owner)); coach.reloadDraft()
    #expect(coach.draftReadable && coach.canCompose && coach.error == nil)
  }

  // Another phone's conversation has nothing of this phone's beside it: opening it makes its entry, so the selection names
  // one, and New chat and every later read go on. Reading it gives the entry no date of its own.
  @Test func openingAnotherPhonesConversationSelectsAnEntryAndNewChatGoesOn() async throws {
    let (gym, _, _) = try await authed(.stalled), cache = gym.coachArchives
    defer { try? FileManager.default.removeItem(at: cache.directory) }
    let coach = CoachConversation(gym: gym)
    coach.activate()
    let owner = try #require(coach.owner)
    let turn = try #require(committed(try gym.runner.run(OpenTurn(question: "Started on the other phone"))))
    let id = turn.thread.description
    #expect(try cache.archive(owner).entries.isEmpty)

    #expect(coach.open(id))
    #expect(coach.saved.threadId == id && coach.saved.conversation == id && coach.saved.text.isEmpty && coach.error == nil)
    var archive = try cache.archive(owner)
    #expect(archive.selected == id)
    #expect(archive.entries.map { [$0.id, $0.saved.conversation ?? "none", $0.saved.text, String($0.updatedAt)] } == [[id, id, "", "0"]])

    let next = CoachConversation(gym: relaunched(gym))
    next.activate()
    #expect(next.draftReadable && next.error == nil && next.saved.conversation == id)

    #expect(coach.fresh(door: "history"))
    #expect(coach.saved.threadId != id && coach.saved.conversation == nil && coach.draftReadable && coach.error == nil)
    archive = try cache.archive(owner)
    #expect(archive.selected == nil)
    #expect(archive.entries.map { [$0.id, $0.saved.conversation ?? "none", $0.saved.text, String($0.updatedAt)] } == [[id, id, "", "0"]])

    coach.edit("The next question")
    archive = try cache.archive(owner)
    #expect(archive.selected == coach.saved.threadId)
    #expect(archive.entries.map(\.id) == [coach.saved.threadId, id])
  }

  // Every write leaves a new file in its place, so one that is still there was not written: going from one conversation to
  // another writes neither the words nor a photo, and a letter writes the words alone.
  @Test func goingBetweenConversationsWritesNothingAndALetterTheWordsAlone() async throws {
    let (gym, _, _) = try await authed(.stalled), cache = gym.coachArchives
    defer { try? FileManager.default.removeItem(at: cache.directory) }
    let owner = try #require(gym.account)
    let pictured = CoachSaved(threadId: "big-photo", text: "What is this machine?",
                              photo: CoachAttachment(id: "photo", mediaType: "image/png", width: 1, height: 1, bytes: 3))
    let plain = CoachSaved(threadId: "small-draft", text: "Plan my week")
    try cache.write(pictured, photo: Data([1, 2, 3]), account: owner)
    try cache.write(plain, account: owner)
    let written = { (file: URL) in try FileManager.default.attributesOfItem(atPath: file.path)[.systemFileNumber] as? Int }
    let words = try #require(try written(cache.words(owner))), photo = try #require(try written(cache.photoFile("photo", owner)))

    let coach = CoachConversation(gym: gym)
    coach.activate()
    var screens = [coach.saved.threadId]
    for id in ["big-photo", "small-draft", "big-photo"] {
      #expect(coach.open(id))
      screens.append("\(coach.saved.threadId) \(coach.photo?.count ?? 0)")
      #expect(try stored(cache, owner).selected == id)
    }
    #expect(screens == ["small-draft", "big-photo 3", "small-draft 0", "big-photo 3"])
    #expect(try written(cache.words(owner)) == words)

    coach.edit("What is this machine for?")
    #expect(try written(cache.words(owner)) != words && written(cache.photoFile("photo", owner)) == photo)
    #expect(coach.fresh(door: "workout") && coach.fresh(door: "tab"))
    #expect(try stored(cache, owner).selected == nil && !coach.hasConversation)

    coach.edit("The next question")
    #expect(try written(cache.photoFile("photo", owner)) == photo)
    #expect(try cache.photo("photo", account: owner) == Data([1, 2, 3]))
  }

  // Words the field took whose write failed are the archive's as soon as the conversation is left.
  @Test func wordsTheArchiveMissedAreKeptOnLeavingTheConversation() async throws {
    let (gym, _, _) = try await authed(.stalled), cache = gym.coachArchives
    defer { try? FileManager.default.removeItem(at: cache.directory) }
    let coach = CoachConversation(gym: gym)
    coach.activate()
    let owner = try #require(coach.owner)

    try FileManager.default.createDirectory(at: cache.words(owner), withIntermediateDirectories: true)
    coach.edit("A question the disk refused")
    #expect(coach.saved.text == "A question the disk refused" && coach.error == "Your draft couldn’t be saved. Try again.")
    #expect(!coach.fresh(door: "tab") && coach.saved.text == "A question the disk refused")

    try FileManager.default.removeItem(at: cache.words(owner))
    #expect(coach.fresh(door: "tab") && coach.saved.text.isEmpty)
    #expect(try cache.archive(owner).entries.map(\.headline) == ["A question the disk refused"])
  }

  // A conversation the engine holds nothing of and this phone keeps nothing of has no entry to select.
  @Test func openingAnIdNothingHoldsSelectsNothing() async throws {
    let (gym, _, _) = try await authed(.stalled), cache = gym.coachArchives
    defer { try? FileManager.default.removeItem(at: cache.directory) }
    let coach = CoachConversation(gym: gym)
    coach.activate()
    let owner = try #require(coach.owner)

    #expect(coach.open("nothing-holds-this"))

    let archive = try cache.archive(owner)
    #expect(archive.selected == nil && archive.entries.isEmpty)
    #expect(coach.saved.threadId == "nothing-holds-this" && coach.saved.conversation == nil)
  }

  @Test func theArchiveSelectsOnlyAnEntry() {
    var archive = CoachArchive(), saved = CoachSaved()
    saved.threadId = "kept"; saved.text = "A draft"
    archive.put(saved, select: false, at: 100)
    archive.select("no-such-entry")
    #expect(archive.selected == nil)
    archive.select("kept")
    #expect(archive.selected == "kept")
    archive.select("no-such-entry")
    #expect(archive.selected == nil)
  }

  // A selection naming no conversation of the archive reads as nothing selected, and a new chat beside it changes nothing the
  // archive keeps: its file stays byte for byte until a conversation changes, and that write keeps all it holds.
  @Test func aSelectionNamingNoEntryReadsAsNothingSelectedAndTheFileStandsUntilAConversationChanges() async throws {
    let (gym, _, _) = try await authed(.stalled), cache = gym.coachArchives
    defer { try? FileManager.default.removeItem(at: cache.directory) }
    let owner = try #require(gym.account)
    let bytes = Data(#"{"version":1,"shared":{"threadId":"shared-id","acceptedFirstMessage":true,"adoptedSources":["anonymous:phone"],"rejectedDrafts":["declined"],"setupChoice":"describe","text":""},"entries":[{"updatedAt":200,"saved":{"threadId":"local-draft","text":"Kept draft"}},{"updatedAt":100,"saved":{"threadId":"my-thread","conversation":"my-thread","acceptedFirstMessage":true,"text":""}}]}"#.utf8)
    try FileManager.default.createDirectory(at: cache.directory, withIntermediateDirectories: true)
    try bytes.write(to: cache.words(owner))
    try Data("from-the-other-phone".utf8).write(to: cache.selection(owner))

    let archive = try cache.archive(owner)
    #expect(archive.selected == nil)
    #expect(archive.version == 1)
    #expect(archive.entries.map { [$0.id, $0.saved.conversation ?? "none", $0.saved.text, String($0.updatedAt)] } == [["local-draft", "none", "Kept draft", "200"], ["my-thread", "my-thread", "", "100"]])
    #expect(archive.shared.threadId == "shared-id" && archive.shared.acceptedFirstMessage == true && archive.shared.adoptedSources == ["anonymous:phone"])
    #expect(archive.shared.rejectedDrafts == ["declined"] && archive.shared.setupChoice == .describe)
    var read = try cache.read(owner), carried = archive.shared.carried
    read.threadId = "same"; carried.threadId = "same"
    #expect(read == carried)
    #expect(try Data(contentsOf: cache.words(owner)) == bytes)

    let coach = CoachConversation(gym: gym)
    coach.activate()
    #expect(coach.draftReadable && coach.canCompose && coach.error == nil && coach.saved.conversation == nil)
    #expect(try Data(contentsOf: cache.words(owner)) == bytes)

    #expect(coach.fresh(door: "history"))
    #expect(try Data(contentsOf: cache.words(owner)) == bytes)

    coach.edit("The next question")
    let written = try cache.archive(owner)
    #expect(written.selected == coach.saved.threadId)
    #expect(Set(written.entries.map(\.id)) == ["local-draft", "my-thread", coach.saved.threadId])
    #expect(written.conversation("local-draft").text == "Kept draft" && written.conversation("my-thread").conversation == "my-thread")
    #expect(written.shared.threadId == "shared-id" && written.shared.acceptedFirstMessage == true && written.shared.adoptedSources == ["anonymous:phone"])
    #expect(written.shared.rejectedDrafts == ["declined"] && written.shared.setupChoice == .describe)
  }

  // A malformed file is refused as it was, and stays as it is.
  @Test func aMalformedArchiveIsRefusedAndLeftAlone() throws {
    let cache = store()
    defer { try? FileManager.default.removeItem(at: cache.directory) }
    try FileManager.default.createDirectory(at: cache.directory, withIntermediateDirectories: true)
    let files = [
      #"{"version":2,"shared":{"threadId":"s","text":""},"entries":[]}"#,
      #"{"version":1,"shared":{"threadId":"s","text":""},"entries":[{"updatedAt":1,"saved":{"threadId":"twice","text":"a"}},{"updatedAt":2,"saved":{"threadId":"twice","text":"b"}}]}"#,
      #"{"version":1,"shared":{"threadId":"s","text":""},"entries":[{"saved":{"threadId":"undated","text":"a"}}]}"#,
      "corrupt"
    ]
    for file in files {
      let bytes = Data(file.utf8)
      try bytes.write(to: cache.words("owner"))
      #expect(throws: (any Error).self) { try cache.archive("owner") }
      #expect(try Data(contentsOf: cache.words("owner")) == bytes)
    }
  }

  @Test func keepingOrOpeningAnUnchangedConversationDoesNotMoveItsHistoryDate() throws {
    var archive = CoachArchive(), saved = CoachSaved()
    saved.threadId = "conversation"; saved.text = "Original draft"
    archive.put(saved, select: true, at: 100)
    archive.put(saved, select: false, at: 200)
    #expect(archive.entries.map(\.updatedAt) == [100])
    saved.acceptedFirstMessage = true; saved.rejectedDrafts = ["decision-from-another-chat"]
    archive.put(saved, select: true, at: 300)
    #expect(archive.entries.map(\.updatedAt) == [100])
    saved.text = "Edited draft"
    archive.put(saved, select: true, at: 400)
    #expect(archive.entries.map(\.updatedAt) == [400])
  }
}
