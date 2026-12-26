package fans.irix.origami

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performImeAction
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import uniffi.origami_ffi.OrigamiNewMachinePick
import uniffi.origami_ffi.OrigamiOffering
import uniffi.origami_ffi.OrigamiReadyDisk
import uniffi.origami_ffi.OrigamiUiString
import uniffi.origami_ffi.origamiUiString

class NewMachineChooserTest {
    @get:Rule val compose = createComposeRule()

    private val indy = OrigamiOffering("indy.1", "Indy, 1 CPU", "iris", "indy", "indy", "Indy",
        true, true, 1u, 1u, 128u, listOf(128u), family = "Indy and Indigo2", searchTerms = "R4400 IP24 XL")

    @Test fun searchGroupsVariantsAndPrefersAnAvailableSmallerConfiguration() {
        val larger = indy.copy(id = "indy.2", cpus = 2u)
        val unsupported = indy.copy(id = "indy.3", cpus = 3u)
        val selected = androidBrowseRows(listOf(unsupported, larger, indy), "  ip24\t xl  ", true,
            setOf(larger.setupKey(), unsupported.setupKey(), indy.setupKey())) {
            if (it.cpus > 2u) "Needs a computer" else null
        }
        assertEquals(listOf(indy), selected.map { it.offering })
        assertEquals(emptyList<AndroidBrowseRow>(), androidBrowseRows(listOf(indy), "fuel", false, null) { null })
    }

    @Test fun searchEnterReturnsTheFirstMatchingConfiguration() {
        var chosen: OrigamiOffering? = null
        var query by mutableStateOf("IP24")
        compose.setContent {
            BrowseSetupMachines(
                AndroidChooser(emptyList(), true, query, { query = it }, {}, {}, {},
                    { chosen = it }, offline = false, firmwareOffline = false),
                listOf(indy), setOf(indy.setupKey()), hasLocalDisk = false,
            )
        }
        compose.onNodeWithText("Indy").assertIsDisplayed()
        compose.onNodeWithTag("search-machines").performImeAction()
        compose.runOnIdle { assertEquals(indy, chosen) }
    }

    @Test fun theSharedRecommendationShowsItsNamedRelease() {
        val disk = OrigamiReadyDisk("irix/6.5.22/indy-uber-f83b5c1e.chd", "6.5.22", 835000000uL, false, "IRIX 6.5.22, 835 MB")
        val pick = OrigamiNewMachinePick(indy.id, indy.engine, indy.product,
            "Indy: See an SGI desktop", "IRIX 6.5.22, 835 MB download, 128 MB memory", disk)
        compose.setContent {
            SetupSuggestions(
                AndroidChooser(listOf(pick), false, "", {}, {}, {}, {}, {}, offline = false, firmwareOffline = true),
                indy, disk.name,
            )
        }
        compose.onNodeWithText(pick.title).assertIsDisplayed()
        compose.onNodeWithText(pick.detail).assertIsDisplayed()
        compose.onNodeWithText(origamiUiString(OrigamiUiString.RECOMMENDED)).assertIsDisplayed()
    }
}
