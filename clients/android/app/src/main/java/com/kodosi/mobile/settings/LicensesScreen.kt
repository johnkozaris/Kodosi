package com.kodosi.mobile.settings

import android.content.Context
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.KodosiDialog
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.PageHeader

@Composable
fun LicensesScreen(back: () -> Unit) {
    val context = LocalContext.current
    var selected by remember { mutableStateOf<String?>(null) }
    val files = remember { licenseFiles(context, "licenses") }
    Column(Modifier.fillMaxSize()) {
        PageHeader(stringResource(R.string.licenses), back)
        LazyColumn(Modifier.weight(1f).padding(horizontal = 16.dp)) {
            items(files, key = { it }) { file ->
                KodosiTextButton(onClick = {
                    selected = file
                }) { Text(file.removePrefix("licenses/").removeSuffix(".txt")) }
            }
        }
    }
    selected?.let { file ->
        KodosiDialog(
            onDismissRequest = { selected = null },
            title = { Text(file.substringAfterLast('/')) },
            text = {
                androidx.compose.foundation.text.selection.SelectionContainer {
                    Text(
                        remember(file) { context.assets.open(file).bufferedReader().use { it.readText() } },
                        modifier = Modifier.verticalScroll(rememberScrollState()),
                        style = KodosiType.footnote
                    )
                }
            },
            confirmButton = { KodosiTextButton(onClick = { selected = null }) { Text(stringResource(R.string.close)) } }
        )
    }
}

private fun licenseFiles(context: Context, path: String): List<String> =
    context.assets.list(path).orEmpty().flatMap { name ->
        val child = "$path/$name"
        if (context.assets.list(child).isNullOrEmpty()) listOf(child) else licenseFiles(context, child)
    }
