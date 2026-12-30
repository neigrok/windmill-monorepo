plugins {
    alias(libs.plugins.kotlin.serialization)
    id("windmill.screens")
    id("windmill.pictures")
}

android {
    namespace = "works.windmill.roadmap"
}

dependencies {
    implementation(project(":coach"))
    implementation(project(":design"))
    implementation(libs.androidx.activity.compose)
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.kotlinx.serialization)

    testImplementation(testFixtures(project(":coach")))
    testImplementation(libs.junit)
    testImplementation(libs.kotlinx.coroutines.test)
}

tasks.withType<Test>().configureEach {
    inputs.dir(rootProject.file("../../packages/api-contract/roadmap/coach")).withPathSensitivity(PathSensitivity.RELATIVE)
}
