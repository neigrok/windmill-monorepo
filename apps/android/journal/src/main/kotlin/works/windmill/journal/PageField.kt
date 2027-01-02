package works.windmill.journal

import android.animation.ValueAnimator
import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Rect
import android.graphics.drawable.Drawable
import android.os.Build
import android.text.Editable
import android.text.InputFilter
import android.text.InputType
import android.text.SpanWatcher
import android.text.Spannable
import android.text.SpannableString
import android.text.Spanned
import android.text.TextPaint
import android.text.TextWatcher
import android.text.style.CharacterStyle
import android.text.style.LeadingMarginSpan
import android.text.style.UpdateAppearance
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.Window
import android.view.WindowInsets
import android.view.accessibility.AccessibilityNodeInfo
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import kotlin.math.roundToInt
import works.windmill.core.SpokenPage
import works.windmill.core.SpokenRange

// Where tonight is written: Android's own field, which lays out only the paragraph that a letter changes. The words are
// Writing's, and the field keeps no more than where a person was in them.
class PageField(private var kept: Int? = null, goesOn: Boolean = false) {
    private var view: PageView? = null

    // Written on when the screen was last left, and not yet again.
    var goesOn = goesOn
        private set

    var isWritten by mutableStateOf(false)
        private set

    // Grows with every letter, caret and layout.
    var changes = 0
        private set

    // The caret's line, in the window.
    fun caretLine(): ClosedFloatingPointRange<Float>? {
        val field = view?.takeIf(View::isAttachedToWindow) ?: return null
        val laidOut = field.layout ?: return null
        val line = laidOut.getLineForOffset(field.selectionEnd)

        val place = IntArray(2)
        field.getLocationInWindow(place)
        val top = place[1] + field.totalPaddingTop

        return (top + laidOut.getLineTop(line)).toFloat()..(top + laidOut.getLineBottom(line)).toFloat()
    }

    // At the end of the page, where a night goes on.
    fun write(window: Window) {
        val field = view ?: return
        field.requestFocus()
        field.setSelection(field.length())
        raiseKeyboard(window, field)
    }

    // The page may be asked for before it stands on the screen.
    fun writeOnceThere(window: Window) {
        val field = view
        if (field == null) {
            kept = null
            goesOn = true
        } else {
            field.post { write(window) }
        }
    }

    fun rest() {
        val field = view ?: return
        field.windowInsetsController?.hide(WindowInsets.Type.ime())
        field.clearFocus()
    }

    // How high the lines of these words stand on the page.
    fun lines(words: IntRange): ClosedFloatingPointRange<Float>? {
        val field = view ?: return null
        val laidOut = field.layout?.takeIf { words.last < field.length() } ?: return null
        val top = laidOut.getLineTop(laidOut.getLineForOffset(words.first))
        val bottom = laidOut.getLineBottom(laidOut.getLineForOffset(words.last))

        return (field.totalPaddingTop + top).toFloat()..(field.totalPaddingTop + bottom).toFloat()
    }

    // While somebody speaks, the page is theirs, and is `spoken` in the place of what was typed.
    @Composable
    fun Content(
        writing: Writing,
        window: Window,
        isWaiting: Boolean,
        onRefused: () -> Unit,
        modifier: Modifier = Modifier,
        spoken: SpokenPage? = null,
    ) {
        val look = look()
        val hint = if (writing.offersHint && spoken == null) stringResource(R.string.start_anywhere) else null
        val name = stringResource(R.string.todays_page)

        AndroidView(
            modifier = modifier,
            factory = { context ->
                PageView(context, writing, onRefused).also { field ->
                    view = field
                    field.name = name
                    writing.shownIn(field)
                    field.wear(look)
                    field.invite(hint)
                    field.setSelection((kept ?: field.length()).coerceAtMost(field.length()))
                    if (goesOn) field.post { goOn(window, field) }
                }
            },
            onRelease = { field ->
                writing.leftBy(field)
                kept = field.selectionEnd
                if (view === field) view = null
                isWritten = false
            },
            update = {
                it.isEnabled = !isWaiting && spoken == null
                it.name = name
                it.wear(look)
                it.speak(spoken)
                it.invite(hint)
            },
        )
    }

    private fun goOn(window: Window, field: PageView) {
        goesOn = false
        field.requestFocus()
        raiseKeyboard(window, field)
    }

    private fun raiseKeyboard(window: Window, field: View) =
        WindowCompat.getInsetsController(window, field).show(WindowInsetsCompat.Type.ime())

