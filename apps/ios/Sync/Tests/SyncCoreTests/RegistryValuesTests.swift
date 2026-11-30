import SyncCore
import SyncTesting
import Testing

// A command's arguments rounded at any depth, as a commit sends them; and the checks admission runs, every number on its
// domain's quantum wherever it stands. The corpus pins field values; these pin arguments and the edges it does not.

struct RegistryValuesTests {
  static let gym = try! Registry(json: Corpus.registryFile("gym"))

  static func importing(_ sets: JSON, extra: JSON.Object = [:]) -> Command {
    var args: JSON.Object = ["id": "sess0001", "startedAt": 1_000, "finishedAt": 2_000, "sets": sets]
    for (name, value) in extra.members { args[name] = value }
    return Command(name: "gym.importSession", args: .object(args))
  }

  static func set(weightKg: JSON) -> JSON {
    ["id": "set00001", "exerciseId": "dip", "weightKg": weightKg, "reps": 5, "completedAt": 1_500]
  }

  @Test func aCommandsArgumentsRoundToTheirDomainsQuantaAtAnyDepth() {
    let rounded = Self.gym.rounded(Self.importing([Self.set(weightKg: 60.004), Self.set(weightKg: 72.495), Self.set(weightKg: -0.005)]))
    #expect(rounded == Self.importing([Self.set(weightKg: 60), Self.set(weightKg: 72.5), Self.set(weightKg: -0.01)]))
  }

  // What the registry does not declare is left for admission to refuse: an unknown argument, an argument of another
  // shape, and a command the registry holds no such name of.
  @Test func whatTheRegistryDoesNotDeclareIsLeftAsItIs() {
    let unknown = Self.importing([Self.set(weightKg: 60.004)], extra: ["extra": 1.005])
    #expect(Self.gym.rounded(unknown) == Self.importing([Self.set(weightKg: 60)], extra: ["extra": 1.005]))
    #expect(Self.gym.rounded(Self.importing(["weightKg": 60.004])) == Self.importing(["weightKg": 60.004]))
    let stranger = Command(name: "gym.lift", args: ["weightKg": 60.004])
    #expect(Self.gym.rounded(stranger) == stranger)
  }

  @Test func aNestedNumberIsAdmittedOnlyOnItsQuantum() throws {
    let sets = try #require(Self.gym.command("gym.importSession")?.args.first { $0.name == "sets" })
    #expect(Self.gym.admits([Self.set(weightKg: 60.01)], for: sets))
    #expect(!Self.gym.admits([Self.set(weightKg: 60.004)], for: sets))
    #expect(!Self.gym.admits([Self.set(weightKg: 60.01), Self.set(weightKg: 72.495)], for: sets))
  }

