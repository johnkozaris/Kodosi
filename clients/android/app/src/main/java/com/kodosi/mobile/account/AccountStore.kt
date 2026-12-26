package com.kodosi.mobile.account

import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.decoded
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.quietly
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.runtime.value
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject

@Serializable
data class Device(
    val deviceId: String,
    val label: String,
    val recoveryKey: Boolean = false,
    /** What the person gives up when they remove it. */
    val removal: String = ""
)

@Serializable
data class DeviceRequest(val deviceLabel: String)

/** One computer of the person, as the engine lists it: which it is, and what it can do now. */
@Serializable
data class ComputerPower(
    val deviceId: String,
    val label: String = "",
    val online: Boolean = false,
    /** A session can start on it from this phone now. */
    val canStart: Boolean = false,
    val canSleep: Boolean = false,
    /** What it is and whether it is away, in a few words. */
    val kind: String? = null,
    val system: System? = null,
    val away: Away? = null,
    val wakes: Wakes? = null,
    val note: String? = null,
    val problem: String? = null,
    val checkLocalNetwork: Boolean = false,
    val sleepWarning: String? = null,
    val canWake: Boolean = false,
    val canTest: Boolean = false,
    val busy: Busy? = null,
    val keepAwake: KeepAwake? = null
) {
    @Serializable
    enum class System { MAC, WINDOWS, LINUX }

    @Serializable
    enum class Away { ASLEEP, OFFLINE }

    @Serializable
    enum class Wakes { TESTED, UNTESTED, BLOCKED }

    @Serializable
    enum class Busy { WAKING, TESTING }

    val waking: Boolean get() = busy == Busy.WAKING
}

/** When a computer stays awake. */
@Serializable
enum class KeepAwake { AGENTS, ALWAYS, NEVER }

/** A device wants to start fresh. The other devices can stop it until then. */
@Serializable
data class DeviceReset(val resetId: String, val deviceLabel: String, val readyAtMs: Long, val ready: Boolean)

data class AccountState(
    val userId: String? = null,
    val signIn: SignIn = SignIn(),
    /** The runtime said how the sign-in is. */
    val heard: Boolean = false,
    /** This phone first, then the others by name, and the recovery key at the end. */
    val devices: List<Device> = emptyList(),
    /** The person's computers by their id, in the engine's order. */
    val power: Map<String, ComputerPower> = emptyMap(),
    val online: Boolean = true,
    val requests: List<DeviceRequest> = emptyList(),
    /** Another device that wants to start fresh. */
    val otherReset: DeviceReset? = null,
    val creatingRecoveryKey: Boolean = false,
    /** A key that nobody has seen yet. The old one no longer works, so it stays until the person puts it away. */
    val newRecoveryKey: String? = null
) {
    val isReady: Boolean get() = signIn.step == SignIn.Step.READY

    /** It is certain whether somebody is signed in. */
    val settled: Boolean get() = signIn.step != SignIn.Step.RESTORING
    val selfDeviceId: String? get() = signIn.deviceId
    val hasRecoveryKey: Boolean get() = devices.any { it.recoveryKey }
    private fun Device.isOtherDevice() = deviceId != selfDeviceId && !recoveryKey

    fun otherDevice(id: String?): Device? = devices.firstOrNull { it.deviceId == id && it.isOtherDevice() }

    fun readyForSleep(id: String): ComputerPower? = power[id]?.takeIf { it.canSleep }

    /** The computers where a session can start from this phone now. */
    val computers: List<ComputerPower> get() = power.values.filter { it.canStart }

    val machines: List<ComputerPower> get() = power.values.toList()
    val asleep: List<ComputerPower> get() = power.values.filter { it.away == ComputerPower.Away.ASLEEP }

    fun isOnline(id: String?): Boolean = id != null && power[id]?.online == true
}

