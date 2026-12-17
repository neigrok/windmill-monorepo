import Foundation
import SwiftUI
import UIKit
import Testing
import DomainKit
import DomainKitTesting
import JournalDomain
import SyncEngine
import SyncModelServer
import SyncSchema
import SyncTesting
import SyncAPI
import WindmillPlatform
@testable import Windmill

@MainActor final class JournalEchoServiceFake: JournalEchoServing {
  struct Signal: Equatable {
    let kind: JournalEchoSignal
    let trigger: String
    let match: String?
  }
  var response = JournalEchoResponse(pages: [])
  var listError: (any Error)?
  var signalError: (any Error)?
  var holdLists = false
  var holdSignals = false
  var lists: [String] = []
  var signals: [Signal] = []
  var finishedSignals: Set<Int> = []
  var cancelledLists: Set<Int> = []
  var cancelledSignals: Set<Int> = []
  var pendingLists: [Int: CheckedContinuation<JournalEchoResponse, any Error>] = [:]
  var pendingSignals: [Int: CheckedContinuation<Void, any Error>] = [:]

  func list(through day: String) async throws -> JournalEchoResponse {
    let index = lists.count
    lists.append(day)
    defer { if Task.isCancelled { cancelledLists.insert(index) } }
    if holdLists { return try await withCheckedThrowingContinuation { pendingLists[index] = $0 } }
    if let listError { throw listError }
    return response
  }

  func signal(_ signal: JournalEchoSignal, triggerDay: String, matchDay: String?) async throws {
    let index = signals.count
    signals.append(Signal(kind: signal, trigger: triggerDay, match: matchDay))
    defer { finishedSignals.insert(index); if Task.isCancelled { cancelledSignals.insert(index) } }
    if holdSignals { return try await withCheckedThrowingContinuation { pendingSignals[index] = $0 } }
    if let signalError { throw signalError }
  }

  func finishList(_ index: Int, _ result: Result<JournalEchoResponse, any Error>) {
    pendingLists.removeValue(forKey: index)?.resume(with: result)
  }

  func finishSignal(_ index: Int, _ result: Result<Void, any Error>) {
    pendingSignals.removeValue(forKey: index)?.resume(with: result)
  }

  func finishPending() {
    for index in Array(pendingLists.keys) { finishList(index, .failure(CancellationError())) }
    for index in Array(pendingSignals.keys) { finishSignal(index, .failure(CancellationError())) }
  }
}

