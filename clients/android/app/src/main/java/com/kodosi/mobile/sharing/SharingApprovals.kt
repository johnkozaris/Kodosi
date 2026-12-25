package com.kodosi.mobile.sharing

import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.fields
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.serialization.Serializable

@Serializable
data class SharingApproval(
    val approvalId: String,
    val title: String,
    val message: String,
    val consent: String,
    val confirm: String,
    val asker: String? = null,
    val readSeconds: Int
)

class SharingApprovals(private val commands: CommandSink) {
    val waiting: StateFlow<List<SharingApproval>>
        field = MutableStateFlow(emptyList())

    fun receive(event: RuntimeEvent) {
        when (event.type) {
            "sharing.approval" -> {
                val asked = RuntimeJson.decodeFromJsonElement(SharingApproval.serializer(), event.payload)
                waiting.update { open -> if (open.any { it.approvalId == asked.approvalId }) open else open + asked }
            }

            "sharing.approvalEnded" -> event.string("approvalId")?.let(::drop)

            else -> event.untaken()
        }
    }

    fun answer(approval: SharingApproval, allow: Boolean) {
        if (waiting.value.firstOrNull() !== approval) return
        val answer = fields("approvalId" to approval.approvalId, "allow" to allow)
        commands.perform("sharing.answer", answer) { drop(approval.approvalId) }
    }

    fun reset() {
        waiting.value = emptyList()
    }

    private fun drop(approvalId: String) = waiting.update { open -> open.filterNot { it.approvalId == approvalId } }
}
