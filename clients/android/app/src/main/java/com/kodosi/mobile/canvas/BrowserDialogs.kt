package com.kodosi.mobile.canvas

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.string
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
    KodosiDialog(
        onDismissRequest = { choose(null) },
        title = { Text(stringResource(R.string.browser_menu)) },
        text = {
            Column {
                if (pointed == null) {
                    menu.items.forEachIndexed { index, item ->
                        KodosiTextButton(onClick = { choose(index) }, enabled = item.enabled) { Text(item.label) }
                    }
                } else {
                    val selection = pointed.selection
                    val link = pointed.link
                    KodosiTextButton(onClick = { choose(0) }, enabled = selection.isNotEmpty()) {
                        Text(stringResource(R.string.copy))
                    }
                    if (link != null) {
                        KodosiTextButton(onClick = { choose(1) }) { Text(stringResource(R.string.copy_link)) }
                    }
                    KodosiTextButton(onClick = {
                        val text = context.copiedText()?.takeIf { canPaste(it, pasteTooLarge) }
                        if (text == null) {
                            choose(null)
                        } else {
                            send(fields("kind" to "paste", "menu" to menu.id, "text" to text))
                        }
                    }) { Text(stringResource(R.string.paste)) }
                    if (ask != null) {
                        KodosiTextButton(onClick = {
                            choose(null)
                            ask(selection.ifEmpty { link })
                        }) { Text(stringResource(R.string.ask_about_this)) }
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
        },
        confirmButton = {
            KodosiTextButton(onClick = { choose(null) }) { Text(stringResource(R.string.cancel)) }
        }
    )
}

@Composable
internal fun BrowserFileDialog(
    chooser: BrowserWindow.Chooser,
    files: BrowserFiles,
    send: (JsonObject) -> Unit,
    pick: () -> Unit
) {
    KodosiDialog(
        onDismissRequest = { files.cancel(chooser, send) },
        title = { Text(stringResource(R.string.choose_file)) },
        confirmButton = {
            KodosiTextButton(onClick = { if (files.begin(chooser)) pick() }) {
                Text(stringResource(R.string.choose_file))
            }
        },
        dismissButton = {
            KodosiTextButton(onClick = { files.cancel(chooser, send) }) { Text(stringResource(R.string.cancel)) }
        }
    )
}

@Composable
internal fun BrowserHelp(title: String, words: String, dismiss: () -> Unit) {
    KodosiDialog(
        onDismissRequest = dismiss,
        title = { Text(title) },
        text = { Text(words) },
        confirmButton = { KodosiTextButton(onClick = dismiss) { Text(stringResource(R.string.ok)) } }
    )
}

@Composable
internal fun BrowserPrompt(dialog: BrowserWindow.Dialog, send: (JsonObject) -> Unit) {
    val kind = dialog.kind
    val answer = remember { TextFieldState(dialog.text) }
    fun reply(accept: Boolean) {
        val text = if (accept && kind == "prompt") answer.text.toString() else null
        send(fields("kind" to "dialog", "id" to dialog.id, "accept" to accept, "text" to text))
    }
    KodosiDialog(
        onDismissRequest = { reply(kind == "alert") },
        title = { Text(dialog.origin.ifEmpty { stringResource(R.string.browser_dialog) }) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                // Chromium asks to leave in English.
                Text(if (kind == "beforeunload") stringResource(R.string.browser_leave) else dialog.message)
                if (kind == "prompt") KodosiField(answer)
            }
        },
        confirmButton = { KodosiTextButton(onClick = { reply(true) }) { Text(stringResource(R.string.ok)) } },
        dismissButton = {
            if (kind != "alert") KodosiTextButton(onClick = { reply(false) }) { Text(stringResource(R.string.cancel)) }
        }
    )
}
