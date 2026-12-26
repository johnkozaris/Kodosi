package com.kodosi.mobile.canvas.files

import android.content.Context
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.canvas.CanvasItem
import com.kodosi.mobile.canvas.marks.MarksCamera
import com.kodosi.mobile.canvas.marks.sight
import com.kodosi.mobile.runtime.PipeLink
import com.kodosi.mobile.runtime.PipeLinks
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.KodosiColors
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.ViewHost
import com.kodosi.mobile.ui.answer
import com.kodosi.mobile.ui.seen
import com.kodosi.mobile.ui.words
import java.io.IOException
import java.util.Base64
import kotlin.math.roundToInt
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.doubleOrNull

@Composable
internal fun DocumentView(
    model: AppModel,
    session: String,
    item: CanvasItem,
    modifier: Modifier,
    shown: (FileView) -> Unit
) {
    val context = LocalContext.current
    val preferences by model.preferences.state.collectAsStateWithLifecycle()
    val colors = KodosiTheme.colors
    val links = LocalLinkOpener.current
    val page = remember(session, item.key, item.view) {
        model.documents.acquire(context, session, item, links::open)
    }
    DisposableEffect(page) {
        shown(FileView(page::selected, page))
        onDispose {
            model.documents.release(page)
            shown(FileView())
        }
    }
    LifecycleResumeEffect(page) {
        page.resume()
        onPauseOrDispose { page.pause() }
    }
    if (page.stopped || page.problem != null) {
        Column(Modifier.padding(24.dp)) {
            ErrorNote(
                stringResource(
                    when (page.problem) {
                        ViewHost.Problem.OUTDATED -> R.string.webview_update
                        ViewHost.Problem.UNAVAILABLE -> R.string.file_unavailable
                        null -> R.string.document_stopped
                    }
                )
            )
            KodosiTextButton(stringResource(R.string.try_again), onClick = page::retry)
        }
        return
    }
    Column(modifier) {
        if (page.openFailed) {
            ErrorNote(stringResource(R.string.file_unavailable)) {
                KodosiTextButton(stringResource(R.string.try_again), onClick = page::resume)
            }
        }
        key(page.web) {
            AndroidView(
                factory = { page.web },
                modifier = Modifier.fillMaxSize(),
                update = {
                    page.look(colors, fields("pages" to preferences.documentPages, "dark" to preferences.documentDark))
                }
            )
        }
    }
}

internal class DocumentPages(
    private val context: Context,
    private val links: PipeLinks,
    private val scope: CoroutineScope,
    private val failure: (String) -> Unit
) {
    private data class Key(val session: String, val item: String, val kind: CanvasItem.View)
    private data class Entry(val page: DocumentPage, var expiry: Job? = null, var visible: Boolean = true)
    private val pages = LinkedHashMap<Key, Entry>(4, 0.75f, true)

    fun acquire(context: Context, session: String, item: CanvasItem, openLink: (String) -> Unit): DocumentPage {
        val key = Key(session, item.key, item.view ?: CanvasItem.View.TEXT)
        val entry = pages.getOrPut(key) {
            Entry(DocumentPage(this.context, scope, links.link(session, item.key), key.kind, failure))
        }
        entry.expiry?.cancel()
        entry.visible = true
        entry.page.bind(context, openLink)
        while (pages.size > 4) {
            val oldest = pages.entries.firstOrNull { !it.value.visible } ?: break
            oldest.value.expiry?.cancel()
            oldest.value.page.close()
            pages.remove(oldest.key)
        }
        return entry.page
    }

    fun release(page: DocumentPage) {
        val entry = pages.values.firstOrNull { it.page === page } ?: return
        entry.visible = false
        page.pause()
        page.unbind()
        entry.expiry = scope.launch {
            delay(5 * 60_000L)
            pages.entries.removeAll { it.value === entry }
            page.close()
        }
    }

    fun trim() {
        val iterator = pages.entries.iterator()
        while (iterator.hasNext()) {
            val entry = iterator.next().value
            if (!entry.visible) {
                entry.expiry?.cancel()
                entry.page.close()
                iterator.remove()
            }
        }
    }

    fun reset() {
        pages.values.forEach {
            it.expiry?.cancel()
            it.page.close()
        }
        pages.clear()
    }
}

