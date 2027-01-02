package app.continuity.android.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.filled.History
import androidx.compose.material.icons.filled.Mouse
import androidx.compose.material.icons.filled.MusicNote
import androidx.compose.material.icons.filled.Notifications
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.PauseCircle
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Sensors
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.continuity.android.ActivityEntry
import app.continuity.android.DeviceStatus
import app.continuity.android.EngineHolder
import app.continuity.android.NowPlayingSnapshot
import app.continuity.android.TransferProgress
import uniffi.continuity_ffi.FfiMediaCommand

/** Home: a card for each device, the ones nearby, and what this phone gives
 * the computers. Everything else is on the Settings page. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun HomeScreen(
    devices: Map<String, DeviceStatus>,
    nearby: Map<String, String>,
    nowPlaying: Map<String, NowPlayingSnapshot>,
    transfers: Map<String, TransferProgress>,
    activity: List<ActivityEntry>,
    isPaused: Boolean,
    snackbarHostState: SnackbarHostState,
    onOpenDevice: (String) -> Unit,
    onOpenNotifications: () -> Unit,
    onOpenGlide: () -> Unit,
    onOpenSettings: () -> Unit,
    onOpenActivity: () -> Unit,
    onSendFiles: (DeviceStatus) -> Unit,
) {
    val nowMillis = rememberNowMillis()
    val connectedCount = devices.values.count { it.connected }
    // Connected first, so the devices you can actually do something with are
    // always at the top.
    val sortedDevices = devices.values.sortedWith(compareByDescending<DeviceStatus> { it.connected }.thenBy { it.name.lowercase() })

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Continuity", fontWeight = FontWeight.SemiBold) },
                actions = {
                    IconButton(onClick = onOpenSettings) {
                        Icon(Icons.Default.Settings, contentDescription = "Settings")
                    }
                },
                colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.surface),
            )
        },
        snackbarHost = { SnackbarHost(snackbarHostState) },
    ) { padding ->
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding)
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            if (isPaused) {
                PausedBanner(onResume = { EngineHolder.engine?.setPaused(false) })
            } else if (devices.isNotEmpty()) {
                Text(
                    when (connectedCount) {
                        0 -> "No device is connected"
                        1 -> "Connected to 1 device"
                        else -> "Connected to $connectedCount devices"
                    },
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            // The rest are on their device's card.
            val homeless = transfers.values.filter { transfer -> devices.values.none { it.name == transfer.peerName } }
            if (homeless.isNotEmpty()) {
                TransfersCard(transfers = homeless)
            }
            if (devices.isEmpty()) {
                EmptyDevicesCard(hasNearby = nearby.isNotEmpty())
            }
            sortedDevices.forEach { device ->
                DeviceCard(
                    device = device,
                    nowPlaying = nowPlaying[device.id],
                    transfers = transfers.values.filter { it.peerName == device.name },
                    nowMillis = nowMillis,
                    onClick = { onOpenDevice(device.id) },
                    onSendFiles = { onSendFiles(device) },
                )
            }

            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    if (nearby.isEmpty()) "No other devices nearby" else "Nearby",
                    style = MaterialTheme.typography.labelLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.weight(1f),
                )
                TextButton(onClick = { EngineHolder.engine?.refreshDiscovery() }) { Text("Look again") }
            }
            nearby.forEach { (peerId, name) ->
                NearbyCard(name = name, onPair = { EngineHolder.engine?.reconnectPeer(peerId) })
            }

            if (devices.isNotEmpty()) {
                Text("From this phone", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
                val notifications = rememberNotificationState()
                val glide = rememberGlideState()
                if (LocalDensity.current.fontScale > 1.25f) {
                    // Large text doesn't fit in half the width.
                    SharingTile(Icons.Default.Notifications, "Notifications", notifications, onOpenNotifications, Modifier.fillMaxWidth())
                    SharingTile(Icons.Default.Mouse, "Glide", glide, onOpenGlide, Modifier.fillMaxWidth())
                } else {
                    // As tall as each other, whichever has more to say.
                    Row(modifier = Modifier.fillMaxWidth().height(IntrinsicSize.Min), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        SharingTile(Icons.Default.Notifications, "Notifications", notifications, onOpenNotifications, Modifier.weight(1f).fillMaxHeight())
                        SharingTile(Icons.Default.Mouse, "Glide", glide, onOpenGlide, Modifier.weight(1f).fillMaxHeight())
                    }
                }
            }

            activity.firstOrNull()?.let { latest ->
                Row(
                    modifier = Modifier.fillMaxWidth().clip(MaterialTheme.shapes.small).clickable(onClick = onOpenActivity).heightIn(min = 48.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    Icon(Icons.Default.History, contentDescription = null, modifier = Modifier.size(18.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                    Text(
                        "${latest.text} · ${agoLabel(latest.atMillis, nowMillis)}",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    Text("All activity", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
                }
            }
            Spacer(Modifier.height(8.dp))
        }
    }
}

/** One paired device: what it's doing, and the one or two things worth
 * doing without opening its page. The top of the card opens it. */
