package com.kodosi.mobile.canvas.video

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RectF
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import android.widget.FrameLayout
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.runtime.Composable
import androidx.compose.ui.geometry.Offset
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppSymbol

/** A view with the picture of a stream, which takes what a person does on it: with a mouse, with fingers and with keys. */
internal abstract class StreamInput(context: Context, private val feed: VideoFeed) : FrameLayout(context) {
    protected val detailPaint = Paint(Paint.FILTER_BITMAP_FLAG)
    private val detailArea = RectF()
    private val redrawDetail = { postInvalidateOnAnimation() }
    private val pointer = StreamPointer(this, feed)
    private val touch = StreamTouch(this, pointer)
    private val keys = StreamKeys(this, feed)

    /** Whether touches and the pointer act. They act on what the picture shows, so they need a live one. */
    var interactive = false
        set(value) {
            if (field == value) return
            field = value
            if (value) keys.missedTouch = false else interrupt()
        }

    /** Whether typed words go out. */
    var typing = false
        set(value) {
            if (field == value) return
            field = value
            if (value) keys.resume() else suspendInput()
        }

    var trackpad = false
        set(value) {
            if (field == value) return
            interrupt()
            field = value
        }

    var pasteTooLarge: () -> Unit = {}

    protected val dragging: Boolean get() = touch.dragging

    init {
        isFocusable = true
        isFocusableInTouchMode = true
        defaultFocusHighlightEnabled = false
    }

    internal abstract fun placement(): Placement?

    internal abstract fun move(from: Offset, to: Offset, factor: Float)

    /** Whether the picture follows a pointer that nobody presses. */
    internal open val hovers: Boolean get() = true

    /** Whether the other side can forget a press. Otherwise the press ends where it was last. */
    internal open val forgetsPress: Boolean get() = false

    internal open fun pointed(point: Offset, pressed: Boolean) = Unit

    /** Where the pointer stands that a finger on the trackpad pushes by [delta]. */
    internal open fun aim(delta: Offset = Offset.Zero): Offset? = null

    /** The finger rests, so the pointer is again where the other computer has it. */
    internal open fun settleAim() = Unit

    internal open fun clearAim() = Unit

    internal open fun paste() {
        context.copiedText()?.takeIf { canPaste(it, pasteTooLarge) }?.let(keys::write)
    }

    /** Pastes what the other computer copied itself. */
    protected fun pasteThere() = keys.press("v", "KeyV", 86, StreamKeys.CONTROL)

    protected fun placeDetail(x: Float, y: Float, width: Float, height: Float) {
        detailArea.set(x, y, x + width, y + height)
        invalidate()
    }

    /** What the person does with a finger or the mouse now ends here. */
    internal fun interrupt() {
        pointer.cancel()
        pointer.forgetClicks()
        touch.stop()
        clearAim()
    }

    private fun suspendInput() {
        keys.stop()
        interrupt()
    }

    fun showKeyboard() {
        requestFocus()
        context.getSystemService(InputMethodManager::class.java).showSoftInput(this, 0)
    }

    fun hideKeyboard() {
        context.getSystemService(InputMethodManager::class.java).hideSoftInputFromWindow(windowToken, 0)
    }

    override fun dispatchDraw(canvas: Canvas) {
        super.dispatchDraw(canvas)
        if (!detailArea.isEmpty) feed.detail?.draw(canvas, detailArea, detailPaint)
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        feed.redrawDetail = redrawDetail
    }

    override fun onDetachedFromWindow() {
        if (feed.redrawDetail === redrawDetail) feed.redrawDetail = null
        suspendInput()
        super.onDetachedFromWindow()
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        feed.resize(w, h, resources.displayMetrics.density)
    }

    override fun onWindowFocusChanged(hasWindowFocus: Boolean) {
        super.onWindowFocusChanged(hasWindowFocus)
        if (hasWindowFocus) keys.resume() else suspendInput()
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (!interactive) {
            keys.missedTouch = true
            return false
        }
        if (event.getToolType(0) != MotionEvent.TOOL_TYPE_MOUSE) return touch.touched(event)
        if (event.actionMasked == MotionEvent.ACTION_DOWN) requestFocus()
        if (event.actionMasked == MotionEvent.ACTION_CANCEL) interrupt() else pointer.mouse(event)
        return true
    }

    override fun onHoverEvent(event: MotionEvent): Boolean {
        pointer.send("move", Offset(event.x, event.y), modifiers = sentModifiers(event.metaState))
        return true
    }

    override fun onGenericMotionEvent(event: MotionEvent): Boolean {
        if (event.action != MotionEvent.ACTION_SCROLL) return super.onGenericMotionEvent(event)
        val notches = Offset(event.getAxisValue(MotionEvent.AXIS_HSCROLL), event.getAxisValue(MotionEvent.AXIS_VSCROLL))
        val modifiers = sentModifiers(event.metaState)
        pointer.send("wheel", Offset(event.x, event.y), delta = notches * -NOTCH, modifiers = modifiers)
        return true
    }

    override fun onCheckIsTextEditor() = true

    override fun onCreateInputConnection(out: EditorInfo): InputConnection = keys.edit(out)

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean =
        keys.down(keyCode, event) || super.onKeyDown(keyCode, event)

    private companion object {
        /** So many pixels does one notch of a wheel scroll. */
        const val NOTCH = 40f
    }
}

@Composable
internal fun KeyboardButton(input: StreamInput?, enabled: Boolean) {
    if (WindowInsets.isImeVisible) {
        ActionIcon(AppSymbol.HIDE_KEYBOARD, R.string.hide_keyboard, { input?.hideKeyboard() })
    } else {
        ActionIcon(AppSymbol.KEYBOARD, R.string.keyboard, { input?.showKeyboard() }, enabled = enabled)
    }
}
