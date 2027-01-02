package fans.irix.origami

import android.view.View
import android.view.inputmethod.InputMethodManager
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.ViewModelStoreOwner
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import uniffi.origami_ffi.OrigamiActionKind
import uniffi.origami_ffi.OrigamiMachineView
import uniffi.origami_ffi.OrigamiOsview
import uniffi.origami_ffi.OrigamiPlatform
import uniffi.origami_ffi.OrigamiShownState
import uniffi.origami_ffi.origamiMachineCard
import uniffi.origami_ffi.OrigamiUiString
import uniffi.origami_ffi.origamiConsolePanelTitle
import uniffi.origami_ffi.origamiUiString
import uniffi.origami_ffi.OrigamiPointerButton
import uniffi.origami_ffi.OrigamiGuestLabel
import uniffi.origami_ffi.OrigamiMonitor
import uniffi.origami_ffi.origamiGuestLabel
import uniffi.origami_ffi.origamiScreenName
import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min

/** Stands in for the system's accessibility state, which a test process shares with every earlier test. */
internal val LocalAccessibilityEnabled = staticCompositionLocalOf<Boolean?> { null }

internal fun toggleSoftKeyboard(view: View) {
    val keyboard = view.context.getSystemService(InputMethodManager::class.java)
    if (ViewCompat.getRootWindowInsets(view)?.isVisible(WindowInsetsCompat.Type.ime()) == true) {
        keyboard.hideSoftInputFromWindow(view.windowToken, 0)
    } else {
        view.requestFocus()
        keyboard.showSoftInput(view, InputMethodManager.SHOW_IMPLICIT)
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun GuestScreen(
    input: GuestInput,
    pointerMode: AndroidTouchMode,
    onPointerModeChange: (AndroidTouchMode) -> Unit,
    guestWidth: Int,
    guestHeight: Int,
    guestHead: Int = 0,
    monitors: List<OrigamiMonitor> = emptyList(),
    onMonitor: (OrigamiMonitor) -> Unit = {},
    fullScreen: Boolean,
    onFullScreenChange: (Boolean) -> Unit,
    onBack: () -> Unit,
    onConsole: () -> Unit,
    onPower: () -> Unit,
    onKeyboard: () -> Unit,
    waitingForPicture: Boolean = false,
    saving: Boolean = false,
    onResume: (() -> Unit)? = null,
    onScreenshot: (() -> Unit)? = null,
    cpuLoadSample: (suspend () -> OrigamiOsview)? = null,
    mouseMode: AndroidMouseMode = AndroidMouseMode.FOLLOW,
    ownPointer: Boolean = false,
    pictureStatus: String? = null,
    pointerStatus: String? = null,
    captureHint: String? = null,
    consoleToggleLabel: String? = null,
    consoleToggleEnabled: Boolean = true,
    panelShown: Boolean = false,
    onPanelToggle: (() -> Unit)? = null,
    onConsoleWindow: (() -> Unit)? = null,
    onChangeCd: (() -> Unit)? = null,
    onEjectCd: (() -> Unit)? = null,
    onCaptureMouse: (() -> Unit)? = null,
    panelHeight: Float = 240f,
    onPanelHeightChange: (Float) -> Unit = {},
    onPanelHeightCommit: (Float) -> Unit = {},
    panel: (@Composable () -> Unit)? = null,
    extraKeysEnabled: Boolean = false,
    muted: Boolean = false,
    onMute: ((Boolean) -> Unit)? = null,
    onSettings: (() -> Unit)? = null,
    onDiagnostics: (() -> Unit)? = null,
    onPause: (() -> Unit)? = null,
    onReset: (() -> Unit)? = null,
    onShutDown: (() -> Unit)? = null,
    onForceQuit: (() -> Unit)? = null,
    forceQuitLabel: String? = null,
    onCtrlAltDel: (() -> Unit)? = null,
    ctrlAltDelLabel: String? = null,
    startHelp: String? = null,
    onHideStartHelp: () -> Unit = {},
    compactLayout: Boolean? = null,
    guestName: String = "",
    guestKey: String = "",
    onPictureCommand: ((PictureCommand) -> Unit)? = null,
    onKeyboardShortcuts: (() -> Unit)? = null,
    hardwareMousePresent: Boolean = false,
    machineStateWord: String? = null,
    surfaceAnnouncement: String? = null,
    notices: @Composable ColumnScope.() -> Unit = {},
    surface: @Composable (Modifier) -> Unit,
) {
    SideEffect {
        input.pointerMode = pointerMode
        input.ownPointer = ownPointer
        input.mouseMode = mouseMode
        input.guestWidth = guestWidth
        input.guestHeight = guestHeight
        input.guestHead = guestHead
    }
    // A mode switch drops the head for a moment; resizing the view there and back can leave it stretched.
    var heldSize by remember(guestKey) { mutableStateOf(0 to 0) }
    val pictureSize = heldGuestSize(heldSize, guestWidth, guestHeight)
    SideEffect { heldSize = pictureSize }
    val accessibility = LocalContext.current.getSystemService(android.view.accessibility.AccessibilityManager::class.java)
    var systemAccessibilityEnabled by remember { mutableStateOf(accessibility.isEnabled) }
    val accessibilityEnabled = LocalAccessibilityEnabled.current ?: systemAccessibilityEnabled
    var touchExplorationEnabled by remember { mutableStateOf(accessibility.isTouchExplorationEnabled) }
    val modifierState = remember(input) { GuestModifierState() }
    DisposableEffect(accessibility) {
        val accessibilityListener = android.view.accessibility.AccessibilityManager.AccessibilityStateChangeListener {
            systemAccessibilityEnabled = it
        }
        val touchExplorationListener = android.view.accessibility.AccessibilityManager.TouchExplorationStateChangeListener {
            touchExplorationEnabled = it
        }
        accessibility.addAccessibilityStateChangeListener(accessibilityListener)
        accessibility.addTouchExplorationStateChangeListener(touchExplorationListener)
        onDispose {
            accessibility.removeAccessibilityStateChangeListener(accessibilityListener)
            accessibility.removeTouchExplorationStateChangeListener(touchExplorationListener)
        }
    }
    SideEffect {
        input.consumeLatchedModifiers = { modifierState.consume() }
        input.onInputFocusLost = { modifierState.clear() }
        input.touchExplorationEnabled = touchExplorationEnabled
    }
    val cpuLoadOverlay = LocalConfiguration.current.screenWidthDp < 600
    // Not isImeVisible, which reads true until the first insets arrive.
    val keyboardVisible = WindowInsets.ime.getBottom(androidx.compose.ui.platform.LocalDensity.current) > 0
    val view = androidx.compose.ui.platform.LocalView.current
    var guestBoundsInRoot by remember(view) { mutableStateOf<Rect?>(null) }
    val density = androidx.compose.ui.platform.LocalDensity.current
    val systemGestureInsets = ViewCompat.getRootWindowInsets(view)
        ?.getInsets(WindowInsetsCompat.Type.systemGestures())
    val maximumGestureHeight = with(density) { 200.dp.roundToPx() }
    val fallbackGestureWidth = with(density) { 24.dp.roundToPx() }
    val gestureExclusions = remember(
        view.width, view.height, guestBoundsInRoot,
        systemGestureInsets?.left, systemGestureInsets?.right,
        maximumGestureHeight, fallbackGestureWidth, saving,
    ) {
        if (saving) emptyList() else guestScreenGestureExclusions(
            view.width,
            view.height,
            guestBoundsInRoot,
            systemGestureInsets?.left ?: 0,
            systemGestureInsets?.right ?: 0,
            maximumGestureHeight,
            fallbackGestureWidth,
        )
    }
    DisposableEffect(view, gestureExclusions) {
        val previous = view.systemGestureExclusionRects.toList()
        view.systemGestureExclusionRects = previous + gestureExclusions.map {
            android.graphics.Rect(it.left, it.top, it.right, it.bottom)
        }
        onDispose { view.systemGestureExclusionRects = previous }
    }
    val activity = remember(view.context) { view.context.findActivity() }
    val textRequest = remember(activity) {
        (activity as? ViewModelStoreOwner)?.let { ViewModelProvider(it)[GuestTextRequestViewModel::class.java].request }
            ?: GuestTextRequestState()
    }
    SideEffect { view.keepScreenOn = !saving && !waitingForPicture }
    DisposableEffect(view) { onDispose { view.keepScreenOn = false } }
    val granite = Color(0xff282a30)
    val toolbarColor = MaterialTheme.colorScheme.surfaceContainerHigh
    val currentPanelHeight by rememberUpdatedState(panelHeight)
    val updatePanelHeight by rememberUpdatedState(onPanelHeightChange)
    val commitPanelHeight by rememberUpdatedState(onPanelHeightCommit)
    var toolbarVisible by remember { mutableStateOf(true) }
    var toolbarEpoch by remember { mutableIntStateOf(0) }
    val toolbarAction: (() -> Unit) -> Unit = { action -> toolbarEpoch++; action() }
    var cpuLoadVisible by rememberSaveable { mutableStateOf(false) }
    var cpuLoadHeightPx by remember { mutableIntStateOf(0) }
    var startHelpHeightPx by remember { mutableIntStateOf(0) }
    var moreOpen by remember { mutableStateOf(false) }
    var powerMenuOpen by remember { mutableStateOf(false) }
    var monitorsOpen by remember { mutableStateOf(false) }
    var typeTextOpen by rememberSaveable { mutableStateOf(false) }
    DisposableEffect(input, modifierState) {
        onDispose {
            input.consumeLatchedModifiers = null
            input.onInputFocusLost = null
            input.touchExplorationEnabled = false
            modifierState.releaseAll().forEach { input.virtualKeyEvent(it, false) }
        }
    }

    BoxWithConstraints(
        Modifier.fillMaxSize().background(granite).onGloballyPositioned { guestBoundsInRoot = it.boundsInRoot() },
    ) {
      val availableHeight = maxHeight
      val compact = compactLayout ?: (maxWidth < 600.dp)
      // Only the bottom bar hides itself; the wide window's top app bar stays.
      val topBarShown = !compact && !fullScreen
      LaunchedEffect(toolbarEpoch, toolbarVisible, accessibilityEnabled, keyboardVisible, moreOpen, powerMenuOpen, monitorsOpen, topBarShown) {
          if (keyboardVisible || topBarShown) toolbarVisible = true
          if (toolbarVisible && !topBarShown && !accessibilityEnabled && !keyboardVisible && !moreOpen && !powerMenuOpen && !monitorsOpen) {
              kotlinx.coroutines.delay(4000)
              toolbarVisible = false
          }
      }
      val portrait = compact && maxHeight > maxWidth
      val immersive = compact || fullScreen
      DisposableEffect(activity, immersive) {
          val controller = activity?.window?.let { androidx.core.view.WindowCompat.getInsetsController(it, view) }
          if (immersive) {
              controller?.systemBarsBehavior = androidx.core.view.WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
              controller?.hide(androidx.core.view.WindowInsetsCompat.Type.systemBars())
          }
          onDispose { controller?.show(androidx.core.view.WindowInsetsCompat.Type.systemBars()) }
      }
      // Android can keep a taller view's scale on the picture, so the view only ever has a picture's shape.
      val shape = pictureSize.takeIf { it.first > 0 } ?: (1280 to 1024)
      val surfaceHeight = if (portrait) guestPortraitHeight(maxWidth.value, (maxHeight - 96.dp).value, shape.first, shape.second) else null
      // The No picture card needs the full height.
      val pictureHeight = surfaceHeight.takeUnless { waitingForPicture }
      val safeBottomHeight = with(density) { WindowInsets.safeDrawing.getBottom(this).toDp() }
      val cutoutTopHeight = with(density) { WindowInsets.displayCutout.getTop(this).toDp() }
      val cutoutBottomHeight = with(density) { WindowInsets.displayCutout.getBottom(this).toDp() }
      val pictureCutoutHeight = cutoutTopHeight + cutoutBottomHeight
      val pictureContentHeight = (surfaceHeight?.dp ?: 48.dp).coerceAtLeast(48.dp)
      val minimumPictureHeight = pictureContentHeight + pictureCutoutHeight
      val toolbarTextHeight = with(density) { MaterialTheme.typography.labelLarge.lineHeight.toDp() + 16.dp }
      val topBarHeight = 64.dp + with(density) { WindowInsets.systemBars.getTop(this).toDp() }
      val toolbarHeight = if (!compact && !fullScreen) topBarHeight + safeBottomHeight else maxOf(48.dp, toolbarTextHeight) + safeBottomHeight
      val statusStripHeight = if (!compact && !fullScreen && (pictureStatus != null || pointerStatus != null)) 24.dp else 0.dp
      val pointerButtonsHeight = if (pointerMode == AndroidTouchMode.TRACKPAD && !hardwareMousePresent) 56.dp else 0.dp
      val extraKeysHeight = if (extraKeysEnabled) 48.dp else 0.dp
      val resizablePanel = panelShown && !portrait
      val resizeHandleHeight = if (resizablePanel) 48.dp else 0.dp
      val cpuLoadVisibleInBody = !cpuLoadOverlay && cpuLoadVisible && cpuLoadSample != null
      val cpuLoadHeight = if (cpuLoadVisibleInBody) with(density) { cpuLoadHeightPx.toDp() } else 0.dp
      val cpuLoadMinimumHeight = if (cpuLoadVisibleInBody) maxOf(40.dp, cpuLoadHeight) else 0.dp
      val minimumPanelBudget = if (panelShown) 48.dp else 0.dp
      val startHelpHeight = if (startHelp != null) with(density) { startHelpHeightPx.toDp() } else 0.dp
      val requiredBodyHeight = minimumPictureHeight + statusStripHeight + cpuLoadMinimumHeight +
          pointerButtonsHeight + resizeHandleHeight + minimumPanelBudget + extraKeysHeight + toolbarHeight + startHelpHeight
      val shortWindow = availableHeight < requiredBodyHeight
      val fixedPanelChromeHeight = minimumPictureHeight + statusStripHeight + pointerButtonsHeight +
          resizeHandleHeight + extraKeysHeight + toolbarHeight + startHelpHeight
      val cpuLoadHeightLimit = if (panelShown && !shortWindow) {
          (availableHeight - fixedPanelChromeHeight - 48.dp).coerceAtLeast(0.dp)
      } else availableHeight * 0.4f
      val cpuLoadMaximumHeight = minOf(availableHeight * 0.4f, cpuLoadHeightLimit)
      val fittedPanelHeight = (availableHeight - fixedPanelChromeHeight - cpuLoadHeight).coerceAtLeast(0.dp)
      val maxPanelHeight = if (panelShown && shortWindow) maxOf(96.dp, fittedPanelHeight) else fittedPanelHeight
      val minPanelHeight = if (panelShown) minOf(96.dp, maxPanelHeight) else 0.dp
      val panelHeightRange = minPanelHeight.value..maxPanelHeight.value
      val currentPanelHeightRange = rememberUpdatedState(panelHeightRange)
      val appliedPanelHeight = panelHeight.coerceIn(panelHeightRange.start, panelHeightRange.endInclusive).dp
      val guestSemantics = if (saving) Modifier.clearAndSetSemantics {} else Modifier
      val moreMenuItems: @Composable ColumnScope.() -> Unit = {
          if (onCaptureMouse != null) DropdownMenuItem(
              text = { Text(origamiUiString(OrigamiUiString.CAPTURE_MOUSE)) },
              onClick = { onCaptureMouse(); moreOpen = false },
          )
          if (!compact) {
              if (onPause != null) MenuItem(origamiUiString(OrigamiUiString.PAUSE), R.drawable.ic_pause) { onPause(); moreOpen = false }
              else if (onResume != null) MenuItem(origamiUiString(OrigamiUiString.RESUME), R.drawable.ic_play_arrow) { onResume(); moreOpen = false }
              if (onReset != null) MenuItem(origamiUiString(OrigamiUiString.RESET), R.drawable.ic_restart_alt) { onReset(); moreOpen = false }
              if (onShutDown != null) MenuItem(origamiUiString(OrigamiUiString.POWER_OFF), R.drawable.ic_power_settings_new) { onPower(); moreOpen = false }
              if (onForceQuit != null && forceQuitLabel != null) MenuItem(forceQuitLabel, R.drawable.ic_warning) { onForceQuit(); moreOpen = false }
              HorizontalDivider()
          }
          if (onMute != null) DropdownMenuItem(
              text = { Text(origamiUiString(if (muted) OrigamiUiString.UNMUTE else OrigamiUiString.MUTE)) },
              onClick = { onMute(!muted); moreOpen = false },
          )
          if (onCtrlAltDel != null && ctrlAltDelLabel != null) DropdownMenuItem(
              text = { Text(ctrlAltDelLabel) },
              onClick = { onCtrlAltDel(); moreOpen = false },
          )
          DropdownMenuItem(
              text = { Text(uniffi.origami_ffi.origamiCommandTooltip("machine.release-keys", OrigamiPlatform.ANDROID).orEmpty()) },
              onClick = { input.releaseAllKeys(); moreOpen = false },
          )
          if (onPictureCommand != null) {
              DropdownMenuItem(text = { Text(origamiUiString(OrigamiUiString.FIT)) }, onClick = { onPictureCommand(PictureCommand.FIT); moreOpen = false })
              DropdownMenuItem(text = { Text(origamiUiString(OrigamiUiString.ACTUAL_SIZE)) }, onClick = { onPictureCommand(PictureCommand.ACTUAL_SIZE); moreOpen = false })
              DropdownMenuItem(text = { Text(origamiUiString(OrigamiUiString.TWO_TIMES)) }, onClick = { onPictureCommand(PictureCommand.DOUBLE_SIZE); moreOpen = false })
          }
          if (compact && onScreenshot != null) DropdownMenuItem(
              text = { Text(origamiUiString(OrigamiUiString.SCREENSHOT)) },
              onClick = { onScreenshot(); moreOpen = false },
          )
          DropdownMenuItem(
              text = { Text(origamiGuestLabel(OrigamiGuestLabel.TYPE_TEXT)) },
              enabled = textRequest.canOpen(guestKey),
              onClick = { typeTextOpen = textRequest.open(guestKey); moreOpen = false },
          )
          if (onKeyboardShortcuts != null) DropdownMenuItem(
              text = { Text(origamiUiString(OrigamiUiString.KEYBOARD_SHORTCUTS)) },
              onClick = { onKeyboardShortcuts(); moreOpen = false },
          )
          if (onDiagnostics != null) DropdownMenuItem(text = { Text(origamiUiString(OrigamiUiString.DIAGNOSTICS)) }, onClick = { onDiagnostics(); moreOpen = false })
          if (onSettings != null) DropdownMenuItem(text = { Text(origamiUiString(OrigamiUiString.SETTINGS)) }, onClick = { onSettings(); moreOpen = false })
          if (onChangeCd != null) DropdownMenuItem(
              text = { Text(origamiUiString(OrigamiUiString.CHANGE_CD)) },
              onClick = { onChangeCd(); moreOpen = false },
          )
          if (onEjectCd != null) DropdownMenuItem(
              text = { Text(origamiUiString(OrigamiUiString.EJECT)) },
              onClick = { onEjectCd(); moreOpen = false },
          )
          if (onPanelToggle != null) DropdownMenuItem(
              text = { Text(origamiConsolePanelTitle(panelShown, OrigamiPlatform.ANDROID)) },
              onClick = { onPanelToggle(); moreOpen = false },
          )
          if (onConsoleWindow != null) DropdownMenuItem(
              text = { Text(origamiUiString(OrigamiUiString.CONSOLE_IN_NEW_WINDOW)) },
              onClick = { onConsoleWindow(); moreOpen = false },
          )
          if (cpuLoadSample != null) DropdownMenuItem(
              text = { Text(origamiUiString(OrigamiUiString.CPU_LOAD)) },
              trailingIcon = { Checkbox(checked = cpuLoadVisible, onCheckedChange = null) },
              onClick = { cpuLoadVisible = !cpuLoadVisible; moreOpen = false },
          )
      }
      val monitorSwitch: @Composable () -> Unit = {
          monitors.firstOrNull { it.head.toInt() == guestHead }?.let { current ->
              GuestMonitorAnchor(monitors, current, monitorsOpen && !saving,
                  onOpen = { toolbarAction { monitorsOpen = true } }, onDismiss = { monitorsOpen = false }, onMonitor = onMonitor)
          }
      }
      Column(Modifier.fillMaxSize().then(guestSemantics)) {
        if (!compact && !fullScreen) {
            OrigamiTopBar(
                title = guestName,
                subtitle = machineStateWord,
                navigation = TopBarNavigation.BACK,
                onNavigate = onBack,
                actions = {
                    monitorSwitch()
                    ToolbarIcon(origamiGuestLabel(if (keyboardVisible) OrigamiGuestLabel.HIDE_KEYBOARD else OrigamiGuestLabel.SHOW_KEYBOARD),
                        if (keyboardVisible) R.drawable.ic_keyboard_hide else R.drawable.ic_keyboard, "guest-toolbar-keyboard", onKeyboard)
                    ToolbarIcon(origamiGuestLabel(if (pointerMode == AndroidTouchMode.TRACKPAD) OrigamiGuestLabel.TRACKPAD else OrigamiGuestLabel.DIRECT_TOUCH),
                        if (pointerMode == AndroidTouchMode.TRACKPAD) R.drawable.ic_mouse else R.drawable.ic_touch_app, "guest-toolbar-pointer",
                        { onPointerModeChange(if (pointerMode == AndroidTouchMode.TRACKPAD) AndroidTouchMode.DIRECT else AndroidTouchMode.TRACKPAD) })
                    ToolbarIcon(consoleToggleLabel ?: origamiUiString(OrigamiUiString.SHOW_CONSOLE), R.drawable.ic_terminal,
                        "guest-toolbar-console", onConsole, enabled = consoleToggleEnabled && !panelShown)
                    if (onScreenshot != null) ToolbarIcon(origamiUiString(OrigamiUiString.SCREENSHOT), R.drawable.ic_screenshot_monitor,
                        "guest-toolbar-screenshot", onScreenshot)
                    ToolbarIcon(origamiUiString(OrigamiUiString.FULL_SCREEN), R.drawable.ic_fullscreen, "guest-toolbar-fullscreen",
                        { onFullScreenChange(true) })
                    // As on the desktop toolbars, Shut down or Power off acts at once and the rest sit in the menu.
                    ToolbarIcon(
                        origamiUiString(if (onShutDown != null) OrigamiUiString.SHUT_DOWN else OrigamiUiString.POWER_OFF),
                        R.drawable.ic_power_settings_new, "guest-toolbar-power", onShutDown ?: onPower,
                    )
                    GuestMoreAnchor(moreOpen = moreOpen, saving = saving, onOpen = { moreOpen = true },
                        onDismiss = { moreOpen = false }, menuContent = { moreMenuItems() })
                },
            )
        }
        notices()
        // Capped and counted in the heights above, so the picture keeps room with the keyboard open.
        if (startHelp != null) OrigamiBanner(
            startHelp, R.drawable.ic_info,
            Modifier.onSizeChanged { startHelpHeightPx = it.height }
                .windowInsetsPadding(WindowInsets.displayCutout.only(if (immersive) WindowInsetsSides.Horizontal + WindowInsetsSides.Top else WindowInsetsSides.Horizontal))
                .heightIn(max = (availableHeight - safeBottomHeight).coerceAtLeast(0.dp) * 0.4f)
                .verticalScroll(rememberScrollState()).padding(horizontal = 8.dp, vertical = 4.dp),
            actionLabel = origamiUiString(OrigamiUiString.CLOSE), onAction = onHideStartHelp,
        )
        val bodyScrollState = rememberScrollState()
        val bodyModifier = Modifier.weight(1f).fillMaxWidth().then(
            if (shortWindow) Modifier.verticalScroll(bodyScrollState) else Modifier,
        )
        Column(bodyModifier) {
        // In portrait the picture and its mouse buttons sit centred in the space they leave.
        val centredPortrait = pictureHeight != null && !panelShown && !shortWindow
        if (centredPortrait) Spacer(Modifier.weight(1f))
        val pictureModifier = when {
            pictureHeight != null -> Modifier.fillMaxWidth().windowInsetsPadding(WindowInsets.displayCutout)
                .height(if (shortWindow) pictureContentHeight else pictureHeight.dp)
            shortWindow -> Modifier.fillMaxWidth().windowInsetsPadding(WindowInsets.displayCutout).height(pictureContentHeight)
            else -> Modifier.weight(1f).fillMaxWidth()
                .windowInsetsPadding(WindowInsets.displayCutout)
        }
        val pictureActions = Modifier.semantics(mergeDescendants = true) {
            if (guestName.isNotEmpty()) contentDescription = origamiScreenName(guestName)
            stateDescription = pictureStatus.orEmpty()
            liveRegion = LiveRegionMode.Polite
            customActions = buildList {
                if (consoleToggleEnabled && !panelShown) {
                    add(CustomAccessibilityAction(consoleToggleLabel ?: origamiUiString(OrigamiUiString.SHOW_CONSOLE)) { onConsole(); true })
                }
                add(CustomAccessibilityAction(origamiGuestLabel(if (keyboardVisible) OrigamiGuestLabel.HIDE_KEYBOARD else OrigamiGuestLabel.SHOW_KEYBOARD)) { onKeyboard(); true })
                add(CustomAccessibilityAction(origamiUiString(if (onShutDown != null) OrigamiUiString.SHUT_DOWN else OrigamiUiString.POWER_OFF)) { (onShutDown ?: onPower)(); true })
                if (onPause != null) add(CustomAccessibilityAction(origamiUiString(OrigamiUiString.PAUSE)) { onPause(); true })
            }
        }
        Box(pictureModifier.then(if (waitingForPicture) Modifier else pictureActions)) {
            surface(
                (if (portrait) Modifier.align(Alignment.Center).aspectRatio(shape.first.toFloat() / shape.second)
                else Modifier.fillMaxSize()).testTag("guest-surface"),
            )
            if (waitingForPicture) {
                Box(Modifier.matchParentSize().background(granite), contentAlignment = Alignment.Center) {
                    NoPictureCard(onConsole, onPower, consoleToggleEnabled && !panelShown)
                }
            }
            if (cpuLoadOverlay && cpuLoadVisible && cpuLoadSample != null) {
                val available = pictureHeight?.dp ?: availableHeight
                AndroidCpuLoad(cpuLoadSample, overlay = true,
                    modifier = Modifier.align(Alignment.TopCenter).heightIn(max = available * 0.6f))
            }
            if (captureHint != null) {
                Surface(Modifier.align(Alignment.TopCenter).padding(12.dp), shape = CircleShape,
                    color = MaterialTheme.colorScheme.inverseSurface, contentColor = MaterialTheme.colorScheme.inverseOnSurface) {
                    Text(captureHint, Modifier.padding(horizontal = 16.dp, vertical = 8.dp), style = MaterialTheme.typography.labelLarge)
                }
            }
            if (onResume != null) {
                Box(
                    Modifier.matchParentSize().background(Color.Black.copy(alpha = 0.6f)),
                    contentAlignment = Alignment.Center,
                ) {
                    Button(onClick = onResume, modifier = Modifier.heightIn(min = 56.dp),
                        contentPadding = PaddingValues(horizontal = 24.dp)) {
                        Icon(painterResource(R.drawable.ic_play_arrow), null)
                        Spacer(Modifier.width(8.dp))
                        Text(origamiUiString(OrigamiUiString.RESUME), style = MaterialTheme.typography.titleMedium)
                    }
                }
            }
        }
        if (!compact && !fullScreen && (pictureStatus != null || pointerStatus != null)) {
            Row(Modifier.fillMaxWidth().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal)).height(24.dp)
                .background(toolbarColor).padding(horizontal = 16.dp),
                horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                Text(pictureStatus.orEmpty(), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(pointerStatus.orEmpty(), style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        if (!cpuLoadOverlay && cpuLoadVisible && cpuLoadSample != null) {
            AndroidCpuLoad(cpuLoadSample, overlay = false, modifier = Modifier.heightIn(max = cpuLoadMaximumHeight)
                .onSizeChanged { cpuLoadHeightPx = it.height })
        }
        if (pointerMode == AndroidTouchMode.TRACKPAD && !hardwareMousePresent) {
            Row(Modifier.fillMaxWidth().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal))
                .padding(horizontal = 16.dp, vertical = 4.dp), horizontalArrangement = Arrangement.spacedBy(2.dp, Alignment.CenterHorizontally)) {
                listOf(
                    Triple("screen_left", OrigamiGuestLabel.LEFT to OrigamiGuestLabel.LEFT_MOUSE_BUTTON, OrigamiPointerButton.LEFT),
                    Triple("screen_middle", OrigamiGuestLabel.MIDDLE to OrigamiGuestLabel.MIDDLE_MOUSE_BUTTON, OrigamiPointerButton.MIDDLE),
                    Triple("screen_right", OrigamiGuestLabel.RIGHT to OrigamiGuestLabel.RIGHT_MOUSE_BUTTON, OrigamiPointerButton.RIGHT),
                ).forEachIndexed { index, (tag, words, button) ->
                    val accessible = origamiGuestLabel(words.second)
                    val outer = 24.dp
                    val inner = 4.dp
                    Surface(
                        modifier = Modifier.weight(1f).widthIn(max = 160.dp).height(48.dp).testTag(tag)
                            .semantics {
                                contentDescription = accessible
                                onClick {
                                    input.mouseButton(button, true)
                                    input.mouseButton(button, false)
                                    true
                                }
                            }
                            .pointerInput(input, button) {
                                awaitEachGesture {
                                    awaitFirstDown(requireUnconsumed = false)
                                    input.mouseButton(button, true)
                                    try {
                                        waitForUpOrCancellation()
                                    } finally { input.mouseButton(button, false) }
                                }
                            },
                        // One connected group, rounded only at its outer ends.
                        shape = RoundedCornerShape(
                            topStart = if (index == 0) outer else inner, bottomStart = if (index == 0) outer else inner,
                            topEnd = if (index == 2) outer else inner, bottomEnd = if (index == 2) outer else inner,
                        ),
                        color = MaterialTheme.colorScheme.secondaryContainer,
                        contentColor = MaterialTheme.colorScheme.onSecondaryContainer,
                    ) { Box(contentAlignment = Alignment.Center) { Text(origamiGuestLabel(words.first), style = MaterialTheme.typography.labelLarge) } }
                }
            }
        }
        if (panelShown) {
            if (!portrait) {
                val resizeLabel = origamiGuestLabel(OrigamiGuestLabel.RESIZE_CONSOLE_PANEL)
                Box(Modifier.fillMaxWidth().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal)).height(48.dp).testTag("console-panel-handle")
                    .semantics {
                        contentDescription = resizeLabel
                        progressBarRangeInfo = ProgressBarRangeInfo(
                            panelHeight.coerceIn(panelHeightRange.start, panelHeightRange.endInclusive), panelHeightRange,
                        )
                        setProgress { value ->
                            val range = currentPanelHeightRange.value
                            val next = value.coerceIn(range.start, range.endInclusive)
                            onPanelHeightChange(next)
                            onPanelHeightCommit(next)
                            true
                        }
                    }
                    .pointerInput(availableHeight) {
                        var height = currentPanelHeight.coerceIn(
                            currentPanelHeightRange.value.start, currentPanelHeightRange.value.endInclusive,
                        )
                        detectVerticalDragGestures(
                            onDragStart = {
                                height = currentPanelHeight.coerceIn(
                                    currentPanelHeightRange.value.start, currentPanelHeightRange.value.endInclusive,
                                )
                            },
                            onDragEnd = {
                                commitPanelHeight(height.coerceIn(
                                    currentPanelHeightRange.value.start, currentPanelHeightRange.value.endInclusive,
                                ))
                            },
                            onDragCancel = {
                                commitPanelHeight(height.coerceIn(
                                    currentPanelHeightRange.value.start, currentPanelHeightRange.value.endInclusive,
                                ))
                            },
                        ) { change, drag ->
                            change.consume()
                            val range = currentPanelHeightRange.value
                            height = (height - drag / density.density).coerceIn(range.start, range.endInclusive)
                            updatePanelHeight(height)
                        }
                    }, contentAlignment = Alignment.Center) { DragHandle() }
            }
            val panelModifier = if (portrait && !shortWindow) Modifier.weight(1f).fillMaxWidth()
                else Modifier.fillMaxWidth().height(appliedPanelHeight)
            Box(panelModifier.windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal)).testTag("console-panel")) { panel?.invoke() }
        } else if (pictureHeight != null) Spacer(Modifier.weight(1f))
        if (extraKeysEnabled) GuestExtraKeys(input, modifierState, Modifier.fillMaxWidth().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal)))
        }
        if (!compact && !fullScreen) {
            // The top app bar carries the controls; keep clear of the taskbar.
            Spacer(Modifier.windowInsetsBottomHeight(WindowInsets.safeDrawing))
        } else if (!toolbarVisible) {
            Surface(
                modifier = Modifier.align(Alignment.CenterHorizontally)
                    .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom))
                    .padding(bottom = 8.dp),
                tonalElevation = 3.dp, shadowElevation = 3.dp,
                shape = CircleShape,
                color = toolbarColor,
            ) {
                ToolbarIcon(origamiUiString(OrigamiUiString.MORE), null, "guest-toolbar-expand",
                    { toolbarAction { toolbarVisible = true } })
            }
        } else {
            Surface(color = toolbarColor) {
                Row(
                    Modifier.fillMaxWidth().windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal + WindowInsetsSides.Bottom))
                        .padding(horizontal = 8.dp),
                    horizontalArrangement = Arrangement.SpaceEvenly,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    monitorSwitch()
                    ToolbarIcon(origamiGuestLabel(if (keyboardVisible) OrigamiGuestLabel.HIDE_KEYBOARD else OrigamiGuestLabel.SHOW_KEYBOARD),
                        if (keyboardVisible) R.drawable.ic_keyboard_hide else R.drawable.ic_keyboard, "guest-toolbar-keyboard",
                        { toolbarAction(onKeyboard) })
                    ToolbarIcon(origamiGuestLabel(if (pointerMode == AndroidTouchMode.TRACKPAD) OrigamiGuestLabel.TRACKPAD else OrigamiGuestLabel.DIRECT_TOUCH),
                        if (pointerMode == AndroidTouchMode.TRACKPAD) R.drawable.ic_mouse else R.drawable.ic_touch_app, "guest-toolbar-pointer",
                        { toolbarAction { onPointerModeChange(if (pointerMode == AndroidTouchMode.TRACKPAD) AndroidTouchMode.DIRECT else AndroidTouchMode.TRACKPAD) } })
                    ToolbarIcon(consoleToggleLabel ?: origamiUiString(OrigamiUiString.SHOW_CONSOLE), R.drawable.ic_terminal,
                        "guest-toolbar-console", { toolbarAction(onConsole) }, enabled = consoleToggleEnabled && !panelShown)
                    if (!compact) {
                        if (onScreenshot != null) ToolbarIcon(origamiUiString(OrigamiUiString.SCREENSHOT), R.drawable.ic_screenshot_monitor,
                            "guest-toolbar-screenshot", { toolbarAction(onScreenshot) })
                        ToolbarIcon(origamiGuestLabel(OrigamiGuestLabel.EXIT_FULL_SCREEN), R.drawable.ic_fullscreen_exit,
                            "guest-toolbar-fullscreen", { toolbarAction { onFullScreenChange(false) } })
                    }
                    if (!compact) ToolbarIcon(
                        origamiUiString(if (onShutDown != null) OrigamiUiString.SHUT_DOWN else OrigamiUiString.POWER_OFF),
                        R.drawable.ic_power_settings_new, "guest-toolbar-power", { toolbarAction(onShutDown ?: onPower) },
                    )
                    else GuestPowerMenuAnchor(
                        label = origamiUiString(if (onShutDown != null) OrigamiUiString.SHUT_DOWN else OrigamiUiString.POWER_OFF),
                        testTag = "guest-toolbar-power",
                        expanded = powerMenuOpen,
                        saving = saving,
                        onOpen = { toolbarAction { powerMenuOpen = true } },
                        onDismiss = { powerMenuOpen = false },
                        onPause = onPause,
                        onResume = onResume,
                        onReset = onReset,
                        onShutDown = onShutDown,
                        onPowerOff = onPower,
                        onForceQuit = onForceQuit,
                        forceQuitLabel = forceQuitLabel,
                    )
                    GuestMoreAnchor(
                        moreOpen = moreOpen,
                        saving = saving,
                        onOpen = { toolbarAction { moreOpen = true } },
                        onDismiss = { moreOpen = false },
                        menuContent = moreMenuItems,
                    )
                }
            }
        }
      }
      if (typeTextOpen && textRequest.ownerKey == guestKey) {
          GuestTypeTextDialog(
              request = textRequest,
              guestKey = guestKey,
              onTypeText = { text ->
                  val requestId = textRequest.begin(guestKey)
                  if (requestId != null) {
                      val accepted = input.typeText(text) { success -> textRequest.complete(guestKey, requestId, success) }
                      if (!accepted) textRequest.complete(guestKey, requestId, false)
                  }
              },
              onDismiss = { textRequest.dismiss(guestKey); typeTextOpen = false },
          )
      }
      if (machineStateWord != null || surfaceAnnouncement != null) {
          GuestScreenAnnouncements(machineStateWord, surfaceAnnouncement, Modifier.align(Alignment.TopStart))
      }
      if (saving) {
        Box(
            Modifier.matchParentSize().testTag("guest-saving-overlay").background(MaterialTheme.colorScheme.scrim.copy(alpha = 0.72f))
                .pointerInput(Unit) {
                    awaitPointerEventScope {
                        while (true) awaitPointerEvent().changes.forEach { it.consume() }
                    }
                },
            contentAlignment = Alignment.Center,
        ) { SavingCard(onForceQuit = onForceQuit) }
      }
    }
}

