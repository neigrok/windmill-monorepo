import AVFAudio
import Foundation
import Testing
@testable import Windmill

// Made-up audio only: sines, a ramp of running numbers and silence. An expectation names counts, made-up bytes and
// Booleans, never a frame's samples.
@Suite struct AudioFrameTests {
  // `count` samples a channel at `rate`, as a microphone hands them over: 32-bit float, a plane a channel, every channel
  // the same sine of the given amplitude and frequency from the sample `start`. A layout of discrete channels is the one a
  // multi-input interface gives.
  func sine(rate: Double, channels: AVAudioChannelCount = 1, discrete: Bool = false, from start: Int, count: Int, amplitude: Float,
            hz: Double = 440) -> AVAudioPCMBuffer {
    let format = discrete
      ? AVAudioFormat(standardFormatWithSampleRate: rate, channelLayout: AVAudioChannelLayout(layoutTag: kAudioChannelLayoutTag_DiscreteInOrder | channels)!)
      : AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: rate, channels: channels, interleaved: false)!
    let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(max(count, 1)))!
    buffer.frameLength = AVAudioFrameCount(count)
    for channel in 0..<Int(channels) {
      for index in 0..<count { buffer.floatChannelData![channel][index] = amplitude * Float(sin(2 * Double.pi * hz * Double(start + index) / rate)) }
    }
    return buffer
  }

  // The door's own format holding the running numbers from `start`, so the frames' cuts and order show exactly.
  func ramp(from start: Int, count: Int) -> AVAudioPCMBuffer {
    let buffer = AVAudioPCMBuffer(pcmFormat: FrameConverter.format, frameCapacity: AVAudioFrameCount(max(count, 1)))!
    buffer.frameLength = AVAudioFrameCount(count)
    for index in 0..<count { buffer.int16ChannelData![0][index] = Int16(truncatingIfNeeded: start + index) }
    return buffer
  }

  // A frame's level, to measure conversions by: the mean of its samples' squares.
  func meanSquare(_ frame: AudioFrame) -> Int { frame.samples.reduce(0) { $0 + Int($1) * Int($1) } / AudioFrame.length }

  // Two seconds in buffers of 100 ms come out as 19 frames: the converter's filter holds back less than one frame. A sine
  // at half of full scale keeps a mean square of 16,384² / 2 = 134,217,728 in every frame, within 0.1%, and reaches
  // neither end of 16 bits; silence stays 0. Plain stereo and discrete layouts of 2 and 4 channels mix to one at that level.
  @Test(arguments: [(48_000.0, AVAudioChannelCount(2), false), (44_100.0, 1, false), (16_000.0, 1, false), (48_000.0, 2, true), (48_000.0, 4, true)])
  func aSineAndSilenceAtAnyRateAndLayoutComeOutAsWholeFramesAt24kHz(rate: Double, channels: AVAudioChannelCount, discrete: Bool) throws {
    let tenth = Int(rate) / 10
    let voiced = FrameConverter(), quiet = FrameConverter()
    var sine: [AudioFrame] = [], silence: [AudioFrame] = []
    for buffer in 0..<20 {
      sine += try voiced.frames(from: self.sine(rate: rate, channels: channels, discrete: discrete, from: buffer * tenth, count: tenth, amplitude: 0.5))
      silence += try quiet.frames(from: self.sine(rate: rate, channels: channels, discrete: discrete, from: 0, count: tenth, amplitude: 0))
    }
    let level = sine.allSatisfy { abs(meanSquare($0) - 134_217_728) <= 134_218 }
    let clipped = sine.contains { $0.samples.contains(.max) || $0.samples.contains(.min) }
    let silent = silence.allSatisfy { meanSquare($0) == 0 }
    #expect(sine.count == 19)
    #expect(silence.count == 19)
    #expect(level)
    #expect(!clipped)
    #expect(silent)
  }

  // Each case: the lengths of the buffers in order, and how many frames each one completes.
  @Test func framesAreCutEvery2400SamplesInOrderAcrossBuffers() throws {
    let cases: [(lengths: [Int], completed: [Int])] = [
      ([2_399], [0]),
      ([2_399, 1], [0, 1]),
      ([2_400], [1]),
      ([2_401, 2_399], [1, 1]),
      ([1_000, 1_000, 400, 4_800, 2_400], [0, 0, 1, 2, 1]),
    ]
    for (lengths, completed) in cases {
      let converter = FrameConverter()
      var start = 0, counts: [Int] = [], frames: [AudioFrame] = []
      for length in lengths {
        let made = try converter.frames(from: ramp(from: start, count: length))
        counts.append(made.count)
        frames += made
        start += length
      }
      let inOrder = frames.enumerated().allSatisfy { index, frame in
        frame.samples.elementsEqual((index * AudioFrame.length..<(index + 1) * AudioFrame.length).map { Int16($0) })
      }
      #expect(counts == completed)
      #expect(inOrder)
    }
  }

  // A minute in buffers of 100 ms: the samples the converter holds back, measured after every buffer from the tenth
  // second, stay one number under a frame, its filter's delay, so the frames never fall behind what was heard.
  @Test(arguments: [(48_000.0, AVAudioChannelCount(2)), (44_100.0, 1)])
  func aLongTakeHoldsBackAConstantDelay(rate: Double, channels: AVAudioChannelCount) throws {
    let converter = FrameConverter()
    let tenth = Int(rate) / 10
    var frames = 0, holdbacks = Set<Int>()
    for buffer in 0..<600 {
      frames += try converter.frames(from: sine(rate: rate, channels: channels, from: buffer * tenth, count: tenth, amplitude: 0.5, hz: 1_000)).count
      let heard = Int((Double((buffer + 1) * tenth) * AudioFrame.sampleRate / rate).rounded())
      if buffer >= 99 { holdbacks.insert(heard - frames * AudioFrame.length - converter.pending.count) }
    }
    #expect(holdbacks.count == 1)
    #expect(holdbacks.allSatisfy { (0..<AudioFrame.length).contains($0) })
  }

  // A buffer of no samples mid-take, at the rates where a converter could flush on it, changes no sample after it.
  @Test(arguments: [16_000.0, 8_000.0, 48_000.0])
  func aBufferOfNoSamplesChangesNothing(rate: Double) throws {
    func heard(withEmptyBuffer: Bool) throws -> [Int16] {
      let converter = FrameConverter()
      let tenth = Int(rate) / 10
      var frames: [AudioFrame] = []
      for buffer in 0..<20 {
        if withEmptyBuffer && buffer == 10 { frames += try converter.frames(from: sine(rate: rate, from: 0, count: 0, amplitude: 0.5)) }
        frames += try converter.frames(from: sine(rate: rate, from: buffer * tenth, count: tenth, amplitude: 0.5))
      }
      return frames.flatMap(\.samples) + converter.pending
    }
    let plain = try heard(withEmptyBuffer: false), withEmpty = try heard(withEmptyBuffer: true)
    let same = plain == withEmpty
    #expect(plain.count == withEmpty.count)
    #expect(same)
  }

  // A route that changes mid-take, from 48 kHz stereo to 16 kHz mono, as a headset arriving can bring: the frames go on.
  @Test func aBufferInANewFormatContinuesTheFrames() throws {
    let converter = FrameConverter()
    var frames: [AudioFrame] = []
    for buffer in 0..<10 { frames += try converter.frames(from: sine(rate: 48_000, channels: 2, from: buffer * 4_800, count: 4_800, amplitude: 0.5)) }
    for buffer in 0..<10 { frames += try converter.frames(from: sine(rate: 16_000, from: buffer * 1_600, count: 1_600, amplitude: 0.5)) }
    let level = frames.allSatisfy { abs(meanSquare($0) - 134_217_728) <= 134_218 }
    #expect(frames.count == 19)
    #expect(level)
  }

  @Test func aBufferWithNoRateIsAFormatFailure() throws {
    let buffer = AVAudioPCMBuffer(pcmFormat: AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 0, channels: 1, interleaved: false)!,
                                  frameCapacity: 100)!
    buffer.frameLength = 100
    #expect(throws: CaptureFailure.format) { try FrameConverter().frames(from: buffer) }
  }

  @Test func aFrameIsSentAs4800BytesLowByteFirst() {
    var samples = [Int16](repeating: 0, count: AudioFrame.length)
    samples[0] = 0x0102
    samples[1] = -2
    samples[AudioFrame.length - 1] = .min
    let bytes = AudioFrame(samples: samples).bytes
    #expect(bytes.count == 4_800)
    #expect(Array(bytes.prefix(4)) == [0x02, 0x01, 0xFE, 0xFF])
    #expect(Array(bytes.suffix(2)) == [0x00, 0x80])
  }

  // Printed, described, dumped, mirrored or carried by an event, a frame shows its length and none of its samples, and a
  // converter holding samples back shows none of them either.
  @Test func neitherAFrameNorAConverterShowsASample() throws {
    let frame = AudioFrame(samples: [Int16](repeating: 12_345, count: AudioFrame.length))
    let converter = FrameConverter()
    _ = try converter.frames(from: ramp(from: 12_345, count: 1))
    let event = MicrophoneCapture.Event.frame(frame)
    var shown = [String(describing: frame), String(reflecting: frame), "\(frame)", String(describing: event), String(reflecting: event),
                 String(describing: converter), String(reflecting: converter)]
    for value in [frame, converter, event] as [Any] {
      var dumped = ""
      dump(value, to: &dumped)
      shown.append(dumped)
    }
    let leaks = shown.filter { $0.contains("12345") }.count
    #expect(converter.pending.count == 1)
    #expect(leaks == 0)
    #expect(Mirror(reflecting: frame).children.isEmpty && Mirror(reflecting: converter).children.isEmpty)
  }
}
