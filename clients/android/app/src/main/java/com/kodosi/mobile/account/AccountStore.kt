package com.kodosi.mobile.account

import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.Words
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.runtime.strings
import com.kodosi.mobile.runtime.value
import java.text.Collator
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.serializer
import kotlinx.serialization.json.JsonObject

@Serializable
data class Device(val deviceId: String, val label: String, val recoveryKey: Boolean = false)

@Serializable
data class DeviceRequest(val deviceLabel: String)

@Serializable
data class ComputerPower(
    val deviceId: String,
    val system: String? = null,
    val away: String? = null,
    val wakes: String? = null,
    val note: String? = null,
    val problem: String? = null,
    val checkLocalNetwork: Boolean = false,
    val sleepWarning: String? = null,
    val canWake: Boolean = false,
    val canTest: Boolean = false,
    val busy: String? = null,
    val keepAwake: String = "agents"
) {
    val waking: Boolean get() = busy == "waking"
}

@Serializable
data class DeviceReset(val resetId: String, val deviceLabel: String, val thisDevice: Boolean, val readyAtMs: Long)

data class AccountState(
    val userId: String? = null,
    val displayName: String? = null,
    val authResolved: Boolean = false,
    val localDeviceEnrolled: Boolean = false,
    val selfDeviceId: String? = null,
    val stage: SignInStage = SignInStage.Idle,
    val signInPage: String? = null,
    val devices: List<Device> = emptyList(),
    val onlineHosts: Set<String> = emptySet(),
    val power: Map<String, ComputerPower> = emptyMap(),
    val restoring: String? = null,
    val online: Boolean = true,
    val requests: List<DeviceRequest> = emptyList(),
    val reset: DeviceReset? = null,
    /** A key that nobody has seen yet. The old one no longer works, so it stays until the person puts it away. */
    val newRecoveryKey: String? = null,
    val deletionPage: String? = null,
    val deleting: Boolean = false
) {
    val isReady: Boolean get() = userId != null && localDeviceEnrolled
    val needsOnboarding: Boolean get() = authResolved && !isReady
    private fun Device.isOtherDevice() = deviceId != selfDeviceId && !recoveryKey

    fun otherDevice(id: String?): Device? = devices.firstOrNull { it.deviceId == id && it.isOtherDevice() }

    fun readyForSleep(id: String): ComputerPower? {
        if (!online || !localDeviceEnrolled || id !in onlineHosts || otherDevice(id) == null) return null
        return power[id]?.takeIf { it.away == null && it.busy == null && !it.canWake }
    }

    val computers: List<Device> get() = devices.filter {
        it.isOtherDevice() && it.deviceId in onlineHosts
    }.sortedWith(byName(Device::label, Device::deviceId))

    val machines: List<Device> get() = devices.filter {
        it.isOtherDevice() && (it.deviceId in onlineHosts || it.deviceId in power)
    }.sortedWith(byName(Device::label, Device::deviceId))
    val asleep: List<Device> get() = devices.filter { power[it.deviceId]?.away == "asleep" }
        .sortedWith(byName(Device::label, Device::deviceId))
}

internal fun <T> byName(name: (T) -> String, id: (T) -> String): Comparator<T> {
    val collator = Collator.getInstance().apply { strength = Collator.SECONDARY }
    return Comparator { left, right ->
        collator.compare(name(left), name(right)).takeIf { it != 0 } ?: id(left).compareTo(id(right))
    }
}

