package fyi.slot.konkr

import android.content.Context
import android.net.Uri
import android.os.SystemClock
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import android.widget.Toast
import fyi.slot.konkr.MainActivity.Companion.PREFS
import fyi.slot.konkr.MainActivity.Companion.SAVE_ROOT
import fyi.slot.konkr.MainActivity.Companion.SHARE_GBA_SAVES
import fyi.slot.konkr.MainActivity.Companion.STATE_ROOT
import fyi.slot.konkr.MainActivity.Companion.TAG
import fyi.slot.konkr.MainActivity.CoreStateChoice
import fyi.slot.konkr.MainActivity.SharedGbaChoice
import java.io.File
import java.util.ArrayDeque
import java.util.Locale

/* Starting a game: the launch the engine asks for, read from the Storage Access Framework. */

/** The cart's launch request, taken on the main thread: at the 100 ms
 *  pulse, and at once when the GL thread sees one waiting after its
 *  frame (3.2 perf, launchSoon). Saves to copy go first, as before. */
internal fun MainActivity.pollLaunch() {
    drainPendingSaveFlush()
    val request = nativePollLaunchUri()
    // An Android game: Android starts it (MainAndroidGames).
    if (request != null && AndroidGames.isGame(request)) {
        startAndroidGame(request)
        return
    }
    if (request != null) {
        raLaunchPending = true
        raLaunchRequestedAt = SystemClock.elapsedRealtime()
        raPendingGameNotice = null
        loadGameFromSaf(request)
    }
}

