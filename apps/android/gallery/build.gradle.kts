plugins {
    alias(libs.plugins.android.library)
    alias(libs.plugins.kotlin.compose)
}

val pictures = providers.gradleProperty("windmill.pictures")

// The Android that the pictures are drawn on. Gradle fetches it, so it is pinned and kept like any other library.
val drawnOn = configurations.create("drawnOn")

// Robolectric takes the Android it finds in this folder and fetches none.
class DrawnOn(@get:Classpath val android: FileCollection) : CommandLineArgumentProvider {
    override fun asArguments() =
        listOf("-Drobolectric.offline=true", "-Drobolectric.dependency.dir=${android.singleFile.parent}")
}

android {
    namespace = "works.windmill.gallery"
    compileSdk = 37
    compileSdkMinor = 2
    buildToolsVersion = "37.0.0"

    defaultConfig {
        minSdk = 30
    }

    buildFeatures {
        compose = true
    }

    testOptions {
        unitTests.isIncludeAndroidResources = true
        unitTests.all {
            it.jvmArgumentProviders.add(DrawnOn(drawnOn))
            // Shadows are drawn by the phone's own renderer alone.
            it.systemProperty("robolectric.pixelCopyRenderMode", "hardware")
            it.systemProperty("roborazzi.test.${pictures.get()}", "true")
            it.inputs.files(fileTree("pictures")).withPathSensitivity(PathSensitivity.RELATIVE)
            it.maxHeapSize = "2g"
        }
    }
}

kotlin {
    jvmToolchain(21)
}

dependencies {
    implementation(project(":design"))
    implementation(libs.androidx.activity.compose)

    testImplementation(libs.compose.ui.test)
    testImplementation(libs.junit)
    testImplementation(libs.robolectric)
    testImplementation(libs.roborazzi)
    testImplementation(libs.roborazzi.compose)
    drawnOn(libs.robolectric.android) { isTransitive = false }
}
