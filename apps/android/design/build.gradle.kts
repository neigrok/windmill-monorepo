plugins {
    id("windmill.screens")
}

android {
    namespace = "works.windmill.design"
}

dependencies {
    api(platform(libs.compose.bom))
    api(libs.compose.material3)
    implementation(libs.androidx.navigation)

    testImplementation(libs.junit)
}
