import AVFoundation
import CoreGraphics
import Foundation
// blanks <film> <points high> [from] [to]: for each picture, the tallest stretch without ink between the head and the foot of the canvas; tells those over 90 points.
let a = CommandLine.arguments, asset = AVURLAsset(url: URL(fileURLWithPath: a[1])), high = Double(a[2])!
let from = a.count > 3 ? Double(a[3])! : 0, to = a.count > 4 ? Double(a[4])! : 1e9
let done = DispatchSemaphore(value: 0)
Task {
  let track = try await asset.loadTracks(withMediaType: .video)[0]
  let reader = try AVAssetReader(asset: asset)
  reader.timeRange = CMTimeRange(start: CMTime(seconds: from, preferredTimescale: 600), end: to > 1e8 ? .positiveInfinity : CMTime(seconds: to, preferredTimescale: 600))
  let out = AVAssetReaderTrackOutput(track: track, outputSettings: [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_420YpCbCr8BiPlanarFullRange])
  reader.add(out); reader.startReading()
  var count = 0, wide: [(Double, Double, Double)] = [], histogram: [Int: Int] = [:]
  while let sample = out.copyNextSampleBuffer() {
    guard let image = CMSampleBufferGetImageBuffer(sample) else { continue }
    CVPixelBufferLockBaseAddress(image, .readOnly)
    let w = CVPixelBufferGetWidthOfPlane(image, 0), h = CVPixelBufferGetHeightOfPlane(image, 0), row = CVPixelBufferGetBytesPerRowOfPlane(image, 0)
    let base = CVPixelBufferGetBaseAddressOfPlane(image, 0)!.assumingMemoryBound(to: UInt8.self), scale = Double(h) / high
    let top = Int(130 * scale), foot = Int((high - 110) * scale)
    var blank = 0, most = 0, at = 0
    for y in top..<foot {
      var low: UInt8 = 255, up: UInt8 = 0
      for x in stride(from: w * 26 / 402, to: w * 376 / 402, by: 2) { let v = base[y * row + x]; low = min(low, v); up = max(up, v) }
      if up - low > 28 { blank = 0 } else { blank += 1; if blank > most { most = blank; at = y } }
    }
    CVPixelBufferUnlockBaseAddress(image, .readOnly)
    count += 1
    let time = CMSampleBufferGetPresentationTimeStamp(sample).seconds, points = Double(most) / scale
    histogram[Int(points / 20) * 20, default: 0] += 1
    if points > 90 { wide.append((time, points, Double(at) / scale)) }
  }
  print("\(count) pictures; tallest stretch without ink, by 20 points: \(histogram.sorted { $0.key < $1.key }.map { "\($0.key): \($0.value)" }.joined(separator: ", "))")
  for (time, points, at) in wide.prefix(60) { print(String(format: "%.3f s: %.0f points without ink, down to %.0f", time, points, at)) }
  done.signal()
}
done.wait()
