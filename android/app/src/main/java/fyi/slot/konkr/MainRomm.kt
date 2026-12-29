package fyi.slot.konkr

import android.util.AtomicFile
import android.widget.Toast
import fyi.slot.konkr.MainActivity.Companion.TAG
import java.io.File

/* Library > RomM on the Android side: requests, labels and the ROM folder it downloads to. */

internal fun MainActivity.rommKey(target: RetroArchStorage.Target) = target.romIdentity + "." + target.core

internal fun MainActivity.rommLater(target: RetroArchStorage.Target, upload: Boolean, work: () -> String?) {
    val key = rommKey(target)
    if (upload && !rommQueued.add(key)) return
    rommBusy.merge(key, 1) { a, b -> a + b }
    try {
        rommSync.execute {
            if (upload) rommQueued.remove(key)
            try {
                work()?.let { note ->
                    runOnUiThread {
                        if (!isDestroyed) SlotToast.makeText(this@rommLater, note, Toast.LENGTH_SHORT).show()
                    }
                }
            } catch (error: Exception) {
                SlotLog.w(TAG, "RomM save work skipped", error)
            } finally {
                rommBusy.computeIfPresent(key) { _, n -> if (n > 1) n - 1 else null }
            }
        }
    } catch (error: Exception) {
        if (upload) rommQueued.remove(key)
        rommBusy.computeIfPresent(key) { _, n -> if (n > 1) n - 1 else null }
        SlotLog.w(TAG, "RomM save work not queued", error)
    }
}

/** A downloaded cart wears the label RomM's page showed for it at once,
 *  rather than waiting for the label search: the same art set, cut as
 *  the shelf's. Only when it has no label yet and its system is the one
 *  the label was cut for. On the scanner thread, before the shelf; a
 *  cart already drawn gets its new face too. */
internal fun MainActivity.giveRommLabels(json: String) {
    val entries = try {
        RomLibrary.indexEntries(json)
    } catch (_: Exception) { return }
    val copied = HashSet<String>()
    if (rommLabels.isNotEmpty()) {
        val platforms = entries.associate { it.uri to it.platform }
        for ((uri, given) in rommLabels.entries.toList()) {
            // Not in this index yet: kept for the next one.
            val platform = platforms[uri] ?: continue
            rommLabels.remove(uri)
            val (label, labelPlatform) = given
            if (platform != labelPlatform) continue
            if (copyRommLabel(uri, label)) copied.add(uri)
        }
    }
    // Also apply cached RomM disc labels (cache/romm-labels/) to already
    // downloaded PSX ROMs that do not have a shelf label yet.
    val psxWithoutLabel = entries.filter {
        it.platform == Systems.PSX && it.uri !in copied && !CartLabelPaths.file(filesDir, it.uri).exists()
    }
    if (psxWithoutLabel.isNotEmpty() &&
        !Romm.labelDir(this).list { _, name -> name.startsWith("PSX-") }.isNullOrEmpty()
    ) {
        val cachedPsx = Romm.cachedLibrary(this)?.first?.filter { game ->
            game.platform == Systems.PSX && Romm.labelFile(this, game).let { it.isFile && it.length() > 8 }
        }.orEmpty()
        if (cachedPsx.isNotEmpty()) {
            val byName = HashMap<String, Romm.Game>(cachedPsx.size * 2)
            for (game in cachedPsx) {
                byName.putIfAbsent(Romm.storedName(game.file).lowercase(java.util.Locale.ROOT), game)
                val stem = game.file.substringBeforeLast('.').lowercase(java.util.Locale.ROOT)
                if (stem.isNotEmpty()) byName.putIfAbsent(stem, game)
            }
            var applied = 0
            for (entry in psxWithoutLabel) {
                val game = byName[entry.filename.lowercase(java.util.Locale.ROOT)]
                    ?: byName[entry.filename.substringBeforeLast('.').lowercase(java.util.Locale.ROOT)]
                    ?: Romm.matchingCachedGame(entry.platform, entry.filename, entry.title, cachedPsx) { true }
                    ?: continue
                if (copyRommLabel(entry.uri, Romm.labelFile(this, game))) applied++
            }
            if (applied > 0) SlotLog.i(TAG, "RomM: applied $applied cached PSX disc label(s)")
        }
    }
}

private fun MainActivity.copyRommLabel(uri: String, label: File): Boolean = try {
    val target = CartLabelPaths.file(filesDir, uri)
    if (target.exists() || !label.isFile || label.length() <= 8) false else {
        target.parentFile?.mkdirs()
        val atomic = AtomicFile(target)
        val out = atomic.startWrite()
        try {
            label.inputStream().use { it.copyTo(out) }
            atomic.finishWrite(out)
        } catch (error: Exception) {
            atomic.failWrite(out)
            throw error
        }
        autoLabelUpdates.add(uri)
        true
    }
} catch (error: Exception) {
    SlotLog.w(TAG, "RomM label not given to its cart; the label search will", error)
    false
}

/** RomM needs the ROM folder writable: the picker, on the folder chosen
 *  before when Android allows it. */
internal fun MainActivity.chooseRomFolderForRomm() {
    // The page stays behind Android's picker, as Library's rows do
    // (it closed, and the games came with no page to follow them).
    nativeExternalBegin()
    openRomFolderPicker()
}
