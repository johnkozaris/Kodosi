package com.kodosi.mobile.sessions

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.delete
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kodosi.mobile.BuildConfig
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.Ffi
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.TerminalLink
import com.kodosi.mobile.runtime.TerminalRuntime
import com.kodosi.mobile.runtime.UuidV7
import com.kodosi.mobile.runtime.number
import com.kodosi.mobile.runtime.string
import java.nio.ByteBuffer
import java.util.Base64
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

data class Viewport(val cols: Int, val rows: Int, val cellWidth: Int, val cellHeight: Int)

interface TerminalWords {
    val fellBehind: String
    val inputTooLarge: String
    val couldNotConnect: String
    val invalidControl: String
}

// This isn't a composer draft. Even ordinary terminal text can be a password.
internal class InterruptedTyping {
    val words = TextFieldState()
    var reviewing by mutableStateOf(false)
    var pasting by mutableStateOf(false)
    private var ended = false

    fun add(text: String?, backspace: Boolean) {
        if (ended || reviewing || pasting) return
        val before = words.text
        when {
            backspace && before.isNotEmpty() -> words.edit {
                delete(Character.offsetByCodePoints(before, before.length, -1), before.length)
            }

            // Never join separate commands, or try to reconstruct a control sequence.
            text == null -> ended = before.isNotEmpty()

            text.length > LIMIT - before.length || !plainLine(text) -> {
                words.clearText()
                ended = true
            }

            else -> words.edit { append(text) }
        }
    }

    companion object {
        private const val LIMIT = 4096

        fun plainLine(text: CharSequence) = text.length <= LIMIT &&
            text.none { it.isISOControl() || it == '\u2028' || it == '\u2029' }
    }
}

