//! DEFLATE/Zlib (via workspace `flate2`) and pure-Rust LZMA1 decoders for
//! PlayStation 1 optical disc containers (`.pbp` and `.chd`).

use std::io::Read;

use flate2::read::{DeflateDecoder, ZlibDecoder};

fn read_bounded<R: Read>(mut decoder: R, max_out: usize, label: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let limit = (max_out as u64).saturating_add(1);
    decoder
        .by_ref()
        .take(limit)
        .read_to_end(&mut out)
        .map_err(|e| format!("{label}: {e}"))?;
    if out.len() > max_out {
        return Err(format!("{label}: output exceeds {max_out} bytes"));
    }
    Ok(out)
}

/// Inflate a raw RFC 1951 DEFLATE stream (no zlib/gzip header).
pub(crate) fn inflate_raw(src: &[u8], max_out: usize) -> Result<Vec<u8>, String> {
    read_bounded(DeflateDecoder::new(src), max_out, "Inflate failed")
}

/// Inflate a zlib-wrapped DEFLATE stream (RFC 1950), validating the Adler-32 trailer.
pub(crate) fn inflate_zlib(src: &[u8], max_out: usize) -> Result<Vec<u8>, String> {
    read_bounded(ZlibDecoder::new(src), max_out, "Zlib inflate failed")
}

struct RangeDecoder<'a> {
    data: &'a [u8],
    pos: usize,
    range: u32,
    code: u32,
    overread: usize,
}

impl<'a> RangeDecoder<'a> {
    fn new(data: &'a [u8]) -> Result<Self, String> {
        if data.len() < 5 || data[0] != 0 {
            return Err("Invalid LZMA1 stream header".into());
        }
        let code = u32::from_be_bytes([data[1], data[2], data[3], data[4]]);
        Ok(Self {
            data,
            pos: 5,
            range: 0xFFFF_FFFF,
            code,
            overread: 0,
        })
    }

    #[inline]
    fn normalize(&mut self) -> Result<(), String> {
        if self.range < 0x0100_0000 {
            let byte = if self.pos < self.data.len() {
                let b = self.data[self.pos];
                self.pos += 1;
                b
            } else {
                self.overread += 1;
                if self.overread > 8 {
                    return Err("Unexpected end of LZMA1 stream".into());
                }
                0
            };
            self.range <<= 8;
            self.code = (self.code << 8) | byte as u32;
        }
        Ok(())
    }

    #[inline]
    fn decode_bit(&mut self, prob: &mut u16) -> Result<u32, String> {
        let p = *prob as u32;
        let bound = (self.range >> 11) * p;
        if self.code < bound {
            self.range = bound;
            *prob = (p + ((2048 - p) >> 5)) as u16;
            self.normalize()?;
            Ok(0)
        } else {
            self.range -= bound;
            self.code -= bound;
            *prob = (p - (p >> 5)) as u16;
            self.normalize()?;
            Ok(1)
        }
    }

    fn decode_direct_bits(&mut self, count: u32) -> Result<u32, String> {
        let mut res = 0u32;
        for _ in 0..count {
            self.range >>= 1;
            self.code = self.code.wrapping_sub(self.range);
            let t = 0u32.wrapping_sub(self.code >> 31);
            self.code = self.code.wrapping_add(self.range & t);
            res = (res << 1) | t.wrapping_add(1);
            self.normalize()?;
        }
        Ok(res)
    }

    fn decode_bit_tree(&mut self, probs: &mut [u16], num_bits: u32) -> Result<u32, String> {
        let mut m = 1usize;
        for _ in 0..num_bits {
            m = (m << 1) | self.decode_bit(&mut probs[m])? as usize;
        }
        Ok((m - (1usize << num_bits)) as u32)
    }

    fn decode_reverse_bit_tree(&mut self, probs: &mut [u16], num_bits: u32) -> Result<u32, String> {
        let mut m = 1usize;
        let mut sym = 0u32;
        for i in 0..num_bits {
            let bit = self.decode_bit(&mut probs[m])?;
            m = (m << 1) | bit as usize;
            sym |= bit << i;
        }
        Ok(sym)
    }
}

struct LzmaLenDecoder {
    choice: u16,
    choice2: u16,
    low: [[u16; 8]; 16],
    mid: [[u16; 8]; 16],
    high: [u16; 256],
}

