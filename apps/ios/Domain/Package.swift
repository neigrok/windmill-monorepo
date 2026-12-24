// swift-tools-version: 6.2
import PackageDescription

let memberImportVisibility: [SwiftSetting] = [.enableUpcomingFeature("MemberImportVisibility")]
let syncCore: Target.Dependency = .product(name: "SyncCore", package: "Sync")
let syncAPI: Target.Dependency = .product(name: "SyncAPI", package: "Sync")
let syncSchema: Target.Dependency = .product(name: "SyncSchema", package: "Sync")
let syncEngine: Target.Dependency = .product(name: "SyncEngine", package: "Sync")
let syncTesting: Target.Dependency = .product(name: "SyncTesting", package: "Sync")

let package = Package(
  name: "WindmillDomain",
  platforms: [.iOS(.v18), .macOS(.v15)],
  products: [
    .library(name: "DomainKit", targets: ["DomainKit"]),
    .library(name: "DomainKitTesting", targets: ["DomainKitTesting"]),
    .library(name: "GymDomain", targets: ["GymDomain"]),
    .library(name: "JournalDomain", targets: ["JournalDomain"]),
    .library(name: "RoadmapDomain", targets: ["RoadmapDomain"]),
    .library(name: "RoadmapLayout", targets: ["RoadmapLayout"]),
  ],
  dependencies: [
    .package(path: "../Sync"),
    .package(url: "https://github.com/swiftlang/swift-syntax.git", exact: "604.0.0"),
  ],
  targets: [
    .target(name: "DomainKitNFC"),
    .target(name: "DomainKit", dependencies: ["DomainKitNFC", syncCore, syncAPI], swiftSettings: memberImportVisibility),
    .target(name: "DomainKitTesting", dependencies: ["DomainKit", syncCore, syncAPI, syncEngine, syncTesting]),
    .target(name: "JournalDomain", dependencies: ["DomainKit", syncCore, syncAPI, syncSchema], swiftSettings: memberImportVisibility),
    .target(name: "GymDomain", dependencies: ["DomainKit", syncCore, syncAPI, syncSchema], swiftSettings: memberImportVisibility),
    .target(name: "RoadmapDomain", dependencies: ["DomainKit", syncCore, syncAPI, syncSchema], swiftSettings: memberImportVisibility),
    .target(name: "RoadmapLayout"),
    .executableTarget(name: "CatalogGen", dependencies: [syncCore]),
    .testTarget(name: "DomainKitTests", dependencies: ["DomainKit", syncCore, syncAPI, syncTesting], exclude: ["Attacks"]),
    .testTarget(name: "CatalogGenTests", dependencies: ["CatalogGen", syncCore]),
    .testTarget(
      name: "DomainKitTestingTests",
      dependencies: [
        "DomainKit", "DomainKitTesting", syncCore, syncAPI, syncEngine, syncTesting, .product(name: "SyncModelServer", package: "Sync"),
        .product(name: "SyncStore", package: "Sync"),
      ]),
    .testTarget(
      name: "GymDomainTests", dependencies: ["GymDomain", "DomainKit", "DomainKitTesting", syncCore, syncAPI, syncSchema, syncEngine, syncTesting, .product(name: "SyncReplica", package: "Sync"), .product(name: "SyncModelServer", package: "Sync"), .product(name: "SyncStore", package: "Sync")]),
    .testTarget(name: "JournalDomainTests", dependencies: ["JournalDomain", "DomainKit", "DomainKitTesting", syncCore, syncAPI, syncSchema, syncEngine, syncTesting, .product(name: "SyncReplica", package: "Sync"), .product(name: "SyncModelServer", package: "Sync"), .product(name: "SyncStore", package: "Sync")]),
    .testTarget(name: "RoadmapDomainTests", dependencies: ["RoadmapDomain", "DomainKit", "DomainKitTesting", syncCore, syncAPI, syncSchema, syncEngine, syncTesting, .product(name: "SyncReplica", package: "Sync"), .product(name: "SyncModelServer", package: "Sync"), .product(name: "SyncStore", package: "Sync")]),
    .testTarget(name: "RoadmapLayoutTests", dependencies: ["RoadmapLayout"]),
    .testTarget(
      name: "LayeringTests",
      dependencies: [.product(name: "SwiftParser", package: "swift-syntax"), .product(name: "SwiftSyntax", package: "swift-syntax")],
      exclude: ["Fixtures"]),
  ],
  swiftLanguageModes: [.v6]
)
