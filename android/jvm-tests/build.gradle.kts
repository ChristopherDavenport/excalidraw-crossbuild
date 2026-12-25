// Host-JVM tests of the generated Kotlin bindings against a host build of
// libexcalidraw_crossbuild_ffi (no NDK, no device): ./gradlew :jvm-tests:test
//
// Also produces the reference rasters for the on-device render comparison:
//   ./gradlew :jvm-tests:renderReferences
// writes build/render-ref/: for every golden render step the web conformance
// page compares, the case's scene, upstream's SVG from golden/expected, and
// headless Chromium's rasterization of that SVG at our exportCanvas size
// (expected/<case>-<step>.png), which :excalidraw's androidTest packs as
// assets.
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("org.jetbrains.kotlin.jvm")
}

val repoRoot: File = rootDir.parentFile
val generatedBindings = layout.buildDirectory.dir("generated/uniffi")
val hostLibDir = File(repoRoot, "target/release")

kotlin {
    jvmToolchain(21)
    compilerOptions { jvmTarget.set(JvmTarget.JVM_17) }
}
java { targetCompatibility = JavaVersion.VERSION_17 }

val cargoHostBuild by tasks.registering(Exec::class) {
    description = "cargo build --release -p excalidraw-crossbuild-ffi (host library for JNA)"
    workingDir = repoRoot
    commandLine("cargo", "build", "--release", "-p", "excalidraw-crossbuild-ffi")
}

val generateBindings by tasks.registering(Exec::class) {
    description = "Generate the Kotlin bindings from the host library"
    dependsOn(cargoHostBuild)
    workingDir = repoRoot
    val out = generatedBindings.get().asFile
    // regenerate whenever the library (and so its API) changes
    inputs.file(File(hostLibDir, "libexcalidraw_crossbuild_ffi.so"))
    outputs.dir(out)
    doFirst { out.deleteRecursively() }
    val lib = File(hostLibDir, "libexcalidraw_crossbuild_ffi.so").path
    commandLine(
        "bash", "-c",
        "cargo run -q --release -p excalidraw-crossbuild-ffi --bin uniffi-bindgen -- generate --library '$lib' " +
            "--language kotlin --out-dir '${out.path}' --no-format",
    )
}

sourceSets {
    test {
        kotlin.srcDir(generatedBindings)
        kotlin.srcDir("../shared-tests/src")
        // :excalidraw's helpers without android.* (FrameNameText.kt)
        kotlin.srcDir("../excalidraw/src/main/pure")
    }
}
tasks.named("compileTestKotlin") { dependsOn(generateBindings) }

dependencies {
    testImplementation("net.java.dev.jna:jna:5.17.0")
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.jetbrains.kotlinx:kotlinx-serialization-json:1.9.0")
}

tasks.test {
    systemProperty("jna.library.path", hostLibDir.path)
    systemProperty("excalidraw.testData", File(repoRoot, "crates/excalidraw-crossbuild-core/tests/data").path)
    testLogging {
        events("passed", "failed", "skipped")
        exceptionFormat = org.gradle.api.tasks.testing.logging.TestExceptionFormat.FULL
        showStandardStreams = true
    }
}

val renderRefDir = rootProject.layout.buildDirectory.dir("render-ref")

val exportRenderScenes by tasks.registering(JavaExec::class) {
    description = "Write each golden render step's scene, upstream SVG, export size and the bundled fonts' CSS"
    dependsOn("testClasses")
    classpath = sourceSets.test.get().runtimeClasspath
    mainClass.set("excalidraw.crossbuild.jvm.RenderReferencesKt")
    systemProperty("jna.library.path", hostLibDir.path)
    args(File(repoRoot, "golden/cases").path, File(repoRoot, "golden/expected").path, renderRefDir.get().asFile.path)
}

val renderReferences by tasks.registering(Exec::class) {
    description = "Rasterize upstream's SVGs with headless Chromium (Playwright), as the web conformance page does"
    dependsOn(exportRenderScenes)
    workingDir = repoRoot
    commandLine("node", File(rootDir, "render-ref/rasterize.mjs").path, renderRefDir.get().asFile.path)
}
