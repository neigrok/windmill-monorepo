plugins {
    id("com.android.application") version "9.4.1"
}

android {
    namespace = "works.windmill.app"
    compileSdk = 37
    compileSdkMinor = 2

    defaultConfig {
        applicationId = "works.windmill.app"
        minSdk = 28
        targetSdk = 37
        versionCode = 1
        versionName = "probe"
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

dependencies {
    implementation("androidx.credentials:credentials:1.6.0")
    implementation("androidx.credentials:credentials-play-services-auth:1.6.0")
}
