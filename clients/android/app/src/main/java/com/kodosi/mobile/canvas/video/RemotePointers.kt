package com.kodosi.mobile.canvas.video

import kotlin.time.Duration
import kotlin.time.TimeMark
import kotlin.time.TimeSource
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch

/** Where the pointers of others are. While the screen may change only so often, their moves wait for [every]. */
class RemotePointers<T>(
    initial: T,
    private val work: CoroutineScope,
    private val paced: () -> Boolean,
    private val every: Duration
) {
    val shown: StateFlow<T>
        field = MutableStateFlow(initial)

    @Volatile
    var latest = initial
        private set

    private var presented: TimeMark? = null
    private var pending: Job? = null

    fun move(value: T) {
        latest = value
        if (paced()) {
            if (pending != null) return
            val wait = presented?.let { every - it.elapsedNow() }
            if (wait != null && wait.isPositive()) {
                pending = work.launch {
                    delay(wait)
                    pending = null
                    publish()
                }
                return
            }
        }
        publish()
    }

    fun replace(value: T) {
        pending?.cancel()
        pending = null
        presented = null
        latest = value
        shown.value = value
    }

    private fun publish() {
        if (paced()) presented = TimeSource.Monotonic.markNow()
        shown.value = latest
    }
}
