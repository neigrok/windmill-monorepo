import SwiftUI
import UIKit
import RoadmapDomain

// A reader's Share (Roadmap · iOS F.37): the address of the roadmap on the cover, handed to the system's share sheet. *Share*
// in the title menu says what is shared and the cover raises the sheet, since a `ShareLink` in the menu goes with the menu as
// it closes and opens nothing. The share is told as the sheet comes up, so one that cannot come up tells nothing.
struct SharedAddress: Identifiable {
  let url: URL

  var id: URL { url }
}

extension RoadmapCover {
  // Share, in the title menu.
  func share() {
    guard let shared else { return }
    sharing = SharedAddress(url: shared)
  }

  // The system's sheet came up with the address.
  func sharingShown() {
    room.telemetry.event("roadmap_verb", properties: ["verb": "share", "step": "link", "role": "reader"])
  }
}

// The system's share sheet over the cover, raised by its Share.
struct RoadmapReaderShare: ViewModifier {
  let cover: RoadmapCover

  func body(content: Content) -> some View {
    content.sheet(item: Binding(get: { cover.sharing }, set: { cover.sharing = $0 })) { address in
      SystemShareSheet(address: address.url) { cover.sharing = nil }
        .ignoresSafeArea()
        .presentationDetents([.medium, .large])
        .onAppear { cover.sharingShown() }
    }
  }
}

// The stock sheet a `ShareLink` opens, with the address's own preview.
struct SystemShareSheet: UIViewControllerRepresentable {
  let address: URL
  let finished: () -> Void

  func makeUIViewController(context: Context) -> UIActivityViewController {
    let sheet = UIActivityViewController(activityItems: [address], applicationActivities: nil)
    sheet.completionWithItemsHandler = { _, _, _, _ in finished() }
    return sheet
  }

  func updateUIViewController(_ sheet: UIActivityViewController, context: Context) {}
}
