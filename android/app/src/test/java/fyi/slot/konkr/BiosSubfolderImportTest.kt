package fyi.slot.konkr

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** 1-level BIOS subfolder import: system-folder matching, root precedence, and provenance. */
class BiosSubfolderImportTest {
    private fun psxBios(tag: Byte): ByteArray = ByteArray(524_288).also { it[0] = tag }
    private fun gbaBios(tag: Byte): ByteArray = ByteArray(16_384).also { it[0] = 0x18; it[1] = tag }
    private fun zipBios(tag: Byte): ByteArray = ByteArray(64).also {
        it[0] = 'P'.code.toByte()
        it[1] = 'K'.code.toByte()
        it[2] = 3
        it[3] = 4
        it[4] = tag
    }

    @Test fun importsBiosFromMatchingSystemSubfoldersCaseInsensitively() {
        val psx5501 = psxBios(1)
        val psx5500 = psxBios(2)
        val psxPsp = psxBios(3)
        val gba = gbaBios(4)
        val neogeo = zipBios(5)

        val root = listOf(
            BiosLibrary.Entry("d-psx", "psx", isDir = true),
            BiosLibrary.Entry("d-ps1", "PS1", isDir = true),
            BiosLibrary.Entry("d-playstation", "PlayStation", isDir = true),
            BiosLibrary.Entry("d-gba", "GBA", isDir = true),
            BiosLibrary.Entry("d-neogeo", "neogeo", isDir = true),
        )
        val children = mapOf(
            "d-psx" to listOf(BiosLibrary.Entry("f-5501", "scph5501.bin", isDir = false, size = 524_288)),
            "d-ps1" to listOf(BiosLibrary.Entry("f-5500", "SCPH5500.BIN", isDir = false, size = 524_288)),
            "d-playstation" to listOf(BiosLibrary.Entry("f-psp", "psxonpsp660.bin", isDir = false, size = 524_288)),
            "d-gba" to listOf(BiosLibrary.Entry("f-gba", "gba_bios.bin", isDir = false, size = 16_384)),
            "d-neogeo" to listOf(BiosLibrary.Entry("f-neo", "neogeo.zip", isDir = false, size = 64)),
        )
        val files = mapOf(
            "f-5501" to psx5501,
            "f-5500" to psx5500,
            "f-psp" to psxPsp,
            "f-gba" to gba,
            "f-neo" to neogeo,
        )

        val scan = BiosLibrary.collectBios(root, children::get) { id, _, _ -> files.getValue(id) }
        assertEquals(
            setOf("scph5501.bin", "scph5500.bin", "psxonpsp660.bin", "gba_bios.bin", "neogeo.zip"),
            scan.found.keys
        )
        assertEquals(scan.found.keys, scan.listed)
        assertArrayEquals(psx5501, scan.found["scph5501.bin"])
        assertArrayEquals(psx5500, scan.found["scph5500.bin"])
        assertArrayEquals(psxPsp, scan.found["psxonpsp660.bin"])
        assertArrayEquals(gba, scan.found["gba_bios.bin"])
        assertArrayEquals(neogeo, scan.found["neogeo.zip"])
        assertFalse(BiosLibrary.canRemove("hash", "hash", "scph5501.bin" in scan.listed))
    }

    @Test fun topLevelFilesAlwaysTakeStrictPrecedenceOverSubfolders() {
        val rootNeo = zipBios(10)
        val subNeo = zipBios(20)
        val rootPsx = psxBios(30)
        val subPsx = psxBios(40)
        val readIds = mutableListOf<String>()

        val root = listOf(
            BiosLibrary.Entry("d-neogeo", "neogeo", isDir = true),
            BiosLibrary.Entry("d-psx", "psx", isDir = true),
            BiosLibrary.Entry("f-root-neo", "neogeo.zip", isDir = false, size = 64),
            BiosLibrary.Entry("f-root-psx", "scph5501.bin", isDir = false, size = 524_288),
        )
        val children = mapOf(
            "d-neogeo" to listOf(BiosLibrary.Entry("f-sub-neo", "neogeo.zip", isDir = false, size = 64)),
            "d-psx" to listOf(BiosLibrary.Entry("f-sub-psx", "scph5501.bin", isDir = false, size = 524_288)),
        )
        val files = mapOf(
            "f-root-neo" to rootNeo,
            "f-sub-neo" to subNeo,
            "f-root-psx" to rootPsx,
            "f-sub-psx" to subPsx,
        )

        val scan = BiosLibrary.collectBios(root, children::get) { id, _, _ ->
            readIds.add(id)
            files.getValue(id)
        }
        assertArrayEquals(rootNeo, scan.found["neogeo.zip"])
        assertArrayEquals(rootPsx, scan.found["scph5501.bin"])
        assertEquals(listOf("f-root-neo", "f-root-psx"), readIds)
    }

