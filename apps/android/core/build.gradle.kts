import javax.inject.Inject
import org.gradle.process.ExecOperations

plugins {
    alias(libs.plugins.android.library)
    id("windmill.android")
}

val phoneAbis = providers.gradleProperty("windmill.abis").map { it.split(',') }
val repositoryRoot = layout.settingsDirectory.dir("../..")
val deviceWorkspace = repositoryRoot.dir("packages/device")
val cargoTarget = providers.environmentVariable("CARGO_TARGET_DIR")
    .orElse(deviceWorkspace.dir("target").asFile.path)

android {
    namespace = "works.windmill.core"
    ndkVersion = "30.0.16248370"

    defaultConfig {
        consumerProguardFiles("consumer-rules.pro")
    }

    buildTypes {
        // A release with the probe in it (packages/device/ARCHITECTURE.md).
        create("probe") {
            initWith(getByName("release"))
        }
    }

    // The probe's build is the one whose library answers the shared cases, so it is the one tested here.
    testBuildType = "probe"

    testOptions {
        // What the generated Kotlin asks Android for on a JVM is its version, and none is the right answer.
        unitTests.isReturnDefaultValues = true
    }
}

dependencies {
    implementation(libs.androidx.annotation)
    implementation(libs.jna) {
        artifact {
            type = "aar"
        }
    }

    // The same library with the Mac's and Linux's own halves, for the tests.
    testImplementation(libs.jna)
    testImplementation(libs.junit)
}

// Two builds of Cargo at once would wait for each other's lock and leave their libraries at one path.
abstract class CargoLine : BuildService<BuildServiceParameters.None>

abstract class CargoTask @Inject constructor(private val processes: ExecOperations) : DefaultTask() {
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val sources: ConfigurableFileCollection

    @get:Input
    abstract val features: ListProperty<String>

    @get:Internal
    abstract val workspace: DirectoryProperty

    @get:Internal
    abstract val target: Property<String>

    protected fun runCargo(arguments: List<String>, environment: Map<String, String> = emptyMap()) {
        run(listOf("cargo") + arguments + listOf("--locked", "--target-dir", target.get()), environment)
    }

    protected fun run(command: List<String>, environment: Map<String, String> = emptyMap()) {
        processes.exec {
            workingDir(workspace)
            commandLine(command)
            environment(environment)
        }
    }

    protected fun featureArguments(features: List<String>): List<String> =
        if (features.isEmpty()) emptyList() else listOf("--features", features.joinToString(","))
}

// The library for a phone, whole with its symbols: the app's build strips what it ships and keeps them beside it.
@DisableCachingByDefault(because = "Cargo keeps its own")
abstract class BuildPhoneLibrary @Inject constructor(processes: ExecOperations) : CargoTask(processes) {
    @get:Input
    abstract val abis: ListProperty<String>

    @get:Input
    abstract val minSdk: Property<Int>

    @get:Internal
    abstract val ndk: DirectoryProperty

    @get:Input
    abstract val ndkVersion: Property<String>

    // Taken out of every path the library names, so that it says nothing of the machine that built it.
    @get:Internal
    abstract val repository: DirectoryProperty

    @get:OutputDirectory
    abstract val libraries: DirectoryProperty

    @TaskAction
    fun build() {
        val hostTools = ndk.get().dir("toolchains/llvm/prebuilt").asFile.listFiles().orEmpty().single { it.isDirectory }
        val cargoHome = System.getenv("CARGO_HOME") ?: "${System.getProperty("user.home")}/.cargo"
        val rustFlags = listOf(
            "-Clink-arg=-Wl,--build-id=sha1",
            "--remap-path-prefix=$cargoHome=cargo",
            "--remap-path-prefix=${repository.get().asFile.canonicalPath}=.",
        )

        for (abi in abis.get()) {
            val triple = when (abi) {
                "arm64-v8a" -> "aarch64-linux-android"
                "x86_64" -> "x86_64-linux-android"
                else -> error("windmill.abis names $abi, and the library is built for arm64-v8a and x86_64 alone")
            }
            val variables = triple.uppercase().replace('-', '_')
            val compiler = "$hostTools/bin/$triple${minSdk.get()}-clang"

            runCargo(
                listOf("build", "--release", "--lib", "--target", triple) + featureArguments(features.get()),
                mapOf(
                    "CARGO_TARGET_${variables}_LINKER" to compiler,
                    "CC_${triple.replace('-', '_')}" to compiler,
                    "AR_${triple.replace('-', '_')}" to "$hostTools/bin/llvm-ar",
                    "CFLAGS_${triple.replace('-', '_')}" to "-ffile-prefix-map=$cargoHome=cargo",
                    "CARGO_ENCODED_RUSTFLAGS" to rustFlags.joinToString("\u001f"),
                ),
            )

            val built = File(target.get(), "$triple/release/libdevice_android.so")
            built.copyTo(libraries.file("$abi/${built.name}").get().asFile, overwrite = true)
        }
    }
}

