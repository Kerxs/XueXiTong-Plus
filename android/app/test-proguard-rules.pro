# Only for the instrumented-test APK when tests run against the release build
# (-Pxxtplus.testRelease=true): annotations referenced by androidx.test that are not on the classpath.
-dontwarn com.google.errorprone.annotations.CanIgnoreReturnValue
-dontwarn com.google.errorprone.annotations.MustBeClosed
