import SwiftUI
import DomainKit
import GymDomain

enum MovementPickerOptions {
  static let catalogueUnread = String(localized: "The catalog didn’t load. It comes back when you have signal.")
  static let openers: [ID<Exercise>] = [ID("back-squat"), ID("bench-press"), ID("deadlift"),
                                      ID("overhead-press"), ID("barbell-row"), ID("chin-up")]

  struct Row: Identifiable, Equatable {
    let exercise: Exercise
    let meta: String?
    let alias: String?
    let selected: Bool
    var id: ID<Exercise> { exercise.id }
    var line: String {
      [MovementEquipment(exercise).title, alias.map { String(localized: "was “\($0)”", comment: "A movement's former name") }, meta].compactMap { $0 }.joined(separator: " · ")
    }
  }

  // `create` is the query as a new movement's name, offered while no movement or former name is exactly it.
  struct Result: Equatable {
    let six: [Row]
    let matches: [Row]
    let unread: String?
    let create: String?
  }

  static func mostTrained(catalogue: [Exercise], log: TrainingLog?) -> [ID<Exercise>] {
    let finished = log?.firstPullComplete == true ? Array((log?.drawnSessions ?? []).filter { !$0.isOpen }.prefix(50)) : []
    var counts: [ID<Exercise>: Int] = [:]
    for session in finished {
      for id in Set((log?.sets(session: session.id) ?? []).map(\.exerciseId)) { counts[id, default: 0] += 1 }
    }
    let ranked = catalogue.enumerated().filter { counts[$0.element.id, default: 0] > 0 }.sorted {
      let left = counts[$0.element.id, default: 0], right = counts[$1.element.id, default: 0]
      return left == right ? $0.offset < $1.offset : left > right
    }.prefix(6).map(\.element.id)
    let available = Set(catalogue.map(\.id))
    return Array((ranked + openers.filter { available.contains($0) && !ranked.contains($0) }).prefix(6))
  }

  static func firstSession(log: TrainingLog?, routines: [Routine], readFailed: Bool) -> Bool {
    guard !readFailed, let log, log.firstPullComplete else { return false }
    return log.drawnSessions.allSatisfy(\.isOpen) && routines.isEmpty
  }

  static func matching(query: String, catalogue: [Exercise], selected: Set<ID<Exercise>>,
                       log: TrainingLog?, featured: [ID<Exercise>]? = nil, readFailed: Bool = false) -> Result {
    let term = NameField.movement.trimmed(query).lowercased()
    let featured = term.isEmpty ? featured ?? mostTrained(catalogue: catalogue, log: log) : []
    // A logged movement adds its last effort and when, bodyweight alone as its reps; before its first log the equipment says enough.
    let makeRow = { (exercise: Exercise, alias: String?) -> Row in
      var meta: String?
      if let log, case let last = log.lastTime(for: exercise.id), let set = last.sets.last, let session = last.session {
        let effort = Equipment(exercise.equipment) == .bodyweight && set.weightKg == 0 ? GymCount.of(set.reps, .rep) : GymReadout.effort(weightKg: set.weightKg, reps: set.reps)
        meta = "\(effort) · \(GymReadout.ago(session.startedAt, now: log.moment.now, zone: log.moment.zone))"
      }
      return Row(exercise: exercise, meta: meta, alias: alias, selected: selected.contains(exercise.id))
    }
    let six = featured.compactMap { id in catalogue.first { $0.id == id }.map { makeRow($0, nil) } }
    let rest = catalogue.filter { exercise in !six.contains { $0.id == exercise.id } }.compactMap { exercise -> Row? in
      if term.isEmpty || exercise.name.lowercased().contains(term) { return makeRow(exercise, nil) }
      guard let alias = exercise.aliases.first(where: { $0.lowercased().contains(term) }) else { return nil }
      return makeRow(exercise, alias)
    }
    let matches = term.isEmpty ? rest : Array(rest.prefix(7))
    let unread = readFailed || catalogue.isEmpty ? catalogueUnread : nil
    let exact = catalogue.contains { ([$0.name] + $0.aliases).contains { NameField.movement.trimmed($0).lowercased() == term } }
    return Result(six: six, matches: matches, unread: unread,
                  create: term.isEmpty || exact || unread != nil ? nil : NameField.movement.taken(from: query))
  }
}

