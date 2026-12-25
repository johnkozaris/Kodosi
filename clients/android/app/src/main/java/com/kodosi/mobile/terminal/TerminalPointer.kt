package com.kodosi.mobile.terminal

import android.view.GestureDetector
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import com.kodosi.mobile.ui.Fling
import kotlin.math.abs

/**
 * What a finger, a pen and a mouse do in a terminal: scroll, open a link, mark words. A program that asked for the
 * mouse gets it instead, except while Shift is down.
 */
internal class TerminalPointer(
    private val view: View,
    private val connection: TerminalConnection,
    private val painter: TerminalPainter,
    private val selection: TerminalSelection,
    private val shown: () -> TerminalFrame?,
    private val host: Host
) {
    interface Host {
        fun changed()

        /** A program heard the mouse, so its answer comes as after a key. */
        fun typed()

        fun open(link: String)

        fun tapped()
    }

    private val kernel get() = connection.kernel
    private var scrolled = 0f
    private var wheeled = 0f

    /** The button of a mouse that the program hears of until it is up. */
    private var button = 0
    private val gestures = GestureDetector(view.context, Gestures())
    private val fling = Fling<MotionEvent>(view) { from, delta -> turn(from, delta.y) }
    private var stoppedFling = false

    fun forget() {
        button = 0
        wheeled = 0f
        rest()
    }

    /** Nothing that a finger began goes on. */
    fun rest() = fling.stop()

    fun touch(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            scrolled = 0f
            stoppedFling = fling.runs
            rest()
            selection.growing = false
            button = when {
                event.getToolType(0) != MotionEvent.TOOL_TYPE_MOUSE || !programHears(event) -> 0
                event.buttonState and MotionEvent.BUTTON_SECONDARY != 0 -> 2
                event.buttonState and MotionEvent.BUTTON_TERTIARY != 0 -> 3
                else -> 1
            }
        }
        val held = button
        val growing = selection.growing
        if (event.actionMasked == MotionEvent.ACTION_UP || event.actionMasked == MotionEvent.ACTION_CANCEL) {
            selection.growing = false
            button = 0
        }
        if (held != 0) {
            val action = when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> 0
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> 1
                MotionEvent.ACTION_MOVE -> 2
                else -> return true
            }
            tell(action, event, held)
            return true
        }
        // GestureDetector stops producing scroll callbacks after a long press.
        if (growing && event.actionMasked == MotionEvent.ACTION_MOVE) {
            shown()?.let { selection.growTo(column(event), row(event, it)) }
            return true
        }
        return gestures.onTouchEvent(event)
    }

    fun wheel(event: MotionEvent): Boolean {
        val delta = event.getAxisValue(MotionEvent.AXIS_VSCROLL)
        if (shown() == null || delta == 0f || !delta.isFinite()) return false
        val heard = programHears(event)
        wheeled -= if (heard) delta.coerceIn(-32f, 32f) else delta * 3f
        val rows = wheeled.toInt()
        wheeled -= rows
        scroll(event, rows, heard)
        return true
    }

    private fun scroll(event: MotionEvent, rows: Int, heard: Boolean) {
        // The terminal reserves a zero-row scroll for jumping to the bottom.
        if (rows == 0) return
        if (heard) {
            repeat(abs(rows.coerceIn(-32, 32))) { tell(0, event, if (rows < 0) 4 else 5) }
        } else if (shown()?.wheelPressesArrows == true) {
            host.typed()
            val arrow = if (rows < 0) TerminalKernel.Key.UP else TerminalKernel.Key.DOWN
            kernel.encodeKey(arrow)?.let { key -> repeat(abs(rows)) { connection.send(key) } }
        } else if (kernel.scroll(rows)) {
            host.changed()
        } else {
            rest()
        }
    }

    private fun turn(event: MotionEvent, dy: Float) {
        scrolled += dy
        val rows = (scrolled / painter.cellHeight).toInt()
        scrolled -= rows * painter.cellHeight
        scroll(event, rows, programHears(event))
    }

    private fun programHears(event: MotionEvent) =
        shown()?.mouseTracking == true && event.metaState and KeyEvent.META_SHIFT_ON == 0

    private fun column(event: MotionEvent) = (event.x / painter.cellWidth).toInt()

    private fun row(event: MotionEvent, frame: TerminalFrame?): Int {
        val top = frame?.let { painter.top(it, view.height) } ?: 0
        return ((event.y + top) / painter.cellHeight).toInt()
    }

    private fun tell(action: Int, event: MotionEvent, button: Int) {
        host.typed()
        val frame = shown() ?: return
        val modifiers = (if (event.metaState and KeyEvent.META_SHIFT_ON != 0) TerminalKernel.Modifier.SHIFT else 0) or
            (if (event.metaState and KeyEvent.META_CTRL_ON != 0) TerminalKernel.Modifier.CONTROL else 0) or
            (if (event.metaState and KeyEvent.META_ALT_ON != 0) TerminalKernel.Modifier.ALT else 0)
        kernel.mouse(
            action, event.x, event.y + painter.top(frame, view.height), view.width, frame.rows * painter.cellHeight,
            painter.cellWidth, painter.cellHeight, button, modifiers
        )?.let(connection::send)
    }

    private fun click(event: MotionEvent, button: Int) {
        tell(0, event, button)
        tell(1, event, button)
    }

    private inner class Gestures : GestureDetector.SimpleOnGestureListener() {
        override fun onDown(event: MotionEvent) = true

        override fun onSingleTapUp(event: MotionEvent): Boolean {
            if (stoppedFling) return true
            if (programHears(event)) {
                click(event, 1)
                return true
            }
            val frame = shown()
            val (x, y) = column(event) to row(event, frame)
            val link = kernel.link(x, y) ?: frame?.link(x, y)
            if (link != null) {
                host.open(link)
            } else {
                selection.end()
                host.tapped()
            }
            return true
        }

        override fun onLongPress(event: MotionEvent) {
            val frame = shown() ?: return
            if (programHears(event)) click(event, 2) else selection.word(column(event), row(event, frame))
        }

        override fun onScroll(first: MotionEvent?, event: MotionEvent, dx: Float, dy: Float): Boolean {
            turn(event, dy)
            return true
        }

        override fun onFling(first: MotionEvent?, event: MotionEvent, velocityX: Float, velocityY: Float): Boolean {
            fling.start(MotionEvent.obtain(event), 0f, velocityY)
            return true
        }
    }
}
