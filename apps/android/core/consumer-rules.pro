# JNA reads names as the app runs: its own classes', the generated Kotlin's native functions' and its structures' fields'.
-keep class com.sun.jna.** { *; }
-keep class * extends com.sun.jna.Structure { *; }
-keepclasseswithmembers class works.windmill.core.** { native <methods>; }

# JNA names the windows of a desktop, which a phone has none of.
-dontwarn java.awt.**
