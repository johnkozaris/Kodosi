package com.kodosi.mobile.notes

import android.content.Context
import android.graphics.Rect
import android.util.Base64
import android.view.InputDevice
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kodosi.mobile.reachOnyx
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.flag
import com.kodosi.mobile.runtime.number
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.ui.ViewHost
import com.kodosi.mobile.ui.ViewReply
import com.kodosi.mobile.ui.copyText
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/** What the app does for a page as long as the person has it open. */
internal class NotesActions(
    val lower: () -> Unit,
    /** Opens the chat of a session, or of Dosi without one. Null where the app shows no chats. */
    val openChat: ((session: String?, NotesDraft?, ViewReply) -> Unit)?,
    val newSession: (() -> Unit)?,
    val share: (String) -> Unit,
    val openUrl: (String) -> Unit,
    val dialogs: NotesDialogs
)

/** The page of the notebook in its web view, and what the two say to each other. */
internal class NotesPage(
    context: Context,
    scope: CoroutineScope,
    private val send: (String) -> Unit,
    private val gone: (NotesPage) -> Unit
) : ViewHost(context, scope, name = "notes", bundle = "notes", zoom = 100) {
    var actions: NotesActions? = null
    var shown = false
        private set
    var hasOverlay by mutableStateOf(false)
        private set
    private var leaving: Job? = null
    private var stroke = 0

    // A visual state callback can outlive the layer that requested it.
    fun nextStroke(): Int = ++stroke

    val stylus = InputDevice.getDeviceIds().any {
        InputDevice.getDevice(it)?.supportsSource(InputDevice.SOURCE_STYLUS) == true
    }
    val onyx = stylus && reachOnyx()
    var paper = false
        set(value) {
            if (field == value) return
            field = value
            layer?.updatePrediction()
        }
    var textScale = context.resources.configuration.fontScale
        set(value) {
            if (field == value) return
            field = value
            call("rescale($value)")
        }

    var ink: InkState? = null
        private set
    var layer: InkLayer? = null

    override fun options() = listOfNotNull(
        "scale: $textScale",
        """close: () => tell("close")""",
        """overlay: open => tell("overlay", open)""",
        """copy: text => tell("copy", text)""",
        """openChat: (session, draft) => ask("openChat", {session, ...draft})""".takeIf { actions?.openChat != null },
        """newSession: () => tell("newSession")""".takeIf { actions?.newSession != null },
        """share: ({text}) => tell("share", text)""",
        """openUrl: url => tell("openUrl", url)""",
        """pickFile: most => ask("pickFile", most)""",
        """readClipboardImage: () => ask("readClipboardImage")""",
        """importMarkdown: most => ask("importMarkdown", most)""",
        """saveFile: file => tell("saveFile", file)""",
        """ink: { penFirst: $onyx, update: state => tell("ink", state) }""".takeIf { stylus }
    ).joinToString()

    override fun receive(message: JsonObject) {
        val text = message.string("data")
        when (message.string("type")) {
            "frame" -> text?.let(send)

            "close" -> actions?.lower()

            "newSession" -> actions?.newSession?.invoke()

            "overlay" -> hasOverlay = shown && message.flag("data")

            "copy" -> text?.let { context.copyText(it) }

            "share" -> text?.let { actions?.share(it) }

            "openUrl" -> text?.let { actions?.openUrl(it) }

            "saveFile" -> (message["data"] as? JsonObject)?.let(::save)

            "left" -> if (leaving != null) close()

            "ink" -> {
                ink = if (shown) text?.let(InkState::of) else null
                layer?.inked()
            }
        }
    }

    private fun save(file: JsonObject) {
        val name = file.string("name") ?: return
        val data = file.string("data") ?: return
        runCatching { Base64.decode(data, Base64.DEFAULT) }.getOrNull()?.let { actions?.dialogs?.saveFile(name, it) }
    }

    override fun request(message: JsonObject, reply: ViewReply) {
        val actions = actions ?: return reply.send("null")
        val most = message.number("data")?.toInt() ?: 0
        when (message.string("type")) {
            "openChat" -> {
                val asked = message["data"] as? JsonObject ?: return reply.send("null")
                val draft = asked.string("text")?.let { NotesDraft(it, asked.string("ink")) }
                actions.openChat?.invoke(asked.string("session"), draft, reply) ?: reply.send("null")
            }

            "pickFile" -> actions.dialogs.attachFiles(most, reply)

            "importMarkdown" -> actions.dialogs.importNotes(most, reply)

            "readClipboardImage" -> scope.launch { reply.send(NotesFiles(context).clipboardPicture()) }

            else -> reply.send("null")
        }
    }

    private fun clearInk() {
        ink = null
        layer?.inked()
    }

    override fun unloaded() {
        hasOverlay = false
        clearInk()
    }

    fun dismiss() = call("dismiss()")

    fun penDown(x: Float, y: Float) = call("pen.down($x, $y)")

    fun penUp(number: Int, flat: String, straight: Boolean, erasing: Boolean, panel: Rect?) {
        val target = layer
        call("pen.up([$flat], $straight, $erasing)") { result ->
            if (target == null || layer !== target) return@call
            val erased = if (result?.startsWith("[") == true) {
                InkState.rect(RuntimeJson.parseToJsonElement(result))
            } else {
                null
            }
            target.applied(number, panel, result == "true", erased)
        }
    }

    fun penCancel() = call("pen.cancel()")

    override fun booted() {
        if (shown) call("show()")
    }

    override fun reloaded(crashed: Boolean) {
        if (leaving != null) close()
    }

    fun deliver(message: String) = call("deliver(${JsonPrimitive(message)})")

    fun show() {
        if (shown) return
        shown = true
        layer?.inked()
        call("show()")
    }

    fun hide() {
        if (!shown) return
        shown = false
        unloaded()
        call("hide()")
    }

    fun leave() {
        if (closed || leaving != null) return
        actions = null
        hide()
        unbind()
        if (!ready) return close()
        leaving = scope.launch {
            delay(LEAVE_MILLIS)
            close()
        }
        call("afterSaves(() => notesNative.postMessage('{\"type\":\"left\"}'))")
    }

    fun abandon() {
        actions?.lower()
        close()
    }

    override fun close() {
        if (closed) return
        leaving?.cancel()
        super.close()
        gone(this)
    }
}

private const val LEAVE_MILLIS = 2_000L
