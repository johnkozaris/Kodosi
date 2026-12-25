package com.kodosi.mobile.ui

import android.view.View
import android.widget.OverScroller
import androidx.compose.ui.geometry.Offset

/** Scrolls on for a moment after the finger left, `from` where it was. */
internal class Fling<T : Any>(private val view: View, private val scroll: (from: T, delta: Offset) -> Unit) :
    Runnable {
    private val scroller = OverScroller(view.context)
    private var from: T? = null
    private var x = 0
    private var y = 0
    val runs: Boolean get() = !scroller.isFinished

    fun start(from: T, velocityX: Float, velocityY: Float) {
        this.from = from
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
        val from = from ?: return
        if (!scroller.computeScrollOffset()) return
        val delta = Offset((scroller.currX - x).toFloat(), (scroller.currY - y).toFloat())
        x = scroller.currX
        y = scroller.currY
        if (delta != Offset.Zero) scroll(from, delta)
        view.postOnAnimation(this)
    }

    fun stop() {
        scroller.forceFinished(true)
        view.removeCallbacks(this)
    }
}
