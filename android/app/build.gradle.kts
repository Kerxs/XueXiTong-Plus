plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
    id("com.chaquo.python")
}

// The task code is shared with the desktop app: copy it from the repository root instead
// of keeping a second copy (ui/ only contributes its Qt-free modules).
val repoRoot: File = rootProject.projectDir.parentFile
val sharedPython = layout.buildDirectory.dir("generated/sharedPython")
val sharedAssets = layout.buildDirectory.dir("generated/sharedAssets")
val ocrModel: File = repoRoot.resolve(".venv/Lib/site-packages/ddddocr/common_old.onnx")
val testRelease = providers.gradleProperty("xxtplus.testRelease").orNull == "true"

val syncSharedPython by tasks.registering(Sync::class) {
    from(repoRoot) {
        include("main.py", "api/*.py", "core/*.py", "ui/output_parser.py", "ui/advanced.py", "ui/cloudmodels.py")
    }
    into(sharedPython)
}

// Data files the task code opens by path (resource/font_map_table.json); copied out of the
// APK into the app's files directory at start, see PythonBridge.kt.
val syncSharedAssets by tasks.registering(Sync::class) {
    from(repoRoot) { include("resource/*.json", "config_template.ini") }
    // Captcha OCR (CaptchaOcr.kt): the desktop's ddddocr model, taken from the build venv so the
    // phone and the desktop always run the same file (13.6 MB, not kept in the repository). Its
    // character table is assets/ocr/charset.json (android/tools/export_ocr_assets.py).
    from(ocrModel) { into("ocr") }
    into(sharedAssets)
    doFirst {
        if (!ocrModel.isFile) {
            throw GradleException("找不到验证码识别模型 $ocrModel：先在仓库根目录建好 .venv 并安装 requirements-desktop.txt（含 ddddocr）")
        }
    }
}

android {
    namespace = "io.github.kerxs.xxtplus"
    compileSdk = 35

    defaultConfig {
        applicationId = "io.github.kerxs.xxtplus"
        minSdk = 24
        targetSdk = 35
        versionCode = 10305
        versionName = "1.3.5"
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    // Release key: never in the repository. Set xxtplus.storeFile / storePassword / keyAlias /
    // keyPassword in %USERPROFILE%\.gradle\gradle.properties. Every update must be signed with the
    // same key, or phones refuse to install it over the previous version.
    val releaseStore = providers.gradleProperty("xxtplus.storeFile").orNull
    signingConfigs {
        if (releaseStore != null) {
            create("release") {
                storeFile = file(releaseStore)
                storePassword = providers.gradleProperty("xxtplus.storePassword").get()
                keyAlias = providers.gradleProperty("xxtplus.keyAlias").get()
                keyPassword = providers.gradleProperty("xxtplus.keyPassword").get()
            }
        }
    }

    // -Pxxtplus.testRelease=true: instrumented tests run against the R8-shrunk release build (and it
    // keeps ONNX Runtime for x86_64, see below), to check nothing CaptchaOcr needs was shrunk away
    if (testRelease) testBuildType = "release"

    buildTypes {
        release {
            // R8: the two dex files were 39 MB of unshrunk library code (proguard-rules.pro).
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            testProguardFiles("test-proguard-rules.pro")
            if (testRelease) proguardFiles("test-release-keep.pro")
            // Without the release key (e.g. on another machine) fall back to the debug key.
            signingConfig = signingConfigs.findByName("release") ?: signingConfigs.getByName("debug")
        }
    }

    sourceSets["main"].assets.srcDir(sharedAssets.get().asFile)

    // Native libraries (Python itself, OpenSSL, SQLite: 24 MB) are compressed inside the APK. The
    // download is about 12 MB smaller; the system unpacks them when installing.
    packaging { jniLibs { useLegacyPackaging = true } }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions { jvmTarget = "17" }
    buildFeatures { compose = true }
}

chaquopy {
    defaultConfig {
        version = "3.13"
        // Default: Chaquopy finds Python 3.13 itself (`py -3.13` on Windows). The embeddable
        // Python in ..\.build cannot be used: it has no venv module.
        providers.gradleProperty("xxtplus.buildPython").orNull?.let { buildPython(it) }
        pip {
            // requirements-desktop.txt minus:
            //  - openai: needs pydantic-core / jiter, which have no Android builds; a small
            //    compatible client is in src/main/python/openai
            //  - ddddocr: onnxruntime has no Python build for Android. Captchas are read by
            //    CaptchaOcr.kt instead (ONNX Runtime for Android, the same model), registered
            //    through api/captcha.set_ocr_handler
            install("requests")
            install("pyaes")
            install("beautifulsoup4")
            install("lxml")
            install("loguru")
            install("fonttools")
            install("tqdm")
            install("httpx[socks]")
            install("urllib3")
            install("tenacity")
            install("typing_extensions")
        }
    }
    sourceSets {
        getByName("main") {
            srcDir("src/main/python")
            srcDir(sharedPython.get().asFile)
        }
    }
}

// ONNX Runtime is the biggest native library in the APK (about 14-17 MB compressed per ABI). Phones
// are arm64; x86_64 is only there for emulators, so the release APK leaves out ONNX Runtime for
// x86_64 (captcha OCR is then unavailable there and CaptchaOcr returns ""). Debug builds keep it,
// so CaptchaOcrTest runs on an x86_64 emulator.
androidComponents {
    onVariants(selector().withBuildType("release")) { variant ->
        if (!testRelease) variant.packaging.jniLibs.excludes.add("lib/x86_64/libonnxruntime*.so")
    }
}

tasks.named("preBuild") { dependsOn(syncSharedPython, syncSharedAssets) }
tasks.matching { it.name.contains("Python", ignoreCase = false) && it.name.startsWith("merge") }
    .configureEach { dependsOn(syncSharedPython) }

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2024.12.01")
    implementation(composeBom)
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.activity:activity-compose:1.9.3")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.8.7")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.8.7")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")
    implementation("androidx.compose.ui:ui-tooling-preview")
    debugImplementation("androidx.compose.ui:ui-tooling")
    // captcha OCR (CaptchaOcr.kt): the same version as the desktop's onnxruntime
    implementation("com.microsoft.onnxruntime:onnxruntime-android:1.32.0")
    androidTestImplementation("androidx.test.ext:junit:1.2.1")
    androidTestImplementation("androidx.test:runner:1.6.2")
}
