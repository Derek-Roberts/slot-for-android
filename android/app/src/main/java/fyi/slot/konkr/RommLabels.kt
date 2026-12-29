package fyi.slot.konkr

import android.content.Context
import android.util.AtomicFile
import fyi.slot.konkr.Romm.Game
import fyi.slot.konkr.Romm.Header
import fyi.slot.konkr.Romm.SignedOut
import java.io.File
import java.net.URLEncoder
import java.util.Locale
import org.json.JSONObject

/* The server's games' labels and Game Boy headers, fetched once and kept in the cache. */

internal fun Romm.labelDir(context: Context) = File(context.cacheDir, "romm-labels").apply { mkdirs() }

/** Where a game's label is kept, whether it exists yet or not. */
internal fun Romm.labelFile(context: Context, game: Game): File =
    File(labelDir(context), "${game.platform}-" + (game.crc.ifBlank { "id${game.id}" }) + ".png")

/** RomM's page opened: the art set's lists fetched again when older than
 *  an hour, and the games it had nothing for asked again, so labels
 *  published since show (Siham 2026-11-10). Off the UI thread. */
internal fun Romm.refreshLabels(context: Context) {
    SlotArtSet.refresh(context, 60L * 60 * 1000)
    ArtNames.forget()
    labelMisses.clear()
}

/** The game's label, from slot. for Android's own art set first (by CRC,
 *  then by name as the carousel matches a name via ArtNames), falling back
 *  to RomM 5.x physical media disc art served under /assets/romm/resources/.
 *  A network error is tried again twice for the art set; a game neither
 *  holds isn't asked again until the page opens again. */
internal fun Romm.fetchLabel(context: Context, game: Game): Boolean {
    val out = labelFile(context, game)
    if (out.isFile && out.length() > 8) return true
    if (out.path in labelMisses) return false
    var png: ByteArray? = null
    var failed = false
    for (attempt in 0 until 3) {
        if (attempt > 0) Thread.sleep(1_500L * attempt)
        failed = false
        png = try {
            ownLabel(context, game, (listOf(game.crc) + crcsByName(context, game))
                .filter { it.isNotBlank() }.distinct())
        } catch (error: Exception) {
            SlotLog.w(TAG, "Label lookup failed for ${game.file}", error)
            failed = true
            null
        }
        if (!failed) break
    }
    var rommMiss = false
    if (png == null && game.platform == Systems.PSX) {
        when (val physical = fetchPhysicalArt(context, game)) {
            is PhysicalArt.Found -> png = physical.png
            PhysicalArt.Missing -> rommMiss = true
            PhysicalArt.Failed -> failed = true
        }
    }
    if (png == null) {
        if (!failed && (rommMiss || SlotArtSet.known(context, game.platform))) labelMisses.add(out.path)
        return false
    }
    val atomic = AtomicFile(out)
    val stream = atomic.startWrite()
    return try {
        stream.write(png)
        atomic.finishWrite(stream)
        true
    } catch (error: Exception) {
        atomic.failWrite(stream)
        false
    }
}

private sealed interface PhysicalArt {
    class Found(val png: ByteArray) : PhysicalArt
    data object Missing : PhysicalArt
    data object Failed : PhysicalArt
}

/** Extracts and validates `gamelist_metadata.physical_path` from a
 *  `/api/roms/<id>` JSON payload. Returns null when absent, null, or unsafe. */
internal fun Romm.physicalPath(json: JSONObject): String? {
    val meta = json.optJSONObject("gamelist_metadata") ?: return null
    if (meta.isNull("physical_path")) return null
    return safeResourcePath(meta.optString("physical_path", ""))
}

/** Fetches physical media disc art directly from RomM 5.x (since
 *  `/api/roms?with_media=true` returns `media: null`). Falls back to
 *  `/api/roms/<id>` only when the canonical `physical.png` path returns 404
 *  or `platformId` is unavailable. */
