package fyi.slot.konkr

import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import fyi.slot.konkr.Romm.Game
import fyi.slot.konkr.Romm.SignedOut
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.net.URLEncoder
import java.util.Locale
import java.util.zip.ZipFile

/* Downloading a game into the player's ROM folder, in its system's folder. */

private const val MAX_PSX_ARCHIVE_ENTRIES = 512

/** The folder for a game's system in the ROM folder: an existing one by
 *  any of its usual names, else made with ES-DE's. The ROM folder itself
 *  when it is that system's folder. With its name as a scan sees it
 *  ("" for the ROM folder itself). */
internal fun Romm.systemFolder(context: Context, tree: Uri, game: Game): Pair<Uri, String> {
    val resolver = context.contentResolver
    val rootId = DocumentsContract.getTreeDocumentId(tree)
    val root = DocumentsContract.buildDocumentUriUsingTree(tree, rootId)
    val wanted = folderNames(game.slug, game.platform)
    resolver.query(root, arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME), null, null, null)?.use {
        if (it.moveToFirst() && (it.getString(0) ?: "").lowercase(Locale.ROOT) in wanted) return root to ""
    }
    val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, rootId)
    val found = HashMap<String, String>()
    resolver.query(children, arrayOf(DocumentsContract.Document.COLUMN_DOCUMENT_ID,
        DocumentsContract.Document.COLUMN_DISPLAY_NAME, DocumentsContract.Document.COLUMN_MIME_TYPE),
        null, null, null)?.use {
        while (it.moveToNext()) {
            if (it.getString(2) != DocumentsContract.Document.MIME_TYPE_DIR) continue
            found[it.getString(1).lowercase(Locale.ROOT)] = it.getString(0)
        }
    }
    wanted.firstOrNull { it in found }?.let {
        return DocumentsContract.buildDocumentUriUsingTree(tree, found.getValue(it)) to it
    }
    return (DocumentsContract.createDocument(resolver, root, DocumentsContract.Document.MIME_TYPE_DIR, wanted.first())
        ?: throw IOException("Couldn't make the ${wanted.first()} folder")) to wanted.first()
}

internal fun Romm.childNamed(context: Context, tree: Uri, folder: Uri, name: String): Uri? {
    val id = DocumentsContract.getDocumentId(folder)
    val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, id)
    context.contentResolver.query(children, arrayOf(DocumentsContract.Document.COLUMN_DOCUMENT_ID,
        DocumentsContract.Document.COLUMN_DISPLAY_NAME), null, null, null)?.use {
        while (it.moveToNext()) {
            if (it.getString(1).equals(name, ignoreCase = true)) {
                return DocumentsContract.buildDocumentUriUsingTree(tree, it.getString(0))
            }
        }
    }
    return null
}

private fun Romm.childDirNamed(context: Context, tree: Uri, folder: Uri, name: String): Uri? {
    val id = DocumentsContract.getDocumentId(folder)
    val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, id)
    context.contentResolver.query(children, arrayOf(DocumentsContract.Document.COLUMN_DOCUMENT_ID,
        DocumentsContract.Document.COLUMN_DISPLAY_NAME, DocumentsContract.Document.COLUMN_MIME_TYPE),
        null, null, null)?.use {
        while (it.moveToNext()) {
            if (it.getString(2) == DocumentsContract.Document.MIME_TYPE_DIR &&
                it.getString(1).equals(name, ignoreCase = true)) {
                return DocumentsContract.buildDocumentUriUsingTree(tree, it.getString(0))
            }
        }
    }
    return null
}

/** True for macOS metadata entries that should be skipped when unpacking archives. */
internal fun Romm.isArchiveJunk(entryName: String): Boolean {
    val normalized = entryName.replace('\\', '/').trimStart('/')
    if (normalized.isEmpty()) return true
    val segments = normalized.split('/')
    if (segments.any { it.equals("__MACOSX", ignoreCase = true) }) return true
    val base = segments.last()
    return base.startsWith("._") || base.equals(".DS_Store", ignoreCase = true)
}

/** Validates and normalizes an archive entry path against zip-slip attacks.
 *  Returns null if the path is unsafe (absolute, drive-prefixed, NUL, or contains ".."). */
internal fun Romm.safeZipRelativePath(entryName: String): String? {
    if (entryName.isEmpty() || '\u0000' in entryName) return null
    var normalized = entryName.replace('\\', '/')
    while (normalized.startsWith("./")) normalized = normalized.removePrefix("./")
    if (normalized.isEmpty() || normalized.startsWith("/") || ':' in normalized) return null
    val segments = normalized.split('/')
    val clean = ArrayList<String>(segments.size)
    for (seg in segments) {
        if (seg.isEmpty() || seg == "." || seg == "..") return null
        clean.add(seg)
    }
    return clean.joinToString("/")
}

