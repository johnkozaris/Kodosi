package com.kodosi.mobile.sessions

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.account.ComputerPower
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ProgressCaption
import com.kodosi.mobile.ui.colors
import com.kodosi.mobile.ui.fade

internal sealed interface Cover {
    data object KeptScreen : Cover

    data class Card(val title: String, val message: String?, val working: Boolean, val action: CoverAction?) : Cover
}

internal enum class CoverAction { CONNECT, RECONNECT, RETRY, WAKE, WAKING }

@Composable
internal fun coverOf(
    session: RuntimeSession,
    online: Boolean,
    state: TerminalConnection.State,
    opened: OpenResult?,
    power: ComputerPower?,
    keptScreen: Boolean
): Cover? {
    val connecting = if (keptScreen) {
        Cover.KeptScreen
    } else {
        Cover.Card(stringResource(R.string.connecting), null, working = true, action = null)
    }
    val unavailable = stringResource(R.string.session_not_available)
    return when {
        !session.isConnected -> when {
            session.connectionState == RuntimeSession.Connection.BLOCKED ->
                Cover.Card(statusLabel(session), session.message, working = false, action = null)

            session.unreachable(online) -> Cover.Card(
                stringResource(R.string.offline),
                stringResource(R.string.session_opens_when_connection_back),
                working = false,
                action = CoverAction.RECONNECT
            )

            session.status == RuntimeSession.Status.OFFLINE -> Cover.Card(
                statusLabel(session),
                power?.problem ?: stringResource(R.string.session_opens_when_back),
                working = power?.waking == true,
                action = when {
                    power?.waking == true -> CoverAction.WAKING
                    power?.canWake == true -> CoverAction.WAKE
                    else -> null
                }
            )

            session.connectionState == RuntimeSession.Connection.OFFLINE &&
                (opened != null || session.message != null || !session.canOpen) -> Cover.Card(
                statusLabel(session),
                opened?.failure ?: session.message,
                working = false,
                action = if (session.canOpen) CoverAction.CONNECT else null
            )

            else -> connecting
        }

        session.unreachable(online) && state !is TerminalConnection.State.Closed -> null

        else -> when (state) {
            TerminalConnection.State.Rendered -> null

            TerminalConnection.State.Connecting -> connecting

            is TerminalConnection.State.Closed ->
                Cover.Card(
                    unavailable,
                    state.reason ?: stringResource(R.string.session_closed),
                    false,
                    CoverAction.RETRY
                )

            is TerminalConnection.State.Failed -> Cover.Card(unavailable, state.message, false, CoverAction.RETRY)
        }
    }
}

@Composable
internal fun CoverLayer(cover: Cover.Card?, connect: () -> Unit, reconnect: () -> Unit, wake: () -> Unit) {
    val fading = fade<Float>()
    AnimatedContent(
        cover,
        Modifier.fillMaxSize(),
        transitionSpec = { (fadeIn(fading) togetherWith fadeOut(fading)).using(null) },
        label = "cover"
    ) { shown ->
        if (shown != null) {
            StateCard(shown.title, shown.message, shown.working) {
                when (shown.action) {
                    CoverAction.CONNECT -> KodosiButton(stringResource(R.string.connect), onClick = connect)
                    CoverAction.RECONNECT -> KodosiButton(stringResource(R.string.try_again), onClick = reconnect)
                    CoverAction.RETRY -> KodosiButton(stringResource(R.string.try_again), onClick = connect)
                    CoverAction.WAKE -> KodosiButton(stringResource(R.string.wake_computer), onClick = wake)
                    CoverAction.WAKING -> KodosiButton(stringResource(R.string.waking), onClick = {}, enabled = false)
                    null -> Unit
                }
            }
        }
    }
}

@Composable
private fun StateCard(title: String, message: String?, working: Boolean, action: @Composable () -> Unit) {
    val colors = KodosiTheme.colors
    Column(
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
        modifier = Modifier.fillMaxSize().background(colors.terminal).padding(24.dp)
    ) {
        if (working) {
            ProgressCaption(title)
        } else {
            Text(title, style = KodosiType.headline, color = colors.ink, textAlign = TextAlign.Center)
        }
        if (message != null) {
            Text(
                message,
                style = KodosiType.footnote,
                color = colors.inkMuted,
                textAlign = TextAlign.Center,
                modifier = Modifier.widthIn(max = 320.dp)
            )
        }
        action()
    }
}