    @SuppressLint("ViewConstructor", "AppCompatCustomView")
    private inner class PageView(context: Context, private val writing: Writing, private val onRefused: () -> Unit) :
        EditText(context), Writing.Field {
        // What TalkBack calls the field, beside its words or in the place of them.
        var name = ""

        private var worn: Look? = null
        private val lamp = Paint()
        private var isPut = false
        private var spoken: SpokenPage? = null
        private val unsettled = mutableListOf<Unsettled>()

        init {
            background = null
            gravity = Gravity.TOP
            includeFontPadding = false
            // Every line is as high as the next, in any alphabet, as it is on the earlier pages.
            isFallbackLineSpacing = false
            if (Build.VERSION.SDK_INT >= 35) isLocalePreferredLineHeightForMinimumUsed = false
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or
                InputType.TYPE_TEXT_FLAG_CAP_SENTENCES or InputType.TYPE_TEXT_FLAG_AUTO_CORRECT
            // On a phone on its side the keyboard would cover the journal with a page of its own.
            imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN or EditorInfo.IME_FLAG_NO_EXTRACT_UI
            importantForAutofill = IMPORTANT_FOR_AUTOFILL_NO
            // Android's store of what a screen held is too small for a long page.
            isSaveEnabled = false

            setText(writing.words)
            settle()
            filters = arrayOf(InputFilter(::admitted))
            addTextChangedListener(Typed())
            text.setSpan(WordDone(), 0, text.length, Spannable.SPAN_INCLUSIVE_INCLUSIVE)
        }

        // What was typed, or came from elsewhere, stands here again once nobody speaks.
        override fun put(words: String) {
            if (spoken == null) show(words)
        }

        fun speak(page: SpokenPage?) {
            if (page == spoken) return

            spoken = page
            show(page?.text ?: writing.words)
            dim(page?.unsettled.orEmpty())
        }

        // Words that may still change are dim. As they settle they come up to the ink, at once where the phone has its animations off.
        private fun dim(ranges: List<SpokenRange>) {
            val look = worn ?: return
            for (settled in unsettled) settled.settle(text, look)
            unsettled.clear()

            for (range in ranges) {
                val words = Unsettled(look.faint.toArgb())
                text.setSpan(words, range.start.toInt(), range.end.toInt(), Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                unsettled += words
            }
        }

        private fun show(words: String) {
            val change = Difference.between(text.toString(), words) ?: return
            isPut = true
            text.replace(change.start, change.end, change.words)
            isPut = false
            settle()
        }

        // An empty page is as high as three lines, and stays so while its first ones are written.
        private fun settle() {
            if (text.isEmpty()) minLines = EMPTY_LINES else if (!isFocused) minLines = 1
        }

        fun invite(hint: String?) {
            if (hint == this.hint?.toString()) return

            this.hint = hint?.let {
                SpannableString(it).apply { setSpan(LeadingMarginSpan.Standard(besideCaret()), 0, length, 0) }
            }
        }

        private fun besideCaret() = (5 * resources.displayMetrics.density).roundToInt()

        // Tonight waits with its caret lit, before there is a keyboard for it to blink over.
        override fun onDraw(canvas: Canvas) {
            super.onDraw(canvas)
            val line = worn?.line ?: return
            if (isFocused || text.isNotEmpty()) return

            val width = 2 * resources.displayMetrics.density
            canvas.drawRect(0f, line / 12, width, line * 11 / 12, lamp)
        }

        fun wear(look: Look) {
            if (look == worn) return
            worn = look

            setTextColor(look.ink.toArgb())
            setHintTextColor(look.faint.toArgb())
            lamp.color = look.lamp.toArgb()
            setTextSize(TypedValue.COMPLEX_UNIT_PX, look.size)
            lineHeight = look.line.roundToInt()
            // The room between lines goes under each, and half of it belongs above the first.
            setPadding(0, (lineSpacingExtra / 2).toInt(), 0, 0)

            highlightColor = look.lamp.copy(alpha = 0.4f).toArgb()
            textCursorDrawable = textCursorDrawable?.lit(look)
            textSelectHandle?.lit(look)?.let(::setTextSelectHandle)
            textSelectHandleLeft?.lit(look)?.let(::setTextSelectHandleLeft)
            textSelectHandleRight?.lit(look)?.let(::setTextSelectHandleRight)
        }

        private fun Drawable.lit(look: Look) = mutate().apply { setTint(look.lamp.toArgb()) }

        // A change that is refused leaves the words that it would have replaced.
        private fun admitted(new: CharSequence, from: Int, to: Int, page: Spanned, start: Int, end: Int): CharSequence? {
            if (isPut || writing.admits(page.toString().replaceRange(start, end, new.substring(from, to)))) return null

            onRefused()
            return page.subSequence(start, end)
        }

        // While somebody speaks the field holds their words, and none of them was typed.
        private fun tell() {
            val composing = BaseInputConnection.getComposingSpanStart(text) != -1
            val typed = if (spoken == null) text.toString() else writing.words
            writing.typed(typed, composing)
        }

        // Who listens to the page hears no word of it that may still change.
        override fun onInitializeAccessibilityNodeInfo(info: AccessibilityNodeInfo) {
            super.onInitializeAccessibilityNodeInfo(info)
            val words: CharSequence = spoken?.saved ?: text
            info.hintText = name
            info.isShowingHintText = words.isEmpty()
            info.text = words.ifEmpty { name }
        }

        // A page holds words alone, and what is copied elsewhere may come with colours and sizes.
        override fun onTextContextMenuItem(id: Int) =
            super.onTextContextMenuItem(if (id == android.R.id.paste) android.R.id.pasteAsPlainText else id)

        override fun onFocusChanged(focused: Boolean, direction: Int, previouslyFocusedRect: Rect?) {
            super.onFocusChanged(focused, direction, previouslyFocusedRect)
            isWritten = focused
            if (focused) writing.began() else writing.ended()
            settle()
            // The keyboard may leave a word unfinished, and words from another phone would wait for it.
            if (!focused) clearComposingText()
            changes += 1
        }

        override fun onSelectionChanged(start: Int, end: Int) {
            super.onSelectionChanged(start, end)
            changes += 1
        }

        override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
            super.onLayout(changed, left, top, right, bottom)
            if (changed) changes += 1
        }

        // CaretInSight alone moves the page, or the two would pull it apart.
        override fun requestRectangleOnScreen(rectangle: Rect, immediate: Boolean) = false

        private inner class Typed : TextWatcher {
            override fun beforeTextChanged(text: CharSequence, start: Int, count: Int, after: Int) = Unit

            override fun onTextChanged(text: CharSequence, start: Int, before: Int, count: Int) = Unit

            override fun afterTextChanged(text: Editable) {
                if (!isPut) tell()
            }
        }

        // The keyboard lets go of a word without changing a letter. The text is not to be touched while it does.
        private inner class WordDone : SpanWatcher {
            override fun onSpanRemoved(text: Spannable, what: Any, start: Int, end: Int) {
                if (BaseInputConnection.getComposingSpanStart(text) == -1) post(::tell)
            }

            override fun onSpanAdded(text: Spannable, what: Any, start: Int, end: Int) = Unit

            override fun onSpanChanged(text: Spannable, what: Any, ostart: Int, oend: Int, nstart: Int, nend: Int) = Unit
        }
    }