/** Strips a single redundant top-level folder shared by every extracted path. */
internal fun Romm.stripCommonRoot(paths: List<String>): List<String> {
    if (paths.isEmpty() || paths.any { '/' !in it }) return paths
    val first = paths[0].substringBefore('/')
    return if (paths.all { it.substringBefore('/').equals(first, ignoreCase = true) }) {
        paths.map { it.substringAfter('/') }
    } else paths
}

/** Generates a .m3u playlist body when an extracted PS1 archive holds multiple
 *  discs (.cue or .chd/.pbp/.iso) without an existing .m3u file. */
internal fun Romm.autoM3uContent(relativePaths: List<String>): String? {
    if (relativePaths.any { it.endsWith(".m3u", ignoreCase = true) }) return null
    val cues = relativePaths.filter { it.endsWith(".cue", ignoreCase = true) }
    val discs = if (cues.isNotEmpty()) cues else relativePaths.filter { path ->
        val ext = path.substringAfterLast('.', "").lowercase(Locale.ROOT)
        ext in setOf("chd", "pbp", "iso")
    }
    if (discs.size < 2) return null
    return discs.sortedBy { it.lowercase(Locale.ROOT) }.joinToString("\n", postfix = "\n")
}

/** Picks the primary launchable PlayStation file from an extracted archive. */
internal fun Romm.selectPrimaryPsxFile(relativePaths: List<String>): String? {
    val priority = listOf("m3u", "cue", "chd", "pbp", "iso")
    for (wanted in priority) {
        val matches = relativePaths.filter {
            it.substringAfterLast('.', "").lowercase(Locale.ROOT) == wanted
        }
        if (matches.isNotEmpty()) return matches.sortedBy { it.lowercase(Locale.ROOT) }.first()
    }
    return null
}

/** Downloads one game into its system's folder. Written as "<name>.part"
 *  and renamed when whole, so a cut download never shows on the shelf.
 *  Multi-file or zipped PlayStation 1 games are unpacked into psx/<stem>/.
 *  The game's file, there already or just saved, for the shelf. */
internal fun Romm.download(context: Context, tree: Uri, game: Game, progress: (Long, Long) -> Unit): RomLibrary.SavedFile {
    val account = account(context) ?: throw SignedOut()
    val (folder, folderName) = systemFolder(context, tree, game)
    if (game.platform == Systems.PSX && (game.multi || game.file.endsWith(".zip", ignoreCase = true))) {
        return downloadPsxArchive(context, tree, folder, account, game, progress)
    }
    // Already there, under its name or the one Android gave it.
    val stored = storedName(game.file)
    (childNamed(context, tree, folder, game.file)
        ?: stored.takeIf { it != game.file }?.let { childNamed(context, tree, folder, it) })
        ?.let { return RomLibrary.SavedFile(it, folderName) }
    for (part in setOf(game.file + ".part", stored + ".part")) {
        childNamed(context, tree, folder, part)?.let {
            DocumentsContract.deleteDocument(context.contentResolver, it)
        }
    }
    val readTimeoutMs = if (game.platform == Systems.PSX) 120_000 else 60_000
    val path = "/api/roms/${game.id}/content/" + URLEncoder.encode(game.file, "UTF-8").replace("+", "%20")
    var connection = open(account.server + path, "GET", authorization(context, account))
    connection.readTimeout = readTimeoutMs
    try {
        var code = connection.responseCode
        if (code == 401 && account.kind == "oauth") {
            connection.disconnect()
            synchronized(this) { access = null }
            connection = open(account.server + path, "GET", authorization(context, account))
            connection.readTimeout = readTimeoutMs
            code = connection.responseCode
        }
        if (code == 401) { signOut(context); throw SignedOut() }
        if (code != 200) throw IOException("RomM download HTTP $code")
        val total = connection.contentLengthLong.takeIf { it > 0 } ?: game.size
        val part = DocumentsContract.createDocument(context.contentResolver, folder,
            "application/octet-stream", game.file + ".part") ?: throw IOException("Couldn't write the ROM")
        var whole = false
        try {
            (context.contentResolver.openOutputStream(part, "w") ?: throw IOException("Couldn't write the ROM")).use { out ->
                copy(connection.inputStream, out, total, progress)
            }
            whole = true
        } finally {
            if (!whole) try { DocumentsContract.deleteDocument(context.contentResolver, part) } catch (_: Exception) {}
        }
        val file = DocumentsContract.renameDocument(context.contentResolver, part, game.file)
            ?: throw IOException("Couldn't name the ROM")
        return RomLibrary.SavedFile(file, folderName)
    } finally {
        connection.disconnect()
    }
}

