import SwiftUI
import UIKit
import RoadmapDomain

// The guide's page (Roadmap · iOS 08.1 to 08.5), pushed inside Roadmap Details, or a folder's in a sheet of its own
// (`FolderGuide`). Read, it is the guide as one column, then who else reads it where the phone is signed in, then each guide
// from above under the name of its folder or its roadmap, the folder's first, then the nearest, read-only; a roadmap or a
// folder with no guide of its own stands as the room's empty view with Add Guide. Edit and
// Add Guide turn the same page into the editor: one field over the draft with the keyboard up, Cancel and Save in the bar in
// place of Back, and the footer counting from 4,500 characters, in ink past 5,000, where Save is dimmed. Cancel asks once on
// a changed draft, which a swipe down does not send away. Once a folder is deleted elsewhere under the words typed, Copy
// stands in Save's place and the footer says why.
struct RoadmapGuide: View {
  @Bindable var sheet: GuideSheet
  let signedIn: Bool
  @FocusState private var writing: Bool

  var body: some View {
    Group {
      if let draft = sheet.draft { editor(draft) }
      else if sheet.written || !sheet.above.isEmpty { reading }
      else { empty.frame(maxHeight: .infinity) }
    }.frame(maxWidth: .infinity, maxHeight: .infinity)
      .background { RoadmapPalette.canvas.ignoresSafeArea() }
      .navigationTitle("Guide").navigationBarTitleDisplayMode(.inline)
      .navigationBarBackButtonHidden(sheet.draft != nil)
      .toolbar { bar }.roomBar(.roadmap)
  }

  @ToolbarContentBuilder var bar: some ToolbarContent {
    if let draft = sheet.draft {
      ToolbarItem(placement: .cancellationAction) {
        Button("Cancel") { sheet.cancel() }
          .confirmationDialog("Discard draft?", isPresented: $sheet.asksDiscard, titleVisibility: .visible) {
            Button("Discard", role: .destructive) { sheet.discard() }
          }.accessibilityIdentifier("roadmap-guide-cancel")
      }
      ToolbarItem(placement: .confirmationAction) {
        if sheet.isGone {
          Button("Copy") { sheet.copy() }.fontWeight(.semibold).accessibilityIdentifier("roadmap-guide-copy")
        } else {
          Button("Save") {
            writing = false
            sheet.save()
          }.fontWeight(.semibold).disabled(!draft.changed || !draft.fits).accessibilityIdentifier("roadmap-guide-save")
        }
      }
    } else if sheet.written {
      ToolbarItem(placement: .primaryAction) { Button("Edit") { sheet.edit(via: .edit) }.accessibilityIdentifier("roadmap-guide-edit") }
    }
  }

  // 08.1 and 08.5: the guide, who reads it, and the guides from above, each under its roadmap's name.
  var reading: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 0) {
        if sheet.written {
          Text(sheet.text).foregroundStyle(RoadmapPalette.ink).textSelection(.enabled).accessibilityIdentifier("roadmap-guide-text")
          audience.padding(.top, RoomSpace.inset)
        } else {
          empty.padding(.vertical, RoomSpace.panel)
        }
        ForEach(sheet.above, id: \.source.id) { guide in
          Text("\(ListedRoadmap.name(of: guide.title)) · from above", comment: "A guide from above a roadmap: the name of the roadmap above it, or of the folder it is in")
            .font(.footnote.weight(.semibold)).foregroundStyle(RoadmapPalette.inkDim)
            .padding(.top, RoomSpace.panel + RoomSpace.related).padding(.bottom, RoomSpace.related).accessibilityAddTraits(.isHeader)
          Text(guide.text).foregroundStyle(RoadmapPalette.inkDim).textSelection(.enabled).accessibilityIdentifier("roadmap-guide-above")
        }
      }.frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, RoomSpace.panel).padding(.top, RoomSpace.related)
    }
  }

  // 08.2: a roadmap with no guide of its own.
  var empty: some View {
    ContentUnavailableView {
      Label { Text("No guide yet").foregroundStyle(RoadmapPalette.ink) } icon: { Image(systemName: "book.closed").foregroundStyle(RoadmapPalette.inkDim) }
    } description: {
      Text("What are you working toward?").foregroundStyle(RoadmapPalette.inkDim)
    } actions: {
      Button("Add Guide") { sheet.edit(via: .add) }.buttonStyle(RoomSecondaryStyle(room: .roadmap, alone: true))
        .accessibilityIdentifier("roadmap-guide-add")
    }
  }

  // Signed out a roadmap's guide is the phone's alone, so nothing says who else reads it; a folder's says where it is read.
  var audience: some View {
    Group {
      switch sheet.subject {
      case .roadmap: if signedIn { Text("Your agents and people you share this roadmap with can read the guide.") }
      case .folder: Text("It’s read first in every roadmap here. Only you and your agents can read it.")
      }
    }.font(.footnote).foregroundStyle(RoadmapPalette.inkDim)
  }

  // 08.3 and 08.4: the field over the draft, with the keyboard up as it opens, and under it the counter, or who reads the
  // guide before the counter shows.
  func editor(_ draft: GuideDraft) -> some View {
    VStack(alignment: .leading, spacing: 0) {
      TextEditor(text: Binding(get: { sheet.draft?.text ?? "" }, set: { sheet.type($0) }))
        .focused($writing).scrollContentBackground(.hidden).foregroundStyle(RoadmapPalette.ink)
        .contentMargins(.bottom, RoomSpace.related, for: .scrollContent)
        .accessibilityLabel("Guide").accessibilityIdentifier("roadmap-guide-field")
      Group {
        if sheet.isGone {
          Text(GuideSheet.folderGone).foregroundStyle(RoadmapPalette.ink).accessibilityIdentifier("roadmap-guide-gone")
        } else if let count = draft.count {
          Text(count).foregroundStyle(draft.fits ? RoadmapPalette.inkDim : RoadmapPalette.ink).accessibilityIdentifier("roadmap-guide-count")
        } else {
          audience
        }
      }.font(.footnote).padding(.horizontal, RoomSpace.small).padding(.vertical, RoomSpace.related)
    }.padding(.horizontal, RoomSpace.inset)
      .onAppear { writing = true }
      .onChange(of: draft.fits) { _, fits in
        if !fits, let count = draft.count { UIAccessibility.post(notification: .announcement, argument: count) }
      }
  }
}
