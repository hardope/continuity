package app.continuity.android.ui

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
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.continuity.android.ContinuityStore
import app.continuity.android.InputControlService
import app.continuity.android.InputSharing

/** Whether computers can use this phone with their keyboard and mouse, and
 * which. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun InputSharingScreen(snackbarHostState: SnackbarHostState, onBack: () -> Unit) {
    val context = LocalContext.current
    remember { InputSharing.load(context) }
    val enabled by InputSharing.enabled.collectAsStateWithLifecycle()
    val hasAccess by InputControlService.connected.collectAsStateWithLifecycle()
    val peers by ContinuityStore.inputPeers.collectAsStateWithLifecycle()
    val devices by ContinuityStore.devices.collectAsStateWithLifecycle()

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Glide") },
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
                    title = "Glide to this phone",
                    detail = "Use a computer's mouse and keyboard here: move the mouse off the edge of the computer's screen and onto this phone. Nothing on this phone's screen is sent to the computer.",
                    checked = enabled,
                    onChange = { InputSharing.setEnabled(context, it) },
                )
            }
            if (enabled && !hasAccess) {
                item {
                    AccessCard(
                        text = "In Accessibility settings, open Continuity and turn it on. It's what lets a pointer tap and type in other apps.",
                        action = "Open settings",
                        onAction = { InputSharing.openAccessSettings(context) },
                    )
                }
            }
            if (enabled) {
                item { SectionTitle("Computers that can use this phone") }
                // One not seen since the app started is listed: what it is
                // isn't known yet.
                val listed = peers.values.filter { devices[it.id]?.isDesktop != false }.sortedBy { it.name.lowercase() }
                if (listed.isEmpty()) {
                    item { Hint("Pair a computer first, and it appears here.") }
                }
                items(listed, key = { it.id }) { peer ->
                    SwitchRow(
                        title = peer.name,
                        detail = if (peer.allowed) "Without asking, whenever this phone is unlocked" else null,
                        checked = peer.allowed,
                        // Follows once the engine confirms it's saved.
                        onChange = { InputSharing.setAllowed(context, peer.id, it) },
                    )
                }
                item { SectionTitle("On the computer") }
                item {
                    Hint(
                        "Open Continuity, choose Glide, and put this phone on the side of the screen where it sits. " +
                            "To come back, move off the opposite edge of this phone, or press Control twice.",
                    )
                }
                item { SectionTitle("On this phone") }
                item {
                    Hint(
                        "Click to tap, hold to long-press, and turn the wheel to scroll. The right button is Back and the middle one is Home. " +
                            "Esc is Back, and Alt+Tab shows recent apps.",
                    )
                }
            }
        }
    }
}
