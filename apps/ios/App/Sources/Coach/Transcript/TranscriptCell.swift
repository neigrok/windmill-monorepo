import SwiftUI
import UIKit

// A row's content at its whole height, shown as far as the row has grown behind a soft edge, so a line fades in.
final class TranscriptCell: UICollectionViewCell {
  static let softEdge: CGFloat = 28

  private var hosted: (any UIView & UIContentView)?
  private var gap: CGFloat = 0
  private var contentHeight: CGFloat = 0
  // The height the row had when it last began to grow: what stood above it stays sharp.
  private var openedFrom: CGFloat?
  private var isFlying = false

  func show(_ content: some View, gap: CGFloat) {
    let configuration = UIHostingConfiguration { content }.margins(.all, 0).minSize(width: 0, height: 0)
    self.gap = gap

    if let hosted, hosted.supports(configuration) {
      hosted.configuration = configuration
    } else {
      hosted?.removeFromSuperview()
      let view = configuration.makeContentView()
      contentView.addSubview(view)
      hosted = view
    }
  }

  // The whole height the content takes at this width, its gap above included.
  func measuredHeight(width: CGFloat) -> CGFloat {
    guard let hosted else { return 0 }
    let fitting = CGSize(width: width, height: UIView.layoutFittingCompressedSize.height)
    let size = hosted.systemLayoutSizeFitting(fitting, withHorizontalFittingPriority: .required, verticalFittingPriority: .fittingSizeLevel)
    contentHeight = size.height
    setNeedsLayout()
    return size.height > 0 ? size.height + gap : 0
  }

  // The height the row is already known to take, its gap included, which spares measuring it again.
  func takeHeight(_ height: CGFloat) {
    contentHeight = height - gap
    setNeedsLayout()
  }

  override init(frame: CGRect) {
    super.init(frame: frame)
    contentView.clipsToBounds = true
  }

  @available(*, unavailable) required init?(coder: NSCoder) { fatalError("A transcript's cells are made in code") }

  override func prepareForReuse() {
    super.prepareForReuse()
    openedFrom = nil
    contentView.layer.mask = nil
    settled()
  }

  // A question in flight is drawn whole, over the rows it passes.
  func fly(by distance: CGFloat, opacity: Double) {
    isFlying = true
    layer.zPosition = 1
    contentView.clipsToBounds = false
    contentView.layer.mask = nil
    contentView.transform = CGAffineTransform(translationX: 0, y: distance)
    contentView.alpha = opacity
  }

  func settled() {
    guard isFlying else { return }
    isFlying = false
    layer.zPosition = 0
    contentView.clipsToBounds = true
    contentView.transform = .identity
    contentView.alpha = 1
    setNeedsLayout()
  }

  override func layoutSubviews() {
    super.layoutSubviews()
    hosted?.frame = CGRect(x: 0, y: gap, width: contentView.bounds.width, height: contentHeight)
    if !isFlying { softenEdge() }
  }

  private func softenEdge() {
    let height = contentView.bounds.height
    let hidden = gap + contentHeight - height

    guard hidden > 0.5, height > 0 else {
      openedFrom = nil
      contentView.layer.mask = nil
      return
    }

    let from = min(openedFrom ?? height, height)
    openedFrom = from

    let mask = contentView.layer.mask as? CAGradientLayer ?? CAGradientLayer()
    let fade = min(Self.softEdge, hidden, height - from)
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    mask.colors = MaskPalette.softEdge
    mask.locations = [0, NSNumber(value: Double((height - fade) / height)), 1]
    mask.frame = contentView.bounds
    contentView.layer.mask = mask
    CATransaction.commit()
  }
}

// Places the rows where the stack says they stand.
final class TranscriptLayout: UICollectionViewLayout {
  private(set) var stack: RowStack

  init(stack: RowStack) {
    self.stack = stack
    super.init()
  }

  @available(*, unavailable) required init?(coder: NSCoder) { fatalError("A transcript's layout is made in code") }

  // Takes the rows' new places, moving the reader with the row they read by `shift`. `takeRows` tells the list of rows that came or
  // went, between the two: a list told before its layout, or after it, is laid out by rows it does not hold.
  func show(_ stack: RowStack, shift: CGFloat, takeRows: () -> Void = {}) {
    self.stack = stack
    takeRows()

    let context = UICollectionViewLayoutInvalidationContext()
    context.contentOffsetAdjustment.y = shift
    invalidateLayout(with: context)
  }

  override var collectionViewContentSize: CGSize { CGSize(width: collectionView?.bounds.width ?? 0, height: stack.height) }

  override func layoutAttributesForItem(at indexPath: IndexPath) -> UICollectionViewLayoutAttributes? {
    guard stack.rows.indices.contains(indexPath.item) else { return nil }
    let row = stack.rows[indexPath.item]
    let attributes = UICollectionViewLayoutAttributes(forCellWith: indexPath)
    attributes.frame = CGRect(x: 0, y: row.y, width: collectionView?.bounds.width ?? 0, height: row.height)
    return attributes
  }

  override func layoutAttributesForElements(in rect: CGRect) -> [UICollectionViewLayoutAttributes]? {
    stack.rows(from: rect.minY, to: rect.maxY).compactMap { layoutAttributesForItem(at: IndexPath(item: $0, section: 0)) }
  }

  override func shouldInvalidateLayout(forBoundsChange bounds: CGRect) -> Bool { bounds.width != collectionView?.bounds.width }
}