struct MovementPickerRanking {
  private(set) var ids: [ID<Exercise>]?

  mutating func capture(catalogue: [Exercise], log: TrainingLog?) {
    guard ids == nil, !catalogue.isEmpty, let log, log.firstPullComplete,
          log.drawnSessions.contains(where: { !$0.isOpen }) else { return }
    ids = MovementPickerOptions.mostTrained(catalogue: catalogue, log: log)
  }
}

struct MovementCreationDraft: Identifiable {
  let id: ID<Exercise>
  var name: String
  var equipment = Equipment.barbell.rawValue
  var loadCount = 2
  var sets: [SetTarget]?
  var refusal: String?

  var exercise: Exercise {
    Exercise(id: id, name: NameField.movement.trimmed(name), pattern: "isolation", equipment: equipment,
             stepKg: ExerciseRules.defaultStepKg(equipment: equipment), loadCount: loadCount)
  }

  var problem: String? {
    if let problem = NameField.movement.problem(name) { return problem }
    if !MovementEquipment.choices.contains(equipment) { return String(localized: "check the movement name and equipment") }
    return nil
  }

  // A draft reopens as the owner left it; a nameless one takes the search it opens from.
  mutating func takeQuery(_ query: String) {
    if NameField.movement.trimmed(name).isEmpty { name = NameField.movement.taken(from: query) }
  }
}

extension GymModel {
  func createMovement(_ draft: inout MovementCreationDraft) -> RoutineEntry? {
    if let problem = draft.problem { draft.refusal = problem; return nil }
    guard let outcome = run(CreateExercise(draft.exercise)), outcome.refusal == nil else {
      draft.refusal = error ?? String(localized: "The movement wasn’t created. Try again.")
      return nil
    }
    draft.refusal = nil
    return RoutineEntry(exerciseId: draft.id, sets: draft.sets)
  }
}

struct MovementPicker: View {
  // Where the picker opens decides its title, what a row does and what a created movement joins.
  // A swap names the movement whose place the chosen one takes (03.31).
  enum Purpose: Equatable {
    case routine, workout, swap(String)

    var title: String {
      switch self {
      case .routine: String(localized: "Add movement")
      case .workout: String(localized: "Next movement")
      case .swap(let movement): String(localized: "Swap \(movement)")
      }
    }
    var screen: String { self == .routine ? "routine_movement" : "movement" }
  }

  let gym: GymModel
  let purpose: Purpose
  let selected: Set<ID<Exercise>>
  let onSelect: (RoutineEntry) -> Void
  let onBuildRoutine: (() -> Void)?
  // The routine editor makes a movement on its own form, from the search as typed; the workout's picker makes one here.
  let onCreate: ((String) -> Void)?
  let onCancel: (() -> Void)?
  @Environment(\.dismiss) var dismiss
  @State var query = ""
  @FocusState private var searchFocused: Bool
  @State var ranking = MovementPickerRanking()
  @State var creation: MovementCreationDraft?
  @State var creationOpen = false
  @State private var pickingAccount: String?
  @State private var pickingAnonymous: Bool

  init(gym: GymModel, purpose: Purpose, selected: Set<ID<Exercise>> = [], onBuildRoutine: (() -> Void)? = nil,
       onCreate: ((String) -> Void)? = nil, onCancel: (() -> Void)? = nil, onSelect: @escaping (RoutineEntry) -> Void = { _ in }) {
    self.gym = gym; self.purpose = purpose; self.selected = selected
    self.onBuildRoutine = onBuildRoutine; self.onSelect = onSelect
    self.onCreate = onCreate; self.onCancel = onCancel
    _pickingAccount = State(initialValue: gym.account); _pickingAnonymous = State(initialValue: gym.isAnonymous)
  }