private fun Romm.fetchPhysicalArt(context: Context, game: Game): PhysicalArt {
    if (account(context) == null) return PhysicalArt.Failed
    val rom = HomeCartLabels.Rom("", game.platform, game.title, game.file, game.size, -1, "", "")
    // Synthetic support-texture media skips support-2D box cropping and scales to LABEL_MAX.
    val media = HomeCartLabels.Media("support-texture", "", "")
    fun decode(body: ByteArray): PhysicalArt =
        HomeCartLabels.labelPng(body, media, rom)?.let { PhysicalArt.Found(it) } ?: PhysicalArt.Missing
    return try {
        if (game.platformId > 0) {
            val direct = authorizedRaw(
                context,
                "/assets/romm/resources/roms/${game.platformId}/${game.id}/physical/physical.png",
                HomeCartLabels.MAX_IMAGE,
            )
            when (direct.code) {
                200 -> return if (direct.body.isNotEmpty()) decode(direct.body) else PhysicalArt.Missing
                404 -> {}
                else -> return PhysicalArt.Failed
            }
        }
        val detail = authorized(context, "/api/roms/${game.id}")
        when (detail.code) {
            200 -> {}
            404 -> return PhysicalArt.Missing
            else -> return PhysicalArt.Failed
        }
        val path = detail.json()?.let { physicalPath(it) } ?: return PhysicalArt.Missing
        val asset = authorizedRaw(context, "/assets/romm/resources/$path", HomeCartLabels.MAX_IMAGE)
        when (asset.code) {
            200 -> if (asset.body.isNotEmpty()) decode(asset.body) else PhysicalArt.Missing
            404 -> PhysicalArt.Missing
            else -> PhysicalArt.Failed
        }
    } catch (_: SignedOut) {
        PhysicalArt.Failed
    } catch (error: Exception) {
        SlotLog.w(TAG, "Physical media lookup failed for game ${game.id} (${error.javaClass.simpleName})")
        PhysicalArt.Failed
    }
}

/** The label from the art set, cut as the shelf's: the Game Boys' from
 *  the cart scan, the home systems' as HomeCartLabels picks theirs. */
internal fun Romm.ownLabel(context: Context, game: Game, crcs: List<String>): ByteArray? {
    if (crcs.isEmpty()) return null
    return when (game.platform) {
        Systems.GB, Systems.GBC, Systems.GBA -> crcs.firstNotNullOfOrNull { crc ->
            SlotArtSet.scanPng(context, game.platform, crc)
        }?.let { AutoCartLabels.cropPhysicalCartLabel(it, game.platform) }
        else -> {
            val rom = HomeCartLabels.Rom("", game.platform, game.title, game.file,
                game.size, -1, "", "")
            HomeCartLabels.ownLabel(context, rom, crcs)?.let { (media, bytes) ->
                HomeCartLabels.labelPng(bytes, media, rom)
            }
        }
    }
}

/** The art set's dump named like the game (ArtNames: the carousel's
 *  rules), as a list for the lookup. */
internal fun Romm.crcsByName(context: Context, game: Game): List<String> =
    listOfNotNull(ArtNames.crcFor(context, game.platform, game.title))

/** Matches an indexed shelf game to a cached RomM game of the same platform
 *  by normalized filename stem (or title when `filename` lacks a stem).
 *  [accept] lets callers skip matches that do not have a cached label file. */
internal fun Romm.matchingCachedGame(
    platform: String,
    filename: String,
    title: String,
    cachedGames: List<Game>,
    accept: (Game) -> Boolean = { true },
): Game? {
    val stem = filename.substringBeforeLast('.').ifBlank { title }
    if (stem.isBlank()) return null
    return cachedGames.firstOrNull { game ->
        game.platform == platform &&
            (sameName(game.file.substringBeforeLast('.'), stem) ||
                (game.title.isNotBlank() && sameName(game.title, stem))) &&
            accept(game)
    }
}

// ---------------------------------------------------------------------
// Headers

internal fun Romm.headerFile(context: Context, game: Game) =
    File(File(context.cacheDir, "romm-headers").apply { mkdirs() },
        "${game.platform}-" + (game.crc.ifBlank { "id${game.id}" }) + ".bin")

/** Whether a header can be read for this game: a Game Boy family file,
 *  bare or zipped (not 7z, RAR or gzip). */
internal fun Romm.wantsHeader(game: Game): Boolean =
    game.platform in setOf(Systems.GB, Systems.GBC, Systems.GBA) &&
        game.file.substringAfterLast('.', "").lowercase(Locale.ROOT) !in packed

/** The header kept from an earlier read, or null. */
internal fun Romm.cachedHeader(context: Context, game: Game): Header? {
    if (!wantsHeader(game)) return null
    val f = headerFile(context, game)
    return if (f.isFile && f.length() == HEADER_BYTES.toLong()) try { parseHeader(game.platform, f.readBytes()) }
        catch (_: Exception) { null } else null
}

/** The game's first bytes, read from the server (a range request: a few
 *  hundred bytes, whatever the file's size), kept for next time. */
