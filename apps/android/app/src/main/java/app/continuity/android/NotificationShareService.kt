package app.continuity.android

import android.app.Notification
import android.app.NotificationManager
import android.content.pm.PackageManager
import android.os.Process
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import uniffi.continuity_ffi.FfiNotificationInfo

/**
 * Hands this phone's notifications to the engine, which sends them to the
 * devices they're shared with. Android runs it, once the user has given
 * Continuity notification access; until sharing is also turned on in the app
 * it passes nothing on.
 *
 * Whatever the user doesn't share is left out here, before the engine (let
 * alone the network) sees it. Only notifications that appear from now on are
 * shared, not the ones already up when a computer connects.
 */
class NotificationShareService : NotificationListenerService() {

    override fun onCreate() {
        super.onCreate()
        NotificationSharing.load(this)
    }

    override fun onListenerConnected() {
        connected = this
    }

    override fun onListenerDisconnected() {
        connected = null
    }

    override fun onDestroy() {
        connected = null
        super.onDestroy()
    }

    override fun onNotificationPosted(sbn: StatusBarNotification, rankingMap: RankingMap) {
        val engine = EngineHolder.engine ?: return
        val info = shareable(sbn, rankingMap)
        // One shared a moment ago can have changed into one that isn't.
        // (Keys the engine never shared are ignored.)
        if (info != null) engine.shareNotification(info) else engine.notificationGone(sbn.key)
    }

    override fun onNotificationRemoved(sbn: StatusBarNotification) {
        EngineHolder.engine?.notificationGone(sbn.key)
    }

    /** What to share of a notification, or null for one that isn't shared. */
    private fun shareable(sbn: StatusBarNotification, rankingMap: RankingMap?): FfiNotificationInfo? {
        val settings = NotificationSharing.settings.value
        if (!settings.enabled || sbn.packageName == packageName || !settings.shares(sbn.packageName)) return null
        // The app was chosen in this profile; the same app in a work
        // profile has someone else's rules about where its content goes.
        if (sbn.user != Process.myUserHandle()) return null

        val notification = sbn.notification
        // Music, calls under way, downloads, services: not messages, can't
        // be dismissed, and often updated many times a minute.
        if (!sbn.isClearable) return null
        if (notification.category in SKIPPED_CATEGORIES) return null
        // The app itself asks for this one not to leave the phone.
        if (notification.flags and Notification.FLAG_LOCAL_ONLY != 0) return null
        // Stands for a group whose own notifications each arrive as well.
        if (notification.flags and Notification.FLAG_GROUP_SUMMARY != 0) return null

        val ranking = Ranking()
        val importance = if (rankingMap?.getRanking(sbn.key, ranking) == true) ranking.importance else NotificationManager.IMPORTANCE_DEFAULT
        if (importance <= NotificationManager.IMPORTANCE_MIN) return null

        val extras = notification.extras
        fun text(key: String) = extras.getCharSequence(key)?.toString()?.takeIf { it.isNotBlank() }
        val title = text(Notification.EXTRA_TITLE)
        val body = text(Notification.EXTRA_BIG_TEXT)
            ?: text(Notification.EXTRA_TEXT)
            ?: extras.getCharSequenceArray(Notification.EXTRA_TEXT_LINES)?.joinToString("\n")?.takeIf { it.isNotBlank() }
        if (title == null && body == null) return null

        return FfiNotificationInfo(
            key = sbn.key,
            appId = sbn.packageName,
            appName = appName(sbn.packageName),
            // The title is usually who it's from, so it's hidden as well.
            title = if (settings.hideContent) null else title,
            text = if (settings.hideContent) null else body,
            silent = importance < NotificationManager.IMPORTANCE_DEFAULT,
        )
    }

    private fun appName(packageName: String): String = try {
        packageManager.getApplicationLabel(packageManager.getApplicationInfo(packageName, 0)).toString()
    } catch (e: PackageManager.NameNotFoundException) {
        packageName
    }

    /** Takes back from the other devices whatever the settings no longer
     * share. */
    private fun withdrawUnshared() {
        val engine = EngineHolder.engine ?: return
        val hidden = NotificationSharing.settings.value.hideContent
        val active = try {
            activeNotifications.orEmpty()
        } catch (e: RuntimeException) {
            // Android can have dropped the listener a moment ago.
            return
        }
        for (sbn in active) {
            // With the content now hidden, one shown with it goes too.
            if (hidden || shareable(sbn, currentRanking) == null) engine.notificationGone(sbn.key)
        }
    }

    companion object {
        private val SKIPPED_CATEGORIES = setOf(
            Notification.CATEGORY_PROGRESS,
            Notification.CATEGORY_SERVICE,
            Notification.CATEGORY_TRANSPORT,
        )

        @Volatile
        private var connected: NotificationShareService? = null

        fun settingsChanged() {
            connected?.withdrawUnshared()
        }

        /** Dismisses a notification a computer's user dismissed there. The
         * engine only passes on ones that computer was sent. */
        fun dismiss(key: String) {
            try {
                connected?.cancelNotification(key)
            } catch (e: RuntimeException) {
                android.util.Log.w("NotificationShare", "couldn't dismiss a notification", e)
            }
        }
    }
}
