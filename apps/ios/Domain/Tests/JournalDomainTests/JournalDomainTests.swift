import DomainKit
import DomainKitTesting
import JournalDomain
import SyncAPI
import SyncCore
import SyncEngine
import SyncModelServer
import SyncReplica
import SyncSchema
import SyncStore
import SyncTesting
import Testing

struct JournalDomainTests {
  static let now: Int64 = 1_790_812_800_000
  static let day = LocalDay(Instant(ms: now), offsetSeconds: 0)

  static func phone() -> Harness {
    Harness(registry: Journal.registry, start: Instant(ms: now), rules: JournalServerRules())
  }

  static func room(_ phone: Harness) throws -> JournalRoom {
    let notices = try phone.notices(JournalRefusal.self).map(\.notice)
    return try phone.runner.read(Journal.scope) { try JournalRoom($0, refused: notices) }
  }

  static func documents(_ phones: [Harness]) throws -> [[PageDocument]] {
    try phones.map { try room($0).days.map(\.document) }
  }

  // One phone that can sign in, stepped by hand over a server of its own.
  final class Device {
    let store: Store
    let clock = SimClock(wallMs: JournalDomainTests.now)
    let tokens = InMemoryTokenStore()
    let identities = Identities(random: SeededRandomSource(seed: 42))
    let runner: ActionRunner

    init() throws {
      store = try Store.inMemory(registry: Journal.registry)
      let engine = try SyncEngine(config: EngineConfig(appVersion: "1", surface: .ios, drivesLoops: false), store: store,
        transport: ScriptedTransport(), tokens: tokens, forkGuard: InMemoryForkGuardStore(), clock: clock.engineClock,
        random: SeededRandomSource(seed: 17), connectivity: SwitchedConnectivity())
      runner = ActionRunner(replica: engine, registry: Journal.registry, zone: FixedZone(offsetSeconds: 0))
    }

    func replica() throws -> String { try store.read { try $0.activeReplica() } }

    func outbox() throws -> [OutboxEntry] {
      let id = try replica()
      return try store.read { try $0.replica(id)!.outbox }
    }

    func signIn() throws {
      tokens.save(SessionToken("session-A"), for: "A")
      _ = try store.signIn(account: "A", holdsRecords: ["journal": true], decisions: ["journal": .add], counted: [:], identities: identities)
    }

    func push(_ server: inout ModelServer) throws {
      let request = try #require(store.number(at: clock.nowMs()).value)
      let response = server.push(request.json, credential: .account("A"), at: clock.nowMs()).json
      var instance = Instance(actor: try Stamp.Actor(ClientSteps.actor), deviceNow: clock.nowMs(), appVersion: "1")
      var steps = PushPlanner(registry: Journal.registry).steps(for: .ok(try PushResponse(json: response.member("body"))), to: request)
      while let step = steps.next(sizes: WriterSlices(.fixed(.init()))) {
        _ = try store.apply(step, replica: replica(), instance: &instance, timing: .steady(send: clock.nowMs(), recv: clock.nowMs()), identities: identities)
      }
    }

    func pull(_ server: inout ModelServer) throws {
      let id = try replica()
      let request = try #require(store.pullPlan([Journal.scope], replica: id)?.request)
      let response = server.pull(request.json, credential: .account("A"), at: clock.nowMs())
      var steps = PageApplier(registry: Journal.registry).steps(for: .ok(try PullResponse(json: response.body)), to: request, account: "A")
      var instance = Instance(actor: try Stamp.Actor(ClientSteps.actor), deviceNow: clock.nowMs(), appVersion: "1")
      while let step = steps.next(sizes: WriterSlices(.fixed(.init(chunkRows: .max))), settles: .max) {
        let applied = try store.apply(step, replica: id, account: "A", subscribed: .given([Journal.scope]), instance: &instance,
          timing: .steady(send: clock.nowMs(), recv: clock.nowMs()), identities: identities)
        if applied.value?.unsettled == true { while try store.settle(Journal.scope, replica: id, count: .max).value?.left == true {} }
      }
    }
  }

  @Test func aHistoricPageReadsWholePastTheBoundOfAWrite() throws {
    let long = String(repeating: "x", count: 131_073)
    let record = Record(type: Page.type, id: RecordID(Self.day.text), life: nil, born: nil, values: ["mood": .null, "energy": 0, "source": "typed"],
      stamps: [:], texts: ["body": TextValue(text: long, merged: false, pending: false)], serials: [:],
      seq: nil, rc: nil, ru: nil, isVisible: true, isPending: false, isHeld: false)
    #expect(try Page(Fields(record)).document == PageDocument(body: long, energy: 0))
  }

