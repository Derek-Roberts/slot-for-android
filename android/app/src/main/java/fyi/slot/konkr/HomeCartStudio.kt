package fyi.slot.konkr

import android.content.Context
import android.util.Log
import fyi.slot.konkr.HomeCartLabels.Media
import fyi.slot.konkr.HomeCartLabels.Rom
import java.io.File
import org.json.JSONObject

/* Cart Studio's home console labels: the art set's picture for a game, by name or checksum. */

/** Cart Studio's pictures for a NES, Super Nintendo or Mega Drive cart:
 *  its label as the automatic labels save it (the own art set first,
 *  ScreenScraper second) and the art set's logo. Null when none. */
internal fun HomeCartLabels.studioArt(context: Context, uri: String): Pair<ByteArray?, ByteArray?> {
    loadShells(context)
    val listed = games(context).firstOrNull { it.uri == uri } ?: return null to null
    val (whole, bare) = try { fingerprints(context, listed) } catch (_: Exception) { return null to null }
    try { HomeFingerprintCache.flush(context) } catch (_: Exception) { }
    val crcs = listOfNotNull(whole, bare).filter { it.isNotBlank() }.distinct()
    val rom = try { withDumpRegion(context, listed, crcs) } catch (_: Exception) { listed }
    var real: ByteArray? = try {
        ownLabel(context, rom, crcs)?.let { (media, bytes) -> labelPng(bytes, media, rom) }
    } catch (error: Exception) {
        Log.w(TAG, "Own art set lookup failed for Cart Studio", error); null
    }
    if (real == null) {
        real = try {
            studioLabel(context, rom.platform, rom.filename.ifBlank { rom.title }, crcs)
        } catch (error: Exception) {
            Log.w(TAG, "ScreenScraper lookup failed for Cart Studio", error); null
        }
    }
    val logo = try {
        crcs.firstNotNullOfOrNull { SlotArtSet.entries(context, rom.platform, it) }
            ?.firstOrNull { it.type == "wheel" }?.let { SlotArtSet.file(context, it) }
            ?.let(SlotArtSet::toPng)
    } catch (error: Exception) {
        Log.w(TAG, "Logo lookup failed for Cart Studio", error); null
    }
    return real to logo
}

/** Another game's label for a home cart, from the art set's entries for
 *  that game: the media pick() chooses for this cart's shell, prepared as
 *  the automatic labels prepare it. */
internal fun HomeCartLabels.studioGameLabel(context: Context, uri: String, entries: List<SlotArtSet.Entry>): ByteArray? {
    val rom = games(context).firstOrNull { it.uri == uri } ?: return null
    val medias = entries.map { Media(it.type, it.region, it.url) }
    val media = pick(medias, rom) ?: medias.firstOrNull { it.type == "support-texture" } ?: return null
    val entry = entries.first { it.url == media.url }
    val bytes = SlotArtSet.file(context, entry) ?: return null
    return labelPng(bytes, media, rom)
}

/** The label of a home game picked by hand in Cart Studio (not one of the
 *  library's carts, so not scraped yet): fetched from ScreenScraper when
 *  Studio shows it and kept with the others, under each of its checksums
 *  tried in turn (a dump's own, then its headerless one). */
internal fun HomeCartLabels.studioLabel(context: Context, platform: String, name: String, crcs: List<String>): ByteArray? {
    loadShells(context)
    if (systemId(platform) == null || (crcs.isEmpty() && platform != Systems.PSX)) return null
    val cacheKeys = crcs.ifEmpty { listOf("psx-" + GameKeys.fnv(name)) }
    val dir = File(context.filesDir, REAL_DIR)
    cacheKeys.map { File(dir, "$it.png") }.firstOrNull { it.isFile && it.length() in 8L..MAX_IMAGE.toLong() }
        ?.let { return it.readBytes() }
    val key = platform + ":" + cacheKeys.joinToString(",")
    if (key in studioMisses) return null
    try {
        val chosen = Rom("", platform, name, name, -1, -1, "", "")
        ownLabel(context, chosen, crcs)?.let { (media, bytes) ->
            labelPng(bytes, media, chosen)?.let { png ->
                writeAtomic(File(dir, "${cacheKeys.first()}.png"), png)
                return png
            }
        }
    } catch (error: Exception) {
        Log.w(TAG, "Own art set lookup failed for Cart Studio", error)
    }
    if (platform == Systems.NEOGEO) return null
    val creds = credentials() ?: return null
    if (android.os.SystemClock.elapsedRealtime() < closedUntil) return null
    val rom = Rom("", platform, name, name, -1, -1, "", "")
    val go = { true }
    val queries = crcs.ifEmpty { listOf("") }
    for (crc in queries) {
        val reply = lookup(rom, crc, creds, go)
        when (reply.code) {
            200 -> {
                val media = pick(medias(JSONObject(String(reply.body, Charsets.UTF_8))), rom)
                    ?: break
                val image = get(media.url, MAX_IMAGE, go)
                if (image.code != 200) return null
                val png = labelPng(image.body, media, rom) ?: break
                writeAtomic(File(dir, "${crc.ifBlank { cacheKeys.first() }}.png"), png)
                return png
            }
            404 -> Thread.sleep(150L)
            400, 401, 403, 423, 426 -> {
                closedUntil = android.os.SystemClock.elapsedRealtime() + 3_600_000L
                Log.w(TAG, "ScreenScraper refused the request: HTTP ${reply.code}")
                return null
            }
            else -> return null
        }
    }
    studioMisses.add(key)
    return null
}