  var firstSession: Bool { MovementPickerOptions.firstSession(log: gym.log, routines: gym.routines, readFailed: gym.readFailed) }

  // The routine's picker takes the system's place for its search, the foot of the screen on iOS 26 (02L.4); the workout's
  // keeps the bar's drawer (03).
  var placement: SearchFieldPlacement { purpose == .routine ? .automatic : .navigationBarDrawer(displayMode: .always) }

  var body: some View {
    movementList.searchable(text: $query, placement: placement, prompt: "Search movements")
    .searchFocused($searchFocused)
    .accessibilityIdentifier("gym-movement-picker")
    .autocorrectionDisabled()
    .modifier(GymPage())
    .navigationTitle(purpose.title)
    .toolbar {
      ToolbarItem(placement: .cancellationAction) { Button("Cancel") { if let onCancel { onCancel() } else { dismiss() } } }
      if NameField.movement.trimmed(query).isEmpty {
        ToolbarItem(placement: .topBarTrailing) {
          Button("New movement", systemImage: "plus") { create() }.labelStyle(.iconOnly)
            .disabled(gym.accountTransition).accessibilityIdentifier("gym-new-movement")
        }
      }
    }.roomBar(.gym)
    .reachBand { GymTransient(gym: gym) }
    .onAppear {
      ranking.capture(catalogue: gym.catalogue.exercises, log: gym.log)
      gym.telemetry.event("gym_screen_viewed", properties: ["screen": purpose.screen])
    }
    .onChange(of: gym.sessions) { _, _ in ranking.capture(catalogue: gym.catalogue.exercises, log: gym.log) }
    .onChange(of: gym.sets) { _, _ in ranking.capture(catalogue: gym.catalogue.exercises, log: gym.log) }
    .onChange(of: gym.log?.firstPullComplete) { _, _ in ranking.capture(catalogue: gym.catalogue.exercises, log: gym.log) }
    // Presented by its draft, the sheet opens with the draft it was asked for; closing it keeps the draft for the next Create.
    .sheet(item: Binding(get: { creationOpen ? creation : nil }, set: { if $0 == nil { creationOpen = false } })) { draft in
      NavigationStack {
        CreateMovementSheet(gym: gym, draft: Binding(get: { creation ?? draft }, set: { creation = $0 }), purpose: purpose,
                            account: pickingAccount, anonymous: pickingAnonymous, onCreated: onSelect)
      }.modifier(GymPage()).presentationDetents([.medium])
    }
  }

  // Create movement opens with the query as its name: the routine editor's form, or this picker's sheet.
  func create() {
    searchFocused = false
    if let onCreate { onCreate(query); return }
    var draft = creation ?? MovementCreationDraft(id: gym.runner.mint(Exercise.self), name: "")
    draft.takeQuery(query)
    creation = draft; creationOpen = true
  }

  private var movementList: some View {
    let options = MovementPickerOptions.matching(query: query, catalogue: gym.catalogue.exercises, selected: selected,
                                                 log: gym.log, featured: ranking.ids, readFailed: gym.readFailed)
    let unread = gym.readFailed ? nil : options.unread
    return List {
      Group {
        if let unread { Section {} footer: { Text(unread) } }
        if let name = options.create {
          Section {
            Button { create() } label: { Label("Create “\(name)”", systemImage: "plus.circle.fill") }
              .disabled(gym.accountTransition).accessibilityIdentifier("gym-create-movement")
          } footer: { if options.six.isEmpty && options.matches.isEmpty { Text("No movement by that name.") } }
        }
        if !options.six.isEmpty { Section("The six") { ForEach(options.six) { movementRow($0) } } }
        if !options.matches.isEmpty {
          Section(query.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? "All movements" : "Matches") {
            ForEach(options.matches) { movementRow($0) }
          }
        }
        if purpose == .workout && firstSession {
          Section {
            Text("Have a written program? Ask Coach to build it into a routine.")
            if let onBuildRoutine { Button("Build my routine") { dismiss(); onBuildRoutine() }.accessibilityIdentifier("gym-build-written-program") }
          }
        }
      }.listRowBackground(GymPalette.card)
    }.listStyle(.insetGrouped)
  }

