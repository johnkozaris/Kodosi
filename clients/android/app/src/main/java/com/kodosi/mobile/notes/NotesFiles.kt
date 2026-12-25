package com.kodosi.mobile.notes

import android.content.ClipboardManager
import android.content.Context
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import android.util.Base64
import com.kodosi.mobile.SentFiles
import com.kodosi.mobile.bitmap
import com.kodosi.mobile.runtime.fields
import java.io.ByteArrayOutputStream
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject

/** Reads what a person gives to the notes, in the way that the page takes it. */
internal class NotesFiles(private val context: Context) {
    private val resolver = context.contentResolver

    /** Files for a page. One that is too large comes without its content, and the page says so. */
    suspend fun attachments(uris: List<Uri>): String = read(uris, ::attachment)

    /** Files that each become a note. One that cannot be read comes without its text, and the page says so. */
    suspend fun notes(uris: List<Uri>): String = read(uris) { uri ->
        fields("name" to name(uri), "text" to content(uri, MOST_NOTE_BYTES)?.decodeToString())
    }

    /** The first picture on the clipboard, if there is one. */
    suspend fun clipboardPicture(): String = withContext(Dispatchers.IO) {
        val picture = runCatching {
            val clip = checkNotNull(context.getSystemService(ClipboardManager::class.java).primaryClip)
            val uris = (0 until clip.itemCount).mapNotNull { clip.getItemAt(it).uri }
            attachment(uris.first { resolver.getType(it)?.startsWith(PICTURE) == true })
        }
        (picture.getOrNull() ?: JsonNull).toString()
    }

    private suspend fun read(uris: List<Uri>, one: (Uri) -> JsonObject?): String = withContext(Dispatchers.IO) {
        JsonArray(uris.take(MOST_FILES).mapNotNull { runCatching { one(it) }.getOrNull() }).toString()
    }

    private fun attachment(uri: Uri): JsonObject {
        val type = resolver.getType(uri) ?: "application/octet-stream"
        val picture = type.startsWith(PICTURE)
        val whole = content(uri, if (picture) MOST_PICTURE_BYTES else MOST_FILE_BYTES)
        val smaller = if (whole == null && picture) smaller(uri) else null
        val bytes = whole ?: smaller
        return fields(
            "name" to name(uri),
            "mime" to if (smaller == null) type else "image/webp",
            "size" to (bytes?.size ?: 0),
            "data" to bytes?.let { Base64.encodeToString(it, Base64.NO_WRAP) }
        )
    }

    private fun content(uri: Uri, most: Int): ByteArray? = runCatching {
        resolver.openInputStream(uri)?.use { it.readNBytes(most + 1) }?.takeIf { it.size <= most }
    }.getOrNull()

    /** The page makes every picture this small, and a whole photo takes much memory on its way there. */
    private fun smaller(uri: Uri): ByteArray? = runCatching {
        val picture = ImageDecoder.createSource(resolver, uri).bitmap(PICTURE_SIDE, ImageDecoder.ALLOCATOR_SOFTWARE)
        ByteArrayOutputStream().also { picture.compress(Bitmap.CompressFormat.WEBP_LOSSY, 90, it) }.toByteArray()
    }.getOrNull()

    private fun name(uri: Uri): String =
        SentFiles.about(resolver, uri).first ?: uri.lastPathSegment?.substringAfterLast('/') ?: "file"

    private companion object {
        const val PICTURE = "image/"
        const val PICTURE_SIDE = 1080
        const val MOST_FILES = 20
        const val MOST_NOTE_BYTES = 256 * 1024
        const val MOST_FILE_BYTES = 22 * 1024
        const val MOST_PICTURE_BYTES = 512 * 1024
    }
}
