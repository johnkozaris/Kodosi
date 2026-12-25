package com.kodosi.mobile.canvas.browser

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.SentFiles
import com.kodosi.mobile.canvas.BrowserWindow
import com.kodosi.mobile.canvas.video.canPaste
import com.kodosi.mobile.canvas.video.copiedText
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiDialog
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiTextButton
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject

/** What a help sheet of the browser explains. */
internal enum class BrowserHelpTopic { SIGN_INS, SHARED }

/** What the browser asks or explains: a question of the page, its menu, a file for it, and how it signs in. */
@Composable
internal fun BrowserQuestions(
    model: AppModel,
    session: String,
    feed: BrowserFeed,
    ownSignIns: Boolean,
    help: BrowserHelpTopic?,
    closeHelp: () -> Unit,
    pasteTooLarge: () -> Unit,
    ask: ((String?) -> Unit)?
) {
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val window by feed.window.collectAsStateWithLifecycle()
    val notebook by model.notes.notebook.collectAsStateWithLifecycle()
    val selection by feed.files.state.collectAsStateWithLifecycle()
    val chooser = selection.dialog

    fun picked(files: List<Uri>) {
        scope.launch {
            feed.files.finish(files, feed::input) { file ->
                var key: String? = null
                model.runAction {
                    key = SentFiles.withCopy(context, file) {
                        model.canvas.attach(session, it.absolutePath, page = true)
                    }
                }
                key
            }
        }
    }

    val single = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { picked(listOfNotNull(it)) }
    val multiple = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments(), ::picked)
    window?.dialog?.let { dialog -> key(dialog.id) { BrowserPrompt(dialog, feed::input) } }
    when (help) {
        BrowserHelpTopic.SIGN_INS -> {
            val signIns = if (ownSignIns) R.string.browser_shared_explained else R.string.browser_private_sign_ins
            BrowserHelp(
                stringResource(R.string.browser_sign_in_options),
                stringResource(R.string.browser_passkey_help) + "\n\n" + stringResource(signIns),
                closeHelp
            )
        }

        BrowserHelpTopic.SHARED ->
            BrowserHelp(stringResource(R.string.shared), stringResource(R.string.browser_shared_explained), closeHelp)

        null -> {}
    }
    window?.menu?.let { menu ->
        BrowserMenu(menu, feed::input, pasteTooLarge, ask, notebook?.let { { words -> model.notes.add(words) } })
    }
    if (chooser != null) {
        BrowserFileDialog(chooser, feed.files, feed::input) {
            val picker = if (chooser.several) multiple else single
            try {
                picker.launch(arrayOf("*/*"))
            } catch (_: android.content.ActivityNotFoundException) {
                picked(emptyList())
            }
        }
    }
}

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
