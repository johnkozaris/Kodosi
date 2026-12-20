package com.kodosi.mobile.chat

data class ChatRow(val id: String, val at: Long, val kind: Kind) {
    sealed interface Kind {
        data class Person(
            val text: String,
            val by: ChatPerson?,
            val relay: ChatRelay?,
            val mentions: List<ChatMention>,
            val handoff: ChatMention?,
            val pictures: List<ChatPicture>,
            val files: List<ChatFile>
        ) : Kind

        data class Answer(val text: String, val live: Boolean, val end: ChatEnd?) : Kind

        data class Plan(val text: String, val live: Boolean, val end: ChatEnd?) : Kind

        data class Work(val items: List<ChatItem>, val trail: ChatTrail) : Kind

        /** A thought while it is written. Afterwards it folds into the work around it. */
        data class Reasoning(val text: String) : Kind

        data class CanvasFile(val key: String, val name: String) : Kind

        data class Sources(val sources: List<ChatSource>) : Kind

        data class Pictures(val pictures: List<ChatPicture>, val text: String) : Kind

        data class Ended(val end: ChatEnd, val words: String? = null) : Kind

        data class Note(val note: ChatNote) : Kind
    }

    companion object {
        fun rows(items: List<ChatItem>, plan: List<ChatRowPlan>, starting: ChatQueued?): List<ChatRow> = buildList {
            plan.mapNotNullTo(this) { row(it, items) }
            starting?.let {
                val person = Kind.Person(it.text, it.by, null, it.mentions, it.handoff, it.pictures, it.files)
                add(ChatRow(it.id, 0L, person))
            }
        }

        private fun row(line: ChatRowPlan, items: List<ChatItem>): ChatRow? {
            val item = items.getOrNull(line.item) ?: return null
            fun members() = buildList {
                add(item)
                for ((start, end) in line.rest) {
                    if (start in 0 until end && end <= items.size) addAll(items.subList(start, end))
                }
            }
            line.work?.let { return ChatRow("work.${item.id}", item.at, Kind.Work(members(), it)) }
            val end = line.end
            val kind = when (val body = item.body) {
                is ChatBody.Person ->
                    Kind.Person(body.text, body.by, body.relay, body.mentions, body.handoff, body.pictures, body.files)

                is ChatBody.Text -> Kind.Answer(body.text, line.live, end)

                is ChatBody.Tool -> {
                    val plan = body.tool.detail as? ChatToolDetail.Plan ?: return null
                    Kind.Plan(plan.text, line.live, end)
                }

                is ChatBody.Reasoning -> Kind.Reasoning(body.text)

                is ChatBody.CanvasFile -> Kind.CanvasFile(body.key, body.name)

                is ChatBody.Pictures -> Kind.Pictures(body.pictures, body.text)

                is ChatBody.Note -> Kind.Note(body.note)

                is ChatBody.Sources -> Kind.Sources(
                    members().flatMap {
                        (it.body as? ChatBody.Sources)?.sources.orEmpty()
                    }
                )

                is ChatBody.Turn -> Kind.Ended(end ?: return null)
            }
            if (end?.separate == true && kind !is Kind.Ended) {
                val words = when (kind) {
                    is Kind.Answer -> kind.text
                    is Kind.Plan -> kind.text
                    else -> return null
                }
                return ChatRow("foot.${item.id}", item.at, Kind.Ended(end, words))
            }
            return ChatRow(item.id, item.at, kind)
        }
    }
}

val List<ChatItem>.tools: List<ChatTool> get() = mapNotNull { (it.body as? ChatBody.Tool)?.tool }
