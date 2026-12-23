package com.kodosi.mobile.chat

/** The body with other words, where it has words that can grow. */
internal inline fun ChatBody.editText(edit: (String) -> String): ChatBody = when (this) {
    is ChatBody.Text -> copy(text = edit(text))

    is ChatBody.Reasoning -> copy(text = edit(text))

    is ChatBody.Tool -> when (val detail = tool.detail) {
        is ChatToolDetail.Plan -> copy(tool = tool.copy(detail = detail.copy(text = edit(detail.text))))
        is ChatToolDetail.Command -> copy(tool = tool.copy(detail = detail.copy(output = edit(detail.output))))
        else -> this
    }

    else -> this
}

internal fun ChatChange.Writing.appendTo(previous: String): String {
    val words = previous + text
    val cut = clip ?: return words
    if (cut.head !in 0..words.length || cut.tail !in 0..(words.length - cut.head)) return previous
    return words.take(cut.head) + cut.separator + words.takeLast(cut.tail)
}

/** Null when the update does not fit this chat. */
internal fun ChatSnapshot.applying(update: ChatUpdate): ChatSnapshot? {
    val items = items.toMutableList()
    var chat = this
    for (change in update.changes) {
        when (change) {
            is ChatChange.Insert -> {
                if (change.index !in 0..items.size) return null
                items.addAll(change.index, change.items)
            }

            is ChatChange.Item -> {
                val index = items.indexOfLast { it.id == change.item.id }
                if (index >= 0) items[index] = change.item else items += change.item
            }

            is ChatChange.Writing -> {
                val index = items.indexOfLast { it.id == change.id }
                val item = items.getOrNull(index) ?: continue
                items[index] = item.copy(body = item.body.editText(change::appendTo))
            }

            is ChatChange.Remove -> items.removeAll { it.id == change.id }

            is ChatChange.Asks -> chat = chat.copy(asks = change.asks)

            is ChatChange.Queued -> chat = chat.copy(queued = change.queued)

            is ChatChange.Tasks -> chat = chat.copy(tasks = change.tasks)

            is ChatChange.Helpers -> chat = chat.copy(helpers = change.helpers)

            is ChatChange.Commands -> chat = chat.copy(commands = change.commands)

            is ChatChange.Settings -> chat = chat.copy(settings = change.settings)

            is ChatChange.Peers -> chat = chat.copy(peers = change.peers)

            is ChatChange.Facts -> chat = chat.copy(facts = change.facts)

            is ChatChange.State -> chat = chat.copy(state = change.state, now = change.now)

            is ChatChange.Reset -> {
                items.clear()
                chat = chat.copy(
                    destination = change.destination,
                    rows = emptyList(),
                    asks = emptyList(),
                    tasks = emptyList(),
                    helpers = emptyList()
                )
            }
        }
    }
    val rows = update.outline?.let {
        if (it.from !in 0..chat.rows.size) return null
        chat.rows.take(it.from) + it.rows
    } ?: chat.rows
    return chat.copy(revision = update.revision, items = items, rows = rows)
}
