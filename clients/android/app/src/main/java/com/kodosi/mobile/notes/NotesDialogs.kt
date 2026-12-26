package com.kodosi.mobile.notes

import android.content.ActivityNotFoundException
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.platform.LocalContext
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.saveFile
import com.kodosi.mobile.ui.ViewReply
import kotlinx.coroutines.launch

/** What the system asks a person for the notes: which files come in, and where one goes. */
internal class NotesDialogs(
    val attachFiles: (mostBytes: Int, ViewReply) -> Unit,
    val importNotes: (mostBytes: Int, ViewReply) -> Unit,
    val saveFile: (name: String, bytes: ByteArray) -> Unit
)

@Composable
internal fun rememberNotesDialogs(model: AppModel): NotesDialogs {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val files = remember { NotesFiles(context.applicationContext) }
    val incoming = remember { NotesPicker<IncomingFiles>() }
    val outgoing = remember { NotesPicker<ByteArray>() }
    val open = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        incoming.take()?.let { scope.launch { it.reply.send(it.read(uris)) } }
    }
    val create = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("*/*")) { uri ->
        val bytes = outgoing.take()
        if (uri != null && bytes != null) model.act { context.applicationContext.saveFile(uri) { bytes } }
    }

    fun pick(reply: ViewReply, read: suspend (List<Uri>) -> String) {
        if (incoming.launch(IncomingFiles(reply, read)) { open.launch(arrayOf("*/*")) }) return
        reply.send("null")
        model.notify(model.words.didNotWork)
    }
    return NotesDialogs(
        attachFiles = { most, reply -> pick(reply) { files.attachments(it, most) } },
        importNotes = { most, reply -> pick(reply) { files.notes(it, most) } },
        saveFile = { name, bytes ->
            if (!outgoing.launch(bytes) { create.launch(name) }) model.notify(model.words.didNotWork)
        }
    )
}

private class IncomingFiles(val reply: ViewReply, val read: suspend (List<Uri>) -> String)

/**
 * Remembers what a dialog of the system was opened for. Its answer does not say that, so nothing else opens one before
 * the answer is here.
 */
internal class NotesPicker<T : Any> {
    private var pending: T? = null

    fun launch(value: T, open: () -> Unit): Boolean {
        if (pending != null) return false
        pending = value
        try {
            open()
            return true
        } catch (_: ActivityNotFoundException) {
            // Some readers do not include a document picker.
        } catch (_: SecurityException) {
            // Managed devices may disable document providers.
        }
        pending = null
        return false
    }

    fun take(): T? = pending.also { pending = null }
}