internal fun MainActivity.loadGameFromSaf(rawUri: String) {
    val uri = try { Uri.parse(rawUri) } catch (_: Exception) {
        nativeGameError(rawUri, "Invalid ROM URI")
        return
    }
    val queuedAt = SystemClock.elapsedRealtime()
    // Its warm copy, when one is under way, goes on for this launch.
    RomWarmCache.launching.set(rawUri)
    LaunchBoost.loadUp()
    gameLoader.execute {
        LaunchBoost.join(this@loadGameFromSaf)
        LaunchBoost.loadUp()
        val launchStart = SystemClock.elapsedRealtime()
        val queueWait = launchStart - queuedAt
        if (queueWait > 20) {
            SlotLog.i(TAG, "Slot launch queue delay: ${queueWait}ms (waiting for the game loader)")
        }
        // Which step failed, for the message on screen (runtime.rs).
        var step = "rom"
        try {
            // Document-provider IDs may contain the complete tree path:
            // keep only the terminal basename before using it for a
            // RetroArch save target, never a provider path or colon prefix.
            // A Neo Geo game found both as a set (.zip) and as a .neo is
            // one cart, its .zip's (Siham 2026-11-28): on Geolith the
            // .neo is read, everything else stays the cart's.
            val twin = if (rawUri != Systems.SPLORE_URI && nativeCoreForUri(rawUri) == "geolith")
                nativeTwinUri(rawUri).takeIf { it.isNotEmpty() }?.let { text ->
                    try { Uri.parse(text) } catch (_: Exception) { null }
                } else null
            val source = twin ?: uri
            val name = source.lastPathSegment.orEmpty().substringAfterLast('/')
            // SAF ZIPs contain an actual cartridge, not a libretro ZIP
            // input. Inspect the embedded extension before selecting a
            // core, a save target or a private cache extension.
            val splore = rawUri == Systems.SPLORE_URI
            // A Neo Geo set is the whole ZIP: on its shelf FinalBurn Neo
            // plays it (the native side imposes it), else its first chip
            // names it.
            val neoGeoSet = !splore && RomSource.isContainer(name) &&
                nativeCoreForUri(rawUri) == "fbneo"
            val inspectAt = SystemClock.elapsedRealtime()
            // A ZIP whose cartridge is already in the ROM cache isn't
            // opened again to learn its type (3.2 perf): its type was
            // noted beside the cache the first time.
            val romDir = File(cacheDir, "rom-cache")
            val zipNote = File(romDir, GameKeys.digest(rawUri) + ".type")
            val noted = if (!splore && !neoGeoSet && RomSource.isContainer(name)) try {
                zipNote.takeIf { it.isFile }?.readText()?.trim()?.takeIf {
                    it in Systems.ROM_EXTENSIONS &&
                        Systems.platformFor(it) != Systems.PSX &&
                        File(romDir, GameKeys.digest(rawUri) + ".$it").let { cached ->
                            cached.isFile && cached.length() >= Systems.minRomBytes(it)
                        }
                }
            } catch (_: java.io.IOException) { null } else null
            val ext = if (splore) "p8" else if (neoGeoSet) Systems.NEOGEO_SET
            else if (noted != null) noted else if (RomSource.isContainer(name)) {
                try {
                    contentResolver.openInputStream(source)?.use { input ->
                        RomSource.inspect(input, name).extension
                    }?.also { found ->
                        try { romDir.mkdirs(); zipNote.writeText(found) } catch (_: java.io.IOException) { }
                    } ?: error("Cannot inspect cartridge ZIP")
                } catch (_: RomSource.NeoGeoSet) { Systems.NEOGEO_SET }
            } else name.substringAfterLast('.', "").lowercase(java.util.Locale.ROOT)
            require(ext in Systems.ROM_EXTENSIONS || ext == Systems.NEOGEO_SET) { "Unsupported ROM type" }
            require(!(RomSource.isContainer(name) && Systems.platformFor(ext) == Systems.PSX)) {
                "PlayStation discs must be extracted from ZIP archives"
            }
            // Saves, states and the cache by the game's portable name
            // (slot. 2.5), its files from 2.4 carried over first.
            val digest = GameKeys.digest(rawUri)
            val carryAt = SystemClock.elapsedRealtime()
            // The 2.4 names carried over once per game (3.2 perf): the
            // Saves folder isn't listed at every launch any more.
            val carried = File(noBackupFilesDir, "carried/$digest")
            if (!carried.isFile &&
                GameKeys.carryGameFiles(File(filesDir, "Saves"), GameKeys.legacyDigest(rawUri), digest)) {
                try { carried.parentFile?.mkdirs(); carried.createNewFile() } catch (_: java.io.IOException) { }
            }
            val copyAt = SystemClock.elapsedRealtime()
            val dir = File(cacheDir, "rom-cache").apply { mkdirs() }
            val isPsx = Systems.platformFor(ext) == Systems.PSX
            val isPsxMulti = ext == "cue" || ext == "m3u"
            val target: File = if (isPsxMulti) {
                val discDir = File(dir, digest)
                PsxDiscCache.trim(dir, discDir)
                val (staged, wroteAny) = stagePsxMultiDisc(this@loadGameFromSaf, source, dir, digest, name)
                RomWarmCache.launching.compareAndSet(rawUri, null)
                RomWarmCache.played(discDir)
                RomWarmCache.played(staged)
                if (wroteAny) PsxDiscCache.trim(dir, discDir)
                staged
            } else if (isPsx) {
                val single = File(dir, "$digest.$ext")
                PsxDiscCache.trim(dir, single)
                val sourceSize = querySafSize(this@loadGameFromSaf, source)
                var wrote = false
                if (!single.isFile || single.length() < Systems.minRomBytes(ext) ||
                    (sourceSize > 0L && single.length() != sourceSize)) {
                    val temp = File(dir, "$digest.tmp")
                    try {
                        contentResolver.openInputStream(source)?.use { input ->
                            streamToFile(input, temp, RomSource.maxRomBytes(ext), Systems.minRomBytes(ext))
                        } ?: error("Cannot read this disc")
                        check(temp.renameTo(single)) { "Cannot cache disc" }
                        wrote = true
                    } finally { temp.delete() }
                }
                RomWarmCache.launching.compareAndSet(rawUri, null)
                RomWarmCache.played(single)
                if (wrote) PsxDiscCache.trim(dir, single)
                single
            } else {
                val cart = File(dir, "$digest.$ext")
                // Always open via Android SAF; no assumptions about physical filesystem paths.
                // A warm copy of this ROM under way is waited for, not made twice.
                // Splore is no file: PICO-8 opens it with -splore, and the
                // cart it is given only names it.
                if (splore && !cart.isFile) cart.writeText(Systems.SPLORE_CART)
                if (twin == null && (!cart.isFile || cart.length() < Systems.minRomBytes(ext))) RomWarmCache.awaitCopy(rawUri, cart)
                if (!cart.isFile || cart.length() < Systems.minRomBytes(ext)) {
                    val temp = File(dir, "$digest.tmp")
                    try {
                        if (ext == Systems.NEOGEO_SET) contentResolver.openInputStream(source)?.use { input ->
                            RomSource.copyNeoGeoSet(input, temp)
                        } ?: error("Cannot read this ROM")
                        else contentResolver.openInputStream(source)?.use { input ->
                            RomSource.useRom(input, name) { raw, embeddedExt ->
                                require(embeddedExt == ext) { "ZIP cartridge type changed" }
                                temp.outputStream().buffered().use { output ->
                                    val buffer = ByteArray(64 * 1024)
                                    var copied = 0L
                                    while (true) {
                                        val n = raw.read(buffer)
                                        if (n < 0) break
                                        copied += n
                                        require(copied <= RomSource.maxRomBytes(ext)) {
                                            "ROM exceeds ${RomSource.maxRomBytes(ext) shr 20} MiB"
                                        }
                                        output.write(buffer, 0, n)
                                    }
                                    require(copied >= Systems.minRomBytes(ext)) { "ROM too small" }
                                }
                            }
                        } ?: error("Cannot read this ROM")
                        check(temp.renameTo(cart)) { "Cannot cache ROM" }
                    } finally { temp.delete() }
                }
                RomWarmCache.launching.compareAndSet(rawUri, null)
                RomWarmCache.played(cart)
                cart
            }
            step = "saves"
            val romReadyAt = SystemClock.elapsedRealtime()
            val savedCore = nativeCoreForUri(rawUri)
            // The native pick when it runs this system, else its default core.
            val core = Systems.coreFolder(savedCore, ext)
            val prefs = getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            val storage = SlotBuildBehavior.storagePolicy(
                packageName,
                prefs.getString(SAVE_ROOT, null),
                prefs.getString(STATE_ROOT, null),
                prefs.getBoolean(SHARE_GBA_SAVES, false)
            )
            val saves = storage.savesRoot?.let(Uri::parse)
            val states = storage.statesRoot?.let(Uri::parse)
            val shared = RetroArchStorage.target(this, rawUri, core, saves, states,
                scannedFileName = if (splore) "Splore.p8" else if (ext == Systems.NEOGEO_SET || twin != null) name
                    else if (RomSource.isContainer(name)) RomSource.archiveSaveFilename(name, ext) else null,
                shareGbaSaves = storage.shareGbaSaves)
            // A save folder that can't be read no longer stops the game
            // (amadeus12, 2026-11-15): it starts with slot.'s own saves,
            // and nothing is copied to the folder this time, so a save
            // there that slot. couldn't read is never overwritten.
            // A save put in the folder outside slot. while slot. would
            // resume its own state: the player chooses (issue #116).
            // A save or state deleted outside slot.: the player says
            // first, put back or deleted everywhere (Siham 2026-11-18).
            // A copy with the slot. folder under way (slot. just came
            // back, the card just went in) finishes first: the game
            // starts from what it brings, and its deletions are known.
            // A whole copy (a folder just chosen) can take minutes: the
            // player is told instead of waiting (beta38). A copy that
            // only writes to the folder isn't waited for.
            // This game's saves still being copied to the RetroArch
            // folders (its last eject): the launch reads them whole.
            // Another game's copy goes on meanwhile (3.2 perf).
            awaitExports(exportKey(shared)).takeIf { it > 20 }?.let {
                SlotLog.i(TAG, "Slot launch waited ${it}ms for ${shared.stem}'s save export")
            }
            slotFolder.copyPercent()?.let { percent ->
                nativeGameError(rawUri, when (percent) {
                    101 -> "say:Preparing your slot. folder…"
                    100 -> "say:Finalizing your slot. folder…"
                    else -> "say:Copying to your slot. folder… $percent%"
                })
                return@execute
            }
            val folderWaitAt = SystemClock.elapsedRealtime()
            val targetMs = folderWaitAt - romReadyAt
            // Only this game's saves, states, cheats and settings are
            // waited for (3.0.1-beta11): the copy takes them first, the
            // other games' follow after the launch. A game whose own
            // files haven't come in doesn't start without them.
            if (slotFolder.launchFilesPending()) {
                val own = setOf(shared.stem, GameKeys.digest(rawUri), GameKeys.legacyDigest(rawUri),
                    GameKeys.key(rawUri), GameKeys.legacyKey(rawUri))
                if (!slotFolder.awaitGameFiles(own, 15_000L)) {
                    SlotLog.w(TAG, "Slot folder still bringing ${shared.stem}'s files: not launched")
                    nativeGameError(rawUri, "say:Still copying this game's saves from your slot. folder. Try again in a moment.")
                    return@execute
                }
            }
            (SystemClock.elapsedRealtime() - folderWaitAt).takeIf { it > 20 }?.let {
                SlotLog.i(TAG, "Slot launch waited ${it}ms for the slot. folder")
            }
            val importAt = SystemClock.elapsedRealtime()
            if (!settleDeletedOutside(shared)) {
                nativeGameError(rawUri, "quiet:Deleted save choice cancelled")
                return@execute
            }
            // Two different saves met in the slot. folder (beta39): the
            // player says which one this game starts from.
            slotFolder.twoSavesFor(shared)?.let { two ->
                val handheldWanted = askTwoSaves(shared.stem, two) ?: run {
                    nativeGameError(rawUri, "quiet:Two saves choice cancelled")
                    return@execute
                }
                val useSetAside = handheldWanted == two.handheldSetAside
                slotFolder.settleTwoSaves(two, useSetAside)
                if (useSetAside) {
                    RetroArchStorage.markFolderSave(filesDir, shared.saveCore, shared.stem)
                    RetroArchStorage.applyFolderSaveMark(filesDir, shared.saveCore, shared.stem,
                        shared.romIdentity, shared.core)
                }
                SlotLog.i(TAG, "Two saves of ${shared.stem}: " +
                    (if (handheldWanted) "this handheld's" else "the folder's") + " chosen")
            }
            var folderChoice: RetroArchStorage.FolderSaveChoice? = null
            val folderFailed = try {
                var importing = true
                var conflictResolved = false
                while (importing) {
                    try {
                        RetroArchStorage.importBeforeLaunch(this@loadGameFromSaf, shared, folderChoice)
                        importing = false
                    } catch (error: RetroArchStorage.FolderSaveChanged) {
                        folderChoice = askFolderSave()
                        if (folderChoice == null) {
                            nativeGameError(rawUri, "Save choice cancelled")
                            return@execute
                        }
                    } catch (error: RetroArchStorage.SaveConflict) {
                        // Asked once, as before: still in conflict, the
                        // folder is treated as unreadable below.
                        if (conflictResolved) throw error
                        conflictResolved = true
                        SlotLog.w(TAG, "Conflicting mGBA/gpSP SRAM needs explicit choice", error)
                        when (val choice = askSharedGbaConflict()) {
                            SharedGbaChoice.CANCEL -> {
                                nativeGameError(rawUri, "Shared save selection cancelled")
                                return@execute
                            }
                            SharedGbaChoice.MGBA, SharedGbaChoice.GPSP -> {
                                val source = if (choice == SharedGbaChoice.MGBA)
                                    "mGBA" else "gpSP"
                                RetroArchStorage.resolveSharedGbaConflict(
                                    this@loadGameFromSaf, shared, source)
                            }
                        }
                    }
                }
                false
            } catch (error: Exception) {
                if (shared.savesTree == null && shared.statesTree == null) throw error
                SlotLog.e(TAG, "Save folder unreadable; starting with slot.'s own saves", error)
                true
            }
            if (folderFailed) {
                runOnUiThread {
                    if (!isDestroyed) SlotToast.makeText(this@loadGameFromSaf,
                        "Save folder unreadable: slot.'s save used.",
                        Toast.LENGTH_LONG).show()
                }
            }
            // Sync Saves with RomM (2.5): the server's newer save comes
            // in first. Never stops the game.
            // Not while this game's save is still going up: it's the newest.
            val rommStartAt = SystemClock.elapsedRealtime()
            if (rommBusy.containsKey(rommKey(shared))) {
                SlotLog.i(TAG, "RomM: ${shared.stem}'s save is still being sent; launching with it")
            } else {
                val rommAt = SystemClock.elapsedRealtime()
                val romm = RommSaves.beforeLaunch(this@loadGameFromSaf, shared, { askRommConflict() },
                    { askDeletedElsewhere(shared.stem) })
                if (romm.deleteHere) {
                    // Another handheld deleted it (DELETE IT): gone here
                    // too, with its state, which holds it as well.
                    val kinds = if (RetroArchStorage.hasOwnState(this@loadGameFromSaf, shared))
                        setOf(SaveDeletes.Kind.SAVE, SaveDeletes.Kind.STATE) else setOf(SaveDeletes.Kind.SAVE)
                    RetroArchStorage.deleteEverywhere(this@loadGameFromSaf, shared, kinds)
                    if (SaveDeletes.Kind.STATE in kinds) rommLater(shared, upload = false) {
                        RommStates.deleted(this@loadGameFromSaf, shared)
                        null
                    }
                }
                // Sync States with RomM (3.0, beta): the server's newer
                // resume state, for this core, in what's left of the wait.
                // One wait for both, 2 s at most: none left, the
                // handheld's state, checked again at the next launch.
                val left = RommSaves.LAUNCH_BUDGET_MS - (SystemClock.elapsedRealtime() - rommAt)
                val stateNote = if (romm.deleteHere || !RommStates.enabled(this@loadGameFromSaf)) null
                else if (left < 150L) {
                    RommStates.unchecked(this@loadGameFromSaf, shared)
                    null
                } else {
                    val states = RommStates.beforeLaunch(this@loadGameFromSaf, shared, romm, left,
                        { askRommStateConflict() }, { askStateDeletedElsewhere(shared.stem) })
                    if (states.deleteHere) {
                        RetroArchStorage.deleteEverywhere(this@loadGameFromSaf, shared, setOf(SaveDeletes.Kind.STATE))
                    }
                    states.message
                }
                (romm.message ?: stateNote)?.let { note ->
                    runOnUiThread {
                        if (!isDestroyed) SlotToast.makeText(this@loadGameFromSaf, note, Toast.LENGTH_SHORT).show()
                    }
                }
            }
            val rommMs = SystemClock.elapsedRealtime() - rommStartAt
            step = "core"
            // Share Saves never silently chooses an old same-core state
            // over freshly imported cross-core SRAM. A direct same-core
            // launch has no dialogue and behaves exactly as before.
            val previous = if (ext == "gba")
                (prefs.getString("last_gba_core_$digest", null)
                    ?: prefs.getString("last_gba_core_${GameKeys.legacyDigest(rawUri)}", null)) else null
            val switched = !folderFailed && ext == "gba" && shared.shareGbaSaves &&
                previous != null && previous != core
            var resumeChoice = -1 // Existing default Slot behavior.
            if (switched) {
                val exists = RetroArchStorage.hasCoreAutoState(this@loadGameFromSaf, shared)
                if (RetroArchStorage.shouldOfferCoreResume(
                        shared.shareGbaSaves, previous, core, exists)) {
                    when (askCoreSwitchResume(core)) {
                        CoreStateChoice.CANCEL -> {
                            nativeGameError(rawUri, "Core switch cancelled")
                            return@execute
                        }
                        CoreStateChoice.EXISTING -> {
                            // Do not delete the one-shot SRAM guard until
                            // an explicitly requested external RetroArch
                            // state has actually been decoded and staged.
                            // Existing protected generations remain higher
                            // priority than stale external auto-states.
                            RetroArchStorage.importExplicitExistingState(
                                this@loadGameFromSaf, shared)
                            val lower = RetroArchStorage.coreLower(core)
                            // The previous SRAM-first attempt may have
                            // allocated a generation but never written a
                            // state (e.g. Android killed the app before
                            // Save & Eject). Explicitly choosing the OLD
                            // state must not be masked by that empty
                            // redirect. Completed generations stay valid.
                            val genIndex = File(filesDir,
                                "Saves/$digest.$lower.state-generation.active")
                            if (genIndex.isFile) {
                                val name = genIndex.readText()
                                val valid = name.startsWith("$digest.$lower.gen-") &&
                                    name.matches(Regex("[a-zA-Z0-9.-]{1,180}"))
                                val genState = File(filesDir, "Saves/$name.state")
                                if (!valid) error("Invalid protected state generation")
                                if (!genState.isFile) {
                                    if (!genIndex.delete()) {
                                        error("Cannot select existing state over empty generation")
                                    }
                                    val hold = File(filesDir,
                                        "Saves/$digest.$lower.state-export-protected")
                                    if (hold.isFile && !hold.delete()) {
                                        error("Cannot clear empty generation export guard")
                                    }
                                }
                            }
                            val skipped = File(filesDir,
                                "Saves/$digest.$lower.skip-resume.once")
                            if (skipped.isFile && !skipped.delete()) {
                                error("Cannot restore existing state while SRAM guard is active")
                            }
                            resumeChoice = 1
                        }
                        CoreStateChoice.SHARED -> {
                            val lower = RetroArchStorage.coreLower(core)
                            RetroArchStorage.stage(File(filesDir,
                                "Saves/$digest.$lower.skip-resume.once"), byteArrayOf(1))
                            resumeChoice = 0
                        }
                    }
                } else {
                    // No old state on the new core: start from shared
                    // SRAM, not a state from the previous emulator.
                    resumeChoice = 0
                }
            }
            if (folderFailed) activeTargets.remove(rawUri) else activeTargets[rawUri] = shared
            val readyAt = SystemClock.elapsedRealtime()
            SlotLog.i(TAG, "Slot launch preparation: ROM cache=${romReadyAt - launchStart}ms, " +
                "RetroArch import=${readyAt - romReadyAt}ms, total=${readyAt - launchStart}ms")
            SlotLog.i(TAG, "Slot launch steps: queue=${queueWait}ms, zip check=${carryAt - inspectAt}ms, " +
                "old names=${copyAt - carryAt}ms, ROM copy=${romReadyAt - copyAt}ms, save target=${targetMs}ms, " +
                "slot. folder=${importAt - folderWaitAt}ms, RetroArch folders=${rommStartAt - importAt}ms, " +
                "RomM=${rommMs}ms, rest=${readyAt - rommStartAt - rommMs}ms")
            nativeSetNextResumeMode(resumeChoice)
            nativeGameReady(rawUri, target.absolutePath)
            if (ext == "gba") prefs.edit().putString("last_gba_core_$digest", core).apply()
        } catch (error: Exception) {
            SlotLog.e(TAG, "Could not prepare ROM ($step)", error)
            nativeGameError(rawUri, "$step: " + (error.message ?: "Cannot open ROM"))
        } finally {
            RomWarmCache.launching.compareAndSet(rawUri, null)
        }
    }
}

