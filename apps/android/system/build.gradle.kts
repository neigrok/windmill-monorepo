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
    implementation(libs.androidx.credentials.play)
    implementation(libs.googleid)
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.okhttp)

    testImplementation(libs.junit)
}
