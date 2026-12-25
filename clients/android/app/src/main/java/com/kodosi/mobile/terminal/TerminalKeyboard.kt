package com.kodosi.mobile.terminal

import android.text.InputType
import android.view.InputDevice
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import com.kodosi.mobile.ui.TypedKeys
import kotlin.math.min

/**
 * What a person types in a terminal: the keys of a hardware keyboard, the words of the one on the screen, and Control,
 * which waits for the next key.
 */
internal class TerminalKeyboard(
    private val view: View,
    private val connection: TerminalConnection,
    private val typed: () -> Unit
) {
    var control = false
        set(value) {
            field = value
            onControlChanged(value)
        }
    var onControlChanged: (Boolean) -> Unit = {}

    private val accents = TypedKeys()
    private var issuedEditor = 0L
    private var activeEditor = 0L
    private var ended = false
    private var composing = ""

    /** The person types elsewhere now, so nothing half typed goes on. */
    fun end() {
        ended = true
        activeEditor = ++issuedEditor
        composing = ""
        accents.forget()
        control = false
    }

    /** Android goes on with the ended editor when the view had lost the focus and its window had not. */
    fun resume() {
        if (ended) view.context.getSystemService(InputMethodManager::class.java)?.restartInput(view)
    }

    fun press(key: TerminalKernel.Key) {
        val modifiers = if (control) TerminalKernel.Modifier.CONTROL else 0
        control = false
        send(key, modifiers)
    }

    /** While Android reattaches the IME, its asynchronous replies can put Return ahead of earlier keys. */
    fun takesBeforeIme(keyCode: Int, event: KeyEvent): Boolean =
        event.action == KeyEvent.ACTION_DOWN && event.flags and KeyEvent.FLAG_SOFT_KEYBOARD == 0 &&
            (event.source == InputDevice.SOURCE_UNKNOWN || event.isFromSource(InputDevice.SOURCE_KEYBOARD)) &&
            !event.isMetaPressed && composing.isEmpty() && takes(keyCode, event)

    fun takes(keyCode: Int, event: KeyEvent): Boolean {
        val modifiers = modifiers(event)
        val key = KEYS[keyCode]
        if (key != null) {
            control = false
            send(key, modifiers)
            return true
        }
        val words = accents.words(event, ignored = KeyEvent.META_CTRL_MASK or KeyEvent.META_ALT_MASK) ?: return false
        type(words, modifiers)
        return true
    }

    fun editor(attributes: EditorInfo): InputConnection {
        attributes.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD or
            InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        attributes.imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN or EditorInfo.IME_FLAG_NO_EXTRACT_UI or
            EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING or EditorInfo.IME_ACTION_NONE
        ended = false
        return Editor(++issuedEditor)
    }

    private fun modifiers(event: KeyEvent): Int {
        var modifiers = 0
        if (event.isShiftPressed) modifiers = modifiers or TerminalKernel.Modifier.SHIFT
        if (event.isCtrlPressed || control) modifiers = modifiers or TerminalKernel.Modifier.CONTROL
        if (event.isAltPressed) modifiers = modifiers or TerminalKernel.Modifier.ALT
        return modifiers
    }

    private fun send(key: TerminalKernel.Key, modifiers: Int) {
        typed()
        connection.type(
            connection.kernel.encodeKey(key, modifiers),
            backspace = key == TerminalKernel.Key.BACKSPACE && modifiers == 0
        )
    }

    private fun type(content: String, modifiers: Int = if (control) TerminalKernel.Modifier.CONTROL else 0) {
        if (content.isEmpty()) return
        typed()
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

    private inner class Editor(private val number: Long) : BaseInputConnection(view, false) {
        private var closed = false

        private fun current(): Boolean {
            if (closed || number < activeEditor) return false
            if (!view.isAttachedToWindow || !view.isFocused || !view.hasWindowFocus()) return false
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
            repeat(min(beforeLength, MOST_DELETED)) { press(TerminalKernel.Key.BACKSPACE) }
            return true
        }

        override fun sendKeyEvent(event: KeyEvent): Boolean = current() && view.dispatchKeyEvent(event)
    }

    private companion object {
        const val MOST_DELETED = 64
        val KEYS = mapOf(
            KeyEvent.KEYCODE_ENTER to TerminalKernel.Key.ENTER,
            KeyEvent.KEYCODE_NUMPAD_ENTER to TerminalKernel.Key.ENTER,
            KeyEvent.KEYCODE_DEL to TerminalKernel.Key.BACKSPACE,
            KeyEvent.KEYCODE_FORWARD_DEL to TerminalKernel.Key.DELETE,
            KeyEvent.KEYCODE_TAB to TerminalKernel.Key.TAB,
            KeyEvent.KEYCODE_ESCAPE to TerminalKernel.Key.ESCAPE,
            KeyEvent.KEYCODE_DPAD_UP to TerminalKernel.Key.UP,
            KeyEvent.KEYCODE_DPAD_DOWN to TerminalKernel.Key.DOWN,
            KeyEvent.KEYCODE_DPAD_LEFT to TerminalKernel.Key.LEFT,
            KeyEvent.KEYCODE_DPAD_RIGHT to TerminalKernel.Key.RIGHT,
            KeyEvent.KEYCODE_MOVE_HOME to TerminalKernel.Key.HOME,
            KeyEvent.KEYCODE_MOVE_END to TerminalKernel.Key.END,
            KeyEvent.KEYCODE_PAGE_UP to TerminalKernel.Key.PAGE_UP,
            KeyEvent.KEYCODE_PAGE_DOWN to TerminalKernel.Key.PAGE_DOWN
        )
    }
}