internal class DocumentPage(
    context: Context,
    scope: CoroutineScope,
    private val link: PipeLink,
    private val kind: CanvasItem.View,
    private val failure: (String) -> Unit
) : ViewHost(context, scope, name = "document", bundle = "documents", sealed = true),
    MarksCamera {
    private var openLink: (String) -> Unit = {}
    var openFailed by mutableStateOf(false)
        private set
    private var live = false
    private var joining: Job? = null
    private var leaving: Job? = null
    private var left = CompletableDeferred<Unit>()
    private var preferences: JsonObject = fields()

    // A large file takes long to encode. The page gets what comes after it in the same order.
    private val scripts = Channel<suspend () -> String>(Channel.UNLIMITED)
    private val writing = scope.launch { for (script in scripts) call(script()) }

    /** The file is there to see. */
    private var shown = CompletableDeferred<Unit>(writing)

    init {
        link.onFrame = { frame ->
            scripts.trySend {
                withContext(Dispatchers.Default) { "deliver('${Base64.getEncoder().encodeToString(frame)}')" }
            }
        }
        link.onNews = { news ->
            when (news) {
                PipeLink.News.Open -> if (live) inOrder("attach()")

                is PipeLink.News.Lost -> inOrder("detach()")

                is PipeLink.News.Closed -> {
                    inOrder("detach()")
                    openFailed = live
                }
            }
        }
    }

    private fun inOrder(script: String) {
        scripts.trySend { script }
    }

    override fun options() = "kind: '${kind.name.lowercase()}', preferences: $preferences, " +
        "ready: () => tell('ready'), left: () => tell('left')"

    override fun receive(message: JsonObject) {
        if (message.string("type") == "ready") shown.complete(Unit)
        if (message.string("type") == "left") left.complete(Unit)
        if (message.string("type") != "frame") return
        message.string("data")?.takeIf { it.length <= 90_000_000 }?.let {
            runCatching { Base64.getDecoder().decode(it) }.getOrNull()?.let(link::send)
        }
    }

    override fun booted() = join()

    override fun unloaded() {
        shown = CompletableDeferred(writing)
        joining?.cancel()
        link.detach()
    }

    override fun reloaded(crashed: Boolean) {
        if (crashed) {
            failure(context.getString(R.string.document_reopened))
        } else if (!live) {
            web.onPause()
        }
    }

    override fun follow(address: String) = openLink(address)

    fun bind(context: Context, openLink: (String) -> Unit) {
        bind(context)
        this.openLink = openLink
    }

    override fun unbind() {
        super.unbind()
        openLink = {}
    }

    fun look(colors: KodosiColors, preferences: JsonObject) {
        restyle(colors)
        if (this.preferences != preferences) call("prefer($preferences)")
        this.preferences = preferences
    }

    fun resume() {
        if (closed) return
        leaving?.cancel()
        live = true
        if (!stopped) web.onResume()
        join()
    }

    fun pause() {
        if (closed || !live) return
        live = false
        joining?.cancel()
        leaving = scope.launch {
            save()
            link.detach()
            inOrder("detach()")
            if (!stopped) web.onPause()
        }
    }

    /** What was typed last is still on its way to the file. */
    private suspend fun save() {
        left = CompletableDeferred()
        inOrder("leave()")
        if (ready) withTimeoutOrNull(LEAVING_MILLIS) { left.await() }
    }

    private fun join() {
        if (!live || !ready || closed) return
        openFailed = false
        joining?.cancel()
        joining = scope.launch {
            try {
                link.open()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                openFailed = live && !closed
            }
        }
    }

    suspend fun selected(): String? = if (ready && !closed) web.words("documentHost.selection()", writing) else null

    override suspend fun top(): Int {
        shown.await()
        return (number("documentHost.top()") * number("devicePixelRatio")).roundToInt()
    }

    override suspend fun see(): JsonObject? {
        val top = top()
        // What the person typed last is in the picture, and no caret.
        save()
        web.answer("document.activeElement?.blur()", writing)
        return web.seen(from = top)?.sight(number("devicePixelRatio"))
    }

    private suspend fun number(script: String) =
        (web.answer(script, writing) as? JsonPrimitive)?.doubleOrNull ?: throw IOException("the page is gone")

    override fun close() {
        if (closed) return
        joining?.cancel()
        leaving?.cancel()
        writing.cancel()
        link.close()
        super.close()
    }

    private companion object {
        const val LEAVING_MILLIS = 3_000L
    }
}
