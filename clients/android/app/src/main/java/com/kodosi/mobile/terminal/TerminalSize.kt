package com.kodosi.mobile.terminal

import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

data class Viewport(val cols: Int, val rows: Int, val cellWidth: Int, val cellHeight: Int)

/**
 * The size that the session's terminal gets from this phone. [ask] sends one, and answers false while the phone may not
 * change it.
 */
internal class TerminalSize(private val scope: CoroutineScope, private val ask: (Viewport) -> Boolean) {
    private var viewport: Viewport? = null
    private var asked: Viewport? = null
    private var settling: Job? = null

    fun fit(next: Viewport) {
        if (viewport == next) return
        viewport = next
        settle()
    }

    /** A view changes its size several times in a row, and only the last one counts. */
    fun settle() {
        stop()
        settling = scope.launch {
            delay(SETTLES)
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
    }
}
