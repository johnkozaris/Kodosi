package com.kodosi.mobile.terminal

import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

data class Viewport(val cols: Int, val rows: Int, val cellWidth: Int, val cellHeight: Int)

/**
 * The size that the session's terminal gets from this phone. [ask] sends one, and answers false while the phone may not
 * change it.
 */
internal class TerminalSize(private val scope: CoroutineScope, private val ask: (Viewport) -> Boolean) {
    private var viewport: Viewport? = null
    private var moving = { false }
    private var asked: Viewport? = null
    private var settling: Job? = null

    /** [moving] says whether the view still changes with the keyboard that comes or goes. */
    fun fit(next: Viewport, moving: () -> Boolean) {
        this.moving = moving
        if (viewport == next) return
        viewport = next
        settle()
    }

    /** A view changes its size many times in a row, and a program draws anew for each, so only the last one counts. */
    fun settle() {
        stop()
        settling = scope.launch {
            withTimeoutOrNull(LONGEST) { do delay(SETTLES) while (moving()) }
            val size = viewport ?: return@launch
            if (size != asked && ask(size)) asked = size
        }
    }

    /** The session has another size than the one that was asked for. */
    fun forget() {
        asked = null
    }

    fun stop() {
        settling?.cancel()
    }

    private companion object {
        val SETTLES = 25.milliseconds
        val LONGEST = 3.seconds
    }
}
