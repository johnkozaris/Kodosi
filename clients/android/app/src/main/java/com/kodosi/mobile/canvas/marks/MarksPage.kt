package com.kodosi.mobile.canvas.marks

import android.content.Context
import android.util.Base64
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kodosi.mobile.AgentPictures
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.SentFiles
import com.kodosi.mobile.canvas.CanvasItem
import com.kodosi.mobile.canvas.CanvasPart
import com.kodosi.mobile.chat.draft.DraftPlace
import com.kodosi.mobile.chat.draft.MessageWords
import com.kodosi.mobile.notes.InkPage
import com.kodosi.mobile.runtime.PipeLink
import com.kodosi.mobile.runtime.decimal
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.flag
import com.kodosi.mobile.runtime.quietly
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.runtime.strings
import com.kodosi.mobile.runtime.value
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.ui.ViewReply
import java.io.IOException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/** Something on a canvas that people can draw on: a file, or else the browser. */
internal class MarkedThing(
    val session: RuntimeSession,
    val item: CanvasItem?,
    val title: String,
    val agent: String,
    val camera: MarksCamera,
    /** Runs once a question about the marks has gone out. */
    val sent: () -> Unit
) {
    val key = item?.key ?: CanvasPart.BROWSER.key

    /** The version of the file, or the page in the browser. */
    val shows = item?.let { fields("revision" to it.revision) }
        ?: fields("address" to session.canvas?.browser?.address.orEmpty())
}

/** How the person left the marks: the page under them goes on at [line], or where it was. */
internal class MarksEnd(val line: Double?, val drawn: Boolean, val waits: Boolean)

/** The page on which people mark a thing of a canvas. */
internal class MarksPage(
    context: Context,
    scope: CoroutineScope,
    private val model: AppModel,
    var thing: MarkedThing,
    /** The person opened it. Else somebody draws there. */
    private val asked: Boolean,
    private val ended: (MarksPage, MarksEnd) -> Unit
) : InkPage(context, scope, name = "marks") {
    private val session = thing.session.id
    private val words = DraftPlace.marks(session, thing.key)
    private val link = model.links.link(session, "sheet:${thing.key}")

    private var drawn by mutableStateOf(false)
    private var bar by mutableStateOf<Int?>(null)

    /** There is something to see on it, or why there is nothing, so it can lie over the thing. */
    val covers get() = stopped || problem != null || (drawn && bar != null)

    /** Where the thing begins, below its own bar. */
    val top get() = bar ?: 0

    init {
        link.onFrame = { deliver(it.decodeToString()) }
        link.onNews = { if (it == PipeLink.News.Open) call("attach()") }
    }

    /** This thing lies under it now. */
    fun over(thing: MarkedThing) {
        this.thing = thing
        scope.launch { quietly { bar = thing.camera.top() } }
    }

    override fun options() = listOf(
        super.options(),
        "title: ${JsonPrimitive(thing.title)}, agent: ${JsonPrimitive(thing.agent)}, asked: $asked",
        "marked: ${thing.session.canvas?.marks.orEmpty().any { it.key == thing.key }}",
        """ready: () => tell("ready"), typed: words => tell("typed", words)""",
        """see: () => ask("see"), part: line => ask("part", { line }), ask: question => ask("ask", question)""",
        """close: (line, drawn, waits) => tell("close", { line, drawn, waits })"""
    ).joinToString()

    override fun booted() {
        super.booted()
        scope.launch {
            quietly {
                val kept = model.commands.request("draft.read", fields("place" to words)).value<MessageWords>("draft")
                if (kept.text.isNotEmpty()) call("write(${JsonPrimitive(kept.text)})")
            }
        }
        scope.launch { quietly { link.open() } }
    }

    override fun unloaded() {
        super.unloaded()
        drawn = false
        link.detach()
    }

    override fun receive(message: JsonObject) {
        val text = message.string("data").orEmpty()
        val said = message["data"] as? JsonObject
        when (message.string("type")) {
            "ready" -> drawn = true
            "frame" -> link.send(text.encodeToByteArray())
            "typed" -> model.commands.send("draft.save", fields("place" to words, "draft" to MessageWords(text).json))
            "close" -> said?.run { ended(this@MarksPage, MarksEnd(decimal("line"), flag("drawn"), flag("waits"))) }
            else -> super.receive(message)
        }
    }

    override fun request(message: JsonObject, reply: ViewReply) {
        val question = message["data"] as? JsonObject ?: fields()
        scope.launch {
            var answer: JsonElement? = null
            try {
                model.runAction {
                    answer = when (message.string("type")) {
                        "see" -> see()
                        "part" -> question.decimal("line")?.let { thing.camera.part(it) }
                        "ask" -> ask(question)
                        else -> null
                    }
                }
            } finally {
                // The thing can go while it makes its picture.
                reply.send((answer ?: JsonNull).toString())
            }
        }
    }

    private suspend fun see(): JsonObject {
        val seen = try {
            thing.camera.see()
        } catch (_: IOException) {
            null
        } ?: AgentPictures.unreadable(context)
        val size = listOf("width", "height", "whole").associateWith { seen[it] ?: JsonNull }
        return fields("place" to JsonObject(size + ("shows" to thing.shows)), "picture" to seen["picture"])
    }

    /** Gives what people marked to who works there: the agent of the session, or Dosi. */
    private suspend fun ask(question: JsonObject): JsonPrimitive {
        val files = SentFiles.stage(context) { folder ->
            question.strings("pictures").mapIndexed { index, picture ->
                folder.resolve("marks-$index.png").also {
                    it.writeBytes(Base64.decode(picture, Base64.DEFAULT))
                    if (!AgentPictures.prepare(context, it)) AgentPictures.unreadable(context)
                }
            }
        }
        try {
            val about = fields("key" to thing.key, "pictures" to files.map { it.absolutePath })
            model.sessions.act("canvas.mark", thing.session, question + about)
        } finally {
            SentFiles.discard(files)
        }
        thing.sent()
        return JsonPrimitive(true)
    }

    /** Puts it away. The page says when it is done. */
    override fun dismiss() {
        if (ready) super.dismiss() else ended(this, MarksEnd(null, drawn = false, waits = false))
    }

    override fun close() {
        super.close()
        link.close()
    }
}
