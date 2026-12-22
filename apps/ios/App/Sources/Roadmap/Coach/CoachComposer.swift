import SwiftUI
import PhotosUI
import UniformTypeIdentifiers
import DomainKit
import RoadmapDomain

// The composer (Roadmap · iOS 11T, 11.16a, 11.16b, 11.17, 11.19a to 11.21): one glass capsule of attach, the field and Send,
// with up to three suggestions as small glass buttons above it while it is focused, and the draft's photo in it over the
// words; while a turn runs, Stop in Send's place, and the turn's step line in the field's where no transcript shows it. A notice of what the AI service lets this phone ask stands in the band slot right above it, until the question is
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
      CoachCapsule(isTyping: coach.focused) {
        if let picture = coach.picture { draft(picture) }
      } attach: {
        attach
      } words: {
        words
      } action: {
        action
      }.onTapGesture { focus = true }
    }
      .onChange(of: library) { _, item in
        guard let item else { return }
        Task {
          defer { library = nil }
          do {
            guard let data = try await item.loadTransferable(type: Data.self) else { return coach.photoFailed(from: .library, unexpected: false) }
            await take(data, from: .library)
          } catch { coach.photoFailed(from: .library, unexpected: true) }
        }
      }
      .fileImporter(isPresented: $choosingFile, allowedContentTypes: [.image]) { chosen in
        guard case .success(let url) = chosen else { return coach.photoFailed(from: .file, unexpected: true) }
        let opened = url.startAccessingSecurityScopedResource()
        defer { if opened { url.stopAccessingSecurityScopedResource() } }
        guard let data = try? Data(contentsOf: url) else { return coach.photoFailed(from: .file, unexpected: true) }
        Task { await take(data, from: .file) }
      }
      .fullScreenCover(isPresented: $takingPhoto) {
        CameraPicker(took: { data in Task { await take(data, from: .camera) } }, failed: { coach.photoFailed(from: .camera, unexpected: true) },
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
              Task { await take(handed, from: .file) }
              return
            }
            #endif
            choosingFile = true
          }
        }
      }
    } label: {
      Image(systemName: "paperclip").font(.body.weight(.semibold)).dynamicTypeSize(...DynamicTypeSize.xxxLarge).foregroundStyle(RoadmapPalette.ink)
        .frame(width: RoomSpace.minimumTarget, height: RoomSpace.minimumTarget).contentShape(Rectangle()).accessibilityLabel(Text("Attach"))
    }
    .menuOrder(.fixed).tint(RoadmapPalette.ink).accessibilityShowsLargeContentViewer { Label("Attach", systemImage: "paperclip") }
    .disabled(coach.running != nil).accessibilityIdentifier("roadmap-coach-attach")
  }

  // A photo picked before the field was ever touched opens Coach first, as the field does, so the question has its subject;
  // the picker takes the focus, so a Coach that already asks about this keeps what it asks about.
  func take(_ data: Data, from source: RoadmapCoach.PhotoSource) async {
    if let room, !coach.asks(about: step, in: room) { coach.open(in: room, about: step, from: entry) }
    await coach.attach(data, from: source)
  }

  // Where the attach menu takes a photo from: the library, the camera where the phone has one, and a file.
  static func sources(camera: Bool) -> [RoadmapCoach.PhotoSource] {
    camera ? [.library, .camera, .file] : [.library, .file]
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
    .padding(.leading, 16).padding(.top, 14).accessibilityIdentifier("roadmap-coach-photo")
  }

  // The field, which sends on return; with no transcript in sight, the turn's step line stands in its place (11.2), from the
  // catalog and never the model.
  @ViewBuilder var words: some View {
    if let running = coach.running, entry != .sheet {
      Text(running.line).foregroundStyle(RoadmapPalette.inkDim).lineLimit(1).contentTransition(.opacity)
        .frame(maxWidth: .infinity, alignment: .leading).accessibilityIdentifier("roadmap-coach-line")
    } else {
      // A field that grows takes return as a new line, so return is caught here and sends what was typed before it.
      TextField(placeholder, text: $coach.field, prompt: Text(placeholder).foregroundStyle(RoadmapPalette.inkDim), axis: .vertical)
        .lineLimit(1...5).focused($focus).submitLabel(.send)
        .onChange(of: coach.field) { _, typed in
          guard typed.contains("\n") else { return }
          coach.field = typed.replacingOccurrences(of: "\n", with: "")
          Task { await coach.send() }
        }
        .padding(.top, coach.focused ? 14 : 0).accessibilityIdentifier("roadmap-coach-field")
    }
  }

  // Send, dimmed with nothing to send, and Stop in its exact place while Coach works.
  @ViewBuilder var action: some View {
    if coach.running != nil {
      CoachCapsuleAction(title: "Stop", symbol: "stop.fill", fill: RoadmapPalette.accent, ink: RoadmapPalette.onAccent) { coach.stop() }
        .accessibilityIdentifier("roadmap-coach-stop")
    } else {
      let isEmpty = TextSpec.isBlank(coach.field) && coach.picture == nil
      CoachCapsuleAction(title: "Send", symbol: "arrow.up", fill: RoadmapPalette.accent, ink: RoadmapPalette.onAccent, isDimmed: isEmpty) {
        Task { await coach.send() }
      }.disabled(isEmpty).accessibilityIdentifier("roadmap-coach-send")
    }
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
      Text(notice.words).foregroundStyle(RoadmapPalette.ink).fixedSize(horizontal: false, vertical: true)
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

  // The one way on: Sign In signed out, Use Your Agent where the allowance refused the request or the shared capacity is spent
  // signed in.
  var way: (title: String, action: () -> Void)? {
    switch notice {
    case .allowanceUsed(signedIn: false, _), .allowanceHeld(signedIn: false), .allowanceShort(signedIn: false), .signIn:
      (String(localized: "Sign In"), { app.openYou() })
    case .allowanceUsed(signedIn: true, _), .allowanceHeld(signedIn: true), .allowanceShort(signedIn: true), .capacityUsed:
      (String(localized: "Use Your Agent"), { app.openYou() })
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
