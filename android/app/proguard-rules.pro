# Code shrinking for the release APK. The native task core (libxxtplus.so) calls back into exactly
# one Kotlin method by name: TaskService.Sink.emit(String), the run's event sink. The JNI functions
# themselves are kept by the default rules (native methods keep their names).
-keep class io.github.kerxs.xxtplus.TaskService$Sink { public void emit(java.lang.String); }
-keep class io.github.kerxs.xxtplus.NativeBridge { native <methods>; }
-keepattributes *Annotation*, Signature, InnerClasses, EnclosingMethod
