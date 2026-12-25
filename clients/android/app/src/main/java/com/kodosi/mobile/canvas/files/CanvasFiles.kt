package com.kodosi.mobile.canvas.files

import com.kodosi.mobile.canvas.Canvas
import com.kodosi.mobile.canvas.CanvasItem
import com.kodosi.mobile.canvas.askCanvas
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.Words
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.number
import com.kodosi.mobile.runtime.string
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

    private suspend fun fetch(file: File, requested: Long): ByteArray {
        stored[file]?.takeIf { it.revision == requested }?.let { return it.bytes }
        val epoch = generation
        var revision = requested
        repeat(4) {
            var result: ByteArray? = null
            var offset = 0
            while (true) {
                val answer = commands.askCanvas(
                    file.session,
                    fields(
                        "type" to "read",
                        "key" to file.key,
                        "preview" to file.preview,
                        "revision" to revision,
                        "offset" to offset
                    )
                )
                if (epoch != generation) throw RuntimeFailure(words.accountChanged)
                if (answer.string("answer") == "stale") {
                    revision = answer.number("revision") ?: throw RuntimeFailure(words.didNotWork)
                    break
                }
                val size = answer.number("total") ?: throw RuntimeFailure(words.didNotWork)
                val part = answer.string("data")?.let { runCatching { Base64.getDecoder().decode(it) }.getOrNull() }
                    ?: throw RuntimeFailure(words.didNotWork)
                if (answer.string("answer") != "part" || answer.string("key") != file.key ||
                    answer.number("revision") != revision || answer.number("offset") != offset.toLong() ||
                    size !in 0..MOST_FILE_BYTES.toLong() || offset + part.size > size ||
                    (part.isEmpty() && size != 0L) || (result != null && result.size.toLong() != size)
                ) {
                    throw RuntimeFailure(words.didNotWork)
                }
                if (result == null && part.size == size.toInt()) return keep(file, revision, part)
                if (result == null) result = ByteArray(size.toInt())
                part.copyInto(result, offset)
                offset += part.size
                if (offset == result.size) return keep(file, revision, result)
            }
        }
        throw RuntimeFailure(words.didNotWork)
    }

    private fun keeps(file: File, revision: Long): Boolean {
        // The first list and a disconnected computer may not show the files yet.
        val (canvas, connected) = (observed ?: return true)[file.session] ?: return false
        return !connected || canvas?.availableFile(file.key)?.let { it.revision <= revision } == true
    }

    private fun keep(file: File, revision: Long, bytes: ByteArray): ByteArray {
        if (!keeps(file, revision) || stored[file]?.let { it.revision > revision } == true) return bytes
        stored[file] = Stored(revision, bytes)
        var used = stored.values.sumOf { it.bytes.size.toLong() }
        val oldest = stored.values.iterator()
        while (used > MOST_BYTES || stored.size > MOST_FILES) {
            used -= oldest.next().bytes.size
            oldest.remove()
        }
        return bytes
    }

    private companion object {
        const val MOST_FILE_BYTES = 32 * 1024 * 1024
        const val MOST_BYTES = 64 * 1024 * 1024
        const val MOST_FILES = 64
    }
}
