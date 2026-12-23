package com.kodosi.mobile.sessions

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.text.Html
import androidx.core.content.FileProvider
import com.kodosi.mobile.SentFiles
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Puts what a program in the terminal copied on the clipboard. The first byte says what it is. False if it failed. */
internal suspend fun Context.putOnClipboard(content: ByteArray): Boolean {
    val clipboard = getSystemService(ClipboardManager::class.java)
    try {
        when (content[0].toInt() and 7) {
            1 -> clipboard.setPrimaryClip(ClipData.newPlainText("", content.decodeToString(1)))

            2 -> {
                val file = withContext(Dispatchers.IO) {
                    SentFiles.clipboardPicture(this@putOnClipboard).also { file ->
                        file.parentFile?.mkdirs()
                        file.outputStream().use { it.write(content, 1, content.size - 1) }
                    }
                }
                val uri = FileProvider.getUriForFile(this, "$packageName.files", file)
                clipboard.setPrimaryClip(ClipData.newUri(contentResolver, "", uri))
            }

            3 -> {
                val html = content.decodeToString(1)
                val text = Html.fromHtml(html, Html.FROM_HTML_MODE_COMPACT)
                clipboard.setPrimaryClip(ClipData.newHtmlText("", text, html))
            }

            4 -> clipboard.clearPrimaryClip()
        }
        return true
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (_: Exception) {
        return false
    }
}
