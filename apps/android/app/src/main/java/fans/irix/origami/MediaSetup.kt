package fans.irix.origami

import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.material3.Button
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.onKeyEvent
import android.content.ContentResolver
import android.provider.OpenableColumns
import android.os.CancellationSignal
import androidx.annotation.DrawableRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MenuAnchorType
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedCard
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.produceState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.collapse
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.expand
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import uniffi.origami_ffi.OrigamiFirmwareSource
import uniffi.origami_ffi.OrigamiOffering
import uniffi.origami_ffi.OrigamiModelWanted
import uniffi.origami_ffi.OrigamiDiskChoice
import uniffi.origami_ffi.OrigamiReadyDisk
import uniffi.origami_ffi.OrigamiUiString
import uniffi.origami_ffi.OrigamiIdentityPreview
import uniffi.origami_ffi.OrigamiIdentityField
import uniffi.origami_ffi.origamiDiskOptions
import uniffi.origami_ffi.origamiDiskOptionsForMachine
import uniffi.origami_ffi.OrigamiPlatform
import uniffi.origami_ffi.origamiNewMachineNetworkNotice
import uniffi.origami_ffi.OrigamiWindowsQuestion
import uniffi.origami_ffi.OrigamiWindowsRelease
import uniffi.origami_ffi.origamiUiString
import uniffi.origami_ffi.OrigamiAndroidError
import uniffi.origami_ffi.OrigamiLibraryLabel
import uniffi.origami_ffi.OrigamiSettingsLabel
import uniffi.origami_ffi.OrigamiTransferLabel
import uniffi.origami_ffi.origamiAndroidError
import uniffi.origami_ffi.origamiLibraryLabel
import uniffi.origami_ffi.origamiSettingsLabel
import uniffi.origami_ffi.origamiTransferLabel
import uniffi.origami_ffi.origamiEngineName
import uniffi.origami_ffi.origamiMib
import uniffi.origami_ffi.origamiModelWithMemory
import uniffi.origami_ffi.origamiModelChoice
import uniffi.origami_ffi.origamiRequiresLocalProm
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.Job
import kotlinx.coroutines.InternalCoroutinesApi

internal fun setupCanCreate(hasOffering: Boolean, name: String, hasProm: Boolean, hasDisk: Boolean, busy: Boolean): Boolean =
    hasOffering && name.isNotBlank() && hasProm && hasDisk && !busy

private val numericDocumentId = Regex("(?:[A-Za-z][A-Za-z0-9_.-]*:)?[0-9]+")

internal fun setupMediaName(displayName: String?, pathSegment: String?, fallback: String): String {
    val name = displayName?.takeIf { it.isNotBlank() } ?: pathSegment?.takeUnless(numericDocumentId::matches)
    return name?.substringAfterLast('/')?.substringAfterLast('\\')?.takeIf { it.isNotBlank() } ?: fallback
}

@OptIn(InternalCoroutinesApi::class)
private suspend fun documentDisplayName(resolver: ContentResolver, uri: Uri): String? = withContext(Dispatchers.IO) {
    val signal = CancellationSignal()
    val cancellation = currentCoroutineContext()[Job]?.invokeOnCompletion(onCancelling = true) { signal.cancel() }
    try {
        resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null, signal)?.use { cursor ->
            val index = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
            if (index >= 0 && cursor.moveToFirst() && !cursor.isNull(index)) cursor.getString(index) else null
        }
    } catch (_: Exception) {
        null
    } finally {
        cancellation?.dispose()
    }
}

@Composable
internal fun MediaSetupDialog(onDismiss: () -> Unit, content: @Composable () -> Unit) {
    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        val width = if (LocalConfiguration.current.screenWidthDp >= 720) 820.dp else 560.dp
        Surface(
            modifier = Modifier.widthIn(max = width).fillMaxWidth().fillMaxHeight(0.9f).testTag("setup-dialog"),
            shape = MaterialTheme.shapes.extraLarge,
            color = MaterialTheme.colorScheme.surfaceContainerHigh,
        ) { content() }
    }
}

internal fun OrigamiOffering?.setupDiskOptions(readyAvailable: Boolean) =
    origamiDiskOptionsForMachine(readyAvailable, this?.product.orEmpty(), this?.runsIrix ?: true, OrigamiPlatform.ANDROID)

internal fun OrigamiOffering.canCreateWithoutDisk(): Boolean =
    setupDiskOptions(false).any { it.choice == OrigamiDiskChoice.NO_DISK }

internal fun OrigamiOffering.needsLocalProm(): Boolean =
    firmware?.let { it == OrigamiFirmwareSource.USER_SUPPLIED } ?: origamiRequiresLocalProm(engine)

internal fun OrigamiOffering.setupMemoryAfterRefresh(previous: UInt?): UInt =
    previous?.takeIf { size ->
        size in memoryAcceptedMib && (memoryChoices.any { it.mib == size && it.allowed } ||
            memoryChoices.none { it.allowed })
    } ?: memoryDefaultMib

internal fun hasSetupDiskImage(disk: Uri?, externalDisk: String?, problem: String?, useImage: Boolean): Boolean =
    useImage && problem == null && (disk != null || !externalDisk.isNullOrBlank())

