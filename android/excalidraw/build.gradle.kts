// Android library: the generated UniFFI bindings + libexcalidraw_crossbuild_ffi.so per
// ABI (from scripts/build-android.sh, output in dist/android) + a Canvas
// renderer for display lists.
//
// The Rust build runs as part of preBuild (task :excalidraw:cargoNdk). Pass
// -Pexcalidraw.skipRust=true to use dist/android as it is, and
// -Pexcalidraw.abis=x86_64 to build fewer ABIs.
//
// Instrumented tests: ./gradlew :excalidraw:connectedDebugAndroidTest
// The render comparison needs the references first:
//   ./gradlew :jvm-tests:renderReferences
// Results (actual/expected/diff PNGs, conformance.json, summary.txt) are
// copied to android/build/render-compare/.
import com.android.build.api.variant.AndroidComponentsExtension

plugins {
    id("com.android.library")
}

val repoRoot: File = rootDir.parentFile
val dist = File(repoRoot, "dist/android")

android {
    namespace = "excalidraw.crossbuild"
    compileSdk = 36

    defaultConfig {
        minSdk = 26
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        testInstrumentationRunnerArguments["useTestStorageService"] = "true"
        consumerProguardFiles("consumer-rules.pro")
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    sourceSets {
        getByName("main") {
            kotlin.srcDir(File(dist, "kotlin"))
            // plain Kotlin/JDK helpers, also compiled into :jvm-tests
            kotlin.srcDir("src/main/pure")
            jniLibs.srcDir(File(dist, "jniLibs"))
        }
        getByName("androidTest") {
            kotlin.srcDir("../shared-tests/src")
        }
    }
    packaging {
        jniLibs.keepDebugSymbols += "**/*.so"
    }
}

val cargoNdk by tasks.registering(Exec::class) {
    description = "scripts/build-android.sh: .so per ABI + Kotlin bindings into dist/android"
    workingDir = repoRoot
    val abis = providers.gradleProperty("excalidraw.abis").orNull
    if (abis != null) environment("ABIS", abis)
    commandLine("bash", "scripts/build-android.sh")
    onlyIf { providers.gradleProperty("excalidraw.skipRust").orNull != "true" }
}
tasks.named("preBuild") { dependsOn(cargoNdk) }

// androidTest assets: test data from crates/excalidraw-crossbuild-core/tests/data and the
// render references from :jvm-tests:renderReferences (if generated).
abstract class TestAssets : DefaultTask() {
    @get:InputDirectory abstract val testData: DirectoryProperty
    @get:Internal abstract val renderRef: DirectoryProperty
    @get:OutputDirectory abstract val output: DirectoryProperty

    @TaskAction
    fun copy() {
        val out = output.get().asFile
        out.deleteRecursively()
        project.copy {
            from(testData) { include("embed/**", "obsidian/**") }
            into(File(out, "testdata"))
        }
        val ref = renderRef.get().asFile
        if (File(ref, "manifest.json").exists()) {
            project.copy {
                from(ref) { include("manifest.json", "scenes/**", "upstream/**", "expected/**") }
                into(File(out, "render"))
            }
        }
    }
}
val testAssets = tasks.register<TestAssets>("androidTestAssets") {
    testData.set(File(repoRoot, "crates/excalidraw-crossbuild-core/tests/data"))
    renderRef.set(rootProject.layout.buildDirectory.dir("render-ref"))
    outputs.upToDateWhen { false }
}
extensions.getByType(AndroidComponentsExtension::class.java).onVariants { variant ->
    (variant as? com.android.build.api.variant.HasAndroidTest)?.androidTest?.sources?.assets
        ?.addGeneratedSourceDirectory(testAssets, TestAssets::output)
}

// Copy what the render comparison wrote through TestStorage (replacing the last run's files).
val collectRenderComparison by tasks.registering(Sync::class) {
    from(layout.buildDirectory.dir("outputs/connected_android_test_additional_output")) {
        include("**/render-compare/**")
        eachFile { path = path.substringAfter("render-compare/") }
        includeEmptyDirs = false
    }
    into(rootProject.layout.buildDirectory.dir("render-compare"))
}
tasks.matching { it.name == "connectedDebugAndroidTest" }.configureEach { finalizedBy(collectRenderComparison) }

dependencies {
    api("net.java.dev.jna:jna:5.17.0@aar")

    androidTestImplementation("androidx.test:runner:1.7.0")
    androidTestImplementation("androidx.test:rules:1.7.0")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
    androidTestImplementation("androidx.test.services:storage:1.6.0")
    androidTestImplementation("org.jetbrains.kotlinx:kotlinx-serialization-json:1.9.0")
    androidTestUtil("androidx.test.services:test-services:1.6.0")
}
