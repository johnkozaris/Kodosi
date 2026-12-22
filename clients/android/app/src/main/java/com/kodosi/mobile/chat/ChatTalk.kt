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
    private val silent = Runnable { finish(if (listening) null else TalkNote.FAILED) }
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
internal fun rememberTalkStart(permitted: () -> Boolean, denied: () -> Unit, start: () -> Unit): TalkStart {
    val context = LocalContext.current
    val preferences = remember(context) { appPreferences(context) }
    val microphone = rememberRuntimePermission(Manifest.permission.RECORD_AUDIO, preferences) { granted ->
        if (granted) start() else denied()
    }
    return TalkStart(microphone) {
        if (permitted() || microphone.granted) start() else microphone.request()
    }
}
