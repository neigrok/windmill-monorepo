plugins {
    alias(libs.plugins.kotlin.serialization)
    id("windmill.screens")
    id("windmill.pictures")
}

android {
    namespace = "works.windmill.coach"

    // Conversations and fields in memory, for the tests of every room with a Coach in it.
    testFixtures.enable = true
}

dependencies {
    implementation(project(":design"))
    implementation(libs.androidx.activity.compose)
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.kotlinx.serialization)

    testFixturesImplementation(project(":design"))
    testFixturesImplementation(libs.androidx.activity.compose)
    testFixturesImplementation(libs.kotlinx.coroutines.android)
    testImplementation(libs.junit)
    testImplementation(libs.kotlinx.coroutines.test)
}
