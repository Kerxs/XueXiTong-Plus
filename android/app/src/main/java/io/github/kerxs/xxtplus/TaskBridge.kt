package io.github.kerxs.xxtplus

import android.content.Context
import android.os.Build
import java.io.File

/** libxxtplus.so (rust/crates/xxt-android): the task core shared with the desktop app. */
object NativeBridge {
    init { System.loadLibrary("xxtplus") }

    @JvmStatic external fun setup(dataDir: String, dataKey: String, ocrModel: String, version: String, os: String)
    @JvmStatic external fun settingsSchema(): String
    @JvmStatic external fun loadSettings(config: String, template: String): String
    /** "" when saved, else the error. */
    @JvmStatic external fun saveSettings(config: String, template: String, values: String): String
    @JvmStatic external fun setupProblem(values: String): String
    @JvmStatic external fun guideProblem(values: String): String
    @JvmStatic external fun resetConfig(config: String, template: String): String
    @JvmStatic external fun feedback(): String
    @JvmStatic external fun clearStats()
    @JvmStatic external fun addCustomProvider(saved: String, name: String, endpoint: String): String
    @JvmStatic external fun removeCustomProvider(saved: String, endpoint: String): String
    @JvmStatic external fun listModels(endpoint: String, key: String, proxy: String): String
    @JvmStatic external fun testAi(endpoint: String, key: String, model: String, proxy: String): String
    @JvmStatic external fun detectLanModels(host: String): String
    @JvmStatic external fun listCourses(config: String): String
    @JvmStatic external fun dataStats(): String
    @JvmStatic external fun clearLogs(): Int
    @JvmStatic external fun exportLogs(outDir: String): String
    @JvmStatic external fun clearAccountData(config: String)
    /** Blocks until the run ends; events go to `sink.emit(json)` from the run's threads. */
    @JvmStatic external fun run(config: String, dataDir: String, pauseFile: String, sink: Any): Int
    @JvmStatic external fun answer(text: String)
    @JvmStatic external fun networkChanged()
    @JvmStatic external fun stop()
    /** 验证码识别 (tests): "" when it cannot be read. */
    @JvmStatic external fun readCaptcha(png: ByteArray): String
}

/**
 * What the app asks of the task core. Both the UI process (settings) and the :worker process (the
 * run) load the library; [ready] prepares it once per process.
 */
object TaskBridge {
    private const val TEMPLATE = "config_template.ini"
    // xz-compressed (6.1 MB instead of 6.5 deflated in the APK); the core unpacks it in memory
    private const val OCR_MODEL = "ocr/common_old.onnx.xz"

    @Volatile private var prepared = false

    fun configFile(ctx: Context) = File(ctx.filesDir, "config.ini")
    fun templateFile(ctx: Context) = File(ctx.filesDir, TEMPLATE)
    fun dataDir(ctx: Context) = File(ctx.filesDir, "data")
    fun pauseFile(ctx: Context) = File(ctx.filesDir, "pause.flag")
    fun cookiesFile(ctx: Context) = File(dataDir(ctx), "cookies.txt")

    /** Call off the main thread the first time: copies the captcha model out of the APK. */
    @Synchronized
    fun ready(ctx: Context): NativeBridge {
        if (!prepared) {
            val app = ctx.applicationContext
            copyAssets(app)
            val version = runCatching { app.packageManager.getPackageInfo(app.packageName, 0).versionName }.getOrNull() ?: ""
            // The account and keys in config.ini are stored encrypted with this key (DataKey.kt).
            NativeBridge.setup(dataDir(app).absolutePath, DataKey.hex(app), File(app.filesDir, OCR_MODEL).absolutePath,
                version, "Android ${Build.VERSION.RELEASE}")
            prepared = true
        }
        return NativeBridge
    }

    /** Files the core opens by path; refreshed whenever the APK changes. */
    private fun copyAssets(ctx: Context) {
        val files = listOf(TEMPLATE, OCR_MODEL)
        val stamp = File(ctx.filesDir, ".assets-version")
        val version = ctx.packageManager.getPackageInfo(ctx.packageName, 0).lastUpdateTime.toString()
        if (stamp.exists() && stamp.readText() == version && files.all { File(ctx.filesDir, it).exists() }) return
        for (path in files) {
            val target = File(ctx.filesDir, path)
            target.parentFile?.mkdirs()
            val part = File(target.path + ".part")
            ctx.assets.open(path).use { input -> part.outputStream().use { input.copyTo(it) } }
            part.renameTo(target)
        }
        // left by 1.3.5 (Python): no longer read
        File(ctx.filesDir, "resource").deleteRecursively()
        // the uncompressed model of earlier 1.3.6 builds (13 MB)
        File(ctx.filesDir, "ocr/common_old.onnx").delete()
        stamp.writeText(version)
    }

    fun settingsSchema(ctx: Context): String = ready(ctx).settingsSchema()
    fun loadSettings(ctx: Context): String =
        ready(ctx).loadSettings(configFile(ctx).absolutePath, templateFile(ctx).absolutePath)

    fun saveSettings(ctx: Context, valuesJson: String) {
        val error = ready(ctx).saveSettings(configFile(ctx).absolutePath, templateFile(ctx).absolutePath, valuesJson)
        if (error.isNotEmpty()) throw java.io.IOException(error)
    }

    fun setupProblem(ctx: Context, valuesJson: String): String = ready(ctx).setupProblem(valuesJson)
    fun guideProblem(ctx: Context, valuesJson: String): String = ready(ctx).guideProblem(valuesJson)
    fun feedback(ctx: Context): String = ready(ctx).feedback()
    fun clearStats(ctx: Context) = ready(ctx).clearStats()

    fun addCustomProvider(ctx: Context, saved: String, name: String, endpoint: String): String =
        ready(ctx).addCustomProvider(saved, name, endpoint)

    fun removeCustomProvider(ctx: Context, saved: String, endpoint: String): String =
        ready(ctx).removeCustomProvider(saved, endpoint)

    fun listModels(ctx: Context, endpoint: String, key: String, proxy: String): String =
        ready(ctx).listModels(endpoint, key, proxy)

    /** 测试一下: "" when the model answered, else the reason. Network: call off the main thread. */
    fun testAi(ctx: Context, endpoint: String, key: String, model: String, proxy: String = ""): String =
        ready(ctx).testAi(endpoint, key, model, proxy)

    /** 检测局域网模型: {"ok", "found": [{"endpoint", "models"}], "error"}. Network: off the main thread. */
    fun detectLanModels(ctx: Context, host: String): String = ready(ctx).detectLanModels(host)

    /** 识别课程: logs in with the saved account; slow (network), call off the main thread. */
    fun listCourses(ctx: Context): String = ready(ctx).listCourses(configFile(ctx).absolutePath)

    fun dataStats(ctx: Context): String = ready(ctx).dataStats()
    fun clearLogs(ctx: Context): Int = ready(ctx).clearLogs()

    /** 分享日志: the newest logs zipped into cache/share/ (file_paths.xml); null when there are none. */
    fun exportLogs(ctx: Context): File? =
        ready(ctx).exportLogs(File(ctx.cacheDir, "share").absolutePath).takeIf { it.isNotEmpty() }?.let { File(it) }

    fun clearAccountData(ctx: Context) = ready(ctx).clearAccountData(configFile(ctx).absolutePath)

    fun resetConfig(ctx: Context) {
        val error = ready(ctx).resetConfig(configFile(ctx).absolutePath, templateFile(ctx).absolutePath)
        if (error.isNotEmpty()) throw java.io.IOException(error)
    }
}