@Composable
private fun DeviceCard(
    device: DeviceStatus,
    nowPlaying: NowPlayingSnapshot?,
    transfers: List<TransferProgress>,
    nowMillis: Long,
    onClick: () -> Unit,
    onSendFiles: () -> Unit,
) {
    Card(
        modifier = Modifier.fillMaxWidth().clip(CardDefaults.shape).clickable(onClick = onClick),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceVariant),
    ) {
        Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                DeviceAvatar(device = device, statusColor = deviceStatusColor(device, nowMillis))
                Column(modifier = Modifier.weight(1f)) {
                    Text(device.name, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Text(
                        "${platformLabel(device.platform)} · ${statusText(device, nowMillis)}",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                if (device.connected) {
                    FilledIconButton(onClick = onSendFiles, modifier = Modifier.size(48.dp)) {
                        Icon(Icons.AutoMirrored.Filled.Send, contentDescription = "Send files to ${device.name}", modifier = Modifier.size(20.dp))
                    }
                } else {
                    TextButton(onClick = { EngineHolder.engine?.reconnectPeer(device.id) }) { Text("Reconnect") }
                }
            }
            val info = nowPlaying?.info
            val track = listOfNotNull(info?.title, info?.artist).joinToString(" · ")
            if (device.connected && device.supportsMedia && info != null && track.isNotEmpty()) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Icon(Icons.Default.MusicNote, contentDescription = null, modifier = Modifier.size(18.dp), tint = MaterialTheme.colorScheme.primary)
                    Text(track, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                    IconButton(onClick = { EngineHolder.engine?.sendMediaCommand(device.id, FfiMediaCommand.PlayPause) }) {
                        Icon(
                            if (info.isPlaying) Icons.Default.Pause else Icons.Default.PlayArrow,
                            contentDescription = if (info.isPlaying) "Pause" else "Play",
                        )
                    }
                }
            }
            transfers.firstOrNull()?.let { TransferLine(it, more = transfers.size - 1) }
        }
    }
}

/** A device seen on the network and not paired. The engine doesn't dial
 * these by itself (that would ask to pair with every Continuity on the same
 * Wi-Fi); Pair does, and both ends then show the code to compare. */
@Composable
private fun NearbyCard(name: String, onPair: () -> Unit) {
    val outline = MaterialTheme.colorScheme.outline
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .drawBehind {
                val line = 1.5.dp.toPx()
                drawRoundRect(
                    color = outline,
                    topLeft = Offset(line / 2, line / 2),
                    size = Size(size.width - line, size.height - line),
                    cornerRadius = CornerRadius(12.dp.toPx()),
                    style = Stroke(width = line, pathEffect = PathEffect.dashPathEffect(floatArrayOf(6.dp.toPx(), 4.dp.toPx()))),
                )
            }
            .padding(horizontal = 16.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Icon(Icons.Default.Sensors, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
        Column(modifier = Modifier.weight(1f)) {
            Text(name, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text("Not paired", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        FilledTonalButton(onClick = onPair) { Text("Pair") }
    }
}

/** Something this phone gives the computers: how it's doing, and the way to
 * its page. Amber while it waits for something only the user can do. */
@Composable
private fun SharingTile(icon: ImageVector, title: String, state: SharingState, onClick: () -> Unit, modifier: Modifier) {
    val accent = if (state.needsYou) warningColor() else MaterialTheme.colorScheme.primary
    Card(
        onClick = onClick,
        modifier = modifier,
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceVariant),
        border = if (state.needsYou) BorderStroke(1.5.dp, accent) else null,
    ) {
        Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row {
                Icon(icon, contentDescription = null, tint = accent)
                Spacer(Modifier.weight(1f))
                if (state.needsYou) {
                    Icon(Icons.Default.Warning, contentDescription = "Needs you", modifier = Modifier.size(18.dp), tint = accent)
                } else {
                    Icon(
                        Icons.AutoMirrored.Filled.KeyboardArrowRight,
                        contentDescription = null,
                        modifier = Modifier.size(18.dp),
                        tint = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            Column {
                Text(title, style = MaterialTheme.typography.titleMedium)
                Text(
                    state.text,
                    style = MaterialTheme.typography.bodySmall,
                    color = if (state.needsYou) accent else MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
    }
}

/** Two genuinely different situations: "nothing paired, nothing nearby
 * either" (nothing is in progress — a spinner there reads as broken) vs "a
 * device is right there under Nearby, waiting on a tap." */
@Composable
private fun EmptyDevicesCard(hasNearby: Boolean) {
    Card(
        modifier = Modifier.fillMaxWidth(),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceVariant),
    ) {
        if (hasNearby) {
            Row(
                modifier = Modifier.fillMaxWidth().padding(16.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                CircularProgressIndicator(modifier = Modifier.size(20.dp), strokeWidth = 2.dp)
                Column {
                    Text("Waiting", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Text("Tap Pair on a device below", style = MaterialTheme.typography.titleMedium)
                }
            }
        } else {
            Column(
                modifier = Modifier.fillMaxWidth().padding(20.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Icon(
                    Icons.Default.Sensors,
                    contentDescription = null,
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.size(28.dp),
                )
                Spacer(Modifier.height(8.dp))
                Text("No devices nearby yet", style = MaterialTheme.typography.titleMedium, textAlign = TextAlign.Center)
                Spacer(Modifier.height(2.dp))
                Text(
                    "Open Continuity on another device on the same Wi-Fi network to get started.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    textAlign = TextAlign.Center,
                )
            }
        }
    }
}

@Composable
private fun PausedBanner(onResume: () -> Unit) {
    Card(
        modifier = Modifier.fillMaxWidth(),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.primaryContainer),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth().padding(start = 16.dp, end = 8.dp, top = 6.dp, bottom = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Icon(Icons.Default.PauseCircle, contentDescription = null, tint = MaterialTheme.colorScheme.onPrimaryContainer)
            Text(
                "Syncing is paused",
                style = MaterialTheme.typography.titleMedium,
                color = MaterialTheme.colorScheme.onPrimaryContainer,
                modifier = Modifier.weight(1f),
            )
            TextButton(onClick = onResume) { Text("Resume") }
        }
    }
}
