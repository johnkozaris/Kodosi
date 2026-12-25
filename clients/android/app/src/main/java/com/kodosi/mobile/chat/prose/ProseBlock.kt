package com.kodosi.mobile.chat.prose

import androidx.compose.runtime.Immutable
import com.kodosi.mobile.runtime.NativeRuntime
import com.kodosi.mobile.runtime.RuntimeJson
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.decodeFromString

@Immutable
@Serializable
internal data class ProseBlock(
    val kind: Kind,
    val lists: List<Int> = emptyList(),
    val quote: Int = 0,
    val mark: Mark? = null,
    val number: Long = 0,
    val level: Int = 0,
    val runs: List<ProseRun> = emptyList(),
    val language: String = "",
    val text: String = "",
    val sides: List<Side> = emptyList(),
    val header: List<List<ProseRun>> = emptyList(),
    val rows: List<List<List<ProseRun>>> = emptyList()
) {
    @Serializable
    enum class Kind { TEXT, HEADING, CODE, TABLE, RULE }

    @Serializable
    enum class Mark { BULLET, NUMBER, DONE, TODO }

    @Serializable
    enum class Side { START, CENTER, END }

    fun continues(before: ProseBlock): Boolean {
        val list = lists.firstOrNull() ?: return false
        val listBefore = before.lists.firstOrNull() ?: return false
        return (list > 0) == (listBefore > 0)
    }

    companion object {
        fun of(text: String, folder: String?, shown: List<String> = emptyList()): List<ProseBlock> {
            val json = NativeRuntime.prose(
                text.encodeToByteArray(),
                (folder ?: "").encodeToByteArray(),
                shown.joinToString("\n").encodeToByteArray()
            ) ?: return emptyList()
            return try {
                RuntimeJson.decodeFromString<List<ProseBlock>>(json.decodeToString())
            } catch (_: SerializationException) {
                emptyList()
            }
        }

        fun written(text: ByteArray, folder: String?, shown: List<String>, drawn: Int): ProseWritten? {
            val json = NativeRuntime.proseWritten(
                text,
                (folder ?: "").encodeToByteArray(),
                shown.joinToString("\n").encodeToByteArray(),
                drawn
            ) ?: return null
            return try {
                RuntimeJson.decodeFromString<ProseWritten>(json.decodeToString())
            } catch (_: SerializationException) {
                null
            }
        }
    }
}

@Serializable
internal data class ProseWritten(val blocks: List<ProseBlock>, val settled: Int, val from: Int, val drawn: Int)

@Immutable
@Serializable
internal data class ProseRun(
    val text: String,
    val strong: Boolean = false,
    val emphasis: Boolean = false,
    val code: Boolean = false,
    val struck: Boolean = false,
    val link: String? = null,
    val file: String? = null,
    val mention: Int? = null
) {
    companion object {
        fun of(text: String, names: List<List<String>> = emptyList()): List<ProseRun> {
            val json = NativeRuntime.proseInline(
                text.encodeToByteArray(),
                RuntimeJson.encodeToString(names).encodeToByteArray()
            )
            return try {
                json?.let { RuntimeJson.decodeFromString<List<ProseRun>>(it.decodeToString()) }
            } catch (_: SerializationException) {
                null
            } ?: listOf(ProseRun(text))
        }
    }
}

internal val List<ProseRun>.plain: String get() = joinToString("") { it.text }
