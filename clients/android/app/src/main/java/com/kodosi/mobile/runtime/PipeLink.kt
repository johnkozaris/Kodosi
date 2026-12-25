package com.kodosi.mobile.runtime

import com.kodosi.mobile.BuildConfig.KODOSI_FFI_BUSY
import com.kodosi.mobile.BuildConfig.KODOSI_FFI_OK
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/** A pipe to one thing of a session: a file, the browser, the screen or the chat. It opens again when it breaks. */
class PipeLink(
    private val commands: CommandSink,
    private val scope: CoroutineScope,
    val session: String,
    private val key: String,
    private val onClose: (PipeLink) -> Unit,
    /** Hears of each pipe that opens and closes. */
    private val watch: (pipe: String, open: Boolean) -> Unit = { _, _ -> }
) {
    sealed interface News {
        data object Open : News

        data class Lost(val reason: String?) : News

        /** The pipe is gone: its session left the list, or the link failed to renew. */
        data class Closed(val failed: Boolean) : News
    }

    var pipe: String? = null
        private set

    /** Frames go both ways. */
    private var isOpen = false
    private var recovering: Job? = null
    var onFrame: (ByteArray) -> Unit = {}
    var onNews: (News) -> Unit = {}

    suspend fun open() {
        detach()
        register()
    }

    private suspend fun register() {
        val opening = UuidV7.generate()
        pipe = opening
        try {
            commands.request("pipe.open", fields("sessionId" to session, "pipe" to opening, "key" to key))
            if (pipe == opening) watch(opening, true)
        } catch (failure: Exception) {
            // A newer pipe has taken the place of this one. How it goes is not told here.
            if (pipe == opening) {
                shut(opening)
                throw failure
            }
            if (failure is CancellationException) throw failure
        }
    }

    /** Opens another pipe, because something of this one is missing. */
    fun renew() {
        if (pipe == null) return
        detach()
        onNews(News.Lost(null))
        recovering = scope.launch(start = CoroutineStart.UNDISPATCHED) {
            try {
                register()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: Exception) {
                onNews(News.Lost(failure.message))
                onNews(News.Closed(failed = true))
            }
        }
    }

    /** Sends a whole frame. A [motion] can stay behind when the runtime is busy, because the next one says more. */
    fun send(frame: ByteArray, motion: Boolean = false): Boolean {
        val pipe = pipe?.takeIf { isOpen } ?: return false
        val result = commands.sendFrame(pipe, frame)
        if (result == KODOSI_FFI_OK) return true
        // Without this frame the two ends no longer agree.
        if (!motion || result != KODOSI_FFI_BUSY) renew()
        return false
    }

    fun receive(event: RuntimeEvent) {
        val pipe = pipe ?: return
        if (event.string("pipe") != pipe) return
        when (event.type) {
            "pipe.opened" -> {
                isOpen = true
                onNews(News.Open)
            }

            "pipe.lost" -> {
                isOpen = false
                onNews(News.Lost(event.string("message")))
            }

            "pipe.closed" -> {
                this.pipe = null
                isOpen = false
                watch(pipe, false)
                onNews(News.Closed(failed = false))
            }

            else -> event.untaken()
        }
    }

    private fun shut(current: String) {
        pipe = null
        isOpen = false
        watch(current, false)
        commands.send("pipe.close", fields("pipe" to current))
    }

    fun detach() {
        pipe?.let(::shut)
        recovering?.cancel()
        recovering = null
    }

    fun close() {
        detach()
        onFrame = {}
        onNews = {}
        onClose(this)
    }
}

/**
 * The links this device has open to sessions: documents and chats. A runtime event reaches each of them through here.
 */
class PipeLinks(private val commands: CommandSink, private val scope: CoroutineScope) {
    private val open = mutableSetOf<PipeLink>()

    fun link(session: String, key: String): PipeLink =
        PipeLink(commands, scope, session, key, onClose = { open.remove(it) }).also { open.add(it) }

    fun receive(event: RuntimeEvent) {
        open.toList().forEach { it.receive(event) }
    }

    fun receive(pipe: String, frame: ByteArray) {
        open.firstOrNull { it.pipe == pipe }?.run { onFrame(frame) }
    }

    fun closeAll() {
        open.toList().forEach(PipeLink::close)
    }
}
