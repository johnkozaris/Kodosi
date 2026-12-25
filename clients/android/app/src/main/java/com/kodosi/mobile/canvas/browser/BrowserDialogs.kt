package com.kodosi.mobile.canvas.browser

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.canvas.BrowserWindow
import com.kodosi.mobile.canvas.video.canPaste
import com.kodosi.mobile.canvas.video.copiedText
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiDialog
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiTextButton
import kotlinx.serialization.json.JsonObject

@Composable
internal fun BrowserMenu(
    menu: BrowserWindow.Menu,
    send: (JsonObject) -> Unit,
    pasteTooLarge: () -> Unit,
    ask: ((String?) -> Unit)?,
    save: ((String) -> Unit)?
) {
    val context = LocalContext.current
    val choose = { choice: Int? -> send(fields("kind" to "choose", "menu" to menu.id, "choice" to choice)) }
    val pointed = menu.context
    KodosiDialog(stringResource(R.string.browser_menu), { choose(null) }, keys = {
        KodosiTextButton(stringResource(R.string.cancel)) { choose(null) }
    }) {
        Column {
            if (pointed == null) {
                menu.items.forEachIndexed { index, item ->
                    KodosiTextButton(item.label, enabled = item.enabled) { choose(index) }
                }
            } else {
                val selection = pointed.selection
                val link = pointed.link
                KodosiTextButton(stringResource(R.string.copy), enabled = selection.isNotEmpty()) { choose(0) }
                if (link != null) {
                    KodosiTextButton(stringResource(R.string.copy_link)) { choose(1) }
                }
                KodosiTextButton(stringResource(R.string.paste)) {
                    val text = context.copiedText()?.takeIf { canPaste(it, pasteTooLarge) }
                    if (text == null) {
                        choose(null)
                    } else {
                        send(fields("kind" to "paste", "menu" to menu.id, "text" to text))
                    }
                }
                if (ask != null) {
                    KodosiTextButton(stringResource(R.string.ask_about_this)) {
                        choose(null)
                        ask(selection.ifEmpty { link })
                    }
                }
                if (save != null) {
                    KodosiTextButton(onClick = {
                        choose(null)
                        save(selection)
                    }, enabled = selection.isNotEmpty()) {
                        AppIcon(AppSymbol.NOTES, Modifier.padding(end = 6.dp))
                        Text(stringResource(R.string.save_to_notes))
                    }
                }
            }
        }
    }
}

@Composable
internal fun BrowserFileDialog(
    chooser: BrowserWindow.Chooser,
    files: BrowserFiles,
    send: (JsonObject) -> Unit,
    pick: () -> Unit
) {
    val cancel = { files.cancel(chooser, send) }
    KodosiDialog(stringResource(R.string.choose_file), cancel, keys = {
        KodosiTextButton(stringResource(R.string.cancel), onClick = cancel)
        KodosiTextButton(stringResource(R.string.choose_file)) { if (files.begin(chooser)) pick() }
    })
}

@Composable
internal fun BrowserHelp(title: String, words: String, close: () -> Unit) {
    KodosiDialog(title, close, keys = {
        KodosiTextButton(stringResource(R.string.ok), onClick = close)
    }) { Text(words) }
}

@Composable
internal fun BrowserPrompt(dialog: BrowserWindow.Dialog, send: (JsonObject) -> Unit) {
    val kind = dialog.kind
    val answer = remember { TextFieldState(dialog.text) }
    fun reply(accept: Boolean) {
        val text = if (accept && kind == BrowserWindow.Dialog.Kind.PROMPT) answer.text.toString() else null
        send(fields("kind" to "dialog", "id" to dialog.id, "accept" to accept, "text" to text))
    }
    val title = dialog.origin.ifEmpty { stringResource(R.string.browser_dialog) }
    KodosiDialog(title, { reply(kind == BrowserWindow.Dialog.Kind.ALERT) }, keys = {
        if (kind != BrowserWindow.Dialog.Kind.ALERT) {
            KodosiTextButton(stringResource(R.string.cancel)) { reply(false) }
        }
        KodosiTextButton(stringResource(R.string.ok)) { reply(true) }
    }) {
        // Chromium asks to leave in English.
        val leaves = kind == BrowserWindow.Dialog.Kind.BEFOREUNLOAD
        Text(if (leaves) stringResource(R.string.browser_leave) else dialog.message)
        if (kind == BrowserWindow.Dialog.Kind.PROMPT) KodosiField(answer)
    }
}
