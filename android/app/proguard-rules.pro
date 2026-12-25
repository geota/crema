# UniFFI/JNA FFI bridge (coffee.crema.core, generated at build time from the
# de1-ffi Rust crate — see build.gradle.kts's generateUniffiBindings task).
# JNA marshals every native call by matching field/method NAMES via reflection:
# Structure subclasses are mapped using @Structure.FieldOrder("name", ...), and
# Native.register(UniffiLib::class.java, ...) binds native symbols to interface
# method names. R8 renaming or stripping any member here doesn't crash cleanly —
# it silently corrupts the struct layout / native binding. Keep this package,
# and JNA itself, completely unobfuscated and unshrunk.
-keep class coffee.crema.core.** { *; }
-keepclassmembers class coffee.crema.core.** { *; }

-keep class com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.Structure { public *; }
-keepclassmembers class * extends com.sun.jna.Structure$ByValue { public *; }
-keepclassmembers class * extends com.sun.jna.Structure$ByReference { public *; }
-keep interface com.sun.jna.Library { *; }
# JNA's aar ships desktop-only code paths (Windows/macOS dynamic loading) that
# never execute on Android but that R8 can't resolve on this classpath.
-dontwarn com.sun.jna.**

# Ktor's IntelliJ-debugger detector references desktop-JVM-only management
# classes that don't exist on Android. Dead code path at runtime (Android
# never satisfies the check that reaches it) — just missing at the bytecode
# level, so R8 needs telling not to fail the build over it.
-dontwarn java.lang.management.ManagementFactory
-dontwarn java.lang.management.RuntimeMXBean

# HiveMQ's MQTT client (#827) and what it pulls. JCTools and Netty reach some
# fields by name, through Unsafe offsets or field updaters, and read them
# nowhere else: R8 must neither remove nor rename the fields of the classes it
# keeps (HiveMQ's Android notes). Classes and methods still shrink.
-keepclassmembers class org.jctools.** { <fields>; }
-keepclassmembers class io.netty.** { <fields>; }
# Optional paths the plain-TCP client never loads: Linux epoll, MQTT over
# WebSocket (netty-codec-http), proxies, netty-tcnative (OpenSSL), log4j and
# Jetty's ALPN/NPN. Missing at the bytecode level only.
-dontwarn io.netty.channel.epoll.**
-dontwarn io.netty.handler.codec.http.**
-dontwarn io.netty.handler.proxy.**
-dontwarn io.netty.internal.tcnative.**
-dontwarn org.apache.log4j.**
-dontwarn org.apache.logging.log4j.**
-dontwarn org.eclipse.jetty.alpn.**
-dontwarn org.eclipse.jetty.npn.**

# WorkManager (the home-screen widget's, #824) starts with the process, before
# any of Crema's code, and makes its Room database and its input mergers by
# reflection. The versions Glance asks for keep those classes but not their
# constructors, which R8 now removes: the app then died at every start.
-keep class * extends androidx.room.RoomDatabase { void <init>(); }
-keep class * extends androidx.work.InputMerger { void <init>(); }
