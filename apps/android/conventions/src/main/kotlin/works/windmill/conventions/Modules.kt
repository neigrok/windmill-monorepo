package works.windmill.conventions

import com.android.build.api.dsl.CommonExtension
import org.gradle.api.Plugin
import org.gradle.api.Project
import org.gradle.api.plugins.JavaPluginExtension
import org.gradle.api.tasks.testing.Test
import org.gradle.api.tasks.testing.logging.TestExceptionFormat
import org.gradle.jvm.toolchain.JavaLanguageVersion

// The Android that every module is built with, and the oldest it serves (android.md D-24).
class AndroidModule : Plugin<Project> {
    override fun apply(project: Project) {
        val android = project.extensions.getByType(CommonExtension::class.java)
        android.compileSdk = 37
        android.compileSdkMinor = 2
        android.buildToolsVersion = "37.0.0"
        android.defaultConfig.minSdk = 30
        // A call that the oldest does not know ends the app there, so no release is built with one.
        android.lint.fatal += "NewApi"

        val java = project.extensions.getByType(JavaPluginExtension::class.java)
        java.toolchain.languageVersion.set(JavaLanguageVersion.of(21))

        // On GitHub the log is all that is left of a failure.
        project.tasks.withType(Test::class.java).configureEach { it.testLogging.exceptionFormat = TestExceptionFormat.FULL }
    }
}

// A library of screens, or of what screens are made of.
class ScreensModule : Plugin<Project> {
    override fun apply(project: Project) {
        project.pluginManager.apply("com.android.library")
        project.pluginManager.apply("org.jetbrains.kotlin.plugin.compose")
        project.pluginManager.apply(AndroidModule::class.java)

        project.extensions.getByType(CommonExtension::class.java).buildFeatures.compose = true
    }
}
