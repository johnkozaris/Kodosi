package com.kodosi.mobile.people

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.RuntimeSession

/** Who else is in a session now. */
@Composable
fun rememberViewers(model: AppModel): (RuntimeSession) -> List<Person> {
    val people by model.people.state.collectAsStateWithLifecycle()
    val projects by model.projects.state.collectAsStateWithLifecycle()
    val account by model.account.state.collectAsStateWithLifecycle()
    val stranger = stringResource(R.string.someone)
    return remember(people.friends, projects.details, account.userId, stranger) {
        val known = projects.details.values.flatMap { it.members }.map { it.person } + people.friends
        val byId = known.associateBy { it.userId }
        fun(session: RuntimeSession): List<Person> =
            session.connectedUsers.filter { it != account.userId }.map { byId[it] ?: Person(it, "", stranger) }
    }
}
