import SwiftUI
import PhotosUI
import UniformTypeIdentifiers
import DomainKit
import RoadmapDomain

// The composer (Roadmap · iOS 11.1, 11.2, 11.16a, 11.16b, 11.17, 11.19a to 11.21): at rest a field in a capsule; focused,
// up to three suggestions as small glass buttons above it and the attach circle leading the field, whose photo sits in the
// capsule over the words; while a turn runs, the turn's step line in the field's place and Stop in the send slot. A notice of what the AI service lets this phone ask stands in the band slot right above it, until the question is
// sent, the field is cleared or the state changes. It stands at the foot of the Board, the Graph and a step's page, at the
// foot of the New step form while it stands (05.10b), and at the sheet's foot while a conversation is open: one place at a time.
struct CoachComposer: View {
  @Bindable var coach: RoadmapCoach
  let entry: RoadmapCoach.Entry
  // The room the composer stands in, a roadmap gone into among them, whose roadmap it asks about; none in the sheet, which
  // goes on with its conversation.
  var room: RoadmapModel?
  // The step a step's page asks about; none at the foot of the Board and the Graph, which ask about the roadmap.
  var step: (id: String, label: String)?
  @Environment(AppModel.self) private var app
  @FocusState private var focus: Bool
  @State private var library: PhotosPickerItem?
  @State private var choosingFile = false
  @State private var takingPhoto = false

  // While the New step form stands, its composer is the one Coach has, and the room's gives way to it.
  var body: some View {
    if coach.form == nil || entry == .form || entry == .sheet { composer }
  }

  var composer: some View {
    VStack(alignment: .leading, spacing: RoomSpace.related) {
      if let notice = coach.notice { CoachNoticeBand(notice: notice, coach: coach, app: app) }
      if coach.focused, coach.running == nil, coach.field.isEmpty { suggestions }
      HStack(alignment: .bottom, spacing: RoomSpace.related) {
        if let running = coach.running { line(running) } else {
          if coach.focused || coach.picture != nil { attach }
          field
        }
      }
    }
      .onChange(of: library) { _, item in
        guard let item else { return }
        Task {
          defer { library = nil }
          do {
            guard let data = try await item.loadTransferable(type: Data.self) else { return coach.photoFailed(from: .library, unexpected: false) }
            await coach.attach(data, from: .library)
          } catch { coach.photoFailed(from: .library, unexpected: true) }
        }
      }
      .fileImporter(isPresented: $choosingFile, allowedContentTypes: [.image]) { chosen in
        guard case .success(let url) = chosen else { return coach.photoFailed(from: .file, unexpected: true) }
        let opened = url.startAccessingSecurityScopedResource()
        defer { if opened { url.stopAccessingSecurityScopedResource() } }
        guard let data = try? Data(contentsOf: url) else { return coach.photoFailed(from: .file, unexpected: true) }
        Task { await coach.attach(data, from: .file) }
      }
      .fullScreenCover(isPresented: $takingPhoto) {
        CameraPicker(took: { data in Task { await coach.attach(data, from: .camera) } }, failed: { coach.photoFailed(from: .camera, unexpected: true) },
                     close: { takingPhoto = false }).ignoresSafeArea()
      }
      .onChange(of: coach.focused, initial: true) { _, focused in focus = focused }
      .onChange(of: focus) { _, focused in
        if focused && !coach.focused, let room { coach.open(in: room, about: step, from: entry) }
        else if focused && !coach.focused && entry == .form { coach.opened(from: .form) }
        coach.focused = focused
      }
  }

  // 11.16a: the attach circle, a menu over the composer of the photo library, the camera where the phone has one, and a file,
  // in that order from its top, though it opens upward from the foot.
  var attach: some View {
    Menu {
      ForEach(Self.sources(camera: CameraPicker.available), id: \.self) { source in
        switch source {
        case .library: PhotosPicker(selection: $library, matching: .images) { Label("Photo Library", systemImage: "photo.on.rectangle") }
        case .camera: Button("Take Photo", systemImage: "camera") { takingPhoto = true }
        case .file:
          Button("Choose File", systemImage: "folder") {
            #if DEBUG && targetEnvironment(simulator)
            if let handed = PlayedAiService.photo() {
              Task { await coach.attach(handed, from: .file) }
              return
            }
            #endif
            choosingFile = true
          }
        }
      }
    } label: {
      Image(systemName: "paperclip").accessibilityLabel(Text("Attach"))
    }
    .menuOrder(.fixed)
    .modifier(GlassCircle(largeContent: Label("Attach", systemImage: "paperclip"))).accessibilityIdentifier("roadmap-coach-attach")
  }

  // Where the attach menu takes a photo from: the library, the camera where the phone has one, and a file.
  static func sources(camera: Bool) -> [RoadmapCoach.PhotoSource] {
    camera ? [.library, .camera, .file] : [.library, .file]
  }

