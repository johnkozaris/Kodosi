package com.kodosi.mobile.notes

import android.graphics.Rect
import android.graphics.RectF
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.decimal
import com.kodosi.mobile.runtime.number
import com.kodosi.mobile.runtime.string
import kotlin.math.ceil
import kotlin.math.floor
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.floatOrNull

internal enum class InkTool { PEN, FINELINER, MARKER, LINE, ERASER, WEB }

/** What the page says about its pen: where a person can write, with which tool, and how that looks. */
internal class InkState(
    val areas: List<RectF>,
    private val holes: List<RectF>,
    val scale: Float,
    val unit: Double,
    val width: Double,
    eraserWidth: Double,
    /** A new number says that the page changed without the pen. */
    val paint: Long,
    val color: Int,
    val tool: InkTool
) {
    val eraserPixels = (eraserWidth * unit * scale).toFloat()
    val pixels = if (tool == InkTool.ERASER) eraserPixels else (width * unit * scale).toFloat()
    val androidInk = tool != InkTool.ERASER && tool != InkTool.WEB

    fun within(x: Float, y: Float): Boolean {
        val left = x / scale
        val top = y / scale
        return areas.any { it.contains(left, top) } && holes.none { it.contains(left, top) }
    }

    // Only arm whole pixels inside the page. A control touching any part of a pixel owns it.
    val panelArea = areas.singleOrNull()?.let {
        Rect(
            ceil(it.left * scale).toInt(),
            ceil(it.top * scale).toInt(),
            floor(it.right * scale).toInt(),
            floor(it.bottom * scale).toInt()
        ).takeUnless { rect -> rect.isEmpty }
    }
    val panelHoles = holes.map {
        Rect(
            floor(it.left * scale).toInt(),
            floor(it.top * scale).toInt(),
            ceil(it.right * scale).toInt(),
            ceil(it.bottom * scale).toInt()
        )
    }

    companion object {
        fun of(json: String): InkState? {
            val state = runCatching { RuntimeJson.parseToJsonElement(json) as? JsonObject }.getOrNull() ?: return null
            val areas = rects(state["areas"]).takeIf { it.isNotEmpty() } ?: return null
            return InkState(
                areas = areas,
                holes = rects(state["holes"]),
                scale = state.decimal("scale")?.toFloat()?.takeIf { it > 0 } ?: return null,
                unit = state.decimal("unit")?.takeIf { it > 0 } ?: return null,
                width = state.decimal("width")?.takeIf { it > 0 } ?: return null,
                eraserWidth = state.decimal("eraserWidth")?.takeIf { it > 0 } ?: return null,
                paint = state.number("paint") ?: return null,
                color = state.number("color")?.toInt() ?: return null,
                tool = when (state.string("tool")) {
                    "pen" -> InkTool.PEN
                    "fineliner" -> InkTool.FINELINER
                    "marker" -> InkTool.MARKER
                    "line" -> InkTool.LINE
                    "eraser" -> InkTool.ERASER
                    else -> InkTool.WEB
                }
            )
        }

        private fun rects(element: JsonElement?) = (element as? JsonArray).orEmpty().mapNotNull(::rect)

        fun rect(element: JsonElement?): RectF? {
            val (left, top, width, height) = (element as? JsonArray)?.takeIf { it.size == 4 }?.map {
                (it as? JsonPrimitive)?.floatOrNull?.takeIf(Float::isFinite) ?: return null
            } ?: return null
            return RectF(left, top, left + width, top + height)
        }
    }
}
