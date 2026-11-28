import AVFAudio
import Foundation
import Testing
@testable import Windmill

// Made-up audio only: a 440 Hz sine, a ramp of running numbers and silence. An expectation names counts, made-up bytes and
// Booleans, never a frame's samples.
@Suite struct AudioFrameTests {
  // `count` samples a channel at `rate`, as a microphone hands them over: 32-bit float, a plane a channel, every channel
  // the same sine of the given amplitude from the sample `start`.
  func sine(rate: Double, channels: AVAudioChannelCount = 1, from start: Int, count: Int, amplitude: Float) -> AVAudioPCMBuffer {
    let format = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: rate, channels: channels, interleaved: false)!
    let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(count))!
    buffer.frameLength = AVAudioFrameCount(count)
    for channel in 0..<Int(channels) {
      for index in 0..<count { buffer.floatChannelData![channel][index] = amplitude * Float(sin(2 * Double.pi * 440 * Double(start + index) / rate)) }
    }
    return buffer
  }

  // The door's own format holding the running numbers from `start`, so the frames' cuts and order show exactly.
  func ramp(from start: Int, count: Int) -> AVAudioPCMBuffer {
    let format = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: 24_000, channels: 1, interleaved: true)!
    let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(count))!
    buffer.frameLength = AVAudioFrameCount(count)
    for index in 0..<count { buffer.int16ChannelData![0][index] = Int16(start + index) }
    return buffer
  }

  // Two seconds in buffers of 100 ms come out as 19 frames: the converter's filter holds back less than one frame. A sine
  // at half of full scale keeps an energy of 16,384² / 2 = 134,217,728 in every frame, within 0.1%, and reaches neither
  // end of 16 bits; silence stays 0.
  @Test(arguments: [(48_000.0, AVAudioChannelCount(2)), (44_100.0, 1), (16_000.0, 1)])
  func aSineAndSilenceAtAnyRateComeOutAsWholeFramesAt24kHz(rate: Double, channels: AVAudioChannelCount) throws {
    let tenth = Int(rate) / 10
    let voiced = FrameConverter(), quiet = FrameConverter()
    var sine: [AudioFrame] = [], silence: [AudioFrame] = []
    for buffer in 0..<20 {
      sine += try voiced.frames(from: self.sine(rate: rate, channels: channels, from: buffer * tenth, count: tenth, amplitude: 0.5))
      silence += try quiet.frames(from: self.sine(rate: rate, channels: channels, from: 0, count: tenth, amplitude: 0))
    }
    let level = sine.allSatisfy { abs($0.energy - 134_217_728) <= 134_218 }
    let clipped = sine.contains { $0.samples.contains(.max) || $0.samples.contains(.min) }
    let silent = silence.allSatisfy { $0.energy == 0 }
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

  // A route that changes mid-take, from 48 kHz stereo to 16 kHz mono, as a headset arriving can bring: the frames go on.
  @Test func aBufferInANewFormatContinuesTheFrames() throws {
    let converter = FrameConverter()
    var frames: [AudioFrame] = []
    for buffer in 0..<10 { frames += try converter.frames(from: sine(rate: 48_000, channels: 2, from: buffer * 4_800, count: 4_800, amplitude: 0.5)) }
    for buffer in 0..<10 { frames += try converter.frames(from: sine(rate: 16_000, from: buffer * 1_600, count: 1_600, amplitude: 0.5)) }
    let level = frames.allSatisfy { abs($0.energy - 134_217_728) <= 134_218 }
    #expect(frames.count == 19)
    #expect(level)
  }

  @Test func aBufferWithNoRateIsAFormatFailure() throws {
    let buffer = AVAudioPCMBuffer(pcmFormat: AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 0, channels: 1, interleaved: false)!,
                                  frameCapacity: 100)!
    buffer.frameLength = 100
    #expect(throws: CaptureFailure.format) { try FrameConverter().frames(from: buffer) }
  }

  // §5.2's energy: silence, a frame at full scale, a frame of ±104 just past SPEECH_MIN, and sums of squares of 2,399
  // and 2,400, rounded down to 0 and 1.
  @Test func aFramesEnergyIsTheSumOfItsSquaresOver2400RoundedDown() {
    func frame(_ runs: (Int16, Int)...) -> AudioFrame { AudioFrame(samples: runs.flatMap { [Int16](repeating: $0.0, count: $0.1) }) }
    let energies = [
      frame((0, 2_400)), frame((-32_768, 2_400)), frame((104, 1_200), (-104, 1_200)), frame((1, 2_399), (0, 1)), frame((1, 1_200), (-1, 1_200)),
    ].map(\.energy)
    #expect(energies == [0, 1_073_741_824, 10_816, 0, 1])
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

  // Printed, described, dumped, mirrored or carried by an event, a frame shows its length and none of its samples.
  @Test func aFrameShowsNoSample() {
    let frame = AudioFrame(samples: [Int16](repeating: 12_345, count: AudioFrame.length))
    var dumped = ""
    dump(frame, to: &dumped)
    let event = MicrophoneCapture.Event.frame(frame)
    let shown = [String(describing: frame), String(reflecting: frame), "\(frame)", dumped, String(describing: event), String(reflecting: event)]
    let leaks = shown.filter { $0.contains("12345") }.count
    #expect(leaks == 0)
    #expect(Mirror(reflecting: frame).children.isEmpty)
  }
}