@Composable
private fun GuestMoreAnchor(
    moreOpen: Boolean,
    saving: Boolean,
    onOpen: () -> Unit,
    onDismiss: () -> Unit,
    menuContent: @Composable ColumnScope.() -> Unit,
) {
    Box {
        ToolbarIcon(origamiUiString(OrigamiUiString.MORE), null, "guest-toolbar-more", onOpen)
        DropdownMenu(expanded = moreOpen && !saving, onDismissRequest = onDismiss, content = menuContent)
    }
}

/** The monitor on screen, by number, and a menu of them all. */
@Composable
private fun GuestMonitorAnchor(
    monitors: List<OrigamiMonitor>,
    current: OrigamiMonitor,
    expanded: Boolean,
    onOpen: () -> Unit,
    onDismiss: () -> Unit,
    onMonitor: (OrigamiMonitor) -> Unit,
) {
    Box {
        ToolbarIcon(current.name, R.drawable.ic_monitor, "guest-toolbar-monitor", onOpen)
        Badge(Modifier.align(Alignment.TopEnd).padding(4.dp).clearAndSetSemantics {}) { Text("${current.head + 1u}") }
        DropdownMenu(expanded = expanded, onDismissRequest = onDismiss) {
            monitors.forEach { monitor ->
                DropdownMenuItem(
                    text = { Text(monitor.name) },
                    modifier = Modifier.testTag("guest-monitor-${monitor.head}").semantics { selected = monitor == current },
                    trailingIcon = if (monitor == current) ({ Icon(painterResource(R.drawable.ic_check), null) }) else null,
                    onClick = { onDismiss(); onMonitor(monitor) },
                )
            }
        }
    }
}

