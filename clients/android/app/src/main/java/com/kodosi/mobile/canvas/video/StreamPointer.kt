package com.kodosi.mobile.canvas.video

import android.view.KeyEvent
import android.view.MotionEvent
import android.view.ViewConfiguration
import androidx.compose.ui.geometry.Offset
import com.kodosi.mobile.runtime.fields

/** The mouse of a stream's other side, as [view] moves it. It holds one button at a time, and always lets it go. */
internal class StreamPointer(private val view: StreamInput, private val feed: VideoFeed) {
    private var pressed: String? = null
    private var lastPoint = Offset.Zero

    /** How often the same button was pressed in one place, one time right after the other. */
    private var clicks = 0
    private var clicked = ""
    private var clickedAt = Offset.Zero
    private var releasedAt = 0L
    private val doubleTapSlop = ViewConfiguration.get(view.context).scaledDoubleTapSlop

    /** Does what a mouse on this device does. */
    fun mouse(event: MotionEvent) {
        val at = Offset(event.x, event.y)
        val modifiers = sentModifiers(event.metaState)
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                val button = when {
                    event.buttonState and MotionEvent.BUTTON_SECONDARY != 0 -> "right"
                    event.buttonState and MotionEvent.BUTTON_TERTIARY != 0 -> "middle"
                    else -> "left"
                }
                countClick(button, at, event.eventTime)
                send("press", at, button, clicks, modifiers = modifiers)
            }

            MotionEvent.ACTION_MOVE -> pressed?.let { send("move", at, it, modifiers = modifiers) }

            MotionEvent.ACTION_UP -> pressed?.let {
                releasedAt = event.eventTime
                send("release", at, it, clicks, modifiers = modifiers)
            }
        }
    }

    fun click(at: Offset, event: MotionEvent) {
        countClick("left", at, event.downTime)
        if (!send("press", at, "left", clicks)) return
        send("release", at, "left", clicks)
        releasedAt = event.eventTime
    }

    fun rightClick(at: Offset) {
        if (send("press", at, "right", 1)) send("release", at, "right", 1)
    }

    /** The next press begins a new count. */
    fun forgetClicks() {
        clicked = ""
    }

    private fun countClick(button: String, at: Offset, pressedAt: Long) {
        val again = button == clicked && pressedAt - releasedAt <= ViewConfiguration.getDoubleTapTimeout() &&
            (at - clickedAt).getDistance() <= doubleTapSlop
        clicks = if (again) clicks + 1 else 1
        clicked = button
        clickedAt = at
    }

    /** [at] and [delta] are in pixels of the view. False when nothing went out. */
    fun send(
        action: String,
        at: Offset,
        button: String = "none",
        clicks: Int = 0,
        delta: Offset = Offset.Zero,
        modifiers: Int = 0
    ): Boolean {
        val fits = when (action) {
            "press" -> pressed == null
            "release" -> button == pressed
            "move" -> button == (pressed ?: "none") && (button != "none" || view.hovers)
            else -> true
        }
        if (!view.interactive || !fits) return false
        val width = view.width.toFloat()
        val height = view.height.toFloat()
        val placement = view.placement()
        val point = placement?.sourcePoint(at.x, at.y, width, height, clamped = pressed != null)
        if (point == null) {
            if (action == "release") cancel()
            return false
        }
        if (action == "press") pressed = button
        if (action == "release") pressed = null
        if (pressed != null) lastPoint = point
        if (action != "wheel") view.pointed(point, action == "press")
        val fit = placement.fit(width, height)
        feed.input(
            fields(
                "kind" to "mouse",
                "action" to action,
                "x" to point.x,
                "y" to point.y,
                "button" to button,
                "clicks" to clicks,
                "deltaX" to delta.x / fit,
                "deltaY" to delta.y / fit,
                "modifiers" to modifiers
            )
        )
        return true
    }

    /** Ends a press that did not come to its end. */
    fun cancel() {
        if (pressed == null) return
        if (view.forgetsPress) {
            pressed = null
            feed.input(fields("kind" to "cancelInput"))
        } else {
            release()
        }
    }

    /** Lets the button go where the pointer was last. */
    fun release() {
        val button = pressed ?: return
        pressed = null
        feed.input(
            fields(
                "kind" to "mouse",
                "action" to "release",
                "x" to lastPoint.x,
                "y" to lastPoint.y,
                "button" to button,
                "clicks" to 1
            )
        )
    }
}

/** The modifier keys as a stream takes them: Alt 1, Control 2, Command 4 and Shift 8. */
internal fun sentModifiers(state: Int): Int = (if (state and KeyEvent.META_ALT_MASK != 0) 1 else 0) or
    (if (state and KeyEvent.META_CTRL_MASK != 0) 2 else 0) or
    (if (state and KeyEvent.META_META_MASK != 0) 4 else 0) or
    (if (state and KeyEvent.META_SHIFT_MASK != 0) 8 else 0)
