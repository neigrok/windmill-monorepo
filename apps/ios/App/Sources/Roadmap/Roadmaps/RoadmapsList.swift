import SwiftUI
import RoadmapDomain

// All Roadmaps (Roadmap · iOS 01.4, FI.1, FI.2, FI.11), pushed on the room's stack: the person's folders by name, each a row
// with how many roadmaps it holds that opens the folder's page, then the roadmaps in none, in the domain's order, the most
// recent first. A person with no folder sees their roadmaps alone. Past eight roadmaps the bar's drawer finds them by name
// through every folder, and + makes a roadmap or a folder.
struct RoadmapsList: View {
  let roadmap: RoadmapModel
  @State private var query = ""
  @State private var searched = false

  var body: some View {
    let folders = roadmap.folders
    let listing = RoadmapListing(roadmap.roadmaps, in: roadmap.account.folders, finding: query)
    return drawer(shown: listing.finds, over: List {
      if !listing.folders.isEmpty {
        Section { ForEach(listing.folders, id: \.folder.id) { FolderRow(folders: folders, folder: $0.folder, count: $0.count) } }
      }
      if !listing.rows.isEmpty {
        Section { ForEach(listing.rows) { RoadmapRow(roadmap: roadmap, row: $0, place: .list) } }
      }
    }
      .listStyle(.insetGrouped).listSectionSpacing(RoomSpace.panel).scrollContentBackground(.hidden)
      .contentMargins(.top, RoomSpace.related, for: .scrollContent)
      .overlay { if !listing.sought.isEmpty && listing.rows.isEmpty { ContentUnavailableView.search(text: query) } })
      .background { RoadmapPalette.canvas.ignoresSafeArea() }
      .tint(RoadmapPalette.accent)
      .navigationTitle("All Roadmaps").navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .topBarTrailing) {
          Menu("New", systemImage: "plus") {
            Group {
              Button("New Roadmap", systemImage: "map") { roadmap.nameRoadmap(from: .list) }.accessibilityIdentifier("roadmap-list-new-roadmap")
              Button("New Folder", systemImage: "folder") { folders.nameNew(from: .list) }.accessibilityIdentifier("roadmap-list-new-folder")
            }.tint(RoadmapPalette.ink)
          }.accessibilityIdentifier("roadmap-list-new")
        }
      }.roomBar(.roadmap)
      .modifier(FolderNameAlert(folders: folders, place: .list))
      .roadmapFoot(roadmap) {}
      .onChange(of: listing.sought.isEmpty) { _, empty in
        guard !empty, !searched else { return }
        searched = true
        roadmap.searchedRoadmaps()
      }
  }

  @ViewBuilder func drawer(shown: Bool, over list: some View) -> some View {
    if shown { list.searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: "Find a roadmap") }
    else { list }
  }
}

// A roadmap's row in All Roadmaps and on a folder's page: its name over how far it is, the open one checked. It opens its
// roadmap on its Board, and slides left for Move, which files it in a folder, and Delete, which asks on the row and leaves
// the list under the room's band.
struct RoadmapRow: View {
  let roadmap: RoadmapModel
  let row: RoadmapListing.Row
  let place: RoadmapModel.Place

  var body: some View {
    let listed = row.listed
    let open = roadmap.shown?.listed.id == listed.id
    return Button { roadmap.open(listed.id, from: place) } label: {
      HStack(spacing: 12) {
        VStack(alignment: .leading, spacing: 2) {
          Text(listed.name).foregroundStyle(RoadmapPalette.ink)
          if let detail = row.detail { Text(detail).font(.footnote).foregroundStyle(RoadmapPalette.inkDim) }
        }.frame(maxWidth: .infinity, alignment: .leading)
        if open { Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(RoadmapPalette.accent).accessibilityHidden(true) }
      }.contentShape(Rectangle())
    }.buttonStyle(.plain)
      .listRowInsets(EdgeInsets(top: 11, leading: RoomSpace.inset, bottom: 11, trailing: RoomSpace.inset))
      .listRowBackground(RoadmapPalette.card)
      .swipeActions(edge: .trailing, allowsFullSwipe: false) {
        Button("Delete", systemImage: "trash", role: .destructive) { roadmap.askDelete(listed, from: place) }.tint(nil)
        Button("Move", systemImage: "folder") { roadmap.folders.move(listed) }.tint(RoadmapPalette.accent)
      }
      .modifier(DeleteRoadmapQuestion(roadmap: roadmap, from: place, row: listed.id))
      .accessibilityElement(children: .combine).accessibilityAddTraits(open ? .isSelected : [])
      .accessibilityIdentifier("roadmap-listed")
  }
}

// What All Roadmaps shows: each folder with how many roadmaps it holds, then the roadmaps in none. Past eight roadmaps in
// all it finds them by name (the web's `SEARCH_THRESHOLD`, `roadmapMatch`: the title holds the words typed, in any case),
// through every folder: the folders leave while words are sought, and each roadmap found says the one it is in.
struct RoadmapListing {
  struct Row: Identifiable {
    let listed: ListedRoadmap
    // The folder the row says the roadmap is in; none where the list already does.
    let folder: String?

    var id: String { listed.id }

    // Its second line: the folder it was found in, then how far it is.
    var detail: String? {
      let parts = [folder, listed.counts?.progress].compactMap { $0 }
      return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }
  }

  static let findsPast = 8

  let finds: Bool
  let sought: String
  let folders: [(folder: Folder, count: Int)]
  let rows: [Row]

  init(_ roadmaps: [ListedRoadmap], in folders: Folders, finding query: String = "") {
    finds = roadmaps.count > Self.findsPast
    sought = finds ? query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() : ""
    guard sought.isEmpty else {
      let sought = self.sought
      self.folders = []
      rows = roadmaps.filter { ($0.title ?? "").lowercased().contains(sought) }.map { Row(listed: $0, folder: folders.readAs($0.folder)?.name) }
      return
    }

    self.folders = folders.listed.map { folder in (folder, roadmaps.count { $0.folder == folder.id }) }
    rows = roadmaps.filter { $0.folder == nil }.map { Row(listed: $0, folder: nil) }
  }
}

// The room's words for a roadmap, the same in the bar, in the title menu, in All Roadmaps, in the delete question and in
// the band.
extension ListedRoadmap {
  var name: String { Self.name(of: title) }

  // A roadmap is named by its title, and one without a title by these words.
  static func name(of title: String?) -> String { title?.nilIfEmpty ?? String(localized: "Untitled roadmap") }
}

// How far a roadmap is, under its name: on its Board and in All Roadmaps with the word, in the title menu without.
extension Counts {
  var progress: String {
    if total == 0 { return String(localized: "No steps yet") }
    return String(localized: "\(done) of \(total) done", locale: .app,
                  comment: "How many are done, of how many: a roadmap's steps under its name, and the steps a step requires")
  }

  var tally: String {
    if total == 0 { return String(localized: "No steps yet") }
    return String(localized: "\(done) of \(total)", locale: .app, comment: "How many of a roadmap's steps are done, of how many, under its name in the title menu")
  }
}