  @Test func wordsTypedOnTwoPhonesOverOnePageStandTogether() throws {
    let first = Self.phone()
    let second = first.device()
    _ = try first.runner.run(SavePage(day: Self.day, document: PageDocument(body: "Morning."), typedOver: PageDocument()))
    first.sync()

    _ = try first.runner.run(SavePage(day: Self.day, document: PageDocument(body: "Early. Morning."), typedOver: PageDocument(body: "Morning.")))
    _ = try second.runner.run(SavePage(day: Self.day, document: PageDocument(body: "Morning. Evening.", mood: 4), typedOver: PageDocument(body: "Morning.")))
    first.sync()

    let joined = PageDocument(body: "Early. Morning. Evening.", mood: 4)
    #expect(try Self.documents([first, second]) == [[joined], [joined]])
  }

  // The phone that cleared its page has not pulled the other's words, so a rating tapped there sends nothing over them.
  @Test func aRatingTappedOnAClearedPageLeavesWordsWrittenElsewhere() throws {
    let clearing = Self.phone()
    let writing = clearing.device()
    _ = try clearing.runner.run(SavePage(day: Self.day, document: PageDocument(body: "Morning."), typedOver: PageDocument()))
    _ = try clearing.runner.run(DeletePage(day: Self.day))
    clearing.sync()

    _ = try writing.runner.run(SavePage(day: Self.day, document: PageDocument(body: "Evening."), typedOver: PageDocument()))
    clearing.advance(ms: 60_000)
    _ = try clearing.runner.run(SavePage(day: Self.day, document: PageDocument(mood: 4), typedOver: PageDocument()))
    clearing.sync()

    let page = PageDocument(body: "Evening.", mood: 4)
    #expect(try Self.documents([clearing, writing]) == [[page], [page]])
  }

  @Test func aRefusedSaveStandsInTheRoomUntilTheNextOneCarriesIt() throws {
    let phone = Self.phone()
    let account = PageDocument(body: "Account words.", mood: 3)
    _ = try phone.runner.run(SavePage(day: Self.day, document: account, typedOver: PageDocument()))
    phone.sync()

    phone.server.refuse(next: 1, code: .tooLarge, detail: nil)
    let typed = PageDocument(body: "Account words. And more.", mood: 9)
    _ = try phone.runner.run(SavePage(day: Self.day, document: typed, typedOver: account))
    phone.sync()
    let refused = try Self.room(phone).page(on: Self.day)
    #expect(refused.document == typed)
    #expect(refused.typedOver == account)
    #expect(refused.refusals.count == 1 && refused.backup == .refused)

    _ = try phone.runner.run(SavePage(day: Self.day, document: refused.document, typedOver: refused.typedOver))
    phone.sync()
    let kept = try phone.runner.read(Journal.scope) { try JournalRoom($0, refused: []).page(on: Self.day) }
    #expect(kept.document == typed && kept.backup == .backedUp)
  }

  @Test func wordsOfARefusedSaveGoWithTheNextOneThoughASaveTypedOverThemStillDrawsThem() throws {
    let phone = Self.phone()
    let account = PageDocument(body: "Account words.")
    _ = try phone.runner.run(SavePage(day: Self.day, document: account, typedOver: PageDocument()))
    phone.sync()

    phone.server.refuse(next: 1, code: .tooLarge, detail: nil)
    let first = PageDocument(body: "Account words. Refused.")
    _ = try phone.runner.run(SavePage(day: Self.day, document: first, typedOver: account))
    phone.sync()
    _ = try phone.runner.run(SavePage(day: Self.day, document: PageDocument(body: "Second. Account words. Refused."), typedOver: first))

    let shown = try Self.room(phone).page(on: Self.day)
    #expect(shown.document.body == "Second. Account words. Refused.")
    _ = try phone.runner.run(SavePage(day: Self.day, document: PageDocument(body: "Third. " + shown.document.body), typedOver: shown.typedOver))
    phone.sync()
    #expect(try Self.documents([phone, phone.device()]).first == [PageDocument(body: "Third. Second. Account words. Refused.")])
  }