/** Optical disc cache management for PlayStation 1 single-file discs and
 *  multi-file .cue/.m3u folders under cacheDir/rom-cache/. */
internal object PsxDiscCache {
    internal const val MAX_CACHE_BYTES: Long = 4L * 1024 * 1024 * 1024
    private val SINGLE_DISC = Regex("[a-f0-9]{64}\\.(chd|pbp|iso)")
    private val MULTI_DISC_DIR = Regex("[a-f0-9]{64}")
    private val ORPHAN_TMP = Regex("[a-f0-9]{64}\\.tmp")

    internal fun isOpticalEntry(file: File): Boolean =
        (file.isFile && SINGLE_DISC.matches(file.name)) ||
            (file.isDirectory && MULTI_DISC_DIR.matches(file.name))

    private fun isOrphanTemp(file: File): Boolean =
        file.isFile && ORPHAN_TMP.matches(file.name)

    internal fun entrySize(file: File): Long {
        if (file.isFile) return file.length()
        if (!file.isDirectory) return 0L
        var total = 0L
        val stack = ArrayDeque<File>()
        stack.add(file)
        while (stack.isNotEmpty()) {
            val current = stack.removeFirst()
            for (child in current.listFiles().orEmpty()) {
                if (child.isDirectory) stack.add(child) else if (child.isFile) total += child.length()
            }
        }
        return total
    }

