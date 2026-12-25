package com.kodosi.mobile.settings

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.BasicSecureTextField
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.TextObfuscationMode
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.talk.SpeechAccount
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.IconTile
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiSwitch
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ListGroup
import com.kodosi.mobile.ui.ListLine
import com.kodosi.mobile.ui.MenuPicker
import com.kodosi.mobile.ui.TileTint
import com.kodosi.mobile.ui.rememberWork
import com.kodosi.mobile.ui.well
import java.util.Locale

@Composable
internal fun SpeechSettings(speech: SpeechAccount) {
    val state = speech.state
    var editing by remember(state.revision) { mutableStateOf(false) }
    val work = rememberWork()
    fun save(
        enabled: Boolean,
        key: String = "",
        region: String = state.region,
        voice: String = state.voice,
        remove: Boolean = false
    ) = work.start {
        speech.save(enabled, key, region, voice, remove)
        editing = false
    }
    ListGroup {
        val title = stringResource(R.string.speech_soniox)
        ListLine(
            title,
            leading = { IconTile(AppSymbol.MIC, TileTint.teal) },
            subtitle = if (editing || state.enabled) stringResource(R.string.speech_disclosure) else null
        ) {
            if (!editing || state.enabled) {
                KodosiSwitch(state.enabled, { on ->
                    work.forgetFailure()
                    editing = on
                    if (!on) save(false)
                }, title, enabled = !work.busy)
            }
        }
        if (editing) {
            SpeechForm(
                state,
                enabled = !work.busy,
                cancel = {
                    editing = false
                    work.forgetFailure()
                }
            ) { key, region, voice -> save(true, key, region, voice) }
        } else if (state.configured) {
            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                if (state.enabled) {
                    KodosiButton(
                        stringResource(R.string.speech_edit),
                        { editing = true },
                        Modifier.fillMaxWidth(),
                        kind = ButtonKind.SECONDARY,
                        enabled = !work.busy
                    )
                }
                KodosiButton(
                    stringResource(R.string.speech_remove),
                    { save(false, remove = true) },
                    Modifier.fillMaxWidth(),
                    kind = ButtonKind.SECONDARY,
                    enabled = !work.busy
                )
            }
        }
        work.failure?.let {
            Text(it, style = KodosiType.footnote, color = KodosiTheme.colors.ink, modifier = Modifier.padding(14.dp))
        }
    }
}

/** Where the account is, its key and the voice that reads. A key is needed again for another place. */
@Composable
private fun SpeechForm(
    state: SpeechAccount.State,
    enabled: Boolean,
    cancel: () -> Unit,
    save: (key: String, region: String, voice: String) -> Unit
) {
    val colors = KodosiTheme.colors
    var region by remember(state) { mutableStateOf(state.region) }
    val voice = remember(state) { TextFieldState(state.voice) }
    val key = remember(state) { TextFieldState() }
    val locale = LocalConfiguration.current.locales[0]
    val regions = remember(locale) {
        listOf("us", "eu", "jp", "in").map {
            it to Locale.Builder().setRegion(it.uppercase(Locale.ROOT)).build().getDisplayCountry(locale)
        }
    }
    MenuPicker(
        stringResource(R.string.speech_region),
        regions.first { it.first == region }.second,
        regions,
        enabled = enabled
    ) { region = it }
    Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        val requiresKey = !state.configured || region != state.region
        val label = stringResource(if (requiresKey) R.string.speech_key else R.string.speech_replace_key)
        Text(label, style = KodosiType.footnote, color = colors.inkMuted)
        BasicSecureTextField(
            state = key,
            enabled = enabled,
            textObfuscationMode = TextObfuscationMode.Hidden,
            textStyle = KodosiType.body.copy(color = colors.ink),
            cursorBrush = SolidColor(colors.accent),
            modifier = Modifier.fillMaxWidth().well(colors).padding(14.dp).semantics { contentDescription = label }
        )
        KodosiField(
            voice,
            label = stringResource(R.string.speech_voice),
            enabled = enabled,
            lineLimits = TextFieldLineLimits.SingleLine
        )
        KodosiButton(
            stringResource(R.string.speech_enable),
            { save(key.text.toString(), region, voice.text.toString()) },
            Modifier.fillMaxWidth(),
            enabled = enabled && (key.text.isNotBlank() || !requiresKey)
        )
        KodosiButton(
            stringResource(R.string.cancel),
            cancel,
            Modifier.fillMaxWidth(),
            kind = ButtonKind.SECONDARY,
            enabled = enabled
        )
    }
}