  // The person typed on while the first save was on its way, so the second, typed over it, draws the words the account refused:
  // a save of the page as it shows then writes none of them, with an answer beside them or alone.
  @Test func aSaveOfWordsTheDeviceDrawsAlreadyLeavesThoseARefusedSaveHeldToTheNextOne() throws {
    let phone = Self.phone()
    phone.sync()
    phone.server.refuse(next: 1, code: .tooLarge, detail: nil)
    let first = PageDocument(body: "Morning.")
    _ = try phone.runner.run(SavePage(day: Self.day, document: first, typedOver: PageDocument()))
    phone.sync()
    _ = try phone.runner.run(SavePage(day: Self.day, document: PageDocument(body: "Morning. Evening."), typedOver: first))
    let shown = try Self.room(phone).page(on: Self.day)
    #expect(shown.document.body == "Morning. Evening." && shown.refusals.count == 1)

    let drawn = { try phone.runner.read(Journal.scope) { try PageDocument.drawn($0, on: Self.day) } }
    let asItStands = PageEdit(shown.document, typedOver: shown.typedOver)
    let answered = PageEdit(PageDocument(body: shown.document.body, mood: 4), typedOver: shown.typedOver)
    #expect(try asItStands.isDrawn(in: drawn()) && answered.isDrawn(in: drawn()))
    guard case .unchanged = try phone.runner.run(SavePage(day: Self.day, document: asItStands.document, typedOver: asItStands.typedOver)),
          case .committed = try phone.runner.run(SavePage(day: Self.day, document: answered.document, typedOver: answered.typedOver)) else {
      Issue.record("The page as it stands was written, or its answer was not")
      return
    }
    phone.sync()
    #expect(try drawn() == PageDocument(body: "Evening.", mood: 4))
    #expect(try Self.room(phone).page(on: Self.day).document == PageDocument(body: "Evening.\n\nMorning.", mood: 4))

    let next = PageEdit(PageDocument(body: "Morning. Evening. Night.", mood: 4), typedOver: shown.typedOver)
    #expect(try !next.isDrawn(in: drawn()))
    _ = try phone.runner.run(SavePage(day: Self.day, document: next.document, typedOver: next.typedOver))
    phone.sync()
    #expect(try drawn() == PageDocument(body: "Morning. Evening. Night.", mood: 4))
  }

  // Taking a refused save's words away is a change the device does not draw already; an edit of answers alone changes no words.
  @Test func anEditOfNoWordsAndOneThatChangesThemAreNotDrawnAlready() {
    let page = PageDocument(body: "Morning.", mood: 3)
    let refused = PageDocument(body: "Morning. Evening.", mood: 3)
    #expect(!PageEdit(page, typedOver: page).isDrawn(in: page))
    #expect(!PageEdit(PageDocument(body: "Morning.", mood: 4), typedOver: page).isDrawn(in: page))
    #expect(!PageEdit(refused, typedOver: page).isDrawn(in: page))
    #expect(PageEdit(refused, typedOver: page).isDrawn(in: PageDocument(body: "Morning. Evening.")))
    #expect(!PageEdit(PageDocument(body: "Caf\u{E9}"), typedOver: PageDocument()).isDrawn(in: PageDocument(body: "Cafe\u{301}")))
  }

  // A page is its bytes: one character spelled in two ways is two different pages, which == on strings does not say.
  @Test func aPageDiffersWhereItsBytesDo() {
    let page = PageDocument(body: "Caf\u{E9}", mood: 3, energy: 4, source: "typed")
    let respelled = PageDocument(body: "Cafe\u{301}", mood: 3, energy: 4, source: "typed")
    let another = PageDocument(body: "Tea", mood: nil, energy: 5, source: "spoken")

    #expect(page == PageDocument(body: "Caf\u{E9}", mood: 3, energy: 4, source: "typed"))
    #expect(page != respelled)
    #expect(respelled.changed(from: page) == ["body"])
    #expect(another.changed(from: page) == ["body", "mood", "energy", "source"])
  }

  // R-16: a delete made on one phone takes the words it saw, and those another phone wrote stand, whichever came first.
  @Test(arguments: [true, false]) func aDeleteTakesOnlyTheWordsItSaw(deletedFirst: Bool) throws {
    let phone = Self.phone(), other = phone.device()
    let page = PageDocument(body: "Morning.")
    _ = try phone.runner.run(SavePage(day: Self.day, document: page, typedOver: PageDocument()))
    phone.sync()

    let write = { _ = try other.runner.run(SavePage(day: Self.day, document: PageDocument(body: "Morning. Evening."), typedOver: page)) }
    if !deletedFirst {
      try write()
      phone.advance(ms: 1_000)
    }
    _ = try phone.runner.run(DeletePage(day: Self.day))
    if deletedFirst {
      phone.advance(ms: 1_000)
      try write()
    }
    phone.sync()
    #expect(try Self.documents([phone]) == [[PageDocument(body: "Evening.")]])
  }