// The library for this machine, and the Kotlin it is called through. Nothing generated is kept in the repository.
@DisableCachingByDefault(because = "Cargo keeps its own")
abstract class GenerateBindings @Inject constructor(processes: ExecOperations) : CargoTask(processes) {
    @get:OutputDirectory
    abstract val kotlin: DirectoryProperty

    @get:OutputDirectory
    abstract val hostLibraries: DirectoryProperty

    @TaskAction
    fun generate() {
        runCargo(listOf("build", "--lib") + featureArguments(features.get()))
        val built = File(target.get(), "debug/${System.mapLibraryName("device_android")}")
        val library = built.copyTo(hostLibraries.file(built.name).get().asFile, overwrite = true)

        runCargo(listOf("build", "--bin", "uniffi-bindgen") + featureArguments(listOf("bindgen")))
        kotlin.get().asFile.deleteRecursively()
        run(
            listOf(
                "${target.get()}/debug/uniffi-bindgen", "generate", "--language", "kotlin", "--no-format",
                "--out-dir", kotlin.get().asFile.path, library.path,
            ),
        )
    }
}

val cargoLine = gradle.sharedServices.registerIfAbsent("cargoLine", CargoLine::class) {
    maxParallelUsages = 1
}

tasks.withType<CargoTask>().configureEach {
    usesService(cargoLine)
    workspace = deviceWorkspace
    target = cargoTarget
    sources.from(
        fileTree(repositoryRoot.dir("packages")) {
            include("device/**", "products/**", "sync/crates/core/**", "sync/crates/replica/**", "sync/crates/replica_sqlite/**")
            include("sync/Cargo.toml")
            include("api-contract/gym/**", "api-contract/journal/**", "api-contract/roadmap/**")
            include("api-contract/roadmap-*.json", "api-contract/sync/corpus/derive/slug.json")
            exclude("**/target/**", "**/*.md")
        },
    )
}

// The library for this machine, for the tests of a module that stands on this one.
val hostLibrary = configurations.consumable("hostLibrary")

androidComponents {
    onVariants { variant ->
        val title = variant.name.replaceFirstChar(Char::uppercase)
        val probe = if (variant.buildType == "probe") listOf("probe") else emptyList()

        val phoneLibrary = tasks.register<BuildPhoneLibrary>("build${title}Library") {
            features = probe
            abis = phoneAbis
            minSdk = variant.minSdk.apiLevel
            ndk = sdkComponents.ndkDirectory
            ndkVersion = android.ndkVersion
            repository = repositoryRoot
        }
        variant.sources.jniLibs?.addGeneratedSourceDirectory(phoneLibrary, BuildPhoneLibrary::libraries)

        val bindings = tasks.register<GenerateBindings>("generate${title}Bindings") {
            features = probe
            hostLibraries = layout.buildDirectory.dir("host-library/${variant.name}")
        }
        variant.sources.kotlin?.addGeneratedSourceDirectory(bindings, GenerateBindings::kotlin)
        if (variant.buildType == "probe") {
            artifacts.add(hostLibrary.name, bindings.flatMap { it.hostLibraries })
        }
    }
}

// Lets a test find the library for this machine by its name, as a phone finds its own.
abstract class HostLibrary : CommandLineArgumentProvider {
    @get:InputDirectory
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val folder: DirectoryProperty

    override fun asArguments(): List<String> = listOf("-Djna.library.path=${folder.get().asFile.path}")
}

tasks.withType<Test>().configureEach {
    val hostLibrary = objects.newInstance<HostLibrary>()
    hostLibrary.folder = tasks.named<GenerateBindings>("generateProbeBindings").flatMap { it.hostLibraries }
    jvmArgumentProviders.add(hostLibrary)
}
