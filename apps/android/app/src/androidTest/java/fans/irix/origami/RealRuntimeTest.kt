package fans.irix.origami

import android.content.Context
import androidx.test.core.app.ApplicationProvider
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.security.MessageDigest
import java.util.concurrent.TimeUnit
import org.json.JSONObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.origami_ffi.origamiIsManagedAltix
import uniffi.origami_ffi.OrigamiCore
import uniffi.origami_ffi.OrigamiFirmwareSource
import uniffi.origami_ffi.OrigamiOperationState

class RealRuntimeTest {
    @Test fun installedEnginesAndRunnerAreUsable() {
        assumeTrue(InstrumentationRegistry.getArguments().getString("realRuntime") == "true")
        val context = ApplicationProvider.getApplicationContext<Context>()
        val native = File(context.applicationInfo.nativeLibraryDir)
        val payloads = listOf("liborigami.so", "libqemu-system-mips64.so", "libqemu-system-ia64.so",
            "libqemu-system-i386.so", "libqemu-img.so", "libqemu-sgi-machine-init.so")
        for (name in payloads) {
            val file = File(native, name)
            assertTrue("missing $name", file.isFile)
            assertTrue("not executable: $name", file.canExecute())
            assertFalse("writable: $name", file.canWrite())
        }
        val (data, digest) = copyAndCheckQemuRuntime(context)
        openAndroidCore(File(context.filesDir, "machines").absolutePath, native.absolutePath,
            data.absolutePath, digest, context.noBackupFilesDir, null).use { core ->
            try {
                assertEquals(setOf("qemu", "iris"), core.engines().map { it.id }.toSet())
                assertSupportedOfferings(core)
            } finally {
                core.shutdown()
            }
        }
        val process = ProcessBuilder(File(native, "liborigami.so").absolutePath, "--version")
            .redirectErrorStream(true).apply { environment()["LD_LIBRARY_PATH"] = native.absolutePath }.start()
        val finished = process.waitFor(20, TimeUnit.SECONDS)
        if (!finished) process.destroyForcibly()
        val output = process.inputStream.bufferedReader().readText()
        assertTrue("runner timed out: $output", finished)
        assertEquals(output, 0, process.exitValue())
        assertTrue(output, output.contains("origami", ignoreCase = true))
    }

    @Test fun qemuAndIrisCataloguesAreAvailable() {
        assumeTrue(InstrumentationRegistry.getArguments().getString("staticCatalogue") == "true")
        val context = ApplicationProvider.getApplicationContext<Context>()
        val (data, digest) = copyAndCheckQemuRuntime(context)
        openAndroidCore(File(context.filesDir, "machines").absolutePath,
            context.applicationInfo.nativeLibraryDir, data.absolutePath, digest, context.noBackupFilesDir, null).use { core ->
            try {
                assertSupportedOfferings(core)
            } finally {
                core.shutdown()
            }
        }
    }

    @Test fun anIndyIsCreatedWithoutADisk() {
        assumeTrue(InstrumentationRegistry.getArguments().getString("realRuntime") == "true")
        val context = ApplicationProvider.getApplicationContext<Context>()
        val (data, digest) = copyAndCheckQemuRuntime(context)
        val root = File(context.filesDir, "indy-create-${System.nanoTime()}")
        openAndroidCore(root.absolutePath, context.applicationInfo.nativeLibraryDir,
            data.absolutePath, digest, context.noBackupFilesDir, null).use { core ->
            try {
                core.setAndroidMemoryInfo(androidHostMemory(context))
                val offering = core.catalogue().first { it.engine == "iris" && it.product == "indy" }
                val create = core.createMachine(localMachineRequest("Indy", offering.id, "iris", null, null))
                val created = create.wait(120_000uL)
                assertEquals("create: $created", OrigamiOperationState.Succeeded, created)
            } finally {
                core.shutdown()
                root.deleteRecursively()
            }
        }
    }

    private fun copyAndCheckQemuRuntime(context: Context): Pair<File, String> {
        val data = File(context.filesDir, "qemu")
        val assets = context.assets
        val bundled = assets.list("qemu").orEmpty()
        val digest = copyQemuRuntimeData(assets, data)

        assertFalse("published APK contains a QEMU catalogue", "sgi-machines.json" in bundled)
        assertTrue("published APK contains QEMU keymaps", assets.list("qemu/keymaps").isNullOrEmpty())
        assertFalse("a copied catalogue could bypass QMP", File(data, "sgi-machines.json").exists())
        val provenance = assets.open("qemu/release.json").use { it.readBytes() }
        assertArrayEquals(provenance, File(data, "release.json").readBytes())
        assertEquals(provenance.sha256(), digest)
        assertArrayEquals(assets.open("qemu/$NETWORK_ROM").use { it.readBytes() }, File(data, NETWORK_ROM).readBytes())

        val files = JSONObject(provenance.toString(Charsets.UTF_8)).getJSONObject("files")
        val receipt = assets.open("qemu/android-build-receipt.json").use { it.readBytes() }
        assertEquals(files.getString("assets/qemu/android-build-receipt.json"), receipt.sha256())
        val build = JSONObject(receipt.toString(Charsets.UTF_8))
        assertEquals("arm64-android", build.getString("triplet"))
        val programs = build.getJSONObject("programs")
        for ((name, receiptName) in mapOf(
            "libqemu-system-mips64.so" to "qemu-system-mips64",
            "libqemu-system-ia64.so" to "qemu-system-ia64",
            "libqemu-system-i386.so" to "qemu-system-i386",
            "libqemu-img.so" to "qemu-img",
            "libqemu-sgi-machine-init.so" to "tools/sgi/qemu-sgi-machine-init",
        )) {
            assertEquals(
                programs.getJSONObject(receiptName).getString("stripped_sha256"),
                files.getString("lib/arm64-v8a/$name"),
            )
        }
        return data to digest
    }

    private fun assertSupportedOfferings(core: OrigamiCore) {
        val offerings = core.catalogue()
        val (altix, sgi) = offerings.partition { origamiIsManagedAltix(it.product) }
        assertTrue(
            sgi.map { it.engine to it.product }.toSet()
                .containsAll(setOf("iris" to "indy", "qemu" to "octane2")),
        )
        val indigos = sgi.filter { it.engine == "qemu" && it.product == "indigo" }
        assertEquals(listOf("indigo.1"), indigos.map { it.id })
        for (offering in indigos) {
            assertEquals(offering.id, OrigamiFirmwareSource.DOWNLOADED, offering.firmware)
        }
        assertEquals(
            setOf("altix330", "altix350", "altix3000", "altix450", "altix4700", "altix3700bx2", "prism"),
            altix.map { it.product }.toSet(),
        )
        for (offering in altix) {
            assertEquals("qemu", offering.engine)
            if (offering.product == "altix350") {
                assertEquals("altix350.1", offering.id)
                assertEquals(1u, offering.cpus)
            }
        }
    }

    private fun ByteArray.sha256(): String =
        MessageDigest.getInstance("SHA-256").digest(this).joinToString("") { "%02x".format(it) }
}
