import SyncCore

// The head a text write meets: rev 0 before any write, and none from this admission's write until step 13 numbers it.
public struct TextHead {
  // §6.11 what a write leaves of the head: steps 1–2, and the `merged` flag of step 4.
  public struct Merged {
    public let text: String
    public let conflict: Bool
    public let merged: Bool
    public let baseText: String
  }

  public let text: String
  public let rev: Int64?
  public let merged: Bool

  var isCommitted: Bool { rev.map { $0 > 0 } ?? false }

  init(text: String, rev: Int64?, merged: Bool) {
    self.text = text
    self.rev = rev
    self.merged = merged
  }

  public init(_ stored: TextState) {
    self.init(text: stored.text, rev: stored.rev, merged: stored.merged)
  }

  // `revision` answers a superseded head by its rev.
  public func merging(_ write: TextWrite, revision: (Int64) -> String?) throws(Refusal) -> Merged {
    let baseText = try baseText(of: write.base, revision: revision)
    let merge = TextMerge.diff3(base: baseText, head: text, mine: write.text)
    let isMerged = merge.conflict || (merged && !baseText.utf8.elementsEqual(text.utf8))

    return Merged(text: merge.text, conflict: merge.conflict, merged: isMerged, baseText: baseText)
  }

  func baseText(of base: TextBase, revision: (Int64) -> String?) throws(Refusal) -> String {
    switch base {
    case .text(let given):
      return given
    case .rev(let rev) where rev == self.rev:
      return text
    case .rev(let rev):
      guard let kept = revision(rev) else { throw Refusal(.baseUnknown) }
      return kept
    }
  }
}
