plugins {
    id("windmill.screens")
}

android {
    namespace = "works.windmill.shell"
}

dependencies {
    implementation(project(":design"))
}
