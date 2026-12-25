package com.kodosi.mobile.dosi

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.ButtonKind
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.SpacedRow
import com.kodosi.mobile.ui.rememberWork

@Composable
internal fun DosiQuestion(model: AppModel, item: DosiItem, asked: DosiBody.Question) {
    var choices by rememberSaveable(item.id) { mutableStateOf<Set<String>>(emptySet()) }
    val own = rememberSaveable(item.id, saver = TextFieldState.Saver) { TextFieldState() }
    val work = rememberWork()
    fun answer(values: List<String>) = work.start { model.runAction { model.dosi.answer(item, values) } }
    Text(asked.question, style = KodosiType.subhead, color = KodosiTheme.colors.ink)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        asked.options.forEach { option ->
            KodosiButton(
                option,
                onClick = {
                    if (asked.multiple) {
                        choices = if (option in choices) choices - option else choices + option
                    } else {
                        answer(listOf(option))
                    }
                },
                kind = if (option in choices) ButtonKind.TINTED else ButtonKind.SECONDARY,
                size = ButtonSize.SMALL,
                enabled = !work.busy
            )
        }
    }
    SpacedRow(6.dp) {
        KodosiField(
            own,
            modifier = Modifier.weight(1f),
            placeholder = stringResource(R.string.your_answer),
            lineLimits = TextFieldLineLimits.SingleLine,
            enabled = !work.busy,
            compact = true,
            textStyle = KodosiType.footnote
        )
        if (asked.multiple || own.text.isNotBlank()) {
            val values = asked.options.filter(choices::contains) +
                listOfNotNull(own.text.toString().trim().takeIf(String::isNotEmpty))
            KodosiButton(
                stringResource(R.string.send),
                { answer(values) },
                size = ButtonSize.SMALL,
                enabled = !work.busy && values.isNotEmpty()
            )
        }
    }
}
