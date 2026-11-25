//! Криптографические примитивы на чистом Rust: SHA-256, SHA-512, BLAKE2b-512 и Ed25519 (RFC 8032).
//! Используются как для верификации обновлений StellarHub, так и для высокоскоростного бенчмарка CPU.

use core::cmp::Ordering;

// ============================================================================
// SHA-256 (FIPS 180-4)
// ============================================================================

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn sha256_compress(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 64];
    for i in 0..16 {
        w[i] = u32::from_be_bytes([
            block[i * 4],
            block[i * 4 + 1],
            block[i * 4 + 2],
            block[i * 4 + 3],
        ]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let temp1 = h
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(SHA256_K[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(maj);
        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }
    state[0] = state[0].wrapping_add(a);
    state[1] = state[1].wrapping_add(b);
    state[2] = state[2].wrapping_add(c);
    state[3] = state[3].wrapping_add(d);
    state[4] = state[4].wrapping_add(e);
    state[5] = state[5].wrapping_add(f);
    state[6] = state[6].wrapping_add(g);
    state[7] = state[7].wrapping_add(h);
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut chunks = data.chunks_exact(64);
    for chunk in &mut chunks {
        let block: &[u8; 64] = chunk.try_into().unwrap();
        sha256_compress(&mut state, block);
    }
    let rem = chunks.remainder();
    let mut last = [0u8; 64];
    last[..rem.len()].copy_from_slice(rem);
    last[rem.len()] = 0x80;
    if rem.len() >= 56 {
        sha256_compress(&mut state, &last);
        last.fill(0);
    }
    let bit_len = (data.len() as u64).wrapping_mul(8);
    last[56..64].copy_from_slice(&bit_len.to_be_bytes());
    sha256_compress(&mut state, &last);

    let mut out = [0u8; 32];
    for (i, word) in state.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

// ============================================================================
// SHA-512 (FIPS 180-4)
// ============================================================================

const SHA512_K: [u64; 80] = [
    0x428a2f98d728ae22, 0x7137449123ef65cd, 0xb5c0fbcfec4d3b2f, 0xe9b5dba58189dbbc,
    0x3956c25bf348b538, 0x59f111f1b605d019, 0x923f82a4af194f9b, 0xab1c5ed5da6d8118,
    0xd807aa98a3030242, 0x12835b0145706fbe, 0x243185be4ee4b28c, 0x550c7dc3d5ffb4e2,
    0x72be5d74f27b896f, 0x80deb1fe3b1696b1, 0x9bdc06a725c71235, 0xc19bf174cf692694,
    0xe49b69c19ef14ad2, 0xefbe4786384f25e3, 0x0fc19dc68b8cd5b5, 0x240ca1cc77ac9c65,
    0x2de92c6f592b0275, 0x4a7484aa6ea6e483, 0x5cb0a9dcbd41fbd4, 0x76f988da831153b5,
    0x983e5152ee66dfab, 0xa831c66d2db43210, 0xb00327c898fb213f, 0xbf597fc7beef0ee4,
    0xc6e00bf33da88fc2, 0xd5a79147930aa725, 0x06ca6351e003826f, 0x142929670a0e6e70,
    0x27b70a8546d22ffc, 0x2e1b21385c26c926, 0x4d2c6dfc5ac42aed, 0x53380d139d95b3df,
    0x650a73548baf63de, 0x766a0abb3c77b2a8, 0x81c2c92e47edaee6, 0x92722c851482353b,
    0xa2bfe8a14cf10364, 0xa81a664bbc423001, 0xc24b8b70d0f89791, 0xc76c51a30654be30,
    0xd192e819d6ef5218, 0xd69906245565a910, 0xf40e35855771202a, 0x106aa07032bbd1b8,
    0x19a4c116b8d2d0c8, 0x1e376c085141ab53, 0x2748774cdf8eeb99, 0x34b0bcb5e19b48a8,
    0x391c0cb3c5c95a63, 0x4ed8aa4ae3418acb, 0x5b9cca4f7763e373, 0x682e6ff3d6b2b8a3,
    0x748f82ee5defb2fc, 0x78a5636f43172f60, 0x84c87814a1f0ab72, 0x8cc702081a6439ec,
    0x90befffa23631e28, 0xa4506cebde82bde9, 0xbef9a3f7b2c67915, 0xc67178f2e372532b,
    0xca273eceea26619c, 0xd186b8c721c0c207, 0xeada7dd6cde0eb1e, 0xf57d4f7fee6ed178,
    0x06f067aa72176fba, 0x0a637dc5a2c898a6, 0x113f9804bef90dae, 0x1b710b35131c471b,
    0x28db77f523047d84, 0x32caab7b40c72493, 0x3c9ebe0a15c9bebc, 0x431d67c49c100d4c,
    0x4cc5d4becb3e42b6, 0x597f299cfc657e2a, 0x5fcb6fab3ad6faec, 0x6c44198c4a475817,
];

fn sha512_compress(state: &mut [u64; 8], block: &[u8; 128]) {
    let mut w = [0u64; 80];
    for i in 0..16 {
        w[i] = u64::from_be_bytes([
            block[i * 8],
            block[i * 8 + 1],
            block[i * 8 + 2],
            block[i * 8 + 3],
            block[i * 8 + 4],
            block[i * 8 + 5],
            block[i * 8 + 6],
            block[i * 8 + 7],
        ]);
    }
    for i in 16..80 {
        let s0 = w[i - 15].rotate_right(1) ^ w[i - 15].rotate_right(8) ^ (w[i - 15] >> 7);
        let s1 = w[i - 2].rotate_right(19) ^ w[i - 2].rotate_right(61) ^ (w[i - 2] >> 6);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for i in 0..80 {
        let s1 = e.rotate_right(14) ^ e.rotate_right(18) ^ e.rotate_right(41);
        let ch = (e & f) ^ ((!e) & g);
        let temp1 = h
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(SHA512_K[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(28) ^ a.rotate_right(34) ^ a.rotate_right(39);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(maj);
        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }
    state[0] = state[0].wrapping_add(a);
    state[1] = state[1].wrapping_add(b);
    state[2] = state[2].wrapping_add(c);
    state[3] = state[3].wrapping_add(d);
    state[4] = state[4].wrapping_add(e);
    state[5] = state[5].wrapping_add(f);
    state[6] = state[6].wrapping_add(g);
    state[7] = state[7].wrapping_add(h);
}

pub fn sha512(data: &[u8]) -> [u8; 64] {
    sha512_parts(&[data])
}

pub fn sha512_parts(parts: &[&[u8]]) -> [u8; 64] {
    let mut state: [u64; 8] = [
        0x6a09e667f3bcc908, 0xbb67ae8584caa73b, 0x3c6ef372fe94f82b, 0xa54ff53a5f1d36f1,
        0x510e527fade682d1, 0x9b05688c2b3e6c1f, 0x1f83d9abfb41bd6b, 0x5be0cd19137e2179,
    ];
    let mut buf = [0u8; 128];
    let mut buf_len = 0usize;
    let mut total_bytes: u128 = 0;

    for part in parts {
        total_bytes += part.len() as u128;
        let mut slice = *part;
        if buf_len > 0 {
            let need = 128 - buf_len;
            if slice.len() >= need {
                buf[buf_len..128].copy_from_slice(&slice[..need]);
                sha512_compress(&mut state, &buf);
                buf_len = 0;
                slice = &slice[need..];
            } else {
                buf[buf_len..buf_len + slice.len()].copy_from_slice(slice);
                buf_len += slice.len();
                continue;
            }
        }
        let mut chunks = slice.chunks_exact(128);
        for chunk in &mut chunks {
            let block: &[u8; 128] = chunk.try_into().unwrap();
            sha512_compress(&mut state, block);
        }
        let rem = chunks.remainder();
        if !rem.is_empty() {
            buf[..rem.len()].copy_from_slice(rem);
            buf_len = rem.len();
        }
    }

    let mut last = [0u8; 128];
    last[..buf_len].copy_from_slice(&buf[..buf_len]);
    last[buf_len] = 0x80;
    if buf_len >= 112 {
        sha512_compress(&mut state, &last);
        last.fill(0);
    }
    let bit_len = total_bytes.wrapping_mul(8);
    last[112..128].copy_from_slice(&bit_len.to_be_bytes());
    sha512_compress(&mut state, &last);

    let mut out = [0u8; 64];
    for (i, word) in state.iter().enumerate() {
        out[i * 8..i * 8 + 8].copy_from_slice(&word.to_be_bytes());
    }
    out
}

// ============================================================================
// BLAKE2b-512 (RFC 7693)
// ============================================================================

const BLAKE2B_IV: [u64; 8] = [
    0x6a09e667f3bcc908, 0xbb67ae8584caa73b, 0x3c6ef372fe94f82b, 0xa54ff53a5f1d36f1,
    0x510e527fade682d1, 0x9b05688c2b3e6c1f, 0x1f83d9abfb41bd6b, 0x5be0cd19137e2179,
];

const BLAKE2B_SIGMA: [[usize; 16]; 12] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
    [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
    [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
    [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
    [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
    [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
    [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
    [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
    [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
];

#[inline(always)]
fn blake2b_g(v: &mut [u64; 16], a: usize, b: usize, c: usize, d: usize, x: u64, y: u64) {
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
    v[d] = (v[d] ^ v[a]).rotate_right(32);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(24);
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
    v[d] = (v[d] ^ v[a]).rotate_right(16);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(63);
}

fn blake2b_compress(h: &mut [u64; 8], block: &[u8; 128], t: u128, last: bool) {
    let mut m = [0u64; 16];
    for i in 0..16 {
        m[i] = u64::from_le_bytes([
            block[i * 8],
            block[i * 8 + 1],
            block[i * 8 + 2],
            block[i * 8 + 3],
            block[i * 8 + 4],
            block[i * 8 + 5],
            block[i * 8 + 6],
            block[i * 8 + 7],
        ]);
    }
    let mut v = [0u64; 16];
    v[..8].copy_from_slice(h);
    v[8..16].copy_from_slice(&BLAKE2B_IV);
    v[12] ^= t as u64;
    v[13] ^= (t >> 64) as u64;
    if last {
        v[14] = !v[14];
    }
    for s in &BLAKE2B_SIGMA {
        blake2b_g(&mut v, 0, 4, 8, 12, m[s[0]], m[s[1]]);
        blake2b_g(&mut v, 1, 5, 9, 13, m[s[2]], m[s[3]]);
        blake2b_g(&mut v, 2, 6, 10, 14, m[s[4]], m[s[5]]);
        blake2b_g(&mut v, 3, 7, 11, 15, m[s[6]], m[s[7]]);
        blake2b_g(&mut v, 0, 5, 10, 15, m[s[8]], m[s[9]]);
        blake2b_g(&mut v, 1, 6, 11, 12, m[s[10]], m[s[11]]);
        blake2b_g(&mut v, 2, 7, 8, 13, m[s[12]], m[s[13]]);
        blake2b_g(&mut v, 3, 4, 9, 14, m[s[14]], m[s[15]]);
    }
    for i in 0..8 {
        h[i] ^= v[i] ^ v[i + 8];
    }
}

pub fn blake2b_512(data: &[u8]) -> [u8; 64] {
    let mut h = BLAKE2B_IV;
    h[0] ^= 0x0101_0040;
    if data.is_empty() {
        let block = [0u8; 128];
        blake2b_compress(&mut h, &block, 0, true);
    } else {
        let mut offset = 0usize;
        let mut t = 0u128;
        while data.len() - offset > 128 {
            t += 128;
            let block: &[u8; 128] = data[offset..offset + 128].try_into().unwrap();
            blake2b_compress(&mut h, block, t, false);
            offset += 128;
        }
        let rem = &data[offset..];
        t += rem.len() as u128;
        let mut last = [0u8; 128];
        last[..rem.len()].copy_from_slice(rem);
        blake2b_compress(&mut h, &last, t, true);
    }
    let mut out = [0u8; 64];
    for (i, word) in h.iter().enumerate() {
        out[i * 8..i * 8 + 8].copy_from_slice(&word.to_le_bytes());
    }
    out
}

// ============================================================================
// Ed25519 (RFC 8032) в базисе 2^51
// ============================================================================

const MASK51: u64 = (1u64 << 51) - 1;

#[derive(Copy, Clone, Debug)]
struct Fe([u64; 5]);

impl Fe {
    const ZERO: Fe = Fe([0, 0, 0, 0, 0]);
    const ONE: Fe = Fe([1, 0, 0, 0, 0]);
    const D: Fe = Fe([
        0x34dca135978a3,
        0x1a8283b156ebd,
        0x5e7a26001c029,
        0x739c663a03cbb,
        0x52036cee2b6ff,
    ]);
    const D2: Fe = Fe([
        0x69b9426b2f159,
        0x35050762add7a,
        0x3cf44c0038052,
        0x6738cc7407977,
        0x2406d9dc56dff,
    ]);
    const SQRT_M1: Fe = Fe([
        0x61b274a0ea0b0,
        0xd5a5fc8f189d,
        0x7ef5e9cbd0c60,
        0x78595a6804c9e,
        0x2b8324804fc1d,
    ]);

    #[inline]
    fn carry(&mut self) {
        for i in 0..5 {
            let c = self.0[i] >> 51;
            self.0[i] &= MASK51;
            if i < 4 {
                self.0[i + 1] += c;
            } else {
                self.0[0] += c * 19;
            }
        }
        let c = self.0[0] >> 51;
        self.0[0] &= MASK51;
        self.0[1] += c;
    }

    #[inline]
    fn add(self, other: Fe) -> Fe {
        let mut r = Fe([
            self.0[0] + other.0[0],
            self.0[1] + other.0[1],
            self.0[2] + other.0[2],
            self.0[3] + other.0[3],
            self.0[4] + other.0[4],
        ]);
        r.carry();
        r
    }

    #[inline]
    fn sub(self, other: Fe) -> Fe {
        // 4 * p in radix 2^51 guarantees positive limbs for any carried inputs
        const P4_0: u64 = ((1u64 << 51) - 19) * 4;
        const P4_N: u64 = ((1u64 << 51) - 1) * 4;
        let mut r = Fe([
            self.0[0] + P4_0 - other.0[0],
            self.0[1] + P4_N - other.0[1],
            self.0[2] + P4_N - other.0[2],
            self.0[3] + P4_N - other.0[3],
            self.0[4] + P4_N - other.0[4],
        ]);
        r.carry();
        r.carry();
        r
    }

    #[inline]
    fn mul(self, other: Fe) -> Fe {
        let a = self.0;
        let b = other.0;
        let mut t = [0u128; 5];
        for i in 0..5 {
            for j in 0..5 {
                let prod = (a[i] as u128) * (b[j] as u128);
                let idx = i + j;
                if idx < 5 {
                    t[idx] += prod;
                } else {
                    t[idx - 5] += prod * 19;
                }
            }
        }
        for _ in 0..2 {
            for i in 0..5 {
                let c = t[i] >> 51;
                t[i] &= MASK51 as u128;
                if i < 4 {
                    t[i + 1] += c;
                } else {
                    t[0] += c * 19;
                }
            }
        }
        let mut r = Fe([t[0] as u64, t[1] as u64, t[2] as u64, t[3] as u64, t[4] as u64]);
        r.carry();
        r
    }

    #[inline]
    fn square(self) -> Fe {
        self.mul(self)
    }

    fn pow_u256(self, exp: &[u64; 4]) -> Fe {
        let mut res = Fe::ONE;
        let mut base = self;
        for &word in exp.iter() {
            for bit in 0..64 {
                if (word >> bit) & 1 == 1 {
                    res = res.mul(base);
                }
                base = base.square();
            }
        }
        res
    }

    fn invert(self) -> Fe {
        const P_MINUS_2: [u64; 4] = [
            0xffffffffffffffeb,
            0xffffffffffffffff,
            0xffffffffffffffff,
            0x7fffffffffffffff,
        ];
        self.pow_u256(&P_MINUS_2)
    }

    fn to_bytes(self) -> [u8; 32] {
        let mut h = self;
        h.carry();
        h.carry();
        let mut c = (h.0[0] + 19) >> 51;
        c = (h.0[1] + c) >> 51;
        c = (h.0[2] + c) >> 51;
        c = (h.0[3] + c) >> 51;
        c = (h.0[4] + c) >> 51;
        h.0[0] += 19 * c;
        let mut c2 = h.0[0] >> 51;
        h.0[0] &= MASK51;
        h.0[1] += c2;
        c2 = h.0[1] >> 51;
        h.0[1] &= MASK51;
        h.0[2] += c2;
        c2 = h.0[2] >> 51;
        h.0[2] &= MASK51;
        h.0[3] += c2;
        c2 = h.0[3] >> 51;
        h.0[3] &= MASK51;
        h.0[4] = (h.0[4] + c2) & MASK51;

        let mut out = [0u8; 32];
        let mut acc: u128 = 0;
        let mut bits = 0u32;
        let mut pos = 0usize;
        for &limb in &h.0 {
            acc |= (limb as u128) << bits;
            bits += 51;
            while bits >= 8 && pos < 32 {
                out[pos] = acc as u8;
                acc >>= 8;
                bits -= 8;
                pos += 1;
            }
        }
        if pos < 32 {
            out[pos] = acc as u8;
        }
        out
    }

    fn from_bytes_canonical(bytes: &[u8; 32]) -> Option<(Fe, u8)> {
        let sign = bytes[31] >> 7;
        let mut raw = *bytes;
        raw[31] &= 0x7f;

        // Check y < 2^255 - 19
        let mut w = [0u64; 4];
        for i in 0..4 {
            w[i] = u64::from_le_bytes(raw[i * 8..i * 8 + 8].try_into().unwrap());
        }
        let ge_p = w[3] == 0x7fffffffffffffff
            && w[2] == 0xffffffffffffffff
            && w[1] == 0xffffffffffffffff
            && w[0] >= 0xffffffffffffffed;
        if ge_p {
            return None;
        }

        let f0 = w[0] & MASK51;
        let f1 = ((w[0] >> 51) | (w[1] << 13)) & MASK51;
        let f2 = ((w[1] >> 38) | (w[2] << 26)) & MASK51;
        let f3 = ((w[2] >> 25) | (w[3] << 39)) & MASK51;
        let f4 = (w[3] >> 12) & MASK51;
        Some((Fe([f0, f1, f2, f3, f4]), sign))
    }

    fn is_zero(self) -> bool {
        self.to_bytes() == [0u8; 32]
    }
}

#[derive(Copy, Clone)]
struct Point {
    x: Fe,
    y: Fe,
    z: Fe,
    t: Fe,
}

impl Point {
    const IDENTITY: Point = Point {
        x: Fe::ZERO,
        y: Fe::ONE,
        z: Fe::ONE,
        t: Fe::ZERO,
    };

    const BASE: Point = Point {
        x: Fe([
            0x62d608f25d51a,
            0x412a4b4f6592a,
            0x75b7171a4b31d,
            0x1ff60527118fe,
            0x216936d3cd6e5,
        ]),
        y: Fe([
            0x6666666666658,
            0x4cccccccccccc,
            0x1999999999999,
            0x3333333333333,
            0x6666666666666,
        ]),
        z: Fe::ONE,
        t: Fe([
            0x68ab3a5b7dda3,
            0xeea2a5eadbb,
            0x2af8df483c27e,
            0x332b375274732,
            0x67875f0fd78b7,
        ]),
    };

    fn add(self, other: Point) -> Point {
        let a = (self.y.sub(self.x)).mul(other.y.sub(other.x));
        let b = (self.y.add(self.x)).mul(other.y.add(other.x));
        let c = self.t.mul(other.t).mul(Fe::D2);
        let d = self.z.mul(other.z);
        let d = d.add(d);
        let e = b.sub(a);
        let f = d.sub(c);
        let g = d.add(c);
        let h = b.add(a);
        Point {
            x: e.mul(f),
            y: g.mul(h),
            z: f.mul(g),
            t: e.mul(h),
        }
    }

    fn mul_scalar_bytes(self, s: &[u8; 32]) -> Point {
        let mut r = Point::IDENTITY;
        let mut pt = self;
        for &byte in s.iter() {
            for bit in 0..8 {
                if (byte >> bit) & 1 == 1 {
                    r = r.add(pt);
                }
                pt = pt.add(pt);
            }
        }
        r
    }

    fn mul_cofactor8(self) -> Point {
        let p2 = self.add(self);
        let p4 = p2.add(p2);
        p4.add(p4)
    }

    fn compress(self) -> [u8; 32] {
        let zi = self.z.invert();
        let x = self.x.mul(zi).to_bytes();
        let mut y = self.y.mul(zi).to_bytes();
        y[31] |= (x[0] & 1) << 7;
        y
    }

    fn decompress(bytes: &[u8; 32]) -> Option<Point> {
        let (y, sign) = Fe::from_bytes_canonical(bytes)?;
        let y2 = y.square();
        let num = y2.sub(Fe::ONE);
        let den = y2.mul(Fe::D).add(Fe::ONE);
        let x2 = num.mul(den.invert());
        if x2.is_zero() {
            return if sign != 0 {
                None
            } else {
                Some(Point {
                    x: Fe::ZERO,
                    y,
                    z: Fe::ONE,
                    t: Fe::ZERO,
                })
            };
        }
        const P_PLUS_3_DIV_8: [u64; 4] = [
            0xfffffffffffffffe,
            0xffffffffffffffff,
            0xffffffffffffffff,
            0x0fffffffffffffff,
        ];
        let mut x = x2.pow_u256(&P_PLUS_3_DIV_8);
        if !x.square().sub(x2).is_zero() {
            x = x.mul(Fe::SQRT_M1);
        }
        if !x.square().sub(x2).is_zero() {
            return None;
        }
        let xb = x.to_bytes();
        if (xb[0] & 1) != sign {
            x = Fe::ZERO.sub(x);
        }
        Some(Point {
            x,
            y,
            z: Fe::ONE,
            t: x.mul(y),
        })
    }

    fn equal(self, other: Point) -> bool {
        self.x.mul(other.z).sub(other.x.mul(self.z)).is_zero()
            && self.y.mul(other.z).sub(other.y.mul(self.z)).is_zero()
    }
}

// L = 2^252 + 27742317777372353535851937790883648493
const SCALAR_L: [u64; 4] = [
    0x5812631a5cf5d3ed,
    0x14def9dea2f79cd6,
    0x0000000000000000,
    0x1000000000000000,
];

fn cmp_u512(a: &[u64; 8], b: &[u64; 8]) -> Ordering {
    for i in (0..8).rev() {
        match a[i].cmp(&b[i]) {
            Ordering::Equal => continue,
            ord => return ord,
        }
    }
    Ordering::Equal
}

fn sub_u512(a: &mut [u64; 8], b: &[u64; 8]) {
    let mut borrow: u128 = 0;
    for i in 0..8 {
        let lhs = a[i] as u128;
        let rhs = (b[i] as u128) + borrow;
        if lhs >= rhs {
            a[i] = (lhs - rhs) as u64;
            borrow = 0;
        } else {
            a[i] = ((1u128 << 64) + lhs - rhs) as u64;
            borrow = 1;
        }
    }
}

fn shl_l_u512(shift: usize) -> [u64; 8] {
    let mut out = [0u64; 8];
    let word_shift = shift / 64;
    let bit_shift = shift % 64;
    for i in 0..4 {
        let dst = i + word_shift;
        if dst < 8 {
            out[dst] |= SCALAR_L[i] << bit_shift;
        }
        if bit_shift > 0 && dst + 1 < 8 {
            out[dst + 1] |= SCALAR_L[i] >> (64 - bit_shift);
        }
    }
    out
}

fn reduce_u512_mod_l(mut x: [u64; 8]) -> [u8; 32] {
    for shift in (0..=259).rev() {
        let shifted = shl_l_u512(shift);
        if cmp_u512(&x, &shifted) != Ordering::Less {
            sub_u512(&mut x, &shifted);
        }
    }
    let mut out = [0u8; 32];
    for i in 0..4 {
        out[i * 8..i * 8 + 8].copy_from_slice(&x[i].to_le_bytes());
    }
    out
}

fn scalar_from_wide(bytes: &[u8; 64]) -> [u8; 32] {
    let mut x = [0u64; 8];
    for i in 0..8 {
        x[i] = u64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap());
    }
    reduce_u512_mod_l(x)
}

fn scalar_mul_add(a: &[u8; 32], b: &[u8; 32], c: &[u8; 32]) -> [u8; 32] {
    let mut aw = [0u64; 4];
    let mut bw = [0u64; 4];
    let mut cw = [0u64; 4];
    for i in 0..4 {
        aw[i] = u64::from_le_bytes(a[i * 8..i * 8 + 8].try_into().unwrap());
        bw[i] = u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap());
        cw[i] = u64::from_le_bytes(c[i * 8..i * 8 + 8].try_into().unwrap());
    }
    let mut prod = [0u64; 8];
    for i in 0..4 {
        let mut carry: u128 = 0;
        for j in 0..4 {
            let cur = (prod[i + j] as u128) + (aw[i] as u128) * (bw[j] as u128) + carry;
            prod[i + j] = cur as u64;
            carry = cur >> 64;
        }
        prod[i + 4] = (prod[i + 4] as u128 + carry) as u64;
    }
    let mut carry: u128 = 0;
    for i in 0..8 {
        let add_val = if i < 4 { cw[i] as u128 } else { 0 };
        let cur = (prod[i] as u128) + add_val + carry;
        prod[i] = cur as u64;
        carry = cur >> 64;
    }
    reduce_u512_mod_l(prod)
}

fn expand_seed(seed: &[u8; 32]) -> ([u8; 32], [u8; 32]) {
    let h = sha512(seed);
    let mut a = [0u8; 32];
    a.copy_from_slice(&h[..32]);
    a[0] &= 248;
    a[31] &= 127;
    a[31] |= 64;
    let mut prefix = [0u8; 32];
    prefix.copy_from_slice(&h[32..]);
    (a, prefix)
}

pub fn ed25519_public_key(seed: &[u8; 32]) -> [u8; 32] {
    let (a, _) = expand_seed(seed);
    Point::BASE.mul_scalar_bytes(&a).compress()
}

pub fn ed25519_sign(seed: &[u8; 32], message: &[u8]) -> [u8; 64] {
    let (a, prefix) = expand_seed(seed);
    let pub_key = Point::BASE.mul_scalar_bytes(&a).compress();
    let r = scalar_from_wide(&sha512_parts(&[&prefix, message]));
    let r_pt = Point::BASE.mul_scalar_bytes(&r).compress();
    let h = scalar_from_wide(&sha512_parts(&[&r_pt, &pub_key, message]));
    let s = scalar_mul_add(&h, &a, &r);
    let mut sig = [0u8; 64];
    sig[..32].copy_from_slice(&r_pt);
    sig[32..].copy_from_slice(&s);
    sig
}

pub fn ed25519_verify(public_key: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> bool {
    let Some(a_pt) = Point::decompress(public_key) else {
        return false;
    };
    let r_bytes: [u8; 32] = signature[..32].try_into().unwrap();
    let Some(r_pt) = Point::decompress(&r_bytes) else {
        return false;
    };
    let mut s_words = [0u64; 4];
    for i in 0..4 {
        s_words[i] = u64::from_le_bytes(signature[32 + i * 8..32 + i * 8 + 8].try_into().unwrap());
    }
    // RFC 8032 требует строго s < L
    let mut ge_l = false;
    for i in (0..4).rev() {
        if s_words[i] > SCALAR_L[i] {
            ge_l = true;
            break;
        }
        if s_words[i] < SCALAR_L[i] {
            break;
        }
        if i == 0 {
            ge_l = true;
        }
    }
    if ge_l {
        return false;
    }

    let s_bytes: [u8; 32] = signature[32..].try_into().unwrap();
    let h = scalar_from_wide(&sha512_parts(&[&r_bytes, public_key, message]));

    let left = Point::BASE.mul_scalar_bytes(&s_bytes).mul_cofactor8();
    let right = r_pt
        .mul_cofactor8()
        .add(a_pt.mul_scalar_bytes(&h).mul_cofactor8());
    left.equal(right)
}
