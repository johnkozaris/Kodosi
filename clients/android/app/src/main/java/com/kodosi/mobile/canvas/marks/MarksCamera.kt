package com.kodosi.mobile.canvas.marks

import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.util.Base64
import android.util.Size
import android.webkit.WebView
import com.kodosi.mobile.runtime.decimal
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.scale
import com.kodosi.mobile.ui.answer
import com.kodosi.mobile.ui.covered
import com.kodosi.mobile.ui.seen
import com.kodosi.mobile.ui.settle
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import kotlin.math.sqrt
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.doubleOrNull

/** Something on a canvas that makes pictures of itself, so that people can draw on them. */
internal interface MarksCamera {
    /** How many pixels below its top the thing begins, when it has a bar of its own. */
    suspend fun top(): Int = 0

    /** What the person sees now, see [sight]. */
    suspend fun see(): JsonObject?

    /** The picture of the view that begins at this line, as long as the page is the same. */
    suspend fun part(line: Double): JsonObject? = null

    /** The page goes on at this line, or where it was. */
    suspend fun rest(line: Double?) {}
}

/** A page that scrolls. It moves under the marks, view by view. */
internal class PageCamera(private val web: WebView, private val lifetime: Job) : MarksCamera {
    /** The page is there to see. */
    val loaded = CompletableDeferred<Unit>(lifetime)

    override suspend fun see(): JsonObject? {
        loaded.await()
        val mover = web.context.assets.open("still.js").use { it.reader().readText() }
        val script = "$mover\n({ ...kodosiPage.place(), unit: devicePixelRatio })"
        val place = web.answer(script, lifetime) as? JsonObject ?: return null
        val unit = (place.decimal("unit") ?: return null) * (place.decimal("scale") ?: return null)
        val whole = place.decimal("whole").takeIf { place["whole"] != place["height"] }
        return web.seen()?.sight(unit, whole, place.decimal("top") ?: 0.0, place["over"])
    }

    override suspend fun part(line: Double): JsonObject? {
        val top = web.answer("kodosiPage.show($line)", lifetime) as? JsonPrimitive
        return top?.doubleOrNull?.let { web.covered()?.still(it) }
    }

    override suspend fun rest(line: Double?) {
        web.answer("kodosiPage.rest(${line ?: ""})", lifetime)
        web.settle()
    }
}

/** A picture on the canvas, or one that the browser takes of its page. */
internal class PictureCamera(private val picture: suspend () -> ByteArray) : MarksCamera {
    override suspend fun see(): JsonObject? {
        val bytes = picture()
        return withContext(Dispatchers.Default) {
            lateinit var facts: ImageDecoder.ImageInfo
            val shown = bytes.picture { decoder, info ->
                facts = info
                // Every web view reads these as they are, and then nobody needs the pixels here.
                if (info.isPlain) decoder.setTargetSampleSize(16)
            }
            val size = facts.size
            if (!facts.isPlain) return@withContext shown.sight(1.0)
            sight(size.width.toDouble(), size.height.toDouble(), null, still(facts.mimeType, bytes))
        }
    }

    private val ImageDecoder.ImageInfo.isPlain
        get() = mimeType in setOf("image/png", "image/jpeg", "image/webp") && !isAnimated && size.fitting >= 1f
}

/** A picture in all the detail that a screen of any size can show. A long one stays sharp. */
internal fun ByteArray.picture(also: (ImageDecoder, ImageDecoder.ImageInfo) -> Unit = { _, _ -> }): Bitmap =
    ImageDecoder.decodeBitmap(ImageDecoder.createSource(ByteBuffer.wrap(this))) { decoder, info, _ ->
        decoder.scale(info.size, info.size.fitting)
        also(decoder, info)
    }

private val Size.fitting get() = sqrt(4096f * 4096f / (width.toFloat() * height))

/** What is to be marked, in the pixels that it counts: [unit] of the picture are one of them. */
internal suspend fun Bitmap.sight(unit: Double, whole: Double? = null, top: Double = 0.0, over: JsonElement? = null) =
    sight(width / unit, height / unit, whole, still(top, over))

private fun sight(width: Double, height: Double, whole: Double?, picture: JsonObject) =
    fields("width" to width, "height" to height, "whole" to (whole ?: height), "picture" to picture)

/** A picture as the page of the marks takes it, with its first line and the boxes of what hangs over it. */
private suspend fun Bitmap.still(top: Double, over: JsonElement? = null) = withContext(Dispatchers.Default) {
    val png = ByteArrayOutputStream().also { compress(Bitmap.CompressFormat.PNG, 100, it) }
    still("image/png", png.toByteArray(), top, over)
}

private fun still(mime: String, bytes: ByteArray, top: Double = 0.0, over: JsonElement? = null) = fields(
    "mime" to mime,
    "data" to Base64.encodeToString(bytes, Base64.NO_WRAP),
    "top" to top,
    "over" to (over ?: JsonArray(emptyList()))
)