@Composable
private fun GuestPowerMenuAnchor(
    label: String,
    testTag: String,
    expanded: Boolean,
    saving: Boolean,
    onOpen: () -> Unit,
    onDismiss: () -> Unit,
    onPause: (() -> Unit)?,
    onResume: (() -> Unit)?,
    onReset: (() -> Unit)?,
    onShutDown: (() -> Unit)?,
    onPowerOff: () -> Unit,
    onForceQuit: (() -> Unit)?,
    forceQuitLabel: String?,
) {
    Box {
        ToolbarIcon(label, R.drawable.ic_power_settings_new, testTag, onOpen)
        DropdownMenu(expanded = expanded && !saving, onDismissRequest = onDismiss) {
            if (onPause != null) MenuItem(origamiUiString(OrigamiUiString.PAUSE), R.drawable.ic_pause) { onDismiss(); onPause() }
            else if (onResume != null) MenuItem(origamiUiString(OrigamiUiString.RESUME), R.drawable.ic_play_arrow) { onDismiss(); onResume() }
            if (onReset != null) MenuItem(origamiUiString(OrigamiUiString.RESET), R.drawable.ic_restart_alt) { onDismiss(); onReset() }
            if (onShutDown != null) MenuItem(origamiUiString(OrigamiUiString.SHUT_DOWN), R.drawable.ic_power_settings_new) { onDismiss(); onShutDown() }
            MenuItem(origamiUiString(OrigamiUiString.POWER_OFF), R.drawable.ic_power_settings_new) { onDismiss(); onPowerOff() }
            if (onForceQuit != null && forceQuitLabel != null) {
                HorizontalDivider()
                MenuItem(forceQuitLabel, R.drawable.ic_warning) { onDismiss(); onForceQuit() }
            }
        }
    }
}

