package fans.irix.origami

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import uniffi.origami_ffi.OrigamiAndroidError
import uniffi.origami_ffi.OrigamiCore
import uniffi.origami_ffi.OrigamiNameDialog
import uniffi.origami_ffi.OrigamiOperation
import uniffi.origami_ffi.OrigamiOperationState
import uniffi.origami_ffi.OrigamiUiString
import uniffi.origami_ffi.origamiUiString

/** The row and overflow menu's Rename and Clone, titled by the core's commands. */
internal class NameActions(
    val rename: String,
    val clone: String,
    val onRename: (String) -> Unit,
    val onClone: (String) -> Unit,
)

internal data class NameRequest(val key: String, val clone: Boolean, val words: OrigamiNameDialog)

/** A finished rename or clone: the machine's key before, and the one to show. */
internal data class NamedMachine(val old: String, val new: String, val cloned: Boolean)

private suspend fun <T> SessionService.LocalBinder.onCore(block: (OrigamiCore) -> T): T =
    suspendCancellableCoroutine { waiting ->
        withCore(onFailure = { waiting.resumeWithException(it) }) { waiting.resume(block(it)) }
    }

private class CloneFailed(message: String) : Exception(message)

private fun text(failure: Exception) = failureText(failure, OrigamiAndroidError.COULD_NOT_LOAD_THE_MACHINE_LIBRARY)

/** The Rename and Clone dialog's state; it outlives the activity, so a copy keeps its Cancel. */
internal class NameMachineViewModel : ViewModel() {
    var request by mutableStateOf<NameRequest?>(null)
        private set
    var name by mutableStateOf("")
        private set
    var problem by mutableStateOf<String?>(null)
        private set
    var busy by mutableStateOf(false)
        private set
    var fraction by mutableStateOf<Float?>(null)
        private set
    /** Whether the dialog's button goes ahead with the typed name. */
    var ready by mutableStateOf(false)
        private set
    var done by mutableStateOf<NamedMachine?>(null)
    /** What a finished clone left out, under its name. */
    var left by mutableStateOf<Pair<String, String>?>(null)
    var error by mutableStateOf<String?>(null)
    private var operation: OrigamiOperation? = null

    fun open(session: SessionService.LocalBinder, key: String, clone: Boolean) {
        if (request != null) return
        viewModelScope.launch {
            try {
                val words = session.onCore { if (clone) it.cloneDialog(key) else it.renameDialog(key) }
                name = words.name
                problem = null
                ready = clone
                busy = false
                request = NameRequest(key, clone, words)
            } catch (failure: Exception) {
                error = text(failure)
            }
        }
    }

    fun type(session: SessionService.LocalBinder, typed: String) {
        val current = request ?: return
        name = typed
        ready = false
        viewModelScope.launch {
            val found = try {
                session.onCore {
                    if (current.clone) it.cloneProblem(typed).let { why -> why to (why == null) }
                    else it.renameProblem(current.key, typed) to it.canRename(current.key, typed)
                }
            } catch (failure: Exception) {
                text(failure) to false
            }
            if (name == typed) {
                problem = found.first
                ready = found.second
            }
        }
    }

    fun confirm(session: SessionService.LocalBinder) {
        val current = request ?: return
        if (busy) return
        busy = true
        val typed = name
        viewModelScope.launch {
            try {
                val made = if (current.clone) {
                    session.onCore { it.cloneMachine(current.key, typed) }.use { copy -> follow(copy) }
                } else {
                    session.onCore { it.renameMachine(current.key, typed) }
                }
                if (made != null) done = NamedMachine(current.key, made, current.clone)
                request = null
            } catch (failure: CloneFailed) {
                problem = failure.message
            } catch (failure: Exception) {
                problem = text(failure)
            } finally {
                busy = false
                fraction = null
                operation = null
            }
        }
    }

    /** The clone's key; null when it was cancelled. */
    private suspend fun follow(copy: OrigamiOperation): String? {
        operation = copy
        while (true) {
            when (val state = withContext(Dispatchers.IO) { copy.state() }) {
                is OrigamiOperationState.Running -> fraction = copy.fraction()
                is OrigamiOperationState.Succeeded -> {
                    copy.notice()?.let { left = name.trim() to it }
                    return copy.resultMachine()
                }
                is OrigamiOperationState.Failed -> throw CloneFailed(state.message)
                is OrigamiOperationState.Cancelled -> return null
            }
            delay(200)
        }
    }

    /** Close the dialog, giving up a copy in progress. */
    fun dismiss() {
        operation?.cancel()
        if (operation == null) request = null
    }
}

@Composable
internal fun LeftOutDialog(name: String, text: String, onDismiss: () -> Unit) = AlertDialog(
    onDismissRequest = onDismiss,
    title = { Text(name) },
    text = { Text(text) },
    confirmButton = { TextButton(onClick = onDismiss) { Text(origamiUiString(OrigamiUiString.OK)) } },
)

@Composable
internal fun NameMachineDialog(
    words: OrigamiNameDialog,
    name: String,
    problem: String?,
    busy: Boolean,
    fraction: Float?,
    confirmEnabled: Boolean,
    onName: (String) -> Unit,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
) = AlertDialog(
    onDismissRequest = { if (!busy) onDismiss() },
    title = { Text(words.title) },
    text = {
        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            OutlinedTextField(
                name, onName, Modifier.testTag("name-entry"), enabled = !busy, singleLine = true,
                label = { Text(origamiUiString(OrigamiUiString.NAME)) },
                isError = problem != null,
                supportingText = problem?.let { { Text(it) } },
            )
            words.note?.let { Text(it) }
            if (busy) {
                fraction?.let { LinearProgressIndicator({ it }, Modifier.fillMaxWidth()) }
                    ?: LinearProgressIndicator(Modifier.fillMaxWidth())
            }
        }
    },
    confirmButton = { TextButton(enabled = confirmEnabled, onClick = onConfirm) { Text(words.confirm) } },
    dismissButton = { TextButton(onClick = onDismiss) { Text(origamiUiString(OrigamiUiString.CANCEL)) } },
)