@Suite(.timeLimit(.minutes(1))) @MainActor struct JournalEchoesTests {
  static let today = "2026-10-08"
  static let recent = JournalEchoMatch(day: "2026-09-01", text: "I walked until my shoulders dropped.")
  static let older = JournalEchoMatch(day: "2026-04-12", text: "The same worry felt smaller after a walk.")
  static let bodies = [today: "A long walk made room for today.", recent.day: "Earlier. \(recent.text) Later.",
                       older.day: "Before. \(older.text) After."]
  static let response = JournalEchoResponse(pages: [JournalEchoPage(day: today, matches: [recent, older])], pagesWritten: 24)

  @MainActor final class Fixture {
    let service = JournalEchoServiceFake()
    let recorder = TelemetryRecorder()
    let suite = "journal-echo-tests.\(UUID())"
    let preferences: UserDefaults
    let model: JournalEchoes

    init() {
      preferences = UserDefaults(suiteName: suite)!
      model = JournalEchoes(service: service, preferences: preferences, telemetry: recorder)
      service.response = JournalEchoesTests.response
      model.activate(JournalEchoAccess(account: "account-a", today: JournalEchoesTests.today, available: true))
      model.updateBodies(JournalEchoesTests.bodies)
    }

    func close() {
      model.suspend(); service.finishPending()
      preferences.removePersistentDomain(forName: suite)
    }
  }

  func waitUntil(_ condition: () -> Bool) async throws {
    for _ in 0..<1_000 {
      if condition() { return }
      try await Task.sleep(for: .milliseconds(1))
    }
    try #require(condition(), "The controlled REST request did not reach its continuation")
  }

  @Test func sharedQuoteVectorsUseCanonicalMatchingAndOriginalUTF16Anchors() throws {
    for vector in try Contract.vectors("journal/domain/echo-quotes.json") {
      let input = vector.input, span = try vector.expect.member("range")
      let expected: NSRange?
      if span.isNull { expected = nil }
      else {
        let bounds = try span.asArray().map { Int(try $0.asInteger()) }
        expected = NSRange(location: bounds[0], length: bounds[1] - bounds[0])
      }
      let match = try JournalEchoMatch(day: Self.recent.day, text: input.member("text").asString(),
        occurrenceHint: input["occurrenceHint"].map { Int(try $0.asInteger()) })
      #expect(try match.range(in: input.member("body").asString()) == expected, "\(vector)")
    }
  }

  @Test func equivalentSourceEditsKeepEchoesAndRealEditsRetractThem() async throws {
    let fixture = Fixture(); defer { fixture.close() }
    let match = JournalEchoMatch(day: Self.recent.day, text: "I remembered the cafe\u{301} by the river.")
    let initial = "An e\u{301} before. \(match.text) After."
    fixture.service.response = JournalEchoResponse(pages: [JournalEchoPage(day: Self.today, matches: [match])])
    fixture.model.updateBodies([Self.today: Self.bodies[Self.today]!, match.day: initial])
    await fixture.model.reload()
    fixture.model.open(Self.today)
    let edited = initial.precomposedStringWithCanonicalMapping
    #expect(initial == edited && !initial.utf8.elementsEqual(edited.utf8))
    fixture.model.updateBodies([Self.today: Self.bodies[Self.today]!, match.day: edited])
    #expect(fixture.model.pages[Self.today]?.matches == [match])
    #expect(fixture.model.sheetDay == Self.today)
    let range = try #require(match.range(in: edited))
    #expect((edited as NSString).substring(with: range) == match.text)
    fixture.model.walk(from: Self.today, to: match)
    #expect(fixture.model.destination?.day == match.day)
    fixture.model.updateBodies([Self.today: Self.bodies[Self.today]!, match.day: "The river path is closed."])
    #expect(fixture.model.pages.isEmpty && fixture.model.destination == nil)
  }

  @Test func quoteLocatorUsesOriginalUTF16RangesAndTreatsOccurrenceAsAHint() {
    let text = "🌙 cafe\u{301}", body = "Start \(text), then \(text)."
    let first = (body as NSString).range(of: text, options: .literal)
    let nextStart = NSMaxRange(first)
    let second = (body as NSString).range(of: text, options: .literal,
                                         range: NSRange(location: nextStart, length: body.utf16.count - nextStart))
    #expect(JournalEchoMatch(day: Self.recent.day, text: text).range(in: body) == first)
    #expect(JournalEchoMatch(day: Self.recent.day, text: text, occurrenceHint: 1).range(in: body) == second)
    for hint in [-1, 2, Int.max] {
      #expect(JournalEchoMatch(day: Self.recent.day, text: text, occurrenceHint: hint).range(in: body) == first)
    }
    #expect(JournalEchoMatch(day: Self.recent.day, text: "🌙 café").range(in: body) == first)
    #expect(JournalEchoMatch(day: Self.recent.day, text: "").range(in: body) == nil)
    #expect(JournalEchoMatch(day: Self.recent.day, text: "not on this page").range(in: body) == nil)
  }

  @Test func processingFloorRequiresTwentyPagesUnlessWaivedAndLegacyMetadataStaysUsable() async {
    let fixture = Fixture(); defer { fixture.close() }
    for (count, waived, visible) in [(19 as Int?, false, false), (20, false, true), (0, true, true), (nil, false, true)] {
      fixture.service.response = JournalEchoResponse(pages: Self.response.pages, pagesWritten: count, floorWaived: waived)
      await fixture.model.reload()
      #expect(fixture.model.pages == (visible ? [Self.today: Self.response.pages[0]] : [:]))
    }
  }

  @Test func onlyExistingOlderVerbatimPassagesAppearOncePerSourceDay() async {
    let fixture = Fixture(); defer { fixture.close() }
    fixture.service.response = JournalEchoResponse(pages: [
      JournalEchoPage(day: Self.today, matches: [
        Self.older, JournalEchoMatch(day: Self.today, text: Self.bodies[Self.today]!),
        JournalEchoMatch(day: "2026-10-09", text: "future"), JournalEchoMatch(day: "2026-02-30", text: "invalid date"),
        JournalEchoMatch(day: Self.recent.day, text: "invented words"), Self.recent,
        JournalEchoMatch(day: Self.recent.day, text: "Earlier."), JournalEchoMatch(day: "2026-03-01", text: "missing page")
      ]),
      JournalEchoPage(day: "2026-10-09", matches: [Self.recent]),
      JournalEchoPage(day: "2026-10-07", matches: [Self.recent])
    ], pagesWritten: 20)
    await fixture.model.reload()
    #expect(fixture.model.pages == [Self.today: Self.response.pages[0]])
    #expect(fixture.recorder.entries.withLock { $0.isEmpty })
  }

  @Test func copiedAndSpokenProvenanceDoesNotAttributeSomeoneElsesWordsToTheWriter() {
    #expect(JournalEchoMatch(day: Self.recent.day, text: "Copied words", isSelf: false, source: "spoken").provenance == "something you copied down")
    #expect(JournalEchoMatch(day: Self.recent.day, text: "Spoken words", isSelf: true, source: "spoken").provenance == "from your voice note")
    #expect(Self.recent.provenance == nil)
  }

  @Test(arguments: [false, true]) func localSourceEditOrRemovalRetractsTheQuoteAndOpenPresentation(remove: Bool) async throws {
    let fixture = Fixture(); defer { fixture.close() }
    fixture.service.response = JournalEchoResponse(pages: [JournalEchoPage(day: Self.today, matches: [Self.recent])])
    await fixture.model.reload()
    fixture.model.open(Self.today)
    fixture.model.walk(from: Self.today, to: Self.recent)
    var bodies = Self.bodies
    bodies[Self.recent.day] = remove ? nil : "The old quoted passage was edited away."
    fixture.model.updateBodies(bodies)
    #expect(fixture.model.pages.isEmpty && fixture.model.sheetDay == nil && fixture.model.destination == nil && fixture.model.hops.isEmpty)
    fixture.model.walk(from: Self.today, to: Self.recent)
    #expect(fixture.model.destination == nil)
    try await waitUntil { fixture.service.signals.count == 1 }
  }

  @Test func missingOrBlankTriggerRetractsItsEchoWithoutSubstituteContent() async {
    let fixture = Fixture(); defer { fixture.close() }
    await fixture.model.reload()
    var bodies = Self.bodies
    bodies.removeValue(forKey: Self.today)
    fixture.model.updateBodies(bodies)
    #expect(fixture.model.pages.isEmpty)
    bodies[Self.today] = " \n "
    fixture.model.updateBodies(bodies)
    #expect(fixture.model.pages.isEmpty)
  }

  @Test func emptyAnonymousAndUnavailableJournalsNeverRequestEchoes() async {
    let fixture = Fixture(); defer { fixture.close() }
    fixture.model.updateBodies([:])
    await fixture.model.reload()
    fixture.model.updateBodies(Self.bodies)
    fixture.model.activate(JournalEchoAccess(account: nil, today: Self.today, available: true))
    await fixture.model.reload()
    fixture.model.activate(JournalEchoAccess(account: "account-a", today: Self.today, available: false))
    await fixture.model.reload()
    #expect(fixture.service.lists.isEmpty && fixture.service.signals.isEmpty)
    #expect(fixture.model.pages.isEmpty && fixture.model.sheetDay == nil)
    #expect(fixture.recorder.entries.withLock { $0.isEmpty })
  }

  @Test func failedOfflineReadClearsEchoesSheetAndTrail() async throws {
    let fixture = Fixture(); defer { fixture.close() }
    await fixture.model.reload()
    fixture.model.open(Self.today)
    fixture.model.walk(from: Self.today, to: Self.recent)
    fixture.service.listError = URLError(.notConnectedToInternet)
    await fixture.model.reload()
    #expect(fixture.model.pages.isEmpty && fixture.model.sheetDay == nil && fixture.model.arrivalDay == nil)
    #expect(fixture.model.hops.isEmpty && fixture.model.destination == nil)
    try await waitUntil { fixture.service.signals.count == 1 }
  }

  @Test func suspensionCancelsAnOpenSheetsWorkAndRejectsLateReplies() async throws {
    let fixture = Fixture(); defer { fixture.close() }
    await fixture.model.reload()
    fixture.service.holdLists = true; fixture.service.holdSignals = true
    let reading = Task { await fixture.model.reload() }
    defer { reading.cancel() }
    try await waitUntil { fixture.service.pendingLists[1] != nil }
    fixture.model.open(Self.today)
    fixture.model.walk(from: Self.today, to: Self.recent)
    try await waitUntil { fixture.service.pendingSignals[0] != nil }
    fixture.model.suspend()
    #expect(!fixture.model.access.available && fixture.model.pages.isEmpty && fixture.model.sheetDay == nil)
    #expect(fixture.model.hops.isEmpty && fixture.model.destination == nil && fixture.model.pendingDays.isEmpty)
    fixture.service.finishList(1, .success(Self.response)); fixture.service.finishSignal(0, .success(()))
    await reading.value
    try await waitUntil { fixture.service.cancelledSignals == [0] }
    #expect(fixture.service.cancelledLists == [1])
    #expect(fixture.model.pages.isEmpty && fixture.model.sheetDay == nil)
  }

  @Test func aLateAccountAReadCannotReplaceAccountBOrSurviveSignOut() async throws {
    let fixture = Fixture(); defer { fixture.close() }
    fixture.service.holdLists = true
    let accountA = Task { await fixture.model.reload() }
    defer { accountA.cancel() }
    try await waitUntil { fixture.service.pendingLists[0] != nil }
    fixture.model.activate(JournalEchoAccess(account: "account-b", today: Self.today, available: true))
    fixture.model.updateBodies([Self.today: "Account B today.", Self.older.day: Self.older.text])
    let accountB = Task { await fixture.model.reload() }
    defer { accountB.cancel() }
    try await waitUntil { fixture.service.pendingLists[1] != nil }
    let responseB = JournalEchoResponse(pages: [JournalEchoPage(day: Self.today, matches: [Self.older])])
    fixture.service.finishList(1, .success(responseB)); await accountB.value
    fixture.service.finishList(0, .success(Self.response)); await accountA.value
    #expect(fixture.model.pages == [Self.today: responseB.pages[0]])
    #expect(fixture.model.access.account == "account-b")
    fixture.model.activate(JournalEchoAccess(account: nil, today: Self.today, available: false))
    await fixture.model.reload()
    #expect(fixture.model.pages.isEmpty && fixture.service.lists.count == 2)
  }

  @Test func signOutCannotRestoreAnOptimisticallyDismissedAccountPageFromALateFailure() async throws {
    let fixture = Fixture(); defer { fixture.close() }
    await fixture.model.reload(); fixture.service.holdSignals = true
    let answering = Task { await fixture.model.answer(.dismiss, day: Self.today) }
    defer { answering.cancel() }
    try await waitUntil { fixture.service.pendingSignals[0] != nil }
    #expect(fixture.model.pages.isEmpty && fixture.model.pendingDays == [Self.today])
    fixture.model.activate(JournalEchoAccess(account: nil, today: Self.today, available: false))
    fixture.service.finishSignal(0, .failure(JournalEchoFailure.http(503))); await answering.value
    #expect(fixture.model.pages.isEmpty && fixture.model.pendingDays.isEmpty && fixture.model.sheetDay == nil)
    #expect(fixture.service.cancelledSignals == [0])
  }

  @Test func pollingIsSingleFlightAndAPreMutationReadCannotUndoAVerdict() async throws {
    let fixture = Fixture(); defer { fixture.close() }
    await fixture.model.reload(); fixture.service.holdLists = true; fixture.service.holdSignals = true
    let staleRead = Task { await fixture.model.reload() }
    defer { staleRead.cancel() }
    try await waitUntil { fixture.service.pendingLists[1] != nil }
    await fixture.model.reload()
    #expect(fixture.service.lists.count == 2)
    let answering = Task { await fixture.model.answer(.dismiss, day: Self.today) }
    defer { answering.cancel() }
    try await waitUntil { fixture.service.pendingSignals[0] != nil }
    await fixture.model.reload()
    #expect(fixture.service.lists.count == 2)
    fixture.service.finishList(1, .success(Self.response)); await staleRead.value
    #expect(fixture.model.pages.isEmpty)
    fixture.service.finishSignal(0, .success(())); await answering.value
    #expect(fixture.model.pages.isEmpty && fixture.model.pendingDays.isEmpty)
    #expect(fixture.service.cancelledLists == [1])
  }

  @Test func usefulIsOptimisticAndRollsBackWithoutRetryingOrDoubleSending() async throws {
    let fixture = Fixture(); defer { fixture.close() }
    await fixture.model.reload(); fixture.service.holdSignals = true
    let answering = Task { await fixture.model.answer(.useful, day: Self.today) }
    defer { answering.cancel() }
    try await waitUntil { fixture.service.pendingSignals[0] != nil }
    #expect(fixture.model.pages[Self.today]?.matches.map(\.useful) == [true, true])
    await fixture.model.answer(.useful, day: Self.today)
    #expect(fixture.service.signals == [.init(kind: .useful, trigger: Self.today, match: Self.recent.day)])
    fixture.service.finishSignal(0, .failure(JournalEchoFailure.http(503))); await answering.value
    #expect(fixture.model.pages == [Self.today: Self.response.pages[0]] && fixture.model.pendingDays.isEmpty)
    await fixture.model.reload()
    #expect(fixture.service.signals.count == 1)
  }

  @Test func pageDismissalRollsBackWithoutARetryQueue() async throws {
    let fixture = Fixture(); defer { fixture.close() }
    await fixture.model.reload(); fixture.model.open(Self.today); fixture.service.holdSignals = true
    let answering = Task { await fixture.model.answer(.dismiss, day: Self.today) }
    defer { answering.cancel() }
    try await waitUntil { fixture.service.pendingSignals[0] != nil }
    #expect(fixture.model.pages.isEmpty && fixture.model.sheetDay == nil)
    #expect(fixture.service.signals == [.init(kind: .dismiss, trigger: Self.today, match: nil)])
    fixture.service.finishSignal(0, .failure(JournalEchoFailure.http(500))); await answering.value
    #expect(fixture.model.pages == [Self.today: Self.response.pages[0]] && fixture.model.pendingDays.isEmpty)
    await fixture.model.reload()
    #expect(fixture.service.signals.count == 1)
  }

  @Test(arguments: [JournalEchoSignal.useful, .dismiss]) func offlineVerdictsClearExtraSurfacesAndAreNotQueued(signal: JournalEchoSignal) async throws {
    let fixture = Fixture(); defer { fixture.close() }
    await fixture.model.reload()
    fixture.model.open(Self.today)
    fixture.model.walk(from: Self.today, to: Self.recent)
    try await waitUntil { fixture.service.signals.count == 1 }
    fixture.service.signalError = URLError(.networkConnectionLost)
    await fixture.model.answer(signal, day: Self.today)
    #expect(fixture.model.pages.isEmpty && fixture.model.sheetDay == nil && fixture.model.pendingDays.isEmpty)
    #expect(fixture.model.hops.isEmpty && fixture.model.destination == nil)
    await fixture.model.reload()
    #expect(fixture.service.signals.count == 2)
  }

  @Test func sourceNavigationCompletesBeforeItsOpenedSignalAndSurvivesSignalFailure() async throws {
    let fixture = Fixture(); defer { fixture.close() }
    await fixture.model.reload(); fixture.model.open(Self.today); fixture.service.holdSignals = true
    fixture.model.walk(from: Self.today, to: Self.recent)
    #expect(fixture.model.sheetDay == Self.today && fixture.model.hops == [Self.today, Self.recent.day])
    #expect(fixture.model.destination?.day == Self.recent.day && fixture.model.destination?.text == Self.recent.text)
    let destination = fixture.model.destination
    try await waitUntil { fixture.service.pendingSignals[0] != nil }
    #expect(fixture.service.signals == [.init(kind: .opened, trigger: Self.today, match: Self.recent.day)])
    fixture.service.finishSignal(0, .failure(JournalEchoFailure.http(503)))
    try await waitUntil { fixture.service.finishedSignals == [0] }
    #expect(fixture.model.destination == destination && fixture.model.hops == [Self.today, Self.recent.day])
  }

  @Test func immediateOpenedOfflineFailureKeepsTheLocalDestinationAndClearsEchoSurfaces() async throws {
    let fixture = Fixture(); defer { fixture.close() }
    fixture.service.response.pages[0].matches = [Self.recent]
    await fixture.model.reload()
    fixture.service.response = Self.response
    await fixture.model.reload()
    #expect(fixture.model.arrivalDay == Self.today)
    fixture.model.open(Self.today)
    fixture.service.signalError = URLError(.notConnectedToInternet)
    fixture.model.walk(from: Self.today, to: Self.recent)
    let destination = try #require(fixture.model.destination)
    #expect(destination.day == Self.recent.day && destination.text == Self.recent.text)
    try await waitUntil { fixture.service.finishedSignals == [0] }
    #expect(fixture.service.signals == [.init(kind: .opened, trigger: Self.today, match: Self.recent.day)])
    #expect(fixture.model.destination == destination)
    #expect(fixture.model.pages.isEmpty && fixture.model.sheetDay == nil && fixture.model.hops.isEmpty && fixture.model.arrivalDay == nil)
  }

  // The trail runs from tonight through the count's day to the passage; a hop keeps the sheet, tonight closes it quietly.
  @Test func theTrailRunsThroughTheCountsDayAndTonightClosesTheSheet() async throws {
    let fixture = Fixture(); defer { fixture.close() }
    fixture.service.response.pages.append(JournalEchoPage(day: Self.recent.day, matches: [Self.older]))
    await fixture.model.reload()
    fixture.model.open(Self.today)
    fixture.model.walk(from: Self.today, to: Self.recent)
    #expect(fixture.model.hops == [Self.today, Self.recent.day])
    fixture.model.open(Self.recent.day)
    #expect(fixture.model.sheetDay == Self.recent.day && fixture.model.hops.isEmpty)
    fixture.model.walk(from: Self.recent.day, to: Self.older)
    #expect(fixture.model.hops == [Self.today, Self.recent.day, Self.older.day])
    fixture.model.stand(on: "2025-01-01")
    #expect(fixture.model.destination?.day == Self.older.day)
    fixture.model.stand(on: Self.recent.day)
    #expect(fixture.model.hops == [Self.today, Self.recent.day] && fixture.model.sheetDay == Self.recent.day)
    fixture.model.stand(on: Self.today)
    #expect(fixture.model.hops.isEmpty && fixture.model.sheetDay == nil)
    #expect(fixture.model.destination?.day == Self.today && fixture.model.destination?.text == nil)
    #expect(fixture.recorder.entries.withLock { $0.filter { $0.properties["action"] == "close" } }.isEmpty)
    try await waitUntil { fixture.service.signals.count == 2 }
  }

  @Test func coldReadsStayStillAndOnlyANewVerifiedPassageAnnouncesArrival() async {
    let fixture = Fixture(); defer { fixture.close() }
    fixture.service.response.pages[0].matches = [Self.recent]
    await fixture.model.reload()
    #expect(fixture.model.arrivalDay == nil)
    await fixture.model.reload()
    #expect(fixture.model.arrivalDay == nil)
    fixture.service.response = Self.response
    await fixture.model.reload()
    #expect(fixture.model.arrivalDay == Self.today)
    fixture.model.settleArrival(Self.recent.day)
    #expect(fixture.model.arrivalDay == Self.today)
    fixture.model.settleArrival(Self.today)
    #expect(fixture.model.arrivalDay == nil)
  }

  @Test func disappearingAndRecoveredPassagesDoNotRearmArrival() async {
    let fixture = Fixture(); defer { fixture.close() }
    fixture.service.response.pages[0].matches = [Self.recent]
    await fixture.model.reload()
    fixture.service.response = Self.response
    await fixture.model.reload()
    #expect(fixture.model.arrivalDay == Self.today)
    fixture.model.settleArrival(Self.today)
    fixture.service.response.pages = []
    await fixture.model.reload()
    #expect(fixture.model.pages.isEmpty && fixture.model.arrivalDay == nil)
    fixture.service.response = Self.response
    await fixture.model.reload()
    #expect(fixture.model.pages == [Self.today: Self.response.pages[0]] && fixture.model.arrivalDay == nil)
    fixture.service.listError = URLError(.notConnectedToInternet)
    await fixture.model.reload()
    #expect(fixture.model.pages.isEmpty && fixture.model.arrivalDay == nil)
    fixture.service.listError = nil
    await fixture.model.reload()
    #expect(fixture.model.pages == [Self.today: Self.response.pages[0]] && fixture.model.arrivalDay == nil)
  }

  @Test func arrivalsInAnOpenPageStayQuietWhenItCloses() async {
    let fixture = Fixture(); defer { fixture.close() }
    fixture.service.response.pages[0].matches = [Self.recent]
    await fixture.model.reload()
    fixture.model.open(Self.today)
    fixture.service.response = Self.response
    await fixture.model.reload()
    #expect(fixture.model.pages == [Self.today: Self.response.pages[0]] && fixture.model.sheetDay == Self.today)
    #expect(fixture.model.arrivalDay == nil && !fixture.model.claimArrivalAnnouncement(Self.today))
    fixture.model.close()
    await fixture.model.reload()
    #expect(fixture.model.arrivalDay == nil && !fixture.model.claimArrivalAnnouncement(Self.today))
  }

  @Test func arrivalAnnouncementCanBeClaimedOnceUntilAnotherNewPassageArrives() async {
    let fixture = Fixture(); defer { fixture.close() }
    fixture.service.response.pages[0].matches = [Self.recent]
    await fixture.model.reload()
    #expect(!fixture.model.claimArrivalAnnouncement(Self.today))
    fixture.service.response = Self.response
    await fixture.model.reload()
    #expect(!fixture.model.claimArrivalAnnouncement(Self.recent.day))
    #expect(fixture.model.claimArrivalAnnouncement(Self.today))
    #expect(!fixture.model.claimArrivalAnnouncement(Self.today))
    await fixture.model.reload()
    #expect(fixture.model.arrivalDay == Self.today && !fixture.model.claimArrivalAnnouncement(Self.today))
    fixture.model.settleArrival(Self.today)
    #expect(!fixture.model.claimArrivalAnnouncement(Self.today))
    let oldest = JournalEchoMatch(day: "2026-01-02", text: "I have felt this ease after walking before.")
    var bodies = Self.bodies
    bodies[oldest.day] = oldest.text
    fixture.model.updateBodies(bodies)
    fixture.service.response.pages[0].matches.append(oldest)
    await fixture.model.reload()
    #expect(fixture.model.arrivalDay == Self.today && fixture.model.claimArrivalAnnouncement(Self.today))
    #expect(!fixture.model.claimArrivalAnnouncement(Self.today))
  }

  @Test func firstEchoIntroductionHeadsTheSheetTheFirstTimeItOpensAndNeverAgain() async {
    let fixture = Fixture(); defer { fixture.close() }
    await fixture.model.reload()
    #expect(!fixture.model.pages.isEmpty && fixture.model.firstEchoDay == nil)
    fixture.model.open(Self.today)
    #expect(fixture.model.introducing == nil && !fixture.preferences.bool(forKey: "journalFirstEchoSeen"))
    fixture.model.close()
    fixture.service.response.firstEchoEver = true
    await fixture.model.reload()
    #expect(fixture.model.firstEchoDay == Self.today && fixture.model.introducing == nil)
    fixture.model.open(Self.today)
    #expect(fixture.model.introducing == Self.today && fixture.preferences.bool(forKey: "journalFirstEchoSeen"))
    await fixture.model.reload()
    #expect(fixture.model.introducing == Self.today && fixture.model.firstEchoDay == nil)
    fixture.model.dismissIntroduction()
    #expect(fixture.model.introducing == nil && fixture.model.sheetDay == Self.today)
    fixture.model.close(); fixture.model.open(Self.today)
    #expect(fixture.model.introducing == nil && !fixture.model.pages.isEmpty)
    #expect(fixture.service.signals.isEmpty)
  }

  // At accessibility sizes the sheet opens on every passage, which counts as reading them all; a step back is counted too.
  @Test func openingAtEveryPassageAndSteppingBackEachRecordTheirStep() async throws {
    let fixture = Fixture(); defer { fixture.close() }
    await fixture.model.reload()
    fixture.model.toggle(Self.today, expanded: true)
    fixture.model.walk(from: Self.today, to: Self.recent)
    fixture.model.stand(on: Self.today)
    #expect(fixture.model.sheetDay == nil && fixture.model.hops.isEmpty)
    #expect(fixture.recorder.entries.withLock { $0.map { ([$0.name] + $0.properties.sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value)" }).joined(separator: " ") } } == [
      "journal_echo_ink action=open", "journal_echo_reader_opened", "journal_echo_opened", "journal_echo_ink action=back"
    ])
  }

  @Test func theSheetHoldsEveryPassageAndItsVerdictAnswersThemAll() async throws {
    let fixture = Fixture(); defer { fixture.close() }
    let third = JournalEchoMatch(day: "2026-01-02", text: "I have felt this ease after walking before.")
    var bodies = Self.bodies
    bodies[third.day] = third.text
    fixture.model.updateBodies(bodies)
    fixture.service.response.pages[0].matches.append(third)
    await fixture.model.reload()
    fixture.model.toggle(Self.today)
    #expect(fixture.model.sheetDay == Self.today && fixture.model.pages[Self.today]?.matches == [Self.recent, Self.older, third])
    await fixture.model.answer(.useful, day: Self.today)
    #expect(fixture.service.signals == [.init(kind: .useful, trigger: Self.today, match: Self.recent.day),
                                        .init(kind: .useful, trigger: Self.today, match: Self.older.day),
                                        .init(kind: .useful, trigger: Self.today, match: third.day)])
    #expect(fixture.model.pages[Self.today]?.matches.allSatisfy { $0.useful == true } == true)
    await fixture.model.answer(.useful, day: Self.today)
    #expect(fixture.service.signals.count == 3)
    await fixture.model.answer(.dismiss, day: Self.today)
    #expect(fixture.service.signals.last == .init(kind: .dismiss, trigger: Self.today, match: nil))
    #expect(fixture.model.pages.isEmpty && fixture.model.sheetDay == nil)
    fixture.model.toggle(Self.today)
    #expect(fixture.model.sheetDay == nil)
  }

  // The ink names a year other than this one; under the reader's year header, no stamp names its year.
  @Test func echoStampsNameTheYearOnlyWhereNothingAroundThemDoesAndCountWholeYears() {
    let stamps = [("2026-05-29", "2026-09-26"), ("2026-01-29", "2026-09-26"), ("2025-08-22", "2026-09-26"), ("2025-12-20", "2026-01-12"),
                  ("2026-09-15", "2026-09-26"), ("2024-06-01", "2026-09-26")]
      .map { "\(JournalEchoStamp.date($0.0, namedYear: 2026)) / \(JournalEchoStamp.distance(from: $0.0, to: $0.1))" }
    #expect(stamps == ["29 MAY / 4 MO", "29 JAN / 8 MO", "22 AUG 2025 / 1 YR", "20 DEC 2025 / 1 MO", "15 SEP / 2 WK", "01 JUN 2024 / 2 YR"])
    let underHeaders = [("2025-08-22", 2025), ("2024-06-01", 2024), ("2026-05-29", 2026)].map { JournalEchoStamp.date($0.0, namedYear: $0.1) }
    #expect(underHeaders == ["22 AUG", "01 JUN", "29 MAY"])
  }

  @Test func firstEchoOnAnOlderTriggerCannotConsumeTodaysIntroduction() async {
    let fixture = Fixture(); defer { fixture.close() }
    fixture.service.response = JournalEchoResponse(pages: [JournalEchoPage(day: Self.recent.day, matches: [Self.older])],
                                                   firstEchoEver: true)
    await fixture.model.reload()
    #expect(fixture.model.firstEchoDay == Self.recent.day)
    fixture.model.open(Self.recent.day)
    fixture.model.claimFirstEcho()
    #expect(!fixture.preferences.bool(forKey: "journalFirstEchoSeen"))
    fixture.service.response.pages.append(JournalEchoPage(day: Self.today, matches: [Self.recent]))
    await fixture.model.reload()
    #expect(fixture.model.firstEchoDay == Self.today)
    fixture.model.claimFirstEcho()
    #expect(fixture.preferences.bool(forKey: "journalFirstEchoSeen"))
  }

  @Test func aDrawnPassageCountsOncePerForegroundSessionAndClosingTheSheetDismissesNothing() async throws {
    let fixture = Fixture(); defer { fixture.close() }
    await fixture.model.reload()
    #expect(fixture.recorder.entries.withLock { $0.isEmpty })
    fixture.model.shown(Self.recent, on: Self.today); fixture.model.shown(Self.recent, on: Self.today)
    fixture.model.shown(Self.older, on: Self.today); fixture.model.shown(Self.recent, on: "2026-10-07")
    fixture.model.open(Self.today); fixture.model.expand(); fixture.model.close()
    #expect(fixture.service.signals.isEmpty && fixture.model.pages == [Self.today: Self.response.pages[0]])
    #expect(fixture.recorder.entries.withLock { $0.map(\.name) } == ["journal_echo_shown", "journal_echo_shown", "journal_echo_ink",
                                                                     "journal_echo_reader_opened", "journal_echo_ink"])
    fixture.model.suspend()
    fixture.model.activate(JournalEchoAccess(account: "account-a", today: Self.today, available: true))
    await fixture.model.reload(); fixture.model.shown(Self.recent, on: Self.today)
    #expect(fixture.recorder.entries.withLock { $0.filter { $0.name == "journal_echo_shown" }.count } == 3)
  }

  @Test func eachStepOfTheSheetSendsOneEventWithBoundedLabels() async throws {
    let fixture = Fixture(); defer { fixture.close() }
    let third = JournalEchoMatch(day: "2026-01-02", text: "I have felt this ease after walking before.")
    var bodies = Self.bodies
    bodies[third.day] = third.text
    fixture.model.updateBodies(bodies)
    fixture.service.response.pages[0].matches.append(third)
    fixture.service.response.firstEchoEver = true
    await fixture.model.reload()
    fixture.model.toggle(Self.today)
    fixture.model.dismissIntroduction(); fixture.model.dismissIntroduction()
    fixture.model.expand()
    fixture.model.toggle(Self.today)
    fixture.model.close(); fixture.model.expand()
    fixture.model.toggle(Self.today)
    await fixture.model.answer(.useful, day: Self.today)
    fixture.model.close()
    fixture.model.toggle(Self.today)
    fixture.model.walk(from: Self.today, to: fixture.model.pages[Self.today]!.matches[0])
    fixture.model.close()
    fixture.model.open(Self.today)
    await fixture.model.answer(.dismiss, day: Self.today)
    #expect(fixture.recorder.entries.withLock { $0.map { ([$0.name] + $0.properties.sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value)" }).joined(separator: " ") } } == [
      "journal_echo_ink action=open", "journal_echo_intro_dismissed", "journal_echo_reader_opened", "journal_echo_ink action=close",
      "journal_echo_ink action=open", "journal_echo_useful", "journal_echo_ink action=close", "journal_echo_ink action=open",
      "journal_echo_opened", "journal_echo_ink action=close", "journal_echo_ink action=open", "journal_echo_dismissed"
    ])
    try await waitUntil { fixture.service.signals.count == 5 }
    #expect(Array(fixture.service.signals.prefix(3)) == [.init(kind: .useful, trigger: Self.today, match: Self.recent.day),
                                                        .init(kind: .useful, trigger: Self.today, match: Self.older.day),
                                                        .init(kind: .useful, trigger: Self.today, match: third.day)])
    #expect(Set(fixture.service.signals.suffix(2).map(\.kind)) == [.opened, .dismiss])
  }

  @Test func aPassageIsShownWhenItsRowIsDrawnNeverWhenOnlyItsCountIs() async throws {
    let fixture = Fixture(); defer { fixture.close() }
    let third = JournalEchoMatch(day: "2026-01-02", text: "I have felt this ease after walking before.")
    var bodies = Self.bodies
    bodies[third.day] = third.text
    fixture.model.updateBodies(bodies)
    fixture.service.response.pages[0].matches.append(third)
    await fixture.model.reload()
    let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let window = UIWindow(windowScene: scene)
    window.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
    let host = UIHostingController(rootView: AnyView(EchoSheetProbe(echoes: fixture.model, day: Self.today, detent: .medium)))
    window.rootViewController = host; window.makeKeyAndVisible()
    defer { window.isHidden = true; window.rootViewController = nil }
    func shown() -> Int { fixture.recorder.entries.withLock { $0.filter { $0.name == "journal_echo_shown" }.count } }
    func settle(until count: Int) async throws {
      for _ in 0..<200 where shown() != count { host.view.layoutIfNeeded(); try await Task.sleep(for: .milliseconds(10)) }
      // A passage drawn twice would record again on the next render passes.
      for _ in 0..<5 { host.view.layoutIfNeeded(); try await Task.sleep(for: .milliseconds(20)) }
    }
    try await settle(until: 0)
    #expect(shown() == 0, "The count draws no passage")
    fixture.model.toggle(Self.today)
    try await settle(until: 3)
    #expect(shown() == 3, "The sheet draws every passage")
    host.rootView = AnyView(EchoSheetProbe(echoes: fixture.model, day: Self.today, detent: .large))
    try await settle(until: 3)
    #expect(shown() == 3, "Raised to every passage by year, the passages already drawn count once")
  }

  // Echoes left off (ai-consent.md): the server finds no new echoes, and those it found before still list, show and open.
  @Test func echoesFoundBeforeStayAndOpenWhileEchoesIsLeftOff() async throws {
    let fixture = Fixture(); defer { fixture.close() }
    let harness = Harness(registry: SyncSchema.registry, start: Instant(ms: 1_790_424_000_000), account: nil,
                          rules: ComposedServerRules.windmill(registry: SyncSchema.registry),
                          deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))

    let services = AiServicesModel.answered(on: [])
    let ask = try #require(services.ask(at: .openJournal))
    let answer = services.answer(ask, with: .leaveOff)

    let journal = try JournalModel(runner: harness.runner, preferences: fixture.preferences, aiServices: services, echoService: fixture.service)
    defer { journal.saveTask?.cancel(); journal.echoes.suspend() }
    journal.echoes.activate(JournalEchoAccess(account: "account-a", today: Self.today, available: true))
    journal.echoes.updateBodies(Self.bodies)
    await journal.echoes.reload()
    journal.echoes.open(Self.today)

    #expect(answer == .off && fixture.service.lists == [Self.today])
    #expect(journal.echoes.pages[Self.today]?.matches == [Self.recent, Self.older] && journal.echoes.sheetDay == Self.today)
  }

  @Test func anEmptyJournalDoesNotFetchAndAStalledEchoReadNeverBlocksTypingOrSaving() async throws {
    let fixture = Fixture(); defer { fixture.close() }
    let harness = Harness(registry: SyncSchema.registry, start: Instant(ms: 1_790_424_000_000), account: nil,
                          rules: ComposedServerRules.windmill(registry: SyncSchema.registry),
                          deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))
    let journal = try JournalModel(runner: harness.runner, preferences: fixture.preferences, aiServices: .answered(on: []), echoService: fixture.service)
    defer { journal.saveTask?.cancel(); journal.echoes.suspend() }
    journal.echoes.activate(JournalEchoAccess(account: "account-a", today: journal.today.text, available: true))
    journal.echoes.updateBodies(journal.echoBodies)
    await journal.echoes.reload()
    #expect(fixture.service.lists.isEmpty && journal.echoes.pages.isEmpty)
    journal.type("First private line."); #expect(journal.save())
    journal.echoes.updateBodies(journal.echoBodies); fixture.service.holdLists = true
    let reading = Task { await journal.echoes.reload() }
    defer { reading.cancel() }
    try await waitUntil { fixture.service.pendingLists[0] != nil }
    journal.type("First private line. Writing continues while echoes wait.")
    #expect(journal.save() && !journal.dirty && journal.error == nil)
    #expect(fixture.service.pendingLists[0] != nil)
    let room = try harness.runner.read(Journal.scope, JournalRoom.init)
    #expect(room.days.first(where: { $0.day == journal.today })?.document.body == "First private line. Writing continues while echoes wait.")
    fixture.service.finishList(0, .failure(URLError(.notConnectedToInternet))); await reading.value
    #expect(journal.document.body == "First private line. Writing continues while echoes wait.")
    #expect(journal.error == nil && journal.room?.days.first?.backup == .savedHere && journal.echoes.pages.isEmpty)
  }
}

// One day's echo as the room draws it: its count, and its sheet's content while open, at a detent.
struct EchoSheetProbe: View {
  let echoes: JournalEchoes
  let day: String
  let detent: PresentationDetent
  var body: some View {
    VStack {
      JournalEchoTab(echoes: echoes, day: day, writing: false) { echoes.toggle(day) }
      if echoes.sheetDay == day { JournalEchoSheet(echoes: echoes, day: day, detent: .constant(detent)) }
    }
  }
}
