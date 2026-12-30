plugins {
    id("windmill.screens")
    id("windmill.pictures")
}

android {
    namespace = "works.windmill.journal"
}

dependencies {
    implementation(project(":core"))
    implementation(project(":design"))
    implementation(libs.androidx.activity.compose)
    implementation(libs.kotlinx.coroutines.android)

    testImplementation(libs.junit)
    testImplementation(libs.kotlinx.coroutines.test)
}
