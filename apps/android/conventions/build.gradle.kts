import org.jetbrains.kotlin.gradle.dsl.KotlinVersion

plugins {
    `java-gradle-plugin`
    alias(libs.plugins.kotlin.jvm)
}

kotlin {
    jvmToolchain(21)

    // Gradle reads this plugin with the Kotlin it carries itself, and understands one that is a version ahead at most.
    compilerOptions {
        languageVersion = KotlinVersion.KOTLIN_2_4
        apiVersion = KotlinVersion.KOTLIN_2_4
    }
}

dependencies {
    compileOnly(libs.android.build)
}

gradlePlugin {
    plugins {
        register("android") {
            id = "windmill.android"
            implementationClass = "works.windmill.conventions.AndroidModule"
        }
        register("screens") {
            id = "windmill.screens"
            implementationClass = "works.windmill.conventions.ScreensModule"
        }
        register("pictures") {
            id = "windmill.pictures"
            implementationClass = "works.windmill.conventions.PicturesOfScreens"
        }
    }
}
