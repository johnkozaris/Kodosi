package com.kodosi.mobile.share

import android.app.Application
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.BuildConfig.KODOSI_MESSAGE_MAX_FILES
import com.kodosi.mobile.R
import com.kodosi.mobile.SentFiles
import com.kodosi.mobile.chat.dock.DraftThumbnailSide
import com.kodosi.mobile.chat.draft.DraftAttachments
import com.kodosi.mobile.runtime.RuntimeFailure
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch

sealed interface ShareDestination {
    data class Dosi(val device: String?) : ShareDestination

    data class Session(val id: String, val incarnation: String? = null) : ShareDestination
}

internal class IncomingShare(val account: String, text: String, val streams: List<Uri>, val shortcutId: String?) {
    val words = TextFieldState(text)
    val attachments = DraftAttachments({ sending }) { failure = null }
    var ready by mutableStateOf(false)
    var sending by mutableStateOf(false)
    var failure by mutableStateOf<String?>(null)
    var unconfirmed by mutableStateOf(false)

    class TextTooLong : IllegalArgumentException()

    val directDestination: ShareDestination?
        get() = when {
            shortcutId == ShareShortcuts.DOSI -> ShareDestination.Dosi(null)

            shortcutId?.startsWith(ShareShortcuts.SESSION_PREFIX) == true ->
                shortcutId.removePrefix(ShareShortcuts.SESSION_PREFIX)
                    .takeIf { it.isNotEmpty() }
                    ?.let(ShareDestination::Session)

            else -> null
        }

    fun message(): String {
        val text = words.text.toString().trim()
        if (text.encodeToByteArray().size > MAX_TEXT_BYTES) throw TextTooLong()
        return text
    }

    companion object {
        private const val MAX_TEXT_BYTES = 24 * 1024

        fun read(context: Context, intent: Intent, account: String, grantedByCaller: (Uri) -> Boolean): IncomingShare {
            val mostFiles = KODOSI_MESSAGE_MAX_FILES
            val streams = linkedSetOf<Uri>()
            val words = linkedSetOf<String>()
            var bytes = 0
            fun addText(text: CharSequence?) {
                if (text == null) return
                if (text.length > MAX_TEXT_BYTES) throw TextTooLong()
                val value = text.toString().trim()
                if (value.isEmpty() || !words.add(value)) return
                bytes += value.encodeToByteArray().size + if (words.size > 1) 1 else 0
                if (bytes > MAX_TEXT_BYTES) throw TextTooLong()
            }
            fun addUri(uri: Uri) {
                // A grant from another caller already held by this process does not authorize this share.
                require((intent.flags and Intent.FLAG_GRANT_READ_URI_PERMISSION) != 0)
                require(SentFiles.hasReadGrant(context, uri) && grantedByCaller(uri))
                streams += uri
                require(streams.size <= mostFiles)
            }
            when (intent.action) {
                Intent.ACTION_SEND -> {
                    if (intent.hasExtra(Intent.EXTRA_STREAM)) {
                        val file = intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
                        addUri(requireNotNull(file))
                    }
                    addText(intent.getCharSequenceExtra(Intent.EXTRA_TEXT))
                }

                Intent.ACTION_SEND_MULTIPLE -> {
                    if (intent.hasExtra(Intent.EXTRA_STREAM)) {
                        val files =
                            requireNotNull(intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java))
                        require(files.size <= mostFiles)
                        files.forEach(::addUri)
                    }
                    // Senders use both the single-caption and per-file forms of EXTRA_TEXT.
                    @Suppress("DEPRECATION")
                    when (val captions = intent.extras?.get(Intent.EXTRA_TEXT)) {
                        null -> Unit

                        is CharSequence -> addText(captions)

                        is List<*> -> {
                            require(captions.size <= mostFiles)
                            captions.forEach { addText(it as CharSequence?) }
                        }

                        else -> throw IllegalArgumentException()
                    }
                }

                else -> throw IllegalArgumentException()
            }
            fun addLinkOrStream(uri: Uri) {
                if (uri.scheme == "https" || uri.scheme == "http") addText(uri.toString()) else addUri(uri)
            }
            intent.clipData?.let { clip ->
                require(clip.itemCount <= mostFiles + 1)
                for (i in 0 until clip.itemCount) {
                    val item = clip.getItemAt(i)
                    addText(item.text)
                    item.uri?.let(::addLinkOrStream)
                }
            }
            intent.data?.let(::addLinkOrStream)
            if (words.isEmpty()) addText(intent.getCharSequenceExtra(Intent.EXTRA_SUBJECT))
            require(words.isNotEmpty() || streams.isNotEmpty())
            val shortcut = intent.getStringExtra(Intent.EXTRA_SHORTCUT_ID)
            return IncomingShare(account, words.joinToString("\n"), streams.toList(), shortcut)
        }
    }
}

/** What another app shared with Kodosi. One at a time: it waits here until the person sends it or puts it away. */
internal class IncomingShares(
    private val model: AppModel,
    private val application: Application,
    private val scope: CoroutineScope
) {
    var current by mutableStateOf<IncomingShare?>(null)
        private set

    /** Takes what another app sent. Returns why it could not, in words for the person. */
    suspend fun receive(intent: Intent, grantedByCaller: (Uri) -> Boolean): String? {
        val account = model.account.state.value
        val owner = when {
            account.isReady -> account.userId
            !account.settled -> account.userId ?: model.preferences.lastAccount
            else -> null
        } ?: return application.getString(R.string.share_sign_in)
        if (current != null) return application.getString(R.string.share_pending)
        val share = try {
            IncomingShare.read(application, intent, owner, grantedByCaller)
        } catch (_: IncomingShare.TextTooLong) {
            return application.getString(R.string.share_text_too_long)
        } catch (_: RuntimeException) {
            return application.getString(R.string.share_unreadable)
        }
        model.dosiTalk.forgetWish()
        current = share
        try {
            val side = (DraftThumbnailSide.value * application.resources.displayMetrics.density).roundToInt()
            share.attachments.add(application, share.streams, side) {
                if (current !== share) throw RuntimeFailure(model.words.accountChanged)
            }
            share.attachments.refusal?.let { return it }
            if (current !== share) return model.words.accountChanged
            share.ready = true
            return null
        } finally {
            if (!share.ready) dismiss(share)
        }
    }

    fun dismiss(share: IncomingShare? = current) {
        if (share == null || current !== share) return
        current = null
        if (!share.sending) {
            scope.launch(start = CoroutineStart.UNDISPATCHED) { share.attachments.discard(share.attachments.items) }
        }
    }

    fun send(share: IncomingShare, action: ShareAction) {
        val may = model.presence.inFront && !model.lock.locked.value
        if (current !== share || !share.ready || share.sending || !may) return
        scope.launch(start = CoroutineStart.UNDISPATCHED) { deliverShare(model, application, share, action) }
    }
}