    /** Evicts orphaned single-file `.tmp` files (except [active]'s digest) and
     *  the least recently played PlayStation disc files/folders so the optical
     *  cache stays within [maxBytes], never deleting [active]. */
    internal fun trim(cacheDir: File, active: File, maxBytes: Long = MAX_CACHE_BYTES) {
        val children = cacheDir.listFiles() ?: return
        val activeCanonical = try { active.canonicalFile } catch (_: Exception) { active.absoluteFile }
        val activeDigest = active.name.substringBefore('.')
        for (entry in children) {
            if (isOrphanTemp(entry) && entry.name.substringBefore('.') != activeDigest) {
                entry.delete()
            }
        }
        val entries = children.filter(::isOpticalEntry)
        val sorted = entries.sortedByDescending { it.lastModified() }
        var kept = entrySize(active)
        for (entry in sorted) {
            val entryCanonical = try { entry.canonicalFile } catch (_: Exception) { entry.absoluteFile }
            if (entryCanonical == activeCanonical) continue
            val size = entrySize(entry)
            if (kept + size > maxBytes) {
                if (entry.isDirectory) entry.deleteRecursively() else entry.delete()
            } else {
                kept += size
            }
        }
    }

    /** Removes files inside [discDir] that are no longer referenced in [keep]
     *  (canonical files) and deletes any empty subdirectories left behind. */
    internal fun pruneUnreferenced(discDir: File, keep: Set<File>) {
        if (!discDir.isDirectory) return
        val canonicalKeep = keep.mapTo(HashSet()) {
            try { it.canonicalFile } catch (_: Exception) { it.absoluteFile }
        }
        fun walk(dir: File) {
            for (child in dir.listFiles().orEmpty()) {
                if (child.isDirectory) {
                    walk(child)
                    if (child.listFiles().isNullOrEmpty()) child.delete()
                } else {
                    val canonical = try { child.canonicalFile } catch (_: Exception) { child.absoluteFile }
                    if (canonical !in canonicalKeep) child.delete()
                }
            }
        }
        walk(discDir)
    }

