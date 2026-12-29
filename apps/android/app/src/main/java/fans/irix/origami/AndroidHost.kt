package fans.irix.origami

import java.io.File
import uniffi.origami_ffi.OrigamiCore
import uniffi.origami_ffi.OrigamiHostSetup
import uniffi.origami_ffi.OrigamiInstalledEngines
import uniffi.origami_ffi.OrigamiObserver
import uniffi.origami_ffi.OrigamiPlatform

// Sockets must outlive low storage, when Android empties cacheDir even under a running app.
internal fun androidSocketRoot(noBackupFilesDir: File) = File(noBackupFilesDir, "s")

/** Opens the core for this app: Android's profile, with the engine files the APK installed. */
internal fun openAndroidCore(
    libraryRoot: String,
    nativeLibraryDir: String,
    qemuDataDir: String,
    qemuReleaseDigest: String,
    noBackupFilesDir: File,
    observer: OrigamiObserver?,
    mediaCacheDir: String? = null,
): OrigamiCore {
    // Every child the core or a runner starts is started by this service, so it comes up first.
    SpawnService.ensure(androidSocketRoot(noBackupFilesDir))
    // The core puts its sockets in `s` under this folder, as androidSocketRoot does.
    return OrigamiCore.open(
        OrigamiHostSetup(
            OrigamiPlatform.ANDROID, libraryRoot,
            OrigamiInstalledEngines(
                nativeLibraryDir, qemuDataDir, qemuReleaseDigest, noBackupFilesDir.absolutePath, mediaCacheDir),
        ),
        observer,
    )
}
