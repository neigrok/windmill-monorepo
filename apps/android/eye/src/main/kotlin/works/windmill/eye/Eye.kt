package works.windmill.eye

import android.app.Instrumentation
import android.app.UiAutomation
import android.graphics.Rect
import android.hardware.display.DisplayManager
import android.net.LocalServerSocket
import android.net.LocalSocket
import android.os.Bundle
import android.os.Process
import android.view.Display
import android.view.Surface
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import java.util.concurrent.LinkedBlockingQueue
import org.json.JSONArray
import org.json.JSONObject

// The drives look for this name to know that no build of the app holds any of the eye (check-app.sh).
private const val DOOR = "windmill-eye"

// Every app on a phone may knock at such a door and could read the screen there, so only the cable's two users are answered.
private val DRIVES = setOf(Process.ROOT_UID, Process.SHELL_UID)

// Tells a drive what stands on the screen, as a screen reader finds it, at the moment it is asked. Android's own `uiautomator
// dump` tells the same, but begins anew each time, and so waits for a second of quiet before it looks. It knows no rule: when
// a screen is at rest, the drives say (drive/eye.mjs).
class Eye : Instrumentation() {
    private val announced = LinkedBlockingQueue<String>()

    override fun onCreate(arguments: Bundle?) {
        super.onCreate(arguments)
        start()
    }

    // By the flag TalkBack runs on beside it. The app tells it the end of an answer by an announcement, outdated or not.
    @Suppress("DEPRECATION")
    override fun onStart() {
        val phone = getUiAutomation(UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES)
        phone.setOnAccessibilityEventListener { event ->
            if (event.eventType == AccessibilityEvent.TYPE_ANNOUNCEMENT) announced.add(event.text.joinToString("\n"))
        }

        val door = LocalServerSocket(DOOR)
        while (true) {
            door.accept().use { asker -> if (asker.peerCredentials.uid in DRIVES) answer(asker, phone) }
        }
    }

    // A request of HTTP, since every machine has curl to ask with. Its first line names what is asked for, and nothing else counts.
    private fun answer(asker: LocalSocket, phone: UiAutomation) {
        val asked = asker.inputStream.bufferedReader().lineSequence().takeWhile(String::isNotEmpty).toList().firstOrNull() ?: return

        val told = when (asked.split(' ')[1]) {
            "/screen" -> screen(phone)
            "/announced" -> JSONArray(buildList<String> { announced.drainTo(this) })
            else -> null
        }

        val status = if (told == null) "404 Not Found" else "200 OK"
        asker.outputStream.write("HTTP/1.1 $status\r\nConnection: close\r\n\r\n${told ?: ""}".toByteArray())
    }

    // None where no window has the focus. Set anew, what the eye asks of Android empties what it remembers of the screen, on every
    // Android alike: that is brought up to date only as Android tells of a change.
    private fun screen(phone: UiAutomation): JSONArray? {
        phone.serviceInfo = phone.serviceInfo
        val window = phone.rootInActiveWindow ?: return null

        val display = targetContext.getSystemService(DisplayManager::class.java).getDisplay(Display.DEFAULT_DISPLAY)
        val sides = listOf(display.mode.physicalWidth, display.mode.physicalHeight)
        val isTurned = display.rotation == Surface.ROTATION_90 || display.rotation == Surface.ROTATION_270
        val (width, height) = if (isTurned) sides.reversed() else sides

        return JSONArray(parts(window, Rect(0, 0, width, height)).toList())
    }

    private fun parts(node: AccessibilityNodeInfo, display: Rect): Sequence<JSONObject> = sequence {
        val place = Rect().also(node::getBoundsInScreen)
        if (!place.intersect(display)) place.setEmpty()

        yield(
            JSONObject()
                .put("text", node.text ?: "")
                .put("says", node.contentDescription ?: "")
                .put("isField", node.className?.endsWith("EditText") == true)
                .put("showsHint", node.isShowingHintText)
                .put("isFocused", node.isFocused)
                .put("place", JSONArray(listOf(place.left, place.top, place.right, place.bottom))),
        )
        for (at in 0 until node.childCount) {
            val child = node.getChild(at) ?: continue
            if (child.isVisibleToUser) yieldAll(parts(child, display))
        }
    }
}
