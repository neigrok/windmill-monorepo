package works.windmill.conventions

import com.android.build.api.dsl.CommonExtension
import org.gradle.api.Plugin
import org.gradle.api.Project
import org.gradle.api.artifacts.VersionCatalogsExtension
import org.gradle.api.file.FileCollection
import org.gradle.api.tasks.Classpath
import org.gradle.api.tasks.PathSensitivity
import org.gradle.api.tasks.testing.Test
import org.gradle.process.CommandLineArgumentProvider

// Lets a module's tests draw its screens on this machine, and hold them to the pictures in its folder pictures/.
class PicturesOfScreens : Plugin<Project> {
    override fun apply(project: Project) {
        val libraries = project.extensions.getByType(VersionCatalogsExtension::class.java).named("libs")
        val doing = project.providers.gradleProperty("windmill.pictures")

        // The Android that they are drawn on. Gradle fetches it, so it is pinned and kept like any other library.
        val drawnOn = project.configurations.create("drawnOn") { it.isTransitive = false }
        project.dependencies.add(drawnOn.name, libraries.findLibrary("robolectric-android").get())
        project.dependencies.add("testImplementation", project.dependencies.project(mapOf("path" to ":pictures")))

        val android = project.extensions.getByType(CommonExtension::class.java)
        android.testOptions.unitTests.isIncludeAndroidResources = true

        project.tasks.withType(Test::class.java).configureEach { test ->
            test.jvmArgumentProviders.add(DrawnOn(drawnOn))
            // Shadows are drawn by the phone's own renderer alone.
            test.systemProperty("robolectric.pixelCopyRenderMode", "hardware")
            test.systemProperty("roborazzi.test.${doing.get()}", "true")
            test.inputs.files(project.fileTree("pictures")).withPathSensitivity(PathSensitivity.RELATIVE)
            test.maxHeapSize = "2g"
        }
    }

    // Robolectric takes the Android it finds in this folder and fetches none.
    private class DrawnOn(@get:Classpath val android: FileCollection) : CommandLineArgumentProvider {
        override fun asArguments() =
            listOf("-Drobolectric.offline=true", "-Drobolectric.dependency.dir=${android.singleFile.parent}")
    }
}
