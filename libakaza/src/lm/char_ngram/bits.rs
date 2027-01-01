//! ビット単位の書き込みと読み出し (リトルエンディアン)

#[derive(Default)]
pub struct BitWriter {
    words: Vec<u64>,
    len: usize,
}

impl BitWriter {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn words(&self) -> &[u64] {
        &self.words
    }

    /// 下位 `n` ビットを書き込む。`n` は 32 以下で、`v` は `n` ビットに収まっていること
    pub fn put(&mut self, v: u64, n: u32) {
        debug_assert!(n <= 32 && v < 1 << n);
        let shift = self.len % 64;
        if shift == 0 && n > 0 {
            self.words.push(0);
        }
        if n > 0 {
            *self.words.last_mut().unwrap() |= v << shift;
            if shift + n as usize > 64 {
                self.words.push(v >> (64 - shift));
            }
        }
        self.len += n as usize;
    }

    /// `n` 個の 0 と、終わりを表す 1 を書き込む
    pub fn put_unary(&mut self, mut n: u32) {
        while n >= 31 {
            self.put(0, 31);
            n -= 31;
        }
        self.put(1 << n, n + 1);
    }

    /// 末尾に、はみ出して読んでもよいように 8 バイト足す
    pub fn into_bytes(self) -> Vec<u8> {
        let mut v: Vec<u8> = self.words.iter().flat_map(|w| w.to_le_bytes()).collect();
        v.extend([0; 8]);
        v
    }
}

// 読み出しでは、範囲外を 0 とみなす。壊れた表を読んでも落ちないようにするため

#[inline]
fn read<const N: usize>(d: &[u8], at: usize) -> [u8; N] {
    let rest = d.get(at..).and_then(|rest| rest.first_chunk());
    rest.copied().unwrap_or([0; N])
}

pub fn read_u16(d: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(read(d, at))
}

pub fn read_u32(d: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(read(d, at))
}

pub fn read_u64(d: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(read(d, at))
}

pub fn read_f32(d: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(read(d, at))
}

/// `base` バイト目から数えて `bit` ビット目の `n` ビット (32 以下) を読む
pub fn read_bits(d: &[u8], base: usize, bit: usize, n: u32) -> u32 {
    ((read_u64(d, base + bit / 8) >> (bit % 8)) & ((1 << n) - 1)) as u32
}

/// `*bit` ビット目から、次の 1 までの 0 の数を読む。`*bit` は 1 の次に進む。1 がなければ末尾で止まる
pub fn read_unary(d: &[u8], base: usize, bit: &mut usize) -> u32 {
    let mut n = 0;
    while base + *bit / 8 < d.len() {
        let w = read_u64(d, base + *bit / 8) >> (*bit % 8);
        if w != 0 {
            let z = w.trailing_zeros();
            *bit += z as usize + 1;
            return n + z;
        }
        let rest = 64 - *bit % 8;
        n += rest as u32;
        *bit += rest;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let mut w = BitWriter::default();
        let unary = [0, 1, 30, 31, 32, 63, 64, 65, 200, 0];
        for (i, &u) in unary.iter().enumerate() {
            w.put_unary(u);
            w.put(i as u64, 7);
            w.put(0xdead_beef, 32);
        }
        let d = w.into_bytes();
        let mut bit = 0;
        for (i, &u) in unary.iter().enumerate() {
            assert_eq!(read_unary(&d, 0, &mut bit), u);
            assert_eq!(read_bits(&d, 0, bit, 7), i as u32);
            assert_eq!(read_bits(&d, 0, bit + 7, 32), 0xdead_beef);
            bit += 39;
        }
    }
}
