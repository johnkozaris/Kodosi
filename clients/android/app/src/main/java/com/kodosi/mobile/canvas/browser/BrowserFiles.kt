package com.kodosi.mobile.canvas.browser

import com.kodosi.mobile.canvas.BrowserWindow
import com.kodosi.mobile.runtime.fields
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonObject

/** Android pauses the video watch while its document picker is on top.
 * Confirm the same request on return before copying any selected file. */
internal class BrowserFiles {
    data class State(
        val connected: Boolean = false,
        val request: BrowserWindow.Chooser? = null,
        val pending: BrowserWindow.Chooser? = null,
        val answered: Boolean = false
    ) {
        val dialog: BrowserWindow.Chooser? get() = if (pending == null && !answered) request else null
    }

    val state: StateFlow<State>
        field = MutableStateFlow(State())

    fun disconnected() = state.update { State(pending = it.pending) }

    fun received(request: BrowserWindow.Chooser?) = state.update {
        if (it.connected && it.request == request) return@update it
        State(connected = true, request = request, pending = it.pending)
    }

    fun watch(message: JsonObject): JsonObject {
        val id = state.value.pending?.id ?: return message
        return JsonObject(message + fields("chooser" to id))
    }

    fun begin(request: BrowserWindow.Chooser): Boolean {
        val before = state.value
        return before.dialog == request && state.compareAndSet(before, before.copy(pending = request))
    }

    fun cancel(request: BrowserWindow.Chooser, send: (JsonObject) -> Unit) = answer(request, emptyList(), send)

    suspend fun <T> finish(files: List<T>, send: (JsonObject) -> Unit, upload: suspend (T) -> String?) {
        val request = state.value.pending ?: return
        try {
            val confirmed = withTimeoutOrNull(15_000) { state.first { it.connected } } ?: return
            if (confirmed.request != request) return
            val keys = mutableListOf<String>()
            for (file in if (request.several) files else files.take(1)) {
                if (state.value.request != request) return
                val key = upload(file) ?: return cancel(request, send)
                keys.add(key)
            }
            answer(request, keys, send)
        } finally {
            state.update { it.copy(pending = null) }
        }
    }

    private fun answer(request: BrowserWindow.Chooser, keys: List<String>, send: (JsonObject) -> Unit) {
        val before = state.value
        if (before.request != request || before.answered) return
        if (!state.compareAndSet(before, before.copy(answered = true))) return
        send(fields("kind" to "files", "chooser" to request.id, "paths" to keys))
    }
}
