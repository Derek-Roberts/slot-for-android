package fyi.slot.konkr

import android.app.Activity
import android.content.Context
import android.media.AudioTrack
import android.os.Handler
import android.os.Looper
import android.os.Build
import android.os.SystemClock
import android.os.Vibrator
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import android.content.Intent
import android.content.pm.ActivityInfo
import android.graphics.Color
import android.view.Gravity
import android.widget.FrameLayout
import android.widget.TextView
import android.widget.Toast
import android.net.Uri
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.wifi.WifiManager
import org.json.JSONObject
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger
import android.opengl.GLES20
import android.opengl.GLSurfaceView
import android.view.Choreographer
import android.os.Bundle
import android.util.Log
import android.hardware.input.InputManager
import android.view.InputDevice
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.WindowManager
import javax.microedition.khronos.egl.EGLConfig
import javax.microedition.khronos.opengles.GL10

/** Android owns EGL, lifecycle and physical input; Rust owns Slot rendering. */
open class MainActivity : Activity() {
    // dp/sp follow the screen height so Android screens keep the KONKR's look.
    override fun attachBaseContext(newBase: Context) {
        super.attachBaseContext(newBase)
        SlotUi.panelDensityOverride(newBase)?.let(::applyOverrideConfiguration)
    }

    companion object {
        init { System.loadLibrary("slot_android") }
        internal const val TAG = "Slot"
        /** Back to the front this soon after a copy both ways of the slot.
         *  folder, slot. starts no other. */
        private const val FOLDER_PULL_GAP_MS = 120_000L
        // Same bits as slot_retro::sensors.
        internal const val SENSOR_ACCELEROMETER = 1
        internal const val SENSOR_GYROSCOPE = 2
        internal const val SENSOR_LIGHT = 4
        internal const val FOLDER_REQUEST = 4701
        internal const val BIOS_REQUEST = 4702
        internal const val SAVE_REQUEST = 4703
        internal const val STATE_REQUEST = 4704
        internal const val WALLPAPER_REQUEST = 4706
        internal val WALLPAPER_TARGET_NAME = Regex("[A-Za-z0-9][A-Za-z0-9 -]{0,47}\\.png")
        internal const val LABEL_REQUEST = 4707
        internal const val STUDIO_PICTURE_REQUEST = 4712
        internal const val PREFS = "slot_konkr_library"
        internal const val PREFS_NAME = PREFS
        internal const val ROM_ROOT = "rom_root_uri"
        /** RomM's games reach the shelf in groups this far apart. */
        internal const val SILENT_PUBLISH_MS = 2_500L
        /** Labels handed to the shelf per UI pulse (it draws one a frame). */
        internal const val AUTO_LABELS_PER_PULSE = 32
        internal const val BIOS_ROOT = "bios_root_uri"
        internal const val SAVE_ROOT = "saves_root_uri"
        internal const val SHARE_GBA_SAVES = "share_gba_saves"
        internal const val STATE_ROOT = "states_root_uri"
        internal const val ROM_CACHE_NAME = "rom-library-cache-v1.json"
        internal const val ROM_CACHE_SCHEMA = 1
        internal const val ROM_CACHE_MAX_BYTES = RomLibrary.CACHE_MAX_BYTES
        internal val BUTTONS = setOf(
            KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.KEYCODE_DPAD_RIGHT,
            KeyEvent.KEYCODE_DPAD_UP, KeyEvent.KEYCODE_DPAD_DOWN,
            KeyEvent.KEYCODE_BUTTON_L1, KeyEvent.KEYCODE_BUTTON_R1,
            KeyEvent.KEYCODE_BUTTON_L2, KeyEvent.KEYCODE_BUTTON_R2,
            KeyEvent.KEYCODE_BUTTON_A, KeyEvent.KEYCODE_BUTTON_B,
            KeyEvent.KEYCODE_BUTTON_X, KeyEvent.KEYCODE_BUTTON_Y,
            KeyEvent.KEYCODE_BUTTON_START, KeyEvent.KEYCODE_BUTTON_SELECT,
            KeyEvent.KEYCODE_BUTTON_MODE,
            // Stick clicks: Boktai's sun, like mGBA's R3 / L3.
            KeyEvent.KEYCODE_BUTTON_THUMBL, KeyEvent.KEYCODE_BUTTON_THUMBR
        )
        internal val DPAD_KEYS = setOf(
            KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.KEYCODE_DPAD_RIGHT,
            KeyEvent.KEYCODE_DPAD_UP, KeyEvent.KEYCODE_DPAD_DOWN
        )
    }

    external fun nativeSurfaceCreated(): Boolean
    external fun nativeSurfaceChanged(width: Int, height: Int)
    external fun nativeSetPanelSize(width: Int, height: Int)
    external fun nativeSetDevice(name: String, model: String)
    external fun nativeDrawFrame(vsyncFrameNs: Long)
    // Beta9 optional actual display present timestamp via EGL. Read-only.
    external fun nativeEglPresentationReset()
    external fun nativeEglPresentationTick(pressedNs: Long)
    external fun nativeEglPresentationReport(): String
    external fun nativeKey(code: Int, pressed: Boolean)
    external fun nativeTouch(action: Int, x: Float, y: Float, timeMs: Long)
    external fun nativeTwoFingers(gesture: Int)
    external fun nativeAdoptManualStates()
    external fun nativeUpdateProgress(percent: Int)
    external fun nativeSetSlotFolder(place: Int)
    /** Library's slot. folder row while the first copy runs: 0-100, -1 done. */
    external fun nativeSetSlotFolderCopy(percent: Int)
    external fun nativeLooksArrived()
    external fun nativeSetTaskPill(spec: String)
    external fun nativeSetHasTouchscreen(has: Boolean)
    /** Wi-Fi and Bluetooth's width on the status line, in canvas pixels. */
    external fun nativeSetStatusIconsWidth(width: Int)
    external fun nativeLaunchAsked(ms: Long)
    external fun nativeFrameWatchFlush()
    external fun nativeJournal(): String
    external fun nativeReloadAll()
    /** Only labels, favourites, recents or collections came from the slot.
     *  folder: the shelves take them in place, no rebuild (beta19). */
    external fun nativeRefreshShelf(labels: Boolean)
    external fun nativeSetRommSync(state: Int)
    external fun nativeSetRaPage(json: String)
    /** The RetroAchievements popup, drawn by slot. in the frame (beta16). */
    external fun nativeRaPopup(json: String)
    external fun nativeRaPopupAck(id: Long)
    external fun nativeRaPopupDismissLaunch()
    external fun nativeSetRaIndicatorPrefs(progress: Boolean, challenges: Boolean)
    external fun nativeSetRommStates(state: Int)
    external fun nativeSetRomsMissing(missing: Boolean)
    external fun nativeExternalClose()
    external fun nativeExternalBegin()
    /** A key of a controller: Settings > Controls picks its port and button. */
    external fun nativePadKey(device: Int, code: Int, pressed: Boolean, stick: Boolean)
    /** Normalized analog thumbstick axes (-1..1, left/up negative). */
    external fun nativePadSticks(device: Int, lx: Float, ly: Float, rx: Float, ry: Float)
    /** Every controller connected now, as [{"id","name","fp"}]. */
    external fun nativeControllers(json: String)
    external fun nativeResetInput()
    external fun nativeExternalReturn()
    /** The Android game handed over came back (MainAndroidGames). */
    external fun nativeAndroidReturn()
    /** The Android game's last picture, before nativeAndroidReturn. */
    external fun nativeAndroidPicture(rgba: ByteArray, width: Int, height: Int)
    // APPS, slot.'s own page (AppsCatalog).
    external fun nativeAppsList(json: String)
    external fun nativeAppIcon(packageName: String, stamp: Long, rgba: ByteArray, width: Int, height: Int)
    external fun nativeAppIconStamp(packageName: String): Long
    external fun nativeAppsCommand(): String?
    /** The Android game handed over starts afresh; read once. */
    external fun nativeAndroidFresh(): Boolean
    /** The installed Android games, apart from the ROM folder's (library.rs). */
    external fun nativeSetAndroidGames(json: String): Int
    /** Settings > Systems > Android's options (AndroidGames.AUTO...). */
    external fun nativeAndroidOptions(): Int
    external fun nativeSetAndroidStatus(mode: Boolean, home: Boolean, homeName: String)
    /** Android's version, for Settings > Systems > Android's rows. */
    external fun nativeSetAndroidSdk(sdk: Int)
    external fun nativePerformanceStats(): String?
    external fun nativeEmulationDiagnostics(): String?
    external fun nativeShelfIndicatorFlags(): Int
    external fun nativeSetShelfStatus(code: Int)
    external fun nativeSetScanProgress(done: Int, total: Int)
    external fun nativeSetLibrary(json: String): Int
    external fun nativeTouchLibrary(): Boolean
    external fun nativeOrganizerTarget(): String?
    external fun nativeOrganizerRequest(request: String): String?

    external fun nativeConfigure(dataDir: String, libraryDir: String,
        isRetroidPocketClassic: Boolean)
    external fun nativePollLaunchUri(): String?
    external fun nativeLaunchWaiting(): Boolean
    external fun nativeGameReady(uri: String, path: String)
    external fun nativeGameError(uri: String, message: String)
    external fun nativeExitGame()
    external fun nativeSuspend()
    external fun nativePresentationResume()
    external fun nativeMenuPalette(): Long
    external fun nativeMenuDarkInk(): Int
    external fun nativeIsPlaying(): Boolean
    external fun nativeGameUnpaused(): Boolean
    external fun nativeRetroidHome()
    external fun nativeSlotButtonReleased(held: Boolean)
    external fun nativeLidCover(closed: Boolean)
    /** The lid, with no cover animation (opened straight out of sleep). */
    external fun nativeLidCoverNow(closed: Boolean)
    external fun nativeLidStep()
    /** Settings > Handheld (RG Rotate): [dim after s, sleep after s (0 never),
     *  black cover with no game (1), animations (1)]. */
    external fun nativeRotateDelays(): IntArray
    external fun nativeRotateSleepState(state: Int)
    external fun nativeCarouselQuiet(): Boolean
    external fun nativeWarmRomCandidate(): String?
    external fun nativeCanRefreshLibrary(): Boolean
    external fun nativeAudioClockCounters(): LongArray
    external fun nativeAudioSampleRate(): Int
    // RETROARCH pacing: panel refresh (mHz) and AudioTrack fill for rate control.
    external fun nativeSetDisplayRefresh(millihz: Int)
    external fun nativeSetAudioOutputDepth(queuedFrames: Int, capacityFrames: Int)

