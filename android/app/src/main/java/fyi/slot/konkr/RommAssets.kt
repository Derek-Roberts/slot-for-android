package fyi.slot.konkr

import android.content.Context
import fyi.slot.konkr.Romm.Reply
import fyi.slot.konkr.Romm.ServerSave
import fyi.slot.konkr.Romm.SignedOut
import java.io.IOException
import java.net.URLEncoder
import java.util.Locale
import org.json.JSONArray
import org.json.JSONObject

/* Saves, states and BIOS files on the server: listed, downloaded, uploaded and deleted. */

/** The RomM game a cart is: same system, same file name without its
 *  extension, from the library kept, else by asking the server. */
/** A file name as Android's storage writes it: `: ? * " < > | \` and
 *  control characters become `_` (FileUtils.buildValidFatFilename), so
 *  `Zelda: Minish Cap.gba` is `Zelda_ Minish Cap.gba` on the handheld. */
internal fun Romm.storedName(name: String): String = buildString {
    for (c in name) append(if (c.code < 0x20 || c.code == 0x7f || c in "\"*/:<>?\\|") '_' else c)
}

/** The same game's name, on the server and on the handheld. */
internal fun Romm.sameName(server: String, handheld: String): Boolean =
    storedName(server).lowercase(Locale.ROOT) == storedName(handheld).lowercase(Locale.ROOT)

internal fun Romm.romIdFor(context: Context, platform: String, stem: String): Long? {
    cachedLibrary(context)?.first?.firstOrNull {
        it.platform == platform && sameName(it.file.substringBeforeLast('.'), stem)
    }?.let { return it.id }
    // A Neo Geo set can be in RomM's Neo Geo platform or its Arcade one.
    for (console in consoles(context).filter { it.platform == platform }) {
        val reply = authorized(context, "/api/roms?platform_ids=${console.id}&platform_id=${console.id}" +
            "&search_term=" + URLEncoder.encode(stem, "UTF-8") + "&limit=50" +
            "&with_char_index=false&with_filter_values=false&with_rom_id_index=false" +
            "&with_provider_metadata=false")
        if (reply.code != 200) throw IOException("RomM search HTTP ${reply.code}")
        val text = String(reply.body, Charsets.UTF_8).trim()
        val items = (if (text.startsWith("[")) JSONArray(text) else JSONObject(text).optJSONArray("items"))
            ?: continue
        for (i in 0 until items.length()) {
            val rom = items.optJSONObject(i) ?: continue
            val name = rom.optString("fs_name_no_ext").ifBlank { rom.optString("fs_name").substringBeforeLast('.') }
            if (sameName(name, stem)) return rom.optLong("id")
        }
    }
    return null
}

/** The saves the server holds for a game. */
internal fun Romm.saves(context: Context, romId: Long): List<ServerSave> = assets(context, "saves", romId)

/** A save's bytes: /api/saves/{id}/content, or its download path on
 *  an older RomM. */
internal fun Romm.downloadSave(context: Context, save: ServerSave): ByteArray =
    downloadAsset(context, "saves", save, MAX_SAVE)

/** Deletes saves from the server (POST /api/saves/delete, RomM 3 and
 *  later): a save the player deleted everywhere (SaveDeletes). */
internal fun Romm.deleteSaves(context: Context, ids: List<Long>) = deleteAssets(context, "saves", ids)

/** Sends a game's save, replacing the one of the same name and emulator. */
internal fun Romm.uploadSave(context: Context, romId: Long, emulator: String, fileName: String,
               bytes: ByteArray): ServerSave =
    uploadAsset(context, "saves", "saveFile", romId, emulator, fileName, bytes, null)

// ---------------------------------------------------------------------
// States (slot. 3.0, Sync States with RomM, beta): a game's resume state
// kept on the server like its save, under the core's name as "emulator"
// and RetroArch's file name (<rom>.state.auto), with a picture of the
// game. /api/states mirrors /api/saves.

