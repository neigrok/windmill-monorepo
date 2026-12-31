import java.io.ByteArrayOutputStream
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

    // The Kotlin a library is called through, by the library's own descriptions of its calls.
    protected fun writeBindings(library: File, folder: File) {
        runCargo(listOf("build", "--bin", "uniffi-bindgen") + featureArguments(listOf("bindgen")))
        folder.deleteRecursively()
        run(
            listOf(
                "${target.get()}/debug/uniffi-bindgen", "generate", "--language", "kotlin", "--no-format",
                "--out-dir", folder.path, library.path,
            ),
        )

        // JNA looks up all that a class declares, and no phone's library exports a checksum (phone-linker.sh): one that
        // stayed declared would end the app at its start, and no test of this machine's library would say so.
        val checksum = Regex(""" *external fun uniffi_device_android_checksum_\w+\(\s*\): Int\n""")
        val written = folder.walk().single(File::isFile)
        val declared = written.readText()
        val kept = declared.replace(checksum, "")
        check(kept != declared && "uniffi_device_android_checksum_" !in kept) { "UniFFI declares its checksums in another way: $written" }

        // Every call passes this function, and it brings the library in before anything else (Library.kt). A call that
        // answers as a future would go past it.
        val callStart = "callback: (Pointer) -> U): U {\n    val status = UniffiRustCallStatusBuffer.get()\n"
        val guarded = kept.replace(callStart, callStart.replace("{\n", "{\n    works.windmill.core.Library.load()\n"))
        check(kept.split(callStart).size == 2 && "uniffiRustCallAsync" !in kept) { "UniFFI begins its calls in another way: $written" }
        written.writeText(guarded)
    }

    protected fun featureArguments(features: List<String>): List<String> =
        if (features.isEmpty()) emptyList() else listOf("--features", features.joinToString(","))
}

// The library for a phone, whole with its symbols: the app's build strips what it ships and keeps them beside it.
@DisableCachingByDefault(because = "Cargo keeps its own")
abstract class BuildPhoneLibrary @Inject constructor(private val processes: ExecOperations) : CargoTask(processes) {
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

    @get:InputFile
    @get:PathSensitive(PathSensitivity.NONE)
    abstract val linker: RegularFileProperty

    @get:InputFile
    @get:PathSensitive(PathSensitivity.NONE)
    abstract val linkerLayout: RegularFileProperty

    // The Kotlin the app is built with. No phone compares it with the library, so it is compared here.
    @get:InputDirectory
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val kotlin: DirectoryProperty

    @get:OutputDirectory
    abstract val libraries: DirectoryProperty

    @TaskAction
    fun build() {
        val hostTools = ndk.get().dir("toolchains/llvm/prebuilt").asFile.listFiles().orEmpty().single { it.isDirectory }
        val cargoHome = System.getenv("CARGO_HOME") ?: "${System.getProperty("user.home")}/.cargo"
        val rustSources = rustSources()
        // Each of what follows makes the library smaller, and android.md (Budgets) says by how much and how to do without it.
        // What a compiler does not know stops the build. Neither Cargo nor Rust promises the flags of `-Z`, which a released
        // compiler takes by RUSTC_BOOTSTRAP. Nothing but this library is built with any of it.

        // Rust's own library is built here too, out of the pinned compiler's sources (rust-src): as it is handed out it holds
        // a large sort for each type that is sorted. Its core and alloc are built fast, as they are handed out, since every
        // loop runs through them.
        val smallStandardLibrary = listOf(
            "-Zbuild-std=std,panic_unwind",
            "-Zbuild-std-features=panic-unwind,optimize_for_size",
            "--config=profile.release.package.core.opt-level=3",
            "--config=profile.release.package.alloc.opt-level=3",
        )
        // The tables by which a panic unwinds and a crash is read say how a frame lies at each call, and not after each step
        // of a function's end. LLVM lets functions share a piece of code only where that saves more than the 28 bytes which
        // the piece itself takes in those tables.
        val smallTables = listOf("-Zuse-sync-unwind=yes", "-Cllvm-args=-outliner-benefit-threshold=32")
        val smallTablesOfSqlite = "-fno-asynchronous-unwind-tables -funwind-tables"
        // Functions of the same code are kept once, whichever type each was written out for.
        val sameCodeOnce = "-Clink-arg=-Wl,--icf=all"

        val rustFlags = smallTables + listOf(
            sameCodeOnce,
            "-Clink-arg=-Wl,--build-id=sha1",
            "--remap-path-prefix=$cargoHome=cargo",
            "--remap-path-prefix=$rustSources=rust",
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
                listOf("build", "--release", "--lib", "--target", triple) + smallStandardLibrary + featureArguments(features.get()),
                mapOf(
                    "RUSTC_BOOTSTRAP" to "1",
                    "CARGO_TARGET_${variables}_LINKER" to linker.get().asFile.path,
                    "PHONE_CLANG" to compiler,
                    "CC_${triple.replace('-', '_')}" to compiler,
                    "AR_${triple.replace('-', '_')}" to "$hostTools/bin/llvm-ar",
                    "CFLAGS_${triple.replace('-', '_')}" to "-ffile-prefix-map=$cargoHome=cargo $smallTablesOfSqlite",
                    "CARGO_ENCODED_RUSTFLAGS" to rustFlags.joinToString("\u001f"),
                ),
            )

            val built = File(target.get(), "$triple/release/libdevice_android.so")
            checkBindings(built, abi)
            built.copyTo(libraries.file("$abi/${built.name}").get().asFile, overwrite = true)
        }
    }

    // The sources of the standard library that came with the pinned compiler, which rustup keeps beside it.
    private fun rustSources(): File {
        val said = ByteArrayOutputStream()
        processes.exec {
            workingDir(workspace)
            commandLine("rustc", "--print", "sysroot")
            standardOutput = said
        }

        val sources = File(said.toString().trim(), "lib/rustlib/src/rust")
        check(sources.resolve("library/Cargo.lock").isFile) {
            "The phone's library is built with Rust's standard library, whose sources are not in $sources: " +
                "`rustup toolchain install`, run in ${workspace.get()}, brings them"
        }
        return sources
    }

    private fun checkBindings(library: File, abi: String) {
        val own = temporaryDir.resolve("kotlin")
        writeBindings(library, own)

        val ownFiles = own.walk().filter(File::isFile).associate { it.relativeTo(own).path to it.readText() }
        val app = kotlin.get().asFile
        val appFiles = app.walk().filter(File::isFile).associate { it.relativeTo(app).path to it.readText() }
        check(ownFiles == appFiles) { "the library for $abi has other calls than the app's Kotlin: $library and $app" }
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

        writeBindings(library, kotlin.get().asFile)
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

        val bindings = tasks.register<GenerateBindings>("generate${title}Bindings") {
            features = probe
            hostLibraries = layout.buildDirectory.dir("host-library/${variant.name}")
        }
        variant.sources.kotlin?.addGeneratedSourceDirectory(bindings, GenerateBindings::kotlin)

        val phoneLibrary = tasks.register<BuildPhoneLibrary>("build${title}Library") {
            features = probe
            abis = phoneAbis
            minSdk = variant.minSdk.apiLevel
            ndk = sdkComponents.ndkDirectory
            ndkVersion = android.ndkVersion
            repository = repositoryRoot
            linker = layout.projectDirectory.file("phone-linker.sh")
            linkerLayout = layout.projectDirectory.file("phone-library.ld")
            kotlin = bindings.flatMap { it.kotlin }
        }
        variant.sources.jniLibs?.addGeneratedSourceDirectory(phoneLibrary, BuildPhoneLibrary::libraries)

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
