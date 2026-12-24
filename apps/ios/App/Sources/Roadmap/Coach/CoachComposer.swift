import SwiftUI
import PhotosUI
import UniformTypeIdentifiers
import DomainKit
import RoadmapDomain

// The composer (Roadmap · iOS 11T, 11.16a, 11.16b, 11.17, 11.19a to 11.21), at the foot of a chat's page: one glass capsule
// of attach, the field and Send, with up to three suggestions as small glass buttons above it while it is focused, and the
// draft's photo in it over the words; while a turn runs, Stop in Send's place. A notice of what the AI service lets this
// phone ask stands in the band slot right above it, until the question is sent, the field is cleared or the state changes.
struct CoachComposer: View {
  let coach: RoadmapCoach
  @Bindable var chat: RoadmapCoach.Chat
  // The name of the step the chat is about.
  let step: String?
  let typing: FocusState<Bool>.Binding
  @Environment(AppModel.self) private var app
  @State private var library: PhotosPickerItem?
  @State private var choosingPhoto = false
  @State private var choosingFile = false
  @State private var takingPhoto = false

  var body: some View {
    VStack(alignment: .leading, spacing: RoomSpace.related) {
      if let notice = chat.notice { CoachNoticeBand(notice: notice, coach: coach, app: app) }
      if typing.wrappedValue, coach.running == nil, chat.field.isEmpty { suggestions }
      CoachCapsule(isTyping: typing.wrappedValue) {
        if let picture = chat.picture { draft(picture) }
      } attach: {
        attach
      } words: {
        words
      } action: {
        action
      }.onTapGesture { typing.wrappedValue = true }
    }
      .photosPicker(isPresented: $choosingPhoto, selection: $library, matching: .images)
      .onChange(of: library) { _, item in
        guard let item else { return }
        Task {
          defer { library = nil }
          do {
            guard let data = try await item.loadTransferable(type: Data.self) else { return coach.photoFailed(from: .library, unexpected: false, in: chat) }
            await coach.attach(data, from: .library, to: chat)
          } catch { coach.photoFailed(from: .library, unexpected: true, in: chat) }
        }
      }
      .fileImporter(isPresented: $choosingFile, allowedContentTypes: [.image]) { chosen in
        guard case .success(let url) = chosen else { return coach.photoFailed(from: .file, unexpected: true, in: chat) }
        let opened = url.startAccessingSecurityScopedResource()
        defer { if opened { url.stopAccessingSecurityScopedResource() } }
        guard let data = try? Data(contentsOf: url) else { return coach.photoFailed(from: .file, unexpected: true, in: chat) }
        Task { await coach.attach(data, from: .file, to: chat) }
      }
      .fullScreenCover(isPresented: $takingPhoto) {
        CameraPicker(took: { data in Task { await coach.attach(data, from: .camera, to: chat) } }, failed: { coach.photoFailed(from: .camera, unexpected: true, in: chat) },
                     close: { takingPhoto = false }).ignoresSafeArea()
      }
  }

