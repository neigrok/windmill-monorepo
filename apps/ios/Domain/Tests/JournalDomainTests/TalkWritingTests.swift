import DomainKit
import DomainKitTesting
import JournalDomain
import SyncAPI
import SyncCore
import SyncModelServer
import SyncSchema
import SyncTesting
import Testing

struct TalkWritingTests {
  @Test(arguments: try Contract.vectors("journal/talk/saves.json"))
  func save(_ vector: Vector) throws {
    let input = try vector.input.member("input")
    guard try vector.input.member("action").asString() == "SaveSpoken" else { throw ContractError("\(vector): no Talk action of that name") }
    try input.asObject().expectKeys(required: ["day", "body", "source", "mark", "whilePage"], optional: ["typedOver"])
    let save = SaveSpoken(day: try JournalRulesTests.day(input), body: try input.member("body").isNull ? nil : input.member("body").asString(),
                          source: try input.member("source").asString(),
                          mark: try input.member("mark").isNull ? nil : TalkMark(json: input.member("mark")),
                          whilePage: try input.member("whilePage").isNull ? nil : input.member("whilePage").asString(),
                          typedOver: try input["typedOver"].map(PageDocument.init(json:)))
    let same = try JournalRulesTests.decision(save, vector, result: { .of($0) }) == vector.expect
    #expect(same, "\(vector)")
  }

