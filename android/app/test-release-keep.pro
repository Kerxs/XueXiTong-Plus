# Only with -Pxxtplus.testRelease=true (never in a published APK): the test APK calls the Kotlin
# standard library inside the app under its real names, so keep them. Nothing of ONNX Runtime or
# of the app's own classes is kept by this file: the shrinking that matters is still tested.
-keep class kotlin.** { *; }
-keep class androidx.tracing.** { *; }
