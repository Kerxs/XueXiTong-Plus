package io.github.kerxs.xxtplus

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * libxxtplus.so on a phone: captchas are read exactly like the desktop's ddddocr (the samples and
 * what ddddocr read in them come from android/tools/make_ocr_samples.py), and settings go through
 * the native bridge.
 */
@RunWith(AndroidJUnit4::class)
class NativeCoreTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val app = instrumentation.targetContext
    private val samples = instrumentation.context.assets

    @Test
    fun samplesReadLikeTheDesktop() {
        TaskBridge.ready(app)
        val expected = samples.open("ocr-samples/expected.json").use { JSONObject(it.readBytes().toString(Charsets.UTF_8)) }
        assertTrue(expected.length() >= 10)
        val wrong = mutableListOf<String>()
        for (name in expected.keys()) {
            val png = samples.open("ocr-samples/$name").use { it.readBytes() }
            val got = NativeBridge.readCaptcha(png)
            if (got != expected.getString(name)) wrong += "$name: 期望 ${expected.getString(name)}，实际 $got"
        }
        assertEquals(wrong.joinToString("\n"), 0, wrong.size)
    }

    @Test
    fun notAnImageGivesEmptyText() {
        TaskBridge.ready(app)
        assertEquals("", NativeBridge.readCaptcha(byteArrayOf(1, 2, 3)))
    }

    /** Same shape as TaskService.Sink: the native run calls `emit(String)` on it by name. */
    class RecordingSink {
        val events = java.util.Collections.synchronizedList(mutableListOf<JSONObject>())
        fun emit(json: String) { events += JSONObject(json) }
    }

    /**
     * The whole JNI run path: NativeBridge.run → the Rust run → events back through the sink → exit
     * code. No account is filled in, so the run ends before any login request (run.rs); statistics
     * and rules updates are off so nothing reaches the network.
     */
    @Test
    fun runReportsEventsAndEnds() {
        TaskBridge.ready(app)
        val dir = java.io.File(app.cacheDir, "run-test").apply { deleteRecursively(); mkdirs() }
        val config = java.io.File(dir, "config.ini").apply {
            writeText("[common]\nuse_cookies = false\nusername =\npassword =\ntelemetry = false\nhot_update = false\n")
        }
        val sink = RecordingSink()
        val code = NativeBridge.run(config.absolutePath, dir.absolutePath, java.io.File(dir, "pause.flag").absolutePath, sink)
        val logs = synchronized(sink.events) { sink.events.filter { it.optString("type") == "log" }.map { it.optString("message") } }
        assertEquals("exit code (2 = stopped: no account)", 2, code)
        assertTrue("events: $logs", logs.any { "账号和密码" in it })
        dir.deleteRecursively()
    }

    @Test
    fun settingsSchemaHasThePhoneFields() {
        val schema = JSONObject(TaskBridge.settingsSchema(app))
        val text = schema.toString()
        assertTrue(text.contains("\"lanmodels\""))
        assertTrue(text.contains("tiku.http_proxy"))
        assertTrue(schema.getJSONArray("basic").length() >= 7)
        JSONObject(TaskBridge.loadSettings(app))
    }
}
