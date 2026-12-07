package io.github.kerxs.xxtplus

import ai.onnxruntime.OnnxTensor
import ai.onnxruntime.OrtEnvironment
import ai.onnxruntime.OrtSession
import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import org.json.JSONObject
import java.nio.FloatBuffer
import kotlin.math.PI
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sin

/**
 * Captcha recognition on the phone, the same as the desktop's ddddocr.
 *
 * ddddocr cannot be installed in the phone's Python (onnxruntime has no Python build for Android),
 * so this runs the same model (assets/ocr/common_old.onnx, copied from the desktop's ddddocr at
 * build time) with ONNX Runtime for Android, and redoes ddddocr's preprocessing exactly: Pillow's
 * LANCZOS resize to height 64 (fixed-point, as libImaging/Resample.c), Pillow's RGB -> L formula,
 * /255, tensor [1, 1, 64, W], then CTC decoding.
 *
 * This is a line-by-line port of android/tools/ocr_reference.py, which tests/test_ocr_reference.py
 * checks against Pillow and ddddocr on the desktop; CaptchaOcrTest checks this port on a phone
 * with the same samples. Change the two together.
 *
 * Python calls [recognize] through api/captcha.set_ocr_handler (xxtplus_android.run).
 */
object CaptchaOcr {
    private const val TARGET_HEIGHT = 64
    private const val PRECISION_BITS = 32 - 8 - 2

    private val lock = Any()
    private var env: OrtEnvironment? = null
    private var session: OrtSession? = null
    private var charset: List<String> = emptyList()

    /** The text in a captcha image (PNG bytes); "" when it cannot be read. */
    @JvmStatic
    fun recognize(context: Context, png: ByteArray): String {
        val gray = decode(png) ?: return ""
        return synchronized(lock) {
            if (unavailable) return ""
            try {
                load(context)
                run(gray.first, gray.second, gray.third)
            } catch (e: UnsatisfiedLinkError) {
                // the release APK has no ONNX Runtime for x86_64 (build.gradle.kts): no OCR there
                unavailable = true
                ""
            }
        }
    }

    @Volatile private var unavailable = false

    private fun load(context: Context) {
        if (session != null) return
        val assets = context.applicationContext.assets
        val meta = assets.open("ocr/charset.json").use { JSONObject(it.readBytes().toString(Charsets.UTF_8)) }
        val chars = meta.getJSONArray("charset")
        charset = List(chars.length()) { chars.getString(it) }
        val model = assets.open("ocr/common_old.onnx").use { it.readBytes() }
        val e = OrtEnvironment.getEnvironment()
        session = e.createSession(model, OrtSession.SessionOptions())
        env = e
    }

    /** Model input from the PNG: (gray pixels 0..255 row by row, width, height). */
    private fun decode(png: ByteArray): Triple<IntArray, Int, Int>? {
        val options = BitmapFactory.Options().apply {
            inPreferredConfig = Bitmap.Config.ARGB_8888
            inPremultiplied = false
            inScaled = false
        }
        val bitmap = BitmapFactory.decodeByteArray(png, 0, png.size, options) ?: return null
        val w = bitmap.width
        val h = bitmap.height
        val argb = IntArray(w * h)
        bitmap.getPixels(argb, 0, w, 0, 0, w, h)
        bitmap.recycle()
        // How Pillow would open it: PNG colour type 3 is a palette image ("P", resized NEAREST),
        // 4 and 6 have an alpha channel ("LA" / "RGBA", resized premultiplied)
        val colorType = if (png.size > 25) png[25].toInt() and 0xff else 2
        val outW = (w * (TARGET_HEIGHT.toDouble() / h)).toInt()
        val gray = preprocess(argb, w, h, colorType == 3, colorType == 4 || colorType == 6)
        return Triple(gray, outW, TARGET_HEIGHT)
    }

    private fun run(gray: IntArray, w: Int, h: Int): String {
        val e = env ?: return ""
        val s = session ?: return ""
        val input = FloatBuffer.allocate(gray.size)
        for (v in gray) input.put(v / 255.0f)
        input.rewind()
        OnnxTensor.createTensor(e, input, longArrayOf(1, 1, h.toLong(), w.toLong())).use { tensor ->
            s.run(mapOf(s.inputNames.first() to tensor)).use { result ->
                val out = result.get(0) as OnnxTensor
                val shape = out.info.shape
                val data = out.floatBuffer
                return ctcDecode(argmax(data, shape), charset)
            }
        }
    }

    /** Per time step, the class with the highest score. Shape (seq, 1, classes) or (1, seq, classes). */
    internal fun argmax(data: FloatBuffer, shape: LongArray): IntArray {
        val classes = shape.last().toInt()
        val steps = if (shape.size == 3) (if (shape[1] == 1L) shape[0] else shape[1]).toInt() else 1
        return IntArray(steps) { t ->
            var best = 0
            var bestScore = Float.NEGATIVE_INFINITY
            val base = t * classes
            for (c in 0 until classes) {
                val v = data.get(base + c)
                if (v > bestScore) { bestScore = v; best = c }   // first maximum, like numpy.argmax
            }
            best
        }
    }

    internal fun ctcDecode(indices: IntArray, charset: List<String>): String {
        val sb = StringBuilder()
        var prev = -1
        for (idx in indices) {
            if (idx != prev && idx != 0 && idx < charset.size) sb.append(charset[idx])
            prev = idx
        }
        return sb.toString()
    }