impl LzmaLenDecoder {
    fn new() -> Self {
        Self {
            choice: 1024,
            choice2: 1024,
            low: [[1024; 8]; 16],
            mid: [[1024; 8]; 16],
            high: [1024; 256],
        }
    }

    fn decode(&mut self, rc: &mut RangeDecoder<'_>, pos_state: usize) -> Result<u32, String> {
        if rc.decode_bit(&mut self.choice)? == 0 {
            rc.decode_bit_tree(&mut self.low[pos_state], 3)
        } else if rc.decode_bit(&mut self.choice2)? == 0 {
            Ok(8 + rc.decode_bit_tree(&mut self.mid[pos_state], 3)?)
        } else {
            Ok(16 + rc.decode_bit_tree(&mut self.high, 8)?)
        }
    }
}

/// Decompress a raw LZMA1 stream (no 5-byte props / 8-byte length header)
/// with the specified `(lc, lp, pb)` properties into `expected_len` bytes.
/// CHD `lzma` and `cdlz` codecs use `lc = 3, lp = 0, pb = 2`.
pub(crate) fn decompress_lzma1(
    src: &[u8],
    expected_len: usize,
    lc: u32,
    lp: u32,
    pb: u32,
) -> Result<Vec<u8>, String> {
    if lc > 8 || lp > 4 || pb > 4 || lc + lp > 8 {
        return Err("Invalid LZMA1 properties".into());
    }
    if expected_len == 0 {
        return Ok(Vec::new());
    }
    let mut rc = RangeDecoder::new(src)?;
    let pos_mask = (1usize << pb) - 1;
    let lp_mask = (1usize << lp) - 1;

    let mut is_match = [[1024u16; 16]; 12];
    let mut is_rep = [1024u16; 12];
    let mut is_rep_g0 = [1024u16; 12];
    let mut is_rep_g1 = [1024u16; 12];
    let mut is_rep_g2 = [1024u16; 12];
    let mut is_rep0_long = [[1024u16; 16]; 12];
    let mut pos_slot = [[1024u16; 64]; 4];
    let mut pos_decoders = [1024u16; 115];
    let mut align = [1024u16; 16];
    let mut len_dec = LzmaLenDecoder::new();
    let mut rep_len_dec = LzmaLenDecoder::new();
    let mut literals = vec![1024u16; 0x300usize << (lc + lp)];

    let mut out = Vec::with_capacity(expected_len);
    let mut state = 0usize;
    // 1-based match distances, matching Igor Pavlov's LzmaDec.c.
    let mut reps = [1u32; 4];

    while out.len() < expected_len {
        let pos_state = out.len() & pos_mask;
        if rc.decode_bit(&mut is_match[state][pos_state])? == 0 {
            let prev_byte = out.last().copied().unwrap_or(0) as usize;
            let lit_state = ((out.len() & lp_mask) << lc) + (prev_byte >> (8 - lc));
            let probs = &mut literals[lit_state * 0x300..(lit_state + 1) * 0x300];
            let mut sym = 1usize;
            if state >= 7 {
                let rep0 = reps[0] as usize;
                if rep0 > out.len() {
                    return Err("Corrupt LZMA1 literal match byte".into());
                }
                let mut match_byte = out[out.len() - rep0];
                while sym < 0x100 {
                    let match_bit = ((match_byte >> 7) & 1) as usize;
                    match_byte <<= 1;
                    let bit = rc.decode_bit(&mut probs[0x100 + (match_bit << 8) + sym])? as usize;
                    sym = (sym << 1) | bit;
                    if match_bit != bit {
                        break;
                    }
                }
            }
            while sym < 0x100 {
                sym = (sym << 1) | rc.decode_bit(&mut probs[sym])? as usize;
            }
            out.push((sym - 0x100) as u8);
            state = if state < 4 {
                0
            } else if state < 10 {
                state - 3
            } else {
                state - 6
            };
        } else {
            let len: usize;
            if rc.decode_bit(&mut is_rep[state])? == 1 {
                if out.is_empty() {
                    return Err("LZMA1 rep match at empty output".into());
                }
                if rc.decode_bit(&mut is_rep_g0[state])? == 0 {
                    if rc.decode_bit(&mut is_rep0_long[state][pos_state])? == 0 {
                        state = if state < 7 { 9 } else { 11 };
                        let rep0 = reps[0] as usize;
                        if rep0 > out.len() {
                            return Err("Corrupt LZMA1 short rep distance".into());
                        }
                        let b = out[out.len() - rep0];
                        out.push(b);
                        continue;
                    }
                } else {
                    let dist = if rc.decode_bit(&mut is_rep_g1[state])? == 0 {
                        reps[1]
                    } else {
                        let d = if rc.decode_bit(&mut is_rep_g2[state])? == 0 {
                            reps[2]
                        } else {
                            let d3 = reps[3];
                            reps[3] = reps[2];
                            d3
                        };
                        reps[2] = reps[1];
                        d
                    };
                    reps[1] = reps[0];
                    reps[0] = dist;
                }
                len = rep_len_dec.decode(&mut rc, pos_state)? as usize + 2;
                state = if state < 7 { 8 } else { 11 };
            } else {
                reps[3] = reps[2];
                reps[2] = reps[1];
                reps[1] = reps[0];
                len = len_dec.decode(&mut rc, pos_state)? as usize + 2;
                state = if state < 7 { 7 } else { 10 };
                let slot = rc.decode_bit_tree(&mut pos_slot[(len - 2).min(3)], 6)?;
                let dist = if slot < 4 {
                    slot
                } else {
                    let num_direct = (slot >> 1) - 1;
                    let base = (2 | (slot & 1)) << num_direct;
                    if slot < 14 {
                        base + rc.decode_reverse_bit_tree(
                            &mut pos_decoders[(base - slot) as usize..],
                            num_direct,
                        )?
                    } else {
                        let hi = rc.decode_direct_bits(num_direct - 4)? << 4;
                        let lo = rc.decode_reverse_bit_tree(&mut align, 4)?;
                        base + hi + lo
                    }
                };
                if dist == 0xFFFF_FFFF {
                    break;
                }
                reps[0] = dist.checked_add(1).ok_or("LZMA1 distance overflow")?;
            }
            let distance = reps[0] as usize;
            if distance == 0 || distance > out.len() {
                return Err("Corrupt LZMA1 match distance".into());
            }
            if out.len() + len > expected_len {
                return Err("LZMA1 output exceeds expected length".into());
            }
            if distance >= len {
                let start = out.len() - distance;
                out.extend_from_within(start..start + len);
            } else {
                for _ in 0..len {
                    let b = out[out.len() - distance];
                    out.push(b);
                }
            }
        }
    }
    if out.len() != expected_len {
        return Err("Truncated LZMA1 output".into());
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Minimal raw DEFLATE stored-block encoder for unit tests.
    pub(crate) fn encode_deflate_stored(data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut pos = 0;
        loop {
            let chunk = (data.len() - pos).min(65535);
            let final_flag = u8::from(pos + chunk == data.len());
            out.push(final_flag);
            let len = chunk as u16;
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&(!len).to_le_bytes());
            out.extend_from_slice(&data[pos..pos + chunk]);
            pos += chunk;
            if final_flag != 0 {
                break;
            }
        }
        out
    }

    fn decode_hex(s: &str) -> Vec<u8> {
        assert_eq!(s.len() % 2, 0);
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn inflate_handles_stored_fixed_and_dynamic_huffman_streams() {
        let stored_src: Vec<u8> = (0..1024u32).map(|i| (i * 13) as u8).collect();
        let stored = encode_deflate_stored(&stored_src);
        assert_eq!(inflate_raw(&stored, 2048).unwrap(), stored_src);

        // Fixed Huffman (btype=1) generated by zlib wbits=-15.
        let mut expected_fixed = Vec::new();
        for i in 0..16u32 {
            expected_fixed.extend_from_slice(format!("PS-X{i:02}SLUS_007.07").as_bytes());
            for j in 0..16u32 {
                expected_fixed.push(((i * 29 + j * 7) & 0xFF) as u8);
            }
        }
        let fixed_deflate = decode_hex(
            "0b08d68d303008f6090d8e373030d733306760e7139551d632b4b077f30d894eca\
             0c002930445220aba26d64e9e0ee171a939c555851df06566084a4c0cad1c33f2c\
             3625bba8b2a1bd6fea9cc56005c6480ac2e352738aab1a3bfaa7cd5db27ad3ce03\
             600526480a4aaa9b3a274c9fb774cde65d074f9cbf7617acc01449c1c419f397ad\
             ddb2fbd0c90bd7ef3d7df3f9175881199282755bf71c3e75f1c6fd676fbffc66e2\
             1410072b30475270fad2cd07cfdf7dfdc3cc252821afa66b02566081a4e0c5fb6f\
             7f59b8852415d4f54c6d9cbd02c10a2c9114b0f2084b296ae89bd9ba78074526a4\
             e78114182287a492a681b99dab4f705462467e596d4b37580172484243b8a0bcae\
             b567f2ac852bc00a9043121ac2bd53662f5ab961fbbea36005c821090de1551b77\
             ec3f76f6caed476005c821090de1e3e7aede79fceae38fff6005c821090de127af\
             3ffd04c73c00",
        );
        assert_eq!(inflate_raw(&fixed_deflate, 1024).unwrap(), expected_fixed);

        // Dynamic Huffman (btype=2) generated by zlib level=9, wbits=-15.
        let mut expected_dyn = Vec::new();
        for i in 0..40u32 {
            expected_dyn.extend_from_slice(
                format!("PlayStation ISO9660 sector {i:04} BOOT=cdrom:\\SLUS_007.07;1\n")
                    .as_bytes(),
            );
        }
        let dyn_deflate = decode_hex(
            "9dd2310ac2401406e1de53ec0964fff7346b141b3b414860b51324440b211a88db\
             787b3d418a997ebaaf1dba6f2e5d798eef70cc4d5d55317c1e7d19a710ff8543d3\
             9cf7fd7d1a5fdb6b3e5df22dc6b48c69a7453b7b0a9f864fc7e70a9f6b7c56f84c\
             f8dce0b3a6a7b0216143c286840d091b1236246c48d890b0216143860d193664d8\
             906143860d193664d8906143860d1936e4d89063438e0d3936e4d89063438e0d39\
             36e4d890cf19fa01",
        );
        assert_eq!(inflate_raw(&dyn_deflate, 4096).unwrap(), expected_dyn);

        // Zlib wrapper around raw deflate (with valid Adler-32 trailer).
        use std::io::Write;
        let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(&expected_dyn).unwrap();
        let wrapped = enc.finish().unwrap();
        assert_eq!(inflate_zlib(&wrapped, 4096).unwrap(), expected_dyn);
    }

    #[test]
    fn decompress_lzma1_matches_liblzma_output() {
        let mut expected = Vec::new();
        for i in 0..16u32 {
            expected.extend_from_slice(format!("PS-X{i:02}SLUS_007.07").as_bytes());
            for j in 0..16u32 {
                expected.push(((i * 29 + j * 7) & 0xFF) as u8);
            }
        }
        // Raw LZMA1 stream (lc=3, lp=0, pb=2, dict_size=19584) from liblzma.
        let compressed = decode_hex(
            "002814c1a4184b31abd211d9ff95a3abfd2050a372a301b9a8002cf39210961e5f\
             a603d2325aa58efedb9e11cdb544d38986e172e5fe9bee75a6c6fab52aff6651e0\
             1fdc92f83e406ddc7dc399ac9126d924b102d00ebb85d4a4e3868c17a5335d3f28\
             9924e354c18ef53b4e708f88f87d2bc65fd9b971b0fcc902c1b3ba0adfad64d241\
             963a83957eb67f21bba4700a50b574232d1ed74f5d60cdb7316fdce2a257d7e2d6\
             e990c4116f6c8c7784ff1b174dcc8a981036a9bb6f237a68045773875f67957f6b\
             d4ee3961621361364737bf9b272b4b102063f8ec08fd98b2042328032285977706\
             1784972a0f19b98f29abf19ead792e93434898501b02bdec722c952edaf7f14bb5\
             296ec6ff0468c6eab6c5f1d5f451aa710c51d8d084013094281fffffc3374e00",
        );
        let decoded = decompress_lzma1(&compressed, expected.len(), 3, 0, 2).unwrap();
        assert_eq!(decoded, expected);
    }
}
