import com.android.build.api.variant.BuildConfigField

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.kotlin.serialization)
    id("windmill.android")
    id("windmill.pictures")
}

android {
    namespace = "works.windmill.app"
    ndkVersion = "30.0.16248370"

    defaultConfig {
        applicationId = "works.windmill.app"
        targetSdk = 37
        versionCode = 1
        versionName = "0.1.0"

        buildConfigField("boolean", "OFFERS_APPLE", providers.gradleProperty("windmill.offersApple").get())
        buildConfigField("boolean", "RESTORE_KEY", providers.gradleProperty("windmill.restoreKey").get())
        buildConfigField("String", "GOOGLE_CLIENT", "\"${providers.gradleProperty("windmill.googleClient").get()}\"")

        ndk {
            abiFilters += providers.gradleProperty("windmill.abis").get().split(',')
            // The library's names and lines are taken out of the app and kept beside it, to read a crash by.
            debugSymbolLevel = "FULL"
        }
    }

    androidResources {
        // Ours and no other of a library's, so that a page never mixes two. Android's own page offers these same ones.
        localeFilters += listOf("en", "bn", "de", "es", "fr", "in", "pt-rBR", "ru")
        generateLocaleConfig = true
    }

    lint {
        // What our own modules do wrong is told by the app they go into.
        checkDependencies = true
    }

    buildFeatures {
        buildConfig = true
        compose = true
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "shrinker-rules.pro")
        }

        // A release with the probe in it and a key of this machine's (packages/device/ARCHITECTURE.md).
        create("probe") {
            initWith(getByName("release"))
            signingConfig = signingConfigs.getByName("debug")
            isProfileable = true
            // The libraries in Kotlin know no probe.
            matchingFallbacks += "release"
        }

        // The release for the release drive (android.md §11.3): the same but for its two addresses and a key of this machine's.
        create("twin") {
            initWith(getByName("release"))
            signingConfig = signingConfigs.getByName("debug")
            matchingFallbacks += "release"
        }
    }

    // The build core is tested in too, so a test run makes one library for this machine and not two.
    testBuildType = "probe"
}

androidComponents {
    // The release alone speaks to the real services, as src/release says, and reports where it is told. Every other build does
    // both to the machine at the other end of the cable, without TLS: all that this takes lies in src/cable, which the release
    // is never given.
    onVariants { variant ->
        if (variant.buildType == "release") {
            val reports = providers.gradleProperty("windmill.sentryDsn").get()
            variant.buildConfigFields?.put("SENTRY_DSN", BuildConfigField("String", "\"$reports\"", null))
            return@onVariants
        }

        variant.sources.manifests.addStaticManifestFile("src/cable/AndroidManifest.xml")
        variant.sources.res?.addStaticSourceDirectory("src/cable/res")
        variant.sources.kotlin?.addStaticSourceDirectory("src/cable/kotlin")
    }
}

val hostLibrary = configurations.dependencyScope("hostLibrary")
val hostLibraryFolder = configurations.resolvable("hostLibraryFolder") { extendsFrom(hostLibrary.get()) }

dependencies {
    implementation(project(":coach"))
    implementation(project(":core"))
    implementation(project(":design"))
    implementation(project(":gym"))
    implementation(project(":journal"))
    implementation(project(":roadmap"))
    implementation(project(":shell"))
    implementation(project(":system"))
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.core.splashscreen)
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.kotlinx.serialization)
    implementation(libs.sentry.android.core)
    implementation(libs.sentry.android.ndk)
    "probeImplementation"(project(":gallery"))

    // The app opens its stores in a test as on a phone, through the library for this machine.
    hostLibrary(project(":core", "hostLibrary"))
    testImplementation(libs.androidx.credentials)
    testImplementation(libs.googleid)
    testImplementation(libs.jna)
    testImplementation(libs.junit)
    testImplementation(libs.kotlinx.coroutines.test)
}

// The products' services by their own rules, which the driver's test speaks with on a port of this machine.
val cargoTarget = providers.environmentVariable("CARGO_TARGET_DIR")
    .orElse(rootProject.file("../../packages/device/target").path)
val buildServices = tasks.register<Exec>("buildServicesOnLoopback") {
    workingDir = rootProject.file("../../packages/device")
    commandLine(
        "cargo", "build", "--locked", "--package", "device_testing", "--example", "services_on_loopback",
        "--target-dir", cargoTarget.get(),
    )
}

abstract class HostLibrary : CommandLineArgumentProvider {
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val folder: ConfigurableFileCollection

    override fun asArguments(): List<String> = listOf("-Djna.library.path=${folder.singleFile.path}")
}

tasks.withType<Test>().configureEach {
    val library = objects.newInstance<HostLibrary>()
    library.folder.from(hostLibraryFolder)
    jvmArgumentProviders.add(library)
    dependsOn(buildServices)
    systemProperty("windmill.services", "${cargoTarget.get()}/debug/examples/services_on_loopback")
    inputs.dir(rootProject.file("../../packages/api-contract/roadmap/layout")).withPathSensitivity(PathSensitivity.RELATIVE)
    // Android's cleaner, which frees what the library handed out, stands on one of Java's own that is closed to others.
    jvmArgs("--add-exports=java.base/jdk.internal.ref=ALL-UNNAMED")
}
