package fans.irix.origami

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.origami_ffi.OrigamiReadyDisk

class ReadyDiskSelectionTest {
    private val cached = OrigamiReadyDisk("one", "6.5", 123uL, true, "IRIX 6.5")
    private val download = OrigamiReadyDisk("two", "6.2", 456uL, false, "IRIX 6.2")

    @Test fun staleResultsCannotReplaceNewOffering() {
        val selection = ReadyDiskSelection()
        val old = selection.load("iris:indy.1")
        val current = selection.load("qemu:octane2.1")
        selection.complete(old, listOf(cached))
        assertTrue(selection.disks.isEmpty())
        selection.complete(current, listOf(download))
        assertEquals("two", selection.selected?.name)
        assertFalse(selection.loading)
    }

    @Test fun onlyADownloadNeedsANetworkOrAsksAboutMobileData() {
        for (online in listOf(false, true)) for (metered in listOf(false, true)) {
            assertEquals(ReadyStart.CREATE, readyStart(true, online, metered))
        }
        assertEquals(ReadyStart.NO_NETWORK, readyStart(false, online = false, metered = true))
        assertEquals(ReadyStart.ASK_FIRST, readyStart(false, online = true, metered = true))
        assertEquals(ReadyStart.DOWNLOAD, readyStart(false, online = true, metered = false))
    }

    @Test fun onlyADownloadUsesTheJobThatWaitsForANetwork() {
        assertTrue(MachineImportSource.Ready("one", null).needsDownloadJob(34))
        assertFalse(MachineImportSource.Ready("one", null).needsDownloadJob(33))
        assertFalse(MachineImportSource.Ready("one", null, download = false).needsDownloadJob(34))
    }

    @Test fun aRereadWithoutANetworkKeepsTheChosenDiskThatIsNotDownloaded() {
        val selection = ReadyDiskSelection()
        selection.complete(selection.load("iris:indy.1"), listOf(cached, download))
        selection.select("two")
        for (firmwareHere in listOf(true, false)) {
            val request = selection.load("iris:indy.1", selection.selectedName)
            selection.complete(request, readyDisksListed(listOf(cached, download), false, firmwareHere, "two"))
            assertEquals(download, selection.selected)
        }
        // Nothing chosen yet, as on opening New Machine: only what is downloaded.
        assertEquals(listOf(cached), readyDisksListed(listOf(cached, download), false, true, null))
    }

    @Test fun loadingAnotherMachineClearsTheSelection() {
        val selection = ReadyDiskSelection()
        selection.complete(selection.load("iris:indy.1"), listOf(cached))
        selection.load("qemu:octane2.1")
        assertNull(selection.selected)
    }

    @Test fun clearRejectsLateResultsAndRestoreSelectsNamedDisk() {
        val selection = ReadyDiskSelection()
        val old = selection.load("iris:indy.1")
        selection.clear()
        selection.complete(old, listOf(cached))
        assertTrue(selection.disks.isEmpty())
        assertNull(selection.selected)
        val restored = selection.load("iris:indy.1", "two")
        selection.complete(restored, listOf(cached, download))
        assertEquals("two", selection.selected?.name)
    }

    @Test fun retryRestoresSelectionAfterFailure() {
        val selection = ReadyDiskSelection()
        val request = selection.load("iris:indy.1", "two")
        assertEquals("two", selection.selectedName)
        selection.fail(request, "Unavailable")
        assertEquals("two", selection.selectedName)
        val retry = selection.load("iris:indy.1", selection.selectedName)
        selection.complete(retry, listOf(cached, download))
        assertEquals("two", selection.selected?.name)
    }

    @Test fun failureClearsSelectionAndRetryCanRecover() {
        val selection = ReadyDiskSelection()
        val request = selection.load("iris:indy.1")
        selection.fail(request, "Unavailable")
        assertEquals("Unavailable", selection.error)
        assertNull(selection.selected)
        val retry = selection.load("iris:indy.1")
        selection.complete(retry, listOf(cached))
        assertEquals("one", selection.selected?.name)
        assertNull(selection.error)
    }
}
