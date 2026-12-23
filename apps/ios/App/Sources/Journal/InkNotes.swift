import SwiftUI
import UIKit
import CoreText

// The first run's one note (J.7): *Just start typing*, handwritten over the lit caret with an arrow to it. The first tap
// lifts it.
struct InkNotes: View {
  let caret: CGRect
  let visible: Bool
  @Environment(\.dynamicTypeSize) var typeSize
  @Environment(\.accessibilityReduceMotion) var reduceMotion
  @ScaledMetric(relativeTo: .body) var handSize = JournalType.handSize
  @State var reveal = 0.0
  @State var opacity = 0.0
  @State var liftBlur = 0.0

  var body: some View {
    GeometryReader { geo in
      let large = typeSize.isAccessibilitySize
      let compact = geo.size.height < 700
      let size = min(40, handSize)
      let text = large ? String(localized: "Just start\ntyping", comment: "The first-run note over the caret at the largest text sizes, broken over two lines") : String(localized: "Just start typing")
      let origin = CGPoint(x: 30, y: caret.minY - (large ? 185 : compact ? 105 : 145))
      let width = max(1, min(geo.size.width * 0.6, geo.size.width - origin.x - 16))
      let frame = CGRect(origin: origin, size: InkLabel.textSize(text, size: size, width: width))
      // The note stands only where the whole of it fits between the top of the canvas and the caret.
      if !frame.isEmpty && frame.minY >= 8 && frame.maxY < caret.minY {
        ZStack(alignment: .topLeading) {
          InkLabel(text: text, size: size, width: width, visible: visible).offset(x: origin.x, y: origin.y)
          arrow(from: CGPoint(x: origin.x + 17, y: origin.y + (large ? 86 : 33)), to: CGPoint(x: caret.minX - 5, y: caret.minY + min(22, caret.height / 2)))
            .trim(from: 0, to: reveal).stroke(JournalPalette.lamp, style: StrokeStyle(lineWidth: 1.8, lineCap: .round, lineJoin: .round))
        }.opacity(opacity).blur(radius: reduceMotion ? 0 : liftBlur)
      }
    }.allowsHitTesting(false).accessibilityElement(children: .ignore).accessibilityHidden(true)
      .task(id: visible) {
        guard visible else {
          withAnimation(.easeOut(duration: 0.36)) { opacity = 0; liftBlur = reduceMotion ? 0 : 3 }
          return
        }
        reveal = reduceMotion ? 1 : 0
        liftBlur = 0
        withAnimation(.easeOut(duration: reduceMotion ? 0.2 : 0)) { opacity = 1 }
        guard !reduceMotion else { return }
        try? await Task.sleep(for: .milliseconds(200))
        guard !Task.isCancelled else { return }
        withAnimation(.easeOut(duration: 0.32)) { reveal = 1 }
      }
  }

  // From under the note's first word round the page's margin to the caret, pointing at it.
  func arrow(from start: CGPoint, to tip: CGPoint) -> Path {
    var path = Path()
    path.move(to: start)
    path.addCurve(to: tip, control1: CGPoint(x: 0, y: start.y + 42), control2: CGPoint(x: 4, y: tip.y - 40))
    path.move(to: CGPoint(x: tip.x - 8, y: tip.y + 4))
    path.addLine(to: tip)
    path.addLine(to: CGPoint(x: tip.x - 8, y: tip.y - 4))
    return path
  }
}

struct InkLabel: View {
  let text: String
  let size: CGFloat
  let width: CGFloat
  let visible: Bool
  @Environment(\.accessibilityReduceMotion) var reduceMotion
  @Environment(\.colorScheme) var colorScheme
  @State var shown = false
  static func textSize(_ text: String, size: CGFloat, width: CGFloat) -> CGSize {
    let font = JournalType.handFont(size: size) as CTFont
    let setter = CTFramesetterCreateWithAttributedString(NSAttributedString(string: text, attributes: [NSAttributedString.Key(kCTFontAttributeName as String): font]))
    let bounds = CTFramesetterSuggestFrameSizeWithConstraints(setter, CFRange(), nil,
      CGSize(width: max(1, width - size / 2), height: .greatestFiniteMagnitude), nil)
    let path = CGPath(rect: CGRect(x: 0, y: 0, width: max(1, width - size / 2), height: ceil(bounds.height)), transform: nil)
    guard CFArrayGetCount(CTFrameGetLines(CTFramesetterCreateFrame(setter, CFRange(), path, nil))) <= 2 else { return .zero }
    return CGSize(width: ceil(bounds.width) + size / 2, height: ceil(bounds.height) + size / 4)
  }
  var lettering: some View {
    let measured = Self.textSize(text, size: size, width: width)
    var appearance = EnvironmentValues(); appearance.colorScheme = colorScheme
    let font = JournalType.handFont(size: size) as CTFont
    let setter = CTFramesetterCreateWithAttributedString(NSAttributedString(string: text, attributes: [
      NSAttributedString.Key(kCTFontAttributeName as String): font,
      NSAttributedString.Key(kCTForegroundColorAttributeName as String): JournalPalette.lamp.resolve(in: appearance).cgColor,
    ]))
    // CoreText preserves Caveat's overhang when native Text is rasterized.
    return Canvas { context, _ in
      context.withCGContext { cg in
        cg.textMatrix = .identity
        cg.translateBy(x: 0, y: measured.height)
        cg.scaleBy(x: 1, y: -1)
        let path = CGPath(rect: CGRect(x: size / 4, y: size / 8,
          width: max(1, width - size / 2), height: measured.height - size / 4), transform: nil)
        CTFrameDraw(CTFramesetterCreateFrame(setter, CFRange(), path, nil), cg)
      }
    }.frame(width: measured.width, height: measured.height)
  }
  var body: some View {
    lettering.opacity(shown ? 1 : 0).task(id: visible) {
        guard visible else { withAnimation(.easeOut(duration: 0.18)) { shown = false }; return }
        if !reduceMotion {
          try? await Task.sleep(for: .milliseconds(520))
          guard !Task.isCancelled else { return }
        }
        withAnimation(.easeOut(duration: reduceMotion ? 0.2 : 0.16)) { shown = true }
      }
  }
}