/** A 48 dp toolbar icon with a tooltip; a null icon is the overflow mark. */
@Composable
private fun ToolbarIcon(
    label: String,
    @androidx.annotation.DrawableRes icon: Int?,
    testTag: String,
    onClick: () -> Unit,
    enabled: Boolean = true,
) {
    TooltipIconButton(
        if (icon == null) MoreIcon() else painterResource(icon), label, onClick,
        Modifier.size(48.dp).testTag(testTag), enabled,
    )
}

@Composable
internal fun GuestScreenAnnouncements(
    machineStateWord: String?,
    surfaceAnnouncement: String?,
    modifier: Modifier = Modifier,
) {
    Box(modifier) {
        machineStateWord?.let { word ->
            Text(
                word,
                Modifier.size(1.dp).alpha(0f).testTag("guest-machine-state-announcement")
                    .semantics { liveRegion = LiveRegionMode.Polite },
            )
        }
        surfaceAnnouncement?.let { word ->
            Text(
                word,
                Modifier.size(1.dp).alpha(0f).testTag("guest-surface-announcement")
                    .semantics { liveRegion = LiveRegionMode.Polite },
            )
        }
    }
}

internal data class GuestGestureExclusionRect(val left: Int, val top: Int, val right: Int, val bottom: Int)

