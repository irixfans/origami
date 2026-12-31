package fans.irix.origami

import android.net.Uri
import androidx.compose.runtime.MutableState
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import uniffi.origami_ffi.OrigamiDiskChoice
import uniffi.origami_ffi.OrigamiOffering
import uniffi.origami_ffi.OrigamiWindowsRelease

class SetupBackStateTest {
    @get:Rule val compose = activityComposeRule<MainActivity>()

    @Test fun restoredDraftWaitsForConfirmationWhileCatalogueIsPending() {
        compose.activityRule.scenario.onActivity { activity ->
            fun field(name: String) = MainActivity::class.java.getDeclaredField(name).apply { isAccessible = true }
            @Suppress("UNCHECKED_CAST")
            fun state(name: String) = field(name + "\$delegate").get(activity) as MutableState<Any?>
            val dismiss = MainActivity::class.java.getDeclaredMethod("dismissSetup").apply { isAccessible = true }
            fun reset() {
                state("setup").value = true
                state("setupBrowse").value = false
                state("discardSetup").value = false
                state("importing").value = false
                state("newName").value = ""
                state("promUri").value = null
                state("diskUri").value = null
                state("selectedOffering").value = null
                state("identityDraft").value = AndroidIdentityDraft()
                state("setupMemoryMib").value = null
                state("setupDiskChoice").value = OrigamiDiskChoice.IMAGE
                state("externalForSetup").value = false
                field("restoreOfferingKey").set(activity, null)
                field("restoreReadyDisk").set(activity, null)
                field("diskChoiceTouched").set(activity, false)
                field("setupNameEdited").set(activity, false)
            }
            reset()
            dismiss.invoke(activity)
            assertEquals(false, state("setup").value)
            assertEquals(false, state("discardSetup").value)
            val cases = listOf<Pair<String, () -> Unit>>(
                "offering" to { field("restoreOfferingKey").set(activity, "fake:1") },
                "identity" to { state("identityDraft").value = AndroidIdentityDraft(mode = AndroidIdentityMode.MANUAL, id = "7") },
                "memory" to { state("setupMemoryMib").value = 256u },
                "disk choice" to { field("diskChoiceTouched").set(activity, true) },
                "ready disk" to { field("restoreReadyDisk").set(activity, "disk") },
            )
            for ((name, edit) in cases) {
                reset()
                edit()
                dismiss.invoke(activity)
                assertEquals("$name draft was dismissed", true, state("setup").value)
                assertEquals("$name draft did not request confirmation", true, state("discardSetup").value)
            }
        }
    }

    @Test fun windowsAndIrixShareNoDiskImage() {
        compose.activityRule.scenario.onActivity { activity ->
            fun field(name: String) = MainActivity::class.java.getDeclaredField(name).apply { isAccessible = true }
            @Suppress("UNCHECKED_CAST")
            fun state(name: String) = field(name + "\$delegate").get(activity) as MutableState<Any?>
            val select = MainActivity::class.java.getDeclaredMethod("selectSetupOffering", OrigamiOffering::class.java)
                .apply { isAccessible = true }
            fun pick(product: String) = select.invoke(activity, OrigamiOffering("$product.1", product, "qemu", product,
                product, product, true, true, 1u, 1u, 256u, listOf(256u)))
            val image = Uri.parse("content://disks/one.img")
            state("selectedOffering").value = null
            state("diskUri").value = image
            pick("octane2")
            pick("octane")
            assertEquals(image, state("diskUri").value)
            state("setupWindows").value = OrigamiWindowsRelease.WINDOWS2000
            pick("visws320")
            assertEquals(null, state("diskUri").value)
            assertEquals(null, state("setupWindows").value)
        }
    }

    @Test fun tabletFullscreenBackLeavesFullscreenBeforeLibrary() {
        compose.activityRule.scenario.onActivity { activity ->
            fun field(name: String) = MainActivity::class.java.getDeclaredField(name).apply { isAccessible = true }
            @Suppress("UNCHECKED_CAST")
            val fullscreen = field("fullScreen\$delegate").get(activity) as MutableState<Boolean>
            val navigation = field("navigation").get(activity) as LibraryNavigation
            val back = MainActivity::class.java.getDeclaredMethod("backFromGuest", Boolean::class.javaPrimitiveType)
                .apply { isAccessible = true }
            navigation.select("tablet-machine")
            fullscreen.value = true
            back.invoke(activity, true)
            assertEquals(false, fullscreen.value)
            assertEquals("tablet-machine", navigation.selectedKey)
            back.invoke(activity, true)
            assertEquals(null, navigation.selectedKey)
        }
    }
}
