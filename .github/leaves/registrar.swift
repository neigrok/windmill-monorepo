import Observation

// Tells the readers of an observed model once the change is stored. The standard library's registrar tells them just
// before, and SwiftUI may draw them right then, while an older change still waits for its frame: they draw the old value,
// and nothing tells them again. The `@Observable` macro uses the registrar a class names for itself, so each class takes
// this one with the line `@ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()`.
nonisolated public struct DidSetRegistrar: Sendable {
  private let readers = ObservationRegistrar()

  public init() {}

  public func access<Model: Observable, Value>(_ model: Model, keyPath: KeyPath<Model, Value>) {
    readers.access(model, keyPath: keyPath)
  }

  // The macro announces a change in place, `append` among them, before it as well: nobody is told then.
  public func willSet<Model: Observable, Value>(_ model: Model, keyPath: KeyPath<Model, Value>) {}

  public func didSet<Model: Observable, Value>(_ model: Model, keyPath: KeyPath<Model, Value>) {
    readers.withMutation(of: model, keyPath: keyPath) {}
  }

  public func withMutation<Model: Observable, Value, Result>(
    of model: Model, keyPath: KeyPath<Model, Value>, _ mutation: () throws -> Result
  ) rethrows -> Result {
    defer { didSet(model, keyPath: keyPath) }
    return try mutation()
  }
}
