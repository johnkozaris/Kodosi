package com.kodosi.mobile.dosi

import com.kodosi.mobile.runtime.NativeRuntime
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.flag
import com.kodosi.mobile.runtime.string
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonNull

@Serializable
private data class Entry(
    val turn: String,
    val kind: String,
    val computer: String? = null,
    val live: Boolean = false,
    val empty: Boolean = false,
    val answered: Boolean = false,
    val file: List<String>? = null
)

@Serializable
private data class Row(val kind: String, val items: List<Int>, val start: Int? = null)

fun DosiState.rows(): List<DosiRow> {
    if (items.isEmpty()) return emptyList()
    val targets = items.map { canvasShowing(it) }
    val entries = items.mapIndexed { index, item ->
        val body = item.body
        Entry(
            turn = item.turn,
            kind = body.string("kind").orEmpty(),
            computer = item.computer,
            live = body.flag("live"),
            empty = body.string("text").isNullOrEmpty(),
            answered = body["answer"]?.let { it != JsonNull } == true,
            file = targets[index]?.let { listOf(it.session, it.key) }
        )
    }
    val data = RuntimeJson.encodeToString(entries).encodeToByteArray()
    val answer = NativeRuntime.dosiRows(data, busy) ?: return emptyList()
    return RuntimeJson.decodeFromString<List<Row>>(answer.decodeToString()).map { row ->
        val index = row.items.first()
        val item = items[index]
        val starts = row.start != null
        when (row.kind) {
            "work" -> DosiRow("work.${item.id}", row.items.map(items::get), DosiRow.Kind.WORK, starts)

            "file" -> DosiRow(item.id, row.items.map(items::get), DosiRow.Kind.FILE, starts, targets[index])

            "footer" -> DosiRow(
                "foot.${item.id}",
                emptyList(),
                DosiRow.Kind.FOOTER,
                footerText = item.body.string("text"),
                footerItemId = item.id
            )

            else -> DosiRow(item.id, listOf(item), startsTurn = starts)
        }
    }
}