class AccountStore(
    private val commands: CommandSink,
    private val scope: CoroutineScope,
    private val words: Words,
    private val language: () -> String
) {
    val state: StateFlow<AccountState>
        field = MutableStateFlow(AccountState())
    var notify: (String) -> Unit = {}

    fun reset(userId: String?) {
        state.update { current ->
            val pending = current.stage.takeIf { current.userId == userId && it.isPending }
            AccountState(userId = userId, stage = pending ?: SignInStage.Idle)
        }
    }

    fun receiveAuth(event: RuntimeEvent) {
        if (event.type != "auth.restoring" && event.type != "auth.deletion_pending") {
            state.update { it.copy(restoring = null) }
        }
        when (event.type) {
            "auth.ready" -> receiveReady(event)

            "auth.required" -> receiveRequired(event)

            "auth.restoring" -> state.update { it.copy(restoring = event.string("reason")) }

            "auth.browser" -> {
                val page = event.string("url")?.let(ExternalAuthUrl::parse)
                state.update { it.copy(stage = SignInStage.AwaitingBrowser, signInPage = page) }
            }

            "auth.finalizing" -> state.update { it.copy(stage = SignInStage.Finalizing, signInPage = null) }

            "auth.deletion_pending" -> state.update {
                it.copy(deletionPage = event.string("confirmationUri")?.let(ExternalAuthUrl::parse), deleting = true)
            }
        }
    }

    fun receiveDevices(event: RuntimeEvent) {
        when {
            event.type == "devices.list" -> receiveList(event)

            event.type == "devices.link.snapshot" -> state.update { it.copy(requests = event.value("requests")) }

            event.type == "devices.hosts" -> {
                val ids = event["deviceIds"]?.let {
                    RuntimeJson.decodeFromJsonElement(ListSerializer(String.serializer()), it)
                }
                state.update { it.copy(onlineHosts = ids.orEmpty().toSet()) }
            }

            event.type == "devices.link.selfResolved" -> {
                state.update {
                    if (it.stage is SignInStage.TrustingDevice && event.string("outcome") != "approved") {
                        it.copy(stage = SignInStage.TrustingDevice(DeviceTrust.Choose))
                    } else {
                        it
                    }
                }
                commands.perform("devices.refresh")
            }

            event.type == "devices.link.resolved" -> commands.perform("devices.refresh")
        }
    }

    fun receivePower(event: RuntimeEvent) {
        if (event.type == "power.state") {
            val computers: List<ComputerPower> = event.value("computers")
            state.update { it.copy(power = computers.associateBy(ComputerPower::deviceId)) }
        }
    }

    fun receiveConnection(event: RuntimeEvent) {
        if (event.type != "connection.state") return
        val online = event.bool("online") ?: return
        state.update { it.copy(online = online) }
    }

    fun retryConnection() {
        commands.perform("connection.retry")
    }

    /** Shows why a step of signing in failed. False when it has no place there. */
    fun absorb(operation: String, message: String): Boolean {
        if (!operation.startsWith("auth.")) return false
        val current = state.value
        if (operation == "auth.deleteAccount") state.update { it.copy(deleting = false, deletionPage = null) }
        if (!current.stage.isPending && current.isReady) return false
        state.update { it.copy(stage = SignInStage.Failed(message), signInPage = null) }
        return current.needsOnboarding || current.userId == null
    }

    fun signIn() {
        val current = state.value
        when (current.stage) {
            SignInStage.Starting,
            SignInStage.AwaitingBrowser,
            SignInStage.Finalizing,
            is SignInStage.TrustingDevice
            -> Unit

            SignInStage.Idle, is SignInStage.Failed, SignInStage.SignedIn ->
                if (current.userId != null && !current.localDeviceEnrolled) {
                    state.update { it.copy(stage = SignInStage.TrustingDevice(DeviceTrust.Choose)) }
                } else {
                    restartSignIn()
                }
        }
    }

    fun restartSignIn() {
        state.update { it.copy(stage = SignInStage.Starting) }
        commands.perform(
            "auth.login.start",
            fields("browser" to "app", "language" to language())
        )
    }

    fun openedSignInPage() {
        state.update { it.copy(signInPage = null) }
    }

    fun finishSignIn(answer: String) {
        if (state.value.stage != SignInStage.AwaitingBrowser) return
        state.update { it.copy(stage = SignInStage.Finalizing, signInPage = null) }
        commands.perform("auth.login.finish", fields("url" to answer))
    }

    fun cancelSignIn() {
        when (state.value.stage) {
            SignInStage.Starting, SignInStage.AwaitingBrowser, SignInStage.Finalizing -> {
                commands.perform("auth.login.cancel")
                state.update { it.copy(stage = SignInStage.Idle, signInPage = null) }
            }

            else -> Unit
        }
    }

    fun failSignIn(message: String) {
        commands.perform("auth.login.cancel")
        state.update { it.copy(stage = SignInStage.Failed(message), signInPage = null) }
    }

    /** Does one step of trusting this phone. Its answer counts only while the person still waits for it. */
    private fun trust(
        step: DeviceTrust,
        operation: String,
        fields: JsonObject = fields(),
        next: (RuntimeEvent) -> DeviceTrust = { step }
    ) {
        val waiting = SignInStage.TrustingDevice(step)
        state.update { it.copy(stage = waiting) }
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            val reached = try {
                next(commands.request(operation, fields))
            } catch (failure: RuntimeFailure) {
                DeviceTrust.Failed(failure.message.orEmpty())
            }
            state.update { if (it.stage === waiting) it.copy(stage = SignInStage.TrustingDevice(reached)) else it }
        }
    }

    private fun approval(answer: RuntimeEvent): DeviceTrust =
        answer.string("code")?.let { DeviceTrust.PendingApproval(it, answer.payload.strings("qr")) }
            ?: DeviceTrust.Joining

    fun requestDeviceApproval() = trust(DeviceTrust.Requesting, "devices.link.startSelf", next = ::approval)

    fun cancelDeviceApproval() {
        commands.perform("devices.link.cancelSelf")
        state.update { it.copy(stage = SignInStage.TrustingDevice(DeviceTrust.Choose)) }
    }

    fun joinDevice(scanned: String): Boolean = when ((state.value.stage as? SignInStage.TrustingDevice)?.trust) {
        DeviceTrust.Choose, is DeviceTrust.PendingApproval, is DeviceTrust.Failed -> {
            trust(DeviceTrust.Joining, "devices.link.startSelf", fields("code" to scanned), ::approval)
            true
        }

        else -> false
    }

    fun useRecoveryKey(key: String) {
        val trimmed = key.trim()
        if (trimmed.isEmpty()) return
        trust(DeviceTrust.Recovering, "devices.recovery.use", fields("key" to trimmed))
    }

    fun startFresh() = trust(DeviceTrust.Resetting, "devices.reset")

    fun chooseTrust() {
        state.update { it.copy(stage = SignInStage.TrustingDevice(DeviceTrust.Choose)) }
    }

    fun signOut() = commands.perform("auth.logout")

    suspend fun checkDevice(code: String): String? =
        commands.request("devices.link.check", fields("code" to code.trim())).string("deviceLabel")

    suspend fun approveDevice(code: String) {
        commands.request("devices.link.approve", fields("code" to code.trim()))
    }

    suspend fun revokeDevice(device: Device) {
        if (device.deviceId == state.value.selfDeviceId) return
        commands.request("devices.revoke", fields("deviceId" to device.deviceId))
    }

    suspend fun sleepComputer(confirmed: ComputerPower) {
        if (state.value.readyForSleep(confirmed.deviceId) != confirmed) return
        commands.request("power.sleep", fields("computer" to confirmed.deviceId))
    }

    fun wakeComputer(deviceId: String) {
        commands.perform("power.wake", fields("deviceId" to deviceId))
    }

    fun testWake(confirmed: ComputerPower) {
        if (!confirmed.canTest || state.value.readyForSleep(confirmed.deviceId) != confirmed) return
        commands.perform("power.test", fields("deviceId" to confirmed.deviceId))
    }

    fun keepAwake(deviceId: String, choice: String) {
        commands.perform("power.keepAwake", fields("keepAwake" to choice, "computer" to deviceId))
    }

    suspend fun createRecoveryKey() {
        val key = commands.request("devices.recovery.create").value<String>("key")
        state.update { it.copy(newRecoveryKey = key) }
    }

    fun dismissRecoveryKey() = state.update { it.copy(newRecoveryKey = null) }

    fun stopReset() {
        val reset = state.value.reset ?: return
        commands.perform("devices.reset.cancel", fields("resetId" to reset.resetId))
    }

    fun deleteAccount() {
        state.update { it.copy(deleting = true) }
        commands.perform("auth.deleteAccount")
    }

    fun cancelDeletion() {
        state.update { it.copy(deleting = false, deletionPage = null) }
        commands.perform("auth.deleteAccount.cancel")
    }

    fun openedDeletionPage() {
        state.update { it.copy(deletionPage = null) }
    }

    private fun receiveList(event: RuntimeEvent) {
        val enrolled = event.bool("localDeviceEnrolled") ?: false
        val devices = event["devices"]?.let {
            RuntimeJson.decodeFromJsonElement(ListSerializer(Device.serializer()), it)
        }
        state.update {
            it.copy(
                selfDeviceId = event.string("selfDeviceId"),
                localDeviceEnrolled = enrolled,
                devices = devices.orEmpty(),
                reset = event["reset"]?.takeIf { it.toString() != "null" }?.let {
                    RuntimeJson.decodeFromJsonElement(DeviceReset.serializer(), it)
                },
                stage = if (enrolled && it.stage is SignInStage.TrustingDevice) SignInStage.SignedIn else it.stage
            )
        }
        val reset = state.value.reset
        if (!enrolled && reset?.thisDevice == true) {
            state.update { it.copy(stage = SignInStage.TrustingDevice(DeviceTrust.Waiting(reset.readyAtMs))) }
        }
    }

    private fun receiveReady(event: RuntimeEvent) {
        if (event.string("userId") != state.value.userId) {
            notify(words.otherAccount)
            return
        }
        val enrolled = event.bool("enrolled") != false
        state.update {
            it.copy(
                authResolved = true,
                signInPage = null,
                displayName = event.string("displayName") ?: it.displayName,
                localDeviceEnrolled = enrolled,
                stage = when {
                    enrolled -> SignInStage.SignedIn
                    it.stage is SignInStage.TrustingDevice -> it.stage
                    else -> SignInStage.TrustingDevice(DeviceTrust.Choose)
                }
            )
        }
    }

    private fun receiveRequired(event: RuntimeEvent) {
        state.update {
            it.copy(
                authResolved = true,
                signInPage = null,
                deleting = false,
                deletionPage = null,
                stage = if (it.stage is SignInStage.Failed) it.stage else SignInStage.Idle
            )
        }
        when (event.string("reason")) {
            "expired" -> notify(words.signInEnded)
            "accountDeleted" -> notify(words.accountDeleted)
        }
    }
}
