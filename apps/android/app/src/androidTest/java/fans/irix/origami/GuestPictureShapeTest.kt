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
import kotlin.math.abs
import kotlin.math.floor
import kotlin.random.Random
import org.junit.Assert.assertEquals
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.ExternalResource
import uniffi.origami_ffi.*

/** The picture on screen keeps the guest's proportions, whatever the guest's modes did before. */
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

    @Test fun picturesKeepTheirShapeAfterTheNoPictureCard() = withMachine { mode ->
        compose.openGuestScreen()
        mode(1280, 1024)
        assertShape("first mode", 1280, 1024)
        // The fake build says "No picture" for a gap 20 s after the start.
        SystemClock.sleep(21_000)
        val random = Random(1)
        repeat(50) { round ->
            val first = if (round % 2 == 0) 1024 to 768 else 1280 to 1024
            mode(first.first, first.second)
            SystemClock.sleep(random.nextLong(500))
            mode(0, 0)
            val gap = random.nextLong(500)
            SystemClock.sleep(gap)
            mode(1280, 1024)
            assertShape("round $round, gap $gap ms", 1280, 1024)
        }
    }

    @Test fun picturesKeepTheirShapeWhenTheScreenOpensBeforeAMode() = withMachine { mode ->
        mode(0, 0)
        compose.openGuestScreen()
        val random = Random(2)
        repeat(10) { round ->
            if (round > 0) {
                mode(0, 0)
                compose.activityRule.scenario.recreate()
                compose.openGuestScreen()
            }
            SystemClock.sleep(random.nextLong(500))
            mode(1280, 1024)
            assertShape("opening $round", 1280, 1024)
        }
    }

    private fun withMachine(body: ((Int, Int) -> Unit) -> Unit) {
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
            val operation = it.createMachine(OrigamiCreateRequest(name, "fake.1", null, null,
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
            body { width, height ->
                core { core ->
                    core.javaClass.methods.first { it.name.startsWith("fakeResize") }.invoke(core, key, width, height)
                }
            }
        } finally {
            context.startService(Intent(context, SessionService::class.java)
                .setAction(SessionService.ACTION_STOP).putExtra(SessionService.EXTRA_MACHINE, key))
        }
    }

    /** The fake picture's red is its column and its green its row, so a screenshot says what is drawn where. */
    private fun assertShape(step: String, guestWidth: Int, guestHeight: Int) {
        val deadline = SystemClock.uptimeMillis() + 5_000
        var wrong: String?
        var picture: android.graphics.Bitmap
        var view = ""
        do {
            SystemClock.sleep(300)
            var bounds: IntArray? = null
            compose.activityRule.scenario.onActivity { activity ->
                fun find(view: View): FrameSurface? = view as? FrameSurface
                    ?: (view as? ViewGroup)?.let { group -> (0 until group.childCount).firstNotNullOfOrNull { find(group.getChildAt(it)) } }
                find(activity.window.decorView)?.let {
                    val at = IntArray(2)
                    it.getLocationOnScreen(at)
                    bounds = intArrayOf(at[0], at[1], it.width, it.height)
                }
            }
            picture = requireNotNull(instrumentation.uiAutomation.takeScreenshot())
            wrong = bounds?.let { (x, y, width, height) ->
                view = "view ${width}x$height at $x,$y"
                val scale = minOf(width.toFloat() / guestWidth, height.toFloat() / guestHeight)
                val left = floor((width - guestWidth * scale) / 2)
                val top = floor((height - guestHeight * scale) / 2)
                listOf(0.15f, 0.4f, 0.65f, 0.9f).flatMap { across -> listOf(0.1f, 0.3f, 0.55f, 0.8f).map { across to it } }
                    .firstNotNullOfOrNull { (across, down) ->
                        var column = (guestWidth * across).toInt()
                        var row = (guestHeight * down).toInt()
                        // Keep clear of where the colour wraps round.
                        column = column / 256 * 256 + (column % 256).coerceIn(32, 224)
                        row = row / 256 * 256 + (row % 256).coerceIn(32, 224)
                        val pixel = picture.getPixel(x + (left + column * scale).toInt(), y + (top + row * scale).toInt())
                        val red = android.graphics.Color.red(pixel)
                        val green = android.graphics.Color.green(pixel)
                        if (abs(red - column % 256) <= 8 && abs(green - row % 256) <= 8) null
                        else "guest $column,$row shows colour of $red,$green"
                    }
            } ?: if (bounds == null) "no surface view" else null
        } while (wrong != null && SystemClock.uptimeMillis() < deadline)
        if (wrong == null) return
        val out = File(context.getExternalFilesDir(null), "screen-captures").apply { mkdirs() }
        picture.writePng(File(out, "picture-shape-failed.png"))
        android.os.ParcelFileDescriptor.AutoCloseInputStream(
            instrumentation.uiAutomation.executeShellCommand("dumpsys SurfaceFlinger"),
        ).use { input -> File(out, "picture-shape-surfaceflinger.txt").outputStream().use { input.copyTo(it) } }
        throw AssertionError("$step: $wrong; $view")
    }
}
