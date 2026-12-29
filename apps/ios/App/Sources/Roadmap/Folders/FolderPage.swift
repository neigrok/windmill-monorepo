import SwiftUI
import UIKit
import RoadmapDomain

// A folder's page (Roadmap · iOS FI.3, FI.4, FI.6), pushed over All Roadmaps: its name in the bar, its menu and + beside it,
// and its roadmaps in the rows All Roadmaps draws. + makes a roadmap in the folder.
struct FolderPage: View {
  // The folder the page last found, whose name and roadmaps it goes on showing while it leaves the stack once the folder is
  // gone. A generic class here crashes the Release optimizer, as the step page's `LastRead` says.
  final class LastFolder {
    private(set) var folder: Folder?

    func read(_ now: Folder?) -> Folder? {
      if let now { folder = now }
      return folder
    }
  }

  let roadmap: RoadmapModel
  let id: String
  @State private var last = LastFolder()

  var body: some View {
    if let folder = last.read(roadmap.folders.folder(id)) { page(of: folder) }
  }

  func page(of folder: Folder) -> some View {
    let folders = roadmap.folders
    let filed = folders.roadmaps(in: folder)
    return List {
      if !filed.isEmpty {
        Section { ForEach(filed.map { RoadmapListing.Row(listed: $0, folder: nil) }) { RoadmapRow(roadmap: roadmap, row: $0, place: .folder) } }
      }
    }
      .listStyle(.insetGrouped).scrollContentBackground(.hidden).contentMargins(.top, RoomSpace.related, for: .scrollContent)
      .overlay { if filed.isEmpty { empty } }
      .background { RoadmapPalette.canvas.ignoresSafeArea() }
      .tint(RoadmapPalette.accent)
      .navigationTitle(folder.name).navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .topBarTrailing) {
          Menu("More", systemImage: "ellipsis") { FolderMenu(folders: folders, folder: folder, place: .folder) }
            .modifier(DeleteFolderQuestion(roadmap: roadmap, folder: folder.id, from: .folder)).accessibilityIdentifier("roadmap-folder-more")
        }
        if #available(iOS 26.0, *) { ToolbarSpacer(.fixed, placement: .topBarTrailing) }
        ToolbarItem(placement: .topBarTrailing) {
          Button("New Roadmap", systemImage: "plus") { roadmap.nameRoadmap(from: .folder, in: folder.id) }.accessibilityIdentifier("roadmap-folder-new")
        }
      }.roomBar(.roadmap)
      .roadmapFoot(roadmap) {}
  }

  var empty: some View {
    ContentUnavailableView {
      Label { Text("No roadmaps here yet").foregroundStyle(RoadmapPalette.ink) } icon: { Image(systemName: "folder").foregroundStyle(RoadmapPalette.inkDim) }
    } description: {
      Text("Make one with +, or move one here from All Roadmaps.").foregroundStyle(RoadmapPalette.inkDim)
    }
  }
}

// A folder's row in All Roadmaps (FI.1): its name and how many roadmaps it holds. It opens the folder's page, and a long
// press opens the menu that page has. At the accessibility sizes the count stands under the name, as a step's row stacks.
struct FolderRow: View {
  let folders: RoomFolders
  let folder: Folder
  let count: Int
  @Environment(\.dynamicTypeSize) private var typeSize

  var body: some View {
    let name = Text(folder.name).foregroundStyle(RoadmapPalette.ink)
    let holds = Text(count, format: .number.locale(.app)).foregroundStyle(RoadmapPalette.inkDim)
    let symbol = Image(systemName: "folder").foregroundStyle(RoadmapPalette.accent)
    NavigationLink(value: folders.room.stacked(.folder(folder.id))) {
      if typeSize.isAccessibilitySize {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
          symbol.modifier(SymbolColumn())
          VStack(alignment: .leading, spacing: 2) {
            name
            holds
          }.fixedSize(horizontal: false, vertical: true)
        }
      } else {
        LabeledContent { holds } label: { Label { name } icon: { symbol } }
      }
    }.listRowBackground(RoadmapPalette.card)
      .contextMenu { FolderMenu(folders: folders, folder: folder, place: .list) }
      .modifier(DeleteFolderQuestion(roadmap: folders.room, folder: folder.id, from: .list))
      .accessibilityElement(children: .combine)
      .accessibilityLabel(Text(verbatim: folder.name))
      .accessibilityValue(String(localized: "\(count) roadmaps", locale: .app, comment: "How many roadmaps: what Coach read, or what a folder holds"))
      .accessibilityIdentifier("roadmap-folder")
  }
}

