package com.kodosi.mobile.canvas

import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeEvent
import kotlinx.coroutines.CoroutineScope

/**
 * The links this device has open to sessions: documents and chats. A runtime event or a lost connection
 * reaches each of them through here.
 */
class DocumentLinks(private val commands: CommandSink, private val scope: CoroutineScope) {
    private val open = mutableSetOf<DocumentLink>()

    fun link(session: String, key: String): DocumentLink =
        DocumentLink(commands, scope, session, key, onClose = { open.remove(it) }).also { open.add(it) }

    fun receive(event: RuntimeEvent) {
        open.toList().forEach { it.receive(event) }
    }

    fun renewAfterLoss() {
        open.toList().forEach(DocumentLink::renewAfterLoss)
    }

    fun closeAll() {
        open.toList().forEach(DocumentLink::close)
    }
}
