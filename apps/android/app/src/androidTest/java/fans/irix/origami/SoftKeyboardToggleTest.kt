package fans.irix.origami

import android.os.ParcelFileDescriptor
import android.widget.EditText
import androidx.activity.ComponentActivity
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Rule
import org.junit.Test

class SoftKeyboardToggleTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    @Test fun theSecondPressHidesTheKeyboard() {
        // The test emulator has a hardware keyboard, which otherwise keeps the soft one away.
        val setting = "secure show_ime_with_hard_keyboard"
        val before = shell("settings get $setting").trim()
        shell("settings put $setting 1")
        try {
            val view = compose.runOnUiThread { EditText(compose.activity).also(compose.activity::setContentView) }
            fun shown() = compose.runOnUiThread {
                ViewCompat.getRootWindowInsets(view)?.isVisible(WindowInsetsCompat.Type.ime()) == true
            }
            compose.waitUntil(10_000) { compose.runOnUiThread { view.hasWindowFocus() } }
            compose.runOnUiThread { toggleSoftKeyboard(view) }
            compose.waitUntil(10_000) { shown() }
            compose.runOnUiThread { toggleSoftKeyboard(view) }
            compose.waitUntil(10_000) { !shown() }
        } finally {
            shell(if (before == "null") "settings delete $setting" else "settings put $setting $before")
        }
    }

    private fun shell(command: String): String = ParcelFileDescriptor.AutoCloseInputStream(
        InstrumentationRegistry.getInstrumentation().uiAutomation.executeShellCommand(command),
    ).bufferedReader().use { it.readText() }
}
