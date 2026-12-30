package fans.irix.origami

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import uniffi.origami_ffi.OrigamiModelWanted
import uniffi.origami_ffi.OrigamiOffering
import uniffi.origami_ffi.OrigamiUiString
import uniffi.origami_ffi.origamiModelChoice
import uniffi.origami_ffi.origamiUiString

internal fun OrigamiOffering.setupKey(): String = "$engine:$id"

internal data class AndroidChooser(
    val browsing: Boolean,
    val query: String,
    val onSearch: (String) -> Unit,
    val onBrowse: (String) -> Unit,
    val onBack: () -> Unit,
    val onChoose: (OrigamiOffering) -> Unit,
    val offline: Boolean,
    val firmwareOffline: Boolean,
    val offlineReadyKeys: Set<String> = emptySet(),
)

internal data class AndroidBrowseRow(val offering: OrigamiOffering, val problem: String?, val note: String? = null)

internal fun androidBrowseRows(
    offerings: List<OrigamiOffering>, query: String, onlyReady: Boolean,
    readyKeys: Set<String>?, selected: OrigamiOffering? = null, note: (OrigamiOffering) -> String? = { null },
    problem: (OrigamiOffering) -> String?,
): List<AndroidBrowseRow> {
    val terms = query.trim().split(Regex("""\s+""")).filter { it.isNotEmpty() }
    return offerings.groupBy { it.product }.mapNotNull { (product, configurations) ->
        val usable = configurations.filter { !onlyReady || readyKeys?.contains(it.setupKey()) == true }
        val matches = usable.any { offering ->
            terms.all { term ->
                listOf(offering.topologyName, offering.label, offering.searchTerms, offering.family, offering.engine)
                    .any { it.contains(term, ignoreCase = true) }
            }
        }
        if (!matches) return@mapNotNull null
        // Picking the chosen model again keeps its choices, if they still fit in memory.
        usable.firstOrNull { it.setupKey() == selected?.setupKey() && problem(it) == null }
            ?.let { return@mapNotNull AndroidBrowseRow(it, null, note(it)) }
        // Not only the search matches, so a search never changes where a model starts.
        origamiModelChoice(usable, product, OrigamiModelWanted(), readyKeys.orEmpty().toList())?.let {
            val start = usable[it.offering.toInt()]
            AndroidBrowseRow(start, problem(start), note(start))
        }
    }
}

@Composable
internal fun SetupCatalogueButton(chooser: AndroidChooser, selected: OrigamiOffering?) {
    TextButton(onClick = { chooser.onBrowse("") }, modifier = Modifier.testTag("all-machines")) {
        Column {
            Text(selected?.topologyName ?: origamiUiString(OrigamiUiString.CHOOSE_A_MACHINE))
            if (selected == null) {
                Text(origamiUiString(OrigamiUiString.SEARCH_MACHINE_CATALOGUE),
                    style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}

@Composable
internal fun BrowseSetupMachines(
    chooser: AndroidChooser, offerings: List<OrigamiOffering>, readyKeys: Set<String>?,
    hasLocalDisk: Boolean, selected: OrigamiOffering?, modifier: Modifier = Modifier,
) {
    var onlyReady by rememberSaveable { mutableStateOf(false) }
    val rows = androidBrowseRows(offerings, chooser.query, onlyReady, readyKeys, selected, note = { offering ->
        setupDiskImageNote(offering, readyKeys, hasLocalDisk).takeUnless { chooser.offline }
            ?: origamiUiString(OrigamiUiString.CONNECT_TO_DOWNLOAD_THE_DISK).takeIf {
                chooser.offline && !hasLocalDisk && readyKeys?.contains(offering.setupKey()) == true &&
                    offering.setupKey() !in chooser.offlineReadyKeys
            }
    }, problem = ::androidSetupProblem)
    val (available, limited) = rows.partition { it.problem == null }
    val first = available.firstOrNull()
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    fun chooseFirst() { first?.let { chooser.onChoose(it.offering) } }
    LazyColumn(modifier.fillMaxSize().padding(horizontal = 16.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp)) {
        item {
            OutlinedTextField(chooser.query, chooser.onSearch, singleLine = true,
                label = { Text(origamiUiString(OrigamiUiString.SEARCH_MACHINE_CATALOGUE)) },
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                keyboardActions = KeyboardActions(onSearch = { chooseFirst() }),
                modifier = Modifier.fillMaxWidth().focusRequester(focus).testTag("search-machines")
                    .onPreviewKeyEvent { event ->
                        if (event.key == Key.Enter && event.type == KeyEventType.KeyDown) {
                            chooseFirst()
                            true
                        } else false
                    })
        }
        item {
            OrigamiListItem(
                headlineContent = { Text(origamiUiString(OrigamiUiString.ONLY_WITH_A_READY_MADE_DISK)) },
                trailingContent = { Switch(onlyReady, { onlyReady = it }, enabled = readyKeys != null) },
            )
        }
        if (rows.isEmpty()) item {
            Text(origamiUiString(OrigamiUiString.NO_MACHINE_MATCHES_THE_SEARCH))
            TextButton(onClick = { chooser.onSearch(""); onlyReady = false }) {
                Text(origamiUiString(OrigamiUiString.CLEAR_SEARCH))
            }
        }
        if (available.isNotEmpty()) item {
            val key = if (LocalConfiguration.current.smallestScreenWidthDp >= 600)
                OrigamiUiString.ON_THIS_TABLET else OrigamiUiString.ON_THIS_PHONE
            BrowseHeading(origamiUiString(key))
        }
        available.groupBy { it.offering.family }.forEach { (family, models) ->
            if (family.isNotBlank()) item { BrowseHeading(family) }
            items(models, key = { it.offering.product }) { row -> BrowseModel(row, readyKeys, chooser.onChoose) }
        }
        if (limited.isNotEmpty()) {
            item { BrowseHeading(origamiUiString(OrigamiUiString.UNAVAILABLE_FOR_SETUP)) }
            items(limited, key = { it.offering.product }) { row ->
                BrowseModel(row, readyKeys, chooser.onChoose)
            }
        }
    }
}

@Composable
private fun BrowseHeading(title: String) {
    Text(title, Modifier.padding(top = 8.dp).semantics { heading() }, style = MaterialTheme.typography.titleSmall)
}

@Composable
private fun BrowseModel(row: AndroidBrowseRow, readyKeys: Set<String>?, choose: (OrigamiOffering) -> Unit) {
    val offering = row.offering
    OrigamiListItem(
        modifier = Modifier.selectable(false, enabled = row.problem == null, role = Role.Button,
            onClick = { choose(offering) }),
        leadingContent = {
            MachineArtwork(offering.product, offering.topology, hero = false, modifier = Modifier.width(56.dp).height(44.dp))
        },
        headlineContent = { Text(offering.topologyName) },
        supportingContent = {
            Column {
                if (row.problem != null) Text(row.problem, color = MaterialTheme.colorScheme.error)
                else if (row.note != null) Text(row.note, color = MaterialTheme.colorScheme.onSurfaceVariant)
                else if (readyKeys?.contains(offering.setupKey()) == true)
                    Text(origamiUiString(OrigamiUiString.READY_MADE_DISK))
            }
        },
    )
}
