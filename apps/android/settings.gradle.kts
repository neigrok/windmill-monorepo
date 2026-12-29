pluginManagement {
    includeBuild("conventions")

    repositories {
        google()
        mavenCentral()
    }
}

dependencyResolutionManagement {
    repositoriesMode = RepositoriesMode.FAIL_ON_PROJECT_REPOS
    repositories {
        google()
        mavenCentral()

        // What pictures are drawn with weighs 400 MB, and Maven Central refuses it to GitHub's machines now and then.
        // Google's mirror holds the same files. Nothing that the app ships comes from there.
        exclusiveContent {
            forRepository { maven("https://maven-central.storage-download.googleapis.com/maven2/") }
            filter { includeGroup("org.robolectric") }
        }
    }
}

rootProject.name = "windmill-android"
include(":app", ":core", ":design", ":gallery", ":gym", ":journal", ":pictures", ":roadmap", ":shell", ":system")
