plugins {
    alias(libs.plugins.android.library)
    id("windmill.android")
}

android {
    namespace = "works.windmill.system"

    testOptions {
        // What OkHttp asks Android for on a JVM is its version, and none is the right answer.
        unitTests.isReturnDefaultValues = true
    }
}

dependencies {
    api(libs.androidx.activity)
    implementation(libs.androidx.browser)
    implementation(libs.androidx.credentials)
    implementation(libs.googleid)
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.okhttp)
    // Google's half of its sheet, which no code of ours names. Android finds it by the manifest, so the shrinker would keep it in a build whose door is shut.
    if (providers.gradleProperty("windmill.googleClient").get().isNotEmpty()) {
        implementation(libs.androidx.credentials.play)
    }

    testImplementation(libs.junit)
}
