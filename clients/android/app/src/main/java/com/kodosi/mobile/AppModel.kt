package com.kodosi.mobile

import android.app.Application
import android.os.PowerManager
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kodosi.mobile.account.AccountStore
import com.kodosi.mobile.account.AppLock
import com.kodosi.mobile.account.SignIn
import com.kodosi.mobile.canvas.CanvasStore
import com.kodosi.mobile.canvas.DocumentLinks
import com.kodosi.mobile.canvas.DocumentPages
import com.kodosi.mobile.canvas.StreamingWifi
import com.kodosi.mobile.canvas.VideoPipes
import com.kodosi.mobile.chat.ChatStore
import com.kodosi.mobile.chat.DraftPlace
import com.kodosi.mobile.chat.MessageReader
import com.kodosi.mobile.chat.SpeechAccount
import com.kodosi.mobile.chat.UnsentWords
import com.kodosi.mobile.dosi.DosiStore
import com.kodosi.mobile.dosi.DosiTalk
import com.kodosi.mobile.dosi.DosiTalkService
import com.kodosi.mobile.dosi.DosiTalkStartActivity
import com.kodosi.mobile.dosi.computer
import com.kodosi.mobile.dosi.mayContinueTalk
import com.kodosi.mobile.dosi.talkComputer
import com.kodosi.mobile.notes.NotesPages
import com.kodosi.mobile.notifications.FirebaseConfiguration
import com.kodosi.mobile.notifications.MessagingService
import com.kodosi.mobile.notifications.PushRegistration
import com.kodosi.mobile.people.PeopleStore
import com.kodosi.mobile.projects.ProjectStore
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.NativeRuntime
import com.kodosi.mobile.runtime.NetworkWatch
import com.kodosi.mobile.runtime.RuntimeEnvironment
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.RuntimeEventFaults
import com.kodosi.mobile.runtime.RuntimeEventInbox
import com.kodosi.mobile.runtime.RuntimeHandle
import com.kodosi.mobile.runtime.Words
import com.kodosi.mobile.runtime.failureOf
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.sessions.Launcher
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.sessions.SessionNotifications
import com.kodosi.mobile.sessions.SessionStore
import com.kodosi.mobile.sessions.SessionVisits
import com.kodosi.mobile.share.IncomingShares
import com.kodosi.mobile.share.ShareShortcuts
import com.kodosi.mobile.sharing.SharingApprovals
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.launch
import kotlinx.coroutines.tasks.await
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/** What the app holds while its process lives, and how all of it follows the runtime. */
class AppModel(
    private val application: Application,
    val preferences: AppPreferences = AppPreferences(application),
    val notifications: SessionNotifications = SessionNotifications(application, preferences)
) {
    sealed interface Phase {
        data object Launching : Phase

        data object Ready : Phase

        data class Failed(val message: String) : Phase
    }

    data class SessionTarget(val id: String, val account: String)

    private val scope = MainScope()
    val words = Words(application::getString)
    val commands = CommandSink(words)
    val lock = AppLock(preferences)
    val phase: StateFlow<Phase>
        field = MutableStateFlow<Phase>(Phase.Launching)
    val notices: SharedFlow<String>
        field = MutableSharedFlow<String>(extraBufferCapacity = 8)

    val account = AccountStore(commands, scope) { AppLanguage.tag(application) }
    val people = PeopleStore(commands)
    val projects = ProjectStore(commands, scope)
    val sharing = SharingApprovals(commands)
    val sessions = SessionStore(commands)
    val visits = SessionVisits(commands, sessions, scope, words, notifications::showing)
    val links = DocumentLinks(commands, scope)
    val canvas = CanvasStore(commands, words, scope)
    val chats = ChatStore(commands, words, links, scope)
    val dosi = DosiStore(commands, scope)
    val video = VideoPipes(
        commands,
        wifi = StreamingWifi(application),
        power = application.getSystemService(PowerManager::class.java)
    )
    val push = PushRegistration(
        commands,
        scope,
        register = { MessagingService.register() ?: error(words.didNotWork) },
        unregister = MessagingService::unregister
    )
    internal val speech = SpeechAccount(commands, scope, ::notify)
    internal val dosiTalk = DosiTalk(application, commands, scope, ::notify).also { it.changed = ::reportLifecycle }
    internal val documents = DocumentPages(application, links, scope, ::notify)
    internal val notes = NotesPages(application, commands, scope)
    internal val shares = IncomingShares(this, application, scope)

    /** What the person wrote for a session that they have not started. */
    internal val firstWords = UnsentWords(commands, scope)
    private val launchers = mutableMapOf<String, Launcher>()

    /** What a person opened from outside the app. It waits here until the app can show it. */
    val sessionTarget = MutableStateFlow<SessionTarget?>(null)
    val friendInvite = MutableStateFlow<String?>(null)
    val deviceJoin = MutableStateFlow<String?>(null)

    var updateRequired by mutableStateOf(false)
        private set
    internal var inFront = false
        private set
    private var runtime: RuntimeHandle? = null
    private var consuming: Job? = null
    private var stopping: Job? = null
    private var accountKnown = false
    private var language = AppLanguage.tag(application)
    private val presence = ActivityReport("app.presence", commands, scope)
    private val lifecycle = ActivityReport("app.lifecycle", commands, scope)
    private val network = NetworkWatch(application) { networkChanged() }

    init {
        scope.launch(Dispatchers.IO) { SentFiles.keep(application) }
        scope.launch { ShareShortcuts.follow(application, this@AppModel) }
        scope.launch { notifications.follow(sessions.state, account.state) }
        commands.onFailure = ::notify
        scope.launch {
            combine(deviceJoin, account.state) { code, state -> code?.let { it to state.isReady } }
                .filterNotNull()
                .collect { (code, ready) ->
                    if (deviceJoin.value == code && (account.joinDevice(code) || ready)) {
                        deviceJoin.value = null
                    }
                }
        }
    }

    fun start() {
        if (runtime != null || phase.value is Phase.Failed) return
        val handle = RuntimeHandle(video)
        runtime = handle
        val previous = stopping
        consuming = scope.launch {
            previous?.join()
            val spoken = language
            val outcome = withContext(Dispatchers.IO) {
                try {
                    RuntimeEnvironment.install(application)
                } catch (failure: Exception) {
                    return@withContext RuntimeHandle.Start.Failed(words.storage)
                }
                handle.start(application, spoken)
            }
            when (outcome) {
                RuntimeHandle.Start.Started -> {
                    if (language != spoken) NativeRuntime.setLanguage(language)
                    commands.transport = handle::send
                    video.runtime = handle
                    visits.runtime = handle
                    dosiTalk.runtime = handle
                    consume(handle)
                }

                RuntimeHandle.Start.Incompatible -> fail(words.damaged)

                is RuntimeHandle.Start.Failed -> fail(outcome.message ?: words.couldNotStart)
            }
        }
    }

    fun retry() {
        if (runtime != null) stop()
        phase.value = Phase.Launching
        start()
    }

    private fun fail(message: String) {
        if (phase.value == Phase.Failed(message)) return
        shares.dismiss()
        stop()
        phase.value = Phase.Failed(message)
    }

    private fun stop() {
        dosiTalk.forgetWish()
        push.stop()
        resetStores(null)
        network.watch(false)
        accountKnown = false
        updateRequired = false
        commands.setAccount(null, 0)
        notes.reset()
        presence.reset()
        lifecycle.reset()
        commands.cancelPending()
        commands.transport = null
        video.runtime = null
        visits.runtime = null
        dosiTalk.runtime = null
        val handle = runtime ?: return
        runtime = null
        val consumer = consuming
        consuming = null
        consumer?.cancel()
        val previous = stopping
        stopping = scope.launch(Dispatchers.IO) {
            previous?.join()
            consumer?.join()
            handle.stop()
        }
    }

    private suspend fun consume(handle: RuntimeHandle) {
        flow { while (true) emit(handle.events.next() ?: break) }
            .buffer(Channel.RENDEZVOUS)
            .flowOn(Dispatchers.Default)
            .collect { arrival ->
                when (arrival) {
                    is RuntimeEventInbox.Arrival.Event -> try {
                        receive(arrival.event)
                    } catch (failure: IllegalArgumentException) {
                        RuntimeEventFaults.unreadable(arrival.event.type, failure.message.orEmpty())
                    }

                    is RuntimeEventInbox.Arrival.Unreadable -> RuntimeEventFaults.unreadable(null, arrival.reason)

                    is RuntimeEventInbox.Arrival.Behind -> {
                        RuntimeEventFaults.behind(arrival.events, arrival.bytes)
                        catchUp()
                    }
                }
            }
    }

    private fun catchUp() {
        commands.abandonPending()
        speech.interruptStreams()
        canvas.renewDesktops()
        links.renewAfterLoss()
        video.renewPipes()
        notes.renewAfterLoss()
        sharing.reset()
        commands.send("app.resync")
    }

    fun present(inFront: Boolean) {
        notifications.foreground = inFront
        if (this.inFront == inFront) return
        this.inFront = inFront
        reportPresence()
        reportLifecycle()
    }

    private fun reportPresence() {
        if (phase.value != Phase.Ready) return
        presence.report(if (inFront) "kodosi" else "away")
    }

    private fun reportLifecycle() {
        if (phase.value != Phase.Ready) return
        val awake = inFront || dosiTalk.phase != DosiTalk.Phase.OFF
        network.watch(awake)
        lifecycle.report(if (awake) "foreground" else "background")
    }

    private fun networkChanged() {
        if (phase.value != Phase.Ready) return
        reportPresence()
        reportLifecycle()
        commands.perform("app.network")
    }

    fun languageChanged() {
        val current = AppLanguage.tag(application)
        if (current != language) {
            language = current
            // A handle exists before the native library has finished loading on the IO thread.
            if (commands.transport != null) NativeRuntime.setLanguage(current)
            notifications.ensureChannels()
            DosiTalkService.ensureChannel(application)
        }
        offerTalk()
    }

    fun refresh() {
        if (phase.value != Phase.Ready) return
        listSessions()
        if (account.state.value.userId == null) return
        commands.perform("auth.refresh")
        refreshAccount()
    }

    private fun listSessions() {
        scope.launch(start = CoroutineStart.UNDISPATCHED) { sessions.list() }
    }

    private fun refreshAccount() {
        commands.perform("devices.refresh")
        people.refresh()
        projects.refresh()
    }

    private fun acceptAccount(event: RuntimeEvent): Boolean {
        if (!accountKnown || event.accountEpoch > commands.accountEpoch) {
            if (event.type !in setOf("account.state", "system.ready")) return false
            val restoring = !accountKnown && event.type == "system.ready" && event.accountUserId == null
            accountKnown = true
            if (event.type != "system.ready" || event.accountUserId != null) preferences.account(event.accountUserId)
            if (event.type == "system.ready") account.forgetSignIn()
            resetStores(event.accountUserId, restoring)
            commands.setAccount(event.accountUserId, event.accountEpoch)
            firstWords.open(DraftPlace.launcher)
        }
        return event.accountEpoch == commands.accountEpoch && event.accountUserId == commands.accountUserId
    }

    private fun resetStores(userId: String?, restoring: Boolean = false) {
        speech.reset()
        offerTalk()
        if (!restoring && shares.current?.account != userId) shares.dismiss()
        visits.reset()
        // An invite opened while signed out should survive enrollment. Work waiting for an
        // existing user must end with that account, even while the app is locked.
        val previous = account.state.value.userId
        if (previous != null) {
            dosiTalk.forgetWish()
            if (previous != userId) {
                friendInvite.value = null
                deviceJoin.value = null
            }
        }
        if (userId != null || previous != null) {
            if (sessionTarget.value?.account != userId) sessionTarget.value = null
        }
        val left = if (userId == null) !restoring else previous != null && previous != userId
        if (left) SentFiles.clipboardPicture(application).delete()
        dosiTalk.end()
        account.reset(userId)
        sessions.reset()
        launchers.clear()
        if (!restoring) notifications.account(null)
        projects.reset(userId)
        people.reset()
        sharing.reset()
        dosi.reset()
        firstWords.forget()
        MessageReader.stop()
        documents.reset()
        canvas.reset()
        chats.reset()
        links.closeAll()
        video.reset()
    }

    fun receive(event: RuntimeEvent) {
        if (event.type.startsWith("notes.")) return notes.receive(event)
        if (!acceptAccount(event)) return
        if (!event.type.startsWith("command.")) return dispatch(event)
        // Whoever asked hears the answer. A failure that nobody waits for is told here.
        if (!commands.receive(event) && event.type == "command.error") receiveError(event)
    }

    private fun receiveError(event: RuntimeEvent) {
        if (event.cause == "declined" || event.cause == "refresh") return
        notify(event.string("message") ?: words.didNotWork)
    }

    private fun dispatch(event: RuntimeEvent) {
        when (event.type.substringBefore('.')) {
            "system" -> receiveSystem(event)

            "account" -> receiveAccount(event)

            "devices" -> {
                account.receiveDevices(event)
                if (event.type == "devices.list") checkDosiTalkAccess()
                updatePush()
            }

            "connection" -> account.receiveConnection(event)

            "power" -> account.receivePower(event)

            "sessions", "session" -> {
                if (event.type == "session.file" && event.string("state") == "failed") {
                    notify(event.string("message") ?: words.didNotWork)
                }
                sessions.receive(event)
                visits.settle()
                observeCanvases()
            }

            "friends" -> people.receive(event)

            "sharing" -> sharing.receive(event)

            "project", "projects" -> projects.receive(event)

            "dosi" -> {
                dosi.receive(event)
                if (event.type == "dosi.canvases") observeCanvases()
                if (event.type == "dosi.snapshot") checkDosiTalkAccess()
            }

            "talk" -> dosiTalk.receive(event)

            "speech" -> {
                speech.receive(event)
                if (event.type == "speech.state") offerTalk()
            }

            "document" -> {
                links.receive(event)
                video.receive(event)
            }
        }
    }

    private fun receiveSystem(event: RuntimeEvent) {
        if (event.type == "system.updateRequired") updateRequired = true
        if (event.type != "system.ready") return
        speech.interruptStreams()
        phase.value = Phase.Ready
        presence.reset()
        lifecycle.reset()
        reportPresence()
        reportLifecycle()
        sessions.reportVisible()
        refresh()
    }

    private fun receiveAccount(event: RuntimeEvent) {
        val before = account.state.value
        account.receiveAccount(event)
        val now = account.state.value
        val signedOut = now.signIn.step == SignIn.Step.SIGNED_OUT
        if (signedOut) dosiTalk.forgetWish()
        checkDosiTalkAccess()
        if (shares.current != null && now.settled && !now.isReady) {
            shares.dismiss()
            notify(application.getString(R.string.share_sign_in))
        }
        val changed = !before.heard || before.signIn.step != now.signIn.step
        updatePush(force = now.isReady && changed)
        if (changed && (now.isReady || signedOut)) listSessions()
        if (changed && now.isReady) refreshAccount()
    }

    private fun observeCanvases() {
        val shown = sessions.state.value.sessions + dosi.state.value.canvases
        canvas.observe(shown)
        chats.keep(shown.mapTo(mutableSetOf()) { it.id })
        video.keep(shown)
    }

    fun canvasSession(id: String): RuntimeSession? =
        sessions.session(id) ?: dosi.state.value.canvases.firstOrNull { it.id == id }

    fun launcher(computer: String): Launcher = launchers.getOrPut(computer) { Launcher(commands, scope, computer) }

    /** The session that a notification of [target]'s account means now. */
    suspend fun resolve(target: SessionTarget): RuntimeSession? {
        fun shown() = sessions.notificationTarget(target.id)
            ?.takeIf { account.state.value.isReady && account.state.value.userId == target.account }
        if (!account.state.value.isReady || account.state.value.userId != target.account) return null
        shown()?.let { return it }
        sessions.list()
        return shown()
    }

    /** Drafts live as long as the app is open. */
    internal fun forgetDrafts() {
        shares.dismiss()
        if (!dosi.draft.sending) dosi.clearDraft()
    }

    internal fun wantTalk() {
        if (shares.current == null) dosiTalk.want()
    }

    internal fun startDosiTalk(device: String) {
        val may = inFront && !lock.locked.value && shares.current == null && dosiTalk.available && dosiTalk.permitted
        val computer = dosi.state.value.talkComputer(account.state.value)
        if (!may || computer?.device != device) return
        val names = listOf("Dosi", "Kodosi") +
            sessions.state.value.sessions.filter { !it.hidden }.map { it.name } +
            projects.state.value.projects.map { it.name }
        dosiTalk.start(computer, names)
    }

    private fun checkDosiTalkAccess() {
        val computer = dosiTalk.computer ?: return
        if (!dosi.state.value.mayContinueTalk(account.state.value, computer)) dosiTalk.end()
    }

    private fun offerTalk() = DosiTalkStartActivity.offer(application, dosiTalk.available)

    fun updatePush(force: Boolean = false, registered: String? = null): Long? {
        val current = account.state.value
        if (!current.settled) return null
        if (!preferences.state.value.notifications) notifications.dismiss()
        val user = current.userId.takeIf { current.isReady }
        notifications.account(user)
        if (!FirebaseConfiguration.available) return null
        return push.update(user, commands.accountEpoch, notifications.allowed, force, registered)
    }

    /** Registers for messages in the background, where no page starts the app. */
    internal suspend fun synchronizePush(): Boolean = withContext(Dispatchers.Main) {
        if (phase.value is Phase.Failed) retry() else start()
        refresh()
        withTimeoutOrNull(45_000) {
            val restored = combine(phase, account.state) { phase, account ->
                when {
                    phase is Phase.Failed -> false
                    account.settled -> true
                    else -> null
                }
            }.filterNotNull().first()
            if (!restored) return@withTimeoutOrNull false
            updatePush(force = true)?.let { push.await(it) } ?: true
        } ?: false
    }

    fun notify(message: String) {
        if (message.isNotEmpty()) notices.tryEmit(message)
    }

    suspend fun runAction(work: suspend () -> Unit) {
        failureOf(words.didNotWork) { work() }?.let(::notify)
    }

    /** Does what a person asked for, also when they leave the screen meanwhile, and says when it did not work. */
    fun act(work: suspend () -> Unit) {
        scope.launch(start = CoroutineStart.UNDISPATCHED) { runAction(work) }
    }
}
