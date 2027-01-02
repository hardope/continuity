package app.continuity.android.ui

import android.content.Context
import android.content.Intent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.Icon
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.continuity.android.ContinuityStore
import app.continuity.android.EngineHolder
import app.continuity.android.NotificationPeer
import app.continuity.android.NotificationSettings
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

/** Loading every app's name takes a moment: null until then. */
@Composable
private fun rememberInstalledApps(): List<InstalledApp>? {
    val context = LocalContext.current
    val apps by produceState<List<InstalledApp>?>(initialValue = null) {
        value = withContext(Dispatchers.IO) { installedApps(context) }
    }
    return apps
}

/** "All but 3: Bank, Clock, Photos". */
private fun appsSummary(settings: NotificationSettings, apps: List<InstalledApp>?): String {
    if (settings.exceptions.isEmpty()) return if (settings.allApps) "All of them, also ones you install later" else "None chosen yet"
    // One that was uninstalled since has no name to show.
    val names = apps?.filter { it.packageName in settings.exceptions }?.map { it.name }
    val count = names?.size ?: settings.exceptions.size
    val listed = names.orEmpty().take(3).joinToString(", ") + if (count > 3) "…" else ""
    return when {
        count == 0 -> if (settings.allApps) "All of them" else "None chosen yet"
        settings.allApps -> "All but $count: $listed"
        else -> "$count: $listed"
    }.removeSuffix(": ").removeSuffix(": …")
}

/** What this phone shares of its notifications, and with which devices. */
@Composable
internal fun NotificationsScreen(snackbarHostState: SnackbarHostState, onBack: () -> Unit, onOpenApps: () -> Unit) {
    val context = LocalContext.current
    remember { NotificationSharing.load(context) }
    val settings by NotificationSharing.settings.collectAsStateWithLifecycle()
    val peers by ContinuityStore.notificationPeers.collectAsStateWithLifecycle()
    val devices by ContinuityStore.devices.collectAsStateWithLifecycle()
    val hasAccess = rememberNotificationAccess()
    val apps = rememberInstalledApps()

    Page("Notifications", snackbarHostState, onBack) { padding ->
        Column(
            modifier = Modifier.fillMaxSize().padding(padding).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            RowsCard {
                SwitchRow(
                    title = "Share notifications",
                    detail = "Shows this phone's notifications on your computers. Dismiss one here or there, and it goes from both.",
                    checked = settings.enabled,
                    onChange = { on ->
                        NotificationSharing.setEnabled(context, on)
                        if (on && !hasAccess) NotificationSharing.openAccessSettings(context)
                    },
                )
            }
            if (settings.enabled && !hasAccess) {
                AccessCard(
                    text = "Turn on notification access for Continuity.",
                    action = "Give access",
                    onAction = { NotificationSharing.openAccessSettings(context) },
                )
            }
            if (settings.enabled) {
                SectionTitle("Show them on")
                // Another phone can't show them.
                val listed = peers.values.filter { mayBeComputer(devices[it.id]) }.sortedBy { it.name.lowercase() }
                if (listed.isEmpty()) {
                    Hint("Pair a computer first, and it appears here.")
                } else {
                    RowsCard {
                        listed.forEach { peer ->
                            SwitchRow(
                                title = peer.name,
                                detail = peerDetail(peer),
                                checked = peer.send,
                                // Follows once the engine confirms it's saved.
                                onChange = { on -> EngineHolder.engine?.setSendNotifications(peer.id, on) },
                            )
                        }
                    }
                }
                SectionTitle("What to share")
                RowsCard {
                    SwitchRow(
                        title = "Hide content",
                        detail = "Only says which app it's from, not who or what",
                        checked = settings.hideContent,
                        onChange = { NotificationSharing.setHideContent(context, it) },
                    )
                    LinkRow("Apps", appsSummary(settings, apps), onClick = onOpenApps)
                }
            }
            Spacer(Modifier.height(8.dp))
        }
    }
}

/** Which apps' notifications are shared. */
@Composable
internal fun NotificationAppsScreen(snackbarHostState: SnackbarHostState, onBack: () -> Unit) {
    val context = LocalContext.current
    remember { NotificationSharing.load(context) }
    val settings by NotificationSharing.settings.collectAsStateWithLifecycle()
    val apps = rememberInstalledApps()
    var search by rememberSaveable { mutableStateOf("") }
    // The ones set by hand come first, in the order the page opened with:
    // moving a row as it's switched would put another under the finger.
    val first = remember(settings.allApps) { settings.exceptions }
    val listed = remember(apps, first, search) {
        apps?.filter { it.name.contains(search.trim(), ignoreCase = true) }?.sortedByDescending { it.packageName in first }
    }

    Page("Apps", snackbarHostState, onBack) { padding ->
        LazyColumn(
            modifier = Modifier.fillMaxSize().padding(padding).imePadding(),
            contentPadding = PaddingValues(horizontal = 16.dp, vertical = 4.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            item {
                SwitchRow(
                    title = "All apps",
                    detail = "Also the ones you install later. Turn single apps off below.",
                    checked = settings.allApps,
                    onChange = { NotificationSharing.setAllApps(context, it) },
                )
            }
            item {
                OutlinedTextField(
                    value = search,
                    onValueChange = { search = it },
                    modifier = Modifier.fillMaxWidth().padding(vertical = 4.dp),
                    placeholder = { Text("Search apps") },
                    leadingIcon = { Icon(Icons.Default.Search, contentDescription = null) },
                    singleLine = true,
                )
            }
            when {
                listed == null -> item { Hint("Loading…") }
                listed.isEmpty() -> item { Hint("No app called that.") }
                else -> items(listed, key = { it.packageName }) { app ->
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

internal fun peerDetail(peer: NotificationPeer): String? = when {
    !peer.send -> null
    peer.peerShows == true -> "Showing them"
    peer.peerShows == false -> "Also turn on \"Show notifications\" there: open Continuity on '${peer.name}' and choose this phone."
    else -> "When it's connected, with a version of Continuity that shows them"
}
