package com.kodosi.mobile.chat

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.speech.SpeechRecognizer
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.LifecycleResumeEffect
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.sessions.agentLabel
import com.kodosi.mobile.ui.RuntimePermission
import com.kodosi.mobile.ui.appPreferences
import com.kodosi.mobile.ui.rememberRuntimePermission

private const val PAUSE_MILLIS = 6_000L

private const val IDLE_MILLIS = 30_000L

// A recognizer still holds the last words when someone is done.
private const val LAST_WORDS_MILLIS = 1_000L

// The first dictation may have to wait until its speech model is downloaded.
private const val START_MILLIS = 120_000L

@Stable
internal class ChatTalk(private val context: Context, private val keep: (String) -> Unit) {
    var on by mutableStateOf(false)
        private set

    var listening by mutableStateOf(false)
        private set

    var words by mutableStateOf(HeardWords())
        private set

    var note by mutableStateOf<TalkNote?>(null)

    var level by mutableFloatStateOf(0f)
        private set

    var hints: List<String>
        get() = hearing.hints
        set(value) {
            hearing.hints = value
        }

    private val localAvailable = SpeechRecognizer.isOnDeviceRecognitionAvailable(context)
    val recognizes: Boolean get() = localAvailable || context.speechAccount.state.enabled

    val permitted: Boolean
        get() = context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED

    private var voice = TalkVoice()
    private var lastSound = 0L
    private var lastWord = 0L
    private var patience = START_MILLIS
    private var finishBy: Long? = null
    private val clock = Handler(Looper.getMainLooper())
    private val silent = Runnable { finish(if (listening || finishBy != null) null else TalkNote.FAILED) }
    private val hearing = SpeechHearing(context, Heard())
    private var cloud: SonioxHearing? = null
    val usingSoniox: Boolean get() = cloud != null

    fun start() {
        if (on) return
        MessageReader.stop()
        on = true
        listening = false
        note = null
        voice = TalkVoice()
        words = HeardWords()
        lastWord = SystemClock.uptimeMillis()
        lastSound = lastWord
        patience = START_MILLIS
        awaitMore()
        val speech = context.speechAccount
        val revision = speech.active
        if (revision == null) {
            hearing.start()
        } else {
            val input = SonioxHearing(speech, revision, Heard())
            cloud = input
            input.start()
        }
    }

    fun done() {
        if (!listening || finishBy != null) return finish()
        finishBy = SystemClock.uptimeMillis() + LAST_WORDS_MILLIS
        awaitMore()
        cloud?.flush() ?: hearing.flush()
    }

    fun end() = finish()

    fun cancel() = finish(keepWords = false)

    /** Ends the talk when nothing more comes. */
    private fun awaitMore() {
        clock.removeCallbacks(silent)
        val pause = if (words.isEmpty) Long.MAX_VALUE else lastSound + PAUSE_MILLIS
        clock.postAtTime(silent, minOf(finishBy ?: Long.MAX_VALUE, pause, lastWord + patience))
    }

    private fun heard(next: HeardWords) {
        if (!on) return
        if (next.spoken != words.spoken) {
            lastWord = SystemClock.uptimeMillis()
            lastSound = lastWord
        }
        words = next
        awaitMore()
    }

    private fun finish(why: TalkNote? = null, keepWords: Boolean = true) {
        if (!on) return
        clock.removeCallbacks(silent)
        on = false
        listening = false
        finishBy = null
        cloud?.stop() ?: hearing.stop()
        cloud = null
        level = 0f
        note = why
        val draft = words.message.trim()
        words = HeardWords()
        if (keepWords && draft.isNotEmpty()) keep(draft)
    }

    private inner class Heard : SpeechHearing.Hears {
        override fun listening(listens: Boolean) {
            if (!on) return
            listening = listens
            if (!listens) return
            lastWord = SystemClock.uptimeMillis()
            patience = IDLE_MILLIS
            awaitMore()
        }

        override fun level(rmsdB: Float) {
            if (!on) return
            level = ((rmsdB + 2f) / 12f).coerceIn(0f, 1f)
            val now = SystemClock.uptimeMillis()
            if (!voice.hears(rmsdB.fullScaleDecibels(), now)) return
            lastSound = now
            awaitMore()
        }

        override fun quiet() {
            level = 0f
        }

        override fun partial(words: String) = heard(this@ChatTalk.words.hearing(words))

        override fun segment(words: String) {
            heard(this@ChatTalk.words.settling(words, cloud != null))
            if (finishBy != null) finish()
        }

        override fun sessionEnded(words: String?) = segment(words.orEmpty())

        override fun stopped(note: TalkNote?) = finish(note)
    }
}

