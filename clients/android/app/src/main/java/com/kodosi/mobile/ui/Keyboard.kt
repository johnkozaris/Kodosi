package com.kodosi.mobile.ui

import android.view.KeyCharacterMap
import android.view.KeyEvent
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imeAnimationTarget
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.material3.adaptive.currentWindowAdaptiveInfoV2
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.window.core.layout.WindowSizeClass

/** What puts the keyboard away and takes the focus from the field. */
@Composable
internal fun rememberHideKeyboard(): () -> Unit {
    val focus = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    return remember(focus, keyboard) {
        {
            focus.clearFocus()
            keyboard?.hide()
        }
    }
}

/** For words that went out: a keyboard on the screen makes room for the answer, a real one stays with its field. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun rememberLowerKeyboard(): () -> Unit {
    val hide = rememberHideKeyboard()
    val raised by rememberUpdatedState(WindowInsets.isImeVisible)
    return remember(hide) { { if (raised) hide() } }
}

/** Whether the keyboard on the screen is on its way up or down. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun rememberKeyboardMoves(): () -> Boolean {
    val density = LocalDensity.current
    val now = WindowInsets.ime
    val end = WindowInsets.imeAnimationTarget
    return remember(density, now, end) { { now.getBottom(density) != end.getBottom(density) } }
}

/** A window as narrow as a phone. */
@Composable
internal fun compactWindow(): Boolean = !currentWindowAdaptiveInfoV2()
    .windowSizeClass
    .isWidthAtLeastBreakpoint(WindowSizeClass.WIDTH_DP_MEDIUM_LOWER_BOUND)

/** The words of a hardware keyboard, where an accent waits for the letter that it belongs to. */
internal class TypedKeys {
    private var accent = 0

    fun forget() {
        accent = 0
    }

    /** Null for a key without a character, and empty for an accent that waits. [ignored] are the modifiers. */
    fun words(event: KeyEvent, ignored: Int): String? {
        val character = event.getUnicodeChar(event.metaState and ignored.inv())
        if (character == 0) return null
        if (character and KeyCharacterMap.COMBINING_ACCENT != 0) {
            accent = character and KeyCharacterMap.COMBINING_ACCENT_MASK
            return ""
        }
        val composed = KeyCharacterMap.getDeadChar(accent, character).takeIf { accent != 0 && it != 0 }
        accent = 0
        return String(Character.toChars(composed ?: character))
    }
}
