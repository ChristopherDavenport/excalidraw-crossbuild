// Android/JVM harness for excalidraw-crossbuild-ffi.
//
//   export JAVA_HOME=/path/to/jdk21 ANDROID_HOME=/path/to/Android/Sdk
//   ./gradlew :jvm-tests:test                      # host JVM, no NDK needed
//   ./gradlew :excalidraw:connectedDebugAndroidTest # emulator/device; builds the
//                                                  # .so files with scripts/build-android.sh
//   ./gradlew :sample:installDebug
//
// See the comments in each module's build file for the steps they run.
pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}

rootProject.name = "excalidraw-crossbuild-android"
include(":excalidraw", ":jvm-tests", ":sample")