private fun Romm.downloadPsxArchive(
    context: Context,
    tree: Uri,
    systemDir: Uri,
    account: Romm.Account,
    game: Game,
    progress: (Long, Long) -> Unit,
): RomLibrary.SavedFile {
    val resolver = context.contentResolver
    val bare = game.file.replace(Regex("""\.zip$""", RegexOption.IGNORE_CASE), "").ifBlank { game.title }
    val stem = storedName(bare).trim().trimEnd('.')
        .takeIf { it.isNotEmpty() && it != "." && it != ".." } ?: "psx-${game.id}"

    // If psx/<stem>/ already holds a playable PlayStation disc, reuse it.
    childDirNamed(context, tree, systemDir, stem)?.let { existingDir ->
        val existingFiles = LinkedHashMap<String, Uri>()
        val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, DocumentsContract.getDocumentId(existingDir))
        resolver.query(children, arrayOf(DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME, DocumentsContract.Document.COLUMN_MIME_TYPE),
            null, null, null)?.use { cursor ->
            while (cursor.moveToNext()) {
                if (cursor.getString(2) == DocumentsContract.Document.MIME_TYPE_DIR) continue
                val childId = cursor.getString(0) ?: continue
                val childName = cursor.getString(1) ?: continue
                existingFiles[childName] = DocumentsContract.buildDocumentUriUsingTree(tree, childId)
            }
        }
        selectPrimaryPsxFile(existingFiles.keys.toList())?.let { primary ->
            return RomLibrary.SavedFile(existingFiles.getValue(primary), stem)
        }
    }

    val remoteFile = if (game.file.endsWith(".zip", ignoreCase = true)) game.file else "${game.file}.zip"
    val path = "/api/roms/${game.id}/content/" + URLEncoder.encode(remoteFile, "UTF-8").replace("+", "%20")
    val tempZip = File(context.cacheDir, "romm-psx-${game.id}.zip.part")
    try {
        var connection = open(account.server + path, "GET", authorization(context, account))
        connection.readTimeout = 120_000
        try {
            var code = connection.responseCode
            if (code == 401 && account.kind == "oauth") {
                connection.disconnect()
                synchronized(this) { access = null }
                connection = open(account.server + path, "GET", authorization(context, account))
                connection.readTimeout = 120_000
                code = connection.responseCode
            }
            if (code == 401) { signOut(context); throw SignedOut() }
            if (code != 200) throw IOException("RomM download HTTP $code")
            val total = connection.contentLengthLong.takeIf { it > 0 } ?: game.size
            tempZip.parentFile?.mkdirs()
            tempZip.outputStream().buffered().use { out ->
                copyBounded(connection.inputStream, out, total, RomSource.MAX_PSX_BYTES, progress)
            }
        } finally {
            connection.disconnect()
        }

        val gameDir = childDirNamed(context, tree, systemDir, stem)
            ?: DocumentsContract.createDocument(resolver, systemDir, DocumentsContract.Document.MIME_TYPE_DIR, stem)
            ?: throw IOException("Couldn't make the $stem folder")

        val dirCache = HashMap<String, Uri>()
        dirCache[""] = gameDir
        fun ensureDir(relDir: String): Uri {
            dirCache[relDir]?.let { return it }
            val parentRel = relDir.substringBeforeLast('/', "")
            val name = relDir.substringAfterLast('/')
            val parent = ensureDir(parentRel)
            val created = childDirNamed(context, tree, parent, name)
                ?: DocumentsContract.createDocument(resolver, parent, DocumentsContract.Document.MIME_TYPE_DIR, name)
                ?: throw IOException("Couldn't make the $name folder")
            dirCache[relDir] = created
            return created
        }

        val extracted = LinkedHashMap<String, Uri>()
        ZipFile(tempZip).use { zip ->
            val rawEntries = ArrayList<Pair<java.util.zip.ZipEntry, String>>()
            val entries = zip.entries()
            while (entries.hasMoreElements()) {
                val entry = entries.nextElement()
                if (entry.isDirectory || isArchiveJunk(entry.name)) continue
                if (rawEntries.size >= MAX_PSX_ARCHIVE_ENTRIES) {
                    throw IOException("Archive contains too many files")
                }
                val safe = safeZipRelativePath(entry.name)
                    ?: throw IOException("Unsafe archive path: ${entry.name}")
                if (entry.size > RomSource.MAX_PSX_BYTES) {
                    throw IOException("Archive entry exceeds size limit")
                }
                rawEntries.add(entry to safe)
            }
            val stripped = stripCommonRoot(rawEntries.map { it.second })
            var totalUnpacked = 0L
            for (i in rawEntries.indices) {
                val entry = rawEntries[i].first
                val relPath = stripped[i]
                val rawDir = relPath.substringBeforeLast('/', "")
                val relDir = if (rawDir.isEmpty()) "" else rawDir.split('/').joinToString("/") { storedName(it) }
                val fileName = storedName(relPath.substringAfterLast('/'))
                val targetDir = ensureDir(relDir)
                for (existing in setOf(fileName, "$fileName.part")) {
                    childNamed(context, tree, targetDir, existing)?.let {
                        DocumentsContract.deleteDocument(resolver, it)
                    }
                }
                val part = DocumentsContract.createDocument(resolver, targetDir,
                    "application/octet-stream", "$fileName.part")
                    ?: throw IOException("Couldn't write $fileName")
                var whole = false
                try {
                    (resolver.openOutputStream(part, "w") ?: throw IOException("Couldn't write $fileName")).use { out ->
                        zip.getInputStream(entry).use { input ->
                            val buffer = ByteArray(64 * 1024)
                            while (true) {
                                val n = input.read(buffer)
                                if (n < 0) break
                                totalUnpacked += n
                                if (totalUnpacked > RomSource.MAX_PSX_BYTES) {
                                    throw IOException("Archive exceeds 4 GiB uncompressed")
                                }
                                out.write(buffer, 0, n)
                            }
                        }
                    }
                    whole = true
                } finally {
                    if (!whole) try { DocumentsContract.deleteDocument(resolver, part) } catch (_: Exception) {}
                }
                val finalUri = DocumentsContract.renameDocument(resolver, part, fileName)
                    ?: throw IOException("Couldn't name $fileName")
                val finalRel = if (relDir.isEmpty()) fileName else "$relDir/$fileName"
                extracted[finalRel] = finalUri
            }
        }

        // Auto-create <stem>.m3u when multiple discs exist without a playlist.
        autoM3uContent(extracted.keys.toList())?.let { playlist ->
            val m3uName = "$stem.m3u"
            for (existing in setOf(m3uName, "$m3uName.part")) {
                childNamed(context, tree, gameDir, existing)?.let {
                    DocumentsContract.deleteDocument(resolver, it)
                }
            }
            val part = DocumentsContract.createDocument(resolver, gameDir,
                "application/octet-stream", "$m3uName.part")
                ?: throw IOException("Couldn't write $m3uName")
            var whole = false
            try {
                (resolver.openOutputStream(part, "w") ?: throw IOException("Couldn't write $m3uName")).use { out ->
                    out.write(playlist.toByteArray(Charsets.UTF_8))
                }
                whole = true
            } finally {
                if (!whole) try { DocumentsContract.deleteDocument(resolver, part) } catch (_: Exception) {}
            }
            val m3uUri = DocumentsContract.renameDocument(resolver, part, m3uName)
                ?: throw IOException("Couldn't name $m3uName")
            extracted[m3uName] = m3uUri
        }

        val primary = selectPrimaryPsxFile(extracted.keys.toList())
            ?: throw IOException("Archive contains no PlayStation disc image")
        return RomLibrary.SavedFile(extracted.getValue(primary), stem)
    } finally {
        tempZip.delete()
    }
}

private fun Romm.copyBounded(
    input: InputStream,
    out: OutputStream,
    total: Long,
    limit: Long,
    progress: (Long, Long) -> Unit,
) {
    input.use {
        val buffer = ByteArray(64 * 1024)
        var done = 0L
        var told = 0L
        while (true) {
            val n = it.read(buffer)
            if (n < 0) break
            done += n
            if (done > limit) throw IOException("RomM download exceeds size limit")
            out.write(buffer, 0, n)
            if (done - told >= 256 * 1024) { told = done; progress(done, total) }
        }
        progress(done, total)
    }
}

internal fun Romm.copy(input: InputStream, out: OutputStream, total: Long, progress: (Long, Long) -> Unit) {
    input.use {
        val buffer = ByteArray(64 * 1024)
        var done = 0L
        var told = 0L
        while (true) {
            val n = it.read(buffer)
            if (n < 0) break
            out.write(buffer, 0, n)
            done += n
            if (done - told >= 256 * 1024) { told = done; progress(done, total) }
        }
        progress(done, total)
    }
}
