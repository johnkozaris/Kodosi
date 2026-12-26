package com.kodosi.mobile.account

import com.kodosi.mobile.BuildConfig.KODOSI_SCANNED_APPROVE
import com.kodosi.mobile.BuildConfig.KODOSI_SCANNED_INVITE
import com.kodosi.mobile.BuildConfig.KODOSI_SCANNED_JOIN
import com.kodosi.mobile.runtime.NativeRuntime

/** What a text is for that a camera read or a link carried. The engine knows what each one looks like. */
enum class ScannedCode(private val number: Int) {
    INVITE(KODOSI_SCANNED_INVITE),
    JOIN(KODOSI_SCANNED_JOIN),
    APPROVE(KODOSI_SCANNED_APPROVE);

    companion object {
        fun of(text: String): ScannedCode? {
            val number = NativeRuntime.scanned(text.encodeToByteArray())
            return entries.find { it.number == number }
        }
    }
}