    @Test fun unrelatedAndCrossSystemSubfoldersAreIgnored() {
        val listedDirs = mutableListOf<String>()
        val root = listOf(
            BiosLibrary.Entry("d-aes", "neogeoaes", isDir = true),
            BiosLibrary.Entry("d-fbneo", "fbneo", isDir = true),
            BiosLibrary.Entry("d-dc", "dc", isDir = true),
            BiosLibrary.Entry("d-psx", "psx", isDir = true),
            BiosLibrary.Entry("d-gba", "gba", isDir = true),
        )
        val children = mapOf(
            "d-aes" to listOf(BiosLibrary.Entry("f-aes-neo", "neogeo.zip", isDir = false, size = 64)),
            "d-fbneo" to listOf(BiosLibrary.Entry("f-fb-neo", "neogeo.zip", isDir = false, size = 64)),
            "d-dc" to listOf(BiosLibrary.Entry("f-dc", "dc_boot.bin", isDir = false, size = 64)),
            // Wrong-system BIOS inside otherwise valid system folders must not match.
            "d-psx" to listOf(BiosLibrary.Entry("f-wrong-neo", "neogeo.zip", isDir = false, size = 64)),
            "d-gba" to listOf(BiosLibrary.Entry("f-wrong-psx", "scph5501.bin", isDir = false, size = 524_288)),
        )

        val scan = BiosLibrary.collectBios(
            root,
            listDir = { id ->
                listedDirs.add(id)
                children[id]
            },
            readBounded = { id, _, _ -> error("Unexpected read of $id") }
        )
        assertTrue(scan.found.isEmpty())
        assertTrue(scan.listed.isEmpty())
        assertEquals(listOf("d-gba", "d-psx"), listedDirs)
    }

    @Test fun nestedSubdirectoriesBeyondOneLevelAreSkipped() {
        val listedDirs = mutableListOf<String>()
        val root = listOf(BiosLibrary.Entry("d-psx", "psx", isDir = true))
        val children = mapOf(
            "d-psx" to listOf(BiosLibrary.Entry("d-nested", "nested", isDir = true)),
            "d-nested" to listOf(BiosLibrary.Entry("f-deep", "scph5501.bin", isDir = false, size = 524_288)),
        )

        val scan = BiosLibrary.collectBios(
            root,
            listDir = { id ->
                listedDirs.add(id)
                children[id]
            },
            readBounded = { id, _, _ -> error("Unexpected read of $id") }
        )
        assertTrue(scan.found.isEmpty())
        assertTrue(scan.listed.isEmpty())
        assertEquals(listOf("d-psx"), listedDirs)
    }

    @Test fun canonicalSystemFolderAliasWinsOverSecondaryAlias() {
        val fromPsx = psxBios(1)
        val fromPs1 = psxBios(2)
        val root = listOf(
            // Listed in reverse priority order to verify deterministic sorting.
            BiosLibrary.Entry("d-ps1", "ps1", isDir = true),
            BiosLibrary.Entry("d-psx", "psx", isDir = true),
        )
        val children = mapOf(
            "d-ps1" to listOf(BiosLibrary.Entry("f-ps1", "scph5501.bin", isDir = false, size = 524_288)),
            "d-psx" to listOf(BiosLibrary.Entry("f-psx", "scph5501.bin", isDir = false, size = 524_288)),
        )
        val files = mapOf("f-ps1" to fromPs1, "f-psx" to fromPsx)

        val scan = BiosLibrary.collectBios(root, children::get) { id, _, _ -> files.getValue(id) }
        assertArrayEquals(fromPsx, scan.found["scph5501.bin"])
        assertTrue("scph5501.bin" in scan.listed)
    }
}
