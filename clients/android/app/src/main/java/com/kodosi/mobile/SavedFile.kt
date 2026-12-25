package com.kodosi.mobile

import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import com.kodosi.mobile.runtime.RuntimeFailure
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Writes a file where the person chose. The system makes it there first, so it goes again when that does not work. */
internal suspend fun Context.saveFile(place: Uri, content: suspend () -> ByteArray) {
    try {
        val bytes = content()
        val written = withContext(Dispatchers.IO) {
            runCatching { checkNotNull(contentResolver.openOutputStream(place, "wt")).use { it.write(bytes) } }
        }
        if (written.isFailure) throw RuntimeFailure(getString(R.string.file_not_saved))
    } catch (failure: Exception) {
        runCatching { DocumentsContract.deleteDocument(contentResolver, place) }.onFailure(failure::addSuppressed)
        throw failure
    }
}
