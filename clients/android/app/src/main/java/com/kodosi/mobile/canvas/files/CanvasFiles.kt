package com.kodosi.mobile.canvas.files

import com.kodosi.mobile.canvas.Canvas
import com.kodosi.mobile.canvas.CanvasItem
import com.kodosi.mobile.canvas.CanvasPart
import com.kodosi.mobile.canvas.askCanvas
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.Words
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.number
import com.kodosi.mobile.runtime.string
import java.io.ByteArrayOutputStream
import java.util.Base64

/** The content of the files on a canvas. It comes from the session's computer in parts, and stays while the file does. */
class CanvasFiles(private val commands: CommandSink, private val words: Words) {
    private data class File(val session: String, val key: String, val preview: Boolean)
    private data class Stored(val revision: Long, val bytes: ByteArray)

    /** The one that was used last is at the end. */
    private val stored = LinkedHashMap<File, Stored>(16, 0.75f, true)

    /** Each session's canvas and whether its computer is connected, once the first list came. */
    private var observed: Map<String, Pair<Canvas?, Boolean>>? = null
    private var generation = 0

    fun reset() {
        generation++
        stored.clear()
        observed = null
    }

    fun release() = stored.clear()

    fun observe(sessions: Map<String, Pair<Canvas?, Boolean>>) {
        observed = sessions
        stored.entries.removeAll { !keeps(it.key, it.value.revision) }
    }

    /** One file is gone from a session's canvas, or all of them. */
    fun forget(session: String, key: String? = null) {
        stored.keys.removeAll { it.session == session && (key == null || it.key == key) }
    }

    fun stored(session: String, item: CanvasItem): ByteArray? =
        stored[File(session, item.key, item.hasPreview)]?.takeIf { it.revision == item.revision }?.bytes

    suspend fun source(session: String, item: CanvasItem): ByteArray =
        fetch(File(session, item.key, false), item.revision)

    suspend fun content(session: String, item: CanvasItem): ByteArray =
        fetch(File(session, item.key, item.hasPreview), item.revision)

    /** What the browser shows now, as a picture that it takes itself. */
    suspend fun browser(session: String): ByteArray =
        read(File(session, CanvasPart.BROWSER.key, false), System.currentTimeMillis()).bytes

    private suspend fun fetch(file: File, requested: Long): ByteArray {
        stored[file]?.takeIf { it.revision == requested }?.let { return it.bytes }
        val read = read(file, requested)
        keep(file, read)
        return read.bytes
    }

    /** Reads all parts of one revision. When the computer has a newer one meanwhile, it is that. */
    private suspend fun read(file: File, requested: Long): Stored {
        val epoch = generation
        var revision = requested
        repeat(4) {
            val content = ByteArrayOutputStream()
            while (true) {
                val answer = commands.askCanvas(
                    file.session,
                    fields(
                        "type" to "read",
                        "key" to file.key,
                        "preview" to file.preview,
                        "revision" to revision,
                        "offset" to content.size()
                    )
                )
                if (epoch != generation) throw RuntimeFailure(words.accountChanged)
                if (answer.string("answer") == "stale") {
                    revision = answer.number("revision") ?: throw RuntimeFailure(words.didNotWork)
                    break
                }
                val size = answer.number("total")
                val part = answer.string("data")?.let { runCatching { Base64.getDecoder().decode(it) }.getOrNull() }
                if (size == null || part == null || (part.isEmpty() && size != 0L)) {
                    throw RuntimeFailure(words.didNotWork)
                }
                content.write(part)
                if (content.size() >= size) return Stored(revision, content.toByteArray())
            }
        }
        throw RuntimeFailure(words.didNotWork)
    }

    private fun keeps(file: File, revision: Long): Boolean {
        // The first list and a disconnected computer may not show the files yet.
        val (canvas, connected) = (observed ?: return true)[file.session] ?: return false
        return !connected || canvas?.availableFile(file.key)?.let { it.revision <= revision } == true
    }

    private fun keep(file: File, read: Stored) {
        if (!keeps(file, read.revision) || stored[file]?.let { it.revision > read.revision } == true) return
        stored[file] = read
        var used = stored.values.sumOf { it.bytes.size.toLong() }
        val oldest = stored.values.iterator()
        while (used > MOST_BYTES || stored.size > MOST_FILES) {
            used -= oldest.next().bytes.size
            oldest.remove()
        }
    }

    private companion object {
        const val MOST_BYTES = 64 * 1024 * 1024
        const val MOST_FILES = 64
    }
}
