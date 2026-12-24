package app.continuity.android

import android.accessibilityservice.AccessibilityService
import android.os.Build
import android.os.Bundle
import android.os.SystemClock
import android.text.InputType
import android.view.KeyCharacterMap
import android.view.KeyEvent
import android.view.accessibility.AccessibilityNodeInfo
import androidx.annotation.RequiresApi

/**
 * A computer's keyboard. Android lets no app inject keys as such, so there
 * are three ways, best first: from Android 13 on, straight into the focused
 * text field, as an on-screen keyboard does; before that, by setting the
 * field's whole text; and with no field, the system's own actions.
 *
 * Main thread only.
 */
internal class KeyboardInjector(private val service: AccessibilityService) {
    private val held = mutableSetOf<Int>()
    private var capsLock = false
    private val characters = KeyCharacterMap.load(KeyCharacterMap.VIRTUAL_KEYBOARD)
    private var toldAboutPasswords = false

    fun letGo() {
        held.clear()
        capsLock = false
    }

    fun key(code: Int, down: Boolean) {
        if (code == KeyEvent.KEYCODE_CAPS_LOCK) {
            if (down) capsLock = !capsLock
            return
        }
        if (KeyEvent.isModifierKey(code)) {
            if (down) held += code else held -= code
            return
        }
        // Pressed and let go in one: nothing can be left held down.
        if (!down || code == KeyEvent.KEYCODE_NUM_LOCK) return
        if (shortcut(code)) return
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && intoField(code)) return
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU && setFieldText(code)) return
        navigate(code)
    }

    private fun isHeld(left: Int, right: Int) = left in held || right in held
    private val shift get() = isHeld(KeyEvent.KEYCODE_SHIFT_LEFT, KeyEvent.KEYCODE_SHIFT_RIGHT)
    private val control get() = isHeld(KeyEvent.KEYCODE_CTRL_LEFT, KeyEvent.KEYCODE_CTRL_RIGHT)
    private val alt get() = isHeld(KeyEvent.KEYCODE_ALT_LEFT, KeyEvent.KEYCODE_ALT_RIGHT)
    private val meta get() = isHeld(KeyEvent.KEYCODE_META_LEFT, KeyEvent.KEYCODE_META_RIGHT)

    private val metaState: Int
        get() {
            // The keypad types digits, as on the computer.
            var state = KeyEvent.META_NUM_LOCK_ON
            if (shift) state = state or KeyEvent.META_SHIFT_ON or KeyEvent.META_SHIFT_LEFT_ON
            if (control) state = state or KeyEvent.META_CTRL_ON or KeyEvent.META_CTRL_LEFT_ON
            if (alt) state = state or KeyEvent.META_ALT_ON or KeyEvent.META_ALT_LEFT_ON
            if (capsLock) state = state or KeyEvent.META_CAPS_LOCK_ON
            return state
        }

    /** What the key types, on a US keyboard: keys arrive by position. */
    private fun typed(code: Int): String? {
        if (control || alt) return null
        val character = characters.get(code, metaState)
        val printable = character and KeyCharacterMap.COMBINING_ACCENT == 0 && !Character.isISOControl(character)
        return if (character != 0 && printable) String(Character.toChars(character)) else null
    }

    /** The ones Android has for a physical keyboard. The Windows, Command or
     * Super key alone does nothing: Control, which it is on a Mac, tapped
     * twice is the way back to the computer. */
    private fun shortcut(code: Int): Boolean {
        val action = when {
            code == KeyEvent.KEYCODE_ESCAPE -> AccessibilityService.GLOBAL_ACTION_BACK
            code == KeyEvent.KEYCODE_TAB && (alt || meta) -> AccessibilityService.GLOBAL_ACTION_RECENTS
            !meta -> return false
            code == KeyEvent.KEYCODE_H || code == KeyEvent.KEYCODE_ENTER -> AccessibilityService.GLOBAL_ACTION_HOME
            code == KeyEvent.KEYCODE_DEL || code == KeyEvent.KEYCODE_DPAD_LEFT -> AccessibilityService.GLOBAL_ACTION_BACK
            code == KeyEvent.KEYCODE_N -> AccessibilityService.GLOBAL_ACTION_NOTIFICATIONS
            code == KeyEvent.KEYCODE_L && Build.VERSION.SDK_INT >= Build.VERSION_CODES.P ->
                AccessibilityService.GLOBAL_ACTION_LOCK_SCREEN
            else -> return true
        }
        service.performGlobalAction(action)
        return true
    }

    @RequiresApi(Build.VERSION_CODES.TIRAMISU)
    private fun intoField(code: Int): Boolean {
        val method = service.inputMethod ?: return false
        if (!method.currentInputStarted) return false
        val inputType = method.currentInputEditorInfo?.inputType ?: InputType.TYPE_NULL
        val field = method.currentInputConnection ?: return false
        val text = typed(code)
        // A terminal, say, says TYPE_NULL and wants keys.
        if (text != null && inputType != InputType.TYPE_NULL) {
            field.commitText(text, 1, null)
            return true
        }
        val now = SystemClock.uptimeMillis()
        for (action in intArrayOf(KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP)) {
            field.sendKeyEvent(
                KeyEvent(now, now, action, code, 0, metaState, KeyCharacterMap.VIRTUAL_KEYBOARD, 0, KeyEvent.FLAG_SOFT_KEYBOARD),
            )
        }
        return true
    }

    private fun setFieldText(code: Int): Boolean {
        val field = service.findFocus(AccessibilityNodeInfo.FOCUS_INPUT) ?: return false
        if (!field.refresh() || !field.isEditable) return false
        if (field.isPassword) {
            // It reads as dots, so setting it would store dots.
            if (!toldAboutPasswords) {
                toldAboutPasswords = true
                ContinuityStore.logWarning("Password fields can only be typed into from a computer on Android 13 or later")
            }
            return true
        }
        val now = if (field.isShowingHintText) "" else field.text?.toString().orEmpty()
        val start = field.textSelectionStart.let { if (it < 0) now.length else it }
        val end = field.textSelectionEnd.let { if (it < 0) now.length else it }
        val edit = TextEdit(now, start, end)
        if (control) {
            when (code) {
                KeyEvent.KEYCODE_C -> field.performAction(AccessibilityNodeInfo.ACTION_COPY)
                KeyEvent.KEYCODE_X -> field.performAction(AccessibilityNodeInfo.ACTION_CUT)
                KeyEvent.KEYCODE_V -> field.performAction(AccessibilityNodeInfo.ACTION_PASTE)
                KeyEvent.KEYCODE_A -> select(field, 0, now.length)
            }
            return true
        }
        val changed = when (code) {
            KeyEvent.KEYCODE_DEL -> edit.delete(forward = false)
            KeyEvent.KEYCODE_FORWARD_DEL -> edit.delete(forward = true)
            KeyEvent.KEYCODE_DPAD_LEFT -> edit.move(-1, shift)
            KeyEvent.KEYCODE_DPAD_RIGHT -> edit.move(1, shift)
            KeyEvent.KEYCODE_MOVE_HOME -> edit.moveToLineEnd(end = false, select = shift)
            KeyEvent.KEYCODE_MOVE_END -> edit.moveToLineEnd(end = true, select = shift)
            KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> when {
                field.isMultiLine -> edit.insert("\n")
                Build.VERSION.SDK_INT >= Build.VERSION_CODES.R -> {
                    field.performAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_IME_ENTER.id)
                    return true
                }
                else -> return true
            }
            else -> edit.insert(typed(code) ?: return true)
        }
        if (changed.text != now) {
            val arguments = Bundle().apply {
                putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, changed.text)
            }
            if (!field.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, arguments)) return true
        }
        select(field, changed.start, changed.end)
        return true
    }

    private fun select(field: AccessibilityNodeInfo, start: Int, end: Int) {
        val arguments = Bundle().apply {
            putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, start)
            putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, end)
        }
        field.performAction(AccessibilityNodeInfo.ACTION_SET_SELECTION, arguments)
    }

    /** No text field: arrows and Enter move around, where Android can. */
    private fun navigate(code: Int) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU || control || alt) return
        val action = when (code) {
            KeyEvent.KEYCODE_DPAD_UP -> AccessibilityService.GLOBAL_ACTION_DPAD_UP
            KeyEvent.KEYCODE_DPAD_DOWN -> AccessibilityService.GLOBAL_ACTION_DPAD_DOWN
            KeyEvent.KEYCODE_DPAD_LEFT -> AccessibilityService.GLOBAL_ACTION_DPAD_LEFT
            KeyEvent.KEYCODE_DPAD_RIGHT -> AccessibilityService.GLOBAL_ACTION_DPAD_RIGHT
            KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> AccessibilityService.GLOBAL_ACTION_DPAD_CENTER
            else -> return
        }
        service.performGlobalAction(action)
    }
}
