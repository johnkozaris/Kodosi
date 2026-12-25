package com.kodosi.mobile.dosi

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.DosiFace
import com.kodosi.mobile.ui.DosiMood
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType

@Composable
internal fun DosiWelcome(mood: DosiMood, enabled: Boolean, ask: (String) -> Unit) {
    Column(
        Modifier.padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(14.dp)
    ) {
        DosiFace(mood, 58.dp)
        Text(
            stringResource(R.string.dosi_welcome),
            style = KodosiType.subhead,
            color = KodosiTheme.colors.inkMuted,
            textAlign = TextAlign.Center
        )
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(6.dp)) {
            for (words in listOf(R.string.dosi_ask_needs_me, R.string.dosi_ask_projects, R.string.dosi_ask_finished)) {
                val asked = stringResource(words)
                KodosiButton(
                    asked,
                    { ask(asked) },
                    kind = ButtonKind.SECONDARY,
                    size = ButtonSize.SMALL,
                    enabled = enabled
                )
            }
        }
    }
}
