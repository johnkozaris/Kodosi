package com.kodosi.mobile.terminal

import android.os.SystemClock
import android.view.View
import java.util.concurrent.atomic.AtomicBoolean

/** When a terminal draws on e-paper: at once after a key, otherwise a few times a second, and never half of a change. */
internal class PaperPace(private val view: View, private val heldFor: () -> Long, private val draw: () -> Unit) {
    private val asked = AtomicBoolean()
    private var typedAt = 0L
    private var drawnAt = 0L
    private val look = Runnable {
        asked.set(false)
        plan()
    }
    private val drawing = object : Runnable {
        override fun run() {
            val held = heldFor()
            if (held in 0 until TerminalKernel.HOLD_LIMIT_MILLIS) {
                view.postDelayed(this, TerminalKernel.HOLD_LIMIT_MILLIS - held)
                return
            }
            drawnAt = SystemClock.uptimeMillis()
            draw()
        }
    }

    /** The person typed, and what comes back shows without a wait. */
    fun typed() {
        typedAt = SystemClock.uptimeMillis()
    }

    /** The terminal has something new. Any thread may say so. */
    fun ask() {
        if (asked.compareAndSet(false, true) && !view.post(look)) asked.set(false)
    }

    private fun plan() {
        view.removeCallbacks(drawing)
        val now = SystemClock.uptimeMillis()
        if (now - typedAt < ECHO_MILLIS) {
            drawing.run()
        } else {
            view.postDelayed(drawing, (drawnAt + OUTPUT_MILLIS - now).coerceAtLeast(0))
        }
    }

    fun stop() {
        view.removeCallbacks(look)
        view.removeCallbacks(drawing)
        asked.set(false)
    }

    private companion object {
        const val ECHO_MILLIS = 300L
        const val OUTPUT_MILLIS = 333L
    }
}
