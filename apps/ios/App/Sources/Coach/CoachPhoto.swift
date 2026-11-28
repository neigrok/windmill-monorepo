import Foundation
import ImageIO
import UIKit
import SyncCore

// A photo for Coach as both rooms take it (gym Coach §9.3, Roadmap Coach §9): what a composer draws of it, the device row the
// room keeps it in, and its preparation on the phone. It leaves the phone only as its model copy, with the question it was sent
// with, and never in a log, an event or a report.

// A photo as a composer and a conversation draw it: its id, its type, its size and its bytes. Gym's signed-out onboarding
// record keeps it too.
nonisolated struct CoachAttachment: Codable, Equatable, Identifiable, Sendable {
  let id: String
  let mediaType: String
  let width: Int
  let height: Int
  let bytes: Int
}

// A picture as this phone keeps it, in the `picture:<id>` device row of the room it was sent in: the original the person chose
// and the model copy that leaves the phone with the question it was sent with.
nonisolated struct CoachPictureRow: Equatable, Sendable {
  let id: String
  let mediaType: String
  let width: Int
  let height: Int
  let original: Data
  let model: Data

  var json: JSON {
    ["mediaType": .string(mediaType), "width": JSON(width), "height": JSON(height),
     "original": .string(original.base64EncodedString()), "model": .string(model.base64EncodedString())]
  }

  init(id: String, mediaType: String, width: Int, height: Int, original: Data, model: Data) {
    self.id = id; self.mediaType = mediaType; self.width = width; self.height = height; self.original = original; self.model = model
  }

  init?(id: String, json: JSON?) {
    guard let json, let mediaType = try? json.member("mediaType").asString(), let width = try? json.member("width").asInteger(),
          let height = try? json.member("height").asInteger(), let original = try? json.member("original").asString(),
          let model = try? json.member("model").asString(),
          let originalData = Data(base64Encoded: original), let modelData = Data(base64Encoded: model) else { return nil }
    self.init(id: id, mediaType: mediaType, width: Int(width), height: Int(height), original: originalData, model: modelData)
  }

  // The photo as the composer and the conversation draw it.
  var attachment: CoachAttachment { CoachAttachment(id: id, mediaType: mediaType, width: width, height: height, bytes: original.count) }
}

// A photo chosen for Coach in either room, prepared on the phone: the original within its bounds, and the model copy, a JPEG
// within the edge and the bytes a model reads (under the AI service's MAX_PICTURE).
nonisolated enum CoachPhotoPreparation {
  static let maxBytes = 5 * 1024 * 1024
  static let maxEdge = 4096
  static let modelEdge = 1568
  static let modelBytes = 1024 * 1024
  static func prepare(_ data: Data, maxBytes: Int = maxBytes) throws -> (CoachAttachment, Data) {
    guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { throw AppFailure(message: String(localized: "Choose a supported photo.")) }
    let options: [CFString: Any] = [kCGImageSourceCreateThumbnailFromImageAlways: true,
      kCGImageSourceCreateThumbnailWithTransform: true, kCGImageSourceThumbnailMaxPixelSize: maxEdge,
      kCGImageSourceShouldCacheImmediately: true]
    guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary) else {
      throw AppFailure(message: String(localized: "Choose a supported photo."))
    }
    let png = (CGImageSourceGetType(source) as String?) == "public.png"
    var current = UIImage(cgImage: image)
    while true {
      guard let encoded = png ? current.pngData() : current.jpegData(compressionQuality: 0.88) else {
        throw AppFailure(message: String(localized: "Choose a supported photo."))
      }
      if encoded.count <= maxBytes {
        let attachment = CoachAttachment(id: UUID().uuidString, mediaType: png ? "image/png" : "image/jpeg",
          width: Int(current.size.width), height: Int(current.size.height), bytes: encoded.count)
        return (attachment, encoded)
      }
      current = scaled(current, by: 0.8, png: png)
    }
  }

  // Gym Coach §9.3, Roadmap Coach §9: the model copy of a prepared photo, a JPEG within the model's edge and byte bounds, kept beside the original.
  static func modelCopy(of original: Data, attachment: CoachAttachment, maxEdge: Int = modelEdge,
                        maxBytes: Int = modelBytes) throws -> CoachPictureRow {
    guard var current = UIImage(data: original) else { throw AppFailure(message: String(localized: "That photo is unavailable. Remove it and choose it again.")) }
    let longest = max(current.size.width, current.size.height)
    if longest > CGFloat(maxEdge) { current = scaled(current, by: CGFloat(maxEdge) / longest, png: false) }
    var quality: CGFloat = 0.85
    while true {
      guard let encoded = current.jpegData(compressionQuality: quality) else { throw AppFailure(message: String(localized: "That photo is unavailable. Remove it and choose it again.")) }
      if encoded.count <= maxBytes {
        return CoachPictureRow(id: attachment.id, mediaType: attachment.mediaType, width: attachment.width, height: attachment.height,
                               original: original, model: encoded)
      }
      if quality > 0.5 { quality -= 0.15 } else { current = scaled(current, by: 0.8, png: false) }
    }
  }

  // A JPEG has no alpha, so a photo is flattened onto white before encoding; a PNG keeps its transparency.
  static func scaled(_ image: UIImage, by factor: CGFloat, png: Bool) -> UIImage {
    let size = CGSize(width: max(1, floor(image.size.width * factor)), height: max(1, floor(image.size.height * factor)))
    let format = UIGraphicsImageRendererFormat(); format.scale = 1; format.opaque = !png
    return UIGraphicsImageRenderer(size: size, format: format).image { context in
      if !png { UIColor.white.setFill(); context.fill(CGRect(origin: .zero, size: size)) }
      image.draw(in: CGRect(origin: .zero, size: size))
    }
  }
}
