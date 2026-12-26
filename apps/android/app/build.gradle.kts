plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

android {
    namespace = "works.windmill.app"
    compileSdk = 37
    compileSdkMinor = 2
    buildToolsVersion = "37.0.0"
    ndkVersion = "30.0.16248370"

    defaultConfig {
        applicationId = "works.windmill.app"
        minSdk = 30
        targetSdk = 37
        versionCode = 1
        versionName = "0.1.0"

        buildConfigField("String", "SENTRY_DSN", "\"${providers.gradleProperty("windmill.sentryDsn").get()}\"")

        ndk {
            abiFilters += providers.gradleProperty("windmill.abis").get().split(',')
            // The library's names and lines are taken out of the app and kept beside it, to read a crash by.
            debugSymbolLevel = "FULL"
        }
    }

    buildFeatures {
        buildConfig = true
        compose = true
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "shrinker-rules.pro")
        }

        // A release with the probe in it and a key of this machine's (packages/device/ARCHITECTURE.md).
        create("probe") {
            initWith(getByName("release"))
            signingConfig = signingConfigs.getByName("debug")
            isProfileable = true
            // The libraries in Kotlin know no probe.
            matchingFallbacks += "release"
        }
    }

    // The build core is tested in too, so a test run makes one library for this machine and not two.
    testBuildType = "probe"
}

kotlin {
    jvmToolchain(21)
}

dependencies {
    implementation(project(":core"))
    implementation(project(":design"))
    implementation(libs.androidx.activity.compose)
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.sentry.android.core)
    implementation(libs.sentry.android.ndk)
    "probeImplementation"(project(":gallery"))

    testImplementation(libs.junit)
}