    // ---- ocr_reference.py -------------------------------------------------------------------

    private fun sinc(x0: Double): Double {
        if (x0 == 0.0) return 1.0
        val x = x0 * PI
        return sin(x) / x
    }

    private fun lanczos(x: Double): Double = if (x >= -3.0 && x < 3.0) sinc(x) * sinc(x / 3.0) else 0.0

    /** Pillow precompute_coeffs + normalize_coeffs_8bpc: first source pixel and integer weights. */
    private fun coeffs(inSize: Int, outSize: Int): Array<Pair<Int, IntArray>> {
        val scale = inSize.toDouble() / outSize
        val filterscale = max(scale, 1.0)
        val support = 3.0 * filterscale
        val ss = 1.0 / filterscale
        return Array(outSize) { xx ->
            val center = (xx + 0.5) * scale
            var xmin = (center - support + 0.5).toInt()
            if (xmin < 0) xmin = 0
            var xmax = (center + support + 0.5).toInt()
            if (xmax > inSize) xmax = inSize
            xmax -= xmin
            val w = DoubleArray(xmax) { x -> lanczos((x + xmin - center + 0.5) * ss) }
            val total = w.sum()
            if (total != 0.0) for (i in w.indices) w[i] = w[i] / total
            val k = IntArray(xmax) { i ->
                val v = w[i] * (1 shl PRECISION_BITS)
                if (w[i] < 0) (-0.5 + v).toInt() else (0.5 + v).toInt()
            }
            xmin to k
        }
    }

    private fun clip8(v: Long): Int {
        val s = v shr PRECISION_BITS
        return if (s < 0) 0 else if (s > 255) 255 else s.toInt()
    }

    /** One channel: horizontal pass, then vertical, 8 bits in between. */
    private fun resample(ch: IntArray, w: Int, h: Int, outW: Int, outH: Int): IntArray {
        var cur = ch
        var curW = w
        if (outW != w) {
            val cx = coeffs(w, outW)
            val next = IntArray(outW * h)
            for (y in 0 until h) {
                for (x in 0 until outW) {
                    val (xmin, k) = cx[x]
                    var acc = 1L shl (PRECISION_BITS - 1)
                    for (i in k.indices) acc += cur[y * curW + xmin + i].toLong() * k[i]
                    next[y * outW + x] = clip8(acc)
                }
            }
            cur = next
            curW = outW
        }
        if (outH != h) {
            val cy = coeffs(h, outH)
            val next = IntArray(curW * outH)
            for (y in 0 until outH) {
                val (ymin, k) = cy[y]
                for (x in 0 until curW) {
                    var acc = 1L shl (PRECISION_BITS - 1)
                    for (i in k.indices) acc += cur[(ymin + i) * curW + x].toLong() * k[i]
                    next[y * curW + x] = clip8(acc)
                }
            }
            cur = next
        }
        return cur
    }

    /** Pillow ImagingScaleAffine: source coordinates by repeated addition, truncated. */
    private fun steps(inSize: Int, outSize: Int): IntArray {
        val scale = inSize.toDouble() / outSize
        var pos = scale * 0.5
        return IntArray(outSize) {
            val v = min(inSize - 1, max(0, pos.toInt()))
            pos += scale
            v
        }
    }

    private fun mul255(v: Int, a: Int): Int {
        val t = v * a + 128
        return ((t shr 8) + t) shr 8
    }

    /** The grayscale image ddddocr feeds the model (0..255), from ARGB pixels. */
    internal fun preprocess(argb: IntArray, w: Int, h: Int, palette: Boolean, hasAlpha: Boolean): IntArray {
        val outW = (w * (TARGET_HEIGHT.toDouble() / h)).toInt()
        val outH = TARGET_HEIGHT
        var r = IntArray(w * h) { (argb[it] shr 16) and 0xff }
        var g = IntArray(w * h) { (argb[it] shr 8) and 0xff }
        var b = IntArray(w * h) { argb[it] and 0xff }
        if (outW == w && outH == h) {
            // nothing to resize
        } else if (palette) {
            val xs = steps(w, outW)
            val ys = steps(h, outH)
            fun pick(c: IntArray) = IntArray(outW * outH) { c[ys[it / outW] * w + xs[it % outW]] }
            r = pick(r); g = pick(g); b = pick(b)
        } else if (hasAlpha) {
            var a = IntArray(w * h) { (argb[it] ushr 24) and 0xff }
            r = resample(IntArray(w * h) { mul255(r[it], a[it]) }, w, h, outW, outH)
            g = resample(IntArray(w * h) { mul255(g[it], a[it]) }, w, h, outW, outH)
            b = resample(IntArray(w * h) { mul255(b[it], a[it]) }, w, h, outW, outH)
            a = resample(a, w, h, outW, outH)
            fun unmul(c: IntArray) = IntArray(c.size) {
                val al = a[it]
                if (al == 0 || al == 255) c[it] else min(255, (255 * c[it]) / al)
            }
            r = unmul(r); g = unmul(g); b = unmul(b)
        } else {
            r = resample(r, w, h, outW, outH)
            g = resample(g, w, h, outW, outH)
            b = resample(b, w, h, outW, outH)
        }
        return IntArray(outW * outH) { (r[it] * 19595 + g[it] * 38470 + b[it] * 7471 + 0x8000) shr 16 }
    }
}
