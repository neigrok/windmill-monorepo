import AVFAudio

// Talk's audio as the live door takes it (journal-talk.md §5.2): 100 ms of 16-bit PCM, mono, at 24 kHz. A frame holds a
// person's voice, so it never describes or mirrors its samples: printed, dumped or named in a failed test, it shows its
// length alone (INV-4). Its energy is the journal domain's rule, not the frame's.
nonisolated struct AudioFrame: Sendable, CustomStringConvertible, CustomDebugStringConvertible, CustomReflectable {
  static let length = 2_400
  static let sampleRate = 24_000.0

  let samples: [Int16]

  init(samples: [Int16]) {
    precondition(samples.count == Self.length)
    self.samples = samples
  }

  // The frame as the live door reads it: each sample in two bytes, low byte first.
  var bytes: [UInt8] { samples.flatMap { [UInt8(truncatingIfNeeded: $0), UInt8(truncatingIfNeeded: $0 >> 8)] } }

  var description: String { "AudioFrame(\(Self.length))" }
  var debugDescription: String { description }
  var customMirror: Mirror { Mirror(self, children: [:]) }
}

// The microphone's buffers, at whatever rate and channel count its device gives, as frames in the order they were heard:
// its channels mixed to one, converted to 24 kHz 16-bit, and cut every 2,400 samples. A buffer in a new format, as a new
// route brings, starts a new converter; a buffer of no samples changes nothing. The samples short of a frame wait for the
// next buffer; when the capture ends they are dropped with the converter, never padded, since a frame of the door is
// exactly 2,400 samples heard. Like a frame, it shows none of the samples it holds. One thread uses it at a time, under
// its take's lock: the checker cannot see that lock, nor that a buffer it reads stays on that thread.
nonisolated final class FrameConverter: @unchecked Sendable, CustomStringConvertible, CustomDebugStringConvertible, CustomReflectable {
  static let format = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: AudioFrame.sampleRate, channels: 1, interleaved: true)!

  var converter: AVAudioConverter?
  var pending: [Int16] = []

  var description: String { "FrameConverter(\(pending.count))" }
  var debugDescription: String { description }
  var customMirror: Mirror { Mirror(self, children: [:]) }

  func frames(from buffer: AVAudioPCMBuffer) throws(CaptureFailure) -> [AudioFrame] {
    guard buffer.frameLength > 0 else { return [] }
    guard buffer.format.sampleRate > 0, buffer.format.channelCount > 0 else { throw .format }
    let mono = try Self.mono(buffer)
    if converter?.inputFormat != mono.format {
      guard let made = AVAudioConverter(from: mono.format, to: Self.format) else { throw .format }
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
        return mono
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

  // One channel from several, each sample the mean of the channels' at its rate: the system's converter maps a layout of
  // discrete channels, as a multi-input interface gives, to silence. The engine hands over 32-bit floats; 16-bit integers
  // are read too, and any other sample of several channels is a format failure.
  static func mono(_ buffer: AVAudioPCMBuffer) throws(CaptureFailure) -> AVAudioPCMBuffer {
    let channels = Int(buffer.format.channelCount)
    guard channels > 1 else { return buffer }
    guard let format = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: buffer.format.sampleRate, channels: 1, interleaved: false),
          let mixed = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: buffer.frameLength), let out = mixed.floatChannelData?[0] else { throw .format }
    mixed.frameLength = buffer.frameLength
    let interleaved = buffer.format.isInterleaved, stride = buffer.stride
    func read<Sample>(_ planes: UnsafePointer<UnsafeMutablePointer<Sample>>, _ value: (Sample) -> Float) {
      for index in 0..<Int(buffer.frameLength) {
        var sum: Float = 0
        for channel in 0..<channels { sum += value(interleaved ? planes[0][index * stride + channel] : planes[channel][index * stride]) }
        out[index] = sum / Float(channels)
      }
    }
    if let planes = buffer.floatChannelData {
      read(planes) { $0 }
    } else if let planes = buffer.int16ChannelData {
      read(planes) { Float($0) / 32_768 }
    } else {
      throw .format
    }
    return mixed
  }
}