    /** Resolves a relative disc/track reference against [baseDir], rejecting
     *  absolute paths, drive letters, NUL bytes, and ".." traversal. */
    internal fun normalizeRelativePath(baseDir: String, rawRef: String): String? {
        val cleaned = rawRef.trim().replace('\\', '/')
        if (cleaned.isEmpty() || cleaned.startsWith("/") || '\u0000' in cleaned || ':' in cleaned) {
            return null
        }
        val combined = if (baseDir.isEmpty()) cleaned else "$baseDir/$cleaned"
        val result = ArrayList<String>()
        for (segment in combined.split('/')) {
            when (segment) {
                "", "." -> if (segment.isEmpty()) return null
                ".." -> return null
                else -> result.add(segment)
            }
        }
        return if (result.isEmpty()) null else result.joinToString("/")
    }
}

private data class SafChild(val id: String, val name: String, val isDir: Boolean, val size: Long)

private data class PendingPsxFile(val relPath: String, val uri: Uri, val size: Long)

private fun querySafSize(context: Context, uri: Uri): Long = try {
    context.contentResolver.query(uri, arrayOf(OpenableColumns.SIZE), null, null, null)?.use { c ->
        if (c.moveToFirst() && !c.isNull(0)) c.getLong(0) else -1L
    } ?: -1L
} catch (_: Exception) { -1L }