  // A text write names the text it was typed over, or that text's version where it was the account's own.
  @Test func theWordsAndAnswersOfARefusedSaveStandInThePageThatCameAfterIt() throws {
    let page = PageDocument(body: "Account words.", mood: 3)
    let shown = { (change: JSON, confirmed: TextState?) throws -> PageDocument in
      var row = try change.asObject()
      row["t"] = "page"
      row["id"] = "2026-10-01"
      return try PageEdit.refused(Delta(json: .object(row)), confirmed: confirmed, page: page).joinedTo(page)
    }

    let early = try shown(["f": ["mood": [.null, "1:0:a"]], "x": ["body": ["text": "Early words.", "base": ["text": ""]]]], nil)
    #expect(early == PageDocument(body: "Account words.\n\nEarly words."))

    let more = try shown(["x": ["body": ["text": "Account words. And more.", "base": ["rev": 4]]]], TextState(text: "Account words.", rev: 4, merged: false))
    #expect(more == PageDocument(body: "Account words. And more.", mood: 3))

    let answer = try shown(["f": ["energy": [9, "1:0:a"]]], nil)
    #expect(answer == PageDocument(body: "Account words.", mood: 3, energy: 9))
  }

  @Test func aDayWrittenSignedOutWaitsAsOneWriteAndJoinsTheAccountsPageOnce() throws {
    let elsewhere = try Device()
    var server = ModelServer(registry: Journal.registry, rules: JournalServerRules(), state: ServerState(epoch: "ep-1", accounts: ["A": "Ann"]))
    try elsewhere.signIn()
    _ = try elsewhere.runner.run(SavePage(day: Self.day, document: PageDocument(body: "Account words.", mood: 7), typedOver: PageDocument()))
    try elsewhere.push(&server)

    let phone = try Device()
    let first = PageDocument(body: "Up early.")
    let second = PageDocument(body: "Up early. Then tea.", energy: 5)
    _ = try phone.runner.run(SavePage(day: Self.day, document: first, typedOver: PageDocument()))
    _ = try phone.runner.run(SavePage(day: Self.day, document: second, typedOver: first))
    #expect(Set(try phone.outbox().map(\.gestureId)).count == 1)
    #expect(try phone.runner.read(Journal.scope) { try JournalRoom($0, refused: []).days.map(\.document) } == [second])

    try phone.signIn()
    try phone.push(&server)
    try phone.pull(&server)
    let joined = PageDocument(body: "Account words.\n\nUp early. Then tea.", mood: 7, energy: 5)
    #expect(try phone.runner.read(Journal.scope) { try JournalRoom($0, refused: []).days.map(\.document) } == [joined])
  }

  @Test func aPageDeletedSignedOutLeavesNoWordsToSend() throws {
    let phone = try Device()
    _ = try phone.runner.run(SavePage(day: Self.day, document: PageDocument(body: "Words", mood: 4), typedOver: PageDocument()))
    phone.clock.advance(ms: 86_400_000)
    _ = try phone.runner.run(DeletePage(day: Self.day))

    #expect(try phone.outbox().flatMap(\.intent.deltas).map(\.key.type) == ["journalState"])
    let room = try phone.runner.read(Journal.scope) { try JournalRoom($0, refused: []) }
    #expect(room.days.isEmpty && room.stance == .empty)
    #expect(room.state.retired == ["placeholder", "privacyLine", "firstPage", "scales"] && !room.keepDue)
  }

  // A journal not read yet says nothing of whether it is empty, and a day answered without writing is no page of the room.
  @Test func theRoomTellsUnreadFromEmptyAndAnAnswerFromAPage() throws {
    let phone = Self.phone()
    let unread = try Self.room(phone.device())
    phone.sync()
    _ = try phone.runner.run(SavePage(day: Self.day, document: PageDocument(mood: 0), typedOver: PageDocument()))
    let answered = try Self.room(phone)

    #expect(unread.stance == .unknown)
    #expect(answered.stance == .empty && answered.days.isEmpty)
    #expect(answered.page(on: Self.day).document == PageDocument(mood: 0))
    #expect(answered.state.retired == ["scales"])
  }

  // Keep waits for the first kept page and nothing else: the scales invitation stays as stored and never holds it back.
  @Test func keepIsOfferedOnceTheFirstPageIsKept() throws {
    let phone = try Device()
    let room = { try phone.runner.read(Journal.scope) { try JournalRoom($0, refused: []) } }
    _ = try phone.runner.run(RetireJournalInvitation("placeholder"))
    let before = try room()

    _ = try phone.runner.run(SavePage(day: Self.day, document: PageDocument(body: "first"), typedOver: PageDocument()))
    let written = try room()

    _ = try phone.runner.run(RetireJournalInvitation("scales"))
    let dismissed = try room()

    #expect([before, written, dismissed].map(\.keepDue) == [false, true, true])
    #expect([before, written, dismissed].map(\.state.retired) == [["placeholder"], ["placeholder", "privacyLine", "firstPage"],
                                                                 ["placeholder", "privacyLine", "firstPage", "scales"]])
  }
}
