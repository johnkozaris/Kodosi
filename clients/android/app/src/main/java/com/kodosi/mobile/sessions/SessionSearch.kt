package com.kodosi.mobile.sessions

import java.text.Normalizer

/** Finds words in what a row of the list shows, whatever their case and accents. */
class SessionSearch(query: String) {
    private val words = query.trim().plain()

    val asks: Boolean get() = words.isNotEmpty()

    fun finds(session: RuntimeSession, agent: String): Boolean = listOfNotNull(
        session.name,
        session.activity,
        session.hostName,
        session.ownerName,
        session.projectName,
        session.folderName,
        session.repositoryDir?.takeIf(String::isNotEmpty)?.let(::lastName),
        agent
    ).any { words in it.plain() }

    private fun String.plain(): String {
        // The Japanese sound marks make another letter. Accents do not.
        val letters = Normalizer.normalize(this, Normalizer.Form.NFD)
            .filter { it.category != CharCategory.NON_SPACING_MARK || it in "\u3099\u309A" }
        return Normalizer.normalize(letters, Normalizer.Form.NFC).uppercase()
    }
}
