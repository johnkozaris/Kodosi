package com.kodosi.mobile.ui

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.core.net.toUri
import com.kodosi.mobile.R
import com.kodosi.mobile.runtime.NativeRuntime
import org.json.JSONObject

sealed interface LinkReview {
    data class Open(val address: String, val asks: Boolean) : LinkReview

    data class OnComputer(val name: String, val file: Boolean) : LinkReview

    data object Invalid : LinkReview
}

object LinkPolicy {
    data class InText(val range: IntRange, val address: String)
    private val addresses = Regex("""(?:https?://|mailto:)[^\s<>"'\\]+""", RegexOption.IGNORE_CASE)

    fun inText(text: CharSequence): Sequence<InText> = addresses.findAll(text).map { found ->
        var address = found.value.trimEnd('.', ',', ';')
        for ((open, close) in listOf('(' to ')', '[' to ']', '{' to '}')) {
            while (address.endsWith(close) && address.count { it == close } > address.count { it == open }) {
                address = address.dropLast(1)
            }
        }
        InText(found.range.first until found.range.first + address.length, address)
    }

    fun review(raw: String, computer: String?): LinkReview {
        val decision = NativeRuntime.linkDecision(raw.encodeToByteArray(), (computer ?: "").encodeToByteArray())
            ?.let { runCatching { JSONObject(it.decodeToString()) }.getOrNull() }
            ?: return LinkReview.Invalid
        val target = decision.optString("target")
        return when (decision.optString("action")) {
            "open" -> if (target.startsWith("file:")) LinkReview.Invalid else LinkReview.Open(target, asks = false)

            "ask" -> LinkReview.Open(target, asks = true)

            else -> when (val refusal = decision.optString("refusal")) {
                "fileElsewhere", "addressElsewhere" ->
                    LinkReview.OnComputer(decision.optString("place"), file = refusal == "fileElsewhere")

                else -> LinkReview.Invalid
            }
        }
    }
}

fun interface LinkOpener {
    fun open(address: String, computer: String?)

    fun open(address: String) = open(address, null)
}

val LocalLinkOpener = staticCompositionLocalOf<LinkOpener> { LinkOpener { _, _ -> } }

@Composable
fun LinkActions(content: @Composable () -> Unit) {
    val context = LocalContext.current
    var pending by remember { mutableStateOf<Pair<String, LinkReview>?>(null) }
    val opener = remember(context) {
        LinkOpener { address, computer ->
            when (val review = LinkPolicy.review(address, computer)) {
                is LinkReview.Open -> {
                    if (review.asks) {
                        pending = review.address to review
                    } else if (!launch(context, review.address)) {
                        pending = review.address to LinkReview.Invalid
                    }
                }

                else -> pending = address to review
            }
        }
    }
    CompositionLocalProvider(LocalLinkOpener provides opener, content = content)
    pending?.let { (address, review) ->
        val opens = review is LinkReview.Open
        val title = stringResource(if (opens) R.string.open_app_link else R.string.open_link)
        KodosiDialog(title, { pending = null }, keys = {
            KodosiTextButton(stringResource(R.string.cancel)) { pending = null }
            if (opens) {
                KodosiTextButton(stringResource(R.string.open_link)) {
                    pending = if (launch(context, address)) null else address to LinkReview.Invalid
                }
            } else {
                KodosiTextButton(stringResource(R.string.copy)) {
                    context.copyText(address)
                    pending = null
                }
            }
        }) {
            Text(
                when (review) {
                    is LinkReview.OnComputer -> stringResource(R.string.link_on_computer, review.name)
                    is LinkReview.Open -> address
                    LinkReview.Invalid -> stringResource(R.string.invalid_link)
                }
            )
        }
    }
}

private fun launch(context: Context, address: String): Boolean =
    context.launchExternal(Intent(Intent.ACTION_VIEW, address.toUri()).addCategory(Intent.CATEGORY_BROWSABLE))

internal fun Context.copyText(text: String, label: String = "") =
    getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText(label, text))

internal fun Context.shareText(text: String) {
    val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text)
    startActivity(Intent.createChooser(send, null))
}

internal fun Context.launchExternal(intent: Intent): Boolean = try {
    startActivity(intent)
    true
} catch (_: ActivityNotFoundException) {
    false
} catch (_: SecurityException) {
    false
}
