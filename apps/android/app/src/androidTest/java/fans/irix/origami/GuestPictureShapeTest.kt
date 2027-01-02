package fans.irix.origami

import android.Manifest
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.SystemClock
import android.view.View
import android.view.ViewGroup
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.hasText
import androidx.test.core.app.ApplicationProvider
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.rule.ServiceTestRule
import java.io.File
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.ExternalResource
import uniffi.origami_ffi.*

/** Android can keep a taller view's scale on the picture, so on an upright phone the view is never
 *  taller than a 5:4 picture at its width. */
class GuestPictureShapeTest {
    @get:Rule(order = 0) val preferences = object : ExternalResource() {
        override fun before() {
            ApplicationProvider.getApplicationContext<Context>()
                .getSharedPreferences(PreferenceKeys.FILE, Context.MODE_PRIVATE).edit()
                .clear().putBoolean(PreferenceKeys.POWER_NOTE_SEEN, true)
                .putBoolean(PreferenceKeys.PORTRAIT_HINT_SEEN, true).commit()
        }
    }
    @get:Rule(order = 1) val service = ServiceTestRule()
    @get:Rule(order = 2) val compose = activityComposeRule<MainActivity>()

    private val context get() = ApplicationProvider.getApplicationContext<Context>()
    private val instrumentation get() = InstrumentationRegistry.getInstrumentation()

    @Test fun theViewStaysShortUnderTheNoPictureCard() = withMachine { mode, shown ->
        compose.openGuestScreen()
        mode(1280, 1024)
        // The fake starts square, which is taller.
        SystemClock.sleep(1000)
        val tall = watchHeight()
        // The fake build says "No picture" for a gap 20 s after the start.
        SystemClock.sleep(21_000)
        mode(0, 0)
        compose.waitUntil(10_000) { shown() == OrigamiShownState.NO_PICTURE }
        SystemClock.sleep(1000)
        compose.waitForIdle()
        mode(1280, 1024)
        SystemClock.sleep(1000)
        compose.waitForIdle()
        assertEquals(emptyList<String>(), tall)
    }

    @Test fun theViewIsShortBeforeTheFirstMode() = withMachine { mode, _ ->
        compose.openGuestScreen()
        val tall = watchHeight()
        mode(1280, 1024)
        SystemClock.sleep(1000)
        compose.waitForIdle()
        assertEquals(emptyList<String>(), tall)
    }

    /** Every size the surface view has from now that is taller than 5:4 at its width. */
    private fun watchHeight(): List<String> {
        val tall = mutableListOf<String>()
        compose.waitForIdle()
        compose.activityRule.scenario.onActivity { activity ->
            fun find(view: View): FrameSurface? = view as? FrameSurface
                ?: (view as? ViewGroup)?.let { group -> (0 until group.childCount).firstNotNullOfOrNull { find(group.getChildAt(it)) } }
            val surface = requireNotNull(find(activity.window.decorView))
            fun check() {
                if (surface.height * 5 > surface.width * 4 + 5) tall += "${surface.width}x${surface.height}"
            }
            surface.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> check() }
            check()
        }
        return tall
    }

    private fun withMachine(body: ((Int, Int) -> Unit, () -> OrigamiShownState) -> Unit) {
        assumeTrue(InstrumentationRegistry.getArguments().getString("fakeRenderer") == "true")
        if (Build.VERSION.SDK_INT >= 33) {
            instrumentation.uiAutomation.grantRuntimePermission(context.packageName, Manifest.permission.POST_NOTIFICATIONS)
        }
        val binder = service.bindService(Intent(context, SessionService::class.java)) as SessionService.LocalBinder
        fun <T> core(use: (OrigamiCore) -> T): T {
            val result = CompletableFuture<T>()
            binder.withCore { result.complete(use(it)) }
            return result.get(10, TimeUnit.SECONDS)
        }
        val name = "Shape ${System.nanoTime()}"
        val key = core {
            val prom = File(context.cacheDir, "shape-prom.bin").apply { writeBytes(ByteArray(16)) }
            // It has graphics, so the core can say "No picture", and starts before its first frame.
            val operation = it.createMachine(OrigamiCreateRequest(name, "fakeblank.1", null, null,
                prom.absolutePath, null, null, null, null))
            assertEquals(OrigamiOperationState.Succeeded, operation.wait(10_000uL))
            requireNotNull(operation.resultMachine())
        }
        try {
            compose.awaitMachineInLibrary(key)
            compose.onNodeWithTag("machine-list").performScrollToNode(hasText(name))
            compose.onNodeWithText(name).performClick()
            compose.waitUntil(10_000) { compose.onAllNodesWithTag("machine-start-$key").fetchSemanticsNodes().isNotEmpty() }
            compose.onNodeWithTag("machine-start-$key").performClick()
            compose.waitUntil(10_000) { core { it.openMachine(key).use { machine -> machine.view().state } } == OrigamiMachineState.RUNNING }
            body({ width, height ->
                core { core ->
                    core.javaClass.methods.first { it.name.startsWith("fakeResize") }.invoke(core, key, width, height)
                }
            }) { core { it.openMachine(key).use { machine -> machine.view().shown } } }
        } finally {
            context.startService(Intent(context, SessionService::class.java)
                .setAction(SessionService.ACTION_STOP).putExtra(SessionService.EXTRA_MACHINE, key))
        }
    }
}