private fun streamToFile(input: java.io.InputStream, target: File, maxBytes: Long, minBytes: Int) {
    target.outputStream().buffered().use { output ->
        val buffer = ByteArray(256 * 1024)
        var copied = 0L
        while (true) {
            val n = input.read(buffer)
            if (n < 0) break
            copied += n
            require(copied <= maxBytes) { "ROM exceeds ${maxBytes shr 20} MiB" }
            output.write(buffer, 0, n)
        }
        require(copied >= minBytes) { "ROM too small" }
    }
}

private fun safParentDirectoryId(context: Context, docUri: Uri): String? {
    val treeId = try { DocumentsContract.getTreeDocumentId(docUri) } catch (_: Exception) { return null }
    val docId = try { DocumentsContract.getDocumentId(docUri) } catch (_: Exception) { return null }
    try {
        val path = DocumentsContract.findDocumentPath(context.contentResolver, docUri)?.path
        if (path != null && path.size >= 2) return path[path.size - 2]
    } catch (_: Exception) { }
    val slash = docId.lastIndexOf('/')
    if (slash > 0) {
        val candidate = docId.substring(0, slash)
        if (candidate.length >= treeId.length) return candidate
    }
    return treeId
}

private fun listSafChildren(
    context: Context,
    treeUri: Uri,
    dirId: String,
    cache: MutableMap<String, List<SafChild>>,
): List<SafChild> = cache.getOrPut(dirId) {
    val result = ArrayList<SafChild>()
    val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, dirId)
    val columns = arrayOf(
        DocumentsContract.Document.COLUMN_DOCUMENT_ID,
        DocumentsContract.Document.COLUMN_DISPLAY_NAME,
        DocumentsContract.Document.COLUMN_MIME_TYPE,
        DocumentsContract.Document.COLUMN_SIZE,
    )
    context.contentResolver.query(childrenUri, columns, null, null, null)?.use { c ->
        val idCol = c.getColumnIndexOrThrow(columns[0])
        val nameCol = c.getColumnIndexOrThrow(columns[1])
        val mimeCol = c.getColumnIndexOrThrow(columns[2])
        val sizeCol = c.getColumnIndex(columns[3])
        while (c.moveToNext()) {
            val id = c.getString(idCol) ?: continue
            val name = c.getString(nameCol) ?: continue
            val isDir = c.getString(mimeCol) == DocumentsContract.Document.MIME_TYPE_DIR
            val size = if (sizeCol >= 0 && !c.isNull(sizeCol)) c.getLong(sizeCol) else -1L
            result.add(SafChild(id, name, isDir, size))
        }
    }
    result
}

