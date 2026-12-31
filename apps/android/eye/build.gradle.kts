plugins {
    alias(libs.plugins.android.application)
    id("windmill.android")
}

android {
    namespace = "works.windmill.eye"

    defaultConfig {
        applicationId = "works.windmill.eye"
        targetSdk = 37
    }
}
