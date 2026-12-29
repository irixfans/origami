package fans.irix.origami

import java.io.File
import java.nio.file.Files
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SwitchFolderCleanupTest {
    @Test fun removesLeftoverSwitchFoldersOnly() {
        val build = File("build").apply { mkdirs() }
        val root = Files.createTempDirectory(build.toPath(), "switch-test-").toFile()
        try {
            val stale = File(root, "sw-x").apply { mkdir() }
            File(stale, "net.sock").writeText("")
            val machine = File(root, "machine").apply { mkdir() }

            removeStaleSwitchFolders(root)

            assertFalse(stale.exists())
            assertTrue(machine.isDirectory)
        } finally {
            root.deleteRecursively()
        }
    }
}
