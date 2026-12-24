package app.continuity.android

/** A text field's content and selection, and what typing does to them — for
 * Android before 13, where a field can only be read and set as a whole. */
internal data class TextEdit(val text: String, val start: Int, val end: Int) {
    private val from get() = minOf(start, end).coerceIn(0, text.length)
    private val to get() = maxOf(start, end).coerceIn(0, text.length)

    fun insert(typed: String) = TextEdit(text.replaceRange(from, to, typed), from + typed.length, from + typed.length)

    /** Delete towards the start, or towards the end with [forward]. */
    fun delete(forward: Boolean): TextEdit {
        if (from != to) return insert("")
        val other = step(from, if (forward) 1 else -1)
        return TextEdit(text.removeRange(minOf(from, other), maxOf(from, other)), minOf(from, other), minOf(from, other))
    }

    /** The cursor moved a character left (-1) or right (1). With [select],
     * the end that moves is [end]. */
    fun move(by: Int, select: Boolean): TextEdit = when {
        select -> copy(end = step(end.coerceIn(0, text.length), by))
        from != to -> at(if (by < 0) from else to)
        else -> at(step(from, by))
    }

    /** To the start or the end of the line. */
    fun moveToLineEnd(end: Boolean, select: Boolean): TextEdit {
        val here = this.end.coerceIn(0, text.length)
        val there = if (end) {
            text.indexOf('\n', here).let { if (it < 0) text.length else it }
        } else {
            text.lastIndexOf('\n', here - 1) + 1
        }
        return if (select) copy(end = there) else at(there)
    }

    private fun at(position: Int) = copy(start = position, end = position)

    /** One character over, an emoji counting as one rather than two halves. */
    private fun step(position: Int, by: Int): Int = when {
        by < 0 && position == 0 || by > 0 && position == text.length -> position
        else -> text.offsetByCodePoints(position, by)
    }
}
