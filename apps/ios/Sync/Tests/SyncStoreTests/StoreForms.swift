import Foundation
import GRDB
import SyncAPI
import SyncCore
import SyncReplica
@testable import SyncStore
import SyncTesting
import Testing

// The forms a store in the field has: its `device_row` has a rowid, as this build makes it, or none, as earlier builds made it.
// A store keeps the form it was made in, whichever build opens it, so the store's tests run over both.
enum StoreForm: CaseIterable {
  case thisBuild
  case earlierBuild

  // The form the running test makes its stores in.
  @TaskLocal static var made = StoreForm.thisBuild

  // Makes an empty store in this form, with GRDB's note of the first migration, by which the open that follows passes over it.
  // This build's own is left to that open.
  func make(in writer: any DatabaseWriter) throws {
    guard self == .earlierBuild else { return }
    var first = DatabaseMigrator()
    first.registerMigration("v1") { db in
      try db.execute(sql: Schema.v1)
      try db.execute(sql: """
        DROP TABLE device_row;

        CREATE TABLE device_row (
          replica INTEGER NOT NULL REFERENCES replica ON DELETE CASCADE,
          product TEXT NOT NULL,
          key     TEXT NOT NULL,
          value   BLOB NOT NULL,
          PRIMARY KEY (replica, product, key)
        ) WITHOUT ROWID;
        """)
    }
    try first.migrate(writer)
  }
}

// Every store of these tests comes from here: a new one in the form the test runs over, any other as its file has it.
enum StoreMaker {
  static func inMemory(registry: Registry, limits: Limits = Limits(), crashPoints: CrashPoints = .none, deviceHooks: DeviceHooks = .none,
                       restampWrite: RestampWrite? = nil) throws -> Store {
    let writer = try DatabaseQueue(configuration: Schema.configuration())
    try StoreForm.made.make(in: writer)
    return try Store(writer: writer, registry: registry, limits: limits, crashPoints: crashPoints, deviceHooks: deviceHooks, restampWrite: restampWrite)
  }

  static func inMemory(holding device: LoadedDevice, registry: Registry, limits: Limits = Limits(), deviceHooks: DeviceHooks = .none,
                       restampWrite: RestampWrite? = nil) throws -> Store {
    let store = try inMemory(registry: registry, limits: limits, deviceHooks: deviceHooks, restampWrite: restampWrite)
    _ = try store.write(.firstLaunch) { _ in Planned((), ReplicaBatch(building: device)) }
    return store
  }

  static func open(path: String, registry: Registry, limits: Limits = Limits(), crashPoints: CrashPoints = .none,
                   deviceHooks: DeviceHooks = .none) throws -> Store {
    if !FileManager.default.fileExists(atPath: path) {
      let writer = try DatabaseQueue(path: path, configuration: Schema.configuration())
      try StoreForm.made.make(in: writer)
      try writer.close()
    }
    return try Store(path: path, registry: registry, limits: limits, crashPoints: crashPoints, deviceHooks: deviceHooks)
  }
}

// Runs every test of a suite over each form a store may have.
struct OverBothForms: SuiteTrait, TestTrait, TestScoping {
  let isRecursive = true

  func provideScope(for test: Test, testCase: Test.Case?, performing run: @Sendable () async throws -> Void) async throws {
    for form in StoreForm.allCases { try await StoreForm.$made.withValue(form, operation: run) }
  }
}

extension Trait where Self == OverBothForms {
  static var overBothForms: Self { Self() }
}
