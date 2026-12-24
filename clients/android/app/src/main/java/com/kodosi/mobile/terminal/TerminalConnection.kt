package com.kodosi.mobile.terminal

import com.kodosi.mobile.BuildConfig
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.Ffi
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.TerminalLink
import com.kodosi.mobile.runtime.TerminalRuntime
import com.kodosi.mobile.runtime.UuidV7
import com.kodosi.mobile.runtime.Words
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.number
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.sessions.SessionStore
import java.nio.ByteBuffer
import java.util.Base64
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject

/** One session's terminal on this phone: its stream, what the screen shows of it, and what goes back to the session. */
class TerminalConnection(
    val sessionId: String,
    private val runtime: TerminalRuntime,
    private val commands: CommandSink,
    private val store: SessionStore,
    private val scope: CoroutineScope,
    private val words: Words
) {
    sealed interface State {
        data object Connecting : State

        data object Rendered : State

        data class Closed(val reason: String?) : State

        data class Failed(val message: String) : State
    }

    /** An ID can come back for another process, person or computer. Then it is another terminal. */
    private data class Terminal(val incarnation: String, val owner: String?, val host: String?) {
        constructor(session: RuntimeSession) : this(session.incarnationId, session.ownerUserId, session.hostDeviceId)
    }

    val kernel = TerminalKernel()
    val state: StateFlow<State>
        field = MutableStateFlow<State>(State.Connecting)

    // The screen is of a stream that ended, so what the person sees can differ from what the session asks now: nothing
    // goes to the session until the terminal is live again.
    val showsKeptScreen: StateFlow<Boolean>
        field = MutableStateFlow(false)

    @Volatile
    private var holdsScreen = false

    @Volatile
    var onChange: () -> Unit = {}

    private val accountEpoch = commands.accountEpoch

    /** The one that the screen and the words are of. */
    private var terminal: Terminal? = null

    @Volatile
    private var link: Link? = null
    private var opening: Job? = null
    private var clipboardRequest: Any? = null

    /** The person looks at the terminal. */
    @Volatile
    private var shown = false

    /** What they type is for the terminal, and not for a field over it. */
    private var acceptsFocus = true

    private val typing = TerminalTyping(scope)
    private val focus = TerminalFocus { command, said -> link?.tell(command, said) == true }
    private val size = TerminalSize(scope, ::askSize)

    internal val interrupted: StateFlow<InterruptedTyping?> get() = typing.interrupted

    fun show(visible: Boolean) {
        if (shown == visible) return
        shown = visible
        if (visible) refresh() else rest()
    }

    fun inputFocus(on: Boolean) {
        acceptsFocus = on
        if (on) refresh() else rest()
    }

    /** The person types somewhere else now. */
    private fun rest() {
        typing.end()
        typing.forgetWords()
        giveKeyboard()
    }

    fun refresh() {
        val session = store.session(sessionId)
        if (session == null || !session.canOpen || !sameTerminal(session)) {
            link?.let(::leave)
            typing.forgetWords()
            dropScreen()
            if (session == null || !session.canOpen || commands.accountEpoch != accountEpoch) return
        }
        if (!session.canControl) typing.end()
        if (!keepsScreenOf(session)) dropScreen()
        if (link == null && shown && session.isConnected) connect(session)
        if (shown && acceptsFocus && session.canControl && link?.restored == true && focus.isIdle) focus.ask()
    }

    fun act() {
        if (focus.act()) focus.ask() else refresh()
    }

    fun setViewport(next: Viewport) = size.fit(next)

    fun send(bytes: ByteArray): Boolean = enqueue(bytes, null)

    // An IME can start a word against the kept screen and commit it only after the link returns.
    internal fun composing() {
        if (shown && acceptsFocus && inputLink() == null) typing.pause()
    }

    fun type(bytes: ByteArray?, text: String? = null, backspace: Boolean = false) {
        if (!shown || !acceptsFocus || bytes?.isEmpty() == true) return
        if (bytes != null && enqueue(bytes, null, key = true)) return
        val held = typing.pause()
        val session = store.session(sessionId) ?: return
        if (sameTerminal(session) && session.canOpen) held.add(text, backspace)
    }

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
            if (held.reviewing) resume(held) else typing.forgetWords()
        }
        return true
    }

    internal fun resume(held: InterruptedTyping) {
        if (typing.resume(held)) act()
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
        val takesInput = (status == State.Connecting || status == State.Rendered) && shown && current.active &&
            !showsKeptScreen.value && session.canControl && sameTerminal(session)
        return current.takeIf { takesInput }
    }

    private fun enqueue(
        bytes: ByteArray,
        accepted: CompletableDeferred<Boolean>?,
        key: Boolean = false,
        reviewed: InterruptedTyping? = null
    ): Boolean {
        if (bytes.isEmpty() || interrupted.value !== reviewed) return false
        val current = inputLink() ?: return false
        if (!fitsInput(bytes.size)) return false
        if (!typing.put(bytes, current, key, accepted)) {
            fail(current, words.fellBehind)
            return false
        }
        kernel.scroll(0)
        return true
    }

    fun clipboardReader(): ((String) -> Boolean)? {
        val current = link ?: return null
        if (!shown || !focus.held || !acceptsFocus || interrupted.value != null) return null
        val request = Any()
        clipboardRequest = request
        return { text ->
            if (clipboardRequest === request && link === current && shown && focus.held && acceptsFocus &&
                store.session(sessionId)?.canControl == true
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

    private fun sameTerminal(session: RuntimeSession): Boolean =
        commands.accountEpoch == accountEpoch && Terminal(session) == terminal

    fun keepsScreenOf(session: RuntimeSession): Boolean = holdsScreen && session.canOpen && sameTerminal(session)

    fun park() {
        show(false)
        onChange = {}
        // Canvas covers the view, but the same session is still being watched.
        if (store.watching == sessionId) return
        link?.let(::leave)
        focus.act()
        state.value = State.Connecting
    }

    fun close() {
        opening?.cancel()
        opening = null
        show(false)
        link?.let(::leave)
        typing.close()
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
        val next = Link(UuidV7.generate(), TerminalLink.nextGeneration(), session.incarnationId)
        link = next
        terminal = Terminal(session)
        focus.reset()
        size.forget()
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
        giveKeyboard()
        current.active = false
        typing.end()
        current.live.complete(false)
        runtime.disconnect(sessionId, current)
        link = null
        size.stop()
        showsKeptScreen.value = holdsScreen
    }

    private fun fail(failed: Link, message: String) {
        if (link !== failed) return
        leave(failed)
        state.value = State.Failed(message)
    }

    private fun giveKeyboard() {
        clipboardRequest = null
        focus.give()
    }

    private fun askSize(size: Viewport, surface: Long): Boolean {
        val current = link ?: return false
        if (!focus.held || store.session(sessionId)?.canControl != true) return false
        current.tell(
            "session.resize",
            fields(
                "cols" to size.cols,
                "rows" to size.rows,
                "widthPixels" to size.cols * size.cellWidth,
                "heightPixels" to size.rows * size.cellHeight,
                "cellWidthPixels" to size.cellWidth,
                "cellHeightPixels" to size.cellHeight,
                "surfaceGeneration" to surface
            )
        )
        return true
    }

    private fun control(current: Link, fields: JsonObject) {
        if (link !== current) return
        when (fields.string("type")) {
            "term.closed" -> {
                leave(current)
                // The app's streams end in the background, and such a terminal connects again when it shows.
                state.value = if (shown) State.Closed(fields.string("reason")) else State.Connecting
            }

            "term.focusApplied" -> if (focus.applied(fields.string("requestId"))) size.settle()

            "term.focusRejected" -> focus.rejected(fields.string("requestId"))

            "term.resizeRejected" -> size.forget()
        }
    }

    private inner class Link(
        override val subscriptionId: String,
        override val generation: Long,
        private val incarnation: String
    ) : TerminalLink,
        TypingLink {
        val live = CompletableDeferred<Boolean>()
        private var checkpointInstalled = false
        private var connected = false

        /** The terminal shows what the session has. */
        var restored = false
            private set

        @Volatile
        var active = true

        /** Sends a command about this link. */
        fun tell(command: String, said: JsonObject): Boolean {
            val link = fields(
                "sessionId" to sessionId,
                "subscriptionId" to subscriptionId,
                "subscriptionGeneration" to generation,
                "expectedRuntimeIncarnationId" to incarnation
            )
            return commands.send(command, link + said) == Ffi.OK
        }

        override suspend fun ready(): Boolean = live.await()

        override fun takesKeys(): Boolean = link === this && active && commands.accountEpoch == accountEpoch && shown

        override fun input(bytes: ByteArray): Int = runtime.input(sessionId, incarnation, this, bytes)

        override fun fellBehind() {
            // The rest of what waits for this link must not go in either, before the worker reads the next key.
            active = false
            scope.launch { fail(this@Link, words.fellBehind) }
        }

        private fun render() {
            if (link !== this || !active || !checkpointInstalled || !connected) return
            restored = true
            showsKeptScreen.value = false
            state.value = State.Rendered
            refresh()
            live.complete(true)
        }

        override fun onData(sequence: Long, bytes: ByteBuffer) {
            if (!active) return
            if (kernel.write(bytes, sequence) == TerminalKernel.OK) {
                onChange()
            } else {
                holdsScreen = false
                fellBehind()
            }
        }

        override fun onControl(json: ByteArray) {
            if (!active) return
            val fields = runCatching {
                RuntimeJson.parseToJsonElement(json.decodeToString()) as? JsonObject
            }.getOrNull()
            when {
                fields == null -> scope.launch { fail(this@Link, words.invalidControl) }
                fields.string("type") != "term.resize" -> scope.launch { control(this@Link, fields) }
                resize(fields) -> onChange()
                else -> scope.launch { fail(this@Link, words.fellBehind) }
            }
        }

        private fun resize(fields: JsonObject): Boolean {
            val rows = fields.number("rows") ?: return false
            val cols = fields.number("cols") ?: return false
            val at = fields.number("atSequence") ?: return false
            val cellWidth = fields.number("cellWidthPixels") ?: 0
            val cellHeight = fields.number("cellHeightPixels") ?: 0
            val resized = kernel.resize(at, rows.toInt(), cols.toInt(), cellWidth.toInt(), cellHeight.toInt())
            return resized == TerminalKernel.OK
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
            onChange()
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
    }
}
