plugins {
    alias(libs.plugins.android.application) apply false
    alias(libs.plugins.android.library) apply false
    alias(libs.plugins.kotlin.compose) apply false
    alias(libs.plugins.kotlin.serialization) apply false
    id("windmill.screens") apply false
}

// The packer of resources is another file on each system, and a build fetches its own system's alone. Nothing uses these
// two. They are named so that one machine writes down the sums of both (gradle/verification-metadata.xml).
val packers = configurations.dependencyScope("packers")
configurations.resolvable("packerOfEachSystem") { extendsFrom(packers.get()) }

dependencies {
    packers(libs.android.aapt2) {
        artifact { classifier = "linux" }
        artifact { classifier = "osx" }
    }
}
