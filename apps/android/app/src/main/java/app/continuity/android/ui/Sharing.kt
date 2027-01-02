package app.continuity.android.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.continuity.android.ContinuityStore
import app.continuity.android.DeviceStatus
import app.continuity.android.InputControlService
import app.continuity.android.InputPeer
import app.continuity.android.InputSharing
import app.continuity.android.NotificationPeer
import app.continuity.android.NotificationSettings
import app.continuity.android.NotificationSharing

/** How notifications or Glide is doing, in a line. [needsYou] when it's on
 * but can't work until something is done here or on the computer. */
internal data class SharingState(val text: String, val needsYou: Boolean = false)

private const val NO_ACCESS = "On, but Android hasn't given access. Tap to fix"

internal fun notificationState(settings: NotificationSettings, hasAccess: Boolean, peers: Collection<NotificationPeer>): SharingState {
    val chosen = peers.filter { it.send }
    val showing = chosen.filter { it.peerShows != false }
    return when {
        !settings.enabled -> SharingState("Off. Show them on your computers")
        !hasAccess -> SharingState(NO_ACCESS, needsYou = true)
        chosen.isEmpty() -> SharingState("On, but no computer is chosen", needsYou = true)
        !settings.allApps && settings.exceptions.isEmpty() -> SharingState("On, but no app is chosen", needsYou = true)
        showing.isEmpty() -> SharingState("Turn them on in Continuity on ${chosen.singleOrNull()?.name ?: "your computers"} too", needsYou = true)
        showing.size == 1 -> SharingState("Shown on ${showing.first().name}")
        else -> SharingState("Shown on ${showing.size} computers")
    }
}

internal fun glideState(enabled: Boolean, hasAccess: Boolean, peers: Collection<InputPeer>): SharingState {
    val allowed = peers.filter { it.allowed }
    return when {
        !enabled -> SharingState("Off. Use a computer's mouse on this phone")
        !hasAccess -> SharingState(NO_ACCESS, needsYou = true)
        allowed.isEmpty() -> SharingState("On. No computer can use this phone yet")
        allowed.size == 1 -> SharingState("${allowed.first().name} can use this phone")
        else -> SharingState("${allowed.size} computers can use this phone")
    }
}

/** Android's notification access is given on a system page, so it's looked
 * at again on the way back from there. */
@Composable
internal fun rememberNotificationAccess(): Boolean {
    val context = LocalContext.current
    var hasAccess by remember { mutableStateOf(NotificationSharing.hasAccess(context)) }
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { hasAccess = NotificationSharing.hasAccess(context) }
    return hasAccess
}

/** Only computers show notifications or glide here. One not seen since the
 * app started is kept: what it is isn't known yet. */
internal fun mayBeComputer(device: DeviceStatus?): Boolean = device?.isDesktop != false

@Composable
internal fun rememberNotificationState(): SharingState {
    val context = LocalContext.current
    remember { NotificationSharing.load(context) }
    val settings by NotificationSharing.settings.collectAsStateWithLifecycle()
    val peers by ContinuityStore.notificationPeers.collectAsStateWithLifecycle()
    val devices by ContinuityStore.devices.collectAsStateWithLifecycle()
    return notificationState(settings, rememberNotificationAccess(), peers.values.filter { mayBeComputer(devices[it.id]) })
}

@Composable
internal fun rememberGlideState(): SharingState {
    val context = LocalContext.current
    remember { InputSharing.load(context) }
    val enabled by InputSharing.enabled.collectAsStateWithLifecycle()
    val hasAccess by InputControlService.connected.collectAsStateWithLifecycle()
    val peers by ContinuityStore.inputPeers.collectAsStateWithLifecycle()
    val devices by ContinuityStore.devices.collectAsStateWithLifecycle()
    return glideState(enabled, hasAccess, peers.values.filter { mayBeComputer(devices[it.id]) })
}
