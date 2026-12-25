package com.kodosi.mobile.terminal

import android.annotation.SuppressLint
import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentResolver
import android.content.Context
import android.graphics.Canvas
import android.graphics.Rect
import android.net.Uri
import android.view.DragEvent
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import com.kodosi.mobile.sessions.TerminalLook
import kotlin.math.max
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch

/** The screen of a session. It draws, and hands what the person does to its keyboard, its pointer and its selection. */
@SuppressLint("ViewConstructor")
class TerminalView(
    context: Context,
    private val connection: TerminalConnection,
    private val viewScope: CoroutineScope,
    private val epaper: Boolean = false
) : View(context) {
    var onLink: (String) -> Unit = {}
    var onFailure: () -> Unit = {}
    var onClipboardRead: (((String) -> Boolean) -> Unit) = { if (!it("")) onFailure() }
    var onPasteFiles: (List<Uri>) -> Unit = {}
    var keyboardMoves: () -> Boolean = { false }

    private val kernel = connection.kernel
    private val painter = TerminalPainter(resources)
    private val pace = if (epaper) PaperPace(this, kernel::holdLeft, ::changed) else null
    internal val keyboard = TerminalKeyboard(this, connection, ::typed)
    internal val selection = TerminalSelection(this, kernel, ::changed, paste = ::pasteClipboard)
    private val pointer = TerminalPointer(this, connection, painter, selection, { reading?.frame }, Pointed())
    private val clipboardWrites = Channel<ByteArray>(Channel.CONFLATED)
    private var clipboardJob: Job? = null
    private val follow: () -> Unit = { if (pace == null) changed() else pace.ask() }
    private val animate = Runnable { changed() }

    @Volatile
    private var reading: TerminalReading? = null

    private inner class Pointed : TerminalPointer.Host {
        override fun changed() = this@TerminalView.changed()

        override fun typed() {
            pace?.typed()
        }

        override fun open(link: String) = onLink(link)

        override fun tapped() = showKeyboard()
    }

    init {
        isFocusable = true
        isFocusableInTouchMode = false
        isFocusedByDefault = true
        defaultFocusHighlightEnabled = false
        isClickable = true
    }

    private fun changed() {
        reading?.ask()
    }

    /** The person types: the terminal stays at its end, and what comes back shows without a wait. */
    private fun typed() {
        pointer.rest()
        pace?.typed()
    }

    fun showKeyboard() {
        if (connection.showsKeptScreen.value) return
        connection.act()
        requestFocus()
        keyboard.resume()
        context.getSystemService(InputMethodManager::class.java)?.showSoftInput(this, 0)
    }

    fun fontSize(dp: Float) {
        if (!painter.fontSize(dp)) return
        onSizeChanged(width, height, width, height)
        invalidate()
    }

    fun look(next: TerminalLook) {
        if (painter.onPaper(epaper && next == TerminalLook.LIGHT)) invalidate()
        if (kernel.look(next)) changed()
    }

    fun paste(content: String, enter: Boolean = false): Boolean =
        pasteBytes(content, enter)?.let(connection::send) == true

    suspend fun submit(content: String): Boolean =
        pasteBytes(content, enter = true)?.let { connection.submit(it) } == true

    private fun pasteBytes(content: String, enter: Boolean): ByteArray? {
        typed()
        val bytes = kernel.encodePaste(content) ?: return null
        if (!enter) return bytes
        val end = kernel.encodeKey(TerminalKernel.Key.ENTER) ?: return null
        return bytes + end
    }

    fun pasteClipboard() {
        val clipboard = context.getSystemService(ClipboardManager::class.java)
        take(clipboard.primaryClip ?: return)
    }

    internal val canPaste get() = !connection.showsKeptScreen.value && connection.interrupted.value == null

    private fun take(clip: ClipData) {
        if (clip.itemCount == 0 || !canPaste) return
        val files = (0 until clip.itemCount).mapNotNull { index ->
            clip.getItemAt(index).uri?.takeIf { it.scheme == ContentResolver.SCHEME_CONTENT }
        }
        if (files.isNotEmpty()) {
            onPasteFiles(files)
            return
        }
        clip.getItemAt(0).coerceToText(context)?.let {
            paste(it.toString())
        }
    }

    override fun onDragEvent(event: DragEvent): Boolean {
        if (event.action == DragEvent.ACTION_DROP) {
            (context as? Activity)?.requestDragAndDropPermissions(event)
            take(event.clipData ?: return false)
        }
        return true
    }

    /** What a program in the terminal copies, or asks to read. */
    private fun clipboard(content: ByteArray) {
        val kind = content[0].toInt() and 7
        if (kind != 0) clipboardWrites.trySend(content)
        if (content[0].toInt() and 8 != 0) connection.clipboardReader()?.let(onClipboardRead)
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        connection.onChange = follow
        clipboardJob?.cancel()
        clipboardJob = viewScope.launch {
            for (content in clipboardWrites) if (!context.putOnClipboard(content)) onFailure()
        }
        reading = TerminalReading(
            kernel,
            holding = epaper,
            clipboard = { content -> post { clipboard(content) } },
            fresh = ::postInvalidateOnAnimation
        ).also(TerminalReading::ask)
    }

    override fun onDetachedFromWindow() {
        pointer.forget()
        keyboard.end()
        selection.end()
        if (connection.onChange === follow) connection.onChange = {}
        clipboardJob?.cancel()
        clipboardJob = null
        removeCallbacks(animate)
        pace?.stop()
        reading?.end()
        reading = null
        painter.discard()
        super.onDetachedFromWindow()
    }

    override fun onSizeChanged(width: Int, height: Int, oldWidth: Int, oldHeight: Int) {
        if (isFocusableInTouchMode && hasWindowFocus()) requestFocus()
        if (width <= 0 || height <= 0) return
        val cols = max(1, width / painter.cellWidth)
        val rows = max(MINIMUM_ROWS, height / painter.cellHeight)
        connection.setViewport(Viewport(cols, rows, painter.cellWidth, painter.cellHeight)) { keyboardMoves() }
    }

    override fun onWindowFocusChanged(hasWindowFocus: Boolean) {
        super.onWindowFocusChanged(hasWindowFocus)
        if (hasWindowFocus && isFocusableInTouchMode) requestFocus()
    }

    override fun onFocusChanged(gained: Boolean, direction: Int, previous: Rect?) {
        super.onFocusChanged(gained, direction, previous)
        if (gained) keyboard.resume() else keyboard.end()
        invalidate()
    }

    override fun onDraw(canvas: Canvas) {
        painter.draw(canvas, reading?.drawing() ?: return, height, focused = hasFocus())
        if (!epaper) {
            removeCallbacks(animate)
            kernel.animationDelay?.let { postDelayed(animate, it.coerceAtLeast(8)) }
        }
    }

    override fun performClick(): Boolean {
        super.performClick()
        showKeyboard()
        return true
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean = pointer.touch(event) || super.onTouchEvent(event)

    override fun onGenericMotionEvent(event: MotionEvent): Boolean =
        if (event.actionMasked == MotionEvent.ACTION_SCROLL) pointer.wheel(event) else super.onGenericMotionEvent(event)

    override fun onKeyPreIme(keyCode: Int, event: KeyEvent): Boolean =
        keyboard.takesBeforeIme(keyCode, event) || super.onKeyPreIme(keyCode, event)

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean =
        keyboard.takes(keyCode, event) || super.onKeyDown(keyCode, event)

    override fun onCheckIsTextEditor() = true

    override fun onCreateInputConnection(attributes: EditorInfo): InputConnection = keyboard.editor(attributes)

    private companion object {
        const val MINIMUM_ROWS = 10
    }
}
