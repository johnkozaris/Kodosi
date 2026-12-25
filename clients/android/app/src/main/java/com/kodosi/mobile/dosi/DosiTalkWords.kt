package com.kodosi.mobile.dosi

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.os.ParcelFileDescriptor
import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import android.util.Log
import com.kodosi.mobile.BuildConfig.KODOSI_MICROPHONE_RATE
import com.kodosi.mobile.talk.SpeechHearing
import com.kodosi.mobile.talk.TalkNote
import com.kodosi.mobile.talk.spokenLanguages
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.Locale

private const val TAG = "Kodosi"

private const val SETTLE_MILLIS = 1_500L

private val SILENCE = ByteArray(KODOSI_MICROPHONE_RATE / 2 * Short.SIZE_BYTES)

private const val UNREAD_BYTES = KODOSI_MICROPHONE_RATE * Short.SIZE_BYTES * 2

internal class DosiTalkWords(
    context: Context,
    private val words: (done: String, pending: String, from: Double, to: Double, settled: Boolean) -> Unit,
    private val listening: (Boolean) -> Unit,
    private val stopped: (TalkNote?) -> Unit
) {
    private class Feed(val from: Double) {
        private val pipe = ParcelFileDescriptor.createPipe()
        val source: ParcelFileDescriptor get() = pipe[0]
        var to: Double? = null

        var open = ""

        private var missed = 0

        var unread = 0
            private set

        init {
            Os.fcntlInt(pipe[1].fileDescriptor, OsConstants.F_SETFL, OsConstants.O_NONBLOCK)
        }

        fun write(bytes: ByteArray, count: Int) {
            val written = try {
                Os.write(pipe[1].fileDescriptor, bytes, 0, count)
            } catch (_: ErrnoException) {
                0
            }
            if (written < count) missed++
            unread = if (written == count) 0 else unread + count - written
        }

        fun end(at: Double) {
            to = at
            write(SILENCE, SILENCE.size)
            close(pipe[1])
        }

        private fun close(end: ParcelFileDescriptor) {
            try {
                end.close()
            } catch (error: IOException) {
                Log.w(TAG, "Could not close the speech recognizer pipe.", error)
            }
        }

        fun close() {
            if (missed > 0) {
                Log.w(TAG, "The recognizer of a talk with Dosi missed $missed pieces of the microphone's sound.")
            }
            pipe.forEach(::close)
        }
    }

    private val hearing = SpeechHearing(context, Heard(), KODOSI_MICROPHONE_RATE) {
        synchronized(feeds) { feeds.first().also { heard = it } }.source
    }
    private val english = english(context)

    private val feeds = ArrayDeque<Feed>()
    private var samples = 0L
    private var bytes = ByteArray(0)

    private var heard: Feed? = null

    private val clock = Handler(Looper.getMainLooper())
    private val settled = Runnable {
        ended(null)
        hearing.restart()
    }
    private val stuck = Runnable {
        Log.w(TAG, "The recognizer of a talk with Dosi does not take the microphone's sound.")
        stop()
        stopped(TalkNote.UNAVAILABLE.takeUnless { told })
    }

    private var told = false

    fun start(names: List<String>) {
        synchronized(feeds) { feeds.addLast(Feed(0.0)) }
        hearing.hints = names
        hearing.start(english)
    }

    fun stop() {
        hearing.stop()
        clock.removeCallbacksAndMessages(null)
        synchronized(feeds) {
            feeds.forEach(Feed::close)
            feeds.clear()
            heard = null
            samples = 0
        }
    }

    fun hear(sound: ShortArray, count: Int) {
        if (bytes.size < count * Short.SIZE_BYTES) bytes = ByteArray(count * Short.SIZE_BYTES)
        ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN).asShortBuffer().put(sound, 0, count)
        synchronized(feeds) {
            val feed = feeds.lastOrNull() ?: return
            val taken = feed.unread < UNREAD_BYTES
            feed.write(bytes, count * Short.SIZE_BYTES)
            samples += count
            if (taken && feed.unread >= UNREAD_BYTES) clock.post(stuck)
        }
    }

    fun settle() {
        synchronized(feeds) {
            val feed = feeds.lastOrNull() ?: return
            feed.end(position())
            feeds.addLast(Feed(position()))
        }
        if (!clock.hasCallbacks(settled)) clock.postDelayed(settled, SETTLE_MILLIS)
    }

    private fun position(): Double = samples.toDouble() / KODOSI_MICROPHONE_RATE

    private fun tell(feed: Feed, done: String, pending: String, settled: Boolean = false) {
        val to = synchronized(feeds) { feed.to ?: position() }
        told = told || done.isNotBlank() || pending.isNotBlank()
        words(done, pending, feed.from, to, settled)
    }

    private fun ended(settledWords: String?) {
        val feed = synchronized(feeds) {
            val feed = heard ?: return
            heard = null
            if (feed.to == null) {
                feed.end(position())
                feeds.addLast(Feed(position()))
            }
            feeds.remove(feed)
            feed
        }
        tell(feed, settledWords ?: feed.open, "", settled = true)
        feed.close()
        clock.removeCallbacks(settled)
        if (synchronized(feeds) { feeds.first().to } != null) clock.postDelayed(settled, SETTLE_MILLIS)
    }

    private inner class Heard : SpeechHearing.Hears {
        override fun listening(listens: Boolean) = this@DosiTalkWords.listening(listens)

        override fun level(rmsdB: Float) = Unit

        override fun quiet() = Unit

        override fun partial(words: String) {
            val feed = heard ?: return
            feed.open = words
            tell(feed, "", words)
        }

        override fun segment(words: String) {
            val feed = heard ?: return
            feed.open = ""
            tell(feed, words, "")
        }

        override fun sessionEnded(words: String?) = ended(words)

        override fun stopped(note: TalkNote?) {
            stop()
            this@DosiTalkWords.stopped(note)
        }
    }
}

private fun english(context: Context): List<Locale> =
    (spokenLanguages(context).filter { it.language == "en" } + Locale.US).distinct()