internal fun guestScreenGestureExclusions(
    viewWidth: Int,
    viewHeight: Int,
    guestBounds: Rect?,
    leftGestureInset: Int,
    rightGestureInset: Int,
    maximumVerticalExtent: Int,
    fallbackEdgeWidth: Int,
): List<GuestGestureExclusionRect> {
    if (viewWidth <= 0 || viewHeight <= 0 || maximumVerticalExtent <= 0 || guestBounds == null) return emptyList()

    val guestLeft = ceil(guestBounds.left).toInt().coerceIn(0, viewWidth)
    val guestTop = ceil(guestBounds.top).toInt().coerceIn(0, viewHeight)
    val guestRight = floor(guestBounds.right).toInt().coerceIn(0, viewWidth)
    val guestBottom = floor(guestBounds.bottom).toInt().coerceIn(0, viewHeight)
    val top = max(guestTop, viewHeight - maximumVerticalExtent)
    val bottom = guestBottom
    if (bottom <= top) return emptyList()

    val leftWidth = (leftGestureInset.takeIf { it > 0 } ?: fallbackEdgeWidth).coerceIn(0, viewWidth)
    val rightWidth = (rightGestureInset.takeIf { it > 0 } ?: fallbackEdgeWidth).coerceIn(0, viewWidth)
    return buildList(2) {
        if (guestLeft == 0 && guestRight > 0 && leftWidth > 0) {
            add(GuestGestureExclusionRect(0, top, min(guestRight, leftWidth), bottom))
        }
        if (guestRight == viewWidth && guestLeft < viewWidth && rightWidth > 0) {
            add(GuestGestureExclusionRect(max(guestLeft, viewWidth - rightWidth), top, viewWidth, bottom))
        }
    }
}

