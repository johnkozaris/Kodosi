package com.kodosi.mobile.runtime

import com.kodosi.mobile.R

/** What the app itself says when something goes wrong, in the person's language. */
class Words(
    private val text: (Int) -> String,
    // A reference to the function would load the native library here, which only the thread that starts it may do.
    private val refusal: (Int) -> String? = { NativeRuntime.failureWords(it) }
) {
    val unavailable: String get() = text(R.string.runtime_unavailable)
    val takeoverFailed: String get() = text(R.string.takeover_failed)
    val didNotWork: String get() = text(R.string.did_not_work)
    val accountChanged: String get() = text(R.string.account_changed)
    val otherAccount: String get() = text(R.string.other_account)
    val signInEnded: String get() = text(R.string.sign_in_ended)
    val accountDeleted: String get() = text(R.string.account_deleted)
    val outcomeUnknown: String get() = text(R.string.outcome_unknown)
    val fellBehind: String get() = text(R.string.session_fell_behind)
    val inputTooLarge: String get() = text(R.string.terminal_input_too_large)
    val couldNotConnect: String get() = text(R.string.session_could_not_connect)
    val invalidControl: String get() = text(R.string.session_invalid_control)
    val storage: String get() = text(R.string.storage_failed)
    val damaged: String get() = text(R.string.runtime_damaged)
    val couldNotStart: String get() = text(R.string.runtime_could_not_start)

    fun rejected(code: Int): String = refusal(code) ?: didNotWork
}
