import SwiftUI
import SyncEngine
import UniformTypeIdentifiers

// Talk's pauses as numbers (journal-talk.md §9): Talk's own microphone capture, keeping one integer a frame, its energy
// (§5.2), and nothing of its samples. Stop leaves a JSON list of the integers, shared through the system's share sheet as
// a file named for the place it was recorded in. A developer's tool, in the probe app alone: no build a person installs
// can export a level (INV-4).
struct PausesScreen: View {
  enum Place: String, CaseIterable {
    case quietRoom = "quiet room", car, café, earbuds, whisper

    var file: String { "pauses-\(rawValue.replacing(" ", with: "-").replacing("é", with: "e")).json" }
  }

  @State private var capture = MicrophoneCapture(microphone: SystemMicrophone(), foreground: ApplicationForeground(), telemetry: NoopTelemetry())
  @State private var place = Place.quietRoom
  @State private var energies: [Int] = []
  @State private var recording = false
  @State private var stop: CaptureStop?

  var body: some View {
    NavigationStack {
      Form {
        Section("Place") {
          Picker("Place", selection: $place) {
            ForEach(Place.allCases, id: \.self) { Text(verbatim: $0.rawValue) }
          }
          .disabled(recording)
        }
        Section("Take") {
          LabeledContent("Frames", value: "\(energies.count)")
          LabeledContent("Seconds", value: "\(energies.count / 10)")
          LabeledContent("State", value: recording ? "recording" : stop.map { "ended, \($0)" } ?? "not started")
          Button("Start") { Task { await record() } }.disabled(recording)
          Button("Stop") { capture.stop() }.disabled(!recording)
          ShareLink(item: Energies(values: energies, file: place.file), preview: SharePreview(place.file))
            .disabled(recording || energies.isEmpty)
        }
      }
      .navigationTitle("Pauses")
    }
  }

  // A frame is bound for one turn of the loop and read for its energy: the screen's state can hold integers alone, and
  // the next frame takes the last one's place.
  func record() async {
    if capture.permission == .undetermined { _ = await capture.requestPermission() }
    energies = []
    stop = nil
    recording = true
    for await event in capture.start(left: {}) {
      switch event {
      case .frame(let frame): energies.append(pauseEnergy(of: frame.samples))
      case .stopped(let reason): stop = reason
      }
    }
    recording = false
  }
}

// The take's energies as the share sheet carries them: JSON text made in memory when the person shares, named for the place.
nonisolated struct Energies: Transferable {
  let values: [Int]
  let file: String

  static var transferRepresentation: some TransferRepresentation {
    DataRepresentation(exportedContentType: .json) { try JSONEncoder().encode($0.values) }.suggestedFileName { $0.file }
  }
}
