package app.continuity.android.ui

import android.content.Context
import android.content.Intent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.continuity.android.ContinuityStore
import app.continuity.android.EngineHolder
import app.continuity.android.NotificationPeer
import app.continuity.android.NotificationSharing
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

private data class InstalledApp(val packageName: String, val name: String)

/** The apps with an icon in the launcher, which is every app someone would
 * look for here. The manifest's `<queries>` is what makes them visible. */
private fun installedApps(context: Context): List<InstalledApp> {
    val launchable = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
    return context.packageManager.queryIntentActivities(launchable, 0)
        .filter { it.activityInfo.packageName != context.packageName }
        .map { InstalledApp(it.activityInfo.packageName, it.activityInfo.applicationInfo.loadLabel(context.packageManager).toString()) }
        .distinctBy { it.packageName }
        .sortedBy { it.name.lowercase() }
}

/** What this phone shares of its notifications, and with which devices. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun NotificationsScreen(snackbarHostState: SnackbarHostState, onBack: () -> Unit) {
    val context = LocalContext.current
    remember { NotificationSharing.load(context) }
    val settings by NotificationSharing.settings.collectAsStateWithLifecycle()
    val peers by ContinuityStore.notificationPeers.collectAsStateWithLifecycle()
    val devices by ContinuityStore.devices.collectAsStateWithLifecycle()
    // Given on a system page, so looked at again on the way back from it.
    var hasAccess by remember { mutableStateOf(NotificationSharing.hasAccess(context)) }
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { hasAccess = NotificationSharing.hasAccess(context) }
    // Loading every app's name takes a moment.
    val apps by produceState<List<InstalledApp>?>(initialValue = null) {
        value = withContext(Dispatchers.IO) { installedApps(context) }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Notifications") },
                navigationIcon = {
                    IconButton(onClick = onBack) {
                        Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back")
                    }
                },
                colors = TopAppBarDefaults.topAppBarColors(containerColor = MaterialTheme.colorScheme.surface),
            )
        },
        snackbarHost = { SnackbarHost(snackbarHostState) },
    ) { padding ->
        LazyColumn(
            modifier = Modifier.fillMaxSize().padding(padding),
            contentPadding = PaddingValues(horizontal = 16.dp, vertical = 4.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            item {
                SwitchRow(
                    title = "Share notifications",
                    detail = "Shows this phone's notifications on the computers you choose below. Dismissing one in either place dismisses it in both.",
                    checked = settings.enabled,
                    onChange = { on ->
                        NotificationSharing.setEnabled(context, on)
                        if (on && !hasAccess) NotificationSharing.openAccessSettings(context)
                    },
                )
            }
            if (settings.enabled && !hasAccess) {
                item {
                    AccessCard(
                        text = "Turn on notification access for Continuity.",
                        action = "Give access",
                        onAction = { NotificationSharing.openAccessSettings(context) },
                    )
                }
            }
            if (settings.enabled) {
                item { SectionTitle("Share with") }
                // Another phone can't show them. One not seen since the app
                // started is listed: what it is isn't known yet.
                val listed = peers.values.filter { devices[it.id]?.isDesktop != false }.sortedBy { it.name.lowercase() }
                if (listed.isEmpty()) {
                    item { Hint("Pair a computer first, and it appears here.") }
                }
                items(listed, key = { "device:${it.id}" }) { peer ->
                    SwitchRow(
                        title = peer.name,
                        detail = peerDetail(peer),
                        checked = peer.send,
                        // Follows once the engine confirms it's saved.
                        onChange = { on -> EngineHolder.engine?.setSendNotifications(peer.id, on) },
                    )
                }

                item { SectionTitle("What to share") }
                item {
                    SwitchRow(
                        title = "Hide content",
                        detail = "Only says which app it's from, not who or what.",
                        checked = settings.hideContent,
                        onChange = { NotificationSharing.setHideContent(context, it) },
                    )
                }
                item {
                    SwitchRow(
                        title = "All apps",
                        detail = "Also the ones you install later. Turn single apps off below.",
                        checked = settings.allApps,
                        onChange = { NotificationSharing.setAllApps(context, it) },
                    )
                }

                item { SectionTitle("Apps") }
                val listedApps = apps
                if (listedApps == null) {
                    item { Hint("Loading…") }
                } else {
                    items(listedApps, key = { "app:${it.packageName}" }) { app ->
                        SwitchRow(
                            title = app.name,
                            detail = null,
                            checked = settings.shares(app.packageName),
                            onChange = { NotificationSharing.setApp(context, app.packageName, it) },
                        )
                    }
                }
            }
        }
    }
}

private fun peerDetail(peer: NotificationPeer): String? = when {
    !peer.send -> null
    peer.peerShows == true -> "Showing them"
    peer.peerShows == false -> "Also turn on \"Show notifications\" there: open Continuity on '${peer.name}' and choose this phone."
    else -> "When it's connected, with a version of Continuity that shows them"
}