class AccountStore(
    private val commands: CommandSink,
    private val scope: CoroutineScope,
    private val language: () -> String
) {
    val state: StateFlow<AccountState>
        field = MutableStateFlow(AccountState())

    /** The page that the phone opened last. */
    private var opened: String? = null

    /** A new runtime says where the sign-in is. */
    fun forgetSignIn() = state.update { it.copy(signIn = SignIn(), heard = false) }

    /** Forgets what belonged to the account before. Where the sign-in is comes whole with each event. */
    fun reset(userId: String?) = state.update { AccountState(userId, it.signIn, it.heard) }

    fun receiveAccount(event: RuntimeEvent) {
        if (event.type != "account.state") event.untaken()
        val signIn = RuntimeJson.decodeFromJsonElement(SignIn.serializer(), event.payload)
        state.update { it.copy(signIn = signIn, heard = true) }
    }

    fun receiveDevices(event: RuntimeEvent) {
        when (event.type) {
            "devices.list" -> state.update {
                it.copy(devices = event.value("devices"), otherReset = (event["reset"] as? JsonObject)?.decoded())
            }

            "devices.link.snapshot" -> state.update { it.copy(requests = event.value("requests")) }

            else -> event.untaken()
        }
    }

    fun receivePower(event: RuntimeEvent) {
        if (event.type != "power.state") event.untaken()
        val computers: List<ComputerPower> = event.value("computers")
        state.update { it.copy(power = computers.associateBy(ComputerPower::deviceId)) }
    }

    fun receiveConnection(event: RuntimeEvent) {
        if (event.type != "connection.state") event.untaken()
        val online = event.bool("online") ?: return
        state.update { it.copy(online = online) }
    }

    fun retryConnection() {
        commands.perform("connection.retry")
    }

    /** Asks for something that shows by the state of the sign-in, also when it does not work. */
    private fun go(operation: String, fields: JsonObject = fields()) {
        scope.launch(start = CoroutineStart.UNDISPATCHED) { quietly { commands.request(operation, fields) } }
    }

    fun signIn() {
        val current = state.value
        if (!current.signIn.underWay && !current.isReady) restartSignIn()
    }

    fun restartSignIn() = go("auth.login.start", fields("browser" to "app", "language" to language()))

    /** Whether the phone did not open this page yet. A new activity shows the same state again. */
    fun opens(page: String): Boolean = (page != opened).also { opened = page }

    fun finishSignIn(answer: String) {
        if (state.value.signIn.step == SignIn.Step.BROWSER) go("auth.login.finish", fields("url" to answer))
    }

    fun cancelSignIn() = go("auth.login.cancel")

    fun requestDeviceApproval() = go("devices.link.startSelf")

    fun cancelDeviceApproval() = go("devices.link.cancelSelf")

    fun joinDevice(scanned: String): Boolean = when (state.value.signIn.step) {
        SignIn.Step.CHOOSING, SignIn.Step.SHOWING_CODE -> {
            go("devices.link.startSelf", fields("code" to scanned))
            true
        }

        else -> false
    }

    fun useRecoveryKey(key: String) {
        val trimmed = key.trim()
        if (trimmed.isNotEmpty()) go("devices.recovery.use", fields("key" to trimmed))
    }

    fun startFresh() = go("devices.reset")

    /** Stops the new start of this phone. */
    fun stopReset() {
        state.value.signIn.reset?.let { go("devices.reset.cancel", fields("resetId" to it.resetId)) }
    }

    /** Stops the new start of another device. */
    fun stopOtherReset() {
        state.value.otherReset?.let { commands.perform("devices.reset.cancel", fields("resetId" to it.resetId)) }
    }

    fun signOut() = commands.perform("auth.logout")

    suspend fun refreshDevices() {
        commands.request("devices.refresh")
    }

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

    fun keepAwake(deviceId: String, choice: KeepAwake) {
        commands.perform("power.keepAwake", fields("keepAwake" to choice, "computer" to deviceId))
    }

    suspend fun createRecoveryKey() {
        if (state.value.creatingRecoveryKey) return
        state.update { it.copy(creatingRecoveryKey = true) }
        try {
            val key = commands.request("devices.recovery.create").value<String>("key")
            state.update { it.copy(newRecoveryKey = key) }
        } finally {
            state.update { it.copy(creatingRecoveryKey = false) }
        }
    }

    fun dismissRecoveryKey() = state.update { it.copy(newRecoveryKey = null) }

    fun deleteAccount() = commands.perform("auth.deleteAccount")

    fun cancelDeletion() = commands.perform("auth.deleteAccount.cancel")
}