    external fun nativeAudioQueuedShorts(): Int
    external fun nativeSetMgbaLinkRecoveryEnabled(enabled: Boolean)
    external fun nativeDisplaySyncEnabled(): Boolean
    // Frame Pacing NATIVE: the game wants the swap-paced loop (RetroArch's own).
    external fun nativeRaSwapLoop(): Boolean
    external fun nativeAudioSpeedPermille(): Int
    /** slot.'s own volume (#157), 0..100 %, from the Volume hotkeys. */
    external fun nativeVolumePercent(): Int
    external fun nativeFastAudioSupported(supported: Boolean)
    external fun nativeReadAudioInto(samples: ShortArray): Int
    external fun nativePollMessage(): String?
    external fun nativeTryShelfToast(text: String, long: Boolean): Boolean
    external fun nativeQueueCollectionToast(text: String)
    external fun nativeQueueShelfToast(text: String, long: Boolean)
    external fun nativePollRaNotice(): String?
    external fun nativePollRaIndicators(): String?
    external fun nativeRaSurfaceVisible(): Boolean
    external fun nativeRaStatus(): String?
    external fun nativeRaNetworkAvailable()
    external fun nativeRaAccountConfigured()
    external fun nativeRaPrefetchHash(hash: String, console: Int)
    external fun nativeHashPsxFile(path: String): String?
    external fun nativeRaFlushReady(): Boolean
    external fun nativeRaStopReady(): Boolean
    external fun nativeSystemStatus(clock: String, batteryPercent: Int, charging: Boolean)
    external fun nativeSystemDate(date: String)
    external fun nativePollUiAction(): Int
    external fun nativeTakeScreenshot(): ByteArray?
    external fun nativeUpdateStatus(status: Int, installed: String, available: String, automatic: Boolean)
    external fun nativeReloadVisualAssets()
    external fun nativePollCartLabelUri(): String?
    external fun nativeWallpaperTarget(): String?
    external fun nativeReloadCartLabel(uri: String)
    external fun nativeStudioArt(uri: String, real: ByteArray?, logo: ByteArray?, kind: Int, name: String)
    // Library > RomM (RommPage.kt and runtime/romm.rs).
    external fun nativePollRommRequest(): String?
    external fun nativeRommCatalog(json: String)
    external fun nativeRommStatus(kind: Int, text: String)
    external fun nativeRommLabel(id: Long)
    external fun nativeRommHeader(json: String)
    external fun nativeRommProgress(done: Int, total: Int, percent: Int)
    external fun nativeRommDownloaded(id: Long, ok: Boolean)
    external fun nativeRommFilter(json: String)
    external fun nativePollDeleteRequest(): String?
    external fun nativeGameDeleted(uri: String, ok: Boolean)
    external fun nativePollCartSfx(): Int
    external fun nativePollRumbleStrength(): Int
    external fun nativeSensorsAvailable(mask: Int)
    external fun nativeSensorsWanted(): Int
    external fun nativeSensorEvent(sensor: Int, x: Float, y: Float, z: Float, timestampNs: Long)
    external fun nativeCoreForUri(uri: String): String
    /** A Neo Geo cart's .neo, when its game is also a .zip set, else "". */
    external fun nativeTwinUri(uri: String): String
    external fun nativePlayOnPico8(filename: String)
    external fun nativePollSaveFlush(): String?
    external fun nativeSetShareSaves(enabled: Boolean)
    external fun nativeSetNextResumeMode(mode: Int)
    // The renderer requests LAN only when Host/Join is selected. It never
    // touches WifiManager, Android UI or permissions from the GL thread.
    external fun nativeLinkPeerRomDecision(choice: Int)
    external fun nativeLinkPeerLabel(): String?
    // Internet Multiplayer: the room-code message to hand to the share sheet.
    external fun nativeLinkShareText(): String?
    external fun nativeLinkNetworkReady(ipv4: String)
    external fun nativeLinkNetworkError(reason: String)
    external fun nativeLinkNeedsMulticast(): Boolean
    // Cart share (runtime/cart_share.rs): the Wi-Fi while a carousel waits
    // for carts or a cart is sent, a cart's file, a game received, the
    // save's choice at that game's first launch.
    external fun nativeShareNeedsMulticast(): Boolean
    external fun nativeShareNetworkReady(ipv4: String, name: String)
    external fun nativeShareNetworkError(reason: String)
    external fun nativeShareRomUri(): String?
    external fun nativeShareRomReady(path: String)
    external fun nativeShareImportInfo(): String?
    external fun nativeShareImported(uri: String)
    external fun nativeShareChoiceText(): String?
    external fun nativeShareSaveChoice(choice: Int)
    external fun nativeLinkActive(): Boolean
    external fun nativeHomeNetplayActive(): Boolean

