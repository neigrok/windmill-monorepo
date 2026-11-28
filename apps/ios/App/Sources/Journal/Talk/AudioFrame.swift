import AVFAudio

// Talk's audio as the live door takes it (journal-talk.md §5.2): 100 ms of 16-bit PCM, mono, at 24 kHz. A frame holds a
// person's voice, so it never describes or mirrors its samples: printed, dumped or named in a failed test, it shows its
// length alone (INV-4).
nonisolated struct AudioFrame: Sendable, CustomStringConvertible, CustomDebugStringConvertible, CustomReflectable {
  static let length = 2_400
  static let sampleRate = 24_000.0

  let samples: [Int16]

  init(samples: [Int16]) {
    precondition(samples.count == Self.length)
    self.samples = samples
  }

  // §5.2: the sum of the samples' squares divided by 2,400, rounded down.
  var energy: Int { samples.reduce(0) { $0 + Int($1) * Int($1) } / Self.length }

  // The frame as the live door reads it: each sample in two bytes, low byte first.
  var bytes: [UInt8] { samples.flatMap { [UInt8(truncatingIfNeeded: $0), UInt8(truncatingIfNeeded: $0 >> 8)] } }

  var description: String { "AudioFrame(\(Self.length))" }
  var debugDescription: String { description }
  var customMirror: Mirror { Mirror(self, children: [:]) }
}

// The microphone's buffers, at whatever rate and channel count its device gives, as frames in the order they were heard:
// its channels mixed to one, converted to 24 kHz 16-bit, and cut every 2,400 samples. A buffer in a new format, as a new
// route brings, starts a new converter. The samples short of a frame wait for the next buffer; when the capture ends they
// are dropped with the converter, never padded, since a frame of the door is exactly 2,400 samples heard. One thread uses
// it at a time, under its take's lock: the checker cannot see that lock, nor that a buffer it reads stays on that thread.
nonisolated final class FrameConverter: @unchecked Sendable {
  static let format = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: AudioFrame.sampleRate, channels: 1, interleaved: true)!

  var converter: AVAudioConverter?
  var pending: [Int16] = []

  func frames(from buffer: AVAudioPCMBuffer) throws(CaptureFailure) -> [AudioFrame] {
    if converter?.inputFormat != buffer.format {
      guard buffer.format.sampleRate > 0, buffer.format.channelCount > 0,
            let made = AVAudioConverter(from: buffer.format, to: Self.format) else { throw .format }
      made.downmix = true
      converter = made
    }
    guard let converter else { throw .format }
    // A frame's room at a time, for as long as the converter fills it: given more, it hands its work out in blocks and
    // keeps back a remainder that grows from buffer to buffer, where one frame's room leaves only its filter's delay.
    var given = false
    var status = AVAudioConverterOutputStatus.haveData
    while status == .haveData {
      guard let output = AVAudioPCMBuffer(pcmFormat: Self.format, frameCapacity: AVAudioFrameCount(AudioFrame.length)) else { throw .conversion }
      status = converter.convert(to: output, error: nil) { _, input in
        guard !given else {
          input.pointee = .noDataNow
          return nil
        }
        given = true
        input.pointee = .haveData
        return buffer
      }
      guard status != .error, let channel = output.int16ChannelData else { throw .conversion }
      pending.append(contentsOf: UnsafeBufferPointer(start: channel[0], count: Int(output.frameLength)))
    }
    var frames: [AudioFrame] = []
    while pending.count >= AudioFrame.length {
      frames.append(AudioFrame(samples: Array(pending.prefix(AudioFrame.length))))
      pending.removeFirst(AudioFrame.length)
    }
    return frames
  }
}
