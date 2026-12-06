# JNA and the UniFFI bindings are reached through reflection.
-keep class com.sun.jna.** { *; }
-keep class * implements com.sun.jna.** { *; }
-keep class uniffi.excalidraw_ffi.** { *; }
-dontwarn java.awt.**
