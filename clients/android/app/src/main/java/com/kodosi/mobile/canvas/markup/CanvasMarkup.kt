package com.kodosi.mobile.canvas.markup

import android.content.Context
import android.graphics.Bitmap
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import com.kodosi.mobile.AgentPictures
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.SentFiles
import com.kodosi.mobile.canvas.CanvasItem
import com.kodosi.mobile.canvas.CanvasPart
import com.kodosi.mobile.canvas.files.FileView
import com.kodosi.mobile.canvas.files.wholePicture
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.ui.LateSpinner
import com.kodosi.mobile.ui.rememberHideKeyboard
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Markup is open for what was in front on the canvas of a session then: a file, or else the browser. */
internal class CanvasMarking(val session: RuntimeSession, val item: CanvasItem?)

/**
 * Lies over the canvas while a person draws on a picture of what it showed. The picture goes with the note to who works
 * there: the agent of the session, or Dosi.
 */
@Composable
internal fun CanvasMarkup(model: AppModel, marking: CanvasMarking, view: FileView, close: () -> Unit, ask: () -> Unit) {
    val session = marking.session
    val item = marking.item
    val context = LocalContext.current.applicationContext
    val hideKeyboard = rememberHideKeyboard()
    val markup = stringResource(R.string.markup)
    var picture by remember { mutableStateOf<Bitmap?>(null) }
    var sending by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        hideKeyboard()
        model.runAction { picture = model.picture(session.id, item, view) ?: AgentPictures.unreadable(context) }
        if (picture == null) close()
    }
    // The empty input keeps every touch from the canvas below.
    Box(
        Modifier.fillMaxSize().semantics { paneTitle = markup }.pointerInput(Unit) {},
        contentAlignment = Alignment.Center
    ) {
        val taken = picture
        if (taken == null) {
            BackHandler(onBack = close)
            LateSpinner()
        } else {
            val title = item?.name ?: session.canvas?.browser?.title ?: stringResource(R.string.browser)
            MarkupView(taken, title, sending, close) { strokes, note ->
                if (sending) return@MarkupView
                sending = true
                model.act {
                    try {
                        model.mark(session, item, taken, strokes, note, context)
                        close()
                        // The words stand in the terminal then, and the person sends them there.
                        if (!session.dosi && !session.chats) ask()
                    } finally {
                        sending = false
                    }
                }
            }
        }
    }
}

/** What the canvas shows now. A page looks as the person has it, and the browser takes its picture itself. */
private suspend fun AppModel.picture(session: String, item: CanvasItem?, view: FileView): Bitmap? {
    if (item?.isPage == true) return view.picture()
    val bytes = if (item == null) canvas.files.browser(session) else canvas.files.content(session, item)
    return withContext(Dispatchers.Default) { runCatching { wholePicture(bytes) }.getOrNull() }
}

private suspend fun AppModel.mark(
    session: RuntimeSession,
    item: CanvasItem?,
    picture: Bitmap,
    strokes: List<MarkupStroke>,
    note: String,
    context: Context
) {
    val file = SentFiles.stage(context) { folder ->
        folder.resolve("markup.png").also { file ->
            file.outputStream().use { picture.marked(strokes).compress(Bitmap.CompressFormat.PNG, 100, it) }
            AgentPictures.prepare(context, file)
        }
    }
    try {
        val address = session.canvas?.browser?.address.takeIf { item == null }
        sessions.act(
            "canvas.mark",
            session,
            fields(
                "key" to (item?.key ?: CanvasPart.BROWSER.key),
                "pictures" to listOf(file.absolutePath),
                "address" to address,
                "note" to note
            )
        )
    } finally {
        SentFiles.discard(file)
    }
}
