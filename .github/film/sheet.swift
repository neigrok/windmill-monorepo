import AVFoundation
import AppKit
// sheet <film> <from s> <step s> <count> <out.png>: pictures of a film side by side
let a = CommandLine.arguments, asset = AVURLAsset(url: URL(fileURLWithPath: a[1])), maker = AVAssetImageGenerator(asset: asset)
maker.requestedTimeToleranceBefore = .zero; maker.requestedTimeToleranceAfter = .zero; maker.maximumSize = CGSize(width: 260, height: 600)
let from = Double(a[2])!, step = Double(a[3])!, count = Int(a[4])!
let whole = try await asset.load(.duration).seconds
print("film of", whole, "s")
var pictures: [CGImage] = []
for n in 0..<count { if let p = try? await maker.image(at: CMTime(seconds: from + Double(n) * step, preferredTimescale: 600)).image { pictures.append(p) } }
let w = pictures[0].width, h = pictures[0].height, across = 10, down = (pictures.count + across - 1) / across
let c = CGContext(data: nil, width: across * (w + 6), height: down * (h + 6), bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
c.setFillColor(CGColor(red: 1, green: 0, blue: 0, alpha: 1)); c.fill(CGRect(x: 0, y: 0, width: c.width, height: c.height))
for (n, p) in pictures.enumerated() { c.draw(p, in: CGRect(x: n % across * (w + 6), y: (down - 1 - n / across) * (h + 6), width: w, height: h)) }
try NSBitmapImageRep(cgImage: c.makeImage()!).representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: a[5]))
