//! A small raw-DEFLATE (RFC 1951) compressor: LZ77 over a 32 KiB window with hash chains, coded
//! with the fixed Huffman tables. Used to shrink the WebAssembly engine a customizer page
//! carries; the browser unpacks it with `DecompressionStream("deflate-raw")`.

const WINDOW: usize = 32 * 1024;
const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = 258;
const HASH_BITS: u32 = 15;
/// Candidates tried per position: enough for compiled code, bounded for speed.
const MAX_CHAIN: usize = 48;
/// A match this long is taken without looking further.
const GOOD_ENOUGH: usize = 128;

struct Bits {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl Bits {
    /// Append the low `len` bits of `v`, least significant first.
    fn put(&mut self, v: u32, len: u32) {
        self.acc |= u64::from(v) << self.n;
        self.n += len;
        while self.n >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }

    /// Append a Huffman code (written most significant bit first).
    fn code(&mut self, code: u32, len: u32) {
        self.put(code.reverse_bits() >> (32 - len), len);
    }

    fn finish(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.out.push(self.acc as u8);
        }
        self.out
    }
}

/// Fixed-table code of literal/length symbol `sym` (0..=287).
fn put_litlen(b: &mut Bits, sym: u32) {
    match sym {
        0..=143 => b.code(0x30 + sym, 8),
        144..=255 => b.code(0x190 + sym - 144, 9),
        256..=279 => b.code(sym - 256, 7),
        _ => b.code(0xC0 + sym - 280, 8),
    }
}

const LEN_BASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEN_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

fn put_match(b: &mut Bits, len: usize, dist: usize) {
    let li = LEN_BASE.iter().rposition(|&base| usize::from(base) <= len).unwrap_or(0);
    put_litlen(b, 257 + li as u32);
    b.put((len - usize::from(LEN_BASE[li])) as u32, u32::from(LEN_EXTRA[li]));
    let di = DIST_BASE.iter().rposition(|&base| usize::from(base) <= dist).unwrap_or(0);
    b.code(di as u32, 5);
    b.put((dist - usize::from(DIST_BASE[di])) as u32, u32::from(DIST_EXTRA[di]));
}

fn hash3(d: &[u8], i: usize) -> usize {
    let v = u32::from(d[i]) | (u32::from(d[i + 1]) << 8) | (u32::from(d[i + 2]) << 16);
    (v.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
}

/// Compress `data` as one raw DEFLATE stream (no zlib or gzip header).
pub fn deflate_raw(data: &[u8]) -> Vec<u8> {
    let mut b = Bits { out: Vec::with_capacity(data.len() / 2 + 16), acc: 0, n: 0 };
    b.put(1, 1); // final block
    b.put(1, 2); // fixed Huffman codes
    let mut head = vec![usize::MAX; 1 << HASH_BITS];
    let mut prev = vec![usize::MAX; WINDOW];
    let insert = |head: &mut [usize], prev: &mut [usize], i: usize| {
        if i + MIN_MATCH <= data.len() {
            let h = hash3(data, i);
            prev[i % WINDOW] = head[h];
            head[h] = i;
        }
    };
    let mut i = 0;
    while i < data.len() {
        let mut best = (0usize, 0usize);
        if i + MIN_MATCH <= data.len() {
            let max = MAX_MATCH.min(data.len() - i);
            let mut cand = head[hash3(data, i)];
            let mut chain = 0;
            while cand != usize::MAX && i - cand <= WINDOW && chain < MAX_CHAIN {
                if data[cand + best.0.min(max - 1)] == data[i + best.0.min(max - 1)] {
                    let len = data[cand..cand + max].iter().zip(&data[i..i + max]).take_while(|(a, c)| a == c).count();
                    if len > best.0 {
                        best = (len, i - cand);
                        if len >= GOOD_ENOUGH.min(max) {
                            break;
                        }
                    }
                }
                let next = prev[cand % WINDOW];
                if next == usize::MAX || next >= cand {
                    break;
                }
                cand = next;
                chain += 1;
            }
        }
        if best.0 >= MIN_MATCH {
            put_match(&mut b, best.0, best.1);
            for k in i..i + best.0 {
                insert(&mut head, &mut prev, k);
            }
            i += best.0;
        } else {
            put_litlen(&mut b, u32::from(data[i]));
            insert(&mut head, &mut prev, i);
            i += 1;
        }
    }
    put_litlen(&mut b, 256);
    b.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(data: &[u8]) -> usize {
        let z = deflate_raw(data);
        let back = crate::image_io::inflate_raw(&z, data.len() + 16).expect("inflates");
        assert_eq!(back, data);
        z.len()
    }

    #[test]
    fn round_trips_through_inflate() {
        assert_eq!(round_trip(b""), 2);
        round_trip(b"a");
        round_trip(b"abcabcabcabcabcabcabcabcabc");
        let text: Vec<u8> = (0..40_000u32).flat_map(|i| format!("line {} {}\n", i % 97, i % 13).into_bytes()).collect();
        let z = round_trip(&text);
        assert!(z * 4 < text.len(), "{z} of {}", text.len());
        // pseudo-random bytes (no matches) and long runs (overlapping matches, max length)
        let mut x = 0x1234_5678u32;
        let noise: Vec<u8> = (0..70_000)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as u8
            })
            .collect();
        round_trip(&noise);
        round_trip(&[7u8; 100_000]);
        let mut mixed = noise[..5000].to_vec();
        mixed.extend_from_slice(&noise[..5000]);
        mixed.extend(std::iter::repeat_n(0u8, 40_000));
        mixed.extend_from_slice(&noise[1000..3000]);
        round_trip(&mixed);
    }
}
