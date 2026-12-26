package com.kodosi.mobile.dosi

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kodosi.mobile.account.AccountState
import com.kodosi.mobile.chat.ChatWriting
import com.kodosi.mobile.chat.Writings
import com.kodosi.mobile.chat.dock.DraftAttachment
import com.kodosi.mobile.chat.dock.DraftFile
import com.kodosi.mobile.chat.dock.DraftPicture
import com.kodosi.mobile.chat.draft.DraftPlace
import com.kodosi.mobile.chat.draft.MessageDraft
import com.kodosi.mobile.chat.draft.UnsentWords
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.value
import com.kodosi.mobile.sessions.RuntimeSession
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

data class DosiState(
    val status: DosiStatus = DosiStatus(),
    /** The runtime said how Dosi is. */
    val known: Boolean = false,
    val snapshot: DosiSnapshot? = null,
    val items: List<DosiItem> = emptyList(),
    val earlier: Boolean = false,
    val canvases: List<RuntimeSession> = emptyList(),
    val lines: List<DosiLine> = emptyList(),
    val asked: String? = null
) {
    /** The questions that wait for an answer. */
    val questions: List<DosiItem> get() = items.filter { it.body is DosiBody.Question && it.body.answer == null }

    fun mood(listening: Boolean = false): DosiMood =
        if (listening && status.mood == DosiMood.RESTING) DosiMood.LISTENING else status.mood
}

fun DosiState.computers(account: AccountState): List<DosiComputer> {
    if (!status.on) return emptyList()
    val hosts = canvases.mapNotNull { account.otherDevice(it.hostDeviceId) }
    return (hosts.map { DosiComputer(it.deviceId, it.label) } + listOfNotNull(status.computer))
        .distinctBy(DosiComputer::device)
}

internal fun DosiState.talkComputer(account: AccountState): DosiComputer? {
    if (!account.isReady || !account.online || !status.takesMessages) return null
    return status.computer?.takeIf { account.isOnline(it.device) }
}

/** Dosi hears the person's voice there, so a talk ends when the list of devices trusts the computer no more. */
internal fun DosiState.mayContinueTalk(account: AccountState, computer: DosiComputer): Boolean =
    account.isReady && status.takesMessages && account.otherDevice(computer.device) != null

fun DosiState.canvas(account: AccountState, talking: DosiComputer? = null): RuntimeSession? =
    (talking ?: status.computer)?.let { chosen ->
        canvases.firstOrNull { it.hostDeviceId == chosen.device && it.isOwner && it.ownerUserId == account.userId }
    }

private val DosiBody.growing: String?
    get() = when (this) {
        is DosiBody.Text -> text.takeIf { live }
        is DosiBody.Reasoning -> text.takeIf { live }
        else -> null
    }

private fun DosiItem.saying(words: String): DosiItem = when (body) {
    is DosiBody.Text -> copy(body = body.copy(text = words))
    is DosiBody.Reasoning -> copy(body = body.copy(text = words))
    else -> this
}

class DosiStore(private val commands: CommandSink, private val scope: CoroutineScope) {
    val state: StateFlow<DosiState>
        field = MutableStateFlow(DosiState())
    private val unsent = UnsentWords(commands, scope)
    internal var draft by mutableStateOf(MessageDraft(scope, unsent))
        private set

    private val writings = Writings()

    fun writing(id: String): ChatWriting? = writings[id]

    /** Takes an item that only says more or corrects its words, without a new list. */
    private fun grows(item: DosiItem): Boolean {
        val writing = writings[item.id] ?: return false
        val words = item.body.growing ?: return false
        val known = state.value.items.lastOrNull { it.id == item.id } ?: return false
        // The rows depend on whether there are words.
        if (words.isEmpty() != writing.text.isEmpty() || item.saying("") != known.saying("")) return false
        writing.set(words)
        return true
    }

    /** The items with the words that came since. */
    private fun current(): List<DosiItem> =
        state.value.items.map { item -> writings[item.id]?.let { item.saying(it.text) } ?: item }

    private fun show(next: DosiState) {
        state.value = next
        val turn = next.items.lastOrNull()?.turn
        val latest = next.items.takeLastWhile { it.turn == turn }
        writings.follow(latest.mapNotNull { item -> item.body.growing?.let { item.id to it } }.toMap())
    }