internal fun androidSetupProblem(offering: OrigamiOffering): String? {
    val memory = offering.memoryChoices
    if (memory.isEmpty() || memory.any { it.allowed }) return null
    return memory.firstNotNullOfOrNull { it.problem }
        ?: origamiAndroidError(OrigamiAndroidError.ORIGAMI_COULDNT_CHECK_THE_MEMORY_AVAILABLE)
}

internal fun setupDiskImageNote(offering: OrigamiOffering, readyDiskKeys: Set<String>?, hasLocalDisk: Boolean): String? =
    if (!hasLocalDisk && !offering.canCreateWithoutDisk() && readyDiskKeys?.contains(offering.setupKey()) == false)
        origamiUiString(OrigamiUiString.CHOOSE_A_DISK_IMAGE_FOR_THIS_CONFIGURATION)
    else null

@Composable
internal fun WindowsChoice(question: OrigamiWindowsQuestion, chosen: OrigamiWindowsRelease?, enabled: Boolean, heading: Boolean = true, onChoose: (OrigamiWindowsRelease) -> Unit) {
    question.warning?.let {
        Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.testTag("setup-windows-warning"))
    }
    if (!question.ask) return
    if (heading) Text(origamiUiString(OrigamiUiString.WHICH_WINDOWS_IS_ON_THIS_DISK))
    Column(Modifier.selectableGroup().testTag("setup-windows")) {
        for ((release, label) in listOf(OrigamiWindowsRelease.NT40 to OrigamiUiString.WINDOWS_NT40,
            OrigamiWindowsRelease.WINDOWS2000 to OrigamiUiString.WINDOWS2000)) {
            OrigamiListItem(
                modifier = Modifier.selectable(selected = chosen == release, enabled = enabled, role = Role.RadioButton,
                    onClick = { onChoose(release) }),
                leadingContent = { RadioButton(selected = chosen == release, onClick = null, enabled = enabled) },
                headlineContent = { Text(origamiUiString(label)) },
            )
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun MediaSetup(
    offerings: List<OrigamiOffering>, selected: OrigamiOffering?, name: String,
    prom: Uri?, disk: Uri?, busy: Boolean, message: String?,
    onSelect: (OrigamiOffering) -> Unit, onName: (String) -> Unit,
    onProm: () -> Unit, onDisk: () -> Unit, onCreate: () -> Unit, onCancel: () -> Unit,
    progress: Float? = null,
    loading: Boolean = false,
    catalogueError: String? = null,
    onRetry: () -> Unit = {},
    ready: ReadyDiskSelection? = null,
    useReady: Boolean = false,
    onDiskMode: (Boolean) -> Unit = {},
    onReadyDisk: (String) -> Unit = {},
    onReadyRetry: () -> Unit = {},
    diskChoice: OrigamiDiskChoice? = null,
    onDiskChoice: ((OrigamiDiskChoice) -> Unit)? = null,
    nameProblem: String? = null,
    nameValidationPending: Boolean = false,
    onValidateName: ((String) -> Unit)? = null,
    diskProblem: String? = null,
    firmwareProblem: String? = null,
    retryCreation: (() -> Unit)? = null,
    externalDiskName: String? = null,
    identityDraft: AndroidIdentityDraft? = null,
    identityPreview: OrigamiIdentityPreview? = null,
    identityCaption: String? = null,
    onIdentityDraftChange: ((AndroidIdentityDraft) -> Unit)? = null,
    onPreviewIdentity: ((AndroidIdentityDraft) -> Unit)? = null,
    onCreateWithIdentity: ((AndroidIdentityDraft) -> Unit)? = null,
    memoryPerNodeMib: UInt? = null,
    onMemoryPerNode: ((UInt?) -> Unit)? = null,
    onCreateWithOptions: ((AndroidIdentityDraft, UInt?) -> Unit)? = null,
    readyDiskKeys: Set<String>? = null,
    readyCatalogueLoading: Boolean = false,
    readyCatalogueError: String? = null,
    chooser: AndroidChooser? = null,
    windowsQuestion: OrigamiWindowsQuestion? = null,
    windowsRead: Boolean = false,
    windows: OrigamiWindowsRelease? = null,
    onWindows: (OrigamiWindowsRelease) -> Unit = {},
) {
    var localIdentityDraft by rememberSaveable { mutableStateOf(AndroidIdentityDraft()) }
    var localMemoryPerNodeMib by rememberSaveable { mutableStateOf<UInt?>(null) }
    var advanced by rememberSaveable { mutableStateOf(false) }
    val currentIdentity = identityDraft ?: localIdentityDraft
    val currentMemoryPerNodeMib = if (onMemoryPerNode != null) memoryPerNodeMib else memoryPerNodeMib ?: localMemoryPerNodeMib
    val selectedDiskChoice = diskChoice ?: if (useReady) OrigamiDiskChoice.READY else OrigamiDiskChoice.IMAGE
    val selectedDiskProblem = diskProblem.takeIf { selectedDiskChoice == OrigamiDiskChoice.IMAGE }
    val identityProblem = identityPreview?.problem
    val identityReady = onPreviewIdentity == null || identityPreview?.problem == null && identityPreview != null
    fun changeIdentity(next: AndroidIdentityDraft) {
        if (identityDraft == null) localIdentityDraft = next
        onIdentityDraftChange?.invoke(next)
    }
    fun selectOffering(next: OrigamiOffering) {
        val previous = selected
        if (previous == null || previous.id != next.id || previous.engine != next.engine) {
            changeIdentity(AndroidIdentityDraft())
            if (onMemoryPerNode == null) localMemoryPerNodeMib = null
            onMemoryPerNode?.invoke(null)
        }
        onSelect(next)
    }
    fun changeMemoryPerNode(next: UInt?) {
        if (onMemoryPerNode == null) localMemoryPerNodeMib = next
        onMemoryPerNode?.invoke(next)
    }
    LaunchedEffect(selected, currentIdentity) {
        if (selected != null) onPreviewIdentity?.invoke(currentIdentity)
    }
    val resolver = LocalContext.current.contentResolver
    val promResult by produceState<Pair<Uri, String?>?>(initialValue = null, prom) {
        value = prom?.let { uri -> uri to documentDisplayName(resolver, uri) }
    }
    val diskResult by produceState<Pair<Uri, String?>?>(initialValue = null, disk) {
        value = disk?.let { uri -> uri to documentDisplayName(resolver, uri) }
    }
    val promName = promResult?.takeIf { it.first == prom }?.second
    val diskName = diskResult?.takeIf { it.first == disk }?.second
    val hasLocalDisk = hasSetupDiskImage(disk, externalDiskName, diskProblem,
        selectedDiskChoice == OrigamiDiskChoice.IMAGE)
    val validOffering = selected != null && offerings.any { it.id == selected.id && it.engine == selected.engine }
    val selectedOffering = selected
    val memoryChoices = selectedOffering?.memoryChoices.orEmpty()
    val selectedMemory = currentMemoryPerNodeMib ?: selected?.memoryDefaultMib
    val memoryAllowed = memoryChoices.isEmpty() || selectedMemory != null &&
        memoryChoices.firstOrNull { it.mib == selectedMemory }?.allowed == true
    val offlineNotice = if (chooser?.offline == true) origamiUiString(
        if (selected != null && ready?.disks.isNullOrEmpty() && !chooser.firmwareOffline &&
            readyDiskKeys?.contains(selected.setupKey()) == true && selected.firmware != OrigamiFirmwareSource.BUNDLED)
            OrigamiUiString.CONNECT_TO_DOWNLOAD_THE_FIRMWARE else OrigamiUiString.CONNECT_TO_REFRESH_READY_MADE_DISKS
    ) else null
    var diskExpanded by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(selected?.setupKey(), readyDiskKeys) {
        if (selected != null && readyDiskKeys?.contains(selected.setupKey()) == false) diskExpanded = true
    }
    val needsProm = selectedDiskChoice != OrigamiDiskChoice.INSTALL &&
        selected?.needsLocalProm() == true
    val readyUnavailable = chooser != null && ready?.disks.isNullOrEmpty() &&
        (readyCatalogueError != null || chooser.offline)
    val readyAvailable = !ready?.disks.isNullOrEmpty() || readyUnavailable
    val offeredDisks = if (chooser == null) origamiDiskOptions(readyAvailable) else selected.setupDiskOptions(readyAvailable)
    val diskReady = when (selectedDiskChoice) {
        OrigamiDiskChoice.READY -> ready?.loading == false && ready.selected != null
        OrigamiDiskChoice.IMAGE -> (disk != null || !externalDiskName.isNullOrBlank()) && diskProblem == null &&
            (windowsQuestion?.ask != true || windowsRead && windows != null)
        OrigamiDiskChoice.NO_DISK -> onDiskChoice != null && offeredDisks.any { it.choice == OrigamiDiskChoice.NO_DISK }
        OrigamiDiskChoice.INSTALL, OrigamiDiskChoice.EMPTY -> false
    }
    val offeringProblem = selected?.let(::androidSetupProblem)
    val diskImageNote = selected?.takeUnless { chooser?.offline == true }
        ?.let { setupDiskImageNote(it, readyDiskKeys, hasLocalDisk) }
    val canCreate = offeringProblem == null && diskImageNote == null && identityReady && nameProblem == null &&
        !nameValidationPending && memoryAllowed && !loading &&
        catalogueError == null && selectedDiskProblem == null && firmwareProblem == null &&
        setupCanCreate(validOffering, name, !needsProm || prom != null, diskReady, busy)
    fun chooseDisk(choice: OrigamiDiskChoice) {
        if (onDiskChoice != null) onDiskChoice(choice)
        else onDiskMode(choice == OrigamiDiskChoice.READY)
    }
    val create = {
        when {
            onCreateWithOptions != null -> onCreateWithOptions.invoke(currentIdentity, selectedMemory)
            onCreateWithIdentity != null -> onCreateWithIdentity.invoke(currentIdentity)
            else -> onCreate()
        }
    }
    val memoryField: @Composable () -> Unit = {
        if (memoryChoices.isNotEmpty()) {
            val selectedMemoryProblem = memoryChoices
                .firstOrNull { it.mib == selectedMemory }
                ?.takeUnless { it.allowed }
                ?.problem
            SetupPicker(
                settingText(OrigamiUiString.MEMORY_PER_NODE),
                selectedMemory?.let { origamiMib(it) }.orEmpty(),
                memoryChoices.map { memory ->
                    SettingOption(memory.mib, origamiMib(memory.mib), memory.allowed, memory.problem)
                },
                enabled = memoryChoices.size > 1,
                isError = selectedMemoryProblem != null,
                onSelect = ::changeMemoryPerNode,
            )
            selectedMemoryProblem?.let {
                Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall,
                    modifier = Modifier.testTag("setup-memory-error"))
            }
        }
    }
    val browsing = chooser?.browsing == true && !busy
    BackHandler(browsing) { chooser?.onBack?.invoke() }
    val formFocus = remember { FocusRequester() }
    LaunchedEffect(browsing, busy) {
        if (chooser != null && !browsing && !busy) formFocus.requestFocus()
    }
    val keyboard = if (chooser == null || browsing || busy) Modifier else Modifier
        .focusRequester(formFocus)
        .onKeyEvent { event ->
            val key = event.nativeKeyEvent
            val code = key.unicodeChar
            if (key.action == android.view.KeyEvent.ACTION_DOWN && !key.isCtrlPressed &&
                !key.isAltPressed && !key.isMetaPressed && code > 0 &&
                (Character.isLetterOrDigit(code) || code == '-'.code)) {
                chooser.onBrowse(String(Character.toChars(code)))
                true
            } else false
        }.focusable()
    BoxWithConstraints(Modifier.fillMaxSize().then(keyboard), contentAlignment = Alignment.Center) {
        val dialog = maxWidth >= 600.dp
        val split = chooser != null && maxWidth >= 720.dp
        val bottomCreate = chooser != null && !dialog && !browsing && !busy
        Surface(
            modifier = Modifier.widthIn(max = if (split) 820.dp else if (dialog) 560.dp else maxWidth).fillMaxWidth().fillMaxHeight(if (dialog) 0.9f else 1f),
            shape = if (dialog) MaterialTheme.shapes.extraLarge else MaterialTheme.shapes.extraSmall,
            color = if (dialog) MaterialTheme.colorScheme.surfaceContainerHigh else MaterialTheme.colorScheme.surface,
        ) {
            Column(Modifier.fillMaxSize()) {
                OrigamiTopBar(
                    title = origamiUiString(if (browsing) OrigamiUiString.ALL_MACHINES else OrigamiUiString.NEW_MACHINE),
                    navigation = if (busy) null else if (browsing) TopBarNavigation.BACK else TopBarNavigation.CANCEL,
                    onNavigate = if (browsing && chooser != null) chooser.onBack else onCancel,
                    windowInsets = if (dialog) WindowInsets(0) else TopAppBarDefaults.windowInsets,
                    colors = TopAppBarDefaults.topAppBarColors(containerColor = Color.Transparent),
                    actions = {
                        if (!busy && !browsing && !bottomCreate) TextButton(onClick = create, enabled = canCreate,
                            modifier = Modifier.padding(end = 8.dp).testTag("setup-create")) {
                            Text(origamiUiString(OrigamiUiString.CREATE))
                        }
                    },
                )
                if (browsing && chooser != null) {
                    if (loading) LinearProgressIndicator(Modifier.fillMaxWidth())
                    if (catalogueError != null) {
                        Text(catalogueError, Modifier.padding(horizontal = 16.dp), color = MaterialTheme.colorScheme.error)
                        TextButton(onClick = onRetry) { Text(origamiUiString(OrigamiUiString.CHECK_AGAIN)) }
                    }
                    (readyCatalogueError ?: offlineNotice)?.let { notice ->
                        Text(notice, Modifier.padding(horizontal = 16.dp))
                        TextButton(onClick = onReadyRetry, enabled = !readyCatalogueLoading) {
                            Text(origamiUiString(OrigamiUiString.CHECK_AGAIN))
                        }
                    }
                    BrowseSetupMachines(chooser, offerings, readyDiskKeys, hasLocalDisk, selected, Modifier.weight(1f))
                } else if (busy) {
                    Column(Modifier.fillMaxWidth().weight(1f).padding(24.dp), verticalArrangement = Arrangement.Center,
                        horizontalAlignment = Alignment.CenterHorizontally) {
                        Text(origamiTransferLabel(OrigamiTransferLabel.CREATING_MACHINE), style = MaterialTheme.typography.titleLarge,
                            textAlign = TextAlign.Center)
                        Spacer(Modifier.height(24.dp))
                        if (progress == null) LinearProgressIndicator(Modifier.widthIn(max = 360.dp).fillMaxWidth())
                        else LinearProgressIndicator(progress = { progress.coerceIn(0f, 1f) }, modifier = Modifier.widthIn(max = 360.dp).fillMaxWidth())
                        if (message != null) Text(message, modifier = Modifier.padding(top = 16.dp).testTag("setup-progress"),
                            style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
                            textAlign = TextAlign.Center)
                        Spacer(Modifier.height(24.dp))
                        OutlinedButton(onClick = onCancel) { Text(origamiUiString(OrigamiUiString.CANCEL)) }
                    }
                } else {
                    SetupFormLayout(Modifier.weight(1f), split, chooser, selected) {
                        if (message != null) {
                            Surface(color = MaterialTheme.colorScheme.errorContainer, contentColor = MaterialTheme.colorScheme.onErrorContainer,
                                shape = MaterialTheme.shapes.medium, modifier = Modifier.fillMaxWidth()) {
                                Column(Modifier.padding(16.dp)) {
                                    Text(message, modifier = Modifier.testTag("setup-error"))
                                    retryCreation?.let { retry ->
                                        TextButton(onClick = retry, modifier = Modifier.align(Alignment.End)) {
                                            Text(origamiUiString(OrigamiUiString.START_AGAIN))
                                        }
                                    }
                                }
                            }
                        }
                        if (chooser == null) SetupSection(origamiUiString(OrigamiUiString.MACHINE))
                        else selected?.let {
                            if (split) MachineArtwork(it.product, it.topology, hero = true,
                                modifier = Modifier.fillMaxWidth().height(90.dp))
                            it.screenNote?.let { note -> Text(note, color = MaterialTheme.colorScheme.onSurfaceVariant) }
                        }
                        val models = offerings.filter { selected == null || it.engine == selected.engine }
                        if (loading) {
                            Text(origamiLibraryLabel(OrigamiLibraryLabel.LOADING_MACHINES), color = MaterialTheme.colorScheme.onSurfaceVariant)
                            LinearProgressIndicator(Modifier.fillMaxWidth())
                        } else if (catalogueError != null) {
                            Text(catalogueError, color = MaterialTheme.colorScheme.error)
                            TextButton(onClick = onRetry) { Text(origamiUiString(OrigamiUiString.CHECK_AGAIN)) }
                        } else if (models.isEmpty()) {
                            Text(origamiAndroidError(OrigamiAndroidError.NO_SUPPORTED_MACHINES_ARE_AVAILABLE))
                        } else {
                            if (chooser == null) OfferingPicker(selected, models, readyDiskKeys, hasLocalDisk, ::selectOffering)
                            if (selected != null && validOffering) ModelLine(selected, offerings, readyDiskKeys, ::selectOffering)
                            offeringProblem?.let {
                                Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                            }
                            if (offeringProblem == null) diskImageNote?.let {
                                Text(it, style = MaterialTheme.typography.bodySmall)
                            }
                            if (memoryChoices.isEmpty()) {
                                selected?.let { Text(origamiMib(it.memoryDefaultMib), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
                            }
                        }
                        if (selected != null) {
                            origamiNewMachineNetworkNotice(OrigamiPlatform.ANDROID, selected.product)?.let {
                                Text(it, style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        }
                        if (chooser == null) memoryField()
                        OutlinedTextField(value = name, onValueChange = {
                            onName(it)
                            onValidateName?.invoke(it)
                        }, label = { Text(origamiUiString(OrigamiUiString.NAME)) }, singleLine = true, isError = nameProblem != null,
                            modifier = Modifier.fillMaxWidth().testTag("setup-name"))
                        nameProblem?.let {
                            Text(it, Modifier.padding(start = 16.dp).testTag("setup-name-error"),
                                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                        }
                        SetupSection(origamiUiString(OrigamiUiString.DISK))
                        selectedDiskProblem?.let { Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.testTag("setup-disk-error")) }
                        if (ready?.loading == true || readyCatalogueLoading) {
                            Text(origamiUiString(OrigamiUiString.CHECKING_READY_MADE_DISKS), color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        val readyProblem = readyCatalogueError ?: ready?.error
                        (readyProblem ?: offlineNotice)?.let { notice ->
                            Text(notice, color = if (readyProblem != null) MaterialTheme.colorScheme.error
                                else MaterialTheme.colorScheme.onSurfaceVariant)
                            TextButton(onClick = onReadyRetry, enabled = !readyCatalogueLoading) {
                                Text(origamiUiString(OrigamiUiString.CHECK_AGAIN))
                            }
                        }
                        val expandedDisk = chooser == null || diskExpanded || selectedDiskChoice != OrigamiDiskChoice.READY
                        if (!expandedDisk) {
                            OrigamiListItem(
                                headlineContent = {
                                    Text(offeredDisks.firstOrNull { it.choice == OrigamiDiskChoice.READY }?.title
                                        ?: origamiUiString(OrigamiUiString.READY_MADE_DISK))
                                },
                                supportingContent = { ready?.selected?.let { Text(it.label) } },
                                trailingContent = { TextButton(onClick = { diskExpanded = true }) {
                                    Text(origamiUiString(OrigamiUiString.CHANGE))
                                } },
                            )
                        } else {
                            val options = offeredDisks.filter {
                                it.choice == OrigamiDiskChoice.READY || it.choice == OrigamiDiskChoice.IMAGE ||
                                    (it.choice == OrigamiDiskChoice.NO_DISK && onDiskChoice != null)
                            }
                            Card(Modifier.fillMaxWidth().selectableGroup(),
                                colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow)) {
                                options.forEach { option ->
                                    val enabled = option.choice != OrigamiDiskChoice.READY || !readyUnavailable
                                    val chosen = enabled && option.choice == selectedDiskChoice
                                    OrigamiListItem(
                                        modifier = Modifier.selectable(selected = chosen, enabled = enabled, role = Role.RadioButton,
                                            onClick = { chooseDisk(option.choice) }),
                                        leadingContent = { RadioButton(selected = chosen, onClick = null, enabled = enabled) },
                                        headlineContent = { Text(option.title) },
                                        supportingContent = if (enabled) ({ Text(option.caption) }) else null,
                                    )
                                }
                            }
                            if (selectedDiskChoice == OrigamiDiskChoice.READY) {
                                if (ready != null && ready.disks.isNotEmpty()) {
                                    ReadyDiskPicker(ready.selected, ready.disks, onReadyDisk)
                                }
                            }
                            if (selectedDiskChoice == OrigamiDiskChoice.IMAGE) {
                                val selectedImageName = externalDiskName?.takeIf { it.isNotBlank() }
                                    ?: disk?.let { setupMediaName(diskName, disk.lastPathSegment, origamiTransferLabel(OrigamiTransferLabel.DISK_SELECTED)) }
                                FileChoice(selectedImageName, R.drawable.ic_hard_drive,
                                    origamiTransferLabel(if (disk == null && externalDiskName == null) OrigamiTransferLabel.CHOOSE_DISK else OrigamiTransferLabel.CHANGE_DISK),
                                    onDisk)
                                Text(origamiTransferLabel(OrigamiTransferLabel.THE_ORIGINAL_FILES_STAY_UNCHANGED), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                if (windowsRead && windowsQuestion != null) WindowsChoice(windowsQuestion, windows, !busy, onChoose = onWindows)
                            }
                        }
                        if (selectedDiskChoice == OrigamiDiskChoice.READY) {
                            ready?.selected?.spaceRequired?.takeIf { it.isNotEmpty() }?.let {
                                Text(it, style = MaterialTheme.typography.bodyMedium,
                                    modifier = Modifier.testTag("setup-disk-space"))
                            }
                            ready?.selected?.loginHint?.let {
                                Text(it, style = MaterialTheme.typography.bodyMedium,
                                    modifier = Modifier.testTag("setup-disk-login-hint"))
                            }
                        }
                        if (needsProm || firmwareProblem != null) {
                            SetupSection(origamiTransferLabel(OrigamiTransferLabel.FIRMWARE))
                            if (needsProm) FileChoice(
                                prom?.let { setupMediaName(promName, prom.lastPathSegment, origamiTransferLabel(OrigamiTransferLabel.ROM_SELECTED)) },
                                R.drawable.ic_memory,
                                origamiTransferLabel(if (prom == null) OrigamiTransferLabel.CHOOSE_ROM else OrigamiTransferLabel.CHANGE_ROM),
                                onProm,
                            )
                            firmwareProblem?.let {
                                Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.testTag("setup-firmware-error"))
                            }
                        }
                        TextButton(onClick = { advanced = !advanced }, modifier = Modifier.testTag("setup-advanced")) {
                            Text(settingText(OrigamiUiString.ADVANCED))
                            Spacer(Modifier.width(ButtonDefaults.IconSpacing))
                            Icon(rememberVectorPainter(if (advanced) Icons.Filled.KeyboardArrowUp else Icons.Filled.KeyboardArrowDown), null,
                                Modifier.size(ButtonDefaults.IconSize))
                        }
                        if (advanced) {
                            if (chooser != null) memoryField()
                            if (chooser != null && selected != null) {
                                val model = offerings.filter { it.product == selected.product }
                                if (model.size > 1) OfferingPicker(selected, model, readyDiskKeys, hasLocalDisk, ::selectOffering)
                            }
                            SettingChoice(
                                settingText(OrigamiUiString.MACHINE_ID),
                                if (currentIdentity.mode == AndroidIdentityMode.AUTOMATIC) origamiSettingsLabel(OrigamiSettingsLabel.DEFAULT) else settingText(OrigamiUiString.CUSTOM),
                                listOf(
                                    SettingOption(AndroidIdentityMode.AUTOMATIC, origamiSettingsLabel(OrigamiSettingsLabel.DEFAULT)),
                                    SettingOption(AndroidIdentityMode.MANUAL, settingText(OrigamiUiString.CUSTOM)),
                                ), true,
                            ) { mode ->
                                changeIdentity(currentIdentity.copy(mode = mode, id = if (mode == AndroidIdentityMode.AUTOMATIC) "" else currentIdentity.id))
                            }
                            if (currentIdentity.mode == AndroidIdentityMode.MANUAL) {
                                OutlinedTextField(
                                    currentIdentity.id,
                                    { changeIdentity(currentIdentity.copy(id = it)) },
                                    label = { Text(settingText(OrigamiUiString.MACHINE_ID_RANGE)) },
                                    singleLine = true,
                                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                                    modifier = Modifier.fillMaxWidth().testTag("setup-machine-id"),
                                )
                                identityCaption?.let { Text(it, color = MaterialTheme.colorScheme.onSurfaceVariant) }
                                if (identityPreview?.problemField == OrigamiIdentityField.ID) IdentityProblem(identityProblem)
                            } else {
                                identityPreview?.let { preview ->
                                    SettingValue(settingText(OrigamiUiString.MACHINE_ID), preview.emuId.toString())
                                    if (preview.mac.isNotBlank()) SettingValue(settingText(OrigamiUiString.ETHERNET_ADDRESS), preview.mac)
                                }
                                identityCaption?.let { Text(it, color = MaterialTheme.colorScheme.onSurfaceVariant) }
                                if (identityPreview?.problemField == OrigamiIdentityField.ID) IdentityProblem(identityProblem)
                            }
                            if (currentIdentity.mode == AndroidIdentityMode.MANUAL) {
                                SettingChoice(
                                    settingText(OrigamiUiString.ETHERNET_ADDRESS),
                                    if (currentIdentity.addressMode == AndroidAddressMode.FROM_ID) settingText(OrigamiUiString.FROM_THE_MACHINE_ID) else settingText(OrigamiUiString.CUSTOM),
                                    listOf(
                                        SettingOption(AndroidAddressMode.FROM_ID, settingText(OrigamiUiString.FROM_THE_MACHINE_ID)),
                                        SettingOption(AndroidAddressMode.CUSTOM, settingText(OrigamiUiString.CUSTOM)),
                                    ), true,
                                ) { mode -> changeIdentity(currentIdentity.copy(addressMode = mode, address = if (mode == AndroidAddressMode.FROM_ID) "" else currentIdentity.address)) }
                                if (currentIdentity.addressMode == AndroidAddressMode.CUSTOM) {
                                    OutlinedTextField(
                                        currentIdentity.address,
                                        { changeIdentity(currentIdentity.copy(address = it)) },
                                        label = { Text(settingText(OrigamiUiString.ETHERNET_ADDRESS)) },
                                        singleLine = true,
                                        modifier = Modifier.fillMaxWidth().testTag("setup-ethernet-address"),
                                    )
                                    if (identityPreview?.problemField == OrigamiIdentityField.ADDRESS) IdentityProblem(identityProblem)
                                } else {
                                    identityPreview?.takeIf { it.mac.isNotBlank() }?.let {
                                        SettingValue(settingText(OrigamiUiString.ETHERNET_ADDRESS), it.mac)
                                    }
                                    if (identityPreview?.problemField == OrigamiIdentityField.ADDRESS) IdentityProblem(identityProblem)
                                }
                            }
                            if (identityPreview?.problemField == null) IdentityProblem(identityProblem)
                        }
                        Spacer(Modifier.height(24.dp))
                    }
                    if (bottomCreate) Button(onClick = create, enabled = canCreate,
                        modifier = Modifier.fillMaxWidth().navigationBarsPadding()
                            .padding(horizontal = 24.dp, vertical = 8.dp).testTag("setup-create")) {
                        Text(origamiUiString(OrigamiUiString.CREATE))
                    }
                }
            }
        }
    }
}

@Composable
private fun SetupFormLayout(
    modifier: Modifier, split: Boolean, chooser: AndroidChooser?, selected: OrigamiOffering?,
    fields: @Composable ColumnScope.() -> Unit,
) {
    Row(modifier) {
        if (split && chooser != null) {
            Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(20.dp)) {
                SetupCatalogueButton(chooser, selected)
            }
        }
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = 24.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)) {
            if (!split && chooser != null) SetupCatalogueButton(chooser, selected)
            fields()
        }
    }
}

@Composable
private fun IdentityProblem(problem: String?) {
    problem?.let {
        Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.testTag("setup-identity-error"))
    }
}

@Composable
private fun SetupSection(text: String) {
    Text(text, Modifier.padding(top = 8.dp).semantics { heading() }, style = MaterialTheme.typography.titleSmall,
        color = MaterialTheme.colorScheme.primary)
}

/** A chosen file, or none yet, with the button that picks it. */
@Composable
private fun FileChoice(name: String?, @DrawableRes icon: Int, buttonLabel: String, onChoose: () -> Unit) {
    if (name == null) {
        // Nothing chosen yet: only the way to choose, not an empty slot.
        FilledTonalButton(onClick = onChoose, contentPadding = ButtonDefaults.ButtonWithIconContentPadding) {
            ButtonIcon(icon)
            Text(buttonLabel)
        }
        return
    }
    OutlinedCard(Modifier.fillMaxWidth()) {
        Row(Modifier.padding(start = 16.dp, end = 8.dp, top = 8.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(painterResource(icon), null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
            Text(name, Modifier.weight(1f).padding(horizontal = 16.dp), maxLines = 2, overflow = TextOverflow.Ellipsis,
                style = MaterialTheme.typography.bodyLarge)
            FilledTonalButton(onClick = onChoose) { Text(buttonLabel) }
        }
    }
}

/** An M3 exposed dropdown: a read-only field that opens its options. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun <T> SetupPicker(
    label: String?,
    value: String,
    options: List<SettingOption<T>>,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    isError: Boolean = false,
    limitedOptions: List<SettingOption<T>> = emptyList(),
    onSelect: (T) -> Unit,
) {
    var expanded by remember { mutableStateOf(false) }
    ExposedDropdownMenuBox(expanded = expanded && enabled, onExpandedChange = { if (enabled) expanded = it }) {
        OutlinedTextField(
            value = value, onValueChange = {}, readOnly = true, enabled = enabled, isError = isError,
            label = label?.let { { Text(it) } }, singleLine = true,
            trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(expanded = expanded) },
            modifier = modifier.fillMaxWidth().menuAnchor(MenuAnchorType.PrimaryNotEditable, enabled),
        )
        ExposedDropdownMenu(expanded = expanded && enabled, onDismissRequest = { expanded = false }) {
            (options + limitedOptions).forEachIndexed { index, option ->
                if (index == options.size) {
                    Text(origamiUiString(OrigamiUiString.UNAVAILABLE_FOR_SETUP),
                        Modifier.padding(horizontal = 12.dp, vertical = 8.dp).semantics { heading() },
                        style = MaterialTheme.typography.labelLarge)
                }
                DropdownMenuItem(
                    enabled = option.enabled,
                    text = {
                        Column(Modifier.padding(vertical = 4.dp)) {
                            Text(option.label)
                            option.detail?.let {
                                Text(it, style = MaterialTheme.typography.bodySmall,
                                    color = if (option.enabled) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.error)
                            }
                        }
                    },
                    onClick = { expanded = false; onSelect(option.value) },
                    contentPadding = ExposedDropdownMenuDefaults.ItemContentPadding,
                )
            }
        }
    }
}

/** The closed line under the chosen model, which opens to its Processor, CPUs and Engine. */
@Composable
private fun ModelLine(
    selected: OrigamiOffering,
    offerings: List<OrigamiOffering>,
    readyDiskKeys: Set<String>?,
    onSelect: (OrigamiOffering) -> Unit,
) {
    var open by rememberSaveable(selected.product) { mutableStateOf(false) }
    val model = offerings.filter { it.product == selected.product }
    val ready = readyDiskKeys.orEmpty().toList()
    fun choose(wanted: OrigamiModelWanted) = origamiModelChoice(model, selected.product, wanted, ready)
    val choice = remember(model, selected) {
        choose(OrigamiModelWanted(selected.processor, selected.cpus, selected.engine, selected.id))
    } ?: return
    fun change(processor: String = selected.processor, cpus: UInt = selected.cpus, engine: String = selected.engine) {
        // With the ID, a node-board layout from the Model menu survives an engine change.
        choose(OrigamiModelWanted(processor, cpus, engine, selected.id))?.let { onSelect(model[it.offering.toInt()]) }
    }
    TextButton(onClick = { open = !open }, modifier = Modifier.testTag("setup-model-line").semantics {
        liveRegion = LiveRegionMode.Polite
        if (open) collapse { open = false; true } else expand { open = true; true }
    }) {
        Text(choice.line, Modifier.weight(1f, fill = false).clearAndSetSemantics { contentDescription = choice.spoken })
        Spacer(Modifier.width(ButtonDefaults.IconSpacing))
        Icon(rememberVectorPainter(if (open) Icons.Filled.KeyboardArrowUp else Icons.Filled.KeyboardArrowDown), null,
            Modifier.size(ButtonDefaults.IconSize))
    }
    if (!open) return
    ModelValue(origamiUiString(OrigamiUiString.PROCESSOR), selected.processor,
        choice.processors.map { SettingOption(it, it) }, "setup-processor") { change(processor = it) }
    ModelValue(origamiUiString(OrigamiUiString.CPUS), selected.cpus.toString(),
        choice.cpus.map { SettingOption(it.cpus, it.cpus.toString(), it.problem == null, it.problem) },
        "setup-cpus") { change(cpus = it) }
    ModelValue(origamiUiString(OrigamiUiString.ENGINE), origamiEngineName(selected.engine),
        choice.engines.map { SettingOption(it, origamiEngineName(it)) }, "setup-engine") { change(engine = it) }
}

/** A menu, or plain text with no focus stop where there is only one value. */
@Composable
private fun <T> ModelValue(label: String, value: String, options: List<SettingOption<T>>, tag: String, onSelect: (T) -> Unit) {
    if (options.size > 1) SetupPicker(label, value, options, Modifier.testTag(tag), onSelect = onSelect)
    else OrigamiListItem(
        headlineContent = { Text(label) },
        supportingContent = { Text(value) },
        modifier = Modifier.testTag(tag).semantics(mergeDescendants = true) {},
    )
}

@Composable
private fun OfferingPicker(
    selected: OrigamiOffering?,
    offerings: List<OrigamiOffering>,
    readyDiskKeys: Set<String>?,
    hasLocalDisk: Boolean,
    onSelect: (OrigamiOffering) -> Unit,
) {
    val options = offerings.map { offering ->
        val problem = androidSetupProblem(offering)
        val model = origamiModelWithMemory(offering.label, offering.memoryDefaultMib)
        val label = if (offerings.any { it.engine != offering.engine && it.label == offering.label }) {
            "$model, " + origamiEngineName(offering.engine)
        } else model
        SettingOption(offering, label, problem == null, problem ?: setupDiskImageNote(offering, readyDiskKeys, hasLocalDisk))
    }
    val (available, limited) = options.partition { it.enabled }
    SetupPicker(
        origamiUiString(OrigamiUiString.MODEL), selected?.label.orEmpty(),
        available, Modifier.testTag("setup-model"), limitedOptions = limited, onSelect = onSelect,
    )
}

@Composable
private fun ReadyDiskPicker(selected: OrigamiReadyDisk?, disks: List<OrigamiReadyDisk>, onSelect: (String) -> Unit) {
    // The Disk section heading already names this field.
    SetupPicker(
        null, selected?.label.orEmpty(),
        disks.map { SettingOption(it.name, it.label) },
        Modifier.testTag("setup-ready-disk"),
        onSelect = onSelect,
    )
}