@Composable
private fun talkHints(session: RuntimeSession, folder: String?): List<String> = listOfNotNull(
    agentLabel(session.agent),
    session.name,
    folder?.trimEnd('/', '\\')?.substringAfterLast('/')?.substringAfterLast('\\'),
    session.projectName
).map { it.replace(NAME_SEPARATORS, " ").trim() }.filter { it.isNotEmpty() }.distinct()

private val NAME_SEPARATORS = Regex("""[-_./\\]+""")

@Composable
internal fun rememberChatTalk(chat: SessionChat, session: RuntimeSession, view: ChatView): ChatTalk {
    val context = LocalContext.current
    val target = view.target
    val talk = remember(chat, target) {
        ChatTalk(context) { chat.keep(it, target) }
    }
    val hints = talkHints(session, view.facts.folder)
    SideEffect { talk.hints = hints }
    LifecycleResumeEffect(talk) { onPauseOrDispose { talk.end() } }
    LaunchedEffect(talk, talk.on) { if (talk.on) chat.watch() }
    val writable = view.canCompose
    SideEffect(talk, writable) { if (!writable) talk.end() }
    return talk
}

internal class TalkStart(val microphone: RuntimePermission, private val run: () -> Unit) {
    operator fun invoke() = run()
}

@Composable
internal fun rememberTalkStart(denied: () -> Unit, start: () -> Unit): TalkStart {
    val context = LocalContext.current
    val preferences = remember(context) { appPreferences(context) }
    val microphone = rememberRuntimePermission(Manifest.permission.RECORD_AUDIO, preferences)
    return TalkStart(microphone) {
        microphone.request { granted -> if (granted) start() else denied() }
    }
}

internal data class HeardWords(val settled: String = "", val tentative: String = "") {
    val message: String get() = joinedWords(settled, tentative)

    val isEmpty: Boolean get() = message.isBlank()

    val spoken: String get() = spokenOf(message)

    fun hearing(words: String): HeardWords = copy(tentative = opening(words))

    fun settling(words: String, requireFinal: Boolean = false): HeardWords {
        val heard = opening(words).takeIf { spokenOf(it).isNotEmpty() } ?: if (requireFinal) "" else tentative
        return copy(settled = joinedWords(settled, heard), tentative = "")
    }

    private fun opening(words: String): String {
        val trimmed = words.trim()
        if (settled.isNotEmpty()) return trimmed
        return trimmed.trimStart { it.isWhitespace() || it.code.isClosingPunctuation() }
    }
}

private fun spokenOf(words: String): String = buildString {
    words.lowercase().codePoints().forEach { if (Character.isLetterOrDigit(it)) appendCodePoint(it) }
}

internal fun joinedWords(before: String, after: String): String {
    if (before.isEmpty()) return after
    if (after.isEmpty()) return before
    val last = before.codePointBefore(before.length)
    val first = after.codePointAt(0)
    val close = Character.isWhitespace(last) || Character.isWhitespace(first) || first.isClosingPunctuation() ||
        last.writesWithoutSpaces() || first.writesWithoutSpaces()
    return if (close) before + after else "$before $after"
}

private fun Int.writesWithoutSpaces(): Boolean = this in 0x3000..0x30FF || this in 0x31F0..0x31FF ||
    this in 0x3400..0x4DBF || this in 0x4E00..0x9FFF || this in 0xF900..0xFAFF || this in 0xFF00..0xFFEF ||
    this in 0x20000..0x2FA1F

private fun Int.isClosingPunctuation(): Boolean = when (Character.getType(this).toByte()) {
    Character.CONNECTOR_PUNCTUATION, Character.DASH_PUNCTUATION, Character.END_PUNCTUATION,
    Character.FINAL_QUOTE_PUNCTUATION -> true

    Character.OTHER_PUNCTUATION -> this != '¿'.code && this != '¡'.code

    else -> false
}

internal class TalkVoice {
    private var floor: Double? = null
    private var lastSound: Long? = null

    fun hears(decibels: Double, atMillis: Long): Boolean {
        val elapsed = lastSound?.let { (atMillis - it) / 1000.0 } ?: 0.0
        lastSound = atMillis
        val steady = floor
        if (steady == null) {
            floor = decibels
            return false
        }
        floor = minOf(decibels, steady + RISE * elapsed)
        return decibels > maxOf(steady, QUIETEST) + MARGIN
    }

    private companion object {
        const val RISE = 3.0
        const val MARGIN = 12.0
        const val QUIETEST = -60.0
    }
}