@Composable
internal fun GuestThermalNotice(message: String, onPause: (() -> Unit)?) {
    OrigamiBanner(message, R.drawable.ic_device_thermostat, Modifier.padding(horizontal = 8.dp, vertical = 4.dp),
        tone = BannerTone.CAUTION, actionLabel = onPause?.let { origamiUiString(OrigamiUiString.PAUSE) }, onAction = onPause)
}

internal fun guestCtrlAltDel(view: OrigamiMachineView, commandEnabled: Boolean, send: () -> Unit): (() -> Unit)? =
    send.takeIf { view.canSendCtrlAltDel && commandEnabled }

/** Shutdown progress: calm and unmissable, read once by TalkBack, offering Force quit when live. */
@Composable
private fun SavingCard(onForceQuit: (() -> Unit)? = null) {
    val card = remember { origamiMachineCard(OrigamiShownState.SAVING, null, "", OrigamiPlatform.ANDROID) }
        ?: return
    val forceQuit = remember(card) { card.actions.firstOrNull { it.kind == OrigamiActionKind.FORCE_QUIT } }
    Surface(
        Modifier.padding(24.dp).widthIn(min = 280.dp, max = 360.dp).testTag("guest-saving-card"),
        shape = MaterialTheme.shapes.extraLarge,
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        shadowElevation = 6.dp,
    ) {
        Column(Modifier.padding(horizontal = 24.dp, vertical = 32.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            Column(
                Modifier.semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite },
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                CircularProgressIndicator(Modifier.size(56.dp).testTag("guest-saving-progress"), strokeWidth = 5.dp,
                    strokeCap = StrokeCap.Round)
                Spacer(Modifier.height(24.dp))
                Text(card.title, style = MaterialTheme.typography.headlineSmall, textAlign = androidx.compose.ui.text.style.TextAlign.Center,
                    modifier = Modifier.semantics { heading() })
                Spacer(Modifier.height(8.dp))
                Text(card.body, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
                    textAlign = androidx.compose.ui.text.style.TextAlign.Center)
            }
            if (onForceQuit != null && forceQuit != null) {
                Spacer(Modifier.height(20.dp))
                OutlinedButton(
                    onClick = onForceQuit,
                    modifier = Modifier.testTag("guest-saving-force-quit"),
                    colors = ButtonDefaults.outlinedButtonColors(contentColor = MaterialTheme.colorScheme.error),
                ) { Text(forceQuit.label) }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun NoPictureCard(onConsole: () -> Unit, onPower: () -> Unit, consoleEnabled: Boolean) {
    val card = remember { origamiMachineCard(OrigamiShownState.NO_PICTURE, null, "", OrigamiPlatform.ANDROID) }
        ?: return
    Surface(Modifier.padding(24.dp).widthIn(max = 384.dp).testTag("no-picture-card"), shape = MaterialTheme.shapes.extraLarge,
        color = MaterialTheme.colorScheme.surfaceContainerHigh) {
        Column(Modifier.padding(24.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Icon(painterResource(R.drawable.ic_monitor), null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
            Text(card.title, style = MaterialTheme.typography.headlineSmall)
            Text(card.body, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for (action in card.actions) when (action.kind) {
                    OrigamiActionKind.OPEN_CONSOLE -> Button(onClick = onConsole, enabled = consoleEnabled) { Text(action.label) }
                    OrigamiActionKind.POWER_OFF -> OutlinedButton(onClick = onPower) { Text(action.label) }
                    else -> Unit
                }
            }
        }
    }
}

/** The guest size the picture is laid out for: the last known one while there is none. */
internal fun heldGuestSize(held: Pair<Int, Int>, width: Int, height: Int): Pair<Int, Int> =
    if (width > 0 && height > 0) width to height else held

internal fun guestPortraitHeight(width: Float, available: Float, guestWidth: Int, guestHeight: Int): Float? {
    if (width <= 0f || available <= 0f || guestWidth <= 0 || guestHeight <= 0) return null
    return (width * guestHeight / guestWidth).coerceAtMost(available)
}

private fun android.content.Context.findActivity(): android.app.Activity? = when (this) {
    is android.app.Activity -> this
    is android.content.ContextWrapper -> baseContext.findActivity()
    else -> null
}
