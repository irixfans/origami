package fans.irix.origami

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextReplacement
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import uniffi.origami_ffi.OrigamiBootConsole
import uniffi.origami_ffi.OrigamiChange
import uniffi.origami_ffi.OrigamiForward
import uniffi.origami_ffi.OrigamiMachineSettings
import uniffi.origami_ffi.OrigamiNetworkSetting
import uniffi.origami_ffi.OrigamiScsiAddress
import uniffi.origami_ffi.OrigamiUiString
import uniffi.origami_ffi.OrigamiNetworkMode
import uniffi.origami_ffi.origamiHostNetworkModes

class AndroidNetworkSettingsTest {
    @get:Rule val compose = createComposeRule()

    private fun settings(
        forwards: List<OrigamiForward>,
        mode: OrigamiNetworkMode = OrigamiNetworkMode.USER,
    ) = OrigamiMachineSettings(
        1u, "r4400", "R4400", 1u, listOf(1u), 128u,
        listOf(128u), emptyList(), emptyList(), OrigamiScsiAddress(0u, 1u), OrigamiScsiAddress(0u, 6u),
        OrigamiNetworkSetting(mode, null, null, null, "", null, "", "", emptyList()),
        forwards, emptyList(), "a", emptyList(), hostGpu = false,
    )

    @Test fun networkAddsAndRemovesForwardRulesWhileStopped() {
        val forward = OrigamiForward("ssh", "tcp", 2222u.toUShort(), 22u.toUShort())
        val changes = mutableListOf<OrigamiChange>()
        var locked by mutableStateOf(false)
        compose.setContent {
            AndroidMachineSettings(
                name = "Octane2",
                model = "Octane2",
                settings = settings(listOf(forward)),
                locked = locked,
                busy = false,
                expanded = false,
                networkModes = emptyList(),
                bootConsole = OrigamiBootConsole.SCREEN,
                onChange = changes::add,
                onNetwork = {},
                onPowerOff = {},
                onBack = {},
                initialPane = 4,
            )
        }
        compose.onNodeWithText("ssh").assertIsDisplayed()
        compose.onNodeWithText(settingText(OrigamiUiString.REMOVE)).performClick()
        compose.runOnIdle { assertEquals(listOf(OrigamiChange.RemoveForward("ssh")), changes) }
        compose.onNodeWithText(settingText(OrigamiUiString.ADD_A_PORT_FORWARD)).performClick()
        compose.onNodeWithText(settingText(OrigamiUiString.NAME)).performTextReplacement("guest-ssh")
        compose.onNodeWithText(settingText(OrigamiUiString.HOST_PORT)).performTextReplacement("65536")
        compose.onNodeWithText(settingText(OrigamiUiString.ADD)).assertIsNotEnabled()
        compose.onNodeWithText(settingText(OrigamiUiString.HOST_PORT)).performTextReplacement("2022")
        compose.onNodeWithText(settingText(OrigamiUiString.ADD)).performClick()
        compose.runOnIdle {
            val added = forward.copy(name = "guest-ssh", hostPort = 2022u.toUShort())
            assertEquals(listOf(OrigamiChange.RemoveForward("ssh"), OrigamiChange.AddForward(added)), changes)
            locked = true
        }
        compose.onNodeWithText(settingText(OrigamiUiString.REMOVE)).assertIsNotEnabled()
        compose.onNodeWithText(settingText(OrigamiUiString.ADD_A_PORT_FORWARD)).assertIsNotEnabled()
    }

    @Test fun offlineNetworkHidesPortForwardHeadingAndAddAction() {
        compose.setContent {
            AndroidMachineSettings(
                name = "Octane2",
                model = "Octane2",
                settings = settings(emptyList(), OrigamiNetworkMode.NONE),
                locked = false,
                busy = false,
                expanded = false,
                networkModes = emptyList(),
                bootConsole = OrigamiBootConsole.SCREEN,
                onChange = {},
                onNetwork = {},
                onPowerOff = {},
                onBack = {},
                initialPane = 4,
            )
        }
        compose.onNodeWithText(settingText(OrigamiUiString.PORT_FORWARDS)).assertDoesNotExist()
        compose.onNodeWithText(settingText(OrigamiUiString.ADD_A_PORT_FORWARD)).assertDoesNotExist()
    }

    @Test fun aMachineWithNoNetworkShowsOnlyThatSentence() {
        val saved = settings(listOf(OrigamiForward("ssh", "tcp", 2222u.toUShort(), 22u.toUShort())))
        compose.setContent {
            AndroidMachineSettings(
                name = "Altix",
                model = "Altix 330",
                settings = saved.copy(network = saved.network.copy(mode = OrigamiNetworkMode.NONE, mac = "08:00:69:00:00:01"), hasNetwork = false),
                locked = false,
                busy = false,
                expanded = false,
                networkModes = origamiHostNetworkModes(),
                bootConsole = OrigamiBootConsole.SCREEN,
                onChange = {},
                onNetwork = {},
                onPowerOff = {},
                onBack = {},
                initialPane = 4,
            )
        }
        compose.onNodeWithText(settingText(OrigamiUiString.MACHINE_HAS_NO_NETWORK)).assertIsDisplayed()
        compose.onNodeWithText(settingText(OrigamiUiString.MODE)).assertDoesNotExist()
        compose.onNodeWithText(settingText(OrigamiUiString.ETHERNET_ADDRESS)).assertDoesNotExist()
        compose.onNodeWithText("ssh").assertDoesNotExist()
        compose.onNodeWithText(settingText(OrigamiUiString.ADD_A_PORT_FORWARD)).assertDoesNotExist()
    }
}
