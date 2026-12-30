package fans.irix.origami

import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.performClick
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
import uniffi.origami_ffi.OrigamiOffering
import uniffi.origami_ffi.OrigamiUiString
import uniffi.origami_ffi.origamiEngineName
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
            if (it.id == unsupported.id) "Needs more memory than this device has" else null
        }
        assertEquals(listOf(indy), selected.map { it.offering })
        val readyOnly = androidBrowseRows(listOf(indy, larger), "", true, setOf(larger.setupKey())) { null }
        assertEquals(listOf(larger), readyOnly.map { it.offering })
        assertEquals(emptyList<AndroidBrowseRow>(), androidBrowseRows(listOf(indy), "fuel", false, null) { null })
    }

    @Test fun aMachineWithoutReadyMediaCanBeChosenFromTheCatalogue() {
        var chosen: OrigamiOffering? = null
        compose.setContent {
            BrowseSetupMachines(
                AndroidChooser(true, "", {}, {}, {}, { chosen = it }, offline = false, firmwareOffline = false),
                listOf(indy), emptySet(), hasLocalDisk = false, selected = null,
            )
        }
        compose.onNodeWithText(origamiUiString(OrigamiUiString.UNAVAILABLE_FOR_SETUP)).assertDoesNotExist()
        compose.onNodeWithText(origamiUiString(OrigamiUiString.CHOOSE_A_DISK_IMAGE_FOR_THIS_CONFIGURATION),
            useUnmergedTree = true).assertIsDisplayed()
        compose.onNodeWithText("Indy").assertIsEnabled().performClick()
        compose.runOnIdle { assertEquals(indy, chosen) }
    }

    @Test fun searchEnterReturnsTheFirstMatchingConfiguration() {
        var chosen: OrigamiOffering? = null
        var query by mutableStateOf("IP24")
        compose.setContent {
            BrowseSetupMachines(
                AndroidChooser(true, query, { query = it }, {}, {},
                    { chosen = it }, offline = false, firmwareOffline = false),
                listOf(indy), setOf(indy.setupKey()), hasLocalDisk = false, selected = null,
            )
        }
        compose.onNodeWithText("Indy").assertIsDisplayed()
        compose.onNodeWithTag("search-machines").performImeAction()
        compose.runOnIdle { assertEquals(indy, chosen) }
    }

    @Test fun aModelHasOneRowThatAnyOfItsProcessorsFinds() {
        val r4400 = indy.copy(processor = "R4400 150 MHz, 1 MB cache")
        val r5000 = indy.copy(id = "indy.2", label = "Indy, 2 CPUs", cpus = 2u,
            processor = "R5000 180 MHz", searchTerms = "R5000")
        val rows = androidBrowseRows(listOf(r5000, r4400), "r5000", false, null) { null }
        assertEquals(listOf(r4400), rows.map { it.offering })

        compose.setContent {
            BrowseSetupMachines(
                AndroidChooser(true, "", {}, {}, {}, {}, offline = false, firmwareOffline = false),
                listOf(r4400, r5000), emptySet(), hasLocalDisk = true, selected = null,
            )
        }
        compose.onNodeWithText("Indy").assertIsDisplayed()
        compose.onNodeWithText(r4400.label, substring = true, useUnmergedTree = true).assertDoesNotExist()
        compose.onNodeWithText(origamiEngineName("iris"), substring = true, useUnmergedTree = true).assertDoesNotExist()
    }

    @Test fun pickingTheChosenModelAgainKeepsItWhileItCanBeUsed() {
        val chosen = indy.copy(id = "indy.2", cpus = 2u)
        val ready = setOf(indy.setupKey())
        fun row(onlyReady: Boolean) =
            androidBrowseRows(listOf(indy, chosen), "", onlyReady, ready, chosen) { null }.map { it.offering }
        assertEquals(listOf(chosen), row(false))
        assertEquals(listOf(indy), row(true))
        val tooLarge = androidBrowseRows(listOf(indy, chosen), "", false, ready, chosen) {
            "Needs more memory than this device has".takeIf { _ -> it == chosen }
        }
        assertEquals(listOf(AndroidBrowseRow(indy, null)), tooLarge)
    }

    @Test fun noMachineSelectedLeavesCreateDisabledEvenWithAName() {
        var name by mutableStateOf("")
        compose.setContent {
            MediaSetup(listOf(indy), null, name, null, null, false, null,
                onSelect = {}, onName = { name = it }, onProm = {}, onDisk = {}, onCreate = {}, onCancel = {},
                chooser = AndroidChooser(false, "", {}, {}, {}, {}, offline = false, firmwareOffline = true))
        }
        compose.onNodeWithTag("setup-create").assertIsNotEnabled()
        compose.runOnIdle {
            assertEquals("", name)
            name = "My machine"
        }
        compose.onNodeWithTag("setup-create").assertIsNotEnabled()
    }

    @Test fun catalogueButtonUsesTheSelectedLabelAndOpensUnfilteredSearch() {
        var query: String? = null
        var selected by mutableStateOf<OrigamiOffering?>(null)
        compose.setContent {
            SetupCatalogueButton(AndroidChooser(false, "", {}, { query = it }, {}, {},
                offline = false, firmwareOffline = true), selected)
        }
        compose.onNodeWithText(origamiUiString(OrigamiUiString.CHOOSE_A_MACHINE), useUnmergedTree = true).assertIsDisplayed()
        compose.onNodeWithText(origamiUiString(OrigamiUiString.SEARCH_MACHINE_CATALOGUE), useUnmergedTree = true).assertIsDisplayed()
        compose.onNodeWithTag("all-machines").performClick()
        compose.runOnIdle {
            assertEquals("", query)
            query = null
            selected = indy
        }
        compose.onNodeWithText(indy.topologyName).assertIsDisplayed().performClick()
        compose.runOnIdle { assertEquals("", query) }
    }
}