    fun reset() {
        state.value = DosiState()
        writings.clear()
        draft.replaceAttachments()
        unsent.forget()
        draft = MessageDraft(scope, unsent)
    }

    fun use(on: Boolean) = commands.perform("dosi.use", fields("on" to on))

    /** The person wants Dosi to answer on this computer. */
    fun pick(computer: DosiComputer) {
        state.update { it.copy(status = it.status.copy(computer = computer)) }
        commands.perform("dosi.pick", fields("device" to computer.device))
    }

    fun ask(words: String) = state.update { it.copy(asked = words) }

    fun asked() = state.update { it.copy(asked = null) }

    fun receive(event: RuntimeEvent) {
        when (event.type) {
            "dosi.status" -> {
                val status = event.value<DosiStatus>("dosi")
                state.update { it.copy(status = status, known = true) }
            }

            "dosi.canvases" -> {
                val canvases = event.value<List<RuntimeSession>>("canvases")
                state.update { it.copy(canvases = canvases) }
            }

            "dosi.rows" -> {
                val from = event.value<Int>("from")
                val lines = event.value<List<DosiLine>>("rows")
                state.update { it.copy(lines = it.lines.take(from) + lines) }
            }

            "dosi.snapshot" -> {
                val next = event.value<DosiSnapshot>("dosi")
                unsent.open(DraftPlace.dosi)
                val previous = state.value
                val replaced = next.conversation != previous.snapshot?.conversation
                val first = next.items.firstOrNull()?.id
                val start = if (!replaced && next.earlier) previous.items.indexOfFirst { it.id == first } else -1
                val items = if (start > 0) current().take(start) + next.items else next.items
                if (replaced) writings.clear()
                val earlier = if (start >= 0) previous.earlier else next.earlier
                show(previous.copy(snapshot = next, items = items, earlier = earlier))
            }

            "dosi.item" -> {
                val item = event.value<DosiItem>("item")
                if (grows(item)) return
                val items = current().toMutableList()
                val index = items.indexOfLast { it.id == item.id }
                if (index < 0) items += item else items[index] = item
                show(state.value.copy(items = items))
            }

            else -> event.untaken()
        }
    }

    internal fun canSubmit(account: AccountState, hasFiles: Boolean = draft.attachments.items.isNotEmpty()): Boolean {
        val current = state.value
        if (!current.status.takesMessages || current.status.computer == null) return false
        if (!hasFiles) return true
        val canvas = current.canvas(account) ?: return false
        return canvas.isConnected && account.isOnline(canvas.hostDeviceId)
    }

    internal fun submit(account: AccountState) {
        if (!canSubmit(account)) return
        val computer = state.value.status.computer ?: return
        val message = draft
        if (!message.ready) return
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            message.send { words, attachments -> send(words.text, computer, attachments, drafted = true) }
        }
    }

    suspend fun send(text: String, computer: DosiComputer) = send(text, computer, emptyList())

    /** [drafted] says that these are the words of the box. */
    internal suspend fun send(
        text: String,
        computer: DosiComputer,
        attachments: List<DraftAttachment>,
        drafted: Boolean = false
    ) {
        val paths = if (attachments.isEmpty()) {
            emptyMap()
        } else {
            fields(
                "pictures" to attachments.filterIsInstance<DraftPicture>().map { it.file.absolutePath },
                "files" to attachments.filterIsInstance<DraftFile>().map { it.file.absolutePath }
            )
        }
        val message = fields("text" to text.trim(), "device" to computer.device, "drafted" to drafted)
        commands.request("dosi.send", message + paths)
    }

    fun stop() = commands.perform("dosi.stop")

    suspend fun answer(item: DosiItem, choices: List<String>) {
        if (item !in state.value.questions) return
        commands.request("dosi.answer", fields("itemId" to item.id, "choices" to choices))
    }

    suspend fun renew() {
        commands.request("dosi.new")
    }

    fun takeBack(id: String) = commands.perform("dosi.unqueue", fields("queuedId" to id))

    suspend fun earlier() {
        val first = state.value.items.firstOrNull()?.id ?: return
        val page = commands.request("dosi.history", fields("before" to first)).value<DosiPage>("page")
        if (state.value.items.firstOrNull()?.id != first) return
        state.update { old ->
            val known = old.items.mapTo(HashSet()) { it.id }
            old.copy(items = page.items.filter { known.add(it.id) } + old.items, earlier = page.earlier)
        }
    }
}
