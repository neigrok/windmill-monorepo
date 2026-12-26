plugins {
    id("windmill.screens")
    id("windmill.pictures")
}

android {
    namespace = "works.windmill.shell"
}

dependencies {
    implementation(project(":design"))
    implementation(libs.androidx.activity.compose)
}
