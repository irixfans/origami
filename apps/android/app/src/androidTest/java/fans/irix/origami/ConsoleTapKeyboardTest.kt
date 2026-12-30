package fans.irix.origami

import android.content.Context
import android.os.ParcelFileDescriptor
import android.view.View
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.test.click
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performTouchInput
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.test.core.app.ApplicationProvider
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import uniffi.origami_ffi.OrigamiCreateRequest
import uniffi.origami_ffi.OrigamiMachine
import uniffi.origami_ffi.OrigamiOperationState
import uniffi.origami_ffi.OrigamiStopKind

class ConsoleTapKeyboardTest {
    @get:Rule val compose = composeRule()

    @Test fun aTapShowsTheKeyboardAgainAfterBackHidesIt() {
        val context = ApplicationProvider.getApplicationContext<Context>()
        val root = File(context.cacheDir, "tap-${System.nanoTime()}").apply { mkdirs() }
        val prom = File(root, "prom.bin").apply { writeBytes(ByteArray(16)) }
        val core = openAndroidCore(
            root.absolutePath,
            context.applicationInfo.nativeLibraryDir,
            root.absolutePath,
            "",
            context.noBackupFilesDir,
            null,
        )
        // The test emulator has a hardware keyboard, which otherwise keeps the soft one away.
        val setting = "secure show_ime_with_hard_keyboard"
        val before = shell("settings get $setting").trim()
        shell("settings put $setting 1")
        var machine: OrigamiMachine? = null
        val selected = mutableStateOf<OrigamiMachine?>(null)
        lateinit var view: View
        compose.setContent {
            val host = LocalView.current
            SideEffect { view = host }
            OrigamiTheme { selected.value?.let { SerialConsole(it) } }
        }
        try {
            assumeTrue(core.engines().any { it.id == "fake" })
            val operation = core.createMachine(
                OrigamiCreateRequest("Tap keyboard", "fake.1", null, null, prom.absolutePath, null, null, null, null),
            )
            assertEquals(OrigamiOperationState.Succeeded, operation.wait(10_000uL))
            val started = core.startMachine(requireNotNull(operation.resultMachine()))
            machine = started
            compose.runOnIdle { selected.value = started }
            compose.waitUntil(10_000) { compose.onAllNodesWithTag("serial-terminal", useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty() }
            fun shown() = compose.runOnUiThread {
                ViewCompat.getRootWindowInsets(view)?.isVisible(WindowInsetsCompat.Type.ime()) == true
            }
            fun tap() = compose.onNodeWithTag("serial-terminal", useUnmergedTree = true).performTouchInput { click() }
            compose.waitUntil(10_000) { compose.runOnUiThread { view.hasWindowFocus() } }
            tap()
            compose.waitUntil(10_000) { shown() }
            shell("input keyevent KEYCODE_BACK")
            compose.waitUntil(10_000) { !shown() }
            tap()
            compose.waitUntil(10_000) { shown() }
        } finally {
            shell(if (before == "null") "settings delete $setting" else "settings put $setting $before")
            compose.runOnIdle { selected.value = null }
            compose.waitForIdle()
            machine?.let {
                it.stop(OrigamiStopKind.FORCE).wait(10_000uL)
                it.close()
            }
            core.shutdown()
            core.close()
        }
    }

    private fun shell(command: String): String = ParcelFileDescriptor.AutoCloseInputStream(
        InstrumentationRegistry.getInstrumentation().uiAutomation.executeShellCommand(command),
    ).bufferedReader().use { it.readText() }
}
