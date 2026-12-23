package com.kodosi.mobile.share

import android.app.Application
import android.content.Intent
import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.DraftThumbnailSide
import com.kodosi.mobile.runtime.RuntimeFailure
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch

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
            !account.authResolved -> account.userId ?: model.preferences.lastAccount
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
        val may = model.inFront && !model.lock.locked.value
        if (current !== share || !share.ready || share.sending || !may) return
        scope.launch(start = CoroutineStart.UNDISPATCHED) { deliverShare(model, application, share, action) }
    }
}
