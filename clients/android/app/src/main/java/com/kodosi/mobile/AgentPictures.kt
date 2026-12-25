package com.kodosi.mobile

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.util.Size
import com.kodosi.mobile.BuildConfig.KODOSI_PICTURE_HEAD_BYTES
import com.kodosi.mobile.BuildConfig.KODOSI_PICTURE_MAX_BYTES
import com.kodosi.mobile.BuildConfig.KODOSI_PICTURE_QUALITY
import com.kodosi.mobile.runtime.NativeRuntime
import com.kodosi.mobile.runtime.RuntimeFailure
import java.io.File
import java.io.IOException
import kotlin.math.roundToInt

internal object AgentPictures {
    // Work only on our private copy. If the original is already suitable it stays in place.
    fun prepare(context: Context, file: File): Boolean {
        try {
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeFile(file.path, bounds)
            if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return false
            val head = file.inputStream().use { it.readNBytes(KODOSI_PICTURE_HEAD_BYTES) }
            val side = NativeRuntime.pictureSide(head, bounds.outWidth, bounds.outHeight, file.length())
            if (side > 0) encode(file, side)
            return true
        } catch (_: IOException) {
            unreadable(context)
        }
    }

    private fun encode(file: File, longest: Int) {
        var bitmap = ImageDecoder.createSource(file).bitmap(longest, ImageDecoder.ALLOCATOR_SOFTWARE)
        var png = bitmap.hasAlpha()
        try {
            while (true) {
                val format = if (png) Bitmap.CompressFormat.PNG else Bitmap.CompressFormat.JPEG
                val quality = if (png) 100 else KODOSI_PICTURE_QUALITY
                if (!file.outputStream().use { bitmap.compress(format, quality, it) }) throw IOException()
                if (file.length() in 1..KODOSI_PICTURE_MAX_BYTES) return
                if (minOf(bitmap.width, bitmap.height) < 4) throw IOException()
                if (png && bitmap.covers()) {
                    png = false
                } else {
                    val smaller = Bitmap.createScaledBitmap(bitmap, bitmap.width * 3 / 4, bitmap.height * 3 / 4, true)
                    bitmap.recycle()
                    bitmap = smaller
                }
            }
        } finally {
            bitmap.recycle()
        }
    }

    private fun Bitmap.covers(): Boolean {
        val row = IntArray(width)
        return (0 until height).all { y ->
            getPixels(row, 0, width, 0, y, width, 1)
            row.all { pixel -> pixel ushr 24 == 0xFF }
        }
    }

    fun unreadable(context: Context): Nothing = throw RuntimeFailure(context.getString(R.string.picture_unreadable))
}

/** The picture, smaller where one of its sides is longer than [side]. */
internal fun ImageDecoder.Source.bitmap(side: Int, allocator: Int = ImageDecoder.ALLOCATOR_DEFAULT): Bitmap =
    ImageDecoder.decodeBitmap(this) { decoder, info, _ ->
        decoder.allocator = allocator
        decoder.scale(info.size, side.toFloat() / maxOf(info.size.width, info.size.height))
    }

internal fun ImageDecoder.scale(size: Size, scale: Float) {
    if (scale >= 1f) return
    setTargetSize(
        (size.width * scale).roundToInt().coerceAtLeast(1),
        (size.height * scale).roundToInt().coerceAtLeast(1)
    )
}
