pluginManagement {
    // Two sources, as in the settings of the app.
    repositories {
        mavenCentral { allowInsecureContinueWhenDisabled = true }
        maven("https://maven-central.storage-download.googleapis.com/maven2/")
    }
}

dependencyResolutionManagement {
    repositories {
        google()
        mavenCentral { allowInsecureContinueWhenDisabled = true }
        maven("https://maven-central.storage-download.googleapis.com/maven2/")
    }
    versionCatalogs {
        create("libs") {
            from(files("../gradle/libs.versions.toml"))
        }
    }
}

rootProject.name = "conventions"