  // 11.16a: the attach circle, a menu over the composer of the photo library, the camera where the phone has one, and a file,
  // in that order from its top, though it opens upward from the foot. The composer opens each: a picker of the menu's own would
  // go with the menu as it closes.
  var attach: some View {
    Menu {
      ForEach(Self.sources(camera: CameraPicker.available), id: \.self) { source in
        switch source {
        case .library: Button("Photo Library", systemImage: "photo.on.rectangle") { choosingPhoto = true }
        case .camera: Button("Take Photo", systemImage: "camera") { takingPhoto = true }
        case .file:
          Button("Choose File", systemImage: "folder") {
            #if DEBUG && targetEnvironment(simulator)
            if let handed = PlayedAiService.photo() {
              Task { await coach.attach(handed, from: .file, to: chat) }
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
      Button { coach.removePhoto(from: chat) } label: { Image(systemName: "xmark.circle.fill").symbolRenderingMode(.palette).foregroundStyle(RoadmapPalette.ink, RoadmapPalette.raised) }
        .accessibilityLabel(Text("Remove photo")).offset(x: 6, y: -6).accessibilityIdentifier("roadmap-coach-photo-remove")
    }
    .padding(.leading, 16).padding(.top, 14).accessibilityIdentifier("roadmap-coach-photo")
  }

  // The field, which sends on return. A field that grows takes return as a new line, so return is caught here.
  var words: some View {
    TextField(placeholder, text: $chat.field, prompt: Text(placeholder).foregroundStyle(RoadmapPalette.inkDim), axis: .vertical)
      .lineLimit(1...5).focused(typing).submitLabel(.send)
      .onChange(of: chat.field) { was, typed in
        guard let words = Self.wordsReturned(typed, after: was) else { return }
        chat.field = words
        send()
      }
      .padding(.top, typing.wrappedValue ? 14 : 0).accessibilityIdentifier("roadmap-coach-field")
  }

  // The words a return sends, without its line break: it adds one, with nothing new after it. Words pasted with line breaks of
  // their own keep them, and wait in the field for Send.
  static func wordsReturned(_ typed: String, after was: String) -> String? {
    guard typed.count(where: \.isNewline) == was.count(where: \.isNewline) + 1 else { return nil }
    let rest = zip(typed.reversed(), was.reversed()).prefix { $0 == $1 }.count
    let head = typed.dropLast(rest)
    guard head.last?.isNewline == true else { return nil }
    return String(head.dropLast() + typed.suffix(rest))
  }

  // Send, dimmed with nothing to send, and Stop in its exact place while Coach works.
  @ViewBuilder var action: some View {
    if coach.running != nil {
      CoachCapsuleAction(title: "Stop", symbol: "stop.fill", fill: RoadmapPalette.accent, ink: RoadmapPalette.onAccent) { coach.stop() }
        .accessibilityIdentifier("roadmap-coach-stop")
    } else {
      CoachCapsuleAction(title: "Send", symbol: "arrow.up", fill: RoadmapPalette.accent, ink: RoadmapPalette.onAccent, isDimmed: chat.isBlank) {
        send()
      }.disabled(chat.isBlank).accessibilityIdentifier("roadmap-coach-send")
    }
  }

  // Every way of asking puts the keyboard down first, so the question holds its last correction.
  func send(_ words: String? = nil) {
    Task {
      Keyboard.resign()
      await coach.send(words, in: chat)
    }
  }

  // The field's prompt, which names the step the chat is about (F.14).
  var placeholder: String {
    guard let step else { return String(localized: "Ask or make a change…", comment: "The Coach composer's prompt") }
    return String(localized: "Ask about \(step)…", comment: "The Coach composer's prompt in a chat about one step: the step's name")
  }

  // Up to three suggestions, which send their words as the question (11.1, 11.17).
  var suggestions: some View {
    ScrollView(.horizontal, showsIndicators: false) {
      HStack(spacing: RoomSpace.related) {
        ForEach(Self.suggestions(aboutStep: chat.about.step != nil), id: \.self) { words in
          Button(words) { send(words) }.modifier(GlassSuggestion())
            .accessibilityIdentifier("roadmap-coach-suggestion")
        }
      }
    }.scrollClipDisabled()
  }

  static func suggestions(aboutStep: Bool) -> [String] {
    aboutStep ? [String(localized: "How do I start?"), String(localized: "Add a subtask"), String(localized: "What does it open?")]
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
    case .allowanceUsed(signedIn: false, _, _), .allowanceHeld(signedIn: false, _), .allowanceShort(signedIn: false, _), .signIn:
      (String(localized: "Sign In"), { app.openYou() })
    case .allowanceUsed(signedIn: true, _, _), .allowanceHeld(signedIn: true, _), .allowanceShort(signedIn: true, _), .capacityUsed:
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
