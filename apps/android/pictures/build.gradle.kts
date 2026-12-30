plugins {
    id("windmill.screens")
}

android {
    namespace = "works.windmill.pictures"
}

dependencies {
    api(platform(libs.compose.bom))
    api(libs.compose.ui.test)
    api(libs.junit)
    api(libs.robolectric)
    implementation(libs.compose.foundation)
    implementation(libs.roborazzi)
    implementation(libs.roborazzi.compose)
}
