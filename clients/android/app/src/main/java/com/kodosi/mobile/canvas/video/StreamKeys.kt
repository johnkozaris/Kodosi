package com.kodosi.mobile.canvas.video

import android.content.ClipboardManager
import android.content.Context
import android.text.InputType
import android.view.KeyEvent
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.ui.TypedKeys

private const val MOST_PASTED = 1024 * 1024

// Read only plain text. Coercing a URI can open the file or a content provider.
internal fun Context.copiedText(): String? = try {
    val clip = getSystemService(ClipboardManager::class.java).primaryClip
    clip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.text?.toString()?.ifEmpty { null }
} catch (_: RuntimeException) {
    null
}

internal fun canPaste(text: String, tooLarge: () -> Unit): Boolean {
    if ('\u0000' in text) return false
    val fits = try {
        text.length <= MOST_PASTED && text.encodeToByteArray(throwOnInvalidSequence = true).size <= MOST_PASTED
    } catch (_: CharacterCodingException) {
        return false
    }
    if (!fits) tooLarge()
    return fits
}

/** What is typed on a stream's picture, with keys or with an input method. */
internal class StreamKeys(private val view: StreamInput, private val feed: VideoFeed) {
    private var editor: InputConnection? = null
    private val typed = TypedKeys()

    // A touch while the picture was late did nothing. What is typed after it was meant for another field.
    var missedTouch = false

    fun resume() {
        if (view.typing && editor == null && view.isFocused && view.hasWindowFocus()) {
            view.context.getSystemService(InputMethodManager::class.java).restartInput(view)
        }
    }

    fun stop() {
        editor = null
        typed.forget()
    }

    fun edit(out: EditorInfo): InputConnection {
        out.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
        out.imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_FLAG_NO_FULLSCREEN
        return Editor().also { editor = it }
    }

    /** Presses a key and lets it go. */
    fun press(value: String, code: String, number: Int, modifiers: Int = 0) {
        for (action in listOf("down", "up")) {
            feed.input(
                fields(
                    "kind" to "key",
                    "action" to action,
                    "key" to value,
                    "code" to code,
                    "keyCode" to number,
                    "modifiers" to modifiers
                )
            )
        }
    }

    fun write(text: String) = feed.input(fields("kind" to "text", "text" to text))

    /** False for a key that the stream does not take. */
    fun down(keyCode: Int, event: KeyEvent): Boolean {
        if (!view.typing || missedTouch) return false
        if (keyCode == KeyEvent.KEYCODE_PASTE) {
            view.paste()
            return true
        }
        val modifiers = sentModifiers(event.metaState)
        NAMED[keyCode]?.let { (name, number) ->
            press(name, name, number, modifiers)
            return true
        }
        val shortcuts = KeyEvent.META_CTRL_MASK or KeyEvent.META_ALT_MASK or KeyEvent.META_META_MASK
        val text = typed.words(event, ignored = shortcuts) ?: return false
        if (text.isEmpty()) return true
        if (modifiers and 7 == 0) {
            write(text)
        } else if (modifiers == CONTROL && text.equals("v", ignoreCase = true)) {
            view.paste()
        } else {
            press(text, "Key${text.uppercase()}", text.uppercase().first().code, modifiers)
        }
        return true
    }

    private inner class Editor : BaseInputConnection(view, false) {
        private var composing = ""

        private fun current() =
            editor === this && view.typing && !missedTouch && view.isAttachedToWindow && view.isFocused

        override fun closeConnection() {
            if (editor === this) editor = null
            composing = ""
            super.closeConnection()
        }

        override fun commitText(text: CharSequence, newCursorPosition: Int): Boolean {
            if (!current()) return false
            composing = ""
            write(text.toString())
            return true
        }

        override fun setComposingText(text: CharSequence, newCursorPosition: Int): Boolean {
            if (!current()) return false
            composing = text.toString()
            return true
        }

        override fun finishComposingText(): Boolean = if (composing.isEmpty()) current() else commitText(composing, 1)

        override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
            if (!current()) return false
            repeat(beforeLength.coerceAtMost(1024)) { press("Backspace", "Backspace", 8) }
            repeat(afterLength.coerceAtMost(1024)) { press("Delete", "Delete", 46) }
            return true
        }

        override fun performContextMenuAction(id: Int): Boolean {
            if (!current()) return false
            if (id != android.R.id.paste && id != android.R.id.pasteAsPlainText) return false
            view.paste()
            return true
        }

        override fun sendKeyEvent(event: KeyEvent): Boolean = current() && view.dispatchKeyEvent(event)
    }

    companion object {
        const val CONTROL = 2

        private val NAMED = mapOf(
            KeyEvent.KEYCODE_ENTER to ("Enter" to 13),
            KeyEvent.KEYCODE_DEL to ("Backspace" to 8),
            KeyEvent.KEYCODE_FORWARD_DEL to ("Delete" to 46),
            KeyEvent.KEYCODE_TAB to ("Tab" to 9),
            KeyEvent.KEYCODE_ESCAPE to ("Escape" to 27),
            KeyEvent.KEYCODE_DPAD_LEFT to ("ArrowLeft" to 37),
            KeyEvent.KEYCODE_DPAD_UP to ("ArrowUp" to 38),
            KeyEvent.KEYCODE_DPAD_RIGHT to ("ArrowRight" to 39),
            KeyEvent.KEYCODE_DPAD_DOWN to ("ArrowDown" to 40)
        )
    }
}