class TerminalConnection(
    val sessionId: String,
    private val runtime: TerminalRuntime,
    private val commands: CommandSink,
    private val store: SessionStore,
    private val scope: CoroutineScope,
    private val words: TerminalWords
) {
    sealed interface State {
        data object Connecting : State

        data object Rendered : State

        data class Closed(val reason: String?) : State

        data class Failed(val message: String) : State
    }

    val kernel = TerminalKernel()
    val state: StateFlow<State>
        field = MutableStateFlow<State>(State.Connecting)

    // The screen is of a stream that ended, so what the person sees can differ from what the session asks now: nothing
    // goes to the session until the terminal is live again.
    val showsKeptScreen: StateFlow<Boolean>
        field = MutableStateFlow(false)

    internal val interrupted: StateFlow<InterruptedTyping?>
        field = MutableStateFlow<InterruptedTyping?>(null)

    @Volatile
    var onChange: () -> Unit = {}

    @Volatile
    private var link: Link? = null

    @Volatile
    private var incarnation = ""
    private var owner: String? = null
    private var host: String? = null
    private val accountEpoch = commands.accountEpoch

    @Volatile
    private var holdsScreen = false
    private var opening: Job? = null
    private var restored = false
    private var focus: String? = null
    private var clipboardRequest: Any? = null
    private var focused = false
    private var focusRetried = false

    private var acted = true
    private var focusReturning = false
    private var viewport: Viewport? = null
    private var sizedTo: Viewport? = null
    private var resizing: Job? = null
    private var surfaceGeneration = 0L
    private data class Input(
        val bytes: ByteArray,
        val link: Link,
        val incarnation: String,
        val visit: Long,
        val accepted: CompletableDeferred<Boolean>?
    )

    private val input = Channel<Input>(INPUT_CAPACITY)
    private val lastKey = AtomicReference<Input?>()

    @Volatile
    private var shown = false

    @Volatile
    private var visit = 0L
    private var acceptsFocus = true

    init {
        scope.launch(Dispatchers.Default) {
            for (input in input) {
                val accepted = deliver(input)
                if (accepted) lastKey.compareAndSet(input, null)
                input.accepted?.complete(accepted)
            }
        }
    }

    fun show(visible: Boolean) {
        if (shown == visible) return
        shown = visible
        if (visible) {
            refresh()
        } else {
            endTyping()
            forgetText()
            blur()
        }
    }

    fun refresh() {
        val session = store.session(sessionId)
        if (session == null || !session.canOpen || !sameTerminal(session)) {
            link?.let(::leave)
            forgetText()
            dropScreen()
            if (session == null || !session.canOpen || commands.accountEpoch != accountEpoch) return
        }
        if (!session.canControl || session.waitsForConnection) endTyping()
        if (!keepsScreenOf(session)) dropScreen()
        if (link == null && shown && session.isConnected) connect(session)
        if (shown && acceptsFocus && session.canControl && restored && focus == null && !focused) requestFocus()
    }

    fun inputFocus(on: Boolean) {
        acceptsFocus = on
        if (on) {
            refresh()
        } else {
            endTyping()
            forgetText()
            blur()
        }
    }

    fun act() {
        acted = true
        if (focused && focus == null) requestFocus() else refresh()
    }

    fun setViewport(next: Viewport) {
        if (viewport == next) return
        viewport = next
        surfaceGeneration++
        scheduleResize()
    }

    fun send(bytes: ByteArray): Boolean = enqueue(bytes, null)

    // An IME can start a word against the kept screen and commit it only after the link returns.
    internal fun composing() {
        if (shown && acceptsFocus && inputLink() == null) pauseTyping()
    }

    fun type(bytes: ByteArray?, text: String? = null, backspace: Boolean = false) {
        if (!shown || !acceptsFocus || bytes?.isEmpty() == true) return
        if (bytes != null && enqueue(bytes, null, typing = true)) return
        val held = pauseTyping()
        val session = store.session(sessionId) ?: return
        if (sameTerminal(session) && session.canOpen) held.add(text, backspace)
    }

    private fun pauseTyping() = interrupted.value ?: InterruptedTyping().also { interrupted.value = it }

    internal suspend fun paste(held: InterruptedTyping): Boolean {
        if (held !== interrupted.value || !held.reviewing || held.pasting) return false
        if (!acceptsFocus || state.value != State.Rendered) return false
        val text = held.words.text
        if (text.isEmpty() || !InterruptedTyping.plainLine(text)) return false
        val bytes = kernel.encodePaste(text.toString()) ?: return false
        held.pasting = true
        try {
            if (!submit(bytes, held)) return false
        } finally {
            held.pasting = false
        }
        if (held === interrupted.value) {
            if (held.reviewing) resume(held) else forgetText()
        }
        return true
    }

    internal fun resume(held: InterruptedTyping) {
        if (held !== interrupted.value || held.pasting) return
        held.reviewing = false
        held.words.clearText()
        interrupted.value = null
        act()
    }

    private fun forgetText() {
        val held = interrupted.value ?: return
        held.reviewing = false
        if (held.words.text.isEmpty() && !held.pasting) return
        held.words.clearText()
        interrupted.value = InterruptedTyping()
    }

    private fun endTyping() {
        // A stall or a change of focus can end this run of keys without replacing the link.
        visit++
        // An in-flight key might already have reached the host. Stop the suffix, but never offer that key again.
        if (lastKey.getAndSet(null) != null) pauseTyping()
        interrupted.value?.reviewing = false
    }

    suspend fun submit(bytes: ByteArray): Boolean = submit(bytes, null)

    private suspend fun submit(bytes: ByteArray, reviewed: InterruptedTyping?): Boolean {
        val accepted = CompletableDeferred<Boolean>()
        return enqueue(bytes, accepted, reviewed = reviewed) && accepted.await()
    }

    internal fun fitsInput(size: Int): Boolean {
        if (size <= BuildConfig.TERMINAL_INPUT_MAX_BYTES) return true
        commands.onFailure(words.inputTooLarge)
        return false
    }

    internal val canPaste: Boolean get() = state.value == State.Rendered && interrupted.value == null &&
        inputLink() != null

    private fun inputLink(): Link? {
        val current = link ?: return null
        val status = state.value
        val session = store.session(sessionId) ?: return null
        if ((status != State.Connecting && status != State.Rendered) || !shown || !current.active ||
            showsKeptScreen.value || !session.canControl || session.waitsForConnection || !sameTerminal(session)
        ) {
            return null
        }
        return current
    }

    private fun enqueue(
        bytes: ByteArray,
        accepted: CompletableDeferred<Boolean>?,
        typing: Boolean = false,
        reviewed: InterruptedTyping? = null
    ): Boolean {
        if (bytes.isEmpty() || interrupted.value !== reviewed) return false
        val current = inputLink() ?: return false
        if (!fitsInput(bytes.size)) return false
        val next = Input(bytes, current, incarnation, visit, accepted)
        if (typing) lastKey.set(next)
        if (input.trySend(next).isFailure) {
            fail(current, words.fellBehind)
            return false
        }
        kernel.scroll(0)
        return true
    }

    fun clipboardReader(): ((String) -> Boolean)? {
        val current = link ?: return null
        val stamp = incarnation
        if (!shown || !focused || !acceptsFocus || interrupted.value != null) return null
        val request = Any()
        clipboardRequest = request
        return { text ->
            if (clipboardRequest === request && link === current && incarnation == stamp &&
                shown && focused && acceptsFocus && store.session(sessionId)?.canControl == true
            ) {
                clipboardRequest = null
                val encoded = Base64.getEncoder().encodeToString(text.encodeToByteArray())
                send("\u001b]52;c;$encoded\u0007".encodeToByteArray())
            } else {
                false
            }
        }
    }

    fun retry() {
        link?.let(::leave)
        state.value = State.Connecting
        open()
        refresh()
    }

    private fun sameTerminal(session: RuntimeSession): Boolean = session.id == sessionId &&
        commands.accountEpoch == accountEpoch &&
        session.incarnationId == incarnation && session.ownerUserId == owner && session.hostDeviceId == host

    fun keepsScreenOf(session: RuntimeSession): Boolean = holdsScreen && session.canOpen && sameTerminal(session)

    fun park() {
        show(false)
        onChange = {}
        // Canvas covers the view, but the same session is still being watched.
        if (store.watching == sessionId) return
        link?.let(::leave)
        acted = true
        state.value = State.Connecting
    }

    fun close() {
        opening?.cancel()
        opening = null
        show(false)
        link?.let(::leave)
        interrupted.value = null
        input.close()
        kernel.close()
        dropScreen()
    }

    private fun dropScreen() {
        holdsScreen = false
        showsKeptScreen.value = false
    }

    private fun open() {
        if (opening != null) return
        val session = store.session(sessionId)
        if (session == null || !session.canOpen) return
        opening = scope.launch {
            store.open(sessionId).failure?.let { state.value = State.Failed(it) }
            opening = null
        }
    }

    private fun connect(session: RuntimeSession) {
        val next = Link(UuidV7.generate(), TerminalLink.nextGeneration())
        link = next
        incarnation = session.incarnationId
        owner = session.ownerUserId
        host = session.hostDeviceId
        restored = false
        focused = false
        focus = null
        sizedTo = null
        state.value = State.Connecting
        scope.launch {
            for (wait in CONNECT_BACKOFF_MS + listOf(0L)) {
                if (link !== next) return@launch
                val result = runtime.connect(sessionId, next)
                when {
                    result == Ffi.OK -> return@launch

                    result == Ffi.BUSY && wait > 0 -> delay(wait)

                    else -> {
                        fail(next, words.couldNotConnect)
                        return@launch
                    }
                }
            }
        }
    }

    private fun leave(current: Link) {
        blur()
        current.active = false
        endTyping()
        current.ready.complete(false)
        runtime.disconnect(sessionId, current)
        if (link === current) link = null
        restored = false
        resizing?.cancel()
        showsKeptScreen.value = holdsScreen
    }

    private fun fail(failed: Link, message: String) {
        if (link !== failed) return
        leave(failed)
        state.value = State.Failed(message)
    }

    private fun changed() = onChange()

    private fun requestFocus() {
        val current = link ?: return
        val request = UuidV7.generate()
        focus = request
        focusReturning = !acted
        val returning = if (focusReturning) mapOf("returning" to JsonPrimitive(true)) else emptyMap()
        val result = commands.send(
            "session.focus",
            identity(current) + mapOf("requestId" to JsonPrimitive(request)) + returning
        )
        if (result != Ffi.OK) focus = null
    }

    private fun blur() {
        clipboardRequest = null
        val current = link ?: return
        if (!focused && focus == null) return
        focused = false
        focus = null
        focusRetried = false
        commands.send("session.blur", identity(current))
    }

    private fun identity(current: Link): Map<String, JsonElement> = mapOf(
        "sessionId" to JsonPrimitive(sessionId),
        "clientId" to JsonPrimitive(current.subscriptionId),
        "subscriptionGeneration" to JsonPrimitive(current.generation),
        "expectedRuntimeIncarnationId" to JsonPrimitive(incarnation)
    )

    private fun scheduleResize() {
        resizing?.cancel()
        resizing = scope.launch {
            delay(RESIZE_SETTLE_MS)
            resize()
        }
    }

    private fun resize() {
        val current = link ?: return
        val size = viewport ?: return
        if (!focused || sizedTo == size || store.session(sessionId)?.canControl != true) return
        sizedTo = size
        commands.send(
            "session.resize",
            mapOf(
                "sessionId" to JsonPrimitive(sessionId),
                "cols" to JsonPrimitive(size.cols),
                "rows" to JsonPrimitive(size.rows),
                "widthPixels" to JsonPrimitive(size.cols * size.cellWidth),
                "heightPixels" to JsonPrimitive(size.rows * size.cellHeight),
                "cellWidthPixels" to JsonPrimitive(size.cellWidth),
                "cellHeightPixels" to JsonPrimitive(size.cellHeight),
                "surfaceGeneration" to JsonPrimitive(surfaceGeneration),
                "expectedRuntimeIncarnationId" to JsonPrimitive(incarnation),
                "subscriptionId" to JsonPrimitive(current.subscriptionId),
                "subscriptionGeneration" to JsonPrimitive(current.generation)
            )
        )
    }

    private suspend fun deliver(input: Input): Boolean {
        if (!input.link.ready.await()) return false
        for (wait in INPUT_BACKOFF_MS + listOf(0L)) {
            if (link !== input.link || !input.link.active || incarnation != input.incarnation ||
                commands.accountEpoch != accountEpoch ||
                !shown || visit != input.visit
            ) {
                return false
            }
            val result = runtime.input(sessionId, input.incarnation, input.link, input.bytes)
            if (result == Ffi.OK) return true
            if (result != Ffi.BUSY || wait == 0L) break
            delay(wait)
        }
        // Invalidate the rest of this input stream before the worker reads the next key.
        input.link.active = false
        scope.launch { fail(input.link, words.fellBehind) }
        return false
    }

    private fun control(current: Link, fields: JsonObject) {
        if (link !== current) return
        val type = fields.string("type")
        when (type) {
            "term.closed" -> {
                leave(current)
                // The app's streams end in the background, and such a terminal connects again when it shows.
                state.value = if (shown) State.Closed(fields.string("reason")) else State.Connecting
            }

            "term.focusApplied", "term.focusRejected" -> {
                if (fields.string("requestId") != focus) return
                focus = null
                if (type == "term.focusApplied") {
                    focused = true
                    focusRetried = false
                    if (focusReturning && acted) requestFocus() else acted = false
                    scheduleResize()
                } else if (!focusRetried) {
                    focusRetried = true
                    requestFocus()
                }
            }

            "term.resizeRejected" -> sizedTo = null
        }
    }

    private inner class Link(override val subscriptionId: String, override val generation: Long) : TerminalLink {
        val ready = CompletableDeferred<Boolean>()
        private var checkpointInstalled = false
        private var connected = false

        @Volatile
        var active = true

        private fun render() {
            if (link !== this || !active || !checkpointInstalled || !connected) return
            restored = true
            showsKeptScreen.value = false
            state.value = State.Rendered
            refresh()
            ready.complete(true)
        }

        override fun onData(sequence: Long, bytes: ByteBuffer) {
            if (!active) return
            if (kernel.write(bytes, sequence) == TerminalKernel.OK) {
                changed()
            } else {
                active = false
                holdsScreen = false
                scope.launch { fail(this@Link, words.fellBehind) }
            }
        }

        override fun onControl(json: ByteArray) {
            if (!active) return
            val fields = runCatching {
                RuntimeJson.parseToJsonElement(json.decodeToString()) as? JsonObject
            }.getOrNull()
            if (fields == null) {
                scope.launch { fail(this@Link, words.invalidControl) }
                return
            }
            if (fields.string("type") == "term.resize") {
                val rows = fields.number("rows")
                val cols = fields.number("cols")
                val at = fields.number("atSequence")
                val applied = rows != null && cols != null && at != null &&
                    kernel.resize(
                        at,
                        rows.toInt(),
                        cols.toInt(),
                        fields.number("cellWidthPixels")?.toInt() ?: 0,
                        fields.number("cellHeightPixels")?.toInt() ?: 0
                    ) == TerminalKernel.OK
                if (applied) changed() else scope.launch { fail(this@Link, words.fellBehind) }
                return
            }
            scope.launch { control(this@Link, fields) }
        }

        override fun onCheckpoint(
            nextSequence: Long,
            rows: Int,
            cols: Int,
            console: Boolean,
            snapshot: ByteBuffer
        ): Int {
            if (!active) return Ffi.STALE_SUBSCRIPTION
            if (kernel.install(snapshot, nextSequence, rows, cols, console) != TerminalKernel.OK) {
                return Ffi.CHECKPOINT_REJECTED
            }
            holdsScreen = true
            changed()
            scope.launch {
                checkpointInstalled = true
                render()
            }
            return Ffi.OK
        }

        override fun onConnectResult(result: Int) {
            scope.launch {
                if (result == Ffi.OK) {
                    connected = true
                    render()
                } else {
                    fail(this@Link, words.couldNotConnect)
                }
            }
        }
    }

    private companion object {
        val CONNECT_BACKOFF_MS = listOf(5L, 10L, 20L, 40L)
        val INPUT_BACKOFF_MS = listOf(5L, 10L, 20L, 40L, 80L, 160L)
        const val RESIZE_SETTLE_MS = 25L
        const val INPUT_CAPACITY = 256
    }
}
