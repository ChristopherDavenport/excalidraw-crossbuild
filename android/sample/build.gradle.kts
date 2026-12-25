// Minimal app: opens a bundled .excalidraw file, draws it with
// ExcalidrawCanvasRenderer, drags the tapped element through the API, saves.
//   ./gradlew :sample:installDebug && adb shell am start -n excalidraw.crossbuild.sample/.MainActivity
plugins {
    id("com.android.application")
}

android {
    namespace = "excalidraw.crossbuild.sample"
    compileSdk = 36
    defaultConfig {
        applicationId = "excalidraw.crossbuild.sample"
        minSdk = 26
        targetSdk = 36
        versionCode = 1
        versionName = "0.1"
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

dependencies {
    implementation(project(":excalidraw"))
}
