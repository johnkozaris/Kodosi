package com.kodosi.mobile.chat.prose

import android.util.LruCache
import androidx.compose.runtime.staticCompositionLocalOf
import com.kodosi.mobile.chat.ChatWriting

private typealias BlockKey = Triple<String, String?, List<String>>

private typealias RunKey = Pair<String, List<List<String>>>

internal class ChatProseCache {
    private val blocks by lazy {
        object : LruCache<BlockKey, List<ProseBlock>>(1 shl 22) {
            override fun sizeOf(key: BlockKey, value: List<ProseBlock>) =
                1 + key.first.length + (key.second?.length ?: 0) + key.third.sumOf { it.length } + 128 * value.size
        }
    }

    private val runs by lazy {
        object : LruCache<RunKey, List<ProseRun>>(1 shl 21) {
            override fun sizeOf(key: RunKey, value: List<ProseRun>) =
                1 + key.first.length + key.second.sumOf { names -> names.sumOf { it.length } } + 64 * value.size
        }
    }

    fun clear() {
        blocks.evictAll()
        runs.evictAll()
    }

    fun cached(key: BlockKey): List<ProseBlock>? = blocks[key]

    fun keep(key: BlockKey, result: List<ProseBlock>) {
        blocks.put(key, result)
    }

    fun of(key: BlockKey) = cached(key) ?: ProseBlock.of(key.first, key.second, key.third).also { keep(key, it) }

    fun runs(text: String, names: List<List<String>> = emptyList()): List<ProseRun> {
        val key = text to names
        return runs[key] ?: ProseRun.of(text, names).also { runs.put(key, it) }
    }
}

internal val LocalChatProse = staticCompositionLocalOf<ChatProseCache> { error("Missing chat store") }

internal class GrowingProse(private val folder: String?, private val shown: List<String>) {
    private var blocks = emptyList<ProseBlock>()
    private var settled = 0
    private var unread = ByteArray(0)
    private var taken = 0
    private var drawn = 0
    private var rewritten = 0

    fun read(version: ChatWriting.Version): List<ProseBlock> {
        val (text, rewritten) = version
        if (rewritten != this.rewritten || text.length < taken) {
            this.rewritten = rewritten
            blocks = emptyList()
            settled = 0
            unread = ByteArray(0)
            taken = 0
            drawn = 0
        }
        if (text.length == taken) return blocks
        val more = text.encodeToByteArray(startIndex = taken)
        unread = if (unread.isEmpty()) more else unread + more
        taken = text.length
        val written = ProseBlock.written(unread, folder, shown, drawn) ?: return blocks
        blocks = blocks.subList(0, settled) + written.blocks
        settled += written.settled
        if (written.from > 0) unread = unread.copyOfRange(written.from, unread.size)
        drawn = written.drawn
        return blocks
    }
}