// What a folder's page and its row offer on it (FI.4).
struct FolderMenu: View {
  let folders: RoomFolders
  let folder: Folder
  let place: RoadmapModel.Place

  var body: some View {
    Group {
      Button("Rename", systemImage: "pencil") { folders.rename(folder, from: place) }.accessibilityIdentifier("roadmap-folder-rename")
      Button("Guide", systemImage: "book.closed") { folders.openGuide(of: folder, from: place) }.accessibilityIdentifier("roadmap-folder-guide")
    }.tint(RoadmapPalette.ink)
    Divider()
    DestructiveItem(word: "Delete Folder") { folders.askDelete(folder, from: place) }
  }
}

// The system's alert that names a folder (FI.8), over the room's stack, or over the Move sheet where it was asked there. The
// stack holds it, not the page that asked: a folder's page goes with its folder, and an alert it held would stay on screen
// with nothing under it. A name another folder holds brings it back saying so, the words typed kept.
struct FolderNameAlert: ViewModifier {
  @Bindable var folders: RoomFolders
  let overMove: Bool

  func body(content: Content) -> some View {
    let asked = folders.naming.flatMap { ($0.place == .move) == overMove ? $0 : nil }
    return content.alert(asked.map { Self.title(of: $0) } ?? "", isPresented: Binding(get: { asked != nil }, set: { if !$0 { folders.naming = nil } })) {
      TextField("Name", text: Binding(get: { folders.naming?.name ?? "" }, set: { folders.naming?.name = $0 })).accessibilityIdentifier("roadmap-folder-name")
      Button("Cancel", role: .cancel) {}
      Button(asked.map { Self.answer(to: $0) } ?? "") { folders.commitName() }.keyboardShortcut(.defaultAction).disabled(asked?.names != true)
    } message: {
      if let words = asked?.refusal?.words { Text(words) }
    }.onChange(of: asked == nil) { _, closed in
      guard closed else { return }
      Task {
        await Self.leavesTheScreen()
        folders.namingClosed()
      }
    }
  }

  // The system lets an alert go before it has left the screen, and one asked for meanwhile is never shown. An alert announces
  // no dismissal, so the next look is a short wait away (`UpdateRequiredAlert`), two seconds of them at most.
  static func leavesTheScreen() async {
    let windows = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows)
    let stands = {
      windows.contains { window in
        sequence(first: window.rootViewController, next: { $0?.presentedViewController }).contains { $0 is UIAlertController }
      }
    }
    for _ in 0..<40 where stands() { try? await Task.sleep(for: .milliseconds(50)) }
  }

  static func title(of asked: RoomFolders.Naming) -> String {
    switch asked.asks {
    case .new: String(localized: "New Folder")
    case .rename: String(localized: "Rename Folder")
    }
  }

  static func answer(to asked: RoomFolders.Naming) -> String {
    switch asked.asks {
    case .new: String(localized: "Create")
    case .rename: String(localized: "Rename")
    }
  }
}

extension RoomFolders.Naming.Refusal {
  var words: String? {
    switch self {
    case .taken(let name): String(localized: "You already have a folder named \(name).", comment: "The alert that names a folder, when another folder has that name")
    case .full: String(localized: "You can’t have more folders. Delete one to make room.")
    case .gone: nil
    }
  }
}

// A folder's guide (FI.4), a large sheet over the page the roadmap's guide has in Roadmap Details.
struct FolderGuide: View {
  let folders: RoomFolders
  let sheet: GuideSheet
  let signedIn: Bool

  var body: some View {
    NavigationStack {
      RoadmapGuide(sheet: sheet, signedIn: signedIn)
        .toolbar {
          if sheet.draft == nil {
            ToolbarItem(placement: .cancellationAction) { SheetClose(word: "Done") { folders.closeGuide() }.accessibilityIdentifier("roadmap-folder-guide-close") }
          }
        }.roomBar(.roadmap)
    }.tint(RoadmapPalette.accent).presentationDetents([.large]).presentationDragIndicator(.visible)
      .interactiveDismissDisabled(folders.holdsWords)
  }
}