internal fun Romm.fetchHeader(context: Context, game: Game): Header? {
    if (!wantsHeader(game)) return null
    cachedHeader(context, game)?.let { return it }
    val account = account(context) ?: throw SignedOut()
    val path = "/api/roms/${game.id}/content/" + URLEncoder.encode(game.file, "UTF-8").replace("+", "%20")
    val zipped = game.file.substringAfterLast('.', "").lowercase(Locale.ROOT) == "zip"
    val wanted = if (zipped) ZIP_BYTES else HEADER_BYTES
    fun read(auth: String): Pair<Int, ByteArray> {
        val connection = open(account.server + path, "GET", auth)
        connection.setRequestProperty("Accept", "*/*")
        connection.setRequestProperty("Range", "bytes=0-${wanted - 1}")
        try {
            val code = connection.responseCode
            if (code != 200 && code != 206) return code to ByteArray(0)
            // A server that ignores the range sends the whole file: only
            // its first bytes are read.
            val out = ByteArray(wanted)
            var got = 0
            connection.inputStream.use { input ->
                while (got < wanted) {
                    val n = input.read(out, got, wanted - got)
                    if (n < 0) break
                    got += n
                }
            }
            return code to out.copyOf(got)
        } finally {
            connection.disconnect()
        }
    }
    val first = read(authorization(context, account))
    val fetched = if (first.first != 401) first.second else {
        if (account.kind == "client") { signOut(context); throw SignedOut() }
        synchronized(this) { access = null }
        val again = read(authorization(context, account))
        if (again.first == 401) { signOut(context); throw SignedOut() }
        again.second
    }
    val bytes = (if (zipped) zipHead(fetched) else fetched) ?: return null
    if (bytes.size < HEADER_BYTES) return null
    val header = parseHeader(game.platform, bytes) ?: return null
    try {
        val atomic = AtomicFile(headerFile(context, game))
        val stream = atomic.startWrite()
        try { stream.write(bytes); atomic.finishWrite(stream) }
        catch (error: Exception) { atomic.failWrite(stream) }
    } catch (_: Exception) {}
    return header
}

/** The first HEADER_BYTES of a zip's first file, from the zip's first
 *  bytes: its local header, then the file stored or deflated. Null when
 *  that file isn't a Game Boy family ROM or too little was read. */
internal fun Romm.zipHead(zip: ByteArray): ByteArray? {
    fun u16(at: Int) = (zip[at].toInt() and 0xff) or ((zip[at + 1].toInt() and 0xff) shl 8)
    if (zip.size < 30 || u16(0) != 0x4b50 || u16(2) != 0x0403) return null
    val flags = u16(6)
    val method = u16(8)
    val nameLength = u16(26)
    val extraLength = u16(28)
    val start = 30 + nameLength + extraLength
    if ((flags and 1) != 0 || start >= zip.size) return null // encrypted
    val name = String(zip, 30, nameLength, Charsets.UTF_8)
    if (name.substringAfterLast('.', "").lowercase(Locale.ROOT) !in romExtensions) return null
    return when (method) {
        0 -> zip.copyOfRange(start, minOf(zip.size, start + HEADER_BYTES))
        8 -> {
            val inflater = java.util.zip.Inflater(true)
            try {
                inflater.setInput(zip, start, zip.size - start)
                val out = ByteArray(HEADER_BYTES)
                var got = 0
                while (got < HEADER_BYTES && !inflater.finished() && !inflater.needsInput()) {
                    val n = inflater.inflate(out, got, HEADER_BYTES - got)
                    if (n == 0) break
                    got += n
                }
                out.copyOf(got)
            } catch (_: java.util.zip.DataFormatException) {
                null
            } finally {
                inflater.end()
            }
        }
        else -> null
    }
}

/** The fields slot.'s automatic shells read, as RomLibrary reads them. */
internal fun Romm.parseHeader(platform: String, header: ByteArray): Header? {
    fun ascii(from: Int, length: Int) = String(header, from, length, Charsets.US_ASCII)
    fun plain(text: String) = text.takeIf { it.all { c -> c in 'A'..'Z' || c in '0'..'9' } } ?: ""
    return when (platform) {
        Systems.GBA -> if (header.size < 0xb0) null
            else Header(plain(ascii(0xac, 4)), "", "", false, null)
        Systems.GB, Systems.GBC -> if (header.size < 0x14b) null
            else Header("", ascii(0x134, 11).substringBefore('\u0000').trim(), plain(ascii(0x13f, 4)),
                header[0x14a].toInt() == 0, header[0x143].toInt() and 0xff)
        else -> null
    }
}

// ---------------------------------------------------------------------
// Downloads
