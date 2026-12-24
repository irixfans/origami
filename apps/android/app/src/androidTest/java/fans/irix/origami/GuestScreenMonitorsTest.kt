package fans.irix.origami

import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import uniffi.origami_ffi.NoHandle
import uniffi.origami_ffi.OrigamiMachine
import uniffi.origami_ffi.OrigamiMonitor

class GuestScreenMonitorsTest {
    @get:Rule val compose = createComposeRule()

    private val two = List(2) {
        OrigamiMonitor(it.toUInt(), "Monitor ${it + 1}", "Onyx2 – Monitor ${it + 1}", "Monitor ${it + 1} · 1280 × 1024", it == 0)
    }

    @Test fun theSwitcherShowsOnlyWithSeveralMonitorsAndPicksOne() {
        val monitors = mutableStateOf(emptyList<OrigamiMonitor>())
        val head = mutableStateOf(0)
        compose.setContent {
            AccessibilityTheme {
                GuestScreen(
                    input = GuestInput(OrigamiMachine(NoHandle)),
                    pointerMode = AndroidTouchMode.DIRECT,
                    onPointerModeChange = {},
                    guestWidth = 640,
                    guestHeight = 480,
                    guestHead = head.value,
                    monitors = monitors.value,
                    onMonitor = { head.value = it.head.toInt() },
                    fullScreen = false,
                    onFullScreenChange = {},
                    onBack = {},
                    onConsole = {},
                    onPower = {},
                    onKeyboard = {},
                    compactLayout = true,
                ) { modifier -> Box(modifier) }
            }
        }
        compose.onNodeWithTag("guest-toolbar-monitor").assertDoesNotExist()
        compose.runOnIdle { monitors.value = two }
        compose.onNodeWithTag("guest-toolbar-monitor").assertIsDisplayed().performClick()
        compose.onNodeWithTag("guest-monitor-0").assertIsSelected()
        compose.onNodeWithTag("guest-monitor-1").performClick()
        compose.runOnIdle { assertEquals(1, head.value) }
    }
}
