package app.continuity.android.ui

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.BugReport
import androidx.compose.material.icons.filled.Error
import androidx.compose.material.icons.filled.FileUpload
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material.icons.filled.FolderOpen
import androidx.compose.material.icons.filled.History
import androidx.compose.material.icons.filled.Inbox
import androidx.compose.material.icons.filled.Info
import androidx.compose.material.icons.filled.Link
import androidx.compose.material.icons.filled.LinkOff
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.Mouse
import androidx.compose.material.icons.filled.Notifications
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.PersonRemove
import androidx.compose.material.icons.filled.RestartAlt
import androidx.compose.material.icons.filled.Sensors
import androidx.compose.material.icons.filled.Sync
import androidx.compose.material.icons.filled.TouchApp
import androidx.compose.material.icons.filled.VerifiedUser
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import app.continuity.android.ActivityEntry
import app.continuity.android.ActivityKind
import app.continuity.android.ContinuityStore
import app.continuity.android.EngineHolder
import app.continuity.android.ReceivedFiles
import app.continuity.android.ReceivedFolder

/** Everything about this phone's Continuity rather than one device. */
@Composable
internal fun SettingsScreen(
    isPaused: Boolean,
    deviceId: String?,
    receivedFolder: ReceivedFolder,
    activityCount: Int,
    hasDevices: Boolean,
    snackbarHostState: SnackbarHostState,
    onBack: () -> Unit,
    onOpenNotifications: () -> Unit,
    onOpenGlide: () -> Unit,
    onOpenActivity: () -> Unit,
    onChangeReceivedFolder: () -> Unit,
    onUseDownloads: () -> Unit,
    onReset: () -> Unit,
    onQuit: () -> Unit,
) {
    val context = LocalContext.current
    val version = remember { context.packageManager.getPackageInfo(context.packageName, 0).versionName.orEmpty() }
    Page("Settings", snackbarHostState, onBack) { padding ->
        Column(
            modifier = Modifier.fillMaxSize().padding(padding).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            RowsCard {
                SwitchRow(
                    title = "Pause syncing",
                    detail = "Stops clipboard sync and new connections until you resume",
                    checked = isPaused,
                    onChange = { EngineHolder.engine?.setPaused(it) },
                )
            }
            SectionTitle("From this phone")
            RowsCard {
                SharingRow(Icons.Default.Notifications, "Notifications", rememberNotificationState(), onOpenNotifications)
                SharingRow(Icons.Default.Mouse, "Glide", rememberGlideState(), onOpenGlide)
            }
            SectionTitle("Files")
            RowsCard { ReceivedFilesRow(folder = receivedFolder, onChange = onChangeReceivedFolder, onUseDownloads = onUseDownloads) }
            SectionTitle("About")
            RowsCard {
                LinkRow(
                    "Activity",
                    if (activityCount == 0) "Nothing yet" else "The last $activityCount, since Continuity started",
                    Icons.Default.History,
                    onClick = onOpenActivity,
                )
                LinkRow("This phone's ID", deviceId?.let { "${it.take(12)}…" } ?: "Starting…", Icons.Default.Sensors) {
                    if (deviceId != null) {
                        TextButton(onClick = {
                            val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                            clipboard.setPrimaryClip(ClipData.newPlainText("Device ID", deviceId))
                        }) { Text("Copy") }
                    }
                }
                LinkRow("Continuity $version", "What's new", Icons.Default.Info, onClick = { openProject(context, "releases") })
                LinkRow("Report a problem", "On GitHub, in the browser", Icons.Default.BugReport, onClick = { openProject(context, "issues/new") })
            }
            Spacer(Modifier.height(8.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                OutlinedButton(onClick = onQuit, modifier = Modifier.weight(1f)) { Text("Quit") }
                OutlinedButton(
                    onClick = onReset,
                    enabled = hasDevices,
                    colors = ButtonDefaults.outlinedButtonColors(contentColor = MaterialTheme.colorScheme.error),
                    modifier = Modifier.weight(1f),
                ) { Text("Forget all devices") }
            }
            Spacer(Modifier.height(8.dp))
        }
    }
}

@Composable
private fun SharingRow(icon: ImageVector, title: String, state: SharingState, onClick: () -> Unit) {
    LinkRow(
        title,
        state.text,
        icon,
        detailColor = if (state.needsYou) warningColor() else MaterialTheme.colorScheme.onSurfaceVariant,
        onClick = onClick,
    )
}

private fun openProject(context: Context, page: String) {
    try {
        context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse("https://github.com/hardope/continuity/$page")))
    } catch (e: ActivityNotFoundException) {
        ContinuityStore.notice("This device has no browser")
    }
}

