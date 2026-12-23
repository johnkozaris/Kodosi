package com.kodosi.mobile.sessions

import android.annotation.SuppressLint
import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentResolver
import android.content.Context
import android.graphics.Canvas
import android.graphics.Rect
import android.net.Uri
import android.os.SystemClock
import android.text.Html
import android.text.InputType
import android.view.ActionMode
import android.view.DragEvent
import android.view.GestureDetector
import android.view.InputDevice
import android.view.KeyEvent
import android.view.Menu
import android.view.MenuItem
import android.view.MotionEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import androidx.core.content.FileProvider
import com.kodosi.mobile.R
import com.kodosi.mobile.SentFiles
import com.kodosi.mobile.ui.TypedKeys
import com.kodosi.mobile.ui.copyText
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.max
import kotlin.math.min
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@SuppressLint("ViewConstructor")
class TerminalView(
    context: Context,
    private val connection: TerminalConnection,
    private val viewScope: CoroutineScope,
    private val epaper: Boolean = false
) : View(context) {
    var control = false
        set(value) {
            field = value
            onControlChanged(value)
        }
    var onControlChanged: (Boolean) -> Unit = {}
    var onLink: (String) -> Unit = {}
    var onFailure: () -> Unit = {}
    var onClipboardRead: (((String) -> Boolean) -> Unit) = { if (!it("")) onFailure() }

    var onPasteFiles: (List<Uri>) -> Unit = {}
    var onSelectionChanged: (Boolean) -> Unit = {}

    private val painter = TerminalPainter(resources)
    private var scrolled = 0f
    private var wheelRows = 0f
    private val typed = TypedKeys()
    private var issuedEditor = 0L
    private var activeEditor = 0L
    private var composing = ""
    private var selection: ActionMode? = null
    private var selecting = false
    private var mouseButton = 0
    private val clipboardWrites = Channel<ByteArray>(Channel.CONFLATED)
    private var clipboardJob: Job? = null
    private val changeListener: () -> Unit = {
        if (!epaper) {
            changed()
        } else if (frameQueued.compareAndSet(false, true) && !post(frameUpdate)) {
            frameQueued.set(false)
        }
    }
    private val frameQueued = AtomicBoolean()
    private val frameUpdate = Runnable {
        frameQueued.set(false)
        paperUpdate()
    }
    private val animate = Runnable { changed() }

    @Volatile
    private var reading: Reading? = null
    private val shown: TerminalFrame?
        get() = reading?.frame

    private fun changed() {
        reading?.ask()
    }

    private inner class Reading : Runnable {
        private var asked = false
        private var busy = false
        private var undrawn = false
        private var ended = false

        @Volatile
        var frame = connection.kernel.claim(this)
            private set

        fun ask() {
            synchronized(this) {
                asked = true
                if (busy || undrawn || ended) return
                busy = true
            }
            FRAMES.execute(this)
        }

        fun drawing(): TerminalFrame? {
            val next: Boolean
            val drawn = synchronized(this) {
                undrawn = false
                next = asked && !busy
                if (next) busy = true
                frame
            }
            if (next) FRAMES.execute(this)
            return drawn
        }

        fun end() {
            synchronized(this) { ended = true }
            connection.kernel.release(this)
        }

        override fun run() {
            var again = true
            while (again) {
                synchronized(this) { asked = false }
                val read = connection.kernel.frame(this, holding = epaper)
                val fresh = synchronized(this) {
                    if (ended) return
                    val fresh = read !== frame
                    if (fresh) {
                        frame = read
                        undrawn = read != null
                    }
                    again = !fresh && asked
                    busy = again
                    fresh
                }
                connection.kernel.clipboard(this)?.let { post { clipboard(it) } }
                if (fresh) postInvalidateOnAnimation()
            }
        }
    }

    private var typedAt = 0L
    private var flushedAt = 0L
    private val flush = object : Runnable {
        override fun run() {
            val held = connection.kernel.heldFor()
            if (held in 0 until TerminalKernel.HOLD_LIMIT_MILLIS) {
                postDelayed(this, TerminalKernel.HOLD_LIMIT_MILLIS - held)
                return
            }
            flushedAt = SystemClock.uptimeMillis()
            changed()
        }
    }

    private fun paperUpdate() {
        removeCallbacks(flush)
        val now = SystemClock.uptimeMillis()
        if (now - typedAt < ECHO_MILLIS) {
            flush.run()
        } else {
            postDelayed(flush, (flushedAt + OUTPUT_MILLIS - now).coerceAtLeast(0))
        }
    }

    private val gestures = GestureDetector(
        context,
        object : GestureDetector.SimpleOnGestureListener() {
            override fun onDown(event: MotionEvent) = true

            override fun onSingleTapUp(event: MotionEvent): Boolean {
                val frame = shown
                val column = (event.x / painter.cellWidth).toInt()
                val row = ((event.y + (frame?.let { painter.top(it, height) } ?: 0)) / painter.cellHeight).toInt()
                if (tracksMouse(event)) {
                    mouse(0, event, 1)
                    mouse(1, event, 1)
                    return true
                }
                (connection.kernel.link(column, row) ?: frame?.link(column, row))?.let {
                    onLink(it)
                    return true
                }
                selection?.finish()
                showKeyboard()
                return true
            }

            override fun onLongPress(event: MotionEvent) {
                val frame = shown ?: return
                if (tracksMouse(event)) {
                    mouse(0, event, 2)
                    mouse(1, event, 2)
                    return
                }
                connection.kernel.select(
                    (event.x / painter.cellWidth).toInt(),
                    ((event.y + painter.top(frame, height)) / painter.cellHeight).toInt(),
                    word = true
                )
                showSelection()
                selecting = selection != null
                changed()
            }

            override fun onScroll(first: MotionEvent?, event: MotionEvent, dx: Float, dy: Float): Boolean {
                scrolled += dy
                val rows = (scrolled / painter.cellHeight).toInt()
                if (rows != 0) {
                    scrolled -= rows * painter.cellHeight
                    scrollRows(event, rows, tracksMouse(event))
                }
                return true
            }
        }
    )

    init {
        isFocusable = true
        isFocusableInTouchMode = false
        isFocusedByDefault = true
        defaultFocusHighlightEnabled = false
        isClickable = true
    }

    fun showKeyboard() {
        if (connection.showsKeptScreen.value) return
        connection.act()
        requestFocus()
        context.getSystemService(InputMethodManager::class.java)?.showSoftInput(this, 0)
    }

    fun fontSize(dp: Float) {
        if (!painter.fontSize(dp)) return
        onSizeChanged(width, height, width, height)
        invalidate()
    }

    fun look(next: TerminalLook) {
        if (painter.onPaper(epaper && next == TerminalLook.LIGHT)) invalidate()
        if (connection.kernel.look(next)) changed()
    }

    fun paste(content: String, enter: Boolean = false): Boolean =
        pasteBytes(content, enter)?.let(connection::send) == true

    suspend fun submit(content: String): Boolean =
        pasteBytes(content, enter = true)?.let { connection.submit(it) } == true

    private fun pasteBytes(content: String, enter: Boolean): ByteArray? {
        typedAt = SystemClock.uptimeMillis()
        if (!connection.fitsInput(content.length)) return null
        val bytes = connection.kernel.encodePaste(content) ?: return null
        if (!enter) return bytes
        val end = connection.kernel.encodeKey(TerminalKernel.Key.ENTER) ?: return null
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

    override fun performClick(): Boolean {
        super.performClick()
        showKeyboard()
        return true
    }

    private fun clipboard(content: ByteArray) {
        val kind = content[0].toInt() and 7
        if (kind != 0) clipboardWrites.trySend(content)
        if (content[0].toInt() and 8 != 0) connection.clipboardReader()?.let(onClipboardRead)
    }

    private suspend fun writeClipboard(content: ByteArray) {
        val kind = content[0].toInt() and 7
        val clipboard = context.getSystemService(ClipboardManager::class.java)
        try {
            when (kind) {
                1 -> clipboard.setPrimaryClip(ClipData.newPlainText("", content.decodeToString(1)))

                2 -> {
                    val file = withContext(Dispatchers.IO) {
                        SentFiles.clipboardPicture(context).also { file ->
                            file.parentFile?.mkdirs()
                            file.outputStream().use { it.write(content, 1, content.size - 1) }
                        }
                    }
                    val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", file)
                    clipboard.setPrimaryClip(ClipData.newUri(context.contentResolver, "", uri))
                }

                3 -> {
                    val html = content.decodeToString(1)
                    clipboard.setPrimaryClip(
                        ClipData.newHtmlText("", Html.fromHtml(html, Html.FROM_HTML_MODE_COMPACT), html)
                    )
                }

                4 -> clipboard.clearPrimaryClip()
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) {
            onFailure()
        }
    }

    fun selectAll() {
        connection.kernel.select(-1, -1, word = true)
        showSelection()
        changed()
    }

    fun endSelection() {
        selection?.finish()
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        connection.onChange = changeListener
        clipboardJob?.cancel()
        clipboardJob = viewScope.launch {
            for (content in clipboardWrites) writeClipboard(content)
        }
        reading = Reading().also(Reading::ask)
    }

    override fun onDetachedFromWindow() {
        mouseButton = 0
        wheelRows = 0f
        endEditing()
        endSelection()
        if (connection.onChange === changeListener) connection.onChange = {}
        clipboardJob?.cancel()
        clipboardJob = null
        removeCallbacks(animate)
        removeCallbacks(frameUpdate)
        removeCallbacks(flush)
        frameQueued.set(false)
        reading?.end()
        reading = null
        painter.discard()
        super.onDetachedFromWindow()
    }

    private fun showSelection() {
        if (selection != null) return
        selection = startActionMode(
            object : ActionMode.Callback {
                override fun onCreateActionMode(mode: ActionMode, menu: Menu): Boolean {
                    menu.add(0, 1, 0, R.string.copy)
                    menu.add(0, 2, 1, R.string.paste)
                    return true
                }
                override fun onPrepareActionMode(mode: ActionMode, menu: Menu) = false
                override fun onActionItemClicked(mode: ActionMode, item: MenuItem): Boolean {
                    if (item.itemId == 1) {
                        connection.kernel.selected()?.let { context.copyText(it) }
                    } else {
                        pasteClipboard()
                    }
                    mode.finish()
                    return true
                }
                override fun onDestroyActionMode(mode: ActionMode) {
                    selection = null
                    selecting = false
                    connection.kernel.clearSelection()
                    changed()
                    onSelectionChanged(false)
                }
            },
            ActionMode.TYPE_FLOATING
        )
        onSelectionChanged(selection != null)
    }

    fun press(key: TerminalKernel.Key) {
        val modifiers = if (control) TerminalKernel.Modifier.CONTROL else 0
        control = false
        send(key, modifiers)
    }

    private fun send(key: TerminalKernel.Key, modifiers: Int) {
        typedAt = SystemClock.uptimeMillis()
        connection.type(
            connection.kernel.encodeKey(key, modifiers),
            backspace = key == TerminalKernel.Key.BACKSPACE && modifiers == 0
        )
    }

    override fun onSizeChanged(width: Int, height: Int, oldWidth: Int, oldHeight: Int) {
        if (isFocusableInTouchMode && hasWindowFocus()) requestFocus()
        if (width <= 0 || height <= 0) return
        val cols = max(1, width / painter.cellWidth)
        val rows = max(MINIMUM_ROWS, height / painter.cellHeight)
        connection.setViewport(Viewport(cols, rows, painter.cellWidth, painter.cellHeight))
    }

    override fun onWindowFocusChanged(hasWindowFocus: Boolean) {
        super.onWindowFocusChanged(hasWindowFocus)
        if (hasWindowFocus && isFocusableInTouchMode) requestFocus()
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            scrolled = 0f
            selecting = false
            mouseButton = when {
                event.getToolType(0) != MotionEvent.TOOL_TYPE_MOUSE || !tracksMouse(event) -> 0
                event.buttonState and MotionEvent.BUTTON_SECONDARY != 0 -> 2
                event.buttonState and MotionEvent.BUTTON_TERTIARY != 0 -> 3
                else -> 1
            }
        }
        val button = mouseButton
        if (event.actionMasked == MotionEvent.ACTION_UP || event.actionMasked == MotionEvent.ACTION_CANCEL) {
            selecting = false
            mouseButton = 0
        }
        if (button != 0) {
            val action = when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> 0
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> 1
                MotionEvent.ACTION_MOVE -> 2
                else -> return true
            }
            mouse(action, event, button)
            return true
        }
        // GestureDetector stops producing scroll callbacks after a long press.
        if (selecting && event.actionMasked == MotionEvent.ACTION_MOVE) {
            val frame = shown ?: return true
            connection.kernel.select(
                (event.x / painter.cellWidth).toInt(),
                ((event.y + painter.top(frame, height)) / painter.cellHeight).toInt(),
                word = false
            )
            changed()
            return true
        }
        return gestures.onTouchEvent(event) || super.onTouchEvent(event)
    }

    private fun tracksMouse(event: MotionEvent) =
        shown?.mouseTracking == true && event.metaState and KeyEvent.META_SHIFT_ON == 0

    private fun mouse(action: Int, event: MotionEvent, button: Int) {
        typedAt = SystemClock.uptimeMillis()
        val frame = shown ?: return
        val modifiers = (if (event.metaState and KeyEvent.META_SHIFT_ON != 0) TerminalKernel.Modifier.SHIFT else 0) or
            (if (event.metaState and KeyEvent.META_CTRL_ON != 0) TerminalKernel.Modifier.CONTROL else 0) or
            (if (event.metaState and KeyEvent.META_ALT_ON != 0) TerminalKernel.Modifier.ALT else 0)
        connection.kernel.mouse(
            action, event.x, event.y + painter.top(frame, height), width, frame.rows * painter.cellHeight,
            painter.cellWidth, painter.cellHeight, button, modifiers
        )?.let(connection::send)
    }

    override fun onGenericMotionEvent(event: MotionEvent): Boolean {
        if (event.actionMasked != MotionEvent.ACTION_SCROLL) return super.onGenericMotionEvent(event)
        val delta = event.getAxisValue(MotionEvent.AXIS_VSCROLL)
        if (shown == null || delta == 0f || !delta.isFinite()) return false
        val tracking = tracksMouse(event)
        wheelRows -= if (tracking) delta.coerceIn(-32f, 32f) else delta * 3f
        val rows = wheelRows.toInt()
        wheelRows -= rows
        scrollRows(event, rows, tracking)
        return true
    }

    private fun scrollRows(event: MotionEvent, rows: Int, tracking: Boolean) {
        // The terminal reserves a zero-row scroll for jumping to the bottom.
        if (rows == 0) return
        if (tracking) {
            repeat(kotlin.math.abs(rows.coerceIn(-32, 32))) { mouse(0, event, if (rows < 0) 4 else 5) }
        } else if (connection.kernel.scroll(rows)) {
            changed()
        }
    }

    override fun onFocusChanged(gained: Boolean, direction: Int, previous: Rect?) {
        super.onFocusChanged(gained, direction, previous)
        if (!gained) endEditing()
        invalidate()
    }

    private fun endEditing() {
        activeEditor = ++issuedEditor
        composing = ""
        typed.forget()
        control = false
    }

    override fun onDraw(canvas: Canvas) {
        painter.draw(canvas, reading?.drawing() ?: return, height, focused = hasFocus())
        if (!epaper) {
            removeCallbacks(animate)
            connection.kernel.animationDelay?.let { postDelayed(animate, it.coerceAtLeast(8)) }
        }
    }

    override fun onCheckIsTextEditor() = true

    override fun onKeyPreIme(keyCode: Int, event: KeyEvent): Boolean {
        // While Android reattaches the IME, its asynchronous replies can put Return ahead of earlier keys.
        if (event.action == KeyEvent.ACTION_DOWN && event.flags and KeyEvent.FLAG_SOFT_KEYBOARD == 0 &&
            (event.source == InputDevice.SOURCE_UNKNOWN || event.isFromSource(InputDevice.SOURCE_KEYBOARD)) &&
            !event.isMetaPressed && composing.isEmpty() && terminalKey(keyCode, event)
        ) {
            return true
        }
        return super.onKeyPreIme(keyCode, event)
    }

    override fun onCreateInputConnection(attributes: EditorInfo): InputConnection {
        attributes.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD or
            InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        attributes.imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN or EditorInfo.IME_FLAG_NO_EXTRACT_UI or
            EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING or EditorInfo.IME_ACTION_NONE
        return Typing(++issuedEditor)
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean =
        terminalKey(keyCode, event) || super.onKeyDown(keyCode, event)

    private fun terminalKey(keyCode: Int, event: KeyEvent): Boolean {
        val modifiers = modifiers(event)
        val key = when (keyCode) {
            KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> TerminalKernel.Key.ENTER
            KeyEvent.KEYCODE_DEL -> TerminalKernel.Key.BACKSPACE
            KeyEvent.KEYCODE_FORWARD_DEL -> TerminalKernel.Key.DELETE
            KeyEvent.KEYCODE_TAB -> TerminalKernel.Key.TAB
            KeyEvent.KEYCODE_ESCAPE -> TerminalKernel.Key.ESCAPE
            KeyEvent.KEYCODE_DPAD_UP -> TerminalKernel.Key.UP
            KeyEvent.KEYCODE_DPAD_DOWN -> TerminalKernel.Key.DOWN
            KeyEvent.KEYCODE_DPAD_LEFT -> TerminalKernel.Key.LEFT
            KeyEvent.KEYCODE_DPAD_RIGHT -> TerminalKernel.Key.RIGHT
            KeyEvent.KEYCODE_MOVE_HOME -> TerminalKernel.Key.HOME
            KeyEvent.KEYCODE_MOVE_END -> TerminalKernel.Key.END
            KeyEvent.KEYCODE_PAGE_UP -> TerminalKernel.Key.PAGE_UP
            KeyEvent.KEYCODE_PAGE_DOWN -> TerminalKernel.Key.PAGE_DOWN
            else -> null
        }
        if (key != null) {
            control = false
            send(key, modifiers)
            return true
        }
        type(typed.words(event, ignored = KeyEvent.META_CTRL_MASK or KeyEvent.META_ALT_MASK) ?: return false, modifiers)
        return true
    }

    private fun modifiers(event: KeyEvent): Int {
        var modifiers = 0
        if (event.isShiftPressed) modifiers = modifiers or TerminalKernel.Modifier.SHIFT
        if (event.isCtrlPressed || control) modifiers = modifiers or TerminalKernel.Modifier.CONTROL
        if (event.isAltPressed) modifiers = modifiers or TerminalKernel.Modifier.ALT
        return modifiers
    }

    private fun type(content: String, modifiers: Int = if (control) TerminalKernel.Modifier.CONTROL else 0) {
        if (content.isEmpty()) return
        typedAt = SystemClock.uptimeMillis()
        val modified = modifiers and (TerminalKernel.Modifier.CONTROL or TerminalKernel.Modifier.ALT) != 0
        control = false
        for (piece in content.split('\n').withIndex()) {
            if (piece.index > 0) send(TerminalKernel.Key.ENTER, 0)
            val words = piece.value
            if (words.isEmpty()) continue
            val bytes = if (modified && words.length == 1) {
                connection.kernel.encodeKey(TerminalKernel.Key.CHARACTER, modifiers, words)
            } else {
                words.encodeToByteArray()
            }
            connection.type(bytes, words.takeUnless { modified })
        }
    }

    private inner class Typing(private val number: Long) : BaseInputConnection(this@TerminalView, false) {
        private var closed = false

        private fun current(): Boolean {
            if (closed || number < activeEditor || !isAttachedToWindow || !isFocused || !hasWindowFocus()) return false
            // Android can create a second connection but keep serving the first. Only actual input switches editors.
            if (number != activeEditor) {
                activeEditor = number
                composing = ""
            }
            return true
        }

        override fun closeConnection() {
            closed = true
            if (number == activeEditor) composing = ""
            super.closeConnection()
        }

        override fun commitText(text: CharSequence, newCursorPosition: Int): Boolean {
            if (!current()) return false
            composing = ""
            type(text.toString())
            return true
        }

        override fun setComposingText(text: CharSequence, newCursorPosition: Int): Boolean {
            if (!current()) return false
            if (text.isNotEmpty()) connection.composing()
            composing = text.toString()
            return true
        }

        override fun finishComposingText(): Boolean {
            if (!current()) return false
            val pending = composing
            composing = ""
            type(pending)
            return true
        }

        override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
            if (!current()) return false
            if (composing.isNotEmpty()) {
                composing = composing.dropLast(beforeLength)
                return true
            }
            repeat(min(beforeLength, MAX_DELETE)) { press(TerminalKernel.Key.BACKSPACE) }
            return true
        }

        override fun sendKeyEvent(event: KeyEvent): Boolean = current() && this@TerminalView.dispatchKeyEvent(event)
    }

    companion object {
        const val MINIMUM_ROWS = 10
        private val FRAMES = Executors.newSingleThreadExecutor { Thread(it, "Kodosi terminal frames") }

        private const val ECHO_MILLIS = 300L
        private const val OUTPUT_MILLIS = 333L
        private const val MAX_DELETE = 64
    }
}
