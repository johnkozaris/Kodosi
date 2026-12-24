package com.kodosi.mobile.canvas.video

import android.view.GestureDetector
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.widget.OverScroller
import androidx.compose.ui.geometry.Offset
import kotlin.math.abs

/**
 * What fingers do on a stream's picture. A tap clicks, a finger scrolls, one that was held drags, and two move and zoom
 * the picture. On a trackpad one finger pushes the pointer, and two scroll.
 */
internal class StreamTouch(private val view: StreamInput, private val pointer: StreamPointer) {
    private var touching = false

    /** A finger rested, and presses the button once it moves. */
    private var held = false
    private var holdAt = Offset.Zero
    var dragging = false
        private set

    /** More than one finger was down since the first one came. */
    private var paired = false
    private var pair: Fingers? = null

    /** When the second finger came, while the two can still be a right click. */
    private var pairAt = NEVER

    /** How far apart two fingers on a trackpad are, as long as they only scroll. */
    private var scrollSpan: Float? = null
    private val slop = ViewConfiguration.get(view.context).scaledTouchSlop
    private val fling = Fling(view) { at, delta -> pointer.send("wheel", at, delta = delta) }
    private var stoppedFling = false
    private val gestures = GestureDetector(view.context, OneFinger()).apply { setOnDoubleTapListener(null) }

    fun touched(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) touching = true
        if (!touching) return true
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                paired = false
                stoppedFling = fling.runs
                fling.stop()
            }

            MotionEvent.ACTION_POINTER_DOWN -> anotherCame(event)

            MotionEvent.ACTION_POINTER_UP -> oneLeft(event)

            MotionEvent.ACTION_MOVE -> if (paired) pairMoved(event) else fingerMoved(Offset(event.x, event.y))

            MotionEvent.ACTION_CANCEL -> view.interrupt()

            MotionEvent.ACTION_UP -> lastLeft(Offset(event.x, event.y))
        }
        val taken = paired || gestures.onTouchEvent(event)
        if (event.actionMasked == MotionEvent.ACTION_UP) touching = false
        return taken
    }

    /** What the fingers began does not go on. */
    fun stop() {
        touching = false
        held = false
        dragging = false
        pair = null
        pairAt = NEVER
        fling.stop()
    }

    private fun anotherCame(event: MotionEvent) {
        if (!paired) {
            val cancel = MotionEvent.obtain(event)
            cancel.action = MotionEvent.ACTION_CANCEL
            gestures.onTouchEvent(cancel)
            cancel.recycle()
        }
        paired = true
        if (dragging) {
            pointer.cancel()
            view.clearAim()
        }
        val two = event.pointerCount == 2
        pair = if (two) Fingers(event) else null
        scrollSpan = pair?.span.takeIf { view.trackpad }
        pairAt = if (two && !held) event.eventTime else NEVER
        held = false
        dragging = false
    }

    private fun oneLeft(event: MotionEvent) {
        val start = pair
        val quick = pairAt != NEVER && event.eventTime - pairAt <= ViewConfiguration.getLongPressTimeout()
        if (start != null && quick && !Fingers(event).moved(start, slop)) rightClick(start.center)
        pair = null
        pairAt = NEVER
    }

    private fun pairMoved(event: MotionEvent) {
        val last = pair ?: return
        val next = Fingers(event)
        if (pairAt != NEVER && !next.moved(last, slop)) return
        pairAt = NEVER
        scrollSpan = scrollSpan?.takeIf { abs(it - next.span) < slop }
        val aimed = if (scrollSpan != null) view.aim() else null
        if (aimed != null) {
            pointer.send("wheel", aimed, delta = last.center - next.center)
        } else {
            view.move(last.center, next.center, if (last.span > 0 && next.span > 0) next.span / last.span else 1f)
        }
        pair = next
    }

    private fun fingerMoved(at: Offset) {
        if (held && !dragging && (at - holdAt).getDistance() > slop) {
            dragging = pointer.send("press", view.aim() ?: holdAt, "left", 1)
            held = dragging
        }
        if (dragging) {
            pointer.send("move", view.aim(at - holdAt) ?: at, "left")
            holdAt = at
        }
    }

    private fun lastLeft(at: Offset) {
        val dragged = dragging
        dragging = false
        if (dragged && view.trackpad) {
            pointer.release()
            view.settleAim()
        } else if (dragged) {
            pointer.send("release", at, "left", 1)
        } else if (held) {
            rightClick(holdAt)
        }
        held = false
        pair = null
        pairAt = NEVER
    }

    private fun rightClick(at: Offset) = pointer.rightClick(view.aim() ?: at)

    private inner class OneFinger : GestureDetector.SimpleOnGestureListener() {
        override fun onDown(event: MotionEvent) = true

        override fun onSingleTapUp(event: MotionEvent): Boolean {
            if (stoppedFling) return true
            pointer.click(view.aim() ?: Offset(event.x, event.y), event)
            view.requestFocus()
            return true
        }

        override fun onLongPress(event: MotionEvent) {
            if (!touching) return
            held = true
            dragging = false
            holdAt = Offset(event.x, event.y)
            pointer.forgetClicks()
            view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
        }

        override fun onScroll(first: MotionEvent?, event: MotionEvent, dx: Float, dy: Float): Boolean {
            if (view.trackpad) {
                view.aim(Offset(-dx, -dy))?.let { pointer.send("move", it) }
            } else {
                pointer.send("wheel", Offset(event.x, event.y), delta = Offset(dx, dy))
            }
            return true
        }

        override fun onFling(first: MotionEvent?, event: MotionEvent, velocityX: Float, velocityY: Float): Boolean {
            if (!view.trackpad) fling.start(Offset(event.x, event.y), velocityX, velocityY)
            return true
        }
    }

    private class Fingers(event: MotionEvent) {
        val first = Offset(event.getX(0), event.getY(0))
        val second = Offset(event.getX(1), event.getY(1))
        val center get() = (first + second) / 2f
        val span get() = (first - second).getDistance()

        fun moved(since: Fingers, slop: Int) =
            (first - since.first).getDistance() > slop || (second - since.second).getDistance() > slop
    }

    /** Scrolls on for a moment after the finger left. */
    private class Fling(private val view: View, private val scroll: (at: Offset, delta: Offset) -> Unit) : Runnable {
        private val scroller = OverScroller(view.context)
        private var at = Offset.Zero
        private var x = 0
        private var y = 0
        val runs: Boolean get() = !scroller.isFinished

        fun start(from: Offset, velocityX: Float, velocityY: Float) {
            at = from
            x = 0
            y = 0
            scroller.fling(
                0,
                0,
                -velocityX.toInt(),
                -velocityY.toInt(),
                Int.MIN_VALUE,
                Int.MAX_VALUE,
                Int.MIN_VALUE,
                Int.MAX_VALUE
            )
            view.postOnAnimation(this)
        }

        override fun run() {
            if (!scroller.computeScrollOffset()) return
            val delta = Offset((scroller.currX - x).toFloat(), (scroller.currY - y).toFloat())
            x = scroller.currX
            y = scroller.currY
            if (delta != Offset.Zero) scroll(at, delta)
            view.postOnAnimation(this)
        }

        fun stop() {
            scroller.forceFinished(true)
            view.removeCallbacks(this)
        }
    }

    private companion object {
        const val NEVER = -1L
    }
}
