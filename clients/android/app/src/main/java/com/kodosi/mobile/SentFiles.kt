package com.kodosi.mobile

import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Process
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import com.kodosi.mobile.BuildConfig.KODOSI_FILE_MAX_BYTES
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.clippedUtf8
import java.io.File
import java.io.IOException
import java.nio.file.Files
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

internal object SentFiles {
    private const val MOST_NAME_BYTES = 255

    private val SHOWN = arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)

    fun hasReadGrant(context: Context, uri: Uri): Boolean {
        val authority = uri.authority
        if (uri.scheme != ContentResolver.SCHEME_CONTENT || authority.isNullOrEmpty()) return false
        if (uri.encodedAuthority != authority || '@' in authority ||
            authority == "${context.packageName}.files"
        ) {
            return false
        }
        val provider = context.packageManager.resolveContentProvider(authority, 0)
        if (provider?.applicationInfo?.uid == Process.myUid()) return false
        val read = Intent.FLAG_GRANT_READ_URI_PERMISSION
        return context.checkUriPermission(uri, Process.myPid(), Process.myUid(), read) ==
            PackageManager.PERMISSION_GRANTED
    }

    /** The picture that a terminal copied last. The clipboard only holds its address. */
    fun clipboardPicture(context: Context) = File(context.cacheDir, "canvas/clipboard.png")

    fun keep(context: Context): File = synchronized(this) {
        val folder = File(context.cacheDir, "sent-files")
        if (!cleared) {
            folder.deleteRecursively()
            cleared = true
        }
        folder.mkdirs()
        folder
    }

    private var cleared = false

    suspend fun <T> stage(context: Context, prepare: suspend (File) -> T): T {
        var staged: File? = null
        try {
            return withContext(Dispatchers.IO) {
                val folder = Files.createTempDirectory(keep(context).toPath(), "stage-").toFile()
                staged = folder
                prepare(folder)
            }
        } catch (failure: Exception) {
            withContext(NonCancellable + Dispatchers.IO) { staged?.deleteRecursively() }
            if (failure is RuntimeFailure || failure is CancellationException) throw failure
            throw RuntimeFailure(context.getString(R.string.file_unreadable))
        }
    }

    /** What a file is called where it comes from, and how large it is, as far as that is known. */
    fun about(resolver: ContentResolver, uri: Uri): Pair<String?, Long?> = try {
        resolver.query(uri, SHOWN, null, null, null)?.use { cursor ->
            if (!cursor.moveToFirst()) return@use null
            fun column(name: String) = cursor.getColumnIndex(name).takeIf { it >= 0 && !cursor.isNull(it) }
            column(OpenableColumns.DISPLAY_NAME)?.let(cursor::getString) to
                column(OpenableColumns.SIZE)?.let(cursor::getLong)
        }
    } catch (_: UnsupportedOperationException) {
        null
    } catch (_: IllegalArgumentException) {
        null
    } ?: (null to null)

    suspend fun copy(context: Context, uri: Uri): File = copy(context, uri) { it }

    suspend fun <T> copy(
        context: Context,
        uri: Uri,
        refusal: String = context.getString(R.string.file_too_large, KODOSI_FILE_MAX_BYTES shr 20),
        prepare: (File) -> T
    ): T = stage(context) { folder ->
        val resolver = context.contentResolver
        val (shown, size) = about(resolver, uri)
        if (size != null && size > KODOSI_FILE_MAX_BYTES) throw RuntimeFailure(refusal)
        val file = File(folder, fileName(shown) { resolver.getType(uri) })
        val input = resolver.openInputStream(uri) ?: throw IOException("$uri has no content")
        input.use { from ->
            file.outputStream().use { to ->
                val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
                var copied = 0L
                while (true) {
                    currentCoroutineContext().ensureActive()
                    val read = from.read(buffer)
                    if (read < 0) break
                    copied += read
                    if (copied > KODOSI_FILE_MAX_BYTES) throw RuntimeFailure(refusal)
                    to.write(buffer, 0, read)
                }
                if (size != null && copied < size) throw IOException()
            }
        }
        prepare(file)
    }

    suspend fun <T> withCopy(context: Context, uri: Uri, use: suspend (File) -> T): T {
        val file = copy(context, uri)
        try {
            return use(file)
        } finally {
            discard(file)
        }
    }

    suspend fun discard(file: File) = discard(listOf(file))

    suspend fun discard(files: List<File>) {
        withContext(NonCancellable + Dispatchers.IO) {
            for (file in files) {
                file.delete()
                file.parentFile?.delete()
            }
        }
    }

    private fun fileName(shown: String?, type: () -> String?): String {
        val name = shown.orEmpty().replace('/', '_').replace('\u0000', '_').clippedUtf8(MOST_NAME_BYTES)
        if (name.isNotEmpty() && name != "." && name != "..") return name
        return type()?.let(MimeTypeMap.getSingleton()::getExtensionFromMimeType)?.let { "file.$it" } ?: "file"
    }
}
