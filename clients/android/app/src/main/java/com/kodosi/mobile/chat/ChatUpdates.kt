package com.kodosi.mobile.chat

internal inline fun ChatBody.Tool.editText(edit: (String) -> String): ChatBody.Tool {
    val detail = when (val detail = tool.detail) {
        is ChatToolDetail.Plan -> detail.copy(text = edit(detail.text))
        is ChatToolDetail.Command -> detail.copy(output = edit(detail.output))
        else -> return this
    }
    return copy(tool = tool.copy(detail = detail))
}

internal fun ChatChange.Writing.appendTo(previous: String): String {
    val words = previous + text
    val cut = clip ?: return words
    if (cut.head !in 0..words.length || cut.tail !in 0..(words.length - cut.head)) return previous
    return words.take(cut.head) + cut.separator + words.takeLast(cut.tail)
}

internal fun ChatSnapshot.applying(update: ChatUpdate): ChatSnapshot? {
    val items = items.toMutableList()
    var rows = rows
    var destination = destination
    var asks = asks
    var queued = queued
    var tasks = tasks
    var helpers = helpers
    var commands = commands
    var settings = settings
    var peers = peers
    var facts = facts
    var state = state
    var now = now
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

            is ChatChange.Text -> {
                val index = items.indexOfLast { it.id == change.id }
                val item = items.getOrNull(index) ?: continue
                val appended = when (val body = item.body) {
                    is ChatBody.Text -> body.copy(text = body.text + change.text)
                    is ChatBody.Reasoning -> body.copy(text = body.text + change.text)
                    else -> continue
                }
                items[index] = item.copy(body = appended)
            }

            is ChatChange.ToolText -> {
                val index = items.indexOfLast { it.id == change.id }
                val item = items.getOrNull(index) ?: continue
                val body = item.body as? ChatBody.Tool ?: continue
                items[index] = item.copy(body = body.editText(change::appendTo))
            }

            is ChatChange.Remove -> items.removeAll { it.id == change.id }

            is ChatChange.Asks -> asks = change.asks

            is ChatChange.Queued -> queued = change.queued

            is ChatChange.Tasks -> tasks = change.tasks

            is ChatChange.Helpers -> helpers = change.helpers

            is ChatChange.Commands -> commands = change.commands

            is ChatChange.Settings -> settings = change.settings

            is ChatChange.Peers -> peers = change.peers

            is ChatChange.Facts -> facts = change.facts

            is ChatChange.State -> {
                state = change.state
                now = change.now
            }

            is ChatChange.Reset -> {
                destination = change.destination
                items.clear()
                rows = emptyList()
                asks = emptyList()
                tasks = emptyList()
                helpers = emptyList()
            }
        }
    }
    update.outline?.let {
        if (it.from !in 0..rows.size) return null
        rows = rows.take(it.from) + it.rows
    }
    return copy(
        destination = destination,
        revision = update.revision,
        state = state,
        now = now,
        facts = facts,
        items = items,
        rows = rows,
        asks = asks,
        queued = queued,
        tasks = tasks,
        helpers = helpers,
        commands = commands,
        settings = settings,
        peers = peers
    )
}
