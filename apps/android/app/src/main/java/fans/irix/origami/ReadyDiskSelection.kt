package fans.irix.origami

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import uniffi.origami_ffi.OrigamiReadyDisk

/** How Create goes about a ready-made disk. */
internal enum class ReadyStart { CREATE, DOWNLOAD, ASK_FIRST, NO_NETWORK }

internal fun readyStart(onDevice: Boolean, online: Boolean, metered: Boolean) = when {
    onDevice -> ReadyStart.CREATE
    !online -> ReadyStart.NO_NETWORK
    metered -> ReadyStart.ASK_FIRST
    else -> ReadyStart.DOWNLOAD
}

// Offline keeps the chosen disk, so Create never quietly uses another and can resume its download.
internal fun readyDisksListed(listed: List<OrigamiReadyDisk>, online: Boolean, firmwareHere: Boolean, chosen: String?) =
    listed.filter { online || it.name == chosen || it.cached && firmwareHere }

internal class ReadyDiskSelection {
    data class Request(val offering: String, val generation: Long)

    private var generation = 0L
    private var current: Request? = null
    var selectedName: String? = null
        private set
    var disks: List<OrigamiReadyDisk> by mutableStateOf(emptyList())
        private set
    var loading by mutableStateOf(false)
        private set
    var error: String? by mutableStateOf(null)
        private set
    var selected: OrigamiReadyDisk? by mutableStateOf(null)
        private set

    fun load(offering: String, restore: String? = null): Request {
        val request = Request(offering, ++generation)
        current = request
        selectedName = restore
        disks = emptyList()
        selected = null
        error = null
        loading = true
        return request
    }

    fun isCurrent(request: Request) = current == request

    fun complete(request: Request, results: List<OrigamiReadyDisk>) {
        if (current != request) return
        disks = results
        selected = results.find { it.name == selectedName } ?: results.firstOrNull()
        selectedName = selected?.name
        loading = false
    }

    fun fail(request: Request, message: String) {
        if (current != request) return
        disks = emptyList()
        selected = null
        loading = false
        error = message
    }

    fun select(name: String) {
        selected = disks.find { it.name == name }
        selectedName = selected?.name
    }

    fun clear() {
        current = null
        disks = emptyList()
        selected = null
        selectedName = null
        loading = false
        error = null
    }
}
