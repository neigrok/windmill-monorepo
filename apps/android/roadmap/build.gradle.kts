plugins {
    alias(libs.plugins.kotlin.serialization)
    id("windmill.screens")
    id("windmill.pictures")
}

android {
    namespace = "works.windmill.roadmap"
}

dependencies {
    implementation(project(":design"))
    implementation(libs.androidx.activity.compose)
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.kotlinx.serialization)

    testImplementation(libs.junit)
    testImplementation(libs.kotlinx.coroutines.test)
}