  func movementRow(_ row: MovementPickerOptions.Row) -> some View {
    Button {
      onSelect(RoutineEntry(exerciseId: row.id))
    } label: {
      GymRow(title: row.exercise.name, meta: row.line, trailing: row.selected ? .check : nil)
    }
    .disabled(row.selected || gym.accountTransition)
    .accessibilityElement(children: .combine)
    .accessibilityAddTraits(row.selected ? [.isSelected] : [])
    .accessibilityHint(row.selected ? "Already added" : "Add movement")
    .accessibilityIdentifier("gym-movement-\(row.id.record.string ?? "")")
  }
}

struct CreateMovementSheet: View {
  let gym: GymModel
  @Binding var draft: MovementCreationDraft
  let purpose: MovementPicker.Purpose
  let onCreated: (RoutineEntry) -> Void
  let onCancel: (() -> Void)?
  @Environment(\.dismiss) var dismiss
  @FocusState var nameFocused: Bool
  @State var busy = false
  @State private var creatingAccount: String?
  @State private var creatingAnonymous: Bool

  init(gym: GymModel, draft: Binding<MovementCreationDraft>, purpose: MovementPicker.Purpose, account: String?, anonymous: Bool,
       onCancel: (() -> Void)? = nil, onCreated: @escaping (RoutineEntry) -> Void) {
    self.gym = gym; _draft = draft; self.purpose = purpose; self.onCreated = onCreated; self.onCancel = onCancel
    _creatingAccount = State(initialValue: account); _creatingAnonymous = State(initialValue: anonymous)
  }

  var body: some View {
    Form {
      Group {
        Section {
          TextField("Name", text: $draft.name).focused($nameFocused).autocorrectionDisabled().textInputAutocapitalization(.words).onSubmit { nameFocused = false }
            .disabled(busy).accessibilityIdentifier("gym-movement-name")
          if let counter = NameField.movement.counter(draft.name) { Text(counter).font(.caption).foregroundStyle(GymPalette.inkDim) }
          MovementEquipmentPicker(equipment: $draft.equipment, loadCount: $draft.loadCount, identifier: "gym-movement-equipment").disabled(busy)
        }

      }.listRowBackground(GymPalette.card)
    }
    .modifier(GymPage()).accessibilityIdentifier("gym-movement-creation")
    .navigationTitle("Create movement")
    .sheetCommit("Add", identifier: "gym-movement-create-commit",
                 disabled: gym.accountTransition || NameField.movement.trimmed(draft.name).isEmpty, busy: busy,
                 dismiss: { if let onCancel { onCancel() } else { dismiss() } }, commit: add)
    .reachBand {
      GymTransient(gym: gym, message: draft.refusal, dismiss: { draft.refusal = nil }, errorIdentifier: "gym-movement-creation-refusal")
    }
    .interactiveDismissDisabled(busy)
    .holdsWords(!NameField.movement.trimmed(draft.name).isEmpty, discard: { if let onCancel { onCancel() } else { dismiss() } })
    .onAppear { gym.telemetry.event("gym_screen_viewed", properties: ["screen": purpose.screen]) }
    .onChange(of: draft.name) { _, value in draft.name = NameField.movement.capped(value); draft.refusal = nil }
    .onChange(of: draft.equipment) { _, _ in draft.refusal = nil }
  }

  func add() {
    guard creatingAccount == gym.account, creatingAnonymous == gym.isAnonymous else {
      draft.refusal = String(localized: "the account changed while creating"); return
    }
    busy = true; nameFocused = false
    let account = gym.account, anonymous = gym.isAnonymous
    Task { @MainActor in
      await Task.yield()
      guard account == gym.account && anonymous == gym.isAnonymous else {
        draft.refusal = String(localized: "the account changed while creating"); busy = false; return
      }
      let entry = gym.createMovement(&draft)
      busy = false
      if let entry { onCreated(entry) }
    }
  }
}
