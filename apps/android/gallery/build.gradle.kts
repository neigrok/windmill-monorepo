plugins {
    alias(libs.plugins.android.library)
    alias(libs.plugins.kotlin.compose)
}

val pictures = providers.gradleProperty("windmill.pictures")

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
            it.systemProperty("roborazzi.test.${pictures.get()}", "true")
            it.maxHeapSize = "2g"
        }
    }
}

kotlin {
    jvmToolchain(21)
}

dependencies {
    implementation(project(":design"))

    testImplementation(libs.androidx.activity.compose)
    testImplementation(libs.compose.ui.test)
    testImplementation(libs.junit)
    testImplementation(libs.robolectric)
    testImplementation(libs.roborazzi)
    testImplementation(libs.roborazzi.compose)
}