private fun resolveSafChild(
    context: Context,
    treeUri: Uri,
    startDirId: String,
    relPath: String,
    cache: MutableMap<String, List<SafChild>>,
): Pair<Uri, Long>? {
    val segments = relPath.split('/')
    var currentDirId = startDirId
    for (i in 0 until segments.size - 1) {
        val wanted = segments[i]
        val children = listSafChildren(context, treeUri, currentDirId, cache)
        val match = children.firstOrNull { it.isDir && it.name == wanted }
            ?: children.firstOrNull { it.isDir && it.name.equals(wanted, ignoreCase = true) }
            ?: return null
        currentDirId = match.id
    }
    val fileName = segments.last()
    val children = listSafChildren(context, treeUri, currentDirId, cache)
    val match = children.firstOrNull { !it.isDir && it.name == fileName }
        ?: children.firstOrNull { !it.isDir && it.name.equals(fileName, ignoreCase = true) }
        ?: return null
    return DocumentsContract.buildDocumentUriUsingTree(treeUri, match.id) to match.size
}

private fun querySafMeta(context: Context, uri: Uri): Pair<String?, Long> = try {
    val cols = arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
    context.contentResolver.query(uri, cols, null, null, null)?.use { c ->
        if (c.moveToFirst()) {
            val name = if (!c.isNull(0)) c.getString(0) else null
            val size = if (!c.isNull(1)) c.getLong(1) else -1L
            name to size
        } else null to -1L
    } ?: (null to -1L)
} catch (_: Exception) { null to -1L }

