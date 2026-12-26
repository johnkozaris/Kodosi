package com.kodosi.mobile.chat.pictures

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.AnimationSpec
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.snap
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculateCentroidSize
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.geometry.isSpecified
import androidx.compose.ui.geometry.lerp
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.input.pointer.util.addPointerInputChange
import androidx.compose.ui.util.lerp
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

private enum class Hold { UNDECIDED, ZOOM, FALL, ELSEWHERE }

internal suspend fun PointerInputScope.pictureGestures(zoom: PageZoom, motion: ViewerMotion) {
    awaitEachGesture {
        awaitFirstDown(requireUnconsumed = false)
        val velocity = VelocityTracker()
        var hold = Hold.UNDECIDED
        var pinched = 1f
        var moved = Offset.Zero
        do {
            val event = awaitPointerEvent()
            val pinch = event.calculateZoom()
            val pan = event.calculatePan()
            if (hold == Hold.UNDECIDED) {
                pinched *= pinch
                moved += pan
                val slop = viewConfiguration.touchSlop
                val spread = abs(1 - pinched) * event.calculateCentroidSize(useCurrent = false)
                val fingers = event.changes.count { it.pressed }
                hold = when {
                    event.changes.any { it.isConsumed } -> Hold.ELSEWHERE
                    fingers > 1 && (spread > slop || moved.getDistance() > slop) -> Hold.ZOOM
                    zoom.scale > 1f && moved.getDistance() > slop -> Hold.ZOOM
                    abs(moved.y) > slop && abs(moved.y) > abs(moved.x) -> Hold.FALL
                    moved.getDistance() > slop -> Hold.ELSEWHERE
                    else -> Hold.UNDECIDED
                }
                if (hold == Hold.FALL) motion.hold()
            }
            when (hold) {
                Hold.ZOOM -> {
                    val centroid = event.calculateCentroid(useCurrent = false)
                    if (centroid.isSpecified) zoom.transform(centroid, pan, pinch)
                }

                Hold.FALL -> {
                    motion.drag(pan.y)
                    event.changes.firstOrNull()?.let(velocity::addPointerInputChange)
                }

                Hold.UNDECIDED, Hold.ELSEWHERE -> Unit
            }
            if (hold == Hold.ZOOM || hold == Hold.FALL) {
                event.changes.forEach { if (it.positionChanged()) it.consume() }
            }
        } while (event.changes.any { it.pressed })
        if (hold == Hold.FALL) motion.release(velocity.calculateVelocity().y)
    }
}

internal class PageZoom {
    var scale by mutableFloatStateOf(1f)
        private set
    var offset by mutableStateOf(Offset.Zero)
        private set
    var area = Rect.Zero
    var fit = Size.Zero

    /** The zoom at which one pixel of the picture is one of the screen, or 0 while nobody knows its size. */
    var natural = 0f
    var spec: AnimationSpec<Float> = snap()
    private var moving: Job? = null

    /** The zoom of a double tap. A long picture is a strip in its place, so it gets as wide as the room or as itself. */
    private val near get() = max(TAP_ZOOM, min(natural, max(area.width / fit.width, area.height / fit.height)))
    private val most get() = max(4f, natural * 2)

    fun transform(centroid: Offset, pan: Offset, pinch: Float) {
        moving?.cancel()
        val next = (scale * pinch).coerceIn(1f, most)
        val factor = next / scale
        offset = held((centroid - area.center) * (1 - factor) + offset * factor + pan, next)
        scale = next
    }

    fun toggle(at: Offset, scope: CoroutineScope) {
        val target = if (scale > 1f) 1f else near
        val goal = if (target == 1f) Offset.Zero else held((at - area.center) * (1 - target), target)
        val from = scale
        val start = offset
        moving?.cancel()
        moving = scope.launch {
            animate(0f, 1f, animationSpec = spec) { done, _ ->
                scale = lerp(from, target, done)
                offset = lerp(start, goal, done)
            }
        }
    }

    fun reset() {
        moving?.cancel()
        scale = 1f
        offset = Offset.Zero
    }

    private fun held(offset: Offset, scale: Float): Offset {
        val x = max(0f, (fit.width * scale - area.width) / 2)
        val y = max(0f, (fit.height * scale - area.height) / 2)
        return Offset(offset.x.coerceIn(-x, x), offset.y.coerceIn(-y, y))
    }
}

internal class ViewerMotion(private val scope: CoroutineScope, private val close: () -> Unit) {
    val shown = Animatable(0f)
    var fall by mutableFloatStateOf(0f)
        private set
    var height = 0f
    var flingCloses = 0f
    var fading: AnimationSpec<Float> = snap()
    var settling: AnimationSpec<Float> = snap()
    private var pulled = 0f
    private var leaving = false
    private var settle: Job? = null

    val fallen: Float get() = if (height > 0f) (max(fall, 0f) * 2 / height).coerceAtMost(1f) else 0f

    suspend fun enter() {
        shown.animateTo(1f, fading)
    }

    fun hold() {
        settle?.cancel()
        pulled = if (fall >= 0f) fall else fall / RESISTED
    }

    fun drag(by: Float) {
        pulled += by
        fall = if (pulled >= 0f) pulled else pulled * RESISTED
    }

    fun release(velocity: Float) {
        if (fall > height * FALL_CLOSES || (fall > 0f && velocity > flingCloses)) {
            leave(height)
        } else {
            val moving = if (fall < 0f) velocity * RESISTED else velocity
            settle = scope.launch { animate(fall, 0f, moving, settling) { value, _ -> fall = value } }
        }
    }

    fun leave(toward: Float = 0f) {
        if (leaving) return
        leaving = true
        settle?.cancel()
        scope.launch {
            if (toward != 0f) launch { animate(fall, toward, animationSpec = fading) { value, _ -> fall = value } }
            shown.animateTo(0f, fading)
            close()
        }
    }
}

private const val FALL_CLOSES = 0.15f

private const val RESISTED = 0.25f

internal const val TAP_ZOOM = 2.5f
