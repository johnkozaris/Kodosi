package com.kodosi.mobile.dosi

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.ChatType
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.Elevation
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.SelectableWords
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.raised

/** What Dosi says about itself: a turn that stopped, a fresh start, a missing sign-in. */
@Composable
internal fun DosiNoticeView(notice: DosiBody.Notice) = when (notice.tone) {
    DosiBody.Tone.STOPPED -> TurnMark(stringResource(R.string.chat_stopped))

    DosiBody.Tone.FRESH -> TurnMark(stringResource(R.string.dosi_fresh_start))

    // An unsent message has no other title than its reason.
    DosiBody.Tone.UNSENT -> NoticeCard(AppSymbol.WARNING, notice.text.orEmpty(), null)

    DosiBody.Tone.SIGNIN -> NoticeCard(AppSymbol.KEY, stringResource(R.string.dosi_sign_in), notice.text)

    DosiBody.Tone.FAILED -> NoticeCard(AppSymbol.WARNING, stringResource(R.string.dosi_stopped), notice.text)
}

@Composable
private fun TurnMark(words: String) {
    val colors = KodosiTheme.colors
    Box(
        Modifier.raised(colors, RoundedCornerShape(50), fill = colors.raised)
            .padding(horizontal = 10.dp, vertical = 4.dp)
    ) {
        Text(words, style = ChatType.monoCaption, color = colors.inkFaint)
    }
}

@Composable
private fun NoticeCard(symbol: AppSymbol, title: String, about: String?) {
    val colors = KodosiTheme.colors
    Column(
        Modifier.fillMaxWidth()
            .raised(colors, RoundedCornerShape(Radius.lg), elevation = Elevation.RESTING)
            .padding(horizontal = 12.dp, vertical = 11.dp),
        verticalArrangement = Arrangement.spacedBy(7.dp)
    ) {
        SpacedRow(8.dp) {
            AppIcon(symbol, Modifier.size(14.dp), tint = colors.caution, solid = true)
            Text(title, style = KodosiType.subhead, fontWeight = FontWeight.SemiBold, color = colors.ink)
        }
        if (!about.isNullOrBlank()) SelectableWords(about)
    }
}
