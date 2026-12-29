import SwiftUI
import RoadmapDomain

// Move to Folder (Roadmap · iOS FI.7), raised by a roadmap's row: the folders by name and none, the one it is in checked, and
// under them a new folder, made with the roadmap in it. A choice is written at once and closes the sheet.
struct MoveRoadmap: View {
  let folders: RoomFolders
  let roadmap: ListedRoadmap

  var body: some View {
    let current = folders.folder(roadmap.folder)?.id
    NavigationStack {
      List {
        Section {
          ForEach(folders.listed, id: \.id) { folder in choice(Text(verbatim: folder.name), "folder", chosen: folder.id == current, files: folder.id) }
          choice(Text("No Folder"), "tray", chosen: current == nil, files: nil)
        }.listRowBackground(RoadmapPalette.card)
        Section {
          Button { folders.nameNew(filing: roadmap, from: .move) } label: { label(Text("New Folder…"), "plus") }.accessibilityIdentifier("roadmap-move-new")
        }.listRowBackground(RoadmapPalette.card)
      }.listStyle(.insetGrouped).listSectionSpacing(RoomSpace.panel).scrollContentBackground(.hidden)
        .contentMargins(.top, RoomSpace.related, for: .scrollContent)
        .background { RoadmapPalette.canvas.ignoresSafeArea() }
        .navigationTitle("Move to Folder").navigationBarTitleDisplayMode(.inline)
        .toolbar {
          ToolbarItem(placement: .cancellationAction) { SheetClose(word: "Cancel") { folders.moving = nil }.accessibilityIdentifier("roadmap-move-close") }
        }.roomBar(.roadmap)
        .modifier(FolderNameAlert(folders: folders, overMove: true))
    }.tint(RoadmapPalette.accent).presentationDetents([.medium, .large]).presentationDragIndicator(.visible)
  }

  func choice(_ name: Text, _ symbol: String, chosen: Bool, files folder: String?) -> some View {
    Button { folders.file(roadmap, in: folder, from: .move) } label: {
      HStack {
        label(name, symbol).frame(maxWidth: .infinity, alignment: .leading)
        if chosen { Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(RoadmapPalette.accent).accessibilityHidden(true) }
      }
    }.accessibilityAddTraits(chosen ? .isSelected : []).accessibilityIdentifier("roadmap-move-folder")
  }

  func label(_ name: Text, _ symbol: String) -> some View {
    Label { name.foregroundStyle(RoadmapPalette.ink) } icon: { Image(systemName: symbol).foregroundStyle(RoadmapPalette.accent) }
  }
}
