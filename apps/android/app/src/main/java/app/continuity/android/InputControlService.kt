package app.continuity.android

import android.accessibilityservice.AccessibilityService
import android.annotation.SuppressLint
import android.content.Context
import android.content.Intent
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PixelFormat
import android.graphics.Point
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.view.View
import android.view.WindowManager
import android.view.accessibility.AccessibilityEvent
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import uniffi.continuity_ffi.FfiMouseButton
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Turns a computer's mouse and keyboard into what a finger and a keyboard do
 * here. An accessibility service because that's the only way Android lets an
 * app act on other apps; it does nothing unless "Keyboard and mouse" is on
 * in Continuity as well, and it asks to be told about no events at all.
 *
 * The left button is a finger (held still, it's a long press), the wheel is a
 * swipe, the right button is Back and the middle one Home.
 *
 * Called from the engine's threads; everything happens on the main one, in
 * the order it was sent.
 */
class InputControlService : AccessibilityService() {
    private val main = Handler(Looper.getMainLooper())
    private lateinit var cursor: Cursor
    private lateinit var touch: TouchInjector
    private lateinit var typing: KeyboardInjector

    @Volatile
    private var latest: Point? = null
    private val movePosted = AtomicBoolean(false)

    override fun onServiceConnected() {
        InputSharing.load(this)
        cursor = Cursor(this, main)
        touch = TouchInjector(this, main)
        typing = KeyboardInjector(this)
        instance = this
        _connected.value = true
        InputSharing.announceIfReady()
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent?) {}

    override fun onInterrupt() {}

    override fun onUnbind(intent: Intent?): Boolean {
        gone()
        return super.onUnbind(intent)
    }

    override fun onDestroy() {
        gone()
        super.onDestroy()
    }

    private fun gone() {
        if (instance === this) {
            instance = null
            _connected.value = false
            letGo()
        }
    }

    /** A fast mouse sends far more moves than the screen can show: only the
     * newest waiting one is acted on. */
    fun pointerMoved(x: Int, y: Int) {
        latest = Point(x, y)
        if (!movePosted.getAndSet(true)) {
            main.post {
                movePosted.set(false)
                latest?.let(::moveTo)
            }
        }
    }

    private fun moveTo(at: Point) {
        cursor.show(at)
        touch.moveTo(at)
    }

    fun button(button: FfiMouseButton, down: Boolean) {
        // Where it was pressed, not where it is once this runs.
        val at = latest ?: return
        main.post {
            moveTo(at)
            when (button) {
                FfiMouseButton.LEFT -> if (down) touch.press(at) else touch.release()
                FfiMouseButton.RIGHT -> if (down) performGlobalAction(GLOBAL_ACTION_BACK)
                FfiMouseButton.MIDDLE -> if (down) performGlobalAction(GLOBAL_ACTION_HOME)
            }
        }
    }

    fun scroll(dx: Float, dy: Float) {
        val at = latest ?: return
        main.post {
            cursor.show(at)
            touch.scroll(at, dx, dy)
        }
    }

    fun key(code: Int, down: Boolean) {
        main.post { typing.key(code, down) }
    }

    private fun letGo() {
        latest = null
        main.post {
            touch.letGo()
            typing.letGo()
            cursor.hide()
        }
    }

    companion object {
        /** Null while Android hasn't started it: the permission isn't given. */
        @Volatile
        var instance: InputControlService? = null
            private set

        private val _connected = MutableStateFlow(false)
        val connected: StateFlow<Boolean> = _connected.asStateFlow()

        /** No computer is using this phone any more. */
        fun stopAll() {
            instance?.letGo()
        }
    }
}

/** The pointer, drawn over everything. It takes no touches, and keeps the
 * screen on while it shows. */
@SuppressLint("ViewConstructor")
private class Cursor(private val service: InputControlService, private val main: Handler) : View(service) {
    private val windows = service.getSystemService(Context.WINDOW_SERVICE) as WindowManager
    private val scale = service.resources.displayMetrics.density
    private var attached = false

    /** The usual arrow, its tip at the view's top left corner, in dp. */
    private val arrow = Path().apply {
        moveTo(1f, 1f)
        lineTo(1f, 18f)
        lineTo(5.2f, 14.2f)
        lineTo(8.2f, 20.8f)
        lineTo(11f, 19.5f)
        lineTo(8.1f, 13.1f)
        lineTo(13.8f, 13.1f)
        close()
    }
    private val fill = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = Color.BLACK }
    private val outline = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = Color.WHITE
        style = Paint.Style.STROKE
        strokeWidth = 1.6f
        strokeJoin = Paint.Join.ROUND
    }

    private val params = WindowManager.LayoutParams(
        (16 * scale).toInt(),
        (23 * scale).toInt(),
        WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
        WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
            WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE or
            WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or
            WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS or
            WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON,
        PixelFormat.TRANSLUCENT,
    ).apply {
        gravity = Gravity.TOP or Gravity.START
        layoutDirection = LAYOUT_DIRECTION_LTR
        windowAnimations = 0
        // Placed on the whole panel, as gestures are: not inset by the bars
        // or the cutout.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            fitInsetsTypes = 0
            layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
        } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
        }
    }

    private val hideWhenIdle = Runnable { hide() }

    override fun onDraw(canvas: Canvas) {
        canvas.scale(scale, scale)
        canvas.drawPath(arrow, fill)
        canvas.drawPath(arrow, outline)
    }

    fun show(at: Point) {
        params.x = at.x
        params.y = at.y
        try {
            if (attached) windows.updateViewLayout(this, params) else windows.addView(this, params)
            attached = true
        } catch (e: RuntimeException) {
            // The service was turned off a moment ago, and its window with it.
            android.util.Log.w("InputControl", "couldn't show the pointer", e)
            attached = false
            return
        }
        main.removeCallbacks(hideWhenIdle)
        // Left at an edge, it has most likely gone back to the computer,
        // which doesn't say so.
        val metrics = android.graphics.Point().also { @Suppress("DEPRECATION") windows.defaultDisplay.getRealSize(it) }
        val atEdge = at.x <= 1 || at.y <= 1 || at.x >= metrics.x - 2 || at.y >= metrics.y - 2
        main.postDelayed(hideWhenIdle, if (atEdge) HIDE_AT_EDGE_MS else HIDE_IDLE_MS)
    }

    fun hide() {
        main.removeCallbacks(hideWhenIdle)
        if (!attached) return
        attached = false
        try {
            windows.removeViewImmediate(this)
        } catch (e: RuntimeException) {
            android.util.Log.w("InputControl", "couldn't hide the pointer", e)
        }
    }

    private companion object {
        const val HIDE_AT_EDGE_MS = 700L
        const val HIDE_IDLE_MS = 10_000L
    }
}
