import SwiftUI
import RoadmapDomain

// Roadmap Details (Roadmap · iOS F.20), raised by the title menu: a large sheet with its own stack that holds what a
// person seldom asks of a roadmap. Its name and the folder it is in (FI.10), once the person has one; its guide, its
// kinds and its Activity, each a page pushed inside the sheet; the order of Up next and Locked; Paste Steps and Export;
// and Delete Roadmap, which asks on its row. A roadmap gone into is named and deleted where it stands and is where its
// root is, so it has none of the three here.
struct RoadmapDetails: View {
  @Bindable var details: DetailsSheet
  // Signed out the guide is the phone's alone, so no footer says who else reads it.
  let signedIn: Bool
  @FocusState private var naming: Bool

  var body: some View {
    let roadmap = details.room
    NavigationStack(path: $details.path) {
      Group {
        if let open = details.open { form(open) }
      }.frame(maxWidth: .infinity, maxHeight: .infinity)
        .background { RoadmapPalette.canvas.ignoresSafeArea() }
        .navigationTitle("Roadmap Details").navigationBarTitleDisplayMode(.inline)
        .toolbar {
          ToolbarItem(placement: .cancellationAction) {
            SheetClose(word: "Done") { details.close() }.accessibilityIdentifier("roadmap-details-close")
          }
        }.roomBar(.roadmap)
        .navigationDestination(for: DetailsSheet.Page.self) { page in
          switch page {
          case .guide: if let guide = details.guide { RoadmapGuide(sheet: guide, signedIn: signedIn) }
          case .kinds: KindsList(sheet: details.kinds, path: $details.path) { .kind($0) }
          case .kind(let subject): RoadmapKindPage(sheet: details.kinds, subject: subject)
          case .activity: RoadmapActivity(roadmap: roadmap)
          }
        }
    }.tint(RoadmapPalette.accent).presentationDetents([.large]).presentationDragIndicator(.visible)
      .interactiveDismissDisabled(details.holdsWords)
      .modifier(RoadmapExporter(roadmap: roadmap))
  }

  func form(_ open: RoadmapModel.OpenRoadmap) -> some View {
    let roadmap = details.room
    let root = roadmap.root === roadmap
    return Form {
      if root {
        Section {
          LabeledContent("Name") {
            TextField("Name", text: $details.name, prompt: Text("Untitled roadmap")).focused($naming).submitLabel(.done)
              .onSubmit { details.commitName() }.accessibilityIdentifier("roadmap-details-name")
          }
          if !roadmap.folders.listed.isEmpty { folder(of: open.listed) }
        }.listRowBackground(RoadmapPalette.card)
      }
      Section {
        NavigationLink(value: DetailsSheet.Page.guide) { guide(above: open.guidesAbove.count) }.accessibilityIdentifier("roadmap-details-guide")
        NavigationLink(value: DetailsSheet.Page.kinds) { label("Kinds", "paintpalette") }.accessibilityIdentifier("roadmap-details-kinds")
        NavigationLink(value: DetailsSheet.Page.activity) { label("Activity", "clock.arrow.circlepath") }.accessibilityIdentifier("roadmap-details-activity")
      }.listRowBackground(RoadmapPalette.card)
      Section {
        // Each order is tagged by the ForEach's id: a `tag` here leaves the room's type holding SwiftUI's client-emitted
        // `tag`, which a Release test bundle cannot link against.
        Picker("Order", selection: Binding(get: { roadmap.reading.sort }, set: { roadmap.reading.pick($0) })) {
          ForEach([BoardQuery.Sort.roadmap, .newest, .oldest], id: \.self) { sort in Text(sort.title) }
        }.pickerStyle(.menu).foregroundStyle(RoadmapPalette.ink).tint(RoadmapPalette.inkDim).accessibilityIdentifier("roadmap-details-order")
      }.listRowBackground(RoadmapPalette.card)
      Section {
        Button { roadmap.pasteFromDetails() } label: { label("Paste Steps", "list.clipboard") }
          .modifier(RefusedHere(roadmap: roadmap, control: .pastedSteps)).accessibilityIdentifier("roadmap-details-paste")
        Button { roadmap.export() } label: {
          HStack {
            label("Export", "doc.text").frame(maxWidth: .infinity, alignment: .leading)
            DoorChevron(room: .roadmap)
          }
        }.accessibilityIdentifier("roadmap-details-export")
      }.listRowBackground(RoadmapPalette.card)
      if root {
        Section {
          Button(role: .destructive) { roadmap.askDelete(open.listed, from: .details) } label: {
            Label { Text("Delete Roadmap") } icon: { Image(systemName: "trash").foregroundStyle(RoomColors.destructive) }
          }.tint(RoomColors.destructive).modifier(DeleteRoadmapQuestion(roadmap: roadmap, from: .details)).accessibilityIdentifier("roadmap-details-delete")
        }.listRowBackground(RoadmapPalette.card)
      }
    }.scrollContentBackground(.hidden).contentMargins(.top, RoomSpace.related, for: .scrollContent)
      .onChange(of: naming) { _, naming in if !naming { details.commitName() } }
  }

  // The folders by name, then none, each tagged by the ForEach's id as the orders are.
  func folder(of listed: ListedRoadmap) -> some View {
    let folders = details.room.folders
    let chosen = Binding(get: { listed.folder }, set: { folders.file(listed, in: $0, from: .details) })
    return Picker("Folder", selection: chosen) {
      ForEach(folders.listed.map { Optional($0.id) } + [nil], id: \.self) { id in
        if let folder = folders.folder(id) { Text(folder.name) } else { Text("No Folder") }
      }
    }.pickerStyle(.menu).foregroundStyle(RoadmapPalette.ink).tint(RoadmapPalette.inkDim).accessibilityIdentifier("roadmap-details-folder")
  }

  // Guide, or Guides with a stack of books while guides from above apply, its spoken label counting them (08.5).
  @ViewBuilder func guide(above: Int) -> some View {
    if above > 0 { label("Guides", "books.vertical").accessibilityLabel(GuideSheet.spoken(above: above)) }
    else { label("Guide", "book.closed") }
  }

  func label(_ title: LocalizedStringKey, _ symbol: String) -> some View {
    Label { Text(title).foregroundStyle(RoadmapPalette.ink) } icon: { Image(systemName: symbol).foregroundStyle(RoadmapPalette.accent) }
  }
}

extension BoardQuery.Sort {
  var title: LocalizedStringResource {
    switch self {
    case .roadmap: "Roadmap Order"
    case .newest: "Newest First"
    case .oldest: "Oldest First"
    }
  }
}
