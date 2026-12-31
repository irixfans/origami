package fans.irix.origami

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import uniffi.origami_ffi.NoHandle
import uniffi.origami_ffi.OrigamiConsoleView
import uniffi.origami_ffi.OrigamiMachine
import uniffi.origami_ffi.OrigamiMachineState
import uniffi.origami_ffi.OrigamiMachineView
import uniffi.origami_ffi.OrigamiShownState
import uniffi.origami_ffi.OrigamiUiString
import uniffi.origami_ffi.origamiUiString

class GuestCtrlAltDelTest {
    @get:Rule val compose = createComposeRule()

    private val plain = OrigamiMachineView(
        key = "machine", name = "Machine", product = "fake", engine = "fake", hasDisplay = true,
        state = OrigamiMachineState.RUNNING, shown = OrigamiShownState.RUNNING,
        exitCode = null, exitReason = null, exitDetail = null, lastError = null, problem = null,
        startError = null, reason = "", note = null, heads = emptyList(), monitors = emptyList(),
        console = OrigamiConsoleView(false, null, 0uL), hostAudioMuted = false, operation = null,
    )

    @Test fun flaggedMachineOffersCtrlAltDelAndAClosableHelpBar() {
        val label = "Send Ctrl+Alt+Del"
        val help = "To sign in, choose Send Ctrl+Alt+Del in \u22ee."
        val view = mutableStateOf(plain.copy(canSendCtrlAltDel = true, startHelp = help))
        val actions = mutableListOf<String>()
        compose.setContent {
            OrigamiTheme {
                Box(Modifier.fillMaxSize()) {
                    GuestScreen(
                        input = GuestInput(OrigamiMachine(NoHandle)),
                        pointerMode = AndroidTouchMode.DIRECT,
                        onPointerModeChange = {},
                        guestWidth = 640,
                        guestHeight = 480,
                        fullScreen = false,
                        onFullScreenChange = {},
                        onBack = {},
                        onConsole = {},
                        onPower = {},
                        onKeyboard = {},
                        compactLayout = true,
                        onCtrlAltDel = guestCtrlAltDel(view.value, true) { actions += "send" },
                        ctrlAltDelLabel = label,
                        startHelp = view.value.startHelp,
                        onHideStartHelp = { actions += "hide" },
                    ) { modifier -> Box(modifier) }
                }
            }
        }

        compose.onNodeWithText(help).assertIsDisplayed()
        compose.onNodeWithText(origamiUiString(OrigamiUiString.CLOSE)).performClick()
        compose.openGuestMore()
        compose.onNodeWithText(label).performClick()
        compose.runOnIdle {
            assertEquals(listOf("hide", "send"), actions)
            view.value = plain
        }
        compose.onNodeWithText(help).assertDoesNotExist()
        compose.openGuestMore()
        compose.onNodeWithText(label).assertDoesNotExist()
    }
}
