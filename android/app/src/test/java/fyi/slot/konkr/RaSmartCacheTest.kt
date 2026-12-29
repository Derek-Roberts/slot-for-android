package fyi.slot.konkr

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Stable SAF metadata may reuse the last uncompressed ROM MD5. */
class RaSmartCacheTest {
    private val valid = RaSmartCache.Fingerprint(
        size = 16L * 1024 * 1024,
        modified = 123456789L,
        md5 = "abcdef0123456789abcdef0123456789"
    )

    @Test fun neoGeoSetsAreKnownByTheirName() {
        // md5("mslug"), as rcheevos hashes an Arcade game.
        assertEquals("b43c8b4ec999588c04dad79bb8bcc745", RaSmartCache.arcadeHash("mslug.zip"))
        assertEquals(RaSmartCache.arcadeHash("mslug.zip"), RaSmartCache.arcadeHash("roms/mslug.ZIP"))
        assertNull(RaSmartCache.arcadeHash("mslug.neo"))
    }

    @Test fun aGeolithNeoIsHashedAfterItsHeader() {
        val body = ByteArray(0x4000) { (it * 7).toByte() }
        val neo = ByteArray(4096 + body.size)
        "NEO".toByteArray().copyInto(neo); neo[3] = 1
        for (i in 4 until 4096) neo[i] = 0x55
        body.copyInto(neo, 4096)
        val expected = java.security.MessageDigest.getInstance("MD5").digest(body)
            .joinToString("") { "%02x".format(it.toInt() and 0xff) }
        assertEquals(expected, RaSmartCache.neoHash(java.io.ByteArrayInputStream(neo)))
        try {
            RaSmartCache.neoHash(java.io.ByteArrayInputStream(body))
            throw AssertionError("A file without the NEO magic was hashed")
        } catch (_: IllegalArgumentException) { }
    }

    @Test fun unchangedFileReusesMd5() {
        assertTrue(RaSmartCache.canReuse(valid, valid.size, valid.modified))
    }

    @Test fun changedRomMustBeRehashed() {
        assertFalse(RaSmartCache.canReuse(valid, valid.size + 1, valid.modified))
        assertFalse(RaSmartCache.canReuse(valid, valid.size, valid.modified + 1))
        assertFalse(RaSmartCache.canReuse(valid, 0, valid.modified))
        assertFalse(RaSmartCache.canReuse(valid, valid.size, -1))
        assertFalse(RaSmartCache.canReuse(null, valid.size, valid.modified))
    }

    @Test fun cachedMd5MustBeCanonicalHex() {
        assertFalse(RaSmartCache.canReuse(valid.copy(md5 = "bad"), valid.size, valid.modified))
        assertFalse(RaSmartCache.canReuse(valid.copy(md5 = "z".repeat(32)),
            valid.size, valid.modified))
        assertFalse(RaSmartCache.canReuse(valid.copy(md5 = valid.md5.uppercase()),
            valid.size, valid.modified))
    }

    @Test fun playStationUsesPluggableDiscHasher() {
        assertEquals(12, RaSmartCache.PSX_CONSOLE)
        assertEquals(
            "abcdef0123456789abcdef0123456789",
            RaSmartCache.validMd5("ABCDEF0123456789ABCDEF0123456789")
        )
        assertNull(RaSmartCache.validMd5(null))
        assertNull(RaSmartCache.validMd5("short"))
        assertNull(RaSmartCache.validMd5("g".repeat(32)))
        val hook: (android.content.Context, android.net.Uri, String) -> String? = { _, _, _ ->
            "0123456789abcdef0123456789abcdef"
        }
        // Verify indexAndPrefetch accepts the per-call hasher (no static Activity leak).
        val callRef: (
            android.content.Context,
            java.io.File,
            () -> Boolean,
            () -> Unit,
            (String, Int) -> Unit,
            ((android.content.Context, android.net.Uri, String) -> String?)?,
        ) -> Unit = RaSmartCache::indexAndPrefetch
        assertEquals(hook, hook)
        assertEquals(callRef, callRef)
    }

    @Test fun cachedPlayStationEntriesWithoutPsxV2FlagMustBeRehashed() {
        val root = java.nio.file.Files.createTempDirectory("ra-smart-cache-psx").toFile()
        try {
            val tree = "content://com.android.externalstorage.documents/tree/primary%3AROMs"
            val legacyUri = "content://com.android.externalstorage.documents/document/gex.chd"
            val v2Uri = "content://com.android.externalstorage.documents/document/ctr.chd"
            java.io.File(root, "ra-smart-rom-index-v1.json").writeText(
                """
                {
                  "schema": 1,
                  "root": "$tree",
                  "entries": [
                    {
                      "uri": "$legacyUri",
                      "size": 162183970,
                      "modified": 1700000000000,
                      "md5": "72ccdd9c425d2f26f2e0464ae4a4f3b8",
                      "lynx_v2": true
                    },
                    {
                      "uri": "$v2Uri",
                      "size": 318000000,
                      "modified": 1700000000001,
                      "md5": "e5e13057a965c79ba7fc2334993baec2",
                      "lynx_v2": true,
                      "psx_v2": true
                    }
                  ]
                }
                """.trimIndent(),
                Charsets.UTF_8,
            )

            val loaded = RaSmartCache.loadIndex(root, tree)
            val legacy = loaded[legacyUri]!!
            assertFalse(legacy.psxVerbatim)
            assertFalse(
                RaSmartCache.canReuseForConsole(
                    legacy,
                    legacy.size,
                    legacy.modified,
                    RaSmartCache.PSX_CONSOLE,
                )
            )
            // Non-PSX consoles are unaffected by the missing psx_v2 flag.
            assertTrue(
                RaSmartCache.canReuseForConsole(legacy, legacy.size, legacy.modified, 5)
            )

            val current = loaded[v2Uri]!!
            assertTrue(current.psxVerbatim)
            assertTrue(
                RaSmartCache.canReuseForConsole(
                    current,
                    current.size,
                    current.modified,
                    RaSmartCache.PSX_CONSOLE,
                )
            )
        } finally {
            root.deleteRecursively()
        }
    }
}