/** Where received files go, and the one setting for it. "Change" picks
 * another folder with the system folder picker; files still arrive in
 * Download/Continuity first and are moved there once complete (see
 * ReceivedFiles), as the line under it says — next to "Use Downloads",
 * which goes back to leaving them in Download/Continuity. Also says so
 * when Download/Continuity couldn't be used and files go to the app's own
 * folder instead. */
@Composable
private fun ReceivedFilesRow(folder: ReceivedFolder, onChange: () -> Unit, onUseDownloads: () -> Unit) {
    val custom = folder.customTreeLabel
    val engineDir = folder.engineDirLabel ?: ReceivedFiles.DOWNLOADS_LABEL
    // Lined up with the first line's text, past its icon.
    val indent = Modifier.padding(start = 40.dp, bottom = 8.dp)
    Column {
        LinkRow("Received files", custom ?: engineDir, Icons.Default.Folder) {
            TextButton(onClick = onChange) { Text("Change") }
        }
        if (custom != null) {
            Row(modifier = indent, verticalAlignment = Alignment.CenterVertically) {
                Text(
                    "Files arrive in $engineDir first and are moved there once complete.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.weight(1f),
                )
                TextButton(onClick = onUseDownloads) { Text("Use Downloads") }
            }
        }
        folder.fallbackNote?.let { note ->
            Text(note, style = MaterialTheme.typography.bodySmall, color = warningColor(), modifier = indent)
        }
        folder.oldFilesLabel?.let { old ->
            Text(
                "Files received before are still in $old.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = indent,
            )
        }
    }
}

/** What has happened since Continuity started, newest first. */
@Composable
internal fun ActivityScreen(activity: List<ActivityEntry>, snackbarHostState: SnackbarHostState, onBack: () -> Unit) {
    val nowMillis = rememberNowMillis()
    Page("Activity", snackbarHostState, onBack) { padding ->
        LazyColumn(modifier = Modifier.fillMaxSize().padding(padding), contentPadding = PaddingValues(horizontal = 16.dp, vertical = 4.dp)) {
            if (activity.isEmpty()) item { Hint("Nothing yet. Connections, files and clipboard copies show up here.") }
            items(activity) { ActivityRow(it, nowMillis) }
        }
    }
}

@Composable
private fun ActivityRow(entry: ActivityEntry, nowMillis: Long) {
    Row(
        modifier = Modifier.fillMaxWidth().padding(vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Icon(
            entry.kind.icon(),
            contentDescription = null,
            modifier = Modifier.size(18.dp),
            tint = toneColor(entry.tone),
        )
        Text(entry.text, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
        Text(agoLabel(entry.atMillis, nowMillis), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

private fun ActivityKind.icon(): ImageVector = when (this) {
    ActivityKind.PAIRED -> Icons.Default.VerifiedUser
    ActivityKind.CONNECTED -> Icons.Default.Link
    ActivityKind.DISCONNECTED -> Icons.Default.LinkOff
    ActivityKind.CLIPBOARD -> Icons.Default.Sync
    ActivityKind.FILE_INCOMING -> Icons.Default.FolderOpen
    ActivityKind.FILE_RECEIVED -> Icons.Default.Inbox
    ActivityKind.FILE_SENT -> Icons.Default.FileUpload
    ActivityKind.ERROR -> Icons.Default.Error
    ActivityKind.RESET -> Icons.Default.RestartAlt
    ActivityKind.FORGOTTEN -> Icons.Default.PersonRemove
    ActivityKind.REMOTE_CONTROL -> Icons.Default.TouchApp
    ActivityKind.SCREEN_LOCK -> Icons.Default.Lock
}
