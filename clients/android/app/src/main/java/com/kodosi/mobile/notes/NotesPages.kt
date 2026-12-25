package com.kodosi.mobile.notes

import android.content.Context
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.number
import java.time.LocalDate
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/** The pages of the notebook that are open, and their line to the engine. */
internal class NotesPages(
    private val context: Context,
    private val commands: CommandSink,
    private val scope: CoroutineScope
) {
    private val pages = mutableSetOf<NotesPage>()

    /** The notebook that is open, as the engine names it. What a page writes goes into its own one only. */
    val notebook: StateFlow<Long?>
        field = MutableStateFlow<Long?>(null)

    fun open(): NotesPage? {
        val opened = notebook.value ?: return null
        return NotesPage(context, scope, { send(opened, it) }) { pages.remove(it) }.also { pages.add(it) }
    }

    fun receive(event: RuntimeEvent) {
        when (event.type) {
            "notes.frame" -> event.string("frame")?.let { frame -> pages.toList().forEach { it.deliver(frame) } }
            "notes.state" -> turn(event.payload.number("notebook"))
            else -> event.untaken()
        }
    }

    /** Puts the words at the end of today's page. */
    fun add(words: String) {
        val opened = notebook.value ?: return
        send(opened, fields("type" to "add", "day" to LocalDate.now().toString(), "text" to words).toString())
    }

    fun reset() = turn(null)

    private fun turn(named: Long?) {
        if (named == notebook.value) return
        notebook.value = named
        pages.toList().forEach { if (named == null) it.abandon() else it.close() }
    }

    private fun send(notebook: Long, frame: String) =
        commands.perform("notes.send", fields("notebook" to notebook, "frame" to frame))
}
