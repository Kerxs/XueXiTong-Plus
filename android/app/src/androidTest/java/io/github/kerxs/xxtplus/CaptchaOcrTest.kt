package io.github.kerxs.xxtplus

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The phone reads captchas exactly like the desktop's ddddocr: the samples and what ddddocr read
 * in them come from android/tools/make_ocr_samples.py (tests/test_ocr_reference.py checks the same
 * samples against ddddocr on the desktop).
 */
@RunWith(AndroidJUnit4::class)
class CaptchaOcrTest {
    @Test
    fun samplesReadLikeTheDesktop() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val samples = instrumentation.context.assets
        val app = instrumentation.targetContext
        val expected = samples.open("ocr-samples/expected.json").use {
            JSONObject(it.readBytes().toString(Charsets.UTF_8))
        }
        assertTrue(expected.length() >= 10)
        val wrong = mutableListOf<String>()
        for (name in expected.keys()) {
            val png = samples.open("ocr-samples/$name").use { it.readBytes() }
            val got = CaptchaOcr.recognize(app, png)
            if (got != expected.getString(name)) wrong += "$name: 期望 ${expected.getString(name)}，实际 $got"
        }
        assertEquals(wrong.joinToString("\n"), 0, wrong.size)
    }

    /** The way the task code uses it: Python's api/captcha through xxtplus_android's registration. */
    @Test
    fun pythonReadsThroughTheRegisteredHandler() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val app = instrumentation.targetContext
        val bridge = PythonBridge.module(app)
        assertTrue(bridge.callAttr("_register_captcha_ocr").toBoolean())
        val captcha = com.chaquo.python.Python.getInstance().getModule("api.captcha")
        val ocr = captcha.callAttr("ocr_init")
        assertTrue("ocr_init() gave None", ocr != null && ocr.toString() != "None")
        val png = instrumentation.context.assets.open("ocr-samples/sample00.png").use { it.readBytes() }
        val expected = instrumentation.context.assets.open("ocr-samples/expected.json").use {
            JSONObject(it.readBytes().toString(Charsets.UTF_8))
        }.getString("sample00.png")
        val builtins = com.chaquo.python.Python.getInstance().getBuiltins()
        val text = ocr!!.callAttr("classification", builtins.callAttr("bytes", png)).toString()
        assertEquals(expected, text)
    }

    @Test
    fun notAnImageGivesEmptyText() {
        val app = InstrumentationRegistry.getInstrumentation().targetContext
        assertEquals("", CaptchaOcr.recognize(app, byteArrayOf(1, 2, 3)))
    }
}
