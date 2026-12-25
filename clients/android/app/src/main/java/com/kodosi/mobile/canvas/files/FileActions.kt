package com.kodosi.mobile.canvas.files

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.SentFiles
import com.kodosi.mobile.canvas.Canvas
import com.kodosi.mobile.canvas.CanvasItem
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.saveFile

/** Files between this device and a canvas: a copy saved here, and files added from here. */
internal class FileActions(val working: Boolean, val save: (CanvasItem) -> Unit, val add: (() -> Unit)?)

@Composable
internal fun rememberFileActions(model: AppModel, sessionId: String, canvas: Canvas?, controls: Boolean): FileActions {
    val context = LocalContext.current
    var working by remember { mutableStateOf(false) }
    var saving by rememberSaveable(sessionId) { mutableStateOf<String?>(null) }
    val export = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("*/*")) { uri ->
        val target = canvas?.items?.firstOrNull { it.key == saving }
        saving = null
        if (uri != null) {
            model.act {
                context.applicationContext.saveFile(uri) {
                    model.canvas.files.source(sessionId, target ?: throw RuntimeFailure(model.words.didNotWork))
                }
            }
        }
    }
    val add = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        model.act {
            working = true
            try {
                for (uri in uris) {
                    SentFiles.withCopy(context, uri) { model.canvas.attach(sessionId, it.absolutePath) }?.let {
                        model.canvas.reveal(sessionId, it)
                    }
                }
            } finally {
                working = false
            }
        }
    }
    return FileActions(
        working,
        save = { file ->
            saving = file.key
            export.launch(file.name)
        },
        add = { add.launch(arrayOf("*/*")) }.takeIf { controls && !working }
    )
}
