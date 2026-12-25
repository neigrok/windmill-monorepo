import Observation
import SyncObservation
import Synchronization
import Testing

@Observable final class Shelf: Sendable {
  struct Label: Sendable { var words = "" }

  @ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()
  nonisolated(unsafe) var count = 0
  nonisolated(unsafe) var books: [String] = []
  nonisolated(unsafe) var label = Label()
}

struct DidSetRegistrarTests {
  // What a reader of `value` reads at the moment it is told of `change`, for each time it is told.
  func told<Value: Sendable>(of change: () -> Void, reading value: @escaping @Sendable () -> Value) -> [Value] {
    let read = Mutex<[Value]>([])
    withObservationTracking { _ = value() } onChange: {
      let now = value()
      read.withLock { $0.append(now) }
    }
    change()
    return read.withLock { $0 }
  }

  @Test func aReaderToldOfAChangeReadsTheNewValue() {
    let shelf = Shelf()

    #expect(told(of: { shelf.count = 3 }, reading: { shelf.count }) == [3])
    #expect(told(of: { shelf.books.append("Knots") }, reading: { shelf.books }) == [["Knots"]])
    #expect(told(of: { shelf.label.words = "Sailing" }, reading: { shelf.label.words }) == ["Sailing"])
  }

  @Test func aReaderIsToldOnlyOfWhatItRead() {
    let shelf = Shelf()

    #expect(told(of: { shelf.books.append("Knots") }, reading: { shelf.count }) == [])
  }
}