  // §5.3: a page shown while words arrive carries the page as saved: its settled words after the page's head, or the page as
  // it was while none has settled.
  @Test func aShownPageCarriesThePageAsSaved() {
    let arriving = Passage(after: "Up early.\n", parts: [[Passage.Words("Then tea", unsettled: true)]]).shown
    let settledAfter = Passage(after: "Up early.\n", parts: [[Passage.Words("Then tea", unsettled: true), Passage.Words("At home.")]]).shown
    let acrossSessions = Passage(after: "", parts: [[Passage.Words("Walked to the river.")], [Passage.Words("Rain", unsettled: true)]]).shown

    let pages = [arriving, settledAfter, acrossSessions].map { [$0.text, $0.saved] }
    #expect(pages == [["Up early.\n\nThen tea", "Up early.\n"], ["Up early.\n\nThen tea At home.", "Up early.\n\nAt home."],
                      ["Walked to the river. Rain", "Walked to the river."]])
  }

  // A phone signed in with its first page still in a pending claim: each save lands page and mark in one commit, and Undo's guard reads the claim's page, which the drawn record does not hold.
  @Test func aTakeOverAPendingClaimSavesItsWordsAndItsUndoThroughTheEngine() throws {
    let phone = try JournalDomainTests.Device()
    let day = JournalDomainTests.day
    _ = try phone.runner.run(SavePage(day: day, document: PageDocument(body: "Up early.\n")))
    try phone.bind()
    var talk = Talk()
    var minted = ["AAAAAAAAAAAAAAAAAAAAAA"][...]
    func step(_ input: TakeInput) throws -> HeldPage {
      phone.clock.advance(ms: 100)
      let held = try phone.runner.read(Journal.scope, HeldPage.init)
      for save in talk.step(input, at: phone.clock.nowMs(), offsetSeconds: 0, held: held, minting: { minted.popFirst() ?? "" }).saves {
        guard case .committed = try phone.runner.run(save) else { throw ContractError("a save of the take did not commit") }
      }
      return try phone.runner.read(Journal.scope, HeldPage.init)
    }
    let mark = { (page: String, bytesSaved: Int) -> JSON in
      ["day": .string(day.text), "bytesBefore": 9, "pageDigest": .string(TalkMark.digest(of: page)),
       "sessions": [["callId": "AAAAAAAAAAAAAAAAAAAAAA", "bytesSaved": JSON(bytesSaved), "heardAt": JSON(phone.clock.nowMs())]]]
    }
    let spoken = "Up early.\n\nWalked to the river."
    let pressed = try step(.press)
    let pressedMarksTheTake = pressed.page == PageDocument(body: "Up early.\n") && pressed.mark?.json == mark("Up early.\n", 0)
    _ = try step(.heard(callId: "AAAAAAAAAAAAAAAAAAAAAA", .started))
    let settled = try step(.heard(callId: "AAAAAAAAAAAAAAAAAAAAAA", .turn(1, text: "Walked to the river.")))
    let turnSavesPageAndMark = settled.page == PageDocument(body: spoken, source: "spoken") && settled.mark?.json == mark(spoken, 20)
    let drawnKeepsTheClaim = try phone.runner.read(Journal.scope) { try $0.repository(Page.self).find(ID(day), in: .drawn)?.document } == PageDocument(body: "Up early.\n")
    _ = try step(.end)
    let ended = try step(.heard(callId: "AAAAAAAAAAAAAAAAAAAAAA", .ended(code: nil, text: "Walked to the river.")))
    let endClearsTheMark = ended.page == PageDocument(body: spoken, source: "spoken") && ended.mark == nil
    let undone = try step(.undo)
    let claimed = try phone.pending().map(\.latest)
    let undoReturnsThePage = undone.page == PageDocument(body: "Up early.\n") && undone.mark == nil && claimed == [PageDocument(body: "Up early.\n")]
    #expect(pressedMarksTheTake)
    #expect(turnSavesPageAndMark)
    #expect(drawnKeepsTheClaim)
    #expect(endClearsTheMark)
    #expect(undoReturnsThePage)
  }

  // A page read only after the press, before the take's first settled turn or after it, is the account's own: the take's words join
  // it once. Told that a step's save was lost after its page was written, the take still knows the page it joined for its own save.
  @Test(arguments: [true, false]) func wordsSpokenOnADayNotReadYetJoinThePageTheAccountHoldsOnce(_ readBeforeTheFirstTurn: Bool) throws {
    let elsewhere = SteppedEngine(registry: SyncSchema.registry, startMs: JournalDomainTests.now, account: "A",
      rules: ComposedServerRules.windmill(registry: SyncSchema.registry),
      deviceHooks: DeviceHooks(commandResultWrites: JournalWriting.resultWrites, pendingWork: JournalWriting.pendingWork))
    let account = ActionRunner(replica: elsewhere.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0))
    elsewhere.sync()
    _ = try account.run(SavePage(day: JournalDomainTests.day, document: PageDocument(body: "Account words.", mood: 7)))
    elsewhere.sync()

    let device = elsewhere.device()
    let here = ActionRunner(replica: device.replica, registry: SyncSchema.registry, zone: FixedZone(offsetSeconds: 0))
    var talk = Talk()
    func step(_ input: TakeInput) throws -> PageDocument? {
      elsewhere.advance(ms: 100)
      let (at, held) = try here.read(Journal.scope) { (at: $0.moment.now.ms, held: try HeldPage($0)) }
      for save in talk.step(input, at: at, offsetSeconds: 0, held: held, minting: { "AAAAAAAAAAAAAAAAAAAAAA" }).saves {
        guard case .committed = try here.run(save) else { throw ContractError("a save of the take did not commit") }
      }
      return try here.read(Journal.scope, HeldPage.init).page
    }
    func read() throws {
      elsewhere.sync()
      for claim in try here.read(Journal.scope, { try $0.devices(prefix: "pendingClaim:").members.map { try PendingClaim(json: $0.value) } }) {
        _ = try here.run(ReconcileClaim(day: claim.day, claimId: claim.claimId, unsaved: false))
      }
    }

    let pressed = try step(.press)
    _ = try step(.heard(callId: "AAAAAAAAAAAAAAAAAAAAAA", .started))
    if readBeforeTheFirstTurn { try read() }
    _ = try step(.heard(callId: "AAAAAAAAAAAAAAAAAAAAAA", .turn(1, text: "Walked.")))
    _ = try step(.unsaved)
    if !readBeforeTheFirstTurn { try read() }
    let first = try here.read(Journal.scope, HeldPage.init).page
    let next = try step(.heard(callId: "AAAAAAAAAAAAAAAAAAAAAA", .turn(2, text: "Then soup.")))
    _ = try step(.end)
    let ended = try step(.heard(callId: "AAAAAAAAAAAAAAAAAAAAAA", .ended(code: nil, text: "Walked. Then soup.")))
    try read()

    let page = { (words: String) in PageDocument(body: "Account words.\n\n" + words, mood: 7, source: "spoken") }
    let joinedOnce = [first, next, ended] == [page("Walked."), page("Walked. Then soup."), page("Walked. Then soup.")]
    let accountHoldsBoth = try account.read(Journal.scope, HeldPage.init).page == page("Walked. Then soup.")
    #expect(pressed == nil)
    #expect(joinedOnce)
    #expect(accountHoldsBoth)
  }

  // D12: a recovery's last answer is a guarded write of the page and a clear of the mark; a page another hand changed before they run keeps its words.
  @Test func aRecoverysLastAnswerOverAPageChangedMeanwhileKeepsThePageAndClearsTheMark() throws {
    let phone = try JournalDomainTests.Device()
    try phone.bind()
    let day = JournalDomainTests.day
    let spoken = "Up early.\n\nWalked to the river."
    _ = try phone.runner.run(SavePage(day: day, document: PageDocument(body: spoken, source: "spoken")))
    let mark = TalkMark(day: day.text, bytesBefore: 9, pageDigest: TalkMark.digest(of: spoken),
                        sessions: [TalkMark.Session(callId: "AAAAAAAAAAAAAAAAAAAAAA", bytesSaved: 20, heardAt: phone.clock.nowMs())])
    _ = try phone.runner.run(SaveSpoken(day: day, body: nil, mark: mark))
    var talk = Talk()
    phone.clock.advance(ms: 100)
    let recovering = talk.step(.recover, at: phone.clock.nowMs(), offsetSeconds: 0, held: try phone.runner.read(Journal.scope, HeldPage.init)) { "" }
    phone.clock.advance(ms: 100)
    let answered = talk.step(.result(callId: "AAAAAAAAAAAAAAAAAAAAAA", .message(text: "Walked to the river. Cold water.")), at: phone.clock.nowMs(),
                             offsetSeconds: 0, held: try phone.runner.read(Journal.scope, HeldPage.init)) { "" }
    let typed = spoken + " And home."
    _ = try phone.runner.run(SavePage(day: day, document: PageDocument(body: typed, source: "spoken")))
    var outcomes: [String] = []
    for save in answered.saves {
      switch try phone.runner.run(save) {
      case .committed: outcomes.append("committed")
      case .unchanged: outcomes.append("unchanged")
      case .refused: outcomes.append("refused")
      }
    }
    let after = try phone.runner.read(Journal.scope, HeldPage.init)
    let readsOne = recovering.do.count == 1 && recovering.phase == .recovering
    let theWordsStandAndTheMarkGoes = after.page == PageDocument(body: typed, source: "spoken") && after.mark == nil
    #expect(readsOne)
    #expect(outcomes == ["unchanged", "committed"])
    #expect(theWordsStandAndTheMarkGoes)
    #expect(talk.recovery?.recovered?.cause == .recovered && talk.recovery?.recovered?.answered == 1)
  }
}
