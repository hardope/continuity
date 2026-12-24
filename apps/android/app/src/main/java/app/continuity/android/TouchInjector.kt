package app.continuity.android

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.GestureDescription
import android.accessibilityservice.GestureDescription.StrokeDescription
import android.graphics.Path
import android.graphics.Point
import android.graphics.Rect
import android.os.Handler
import android.view.ViewConfiguration
import android.view.accessibility.AccessibilityNodeInfo
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlin.math.sign

/**
 * One finger on the screen, moved as it goes rather than as one finished
 * gesture: each step is a gesture that leaves the finger down
 * (`willContinue`) for the next to carry on from. Android runs one gesture
 * at a time and cancels it if another is dispatched, so steps wait in line.
 *
 * Main thread only.
 */
internal class TouchInjector(private val service: AccessibilityService, private val main: Handler) {
    private sealed interface Step {
        data class Down(val at: Point) : Step
        data class Move(val to: Point) : Step
        data object Up : Step
    }

    private val steps = ArrayDeque<Step>()
    private var running = false

    /** The finger on the screen and where it is; null when it's up. */
    private var stroke: StrokeDescription? = null
    private var at = Point()

    private var pressed = false

    /** Where the finger is dragging for the wheel; null when it isn't. */
    private var scrolling: Point? = null
    private var scrollIgnored = false
    private val endScroll = Runnable { finishScroll() }

    private val density = service.resources.displayMetrics.density
    private val slop = ViewConfiguration.get(service).scaledTouchSlop

    fun press(at: Point) {
        finishScroll()
        if (pressed) release()
        pressed = true
        add(Step.Down(at))
    }

    fun release() {
        if (!pressed) return
        pressed = false
        add(Step.Up)
    }

    fun moveTo(at: Point) {
        if (pressed) add(Step.Move(at)) else if (scrolling != null) finishScroll()
    }

    fun letGo() {
        finishScroll()
        release()
    }

    fun scroll(cursor: Point, dx: Float, dy: Float) {
        if (pressed) return
        main.removeCallbacks(endScroll)
        main.postDelayed(endScroll, SCROLL_END_MS)
        val (moveX, moveY) = dx * density * SCROLL_FACTOR to dy * density * SCROLL_FACTOR
        val screen = service.resources.displayMetrics.let { Rect(0, 0, it.widthPixels, it.heightPixels) }
        var finger = scrolling
        if (finger == null) {
            if (scrollIgnored) return
            if (wouldOnlyClick(cursor)) {
                scrollIgnored = true
                return
            }
            // Room to drag either way, and clear of the edges, where a swipe
            // is Android's own Back or Home.
            finger = Point(
                cursor.x.coerceIn(screen.width() / 5, screen.width() * 4 / 5),
                cursor.y.coerceIn(screen.height() / 5, screen.height() * 4 / 5),
            )
            add(Step.Down(Point(finger)))
            // A drag shorter than this is still a tap to the app under it.
            val head = slop * 3 / 2
            if (abs(moveY) >= abs(moveX)) finger.y += (sign(moveY) * head).toInt() else finger.x += (sign(moveX) * head).toInt()
        }
        finger.x += moveX.roundToInt()
        finger.y += moveY.roundToInt()
        val outside = finger.x !in screen.width() / 20..screen.width() * 19 / 20 ||
            finger.y !in screen.height() / 20..screen.height() * 19 / 20
        finger.x = finger.x.coerceIn(screen.width() / 20, screen.width() * 19 / 20)
        finger.y = finger.y.coerceIn(screen.height() / 20, screen.height() * 19 / 20)
        scrolling = finger
        add(Step.Move(Point(finger)))
        // Out of room: the next turn of the wheel starts over.
        if (outside) {
            scrolling = null
            add(Step.Up)
        }
    }

    private fun finishScroll() {
        main.removeCallbacks(endScroll)
        scrollIgnored = false
        if (scrolling != null) {
            scrolling = null
            add(Step.Up)
        }
    }

    /** Whether a drag here would press something: a big button on a page
     * that doesn't scroll takes a drag that ends on it as a tap. */
    private fun wouldOnlyClick(at: Point): Boolean {
        var node: AccessibilityNodeInfo = service.rootInActiveWindow ?: return false
        var clickable = false
        val bounds = Rect()
        while (true) {
            if (node.isScrollable) return false
            clickable = clickable || node.isClickable
            // The last child is drawn on top.
            node = (node.childCount - 1 downTo 0).firstNotNullOfOrNull { i ->
                node.getChild(i)?.takeIf { child ->
                    child.getBoundsInScreen(bounds)
                    child.isVisibleToUser && bounds.contains(at.x, at.y)
                }
            } ?: return clickable
        }
    }

    private fun add(step: Step) {
        // Moves that haven't been made yet are overtaken by the newest.
        if (step is Step.Move && steps.lastOrNull() is Step.Move) steps.removeLast()
        steps.addLast(step)
        next()
    }

    private fun next() {
        while (!running) {
            val step = steps.removeFirstOrNull() ?: return
            val down = stroke
            // Whole pixels throughout: a stroke has to start exactly where
            // the one it continues ended.
            val made = when (step) {
                is Step.Down -> {
                    at = step.at
                    StrokeDescription(path(at), 0, TAP_MS, true)
                }
                is Step.Move -> {
                    if (down == null || step.to == at) continue
                    val path = path(at).apply { lineTo(step.to.x.toFloat(), step.to.y.toFloat()) }
                    at = step.to
                    down.continueStroke(path, 0, MOVE_MS, true)
                }
                Step.Up -> down?.continueStroke(path(at), 0, TAP_MS, false) ?: continue
            }
            stroke = made.takeIf { it.willContinue() }
            running = true
            val gesture = GestureDescription.Builder().addStroke(made).build()
            if (!service.dispatchGesture(gesture, done, main)) cancelled()
        }
    }

    private val done = object : AccessibilityService.GestureResultCallback() {
        override fun onCompleted(gesture: GestureDescription?) {
            running = false
            next()
        }

        override fun onCancelled(gesture: GestureDescription?) = cancelled()
    }

    /** Someone touched the screen themselves, which takes this finger away:
     * the rest of what it was doing is dropped, up to where it was lifted. */
    private fun cancelled() {
        running = false
        stroke = null
        while (steps.isNotEmpty() && steps.first() !is Step.Down) steps.removeFirst()
        next()
    }

    private fun path(from: Point) = Path().apply { moveTo(from.x.toFloat(), from.y.toFloat()) }

    private companion object {
        const val TAP_MS = 1L
        const val MOVE_MS = 8L

        /** Long enough after the last turn that the content isn't flung. */
        const val SCROLL_END_MS = 120L

        /** A wheel notch is 24 on the way here, a trackpad sends its own points. */
        const val SCROLL_FACTOR = 1.5f
    }
}
