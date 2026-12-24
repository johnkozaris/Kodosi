package com.kodosi.mobile.projects

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.EmptyState
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.LocalLinkOpener
import com.kodosi.mobile.ui.TextEntryDialog
import com.kodosi.mobile.ui.emptyRow
import com.kodosi.mobile.ui.loadingRow
import com.kodosi.mobile.ui.moving

@Composable
fun ProjectRepositories(model: AppModel, projectId: String, snapshot: ProjectSnapshot?, loading: Boolean) {
    var adding by remember { mutableStateOf(false) }
    val links = LocalLinkOpener.current
    LazyColumn(Modifier.fillMaxSize().padding(horizontal = 16.dp)) {
        item { KodosiTextButton(stringResource(R.string.add_repository)) { adding = true } }
        loadingRow(loading && snapshot == null)
        emptyRow(snapshot != null && snapshot.repositories.isEmpty()) {
            EmptyState(stringResource(R.string.no_repositories), symbol = AppSymbol.REPOSITORY)
        }
        items(snapshot?.repositories.orEmpty(), key = { it.id }) { repository ->
            Box(Modifier.moving(this)) {
                ListLine(repository.name, subtitle = repository.url) {
                    KodosiTextButton(stringResource(R.string.open_page)) { links.open(repository.url) }
                }
            }
        }
    }
    if (adding) {
        TextEntryDialog(
            stringResource(R.string.add_repository),
            stringResource(R.string.repository_address),
            action = stringResource(R.string.add_repository),
            close = { adding = false }
        ) { model.projects.addRepository(projectId, it) }
    }
}