  // The field, which sends on return, and Send at its trailing end while it holds a question or a photo, in a capsule with a
  // hairline edge that reads on daylight's bar as on dark's (11.1); a photo sits in it over the words (11.16b).
  var field: some View {
    VStack(alignment: .leading, spacing: 0) {
      if let picture = coach.picture { draft(picture) }
      words
    }.background(RoundedRectangle(cornerRadius: coach.picture == nil ? 26 : 22, style: .continuous).fill(RoadmapPalette.raised))
      .overlay(RoundedRectangle(cornerRadius: coach.picture == nil ? 26 : 22, style: .continuous).strokeBorder(RoadmapPalette.line)).frame(maxWidth: .infinity)
  }

  // The photo in the draft, with its own remove mark.
  func draft(_ picture: CoachPictureRow) -> some View {
    Group {
      if let image = coach.image(of: picture) {
        Image(uiImage: image).resizable().scaledToFill()
      } else {
        Image(systemName: "photo").foregroundStyle(RoadmapPalette.inkDim)
      }
    }
    .frame(width: 56, height: 56).clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
    .overlay(alignment: .topTrailing) {
      Button { coach.removePhoto() } label: { Image(systemName: "xmark.circle.fill").symbolRenderingMode(.palette).foregroundStyle(RoadmapPalette.ink, RoadmapPalette.raised) }
        .accessibilityLabel(Text("Remove photo")).offset(x: 6, y: -6).accessibilityIdentifier("roadmap-coach-photo-remove")
    }
    .padding(.leading, 12).padding(.top, 10).accessibilityIdentifier("roadmap-coach-photo")
  }

  var words: some View {
    HStack(alignment: .bottom, spacing: 0) {
      // A field that grows takes return as a new line, so return is caught here and sends what was typed before it.
      TextField(placeholder, text: $coach.field, axis: .vertical)
        .lineLimit(1...5).focused($focus).submitLabel(.send)
        .onChange(of: coach.field) { _, typed in
          guard typed.contains("\n") else { return }
          coach.field = typed.replacingOccurrences(of: "\n", with: "")
          Task { await coach.send() }
        }
        .padding(.leading, 16).padding(.vertical, 11)
        .accessibilityIdentifier("roadmap-coach-field")
      if !TextSpec.isBlank(coach.field) || coach.picture != nil {
        Button { Task { await coach.send() } } label: {
          Image(systemName: "arrow.up.circle.fill").font(.title2).foregroundStyle(RoadmapPalette.accent)
        }.padding(6).accessibilityLabel(Text("Send")).accessibilityIdentifier("roadmap-coach-send")
      }
    }
  }

  // 11.2: the turn's step line, from the catalog and never the model, and Stop.
  func line(_ running: RoadmapCoach.Running) -> some View {
    HStack(spacing: 0) {
      Text(running.line).foregroundStyle(RoadmapPalette.inkDim).lineLimit(1)
        .frame(maxWidth: .infinity, alignment: .leading).padding(.leading, 16).padding(.vertical, 11)
        .accessibilityIdentifier("roadmap-coach-line")
      Button("Stop", systemImage: "stop.fill") { coach.stop() }.labelStyle(.iconOnly)
        .buttonStyle(.borderedProminent).buttonBorderShape(.circle).tint(RoadmapPalette.accent).padding(4)
        .accessibilityIdentifier("roadmap-coach-stop")
    }.background(Capsule().fill(RoadmapPalette.raised))
  }

  // The field's prompt: what the composer asks about (11.17), and in the sheet of a conversation about a step, the change it
  // most often makes there (11.6c); in the New step form, the step, and a reply while Coach's words stand over it (05.11).
  var placeholder: String {
    if entry == .form {
      return coach.form?.answer == nil ? String(localized: "Describe your step", comment: "The Coach composer's prompt in the New step form")
        : String(localized: "Reply to Coach", comment: "The Coach composer's prompt in the New step form while Coach's words stand over it")
    }
    let open = String(localized: "Ask or make a change…", comment: "The Coach composer's prompt")
    guard let label = coach.about?.stepLabel else { return open }
    if entry == .sheet {
      return String(localized: "Ask or add a subtask…", comment: "The Coach composer's prompt in a conversation about one step")
    }
    if coach.focused || entry == .row || entry == .step {
      return String(localized: "Ask about \(label)…", comment: "The Coach composer's prompt about one step: the step's name")
    }
    return open
  }

  // Up to three suggestions, which send their words as the question (11.1, 11.17).
  var suggestions: some View {
    ScrollView(.horizontal, showsIndicators: false) {
      HStack(spacing: RoomSpace.related) {
        ForEach(entry == .form ? Self.drafting : Self.suggestions(about: coach.about?.step != nil), id: \.self) { words in
          Button(words) { Task { await coach.send(words) } }.modifier(GlassSuggestion())
            .accessibilityIdentifier("roadmap-coach-suggestion")
        }
      }
    }.scrollClipDisabled()
  }

  // The New step form's one suggestion (05.10b), which sends its own words as the person's message.
  static var drafting: [String] { [String(localized: "Draft this step", comment: "The New step form's suggestion, which asks Coach to fill the draft")] }