private fun readBoundedText(file: File, limit: Int): String = file.inputStream().use { input ->
    val buf = ByteArray(limit)
    var n = 0
    while (n < buf.size) {
        val read = input.read(buf, n, buf.size - n)
        if (read <= 0) break
        n += read
    }
    String(buf, 0, n, Charsets.UTF_8)
}

/** Stages a multi-file PlayStation 1 .cue or .m3u and every referenced sibling
 *  disc/track into cacheDir/rom-cache/<digest>/ preserving exact relative names.
 *  Returns `(primaryFile, wroteAny)`. */
private fun stagePsxMultiDisc(
    context: Context,
    source: Uri,
    romCacheDir: File,
    digest: String,
    fallbackName: String,
): Pair<File, Boolean> {
    val authority = source.authority ?: error("Invalid disc URI")
    val treeId = DocumentsContract.getTreeDocumentId(source)
    val treeUri = DocumentsContract.buildTreeDocumentUri(authority, treeId)
    val parentId = safParentDirectoryId(context, source)
        ?: error("Cannot locate disc folder")
    val (queriedName, entrySize) = querySafMeta(context, source)
    val entryName = queriedName
        ?.takeIf { it.isNotBlank() && '/' !in it && '\\' !in it }
        ?: fallbackName
    val discDir = File(romCacheDir, digest)
    val createdNewDir = !discDir.exists()
    discDir.mkdirs()
    val canonicalRoot = discDir.canonicalPath + File.separator

    val queue = ArrayDeque<PendingPsxFile>()
    val visited = HashSet<String>()
    val stagedFiles = HashSet<File>()
    val dirCache = HashMap<String, List<SafChild>>()

    queue.add(PendingPsxFile(entryName, source, entrySize))
    visited.add(entryName.lowercase(Locale.ROOT))

    var totalStaged = 0L
    var wroteAny = false
    try {
        while (queue.isNotEmpty()) {
            val item = queue.removeFirst()
            val dest = File(discDir, item.relPath)
            check(dest.canonicalPath.startsWith(canonicalRoot)) { "Unsafe disc path: ${item.relPath}" }
            dest.parentFile?.mkdirs()

            val itemExt = item.relPath.substringAfterLast('.', "").lowercase(Locale.ROOT)
            val isTextDescriptor = itemExt == "m3u" || itemExt == "cue"
            val minBytes = if (isTextDescriptor) 4 else 1
            // Always re-copy small .m3u / .cue text files (<= 64 KiB) so
            // in-place edits of the same byte size never run stale playlists.
            val alwaysRefresh = isTextDescriptor &&
                (item.size <= 0L || item.size <= RomLibrary.MAX_PLAYLIST_BYTES.toLong())
            if (alwaysRefresh || !dest.isFile || dest.length() < minBytes ||
                (item.size > 0L && dest.length() != item.size)) {
                val temp = File(dest.parentFile, ".${dest.name}.tmp")
                try {
                    context.contentResolver.openInputStream(item.uri)?.use { input ->
                        streamToFile(input, temp, RomSource.MAX_PSX_BYTES, minBytes)
                    } ?: error("Cannot read disc file: ${item.relPath}")
                    check(temp.renameTo(dest)) { "Cannot cache disc file: ${item.relPath}" }
                    if (!isTextDescriptor) wroteAny = true
                } finally { temp.delete() }
            }
            stagedFiles.add(dest.canonicalFile)
            totalStaged += dest.length()
            require(totalStaged <= RomSource.MAX_PSX_BYTES) { "Multi-disc set exceeds 4 GiB" }

            val refs = when (itemExt) {
                "m3u" -> RomLibrary.parseM3uEntries(readBoundedText(dest, RomLibrary.MAX_PLAYLIST_BYTES))
                "cue" -> RomLibrary.parseCueFiles(readBoundedText(dest, RomLibrary.MAX_PLAYLIST_BYTES))
                else -> emptyList()
            }
            val baseDir = item.relPath.substringBeforeLast('/', "")
            for (ref in refs) {
                val normalized = PsxDiscCache.normalizeRelativePath(baseDir, ref)
                    ?: error("Unsafe disc reference: $ref")
                if (!visited.add(normalized.lowercase(Locale.ROOT))) continue
                val (childUri, childSize) = resolveSafChild(context, treeUri, parentId, normalized, dirCache)
                    ?: error("Missing disc file: $ref")
                queue.add(PendingPsxFile(normalized, childUri, childSize))
            }
        }
        PsxDiscCache.pruneUnreferenced(discDir, stagedFiles)
    } catch (error: Exception) {
        // Only wipe discDir if we created it fresh during this attempt; never
        // discard an already-staged multi-GB folder on a transient SAF error.
        if (createdNewDir) discDir.deleteRecursively()
        throw error
    }
    return File(discDir, entryName) to wroteAny
}
