package fans.irix.origami

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performTextReplacement
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import uniffi.origami_ffi.OrigamiNameDialog
import uniffi.origami_ffi.OrigamiUiString
import uniffi.origami_ffi.origamiUiString

class NameMachineDialogTest {
    @get:Rule val compose = composeRule()

    @Test fun theDialogSaysWhatTheCoreSaysAndKeepsABadNameIn() {
        val words = OrigamiNameDialog("Clone \u201cIndy\u201d", "Clone", "Indy copy", "A note")
        var typed by mutableStateOf(words.name)
        compose.setContent {
            NameMachineDialog(words, typed, "Enter a name.", busy = false, fraction = null,
                confirmEnabled = false, onName = { typed = it }, onConfirm = {}, onDismiss = {})
        }
        for (text in listOf(words.title, "Enter a name.", "A note", origamiUiString(OrigamiUiString.CANCEL))) {
            compose.onNodeWithText(text).assertExists()
        }
        compose.onNodeWithText(words.confirm).assertIsNotEnabled()
        compose.onNodeWithTag("name-entry").performTextReplacement("Studio")
        compose.runOnIdle { assertEquals("Studio", typed) }
    }

    @Test fun aFinishedCloneSaysWhatItLeftOut() {
        compose.setContent { LeftOutDialog("Indy copy", "The clone has no port forwards.", onDismiss = {}) }
        for (text in listOf("Indy copy", "The clone has no port forwards.", origamiUiString(OrigamiUiString.OK))) {
            compose.onNodeWithText(text).assertExists()
        }
    }
}
