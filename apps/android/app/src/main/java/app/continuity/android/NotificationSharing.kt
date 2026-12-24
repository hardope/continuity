package app.continuity.android

import android.content.ActivityNotFoundException
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.os.Build
import android.provider.Settings
import androidx.core.app.NotificationManagerCompat
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** What this phone shares of its notifications. Everything is off, and no
 * app chosen, until the user says otherwise. Which devices they go to is
 * kept by the engine with the pairing (see ContinuityStore.notificationPeers).
 *
 * [exceptions] are the apps set the other way from [allApps]: the ones
 * shared while it's off, the ones left out while it's on. */
data class NotificationSettings(
    val enabled: Boolean = false,
    val hideContent: Boolean = false,
    val allApps: Boolean = false,
    val exceptions: Set<String> = emptySet(),
) {
    fun shares(packageName: String): Boolean = allApps != (packageName in exceptions)
}

/** Holds and saves [NotificationSettings]. */
object NotificationSharing {
    private const val PREFS_FILE = "notification_sharing"
    private const val KEY_ENABLED = "enabled"
    private const val KEY_HIDE_CONTENT = "hide_content"
    private const val KEY_ALL_APPS = "all_apps"
    private const val KEY_EXCEPTIONS = "exceptions"

    private val _settings = MutableStateFlow(NotificationSettings())
    val settings: StateFlow<NotificationSettings> = _settings.asStateFlow()

    private var loaded = false

    /** Reads the saved settings, once per process. Both the screen and the
     * listener service call it before using [settings]; either can be the
     * first thing to run. */
    @Synchronized
    fun load(context: Context) {
        if (loaded) return
        val prefs = context.getSharedPreferences(PREFS_FILE, Context.MODE_PRIVATE)
        _settings.value = NotificationSettings(
            enabled = prefs.getBoolean(KEY_ENABLED, false),
            hideContent = prefs.getBoolean(KEY_HIDE_CONTENT, false),
            allApps = prefs.getBoolean(KEY_ALL_APPS, false),
            // Copied: the set SharedPreferences hands out mustn't be kept.
            exceptions = prefs.getStringSet(KEY_EXCEPTIONS, emptySet()).orEmpty().toSet(),
        )
        loaded = true
    }

    @Synchronized
    private fun change(context: Context, change: (NotificationSettings) -> NotificationSettings) {
        load(context)
        val changed = change(_settings.value)
        _settings.value = changed
        context.getSharedPreferences(PREFS_FILE, Context.MODE_PRIVATE).edit()
            .putBoolean(KEY_ENABLED, changed.enabled)
            .putBoolean(KEY_HIDE_CONTENT, changed.hideContent)
            .putBoolean(KEY_ALL_APPS, changed.allApps)
            .putStringSet(KEY_EXCEPTIONS, changed.exceptions)
            .apply()
        NotificationShareService.settingsChanged()
    }

    fun setEnabled(context: Context, enabled: Boolean) = change(context) { it.copy(enabled = enabled) }

    fun setHideContent(context: Context, hide: Boolean) = change(context) { it.copy(hideContent = hide) }

    /** Starts over from all or none: the single choices made so far were
     * about the other one. */
    fun setAllApps(context: Context, all: Boolean) = change(context) { it.copy(allApps = all, exceptions = emptySet()) }

    fun setApp(context: Context, packageName: String, share: Boolean) = change(context) {
        it.copy(exceptions = if (share == it.allApps) it.exceptions - packageName else it.exceptions + packageName)
    }

    /** Whether the user has given Continuity Android's notification access. */
    fun hasAccess(context: Context): Boolean =
        context.packageName in NotificationManagerCompat.getEnabledListenerPackages(context)

    /** Opens the system page for giving (or taking back) that access. */
    fun openAccessSettings(context: Context) {
        val list = Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            val component = ComponentName(context, NotificationShareService::class.java)
            val own = Intent(Settings.ACTION_NOTIFICATION_LISTENER_DETAIL_SETTINGS)
                .putExtra(Settings.EXTRA_NOTIFICATION_LISTENER_COMPONENT_NAME, component.flattenToString())
            if (open(context, own)) return
        }
        if (!open(context, list)) ContinuityStore.notice("Turn on notification access for Continuity in Android's Settings")
    }

    /** Continuity's page in Android's settings, where a phone that blocks
     * notification access for an app installed from a file allows it. */
    fun openAppInfo(context: Context) {
        val uri = android.net.Uri.fromParts("package", context.packageName, null)
        open(context, Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, uri))
    }

    private fun open(context: Context, intent: Intent): Boolean = try {
        context.startActivity(intent)
        true
    } catch (e: ActivityNotFoundException) {
        false
    }
}