  // §7.4 conformance: an import an older build queued while a set still had its rpe sends every set without it, which the
  // registry retires; an argument it never declared stays, for admission. Conforming again changes nothing.
  @Test func aQueuedImportShedsWhatTheRegistryRetires() throws {
    let older: JSON = ["id": "set00001", "exerciseId": "dip", "weightKg": 60, "reps": 5, "rpe": 8, "completedAt": 1_500]
    let queued = try Intent(json: ["scope": "self/gym", "cmd": Self.importing([older, Self.set(weightKg: 60)], extra: ["effort": "hard"]).json,
                                   "gestureId": "g1"])
    let conformed = Self.gym.conformed(queued)
    #expect(conformed == (try Intent(json: [
      "scope": "self/gym", "cmd": Self.importing([Self.set(weightKg: 60), Self.set(weightKg: 60)], extra: ["effort": "hard"]).json, "gestureId": "g1",
    ])))
    #expect(Self.gym.conformed(conformed) == conformed)
  }

  // A retired name matches by its code units, as the JS reference compares names: KELVIN SIGN is not a retired "K".
  @Test func aRetiredNameMatchesByCodeUnits() throws {
    var json = try Corpus.registryFile("probe").asObject()
    var commands = try json.member("commands").asArray()
    let index = try #require(commands.firstIndex { $0["name"] == "probe.unbranch" })
    var command = try commands[index].asObject(), args = try command.member("args").asObject()
    var input = try args.member("input").asObject(), domain = try input.member("domain").asObject()
    domain["retired"] = ["colour", "K"]
    input["domain"] = .object(domain); args["input"] = .object(input); command["args"] = .object(args); commands[index] = .object(command)
    json["commands"] = .array(commands)
    let registry = try Registry(json: .object(json))
    let intent = try Intent(json: ["scope": "self/probe", "cmd": ["name": "probe.unbranch", "args": ["input": ["title": "T", "\u{212A}": 1, "K": 2]]]])
    #expect(registry.conformed(intent).command?.args["input"] == ["title": "T", "\u{212A}": 1])
  }

  // A pending write sheds only what the registry retires: a field a newer registry added stays, as do a guard on it, a
  // type or command the registry does not declare, and an engine command's fixed arguments. A delta and a guard left
  // with a retired field alone go.
  @Test func aPendingWriteShedsOnlyRetiredNames() throws {
    let probe = try Corpus.probeRegistry()
    let intent = try Intent(json: [
      "scope": "self/probe", "n": 4,
      "d": [["t": "gone", "id": "g0000001", "f": ["mood": ["calm", "1:0:r_aaaaaaaaaaaa"]]],
            ["t": "card", "id": "cardAAAA0001", "born": "1:0:r_aaaaaaaaaaaa", "f": ["title": ["T", "2:0:r_aaaaaaaaaaaa"], "aside": ["A", "2:0:r_aaaaaaaaaaaa"]]],
            ["t": "card", "id": "cardAAAA0002", "f": ["mood": ["calm", "2:0:r_aaaaaaaaaaaa"]]]],
      "guard": [["t": "gone", "id": "g0000001", "field": "mood", "stamp": .null], ["t": "card", "id": "cardAAAA0001", "field": "aside", "stamp": .null],
                ["t": "card", "id": "cardAAAA0001", "field": "mood", "stamp": .null]],
      "cmd": ["name": "probe.restore", "args": ["expectedEpoch": "ep-1", "operations": [
        ["kind": "field", "t": "card", "id": "cardAAAA0001", "slot": ["kind": "field", "name": "mood"]]]]],
    ])
    var sent = intent
    sent.deltas.removeLast(); sent.guards.removeLast()
    #expect(probe.conformed(intent) == sent)
    #expect(probe.conformed(sent) == sent)
    let retired = try Intent(json: ["scope": "self/probe", "cmd": ["name": "probe.retired", "args": ["mood": "calm"]]])
    #expect(probe.conformed(retired) == retired)
  }

  // §7.6: a view draws a pending delta's declared fields and texts only, and a delta of an unknown type as it was written.
  @Test func aViewDrawsADeltasDeclaredFieldsAndTexts() throws {
    let probe = try Corpus.probeRegistry(), stamp: JSON = "3:0:r_aaaaaaaaaaaa"
    let mark = try Delta(json: ["t": "mark", "id": "oak", "f": ["done": [true, stamp], "mood": ["calm", stamp]],
                                "x": ["memo": ["text": "m", "base": ["rev": 0]], "aside": ["text": "a", "base": ["rev": 0]]]])
    #expect(probe.declared(mark) == (try Delta(json: ["t": "mark", "id": "oak", "f": ["done": [true, stamp]],
                                                      "x": ["memo": ["text": "m", "base": ["rev": 0]]]])))
    let unknown = try Delta(json: ["t": "gone", "id": "g0000001", "f": ["mood": ["calm", stamp]]])
    #expect(probe.declared(unknown) == unknown)
  }

  // A number too large to round in doubles stays as it is, and its domain refuses it.
  @Test func aNumberTooLargeToRoundStaysAsItIs() throws {
    let kg = try #require(Self.gym.type("weighin")?.field("kg")?.domain)
    #expect(kg.rounded(1e308) == 1e308)
    #expect(!kg.admits(1e308))
  }
}