  static func suggestions(about step: Bool) -> [String] {
    step ? [String(localized: "How do I start?"), String(localized: "Add a subtask"), String(localized: "What does it open?")]
      : [String(localized: "What’s next?"), String(localized: "Is this realistic?"), String(localized: "Review links")]
  }
}

// A suggestion: a small button of the system's glass, bordered before iOS 26, in the room's accent.
struct GlassSuggestion: ViewModifier {
  func body(content: Content) -> some View {
    if #available(iOS 26.0, *) { content.buttonStyle(.glass).controlSize(.small).tint(RoadmapPalette.accent) }
    else { content.buttonStyle(.bordered).controlSize(.small).tint(RoadmapPalette.accent) }
  }
}

// The notice in the band slot (11.19a to 11.21, the NOTE's one rule): the board's words, and the one way on where there is
// one, as glass buttons; offline is one line with none, since Send is the retry.
struct CoachNoticeBand: View {
  let notice: RoadmapCoach.Notice
  let coach: RoadmapCoach
  let app: AppModel

  var body: some View {
    VStack(alignment: .leading, spacing: RoomSpace.related) {
      Text(words).foregroundStyle(RoadmapPalette.ink).fixedSize(horizontal: false, vertical: true)
        .accessibilityIdentifier("roadmap-coach-notice")
      if let way {
        HStack {
          Spacer()
          Button(way.title) { way.action() }.modifier(GlassSuggestion()).controlSize(.large)
            .accessibilityIdentifier("roadmap-coach-notice-action")
        }
      }
    }.font(.subheadline).padding(16).frame(maxWidth: .infinity, alignment: .leading)
      .background(RoundedRectangle(cornerRadius: 22, style: .continuous).fill(RoadmapPalette.raised))
  }

  var words: String {
    switch notice {
    case .offline: String(localized: "Asking needs a connection.")
    case .allowanceUsed(let signedIn, let renews):
      if !signedIn { String(localized: "You have used all of your AI allowance. Sign in to continue.") }
      else if let renews {
        String(localized: "You have used all of your AI allowance. It renews on \(Date(timeIntervalSince1970: Double(renews.ms) / 1_000).formatted(.dateTime.day().month(.wide).locale(.app))).",
               comment: "Coach's notice when the allowance is spent, signed in: the day it renews")
      } else { String(localized: "You have used all of your AI allowance.") }
    case .capacityUsed: String(localized: "Coach’s shared free AI capacity is unavailable for today. Signing in does not bypass this limit.")
    case .busy: String(localized: "You can ask again later.")
    case .signIn: String(localized: "This phone is linked to an account. Sign in to ask Coach.")
    case .update: String(localized: "This version can’t ask Coach any more. Update Windmill to continue.")
    case .switchedOff: String(localized: "This Windmill does not have Coach. You can still read your roadmap.")
    case .didNotAnswer: String(localized: "Coach didn’t answer. Try again in a moment.")
    case .photo: String(localized: "Choose a supported photo.")
    case .photoUnloaded: String(localized: "This photo couldn’t be loaded. Try again.", comment: "Coach's notice when the library, a file or the camera could not hand over a photo")
    }
  }

  // The one way on: Sign In signed out, Use Your Agent where the allowance or the shared capacity is spent signed in.
  var way: (title: String, action: () -> Void)? {
    switch notice {
    case .allowanceUsed(signedIn: false, _), .signIn: (String(localized: "Sign In"), { app.openYou() })
    case .allowanceUsed(signedIn: true, _), .capacityUsed: (String(localized: "Use Your Agent"), { app.openYou() })
    case .update: (String(localized: "Update"), { UIApplication.shared.open(AppSettings.updateDestination) })
    default: nil
    }
  }
}

// Take Photo (11.16a): the system's camera, the one part the stock SwiftUI views do not give, offered only where the phone has
// a camera. The photo it takes is handed on as a JPEG and prepared as a library photo is.
struct CameraPicker: UIViewControllerRepresentable {
  static var available: Bool { UIImagePickerController.isSourceTypeAvailable(.camera) }

  let took: (Data) -> Void
  let failed: () -> Void
  let close: () -> Void

  func makeUIViewController(context: Context) -> UIImagePickerController {
    let picker = UIImagePickerController()
    picker.sourceType = .camera
    picker.delegate = context.coordinator
    return picker
  }

  func updateUIViewController(_ picker: UIImagePickerController, context: Context) {}

  func makeCoordinator() -> Coordinator { Coordinator(self) }

  final class Coordinator: NSObject, UIImagePickerControllerDelegate, UINavigationControllerDelegate {
    let picker: CameraPicker

    init(_ picker: CameraPicker) { self.picker = picker }

    func imagePickerController(_ controller: UIImagePickerController, didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]) {
      if let image = info[.originalImage] as? UIImage, let data = image.jpegData(compressionQuality: 0.9) { picker.took(data) } else { picker.failed() }
      picker.close()
    }

    func imagePickerControllerDidCancel(_ controller: UIImagePickerController) { picker.close() }
  }
}