internal fun Romm.states(context: Context, romId: Long): List<ServerSave> = assets(context, "states", romId)

internal fun Romm.downloadState(context: Context, state: ServerSave): ByteArray =
    downloadAsset(context, "states", state, MAX_STATE)

internal fun Romm.deleteStates(context: Context, ids: List<Long>) = deleteAssets(context, "states", ids)

/** Sends a game's resume state, replacing the one of the same name and
 *  emulator, with [screenshot] (a PNG) when there is one. */
internal fun Romm.uploadState(context: Context, romId: Long, emulator: String, fileName: String,
                bytes: ByteArray, screenshot: ByteArray?): ServerSave =
    uploadAsset(context, "states", "stateFile", romId, emulator, fileName, bytes, screenshot)

internal fun Romm.assets(context: Context, kind: String, romId: Long): List<ServerSave> {
    val reply = authorized(context, "/api/$kind?rom_id=$romId")
    if (reply.code != 200) throw IOException("RomM $kind HTTP ${reply.code}")
    val list = JSONArray(String(reply.body, Charsets.UTF_8))
    return (0 until list.length()).mapNotNull { i ->
        val asset = list.optJSONObject(i) ?: return@mapNotNull null
        if (asset.optLong("rom_id", romId) != romId) return@mapNotNull null
        serverAsset(asset)
    }
}

internal fun Romm.serverAsset(asset: JSONObject): ServerSave {
    val name = asset.optString("file_name")
    return ServerSave(asset.optLong("id"), name, asset.optString("updated_at"),
        asset.optString("emulator").takeIf { it != "null" }.orEmpty(),
        asset.optString("download_path").takeIf { it != "null" }.orEmpty(),
        asset.optString("file_name_no_tags").takeIf { it.isNotBlank() && it != "null" } ?: name)
}

internal fun Romm.downloadAsset(context: Context, kind: String, asset: ServerSave,
                                limit: Int = MAX_SAVE): ByteArray {
    val what = kind.removeSuffix("s")
    val reply = authorizedRaw(context, "/api/$kind/${asset.id}/content", limit)
    if (reply.code == 200) return reply.body
    if (reply.code == 404 && asset.downloadPath.isNotBlank()) {
        val path = if (asset.downloadPath.startsWith("/")) asset.downloadPath else "/" + asset.downloadPath
        val old = authorizedRaw(context, path, limit)
        if (old.code == 200) return old.body
        throw IOException("RomM $what download HTTP ${old.code}")
    }
    throw IOException("RomM $what download HTTP ${reply.code}")
}

internal fun Romm.deleteAssets(context: Context, kind: String, ids: List<Long>) {
    if (ids.isEmpty()) return
    val account = account(context) ?: throw SignedOut()
    val body = JSONObject().put(kind, JSONArray(ids))
    var reply = call(account.server + "/api/$kind/delete", "POST", authorization(context, account), json = body)
    if (reply.code == 401 && account.kind != "client") {
        synchronized(this) { access = null }
        reply = call(account.server + "/api/$kind/delete", "POST", authorization(context, account), json = body)
    }
    if (reply.code == 401) { signOut(context); throw SignedOut() }
    if (reply.code !in 200..299) throw IOException("RomM ${kind.removeSuffix("s")} delete HTTP ${reply.code}")
}

