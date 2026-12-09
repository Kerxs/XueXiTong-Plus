package io.github.kerxs.xxtplus

import android.os.SystemClock
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.UiObject2
import androidx.test.uiautomator.Until
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The phone part of the promo videos (promo/phone_record.py records the screen meanwhile). Real taps
 * on the real app, built with -Pxxtplus.promo=true so the core plays the made-up run.
 *
 * Not a test: skipped unless run with `-e promo true` (so `connectedDebugAndroidTest` stays as it
 * was). Each tap and mark goes to logcat (tag XXTPROMO, with the device clock) for the editor.
 */
@RunWith(AndroidJUnit4::class)
class PromoScript {
    private val args = InstrumentationRegistry.getArguments()
    private val device = UiDevice.getInstance(InstrumentationRegistry.getInstrumentation())

    @Before
    fun onlyForRecording() {
        assumeTrue("宣传视频录制脚本，只由 promo/phone_record.py 运行（-e promo true）", args.getString("promo") == "true")
    }

    @Test
    fun script() {
        // the instrumentation restarts the app's process, so the app is opened from here
        val ctx = InstrumentationRegistry.getInstrumentation().targetContext
        val launch = ctx.packageManager.getLaunchIntentForPackage(ctx.packageName)!!
            .addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK or android.content.Intent.FLAG_ACTIVITY_CLEAR_TASK)
        log("launch")
        ctx.startActivity(launch)
        when (args.getString("script")) {
            "tutorial" -> tutorial()
            "demo" -> demo()
            "shots" -> shots()
            else -> probe()
        }
    }

    // ---------- helpers ----------
    private fun log(line: String) = Log.i(TAG, "${System.currentTimeMillis()} $line")

    private fun mark(name: String) = log("mark $name")

    private fun pause(seconds: Double) = SystemClock.sleep((seconds * 1000).toLong())

    private fun find(sel: BySelector, timeout: Long = 8000): UiObject2 =
        device.wait(Until.findObject(sel), timeout) ?: error(
            "not found: $sel; on screen: " +
                device.findObjects(By.text(java.util.regex.Pattern.compile(".+"))).joinToString(" | ") { it.text.take(24) }
        )

    private fun text(t: String) = By.text(t)

    private fun tap(sel: BySelector, mark: String = "", settle: Double = 0.5): UiObject2 {
        val o = find(sel)
        val c = o.visibleCenter
        pause(settle)
        if (mark.isNotEmpty()) mark(mark)
        log("tap ${c.x} ${c.y}")
        o.click()
        return o
    }

    /** The text field showing this placeholder (kept: the placeholder goes once there is text). */
    private fun field(hint: String): UiObject2 = find(By.clazz("android.widget.EditText").hasDescendant(By.text(hint)))

    /** Taps the field, then types character by character (setText with a growing prefix). */
    private fun typeInto(hint: String, mark: String, s: String, cps: Double = 12.0) {
        val o = field(hint)
        tapAt(o, mark)
        pause(0.3)
        type(o, s, cps)
    }

    private fun tapAt(o: UiObject2, mark: String = "") {
        val c = o.visibleCenter
        if (mark.isNotEmpty()) mark(mark)
        log("tap ${c.x} ${c.y}")
        o.click()
    }

    private fun type(o: UiObject2, s: String, cps: Double = 12.0, from: Int = 0) {
        for (i in from + 1..s.length) {
            o.text = s.substring(0, i)
            log("key")
            pause((0.6 + Math.random() * 0.8) / cps)
        }
    }

    private fun scrollTo(sel: BySelector, maxSwipes: Int = 8): UiObject2 {
        repeat(maxSwipes) {
            device.findObject(sel)?.let { o ->
                if (o.visibleBounds.centerY() < device.displayHeight * 0.8) return o
            }
            val w = device.displayWidth
            val h = device.displayHeight
            log("swipe ${w / 2} ${(h * 0.7).toInt()} ${w / 2} ${(h * 0.4).toInt()}")
            device.swipe(w / 2, (h * 0.7).toInt(), w / 2, (h * 0.4).toInt(), 90)  // slow: no fling
            pause(0.6)
        }
        return find(sel)
    }

    // ---------- scripts ----------
    private fun probe() {
        pause(2.0)
        device.dumpWindowHierarchy(InstrumentationRegistry.getInstrumentation().targetContext.cacheDir.resolve("probe.xml"))
    }

    private fun tutorial() {
        pause(3.0)
        mark("welcome")
        pause(2.0)
        // 欢迎与声明: the first words typed, the rest at once
        val hint = "在这里输入免责声明全文"
        scrollTo(By.text(hint))
        val box = field(hint)
        tapAt(box, "disclaimer-input")
        pause(0.4)
        type(box, DISCLAIMER.take(24), cps = 12.0)
        mark("disclaimer-skip")
        box.text = DISCLAIMER
        pause(1.2)
        tap(text("下一步"), "next-1")
        pause(1.4)
        // 账号
        typeInto("手机号", "account-user", "13800000000", cps = 10.0)
        pause(0.4)
        typeInto("密码", "account-password", "promo-demo-8", cps = 11.0)
        pause(0.8)
        tap(text("下一步"), "next-2")
        pause(1.4)
        // 答题来源
        tap(text("AI 大模型"), "answer-ai")
        pause(1.0)
        tap(text("更换"), "provider")
        pause(1.0)
        tap(text("国内服务"), "region")
        pause(0.9)
        tap(text("DeepSeek"), "deepseek")
        pause(1.0)
        val key = find(By.clazz("android.widget.EditText").hasDescendant(By.textContains("API Key")))
        tapAt(key, "api-key")
        pause(0.5)
        key.text = "sk-7f3a9c2e5b8d41f6a0c4e9b2d7f1a3c8"   // pasted (made up; nothing is sent)
        pause(2.0)
        scrollTo(text("deepseek-chat"))
        tap(text("deepseek-chat"), "model")
        pause(1.0)
        scrollTo(text("测试一下"))
        tap(text("测试一下"), "test")
        pause(2.2)
        tap(text("下一步"), "next-3")
        pause(1.4)
        // 权限设置
        scrollTo(text("我已按上面的步骤设置好"))
        tap(text("我已按上面的步骤设置好"), "autostart")
        pause(1.0)
        tap(text("开始使用"), "finish")
        pause(2.0)
        // 识别课程: tick two courses, confirm
        tap(text("识别课程"), "detect")
        find(text("大学物理（上）"), 10000)
        pause(1.2)
        mark("courses")
        tap(text("大学物理（上）"), "course-1")
        pause(0.5)
        tap(text("大学英语（二）"), "course-2")
        pause(0.9)
        tap(text("确定"), "courses-ok")
        pause(1.6)
        mark("course-ids")
        tap(text("开始运行"), "start")
        pause(2.0)
        tap(text("视频"), "tab-video")
        pause(19.0)
        mark("end")
    }

    private fun demo() {
        pause(3.0)
        mark("start")
        tap(text("开始运行"), "start")
        pause(1.2)
        tap(text("视频"), "tab-video")         // the lecture plays in the preview
        pause(7.0)
        tap(text("答题"), "tab-work")          // 查找中 → answers (题库 / AI) → 100 分
        pause(8.5)
        tap(text("视频"), "tab-video-2")
        pause(4.0)
        tap(text("日志"), "tab-log")           // the network drop and recovery
        pause(9.0)
        tap(text("设置"), "nav-settings")
        pause(1.6)
        tap(text("界面"), "look")
        pause(1.2)
        tap(text("深色"), "dark")
        pause(1.8)
        device.pressBack()
        pause(1.0)
        tap(text("运行面板"), "nav-run")
        pause(0.8)
        tap(text("视频"), "tab-video-3")
        pause(5.0)
        mark("end")
    }

    /** Pictures for the README and the website: saved in the app's cache (phone_record.py pulls them). */
    private fun shots() {
        pause(2.5)
        tap(text("开始运行"))
        pause(7.5)
        snap("tasks")
        tap(text("答题"))
        pause(10.0)
        snap("quiz")
        tap(text("日志"))
        pause(12.0)
        snap("log")
        tap(text("设置"))
        pause(1.5)
        snap("settings")
        tap(text("自动完成"))
        pause(1.5)
        snap("auto")
        device.pressBack()
        pause(1.0)
        tapAt(scrollTo(text("数据与隐私")))
        pause(1.5)
        snap("data")
    }

    private fun snap(name: String) {
        val dir = java.io.File(InstrumentationRegistry.getInstrumentation().targetContext.cacheDir, "promo-shots")
        dir.mkdirs()
        device.waitForIdle()
        check(device.takeScreenshot(java.io.File(dir, "$name.png"))) { "screenshot $name" }
        log("snap $name")
    }

    companion object {
        const val TAG = "XXTPROMO"
    }
}