    private inner class Unsettled(private var colour: Int) : CharacterStyle(), UpdateAppearance {
        override fun updateDrawState(drawn: TextPaint) {
            drawn.color = colour
        }

        fun settle(text: Spannable, look: Look) {
            ValueAnimator.ofArgb(colour, look.ink.toArgb()).apply {
                duration = SETTLES_IN_MS
                addUpdateListener {
                    colour = it.animatedValue as Int
                    view?.invalidate()
                    if (it.animatedFraction == 1f) text.removeSpan(this@Unsettled)
                }
                start()
            }
        }
    }

    // Sizes in pixels, as Compose counts them, so that tonight's words are set like those of the earlier pages.
    private data class Look(val ink: Color, val faint: Color, val lamp: Color, val size: Float, val line: Float)

    @Composable
    private fun look(): Look {
        return Look(
            ink = MaterialTheme.colorScheme.onSurface,
            faint = MaterialTheme.colorScheme.onSurfaceVariant,
            lamp = MaterialTheme.colorScheme.primary,
            size = with(LocalDensity.current) { MaterialTheme.typography.bodyLarge.fontSize.toPx() },
            line = lineHeight(),
        )
    }

    companion object {
        private const val EMPTY_LINES = 3
        private const val SETTLES_IN_MS = 200L

        // Large text grows less than small text, and a line grows with its words.
        @Composable
        fun lineHeight(): Float {
            val style = MaterialTheme.typography.bodyLarge

            return with(LocalDensity.current) { style.fontSize.toPx() } * (style.lineHeight.value / style.fontSize.value)
        }

        // Where a person was in the words, for the page after a phone is turned or the app is ended.
        val Saver: Saver<PageField, Any> = listSaver(
            save = { listOf(it.view?.selectionEnd ?: it.kept ?: -1, if (it.isWritten) 1 else 0) },
            restore = { (caret, written) -> PageField(caret.takeIf { it >= 0 }, goesOn = written == 1) },
        )
    }
}