internal fun Romm.uploadAsset(context: Context, kind: String, field: String, romId: Long, emulator: String,
                        fileName: String, bytes: ByteArray, screenshot: ByteArray?): ServerSave {
    val what = kind.removeSuffix("s")
    val account = account(context) ?: throw SignedOut()
    val url = account.server + "/api/$kind?rom_id=$romId&emulator=" + URLEncoder.encode(emulator, "UTF-8")
    fun send(auth: String): Reply {
        val boundary = "slot" + System.nanoTime()
        fun part(name: String, file: String, type: String) = ("--$boundary\r\nContent-Disposition: form-data; " +
            "name=\"$name\"; filename=\"" + file.replace("\"", "") + "\"\r\nContent-Type: $type\r\n\r\n")
            .toByteArray(Charsets.UTF_8)
        val head = part(field, fileName, "application/octet-stream")
        val picture = screenshot?.takeIf { it.isNotEmpty() }?.let {
            "\r\n".toByteArray(Charsets.UTF_8) + part("screenshotFile", fileName + ".png", "image/png") + it
        } ?: ByteArray(0)
        val tail = "\r\n--$boundary--\r\n".toByteArray(Charsets.UTF_8)
        val connection = open(url, "POST", auth)
        try {
            connection.setRequestProperty("Content-Type", "multipart/form-data; boundary=$boundary")
            connection.doOutput = true
            connection.setFixedLengthStreamingMode(head.size + bytes.size + picture.size + tail.size)
            connection.outputStream.use { it.write(head); it.write(bytes); it.write(picture); it.write(tail) }
            val code = connection.responseCode
            val stream = if (code in 200..299) connection.inputStream else connection.errorStream
            return Reply(code, read(stream, MAX_JSON))
        } finally {
            connection.disconnect()
        }
    }
    var reply = send(authorization(context, account))
    if (reply.code == 401 && account.kind != "client") {
        synchronized(this) { access = null }
        reply = send(authorization(context, account))
    }
    if (reply.code == 401) { signOut(context); throw SignedOut() }
    if (reply.code == 403) throw IOException("This RomM account can't keep ${kind}")
    if (reply.code == 404 && kind == "states") throw IOException("This RomM server can't keep states")
    if (reply.code !in 200..299) throw IOException("RomM $what upload HTTP ${reply.code}")
    return serverAsset(reply.json() ?: throw IOException("RomM $what upload unreadable"))
}

/** The firmware the player keeps on RomM for one platform; none when
 *  the server or this account doesn't offer it. */
internal fun Romm.firmware(context: Context, platformId: Int): List<Pair<Long, String>> {
    val reply = authorized(context, "/api/firmware?platform_id=$platformId")
    if (reply.code != 200) return emptyList()
    val list = try { JSONArray(String(reply.body, Charsets.UTF_8)) } catch (_: Exception) { return emptyList() }
    return (0 until list.length()).mapNotNull { i ->
        val f = list.optJSONObject(i) ?: return@mapNotNull null
        if (f.optBoolean("missing_from_fs")) return@mapNotNull null
        val name = f.optString("file_name").takeIf { it.isNotBlank() } ?: return@mapNotNull null
        f.optLong("id") to name
    }
}

/** Fetches recognized missing firmware only; downloading never enables a core option. */
internal fun Romm.fetchBios(context: Context, wanted: Set<String>): List<String> {
    val systems = BiosLibrary.ROMM_AUTO_PLATFORMS
    val permitted = systems.flatMap { BiosLibrary.automaticNamesFor(it) }
        .map { it.lowercase(Locale.ROOT) }.toSet()
    val left = wanted.intersect(permitted).toMutableSet()
    val added = mutableListOf<String>()
    if (left.isEmpty()) return added
    for (console in consoles(context).filter { it.platform in systems }) {
        if (left.isEmpty()) break
        val consoleNames = BiosLibrary.automaticNamesFor(console.platform)
            .map { it.lowercase(Locale.ROOT) }.toSet()
        if (left.none { it in consoleNames }) continue
        for ((id, file) in firmware(context, console.id)) {
            val name = file.lowercase(Locale.ROOT)
            if (name !in left || name !in consoleNames) continue
            val reply = authorizedRaw(context, "/api/firmware/$id/content/" +
                URLEncoder.encode(file, "UTF-8").replace("+", "%20"), MAX_FIRMWARE)
            if (reply.code != 200) continue
            if (BiosLibrary.addIfMissing(context, name, reply.body)) {
                added += name
                left -= name
            }
        }
    }
    return added
}