    internal var pendingCartLabelUri: String? = null
    internal lateinit var cartSounds: CartSounds
    internal val scanner = Executors.newSingleThreadExecutor()
    /** Saves Splore's favourites in the ROM folder; see Pico8Favourites. */
    internal val pico8Worker = Executors.newSingleThreadExecutor()
    internal var pico8Favourites: android.os.FileObserver? = null
    // Accessed only by the PICO-8 worker: never nag a read-only ROM library
    // unless Splore has a favourite waiting to be imported.
    internal var pico8ReadOnlyWarned: String? = null
    /** Folder scans asked and not finished. */
    internal val scansRunning = AtomicInteger()
    /** RomM's downloads that came during a folder scan: added once it ends,
     *  rather than a new scan for each game (each cancelled the last, and
     *  none reached the shelf before the end: ROM folder chosen from RomM). */
    internal var addAfterScan: List<RomLibrary.SavedFile>? = null
    internal data class PendingLibraryIndex(
        val root: Uri, val json: String, val prepared: String,
        val serial: Int, val quiet: Boolean,
        /** RomM's games, one by one: DOWNLOADING n/m says it already, so no
         *  UPDATING LIBRARY each time, and the label search waits for the
         *  batch's end (it flashed 29 times: Siham 2026-11-16). */
        val silent: Boolean = false,
        /** The ROM folder was over slot.'s bounds: some games were skipped. */
        val partial: Boolean = false,
        val refreshArtwork: Boolean = false
    )
    internal var pendingLibraryIndex: PendingLibraryIndex? = null
    /** The index last handed to the shelf, and when RomM's last one went:
     *  an identical one is never sent again, and RomM's games go in groups
     *  every few seconds so their faces get drawn (2.4.1-beta15 log). */
    internal var lastPublishedIndex: Pair<Int, Int>? = null
    internal var lastSilentPublishAt = 0L
    internal var silentHeldLogged = false
    internal lateinit var taskIndicators: SlotShelfTaskIndicators
    /** Whether taskIndicators is set yet, for the files outside the class. */
    internal val hasTaskIndicators: Boolean get() = ::taskIndicators.isInitialized
    internal lateinit var libraryRefreshIndicator: SlotLibraryRefreshIndicator
    /** Whether libraryRefreshIndicator is set yet, for the files outside the class. */
    internal val hasLibraryRefreshIndicator: Boolean get() = ::libraryRefreshIndicator.isInitialized
    internal lateinit var autoLabelIndicator: SlotAutoLabelIndicator
    /** Whether autoLabelIndicator is set yet, for the files outside the class. */
    internal val hasAutoLabelIndicator: Boolean get() = ::autoLabelIndicator.isInitialized
    internal val raLoginWorker = Executors.newSingleThreadExecutor()
    internal val screenshotWorker = Executors.newSingleThreadExecutor()
    internal val raSmartWorker = Executors.newSingleThreadExecutor { runnable ->
        Thread(runnable, "slot-ra-smart-cache").apply { priority = Thread.MIN_PRIORITY }
    }
    internal val raSmartRunning = AtomicBoolean(false)
    internal val gameLoader = Executors.newSingleThreadExecutor()
    /** The copies of a game's saves to the RetroArch folders, after its
     *  save (3.2 perf): one at a time, in order, on their own worker. A
     *  launch waits only for its own game's (exportsPending), not for
     *  another game's as when they shared gameLoader. A folder transfer
     *  waits for all of them. */
    internal val saveExports = Executors.newSingleThreadExecutor { task ->
        // Below the game's threads: a 33 MB PICO-8 state copied while the
        // next game starts no longer makes it stutter (3.4.0-beta7).
        Thread({
            android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_BACKGROUND)
            task.run()
        }, "slot-save-exports")
    }
    /** Exports queued or running, by game (its save's name, lower case). */
    internal val exportsPending = java.util.concurrent.ConcurrentHashMap<String, Int>()
    internal val exportsLock = Object()

    /** RomM's saves go up here, not on gameLoader: the next cart's insertion
     *  never waits on the server (beta37). */
    internal val rommSync = Executors.newSingleThreadExecutor { task ->
        Thread(task, "slot-romm-saves").apply { priority = Thread.MIN_PRIORITY }
    }
    /** Per game: RomM work queued or running ([rommLater]); while some is,
     *  its launch doesn't ask the server, the handheld's save being newer. */
    internal val rommBusy = java.util.concurrent.ConcurrentHashMap<String, Int>()
    /** Per game: an upload queued and not started, so 30-second saves don't
     *  pile up (the one queued sends the newest save). */
    internal val rommQueued = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()

    // Optional I/O must never delay a real ROM launch or pending save exports.
    internal val romWarmWorker = Executors.newSingleThreadExecutor { task ->
        Thread(task, "slot-rom-warm").apply { priority = Thread.MIN_PRIORITY }
    }
    internal val warmedCandidate = java.util.concurrent.atomic.AtomicReference<String?>(null)
    /** Cart Studio's art requests: one cart's real label and logo at a time. */
    internal val studioArtWorker = Executors.newSingleThreadExecutor()
    /** Lists the Android games and draws their labels (MainAndroidGames). */
    internal val androidGamesWorker = Executors.newSingleThreadExecutor { task ->
        Thread(task, "slot-android-games").apply { priority = Thread.MIN_PRIORITY }
    }
    internal val autoLabelsWorker = Executors.newSingleThreadExecutor { task ->
        Thread(task, "slot-auto-labels").apply { priority = Thread.MIN_PRIORITY }
    }
    internal val autoLabelsRunning = AtomicBoolean(false)
    internal val autoLabelsRestartRequested = AtomicBoolean(false)
    internal val artworkRefreshRequested = AtomicBoolean(false)
    internal val manualArtworkRefresh = AtomicBoolean(false)
    internal val manualRefreshSerial = AtomicInteger(0)
    internal val manualBiosFailed = AtomicBoolean(false)
    internal val manualCatalogueFailed = AtomicBoolean(false)
    internal val manualScanPartial = AtomicBoolean(false)
    internal val manualOfflineNotice = AtomicBoolean(false)
    internal val autoLabelsNeedSync = AtomicBoolean(false)
    internal val artworkCheckpointRunning = AtomicBoolean(false)
    internal var labelsSinceCheckpoint = 0
    /** Labels saved before this run of passes, for its "N LABELS ADDED". */
    @Volatile internal var autoLabelsChainBase = -1
    internal var autoLabelsOwnPassDone = false
    /** Only retries left (a server that timed out): the visible pass ends,
     *  they go on unseen (it stayed on LABELS 12/13: Siham 2026-11-17). */
    @Volatile internal var autoLabelsQuiet = false
    /** The network was validated at its last change (onCapabilitiesChanged). */
    @Volatile internal var labelsNetworkValidated = false
    @Volatile internal var autoLabelsLastProgress = -1L
    /** Last pulse's game state: leaving a game resumes the label passes. */
    internal var autoLabelsWasPlaying = false
    // Paint fresh labels only when all moving carts and pending GPU uploads
    // have settled. The renderer's manual reload path is synchronous.
    internal val autoLabelUpdates = java.util.concurrent.ConcurrentLinkedQueue<String>()
    /** RomM's page labels for the games just downloaded, by the URI a scan
     *  gives them, kept until each is on its cart, whether the games reach
     *  the shelf by an add or by a folder scan (Siham 2026-11-16). */
    internal val rommLabels = java.util.concurrent.ConcurrentHashMap<String, Pair<File, String>>()
    internal val activeTargets = ConcurrentHashMap<String, RetroArchStorage.Target>()
    internal val uiHandler = Handler(Looper.getMainLooper())
    internal val romm: RommPage by lazy {
        RommPage(this) {
            // The ROM folder, when slot. may still write into it.
            getSharedPreferences(PREFS, MODE_PRIVATE).getString(ROM_ROOT, null)?.let(Uri::parse)
                ?.takeIf { uri -> contentResolver.persistedUriPermissions.any { it.uri == uri && it.isWritePermission } }
        }
    }

    internal val slotUpdater: SlotUpdater by lazy {
        SlotUpdater(this) { status, version ->
            if (!isDestroyed) {
                val automatic = getSharedPreferences("slot-updater-v1", MODE_PRIVATE)
                    .getBoolean("enabled", true)
                nativeUpdateStatus(status,
                    packageManager.getPackageInfo(packageName, 0).versionName.orEmpty(),
                    version, automatic)
            }
        }.apply {
            onProgress = { percent -> if (!isDestroyed) nativeUpdateProgress(percent) }
        }
    }
    /** The slot. folder (2.5): the mirror on the card that travels. */
    internal val slotFolder: SlotFolder by lazy { SlotFolder(this) }
    /** Copies this handheld's saves to the slot. folder a little after
     *  the last save, not after each one. */
    /** The saves' copy to the slot. folder. While a game plays it waits,
     *  30 s at most: copying a big state slowed the game's first seconds
     *  (3.4.0-beta8, a Neo Geo game after PICO-8). A pause copies at once. */
    internal val slotFolderPush: Runnable = object : Runnable {
        override fun run() {
            val now = SystemClock.elapsedRealtime()
            if (gameHoldsCopies() && (savesPushHeldSince == 0L || now - savesPushHeldSince < COPY_HOLD_MS)) {
                if (savesPushHeldSince == 0L) savesPushHeldSince = now
                uiHandler.postDelayed(this, 2_000L)
                return
            }
            if (savesPushHeldSince != 0L) {
                SlotLog.i(TAG, "Slot folder save copy held while a game played: ${now - savesPushHeldSince}ms")
            }
            savesPushHeldSince = 0L
            slotFolder.syncSaves()
        }
    }
    private var savesPushHeldSince = 0L

    /** A slot folder's BIOS folder, asked for once its ROM folder is chosen. */
    internal var biosAfterRoms: String? = null

    /** Install was pressed before Android let slot. install updates: the
     *  download starts once the player comes back with it allowed. */
    internal var updateAfterPermission = false
    internal val pendingUpdateInstall = PendingUpdateInstall<File>()

    internal val audioRunning = AtomicBoolean(false)
    // Each AudioTrack worker owns a unique generation; a stopped or crashed
    // worker must never resume because a newer game has set audioRunning=true.
    internal val audioWorkerGeneration = AtomicInteger(0)
    internal val audioRetryNotBeforeMs = java.util.concurrent.atomic.AtomicLong(0L)
    // A single pending wakeup is enough. GLSurfaceView never waits for audio.
    internal var lastEmulationReportPollAt = 0L
    internal var lastLibraryStatePoll = 0L
    @Volatile internal var diagnosticAudioUnderruns = 0
    // Prevent an empty-read 8ms sleep from missing a freshly produced frame.
    internal val audioFrameSignal = java.util.concurrent.Semaphore(0)
    // Invoked on GLSurfaceView's GL thread after a real core frame has
    // queued PCM but BEFORE Run-Ahead's speculative frames and GLES
    // presentation, so the audio worker can write during them.
    internal val earlyPcmWakes = AtomicInteger(0)
    @Suppress("unused")
    private fun onNativePcmReady() {
        if (audioRunning.get() && audioFrameSignal.availablePermits() == 0) {
            audioFrameSignal.release()
            earlyPcmWakes.incrementAndGet()
        }
    }
    internal val vibrator by lazy { getSystemService(VIBRATOR_SERVICE) as? Vibrator }
    internal var lastRumbleAt = 0L
    internal var lastRumbleAmplitude = 0
    internal var rumbleUntil = 0L
    internal val rumblePulse = object : Runnable {
        override fun run() {
            if (!resumed || isDestroyed) { stopRumble(); return }
            pollRumble()
            uiHandler.postDelayed(this, if (nativeGameUnpaused()) 16L else 100L)
        }
    }
    // Tilt, gyro and solar cartridges: the core switches sensors on and
    // Android listens only while it wants them, like RetroArch.
    internal val sensorManager by lazy { getSystemService(SENSOR_SERVICE) as? SensorManager }
    internal val sensorTypes = listOf(
        SENSOR_ACCELEROMETER to Sensor.TYPE_ACCELEROMETER,
        SENSOR_GYROSCOPE to Sensor.TYPE_GYROSCOPE,
        SENSOR_LIGHT to Sensor.TYPE_LIGHT,
    )
    internal var sensorsListening = 0
    internal val sensorListener = object : SensorEventListener {
        override fun onSensorChanged(event: SensorEvent) {
            val sensor = sensorTypes.firstOrNull { it.second == event.sensor.type }?.first ?: return
            val v = event.values
            // Differentiate motion using the sample time, not the UI thread's
            // delivery time: Android can deliver several readings together.
            nativeSensorEvent(sensor, v[0], v.getOrElse(1) { 0f }, v.getOrElse(2) { 0f }, event.timestamp)
        }
        override fun onAccuracyChanged(sensor: Sensor, accuracy: Int) {}
    }
    @Volatile internal var resumed = false
    /** Between onResume and onPause, light pause or not: slot. in front. */
    @Volatile internal var inFront = false
    /** adb's shelf bench (SlotBench): never during a game. */
    internal val bench by lazy { SlotBench(this) { resumed && !nativeIsPlaying() } }
    internal val raSmartForeground = java.lang.Object()
    internal var carouselDozing = false
    internal var lastCarouselHeartbeat = 0L
    // A key may still be queued for the GL thread while the shelf reports
    // quiet: keep rendering every frame until the engine has consumed it.
    internal var carouselAwakeUntil = 0L
    internal var returnFromSlotChild = false
    internal lateinit var performanceHud: TextView
    internal lateinit var shelfStatus: SlotStatusIndicators
    internal var lastPerfPoll = 0L
    @Volatile internal var displaySyncApplied = false
    // Frame Pacing NATIVE: render continuously and let the blocking buffer
    // swap pace the core, as RetroArch does.
    @Volatile internal var raSwapLoopApplied = false
    // Last D-pad hat position (-1, 0, 1) of each controller reporting one.
    internal val hats = HashMap<Int, IntArray>()
    // Per-device fusion of analog L2/R2 trigger axes with digital L2/R2 keys.
    internal val analogTriggers = AnalogTriggers()
    // Cached per-device motion-axis capability bitmasks (invalidated on hotplug/change).
    internal val deviceAxisMasks = android.util.SparseIntArray()
    // Last normalized analog stick axes [lx, ly, rx, ry] sent per device.
    internal val lastSticks = android.util.SparseArray<FloatArray>()
    // Controllers last sent to slot. (nativeControllers), by device id.
    internal val knownControllers = HashSet<Int>()
    internal val controllerListener = object : InputManager.InputDeviceListener {
        override fun onInputDeviceAdded(deviceId: Int) = pushControllers()
        override fun onInputDeviceRemoved(deviceId: Int) {
            analogTriggers.removeDevice(deviceId)
            deviceAxisMasks.delete(deviceId)
            if (lastSticks.indexOfKey(deviceId) >= 0) {
                lastSticks.remove(deviceId)
                nativePadSticks(deviceId, 0f, 0f, 0f, 0f)
            }
            pushControllers()
        }
        override fun onInputDeviceChanged(deviceId: Int) {
            deviceAxisMasks.delete(deviceId)
            pushControllers()
        }
    }
    internal var stickForwarded = false
    @Volatile internal var latestVsyncFrameNs = 0L
    // Beta10 read-only Choreographer delivery telemetry (UI thread).
    // These are UI callbacks, never confirmed display-present timestamps.
    @Volatile internal var latestVsyncSequence = 0L
    internal var previousUiVsyncFrameNs = 0L
    internal val uiVsyncCallbacks = java.util.concurrent.atomic.AtomicLong(0L)
    internal val uiVsyncOver25ms = java.util.concurrent.atomic.AtomicLong(0L)
    internal val uiVsyncOver40ms = java.util.concurrent.atomic.AtomicLong(0L)
    // RA cached game details can be ready before Slot's seating/CRT sequence
    // has set PLAYING=true. Hold that notice, then reveal it on actual gameplay.
    // Distinguish that legitimate startup from a stale notice after eject.
    internal var raLaunchPending = false
    internal var raLaunchRequestedAt = 0L
    internal var raWasPlaying = false
    internal var raPendingGameNotice: RaAchievementOverlay.Notice? = null

    // Only attached while Frame Pacing RESPONSIVE runs a solo game: NATIVE
    // and the shelf render continuously.
    internal val vsyncCallback = object : Choreographer.FrameCallback {
        override fun doFrame(frameTimeNanos: Long) {
            if (!displaySyncApplied || raSwapLoopApplied || !resumed || isDestroyed) return
            recordVsync(frameTimeNanos)
            view.requestRender()
            Choreographer.getInstance().postFrameCallback(this)
        }
    }

    internal var audioThread: Thread? = null
    internal var raConnectivity: ConnectivityManager? = null
    internal var activeRaPanel: Pair<RaPanelDialog, String>? = null
    internal var linkMulticastLock: WifiManager.MulticastLock? = null

    internal var shareMulticastLock: WifiManager.MulticastLock? = null

    internal var linkLowLatencyLock: WifiManager.WifiLock? = null

    @Volatile internal var raNetworkValidated = false
    internal val raConnectivityCallback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) {
            // Signals only that a network appeared. Rust still verifies RA HTTPS.
            if (!isDestroyed) {
                nativeRaNetworkAvailable()
                startRaSmartCache()
                startAutoCartLabels()
                refreshRaConnectivityOnScreen()
            }
        }
        override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) {
            if (!isDestroyed) {
                val validated = caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED)
                // onAvailable comes before the network works: the unlocks
                // tried then failed and waited minutes. Send them again as
                // soon as Android says it works (beta16.1).
                if (validated && !raNetworkValidated) nativeRaNetworkAvailable()
                raNetworkValidated = validated
                if (validated) startRaSmartCache()
                // Android repeats this callback (signal, link speed...): a
                // label pass only when the network has just been validated,
                // not one every few seconds (beta41).
                if (validated && !labelsNetworkValidated) startAutoCartLabels()
                labelsNetworkValidated = validated
                refreshRaConnectivityOnScreen()
            }
        }
        override fun onLost(network: Network) {
            labelsNetworkValidated = false
            raNetworkValidated = false
            if (!isDestroyed) refreshRaConnectivityOnScreen()
        }
    }
    internal val pulse = object : Runnable {
        override fun run() {
            // No 100ms UI supervision after the Activity loses foreground.
            if (!resumed || isDestroyed) return
            // Changed ROM indexes are applied only when the GL engine is
            // back on its idle carousel, never during a game or its launch.
            publishPendingLibraryIfIdle()
            pollSystemStatus()
            if (::shelfStatus.isInitialized) {
                val flags = nativeShelfIndicatorFlags()
                shelfStatus.refresh(flags)
                if (::taskIndicators.isInitialized) {
                    taskIndicators.setLightTheme(flags and 16 != 0)
                }
                // Library feedback and START are rendered inside Slot's
                // GL carousel, not overlaid by an Android TextView.
            }
            updateSensors()
            updateDisplaySyncMode()
            updateCarouselPacing()
            publishAutoLabelsWhenIdle()
            val labelsPlaying = nativeIsPlaying()
            if (autoLabelsWasPlaying && !labelsPlaying) {
                // Back on the carousel after a game: carry on where the
                // label passes stopped (Siham 2026-11-04).
                startAutoCartLabels()
            }
            autoLabelsWasPlaying = labelsPlaying
            if (::taskIndicators.isInitialized) {
                // RomM's downloads go on with its page left: top right.
                val downloads = if (labelsPlaying) null else romm.downloadProgress()
                // An empty shelf shows the downloads in its middle, as the
                // first scan, not NO GAMES FOUND (Siham 2026-11-16).
                val onEmpty = downloads != null && shelfCarts == 0 && scansRunning.get() == 0
                if (downloads == null || onEmpty) taskIndicators.downloads.hide()
                else taskIndicators.downloads.showDownload(downloads[0], downloads[1])
                if (onEmpty && downloads != null) {
                    if (!downloadStatusShown) {
                        downloadStatusShown = true
                        downloadCountShown = -1
                        nativeSetShelfStatus(shelfDownloading)
                    }
                    if (downloads[0] != downloadCountShown) {
                        downloadCountShown = downloads[0]
                        nativeSetScanProgress(downloads[0], downloads[1])
                    }
                } else if (downloadStatusShown) {
                    downloadStatusShown = false
                    // Unless a scan or a published shelf has said otherwise.
                    if (scansRunning.get() == 0) nativeSetShelfStatus(if (shelfCarts == 0) shelfEmpty else shelfNone)
                }
            }
            if (::autoLabelIndicator.isInitialized) {
                if (nativeIsPlaying()) {
                    autoLabelIndicator.hide()
                } else if (autoLabelsRunning.get() && !autoLabelsQuiet) {
                    // The scanner only writes one immutable, lock-free
                    // snapshot. No Handler post or UI work per cartridge.
                    val progress = AutoCartLabelDiagnostics.snapshot()
                    if (progress.total > 0 && AutoCartLabelDiagnostics.passLooked) {
                        autoLabelIndicator.progress(
                            progress.checked, progress.total, progress.saved)
                    }
                } else {
                    autoLabelIndicator.tick()
                }
            }
            publishTaskPill()
            updateRomWarmCandidate()
            val playing = resumed && nativeIsPlaying() && !(::lidCover.isInitialized && lidCover.closed)
            if (playing) {
                if (!audioRunning.get()) startAudio()
            } else if (audioRunning.get()) {
                stopAudio()
            }
            keepScreenOn(playing && nativeGameUnpaused())
            // Cancel auto-opening if the player starts a game while the
            // completed download is waiting for a foreground handoff.
            if (playing && pendingUpdateInstall.hasPending) {
                pendingUpdateInstall.take(resumed, hasWindowFocus(), playing = true)
            }
            pollLaunch()
            romm.poll()
            deleteRequestedGames()
            SlotUi.updateMenuPalette(nativeMenuPalette(), nativeMenuDarkInk())
            when (val action = nativePollUiAction()) {
                1 -> openRomFolderPicker()
                2 -> refreshLibrary()
                3 -> {
                    try {
                        // Dialog.show() returns before Android's first
                        // composited frame. The RA dialog's dismiss callback,
                        // not this call, owns closing the native Slot Menu.
                        openRetroAchievementsAccount()
                    } catch (error: Exception) {
                        nativeExternalReturn()
                        SlotLog.e(TAG, "Unable to open RetroAchievements", error)
                        SlotToast.makeText(this@MainActivity,
                            "Couldn't open RetroAchievements.", Toast.LENGTH_SHORT).show()
                    }
                }
                4 -> openBiosFolderPicker()
                5 -> openSharedFolderPicker(SAVE_REQUEST)
                6 -> openSharedFolderPicker(STATE_REQUEST)
                8 -> openVisualPicker(WALLPAPER_REQUEST)
                10 -> resetVisualFile(WALLPAPER_REQUEST)
                11 -> openCartLabelPicker()
                12 -> removeSelectedCartLabel()
                60 -> if (::lidCover.isInitialized) lidCover.requestAdmin()
                61 -> if (::lidCover.isInitialized) lidCover.confirmRemoveAdmin()
                62 -> if (::lidCover.isInitialized) lidCover.openLockSettings()
                30 -> requestStudioArt()
                32 -> requestStudioGameArt(1)
                33 -> requestStudioPicture()
                104 -> appsCommands()
                100, 101, 102, 103 -> androidGamesAction(action)
                16 -> requestLinkWifi()
                24 -> requestShareWifi()
                25 -> showShareSaveChoice()
                26 -> CartShare.copyRom(this@MainActivity, nativeShareRomUri().orEmpty())
                27 -> CartShare.importGame(this@MainActivity, nativeShareImportInfo().orEmpty(),
                    getSharedPreferences(PREFS, MODE_PRIVATE).getString(ROM_ROOT, null)?.let(Uri::parse)
                        ?.takeIf { uri -> contentResolver.persistedUriPermissions.any { it.uri == uri && it.isWritePermission } })
                17 -> toggleShareGbaSaves()
                70 -> slotFolder.choose()
                71 -> {
                    if (!RommSaves.toggle(this@MainActivity)) {
                        SlotToast.makeText(this@MainActivity, "Connect to RomM first, in Library.",
                            Toast.LENGTH_SHORT).show()
                    }
                    nativeSetRommSync(RommSaves.state(this@MainActivity))
                    nativeSetRommStates(RommStates.state(this@MainActivity))
                }
                72 -> {
                    RommStates.toggle(this@MainActivity)?.let { note ->
                        SlotToast.makeText(this@MainActivity, note, Toast.LENGTH_SHORT).show()
                    }
                    nativeSetRommStates(RommStates.state(this@MainActivity))
                }
                18 -> showPeerCartridgeConsent()
                23 -> shareLinkCode()
                40 -> saveScreenshot()
                80 -> exportLogs()
                91 -> openLibraryOrganizer()
                // Menu > RetroAchievements is slot.'s page (beta15): what it shows,
                // and its notice switches.
                92 -> pushRaPage()
                93 -> { RaIndicatorPrefs.toggle(this@MainActivity, "launch"); pushRaPage() }
                94 -> { RaIndicatorPrefs.toggle(this@MainActivity, "progress"); pushRaPage() }
                95 -> { RaIndicatorPrefs.toggle(this@MainActivity, "challenges"); pushRaPage() }
                19 -> slotUpdater.check(true)
                20 -> slotUpdater.openNotes()
                21 -> installUpdate()
                22 -> {
                    val enabled = slotUpdater.toggle()
                    slotUpdater.refreshVisibleStatus()
                    if (enabled) slotUpdater.check(false)
                }
            }
            // Multicast is required during discovery, not for ongoing TCP
            // emulation. Release on success, cancellation and timeout.
            if (linkMulticastLock != null && !nativeLinkNeedsMulticast()) {
                releaseLinkMulticast()
            }
            if (shareMulticastLock != null && !nativeShareNeedsMulticast()) {
                releaseShareMulticast()
            }
            if (resumed) holdLinkLowLatency(nativeLinkActive())
            val nowPerf = android.os.SystemClock.uptimeMillis()
            if (resumed && slotFolderPullDeferred && nativeCanRefreshLibrary()) {
                slotFolderPullDeferred = false
                slotFolder.sync(pull = true)
            }
            if (nowPerf - lastLibraryStatePoll >= 2_000L) {
                // Library's values: RomM's sync and the slot. folder's place.
                lastLibraryStatePoll = nowPerf
                pushAndroidStatus()
                nativeSetRommSync(RommSaves.state(this@MainActivity))
                nativeSetRommStates(RommStates.state(this@MainActivity))
                nativeSetSlotFolder(slotFolder.place())
                pushRaPage()
                nativeSetRomsMissing(romCardMissing())
                slotFolder.cardCheck(resumed && nativeCanRefreshLibrary())
            }
            if (resumed && nowPerf - lastEmulationReportPollAt >= 1_000L) {
                lastEmulationReportPollAt = nowPerf
                val playing = nativeIsPlaying()
                EmulationDiagnostics.report(playing,
                    if (playing) nativeEmulationDiagnostics() else null,
                    if (playing) nativeAudioQueuedShorts() else 0,
                    if (playing) nativeAudioSampleRate() else 0,
                    diagnosticAudioUnderruns)
            }
            if (resumed && nowPerf - lastPerfPoll >= 250) {
                lastPerfPoll = nowPerf
                val value = nativePerformanceStats()
                performanceHud.visibility = if (value.isNullOrBlank()) View.GONE else View.VISIBLE
                if (!value.isNullOrBlank() && performanceHud.text.toString() != value) {
                    performanceHud.text = value
                }
            }
            nativePollMessage()?.let { message ->
                // Keep the complete diagnostic in Logcat. Actionable failures
                // receive a longer on-screen warning rather than vanishing
                // after the same interval as a simple confirmation.
                SlotLog.w(TAG, message)
                val concise = SlotToast.userMessage(message)
                val needsAction = listOf(
                    "can't", "cannot", "couldn't", "failed", "unavailable",
                    "paused", "mismatch", "needs", "check", "retry"
                ).any { concise.contains(it, ignoreCase = true) }
                SlotToast.makeText(this@MainActivity, concise,
                    if (needsAction) Toast.LENGTH_LONG else Toast.LENGTH_SHORT).show()
            }
            // RetroArch-like achievement widget: cached official badge and
            // original Slot label font. Foreground-only, in our Activity frame,
            // never a system Toast that Android may place at screen bottom.
            if (resumed) {
                val gameActive = nativeIsPlaying()
                val raVisible = nativeRaSurfaceVisible() && hasWindowFocus()
                if (!gameActive && raWasPlaying) {
                    raAchievementOverlay.clearIndicators()
                    SlotToast.closeGameMessage()
                }
                nativePollRaIndicators()?.let { raAchievementOverlay.indicators(it, gameActive) }
                raAchievementOverlay.setGameplayVisible(gameActive && nativeGameUnpaused() && raVisible)
                raAchievementOverlay.setSyncSurfaceVisible(raVisible)
                // On a real game start, flush any cached early RA status.
                // Only a PLAYING -> stopped edge means a game was ejected.
                // Earlier Beta19 incorrectly treated loading as ejected.
                if (gameActive && !raWasPlaying) {
                    raLaunchPending = false
                    raPendingGameNotice?.let { raAchievementOverlay.push(it) }
                    raPendingGameNotice = null
                } else if (!gameActive && raWasPlaying) {
                    raLaunchPending = false
                    raPendingGameNotice = null
                    raAchievementOverlay.dismissGameLaunchNotices()
                } else if (!gameActive && raLaunchPending &&
                    SystemClock.elapsedRealtime() - raLaunchRequestedAt > 12_000L) {
                    // Failed or cancelled launches must not preserve a stale
                    // pre-launch notice indefinitely.
                    raLaunchPending = false
                    raPendingGameNotice = null
                }
                raWasPlaying = gameActive
                repeat(4) {
                    val raw = nativePollRaNotice() ?: return@repeat
                    try {
                        val notice = JSONObject(raw)
                        if (notice.has("ack")) {
                            raAchievementOverlay.acknowledge(notice.optLong("ack"),
                                notice.optBoolean("deferred"))
                            return@repeat
                        }
                        val title = notice.optString("title", "").take(100)
                        val detail = notice.optString("detail", "").take(160)
                        if (title.isNotBlank()) {
                            val earned = notice.optBoolean("earned", false)
                            // This line is only for a recognized game's launch
                            // notification. Never decorate unlock/error notices.
                            val isGameReady = !earned &&
                                detail.startsWith("You have ") &&
                                detail.contains(" achievements unlocked")
                            // Menu > RetroAchievements > Game Start Notice (beta15).
                            if (isGameReady && !RaIndicatorPrefs.enabled(this@MainActivity, "launch")) return@repeat
                            val uiNotice = RaAchievementOverlay.Notice(
                                title = title,
                                detail = detail,
                                earned = earned,
                                badge = notice.optString("badge", "").takeIf { it.isNotBlank() },
                                onlineMode = if (isGameReady) hasValidatedInternet() else null,
                                awardId = notice.optLong("awardId", 0L),
                                offlineEarned = earned && !hasValidatedInternet(),
                                completed = notice.optBoolean("completed", false)
                            )
                            if (isGameReady && !gameActive) {
                                // During the cartridge seating/CRT animation,
                                // native RA's cached game can already be ready.
                                // Don't discard that valid launch notification.
                                // But never display an old status after ejection.
                                if (raLaunchPending) raPendingGameNotice = uiNotice
                            } else {
                                raAchievementOverlay.push(uiNotice)
                            }
                        }
                    } catch (_: Exception) {
                        SlotLog.w(TAG, "Ignoring malformed RetroAchievements notice")
                    }
                }
                // Ejection cleanup is edge-triggered above, not performed
                // every idle/loading poll (which suppressed RA in Beta19).
            }
            if (!isDestroyed && resumed) uiHandler.postDelayed(this, 100L)
        }
    }

    internal val launchSoonPosted = java.util.concurrent.atomic.AtomicBoolean(false)
    internal val launchSoon = Runnable {
        launchSoonPosted.set(false)
        if (!isDestroyed && resumed) pollLaunch()
    }

    internal val scanSerial = AtomicInteger()
    internal var lastStatusPoll: Long = -15000L
    // Fixed native shelf states mirror SHELF_STATUS_TEXT in runtime.rs.
    internal val shelfNone = 0
    internal val shelfScanning = 1
    /** Carts on the shelf, from the last library handed to the renderer. */
    internal var shelfCarts = 0
    /** RomM's games downloading onto an empty shelf: its centred bar. */
    internal val shelfDownloading = 8
    internal val shelfFolderGone = 9
    internal var downloadStatusShown = false
    internal var downloadCountShown = -1
    internal val shelfEmpty = 2
    internal val shelfImportError = 3
    internal val shelfPermissionExpired = 4
    internal val shelfReadError = 5
    internal val shelfPickerError = 6
    internal val shelfPermissionError = 7

    internal lateinit var view: SlotPresenter
    /** Whether view is set yet, for the files outside the class. */
    internal val hasView: Boolean get() = ::view.isInitialized
    internal var startupSplash: View? = null
    internal lateinit var raAchievementOverlay: RaAchievementOverlay
    internal lateinit var lidCover: LidCover
    internal val hasLidCover: Boolean get() = ::lidCover.isInitialized
    /** RG Rotate's middle button is down: a Home Android sends meanwhile is
     *  its long press, the slot. button held. */
    internal var rotateMiddleDown = false
    /** The middle button was held long enough: slot. ejected on its own. */
    internal var rotateMiddleHeld = false
    /** Android takes the middle button at 0.5 s (Home, its release lost),
     *  so slot. counts the hold itself and ejects just before (measured on
     *  Siham's Rotate, 2026-11-14: Home came, the game only paused). */
    internal val rotateMiddleHold = Runnable {
        if (!rotateMiddleDown) return@Runnable
        rotateMiddleHeld = true
        nativeSlotButtonReleased(true)
        wakeCarouselRender()
    }
    /** Keys swallowed by the closed RG Rotate, whose releases go too. */
    internal val lidSwallowed = HashSet<Int>()

    /** A second slot., sent back to the one running (SlotHome): nothing
     *  of its own starts, and it goes at once. */
    internal var duplicate = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (SlotHome.forwarded(this)) {
            duplicate = true
            return
        }
        SlotHome.useEntry(this)
        // Testing switch (adb): `--es slot_audio_buffer legacy` uses the whole
        // low-latency track again, as before 3.2.3; `short` the 32 ms part.
        intent?.getStringExtra("slot_audio_buffer")?.let { mode ->
            getSharedPreferences("slot-audio", MODE_PRIVATE).edit()
                .putBoolean("legacy_buffer", mode == "legacy").apply()
        }
        getSystemService(InputManager::class.java)
            ?.registerInputDeviceListener(controllerListener, Handler(Looper.getMainLooper()))
        // A staged sign-out must finish before any native HTTP worker is started.
        val cleanSignOut = RaAccount.finishPendingSignOut(filesDir)
        // Device-specific *initial preference* only. Existing persisted
        // global/per-cartridge choices are never rewritten.
        // The Retroid Pocket Classic reports its maker as "Moorechip"
        // (getprop ro.product.manufacturer, Siham 2026-11-04): go by the model.
        val retroidPocketClassic = Build.MODEL.contains("Retroid Pocket Classic", ignoreCase = true)
        SlotLog.i(TAG, "Device: model=${Build.MODEL} manufacturer=${Build.MANUFACTURER} " +
            "retroid_pocket_classic=$retroidPocketClassic")
        nativeConfigure(filesDir.absolutePath, applicationInfo.nativeLibraryDir, retroidPocketClassic)
        nativeSetDevice(SlotDevice.displayName(Build.MANUFACTURER, Build.MODEL), Build.MODEL)
        // The slot. canvas takes the display's shape (3:2 on the KONKR, 16:9,
        // 4:3...) before the renderer builds its first face.
        windowManager.maximumWindowMetrics.bounds.let { panel ->
            SlotLog.i(TAG, "Panel ${panel.width()}x${panel.height()}")
            nativeSetPanelSize(panel.width(), panel.height())
            // A square panel (RG Rotate) has no landscape: asking for one
            // turned the screen 90 degrees for an instant on each unlock.
            if (panel.width() == panel.height()) {
                requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_NOSENSOR
            }
        }
        // App-private A12 A/B marker; no save or ROM folders are touched.
        val a12Recovery = !File(filesDir, "a12-mgba-legacy-pacing.flag").exists()
        nativeSetMgbaLinkRecoveryEnabled(a12Recovery)
        SlotLog.i(TAG, "A12 recovery mode: " + if (a12Recovery) "a11" else "legacy")
        nativeSetShareSaves(getSharedPreferences(PREFS, MODE_PRIVATE)
            .getBoolean(SHARE_GBA_SAVES, false))
        if (cleanSignOut && RaAccount.configuredUser(filesDir) != null) nativeRaAccountConfigured()
        cartSounds = CartSounds(this)
        val renderer = object : GLSurfaceView.Renderer {
            var ready = false
            private var everRestored = false
            private var deferFirstFrameRestore = false
            private val graphicsRecovery = SlotGraphicsRecovery()
            private var surfaceWidth = 0
            private var surfaceHeight = 0

            private fun restoreGraphics(): Boolean {
                val restored = graphicsRecovery.attempt(SystemClock.uptimeMillis()) {
                    nativeSurfaceCreated().also { ok ->
                        if (!ok) SlotLog.e(TAG, "Slot GLES recovery failed; retrying with session retained")
                    }
                }
                if (restored) {
                    everRestored = true
                    if (surfaceWidth > 0 && surfaceHeight > 0)
                        nativeSurfaceChanged(surfaceWidth, surfaceHeight)
                    nativePresentationResume()
                    runOnUiThread {
                        pushControllers()
                        uiHandler.postDelayed({ hideSlotStartupSplash() }, 650L)
                    }
                }
                return restored
            }
            private var probeStartNs = 0L
            private var lastDrawNs = 0L
            private var callbacks = 0
            private var gapOver25ms = 0
            private var gapOver40ms = 0
            private var gapUsMax = 0L
            private var nativeUsMax = 0L
            private var nativeOver16ms = 0
            private var nativeOver33ms = 0
            private var vsyncAgeTotalUs = 0L
            private var vsyncAgeMaxUs = 0L
            private var vsyncAgeCount = 0
            private val glPacingCorrelation = FramePacingCorrelation()
            fun resetTiming() {
                probeStartNs = 0L; lastDrawNs = 0L; callbacks = 0
                gapOver25ms = 0; gapOver40ms = 0; gapUsMax = 0L
                nativeUsMax = 0L; nativeOver16ms = 0; nativeOver33ms = 0
                vsyncAgeTotalUs = 0L; vsyncAgeMaxUs = 0L; vsyncAgeCount = 0
                glPacingCorrelation.reset()
                previousUiVsyncFrameNs = 0L
                latestVsyncFrameNs = 0L
                uiVsyncCallbacks.set(0L); uiVsyncOver25ms.set(0L); uiVsyncOver40ms.set(0L)
            }
            override fun onSurfaceCreated(gl: GL10?, config: EGLConfig?) {
                // This GL thread asks for more CPU while a cart goes in
                // (Android 13+, LaunchBoost); a new one starts over.
                LaunchBoost.reset()
                LaunchBoost.join(this@MainActivity)
                // The GL thread runs the core: give it Android's render-thread
                // priority so background work never delays a frame.
                try {
                    android.os.Process.setThreadPriority(
                        android.os.Process.THREAD_PRIORITY_DISPLAY)
                } catch (error: Exception) {
                    SlotLog.w(TAG, "GL thread display priority unavailable", error)
                }
                resetTiming()
                nativeEglPresentationReset()
                graphicsRecovery.reset()
                ready = false
                if (!everRestored) {
                    // Let frame 1 clear under startupSplash so GLSurfaceView
                    // finishes drawing and Android marks the window VISIBLE
                    // and focusable immediately, then restore graphics on frame 2.
                    deferFirstFrameRestore = true
                } else {
                    deferFirstFrameRestore = false
                    ready = restoreGraphics()
                }
                glPacingCorrelation.reset()
            }
            override fun onSurfaceChanged(gl: GL10?, width: Int, height: Int) {
                surfaceWidth = width
                surfaceHeight = height
                if (ready) nativeSurfaceChanged(width, height)
            }
            override fun onDrawFrame(gl: GL10?) {
                if (deferFirstFrameRestore) {
                    deferFirstFrameRestore = false
                    GLES20.glClearColor(11f / 255f, 14f / 255f, 17f / 255f, 1f)
                    GLES20.glClear(GLES20.GL_COLOR_BUFFER_BIT)
                    return
                }
                if (!ready) ready = restoreGraphics()
                val a12StartedNs = SystemClock.elapsedRealtimeNanos()
                // Beta8 observer: age of last Choreographer timestamp
                // when GL starts, not a measured display-present time.
                val vsyncStamp = latestVsyncFrameNs
                if (nativeIsPlaying() && vsyncStamp > 0) {
                    val ageUs = (System.nanoTime() - vsyncStamp) / 1000L
                    if (ageUs in 0L..200_000L) {
                        vsyncAgeTotalUs += ageUs
                        vsyncAgeMaxUs = maxOf(vsyncAgeMaxUs, ageUs)
                        vsyncAgeCount++
                    }
                }
                // Press read by this callback, timed to its display present.
                var pressedNs = 0L
                if (nativeIsPlaying()) pressedNs = EmulationDiagnostics.frame()
                var a12NativeUs = 0L
                if (ready) {
                    val beginNativeNs = SystemClock.elapsedRealtimeNanos()
                    // Swap-paced loop: this call's start time, right after
                    // the previous blocking swap, stands in for the VSync.
                    nativeDrawFrame(if (raSwapLoopApplied) System.nanoTime()
                        else if (displaySyncApplied) latestVsyncFrameNs else 0L)
                    a12NativeUs = (SystemClock.elapsedRealtimeNanos() - beginNativeNs) / 1000L
                    if (nativeIsPlaying()) LaunchBoost.frame(a12NativeUs * 1000L)
                    // Notify the existing AudioTrack worker that libretro
                    // may have produced samples. Never block GL on audio.
                    if (audioRunning.get() && nativeIsPlaying() &&
                        audioFrameSignal.availablePermits() == 0
                    ) audioFrameSignal.release()
                    // A cart just went in: Android takes its launch now, not
                    // at the next 100 ms pulse (3.2 perf).
                    if (nativeLaunchWaiting() && launchSoonPosted.compareAndSet(false, true)) {
                        uiHandler.post(launchSoon)
                    }
                    // Drain on the render thread for frame-accurate insert/eject clicks.
                    var kind = nativePollCartSfx()
                    while (kind != 0) {
                        cartSounds.play(kind, nativeVolumePercent().coerceIn(0, 100) / 100f)
                        kind = nativePollCartSfx()
                    }
                } else {
                    GLES20.glClearColor(0f, 0f, 0f, 1f)
                    GLES20.glClear(GLES20.GL_COLOR_BUFFER_BIT)
                }
                // RetroArch's GPU Hard Sync in the swap-paced loop: queue only
                // a finished picture, so the compositor never waits on our GPU.
                if (raSwapLoopApplied) GLES20.glFinish()
                // Beta9: record the ID of the frame swapped AFTER this
                // callback and query earlier EGL presentation timestamps.
                // Driver can report unsupported; no rendering changes.
                if (ready && displaySyncApplied && nativeIsPlaying()) {
                    nativeEglPresentationTick(pressedNs)
                }
                // Diagnostic-only. EGL swaps after this callback returns:
                // callback gaps are not true presentation timestamps.
                if (ready && nativeIsPlaying()) {
                    if (probeStartNs == 0L) probeStartNs = a12StartedNs
                    var correlationGlGapUs = 0L
                    if (lastDrawNs != 0L) {
                        val gapUs = (a12StartedNs - lastDrawNs) / 1000L
                        correlationGlGapUs = gapUs
                        gapUsMax = maxOf(gapUsMax, gapUs)
                        if (gapUs > 25_000L) gapOver25ms++
                        if (gapUs > 40_000L) gapOver40ms++
                    }
                    lastDrawNs = a12StartedNs
                    glPacingCorrelation.record(correlationGlGapUs, a12NativeUs,
                        if (displaySyncApplied) latestVsyncSequence else 0L)
                    callbacks++
                    nativeUsMax = maxOf(nativeUsMax, a12NativeUs)
                    if (a12NativeUs > 16_667L) nativeOver16ms++
                    if (a12NativeUs > 33_333L) nativeOver33ms++
                    val spanNs = SystemClock.elapsedRealtimeNanos() - probeStartNs
                    if (spanNs >= 5_000_000_000L) {
                        val fpsX10 = callbacks.toLong() * 10_000_000_000L / spanNs
                        SlotLog.i(TAG, "GL callback pacing: callbacks=$callbacks fps_x10=$fpsX10 " +
                            "gap_over_25ms=$gapOver25ms gap_over_40ms=$gapOver40ms " +
                            "gap_us_max=$gapUsMax native_us_max=$nativeUsMax " +
                            "native_over_16ms=$nativeOver16ms native_over_33ms=$nativeOver33ms " +
                            "vsync_gl_age_mean_us=${if (vsyncAgeCount > 0) vsyncAgeTotalUs / vsyncAgeCount else -1} " +
                            "vsync_gl_age_max_us=$vsyncAgeMaxUs " +
                            "early_pcm_wakes_5s=${earlyPcmWakes.getAndSet(0)}")
                        val frameCorrelation = glPacingCorrelation.snapshotAndReset()
                        SlotLog.i(TAG, "GL vsync correlation: scheduler=ui " +
                            "ui_vsync_callbacks=${uiVsyncCallbacks.getAndSet(0L)} " +
                            "ui_vsync_over25=${uiVsyncOver25ms.getAndSet(0L)} " +
                            "ui_vsync_over40=${uiVsyncOver40ms.getAndSet(0L)} " +
                            "gl_gap_over25=${frameCorrelation.slowGaps} " +
                            "gl_gap_prior_native_over16=${frameCorrelation.slowGapsAfterExpensiveNative} " +
                            "gl_gap_prior_native_normal=${frameCorrelation.slowGapsAfterNormalNative} " +
                            "gl_gap_current_native_over16=${frameCorrelation.slowGapsWithExpensiveCurrentNative} " +
                            "gl_reused_vsync=${frameCorrelation.glCallbacksWithRepeatedVsync} " +
                            "ui_vsync_without_gl=${frameCorrelation.vsyncCallbacksWithoutGl} " +
                            "not_actual_present_time=true")
                        if (displaySyncApplied) {
                            SlotLog.i(TAG, nativeEglPresentationReport())
                        }
                        probeStartNs = a12StartedNs
                        callbacks = 0
                        gapOver25ms = 0
                        gapOver40ms = 0
                        gapUsMax = 0L
                        nativeUsMax = 0L
                        nativeOver16ms = 0
                        nativeOver33ms = 0
                        vsyncAgeTotalUs = 0L
                        vsyncAgeMaxUs = 0L
                        vsyncAgeCount = 0
                    }
                } else {
                    probeStartNs = 0L
                    lastDrawNs = 0L
                    glPacingCorrelation.reset()
                    uiVsyncCallbacks.getAndSet(0L)
                    uiVsyncOver25ms.getAndSet(0L)
                    uiVsyncOver40ms.getAndSet(0L)
                }
            }
        }
        // Drop the preferences of two beta experiments (controlled-EGL
        // presenter, latch wait), both measured worse than the plain loop.
        getSharedPreferences(PREFS, MODE_PRIVATE).edit()
            .remove("development_presenter").remove("latch_wait_v3").apply()
        view = SlotPresenter(this, renderer)
        val frame = FrameLayout(this)
        frame.addView(view.surfaceView, FrameLayout.LayoutParams(-1, -1))
        shelfStatus = SlotStatusIndicators(this, frame)
        taskIndicators = SlotShelfTaskIndicators(this, frame)
        libraryRefreshIndicator = taskIndicators.library
        autoLabelIndicator = taskIndicators.labels
        // A game now unzipped shows its .zip's label at once (3.2.2).
        CartLabelPaths.carried = { uri -> autoLabelUpdates.add(uri) }
        // There is no Android status view: the native Slot renderer owns all
        // shelf messages and controller hints, even during ROM rescanning.
        performanceHud = TextView(this).apply {
            typeface = SlotUi.font(this@MainActivity)
            textSize = 10.5f
            letterSpacing = .05f
            setTextColor(Color.argb(230, 242, 242, 245))
            // Subtle translucent HUD; keep the game visible behind it.
            setBackgroundColor(Color.argb(166, 23, 22, 25))
            setPadding(10, 5, 10, 5)
            isClickable = false
            isFocusable = false
            visibility = View.GONE
        }
        frame.addView(performanceHud,
            FrameLayout.LayoutParams(-2, -2, Gravity.BOTTOM or Gravity.END).apply {
                rightMargin = (12 * resources.displayMetrics.density).toInt()
                bottomMargin = (12 * resources.displayMetrics.density).toInt()
            })
        raAchievementOverlay = RaAchievementOverlay(this, frame)
        lidCover = LidCover(this) { if (::shelfStatus.isInitialized) shelfStatus else null }
        if (RgRotate.device) {
            // Android's own rotation (Anbernic "Direction follows system")
            // turns a frozen snapshot for 0.35 s over slot.'s cover
            // animation (videos, Siham 2026-11-14). A straight cut (446)
            // still showed slot.'s last frames sideways for 0.2 s: seamless
            // keeps each frame in the orientation it was drawn for.
            window.attributes = window.attributes.apply {
                rotationAnimation = WindowManager.LayoutParams.ROTATION_ANIMATION_SEAMLESS
            }
        }
        showSlotStartupSplash(frame)
        setContentView(frame)
        immersive()
        uiHandler.post(pulse)
        uiHandler.removeCallbacks(rumblePulse)
        uiHandler.post(rumblePulse)
        if (!cleanSignOut) {
            uiHandler.postDelayed({
                SlotToast.makeText(this,
                    "RA sign-out unfinished. Unlocks safe.",
                    Toast.LENGTH_LONG).show()
            }, 800L)
        }
        startRaNetworkWatch()
        startRaSmartCache()
        // Stage BIOS files before the first queued ROM launch, using the same
        // worker that loads ROMs; no race between BIOS import and core startup.
        getSharedPreferences(PREFS, MODE_PRIVATE).getString(BIOS_ROOT, null)
            ?.let { savedBios ->
                val uri = Uri.parse(savedBios)
                if (contentResolver.persistedUriPermissions.any { perm ->
                        perm.uri == uri && perm.isReadPermission
                    }) {
                    importBiosFolder(uri, persistSelection = false)
                } else {
                    SlotLog.w(TAG, "BIOS folder access expired; choose it again")
                }
            }
        val saved = getSharedPreferences(PREFS, MODE_PRIVATE).getString(ROM_ROOT, null)
        if (saved != null) {
            val uri = Uri.parse(saved)
            if (contentResolver.persistedUriPermissions.any {
                    it.uri == uri && it.isReadPermission
                }) {
                if (restoreCachedLibrary(uri)) {
                    // Use the same fast cached boot as before; verify the SAF
                    // tree off-thread behind the splash with no UI delay.
                    scanFolder(uri, quiet = true)
                } else scanFolder(uri)
            } else {
                nativeSetShelfStatus(shelfPermissionExpired)
            }
        } else {
            // The native first-run keycap appears on an empty shelf.
            nativeSetShelfStatus(shelfNone)
        }
        pico8Favourites = Pico8Favourites.watch(this) { syncPico8Favourites() }
        syncPico8Favourites()
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        if (duplicate) return super.onKeyDown(keyCode, event)
        if (RgRotate.lidKey(keyCode, event) && ::lidCover.isInitialized) {
            if (event.repeatCount == 0) {
                // How late Android hands slot. the lid's key (beta43).
                val now = SystemClock.uptimeMillis()
                SlotLog.i(TAG, "Rotate: [$now] lid key down, ${now - event.eventTime} ms after the sensor; lidClosed=${lidCover.closed}")
                lidCover.learnRotation(true)
            }
            // Repeats too: a held lid is shut, even if a release was misread.
            lidCover.close()
            return true
        }
        if (::lidCover.isInitialized && lidCover.closed) {
            // Shut, the Rotate hides its face buttons: one of them means the
            // lid is open again (its own key may have been missed asleep).
            if (event.repeatCount == 0 && RgRotate.opensLid(keyCode, event)) lidCover.open()
            else lidCover.awake()
            lidSwallowed.add(keyCode)
            return true
        }
        SlotBuildBehavior.emulatorButton(keyCode)?.let { button ->
            EmulationDiagnostics.input(keyCode, true, event, button)
            if (event.repeatCount == 0) {
                warmedCandidate.set(null)
                wakeCarouselRender()
                nativeKey(button, true)
            }
            return true
        }
        if (isRetroidSlotKey(keyCode, event) || RgRotate.middleKey(keyCode, event)) {
            // The Retroid's round centre key sends BACK: there it is the
            // slot. button, with the KONKR top key's exact behaviour. So is
            // the RG Rotate's middle (BACK) button. Its round side button
            // (F10) is left to Android, which switches launchers with it.
            if (event.repeatCount == 0) {
                if (RgRotate.middleKey(keyCode, event)) {
                    rotateMiddleDown = true
                    rotateMiddleHeld = false
                    uiHandler.removeCallbacks(rotateMiddleHold)
                    uiHandler.postDelayed(rotateMiddleHold, RgRotate.HOLD_MS)
                }
                EmulationDiagnostics.input(keyCode, true, event, KeyEvent.KEYCODE_BUTTON_MODE)
                warmedCandidate.set(null)
                // Stage the key before waking a dozing shelf: no stale frame.
                nativeKey(KeyEvent.KEYCODE_BUTTON_MODE, true)
                wakeCarouselRender()
            }
            return true
        }
        if (keyCode == KeyEvent.KEYCODE_BACK) {
            onBackPressed()
            return true
        }
        if (keyCode == KeyEvent.KEYCODE_BUTTON_MODE && event.repeatCount == 0) {
            SlotLog.i(TAG, "KONKR MENU BTN_MODE down: Android code=" + keyCode +
                " scan=" + event.scanCode + " device=" + event.deviceId)
        }
        // START / SELECT on the shelf are now rendered by Slot itself.
        // Log any otherwise unrecognized physical key so the KONKR's top-round
        // key can be mapped from real device evidence, not a guessed keycode.
        if (!readsKey(keyCode)) {
            if (event.repeatCount == 0) {
                SlotLog.i(TAG, "Unmapped hardware key down: code=" + keyCode +
                    " name=" + KeyEvent.keyCodeToString(keyCode) +
                    " device=" + event.deviceId + " scan=" + event.scanCode)
            }
            return super.onKeyDown(keyCode, event)
        }
        if (event.repeatCount == 0) {
            EmulationDiagnostics.input(keyCode, true, event, keyCode)
            warmedCandidate.set(null)
            wakeCarouselRender()
            sendPadButton(event, keyCode, true)
        }
        return true
    }

    /** Keys slot. reads: its own, plus any gamepad button a controller may
     *  send instead (C, Z, 1-16...), which Settings > Controls can map. */
    internal var screenKeptOn = false

    /** A game running (not paused, not under the closed RG Rotate's cover)
     *  keeps the screen on: a cut-scene or a slow puzzle without a press no
     *  longer sends the console to sleep (Siham, 2026-11-14). Menus and the
     *  shelf keep Android's own screen timeout. */
    internal fun keepScreenOn(on: Boolean) {
        if (on == screenKeptOn) return
        screenKeptOn = on
        if (on) window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        else window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        if (duplicate) return
        setIntent(intent)
        // Brought back as the Home app (Home, or the RG Rotate's side
        // button): no transition. Up to Android 13 only: Android 14 can't
        // apply it between apps, and it replaced the full-screen scale-up
        // slot.'s way back from an Android game asks for, so Android slid
        // slot. in again (RPC, 3.5.0-beta25 to beta34, Siham 2026-12-12).
        if (android.os.Build.VERSION.SDK_INT < 34 &&
            (intent.hasCategory(Intent.CATEGORY_HOME) || intent.getBooleanExtra(SlotHome.EXTRA_HOME, false))) {
            @Suppress("DEPRECATION")
            overridePendingTransition(0, 0)
            SlotLog.i(TAG, "Back as Home: no transition")
        }
        // RG Rotate: holding the middle button sends Android Home, which
        // brings back slot. (the home app). That hold is the slot. button's.
        // slot.'s own way back from an Android game isn't a Home press.
        val home = (intent.hasCategory(Intent.CATEGORY_HOME) ||
            intent.getBooleanExtra(SlotHome.EXTRA_HOME, false)) &&
            !intent.getBooleanExtra(AndroidGames.EXTRA_BACK, false)
        if (rotateMiddleDown && home) {
            rotateMiddleDown = false
            uiHandler.removeCallbacks(rotateMiddleHold)
            if (!rotateMiddleHeld) nativeSlotButtonReleased(true)
            rotateMiddleHeld = false
        } else if (home && !RgRotate.device && retroidController() && nativeIsPlaying()) {
            // Retroid: the firmware turns a double press of the round centre
            // key into Android's Home (one press is BACK, the slot. button).
            // With slot. as the home app that Home comes back here while a
            // game plays: it is the slot. button's double press, Save States
            // (measured on the Retroid Pocket Classic, 2026-12-06). Home has
            // paused slot. on its way, so only a game being loaded counts.
            SlotLog.i(TAG, "Retroid: centre key double press (Home), Save States")
            nativeRetroidHome()
            wakeCarouselRender()
        }
    }

    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        if (duplicate) return true
        if (::lidCover.isInitialized && lidCover.closed) {
            lidCover.awake()
            return true
        }
        sendTouch(event)
        return super.dispatchTouchEvent(event)
    }

    /** Two fingers on the carousel (beta17): held still, Cart Studio;
     *  swiped down, the game is hidden; swiped up soon after, shown again.
     *  The native side acts only on the idle carousel. */
    internal var twoDownAt = 0L
    internal var twoStart = FloatArray(4)
    internal var twoMoved = 0f
    internal var twoDy = 0f
    internal var twoFired = false
    internal val twoHold = Runnable {
        if (twoDownAt != 0L && !twoFired && twoMoved < twoSlop()) {
            twoFired = true
            nativeTwoFingers(1)
            wakeCarouselRender()
        }
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (duplicate) return
        if (hasFocus && ::view.isInitialized) {
            requestUnbufferedJoystick()
            if (pendingUpdateInstall.hasPending) uiHandler.post { maybeOpenUpdateInstaller() }
        }
    }

    // A D-pad reporting as a hat (ABS_HAT0X/Y) reaches Android as joystick
    // motion, which the framework only turns into DPAD keys afterwards.
    // RetroArch reads the hat axes itself: so does slot., with no detour.
    override fun onGenericMotionEvent(event: MotionEvent): Boolean {
        if (duplicate) return super.onGenericMotionEvent(event)
        val device = event.device
        if (event.action != MotionEvent.ACTION_MOVE ||
            !event.isFromSource(InputDevice.SOURCE_JOYSTICK) ||
            device == null
        ) return super.onGenericMotionEvent(event)
        pollAnalogTriggers(event, device)
        pollAnalogSticks(event, device)
        if (device.getMotionRange(MotionEvent.AXIS_HAT_X) == null) {
            return super.onGenericMotionEvent(event)
        }
        fun axis(value: Float) = if (value <= -0.5f) -1 else if (value >= 0.5f) 1 else 0
        val x = axis(event.getAxisValue(MotionEvent.AXIS_HAT_X))
        val y = axis(event.getAxisValue(MotionEvent.AXIS_HAT_Y))
        val hat = hats.getOrPut(event.deviceId) { IntArray(2) }
        val hatX = hat[0]
        val hatY = hat[1]
        if (x != hatX || y != hatY) {
            EmulationDiagnostics.hat(event, (x != 0 && x != hatX) || (y != 0 && y != hatY))
            warmedCandidate.set(null)
            wakeCarouselRender()
            if (x != hatX) {
                if (hatX < 0) sendKey(event, KeyEvent.KEYCODE_DPAD_LEFT, false)
                if (hatX > 0) sendKey(event, KeyEvent.KEYCODE_DPAD_RIGHT, false)
                if (x < 0) sendKey(event, KeyEvent.KEYCODE_DPAD_LEFT, true)
                if (x > 0) sendKey(event, KeyEvent.KEYCODE_DPAD_RIGHT, true)
                hat[0] = x
            }
            if (y != hatY) {
                if (hatY < 0) sendKey(event, KeyEvent.KEYCODE_DPAD_UP, false)
                if (hatY > 0) sendKey(event, KeyEvent.KEYCODE_DPAD_DOWN, false)
                if (y < 0) sendKey(event, KeyEvent.KEYCODE_DPAD_UP, true)
                if (y > 0) sendKey(event, KeyEvent.KEYCODE_DPAD_DOWN, true)
                hat[1] = y
            }
        }
        // A stick on the same device still goes through Android's own
        // stick-to-DPAD conversion; the hat state above is idempotent.
        // That conversion only releases a direction once it sees the stick
        // back under the threshold, so the first event after a move is
        // forwarded too, or the direction stays held.
        val stickMoved = Math.abs(event.getAxisValue(MotionEvent.AXIS_X)) >= 0.5f ||
            Math.abs(event.getAxisValue(MotionEvent.AXIS_Y)) >= 0.5f
        val forward = stickMoved || stickForwarded
        stickForwarded = stickMoved
        return if (forward) super.onGenericMotionEvent(event) else true
    }

    override fun onKeyUp(keyCode: Int, event: KeyEvent): Boolean {
        if (duplicate) return super.onKeyUp(keyCode, event)
        if (RgRotate.lidKey(keyCode, event) && ::lidCover.isInitialized) {
            // Android cancels the held lid key when slot. loses focus (the
            // lock screen taking over at sleep): that release is not the
            // lid opening (2.4.0-menus9 on Siham's Rotate, 2026-11-14).
            if (event.isCanceled) {
                SlotLog.i(TAG, "Rotate: canceled lid release ignored, still closed")
                return true
            }
            val now = SystemClock.uptimeMillis()
            SlotLog.i(TAG, "Rotate: [$now] lid key up, ${now - event.eventTime} ms after the sensor")
            lidCover.open()
            lidCover.learnRotation(false)
            return true
        }
        if (lidSwallowed.remove(keyCode)) return true
        SlotBuildBehavior.emulatorButton(keyCode)?.let { button ->
            EmulationDiagnostics.input(keyCode, false, event, button)
            warmedCandidate.set(null)
            wakeCarouselRender()
            nativeKey(button, false)
            return true
        }
        if (isRetroidSlotKey(keyCode, event) || RgRotate.middleKey(keyCode, event)) {
            EmulationDiagnostics.input(keyCode, false, event, KeyEvent.KEYCODE_BUTTON_MODE)
            warmedCandidate.set(null)
            wakeCarouselRender()
            val middle = RgRotate.middleKey(keyCode, event)
            if (middle) {
                rotateMiddleDown = false
                uiHandler.removeCallbacks(rotateMiddleHold)
                // Already ejected by the hold: the release is nothing more.
                if (rotateMiddleHeld) {
                    rotateMiddleHeld = false
                    return true
                }
            }
            if (event.isCanceled) {
                // The system took a long press (RG Rotate): no tap. The
                // middle button's is the slot. button held: eject.
                nativeSlotButtonReleased(middle)
            } else {
                nativeKey(KeyEvent.KEYCODE_BUTTON_MODE, false)
            }
            return true
        }
        if (keyCode == KeyEvent.KEYCODE_BACK) return true
        if (keyCode == KeyEvent.KEYCODE_BUTTON_MODE) {
            SlotLog.i(TAG, "KONKR MENU BTN_MODE up: Android code=" + keyCode)
        }
        if (!readsKey(keyCode)) return super.onKeyUp(keyCode, event)
        EmulationDiagnostics.input(keyCode, false, event, keyCode)
        warmedCandidate.set(null)
        wakeCarouselRender()
        sendPadButton(event, keyCode, false)
        return true
    }

    @Deprecated("Android 12 back key")
    override fun onBackPressed() {
        if (duplicate) return
        warmedCandidate.set(null)
        wakeCarouselRender()
        if (nativeIsPlaying()) {
            nativeExitGame()
        } else {
            nativeKey(KeyEvent.KEYCODE_BUTTON_B, true)
            nativeKey(KeyEvent.KEYCODE_BUTTON_B, false)
        }
    }

    internal enum class SharedGbaChoice { MGBA, GPSP, CANCEL }

    internal enum class CoreStateChoice { EXISTING, SHARED, CANCEL }

    internal val labelsAfterFolder = Runnable { startAutoCartLabels() }

    internal var pendingStudioPictureUri: String? = null

    @Deprecated("Android 12 SAF activity result")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (duplicate) return
        if (requestCode == SlotFolder.REQUEST) {
            wakeCarouselRender()
            slotFolder.picked(resultCode, data)
            return
        }
        if (requestCode == LogExport.REQUEST) {
            nativeExternalReturn()
            wakeCarouselRender()
            val uri = data?.data
            if (resultCode == RESULT_OK && uri != null) {
                LogExport.write(this, uri, nativeJournal()) { saved ->
                    if (!isDestroyed) SlotToast.makeText(this,
                        if (saved) "Logs saved." else "Couldn't save the logs.",
                        Toast.LENGTH_SHORT).show()
                }
            }
            return
        }
        if (requestCode in setOf(FOLDER_REQUEST, BIOS_REQUEST, SAVE_REQUEST, STATE_REQUEST,
                WALLPAPER_REQUEST, LABEL_REQUEST, STUDIO_PICTURE_REQUEST)) {
            // A ROM or BIOS folder chosen: back to the shelf, to see it fill.
            // Cancelled, or any other picker: back to its menu row.
            val chosen = resultCode == RESULT_OK && data?.data != null
            if (chosen && (requestCode == FOLDER_REQUEST || requestCode == BIOS_REQUEST)) nativeExternalClose()
            else nativeExternalReturn()
            wakeCarouselRender()
        }
        if (requestCode == STUDIO_PICTURE_REQUEST) {
            val cart = pendingStudioPictureUri
            pendingStudioPictureUri = null
            val picture = data?.data
            if (cart != null) {
                if (resultCode == RESULT_OK && picture != null) studioPicture(cart, picture)
                else nativeStudioArt(cart, null, null, 2, "")
            }
            return
        }
        if (requestCode == LABEL_REQUEST) {
            val selected = pendingCartLabelUri
            pendingCartLabelUri = null
            if (resultCode == RESULT_OK && selected != null) {
                data?.data?.let { importCartLabel(it, selected) }
            }
            return
        }
        if (requestCode == WALLPAPER_REQUEST) {
            if (resultCode == RESULT_OK) data?.data?.let { importVisualFile(requestCode, it) }
            return
        }
        if (requestCode == FOLDER_REQUEST && (resultCode != RESULT_OK || data?.data == null)) {
            romm.folderCancelled()
        }
        if (requestCode !in setOf(FOLDER_REQUEST, BIOS_REQUEST,
                SAVE_REQUEST, STATE_REQUEST) || resultCode != RESULT_OK) return
        val uri = data?.data ?: return
        try {
            val writable = requestCode == SAVE_REQUEST || requestCode == STATE_REQUEST ||
                requestCode == FOLDER_REQUEST
            val flags = if (writable) {
                Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
            } else {
                Intent.FLAG_GRANT_READ_URI_PERMISSION
            }
            try {
                contentResolver.takePersistableUriPermission(uri, flags)
            } catch (error: SecurityException) {
                // A ROM folder Android only lets slot. read still plays.
                if (requestCode != FOLDER_REQUEST) throw error
                contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            when (requestCode) {
                FOLDER_REQUEST -> {
                    val prefs = getSharedPreferences(PREFS, MODE_PRIVATE)
                    val firstRomFolder = !prefs.contains(ROM_ROOT)
                    val same = prefs.getString(ROM_ROOT, null) == uri.toString()
                    prefs.edit().putString(ROM_ROOT, uri.toString()).apply()
                    // The same folder chosen again for RomM: only the right
                    // to write changed, the shelf stays as it is.
                    val forRomm = romm.folderChosen()
                    // From RomM the folder is often still empty: its own
                    // "games added" message speaks once the downloads land.
                    if (!(same && forRomm)) scanFolder(uri, quiet = forRomm, shown = true)
                    // A read-only folder may just have received write access:
                    // import already queued Splore favourites without a restart.
                    syncPico8Favourites()
                    // A slot folder's BIOS folder follows; a new installation
                    // is never asked (3.0.1-beta12).
                    if (firstRomFolder && !forRomm && !prefs.contains(BIOS_ROOT))
                        uiHandler.post { suggestBiosFolder() }
                }
                BIOS_REQUEST -> importBiosFolder(uri, persistSelection = true)
                SAVE_REQUEST, STATE_REQUEST -> {
                    val key = if (requestCode == SAVE_REQUEST) SAVE_ROOT else STATE_ROOT
                    getSharedPreferences(PREFS, MODE_PRIVATE).edit()
                        .putString(key, uri.toString()).apply()
                    val states = requestCode == STATE_REQUEST
                    val kind = if (states) "Save State" else "Save"
                    SlotToast.makeText(this,
                        "Folder chosen. Copying ${if (states) "states" else "saves"}…",
                        Toast.LENGTH_LONG).show()
                    transferToFolder(uri, states)
                }
            }
        } catch (error: SecurityException) {
            if (requestCode == FOLDER_REQUEST) {
                nativeSetShelfStatus(shelfPermissionError)
            } else {
                SlotToast.makeText(this, "Can't access folder. Select it again.", Toast.LENGTH_LONG).show()
            }
            SlotLog.e(TAG, "Android folder permission error", error)
        }
    }

    override fun onDestroy() {
        if (duplicate) {
            super.onDestroy()
            return
        }
        SlotHome.gone(this)
        if (::lidCover.isInitialized) lidCover.onDestroy()
        getSystemService(InputManager::class.java)?.unregisterInputDeviceListener(controllerListener)
        releaseLinkMulticast()
        releaseShareMulticast()
        Choreographer.getInstance().removeFrameCallback(vsyncCallback)
        raConnectivity?.let { manager ->
            try { manager.unregisterNetworkCallback(raConnectivityCallback) }
            catch (_: Exception) { /* Callback may have already been removed. */ }
        }
        raConnectivity = null
        scanSerial.incrementAndGet()
        pendingLibraryIndex = null
        if (::libraryRefreshIndicator.isInitialized) libraryRefreshIndicator.hide()
        scanner.shutdownNow()
        pico8Favourites?.stopWatching()
        pico8Worker.shutdownNow()
        raLoginWorker.shutdownNow()
        raSmartWorker.shutdownNow()
        gameLoader.shutdownNow()
        // A save's copy under way finishes: never cut in the middle.
        saveExports.shutdown()
        romWarmWorker.shutdownNow()
        autoLabelsWorker.shutdownNow()
        androidGamesWorker.shutdownNow()
        uiHandler.removeCallbacks(pulse)
        uiHandler.removeCallbacks(rumblePulse)
        stopRumble()
        synchronized(raSmartForeground) { raSmartForeground.notifyAll() }
        if (::raAchievementOverlay.isInitialized) raAchievementOverlay.destroy()
        if (::shelfStatus.isInitialized) shelfStatus.close()
        stopAudio()
        if (::view.isInitialized) view.close()
        cartSounds.release()
        super.onDestroy()
    }

    /** Paused by the Home Android sends for the RG Rotate's held middle
     *  button, which slot. (the home app) answers itself: no suspend, the
     *  eject carries on as smoothly as SELECT + START. */
    internal var homeHoldPause = false

    override fun onPause() {
        if (duplicate) {
            super.onPause()
            return
        }
        inFront = false
        stopRumble()
        // The same Home after the centre button brought slot. back from an
        // Android game (SlotModeService has it then): the eject goes on.
        val centreHome = RgRotate.device && !rotateMiddleDown && AndroidGames.rotateCentreHome()
        if (centreHome) {
            // Android sends it only for the button held half a second: the
            // slot. button held, Slot Cap Hold decides (as the KONKR Pocket
            // Advance's MODE held, Siham 2026-12-11; 3.5.0-rc1).
            AndroidGames.closeOnReturn = AndroidGames.holdCloses
        }
        if (RgRotate.device && rotateMiddleDown || centreHome) {
            homeHoldPause = true
            SlotLog.i(TAG, "Rotate: middle button Home${if (centreHome) " after an Android game" else ""}; light pause")
            super.onPause()
            return
        }
        suspendForPause()
        uiHandler.removeCallbacks(slotFolderPush)
        slotFolder.sync(pull = false)
        super.onPause()
    }

    override fun onStop() {
        if (duplicate) {
            super.onStop()
            return
        }
        // Home really took slot. away: the suspend the light pause skipped.
        if (homeHoldPause) {
            homeHoldPause = false
            suspendForPause()
        }
        super.onStop()
    }

    internal fun suspendForPause() {
        resumed = false
        warmedCandidate.set(null)
        uiHandler.removeCallbacks(pulse)
        uiHandler.removeCallbacks(rumblePulse)
        stopRumble()
        stopSensors()
        carouselDozing = false
        // Rust nativeSuspend aborts discovery/linked play; never keep a
        // multicast lock across Android background sleep.
        releaseLinkMulticast()
        releaseShareMulticast()
        if (::shelfStatus.isInitialized) shelfStatus.onPause()
        if (::autoLabelIndicator.isInitialized) autoLabelIndicator.hide()
        Choreographer.getInstance().removeFrameCallback(vsyncCallback)
        if (displaySyncApplied) {
            view.renderMode = GLSurfaceView.RENDERMODE_CONTINUOUSLY
            displaySyncApplied = false
            raSwapLoopApplied = false
        }
        stopAudio()
        cartSounds.pause()
        // Preserve SRAM and automatic resume state while the GL context is still current.
        val complete = CountDownLatch(1)
        view.queueEvent { try { nativeSuspend() } finally { complete.countDown() } }
        try {
            if (!complete.await(2, TimeUnit.SECONDS)) SlotLog.w(TAG, "Suspend save timed out")
        } catch (_: InterruptedException) {
            Thread.currentThread().interrupt()
        }
        view.onPause()
        // The final SRAM write above can enqueue a RetroArch/Sync export.
        drainPendingSaveFlush()
        analogTriggers.reset()
        deviceAxisMasks.clear()
        lastSticks.clear()
        nativeResetInput()
    }

    internal var slotFolderPullDeferred = false
    private var slotFolderResumedBefore = false

    override fun onResume() {
        super.onResume()
        if (duplicate) return
        inFront = true
        reportTouchscreen()
        if (updateAfterPermission) {
            updateAfterPermission = false
            if (packageManager.canRequestPackageInstalls()) {
                uiHandler.post { installUpdate() }
            }
        }
        if (homeHoldPause) {
            homeHoldPause = false
            if (::lidCover.isInitialized) lidCover.onResume()
            wakeCarouselRender()
            immersive()
            if (pendingUpdateInstall.hasPending) uiHandler.post { maybeOpenUpdateInstaller() }
            return
        }
        // Back from an Android game: its cart comes out.
        val fromAndroidGame = AndroidGames.playing != null
        androidGameReturned()
        AppsCatalog.open = null
        if (returnFromSlotChild) {
            // Release the external-page guard, retaining the menu and its row.
            returnFromSlotChild = false
            nativeExternalReturn()
        }
        resumed = true
        // The slot. folder: what another handheld changed comes in (B2),
        // out of a game only.
        uiHandler.removeCallbacks(slotFolderPush)
        val canPullFolder = nativeCanRefreshLibrary()
        if (!slotFolderResumedBefore) {
            // APPS' list and icons ready before it first opens, once the
            // start is over; none while a game plays (AppsCatalog).
            uiHandler.postDelayed({ if (!isDestroyed) AppsCatalog.refresh(this) }, 10_000L)
            // At the start, the copy both ways begins at once: the games'
            // saves, states and settings never touch the shelf, and the rest
            // waits for the shelf (queueSecondary). The first game waited
            // for it to start once the shelf was up (3.4.0-beta4, KPA: 1.7 s).
            slotFolderPullDeferred = false
            slotFolder.sync(pull = true)
        } else if (fromAndroidGame) {
            // An Android game changes none of slot.'s files, and this
            // handheld was in use all along (3.5.0-beta11).
        } else if (slotFolder.pulledWithin(FOLDER_PULL_GAP_MS)) {
            // Back from a sleep or another app soon after the last copy
            // both ways: what this handheld changed went at the pause, and
            // another one can hardly have played since (3.5.0-beta11).
        } else {
            slotFolderPullDeferred = !canPullFolder
            slotFolder.sync(pull = canPullFolder)
        }
        slotFolderResumedBefore = true
        bench.maybeStart()
        // Controllers may have come or gone while slot. was away.
        pushControllers()
        publishSensors()
        publishDisplayRefresh()
        synchronized(raSmartForeground) { raSmartForeground.notifyAll() }
        carouselDozing = false
        view.renderMode = GLSurfaceView.RENDERMODE_CONTINUOUSLY
        uiHandler.removeCallbacks(pulse)
        uiHandler.removeCallbacks(rumblePulse)
        stopRumble()
        uiHandler.post(pulse)
        uiHandler.removeCallbacks(rumblePulse)
        uiHandler.post(rumblePulse)
        if (::shelfStatus.isInitialized) shelfStatus.onResume()
        if (::lidCover.isInitialized) lidCover.onResume()
        // Android's quick settings may return without a fresh onAvailable().
        // Waking a retry is safe even when no network is present.
        nativeRaNetworkAvailable()
        if (RaAccount.configuredUser(filesDir) != null) {
            nativeRaAccountConfigured()
            startRaSmartCache()
        }
        startAutoCartLabels()
        refreshAndroidGames()
        pushAndroidStatus()
        slotUpdater.onForeground()
        lastStatusPoll = -15000L
        cartSounds.resume()
        view.onResume()
        view.queueEvent { nativePresentationResume() }
        wakeCarouselRender()
        updateDisplaySyncMode()
        immersive()
        if (pendingUpdateInstall.hasPending) uiHandler.post { maybeOpenUpdateInstaller() }
    }

    internal fun immersive() {
        @Suppress("DEPRECATION")
        window.decorView.systemUiVisibility = (
            View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY or
            View.SYSTEM_UI_FLAG_FULLSCREEN or
            View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or
            View.SYSTEM_UI_FLAG_LAYOUT_STABLE or
            View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN or
            View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
        )
    }
}
