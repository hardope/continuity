package app.continuity.android

import android.app.KeyguardManager
import android.app.NotificationManager
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.graphics.Point
import android.hardware.display.DisplayManager
import android.provider.Settings
import android.view.Display
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import uniffi.continuity_ffi.FfiMouseButton
import uniffi.continuity_ffi.FfiScreenSize
import uniffi.continuity_ffi.InputReceiver

/** Using this phone with a computer's keyboard and mouse: whether that's on,
 * and which computers were told no. Which ones may is kept by the engine
 * with the pairing (see ContinuityStore.inputPeers). */
object InputSharing {
    private const val PREFS_FILE = "input_sharing"
    private const val KEY_ENABLED = "enabled"
    private const val KEY_REFUSED = "refused"
    private const val NOTIFICATION_TAG = "input_request"

    private val _enabled = MutableStateFlow(false)
    val enabled: StateFlow<Boolean> = _enabled.asStateFlow()

    /** Computers that were turned down or turned off. They ask again at
     * every connection, and are answered without bothering anyone. */
    private var refused: Set<String> = emptySet()

    private var loaded = false

    @Synchronized
    fun load(context: Context) {
        if (loaded) return
        val prefs = context.getSharedPreferences(PREFS_FILE, Context.MODE_PRIVATE)
        _enabled.value = prefs.getBoolean(KEY_ENABLED, false)
        // Copied: the set SharedPreferences hands out mustn't be kept.
        refused = prefs.getStringSet(KEY_REFUSED, emptySet()).orEmpty().toSet()
        loaded = true
    }

    fun setEnabled(context: Context, on: Boolean) {
        load(context)
        _enabled.value = on
        context.getSharedPreferences(PREFS_FILE, Context.MODE_PRIVATE).edit().putBoolean(KEY_ENABLED, on).apply()
        // Off, the engine ends what's going on within a second, telling the
        // computers why; nothing they send until then does anything.
        if (on) announceIfReady() else InputControlService.stopAll()
    }

    @Synchronized
    private fun setRefused(context: Context, peerId: String, no: Boolean) {
        load(context)
        refused = if (no) refused + peerId else refused - peerId
        context.getSharedPreferences(PREFS_FILE, Context.MODE_PRIVATE).edit().putStringSet(KEY_REFUSED, refused).apply()
    }

    @Synchronized
    fun isRefused(peerId: String): Boolean = peerId in refused

    /** The device was forgotten: paired again, it starts over. */
    fun forget(context: Context, peerId: String) = setRefused(context, peerId, false)

    /** The answer to a computer that asked (the dialog, or its notification). */
    fun answer(context: Context, peerId: String, allow: Boolean) {
        setRefused(context, peerId, !allow)
        EngineHolder.engine?.respondToRemoteControlRequest(peerId, allow)
        ContinuityStore.clearInputRequest(peerId)
        withdrawRequest(context, peerId)
    }

    /** The switch next to a computer. */
    fun setAllowed(context: Context, peerId: String, allowed: Boolean) {
        val engine = EngineHolder.engine ?: return
        setRefused(context, peerId, !allowed)
        engine.setRemoteControlAllowed(peerId, allowed)
        if (allowed) {
            engine.announceInputSharingReady(peerId)
        } else {
            // With this phone also controlling that computer, the first
            // call ends that and the second ends the computer's.
            if (ContinuityStore.remoteSession.value?.peerId == peerId) engine.endRemoteControlSession(peerId)
            engine.endRemoteControlSession(peerId)
        }
        ContinuityStore.clearInputRequest(peerId)
        withdrawRequest(context, peerId)
    }

    fun requestNotificationId(peerId: String): Pair<String, Int> = NOTIFICATION_TAG to peerId.hashCode()

    fun withdrawRequest(context: Context, peerId: String) {
        val (tag, id) = requestNotificationId(peerId)
        context.getSystemService(NotificationManager::class.java).cancel(tag, id)
    }

    /** Both switches are on now: a computer that has this phone placed and
     * was turned away asks again. */
    fun announceIfReady() {
        if (_enabled.value && InputControlService.connected.value) EngineHolder.engine?.announceInputSharingReady(null)
    }

    /** Android has one list for this and no page of an app's own. */
    fun openAccessSettings(context: Context) {
        try {
            context.startActivity(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS))
        } catch (e: ActivityNotFoundException) {
            ContinuityStore.notice("Turn on Continuity under Accessibility in Android's Settings")
        }
    }
}

/** The engine's way to the accessibility service, which may come and go. */
class AndroidInputReceiver(private val context: Context) : InputReceiver {
    private val keyguard = context.getSystemService(KeyguardManager::class.java)
    private val display = context.getSystemService(DisplayManager::class.java).getDisplay(Display.DEFAULT_DISPLAY)

    /** Null while it's off. */
    private val service: InputControlService?
        get() = InputControlService.instance?.takeIf { InputSharing.enabled.value }

    override fun blocked(): String? = when {
        !InputSharing.enabled.value -> "turn on Keyboard and mouse in Continuity's menu there first."
        InputControlService.instance == null ->
            "it needs Android's accessibility permission. Open Keyboard and mouse in Continuity's menu there."
        else -> null
    }

    // The whole panel, bars and cutout included, the way it's turned now:
    // the space gestures are dispatched in.
    @Suppress("DEPRECATION")
    override fun screenSize(): FfiScreenSize? {
        val size = Point()
        display?.getRealSize(size) ?: return null
        return FfiScreenSize(size.x.toUInt(), size.y.toUInt())
    }

    override fun stop() = InputControlService.stopAll()

    // Moves go through while the phone is locked, so the pointer can find
    // its way back to the computer. Nothing else does: a paired computer
    // mustn't be a way past the lock screen.
    override fun pointerMoved(x: UInt, y: UInt) {
        service?.pointerMoved(x.toInt(), y.toInt())
    }

    override fun button(button: FfiMouseButton, down: Boolean) {
        if (!down || !locked()) service?.button(button, down)
    }

    override fun scroll(dx: Double, dy: Double) {
        if (!locked()) service?.scroll(dx.toFloat(), dy.toFloat())
    }

    override fun key(code: UInt, down: Boolean) {
        if (!down || !locked()) service?.key(code.toInt(), down)
    }

    private fun locked() = keyguard.isDeviceLocked
}
