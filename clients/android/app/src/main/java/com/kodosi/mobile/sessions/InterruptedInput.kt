package com.kodosi.mobile.sessions

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicSecureTextField
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.TextObfuscationMode
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.password
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.SecureFlagPolicy
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.Elevation
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.UndimmedOnPaper
import com.kodosi.mobile.ui.colors
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.well
import kotlinx.coroutines.launch

@Composable
internal fun InterruptedInput(connection: TerminalConnection, held: InterruptedTyping, live: Boolean) {
    val colors = KodosiTheme.colors
    val scope = rememberCoroutineScope()
    val text = held.words.text
    Row(
        Modifier.fillMaxWidth().navigationBarsPadding().padding(horizontal = 14.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp)
    ) {
        Column(Modifier.weight(1f)) {
            val label = if (text.isNotEmpty()) R.string.terminal_unsent_text else R.string.terminal_typing_interrupted
            Text(
                stringResource(label),
                Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                style = KodosiType.subhead,
                color = colors.ink
            )
            if (text.isNotEmpty()) {
                Text(
                    "•".repeat(Character.codePointCount(text, 0, text.length).coerceAtMost(16)),
                    Modifier.clearAndSetSemantics {},
                    maxLines = 1,
                    style = KodosiType.footnote,
                    color = colors.inkMuted
                )
            }
        }
        if (text.isNotEmpty()) {
            KodosiButton(
                stringResource(R.string.terminal_review),
                onClick = { held.reviewing = true },
                enabled = live && !held.pasting,
                kind = ButtonKind.SECONDARY
            )
            ActionIcon(AppSymbol.TRASH, R.string.terminal_discard_text, {
                connection.resume(held)
            }, enabled = !held.pasting)
        } else {
            KodosiButton(
                stringResource(R.string.control_resume),
                onClick = { connection.resume(held) },
                enabled = live,
                kind = ButtonKind.SECONDARY
            )
        }
    }
    if (live && held.reviewing) ReviewTyping(held) { scope.launch { connection.paste(held) } }
}

@Composable
private fun ReviewTyping(held: InterruptedTyping, paste: () -> Unit) {
    val colors = KodosiTheme.colors
    val title = stringResource(R.string.terminal_unsent_text)
    DisposableEffect(held) { onDispose { held.reviewing = false } }
    val dismiss = { if (!held.pasting) held.reviewing = false }
    val typing = WindowInsets.isImeVisible
    val keepKeyboard = remember { typing }
    Dialog(
        onDismissRequest = dismiss,
        properties = DialogProperties(
            securePolicy = SecureFlagPolicy.SecureOn,
            usePlatformDefaultWidth = false,
            decorFitsSystemWindows = false,
            windowTitle = title
        )
    ) {
        UndimmedOnPaper()
        val focus = remember { FocusRequester() }
        val keyboard = LocalSoftwareKeyboardController.current
        if (keepKeyboard && LocalWindowInfo.current.isWindowFocused) {
            LaunchedEffect(Unit) {
                focus.requestFocus()
                keyboard?.show()
            }
        }
        Box(Modifier.fillMaxSize().safeDrawingPadding(), contentAlignment = Alignment.BottomCenter) {
            Spacer(
                Modifier.matchParentSize().clickable(null, indication = null, onClick = dismiss).clearAndSetSemantics {}
            )
            Column(
                Modifier.padding(horizontal = 10.dp, vertical = 6.dp).widthIn(max = 600.dp).fillMaxWidth()
                    .raised(colors, RoundedCornerShape(Radius.sheet), elevation = Elevation.FLOATING)
                    .padding(8.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp)
            ) {
                Text(
                    stringResource(R.string.terminal_paste_note),
                    Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()).padding(horizontal = 8.dp),
                    style = KodosiType.footnote,
                    color = colors.inkMuted
                )
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    ActionIcon(AppSymbol.CLOSE, R.string.close, dismiss, enabled = !held.pasting)
                    BasicSecureTextField(
                        held.words,
                        enabled = !held.pasting,
                        textObfuscationMode = TextObfuscationMode.Visible,
                        inputTransformation = InputTransformation {
                            if (!InterruptedTyping.plainLine(asCharSequence())) revertAllChanges()
                        },
                        textStyle = KodosiType.body.copy(color = colors.ink, fontFamily = FontFamily.Monospace),
                        cursorBrush = SolidColor(colors.accent),
                        modifier = Modifier.weight(1f).focusRequester(focus).well(colors).padding(14.dp).semantics {
                            contentDescription = title
                            password()
                        }
                    )
                    KodosiButton(
                        stringResource(R.string.paste),
                        onClick = paste,
                        enabled = held.words.text.isNotEmpty() && !held.pasting
                    )
                }
            }
        }
    }
}
