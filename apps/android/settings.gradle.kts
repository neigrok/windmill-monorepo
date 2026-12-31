pluginManagement {
    includeBuild("conventions")

    // Maven Central refuses GitHub's machines now and then. Gradle stops at a source that fails unless it is told to go
    // on, so it is, to Google's mirror of the same files. Every version and every file's sum is written down
    // (gradle/verification-metadata.xml), so either brings the same one.
    repositories {
        google()
        mavenCentral { allowInsecureContinueWhenDisabled = true }
        maven("https://maven-central.storage-download.googleapis.com/maven2/")
    }
}

dependencyResolutionManagement {
    repositoriesMode = RepositoriesMode.FAIL_ON_PROJECT_REPOS
    repositories {
        google()
        mavenCentral { allowInsecureContinueWhenDisabled = true }
        maven("https://maven-central.storage-download.googleapis.com/maven2/")

        // What the app ships may come from the mirror too, where Central has failed. What pictures are drawn with weighs
        // 400 MB, and always does.
        exclusiveContent {
            forRepository { maven("https://maven-central.storage-download.googleapis.com/maven2/") }
            filter { includeGroup("org.robolectric") }
        }
    }
}

rootProject.name = "windmill-android"
include(":app", ":coach", ":core", ":design", ":eye", ":gallery", ":gym", ":journal", ":pictures", ":roadmap", ":shell", ":system")
