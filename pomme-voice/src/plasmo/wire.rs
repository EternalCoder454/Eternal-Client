//! Java `DataInput`/`DataOutput` encoding, as Plasmo Voice's packets use:
//! big-endian fixed-size numbers, no VarInts; strings as `writeUTF` (a u16
//! byte length, then modified UTF-8); byte arrays with an i32 length;
//! optional values behind a boolean; lists behind an i32 count.

use uuid::Uuid;

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum WireError {
    #[error("truncated")]
    Truncated,
    #[error("invalid {0}")]
    Invalid(&'static str),
}

pub type Res<T> = Result<T, WireError>;

/// Longest list or array a packet may claim before it's taken as garbage.
const MAX_COUNT: i32 = 1 << 16;

pub struct In<'a> {
    b: &'a [u8],
}

impl<'a> In<'a> {
    pub fn new(b: &'a [u8]) -> Self {
        Self { b }
    }

    pub fn remaining(&self) -> usize {
        self.b.len()
    }

    pub fn take(&mut self, n: usize) -> Res<&'a [u8]> {
        if self.b.len() < n {
            return Err(WireError::Truncated);
        }
        let (head, tail) = self.b.split_at(n);
        self.b = tail;
        Ok(head)
    }

    fn arr<const N: usize>(&mut self) -> Res<[u8; N]> {
        Ok(self.take(N)?.try_into().expect("length checked"))
    }

    pub fn u8(&mut self) -> Res<u8> {
        Ok(self.arr::<1>()?[0])
    }
    pub fn bool(&mut self) -> Res<bool> {
        Ok(self.u8()? != 0)
    }
    pub fn i16(&mut self) -> Res<i16> {
        Ok(i16::from_be_bytes(self.arr()?))
    }
    pub fn u16(&mut self) -> Res<u16> {
        Ok(u16::from_be_bytes(self.arr()?))
    }
    pub fn i32(&mut self) -> Res<i32> {
        Ok(i32::from_be_bytes(self.arr()?))
    }
    pub fn i64(&mut self) -> Res<i64> {
        Ok(i64::from_be_bytes(self.arr()?))
    }
    pub fn f32(&mut self) -> Res<f32> {
        Ok(f32::from_be_bytes(self.arr()?))
    }
    pub fn f64(&mut self) -> Res<f64> {
        Ok(f64::from_be_bytes(self.arr()?))
    }
    pub fn uuid(&mut self) -> Res<Uuid> {
        Ok(Uuid::from_bytes(self.arr()?))
    }

    /// A list or array length.
    pub fn count(&mut self) -> Res<usize> {
        let n = self.i32()?;
        if !(0..=MAX_COUNT).contains(&n) {
            return Err(WireError::Invalid("count"));
        }
        Ok(n as usize)
    }

    pub fn bytes(&mut self) -> Res<Vec<u8>> {
        let n = self.count()?;
        Ok(self.take(n)?.to_vec())
    }

    /// `readUTF`: Java's modified UTF-8 (U+0000 as two bytes, characters
    /// beyond the BMP as two encoded surrogates).
    pub fn utf(&mut self) -> Res<String> {
        let n = usize::from(self.u16()?);
        Ok(decode_modified_utf8(self.take(n)?))
    }

    pub fn opt<T>(&mut self, f: impl FnOnce(&mut Self) -> Res<T>) -> Res<Option<T>> {
        if self.bool()? {
            Ok(Some(f(self)?))
        } else {
            Ok(None)
        }
    }

    pub fn list<T>(&mut self, mut f: impl FnMut(&mut Self) -> Res<T>) -> Res<Vec<T>> {
        let n = self.count()?;
        (0..n).map(|_| f(self)).collect()
    }
}

#[derive(Default)]
pub struct Out(pub Vec<u8>);

impl Out {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn u8(&mut self, v: u8) -> &mut Self {
        self.0.push(v);
        self
    }
    pub fn bool(&mut self, v: bool) -> &mut Self {
        self.u8(u8::from(v))
    }
    pub fn i16(&mut self, v: i16) -> &mut Self {
        self.0.extend(v.to_be_bytes());
        self
    }
    pub fn u16(&mut self, v: u16) -> &mut Self {
        self.0.extend(v.to_be_bytes());
        self
    }
    pub fn i32(&mut self, v: i32) -> &mut Self {
        self.0.extend(v.to_be_bytes());
        self
    }
    pub fn i64(&mut self, v: i64) -> &mut Self {
        self.0.extend(v.to_be_bytes());
        self
    }
    pub fn f64(&mut self, v: f64) -> &mut Self {
        self.0.extend(v.to_be_bytes());
        self
    }
    pub fn uuid(&mut self, v: Uuid) -> &mut Self {
        self.0.extend_from_slice(v.as_bytes());
        self
    }
    pub fn bytes(&mut self, v: &[u8]) -> &mut Self {
        self.i32(v.len() as i32);
        self.0.extend_from_slice(v);
        self
    }
    /// `writeUTF`, cut to the 65535-byte limit at a character boundary.
    pub fn utf(&mut self, v: &str) -> &mut Self {
        let mut enc = encode_modified_utf8(v);
        if enc.len() > usize::from(u16::MAX) {
            enc.truncate(usize::from(u16::MAX));
            // Cut back to a character boundary: continuation bytes are
            // 10xxxxxx; a lead byte whose sequence was cut goes too.
            while enc.last().is_some_and(|b| b & 0xC0 == 0x80) {
                enc.pop();
            }
            if enc.last().is_some_and(|b| b & 0x80 != 0) {
                enc.pop();
            }
        }
        self.0.extend((enc.len() as u16).to_be_bytes());
        self.0.extend(enc);
        self
    }
}

fn encode_modified_utf8(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for unit in s.encode_utf16() {
        match unit {
            0x0001..=0x007F => out.push(unit as u8),
            0x0000 | 0x0080..=0x07FF => {
                out.push(0xC0 | (unit >> 6) as u8);
                out.push(0x80 | (unit & 0x3F) as u8);
            }
            _ => {
                out.push(0xE0 | (unit >> 12) as u8);
                out.push(0x80 | ((unit >> 6) & 0x3F) as u8);
                out.push(0x80 | (unit & 0x3F) as u8);
            }
        }
    }
    out
}

fn decode_modified_utf8(b: &[u8]) -> String {
    let mut units = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let (unit, len) = if c < 0x80 {
            (u16::from(c), 1)
        } else if c & 0xE0 == 0xC0 && i + 1 < b.len() {
            ((u16::from(c & 0x1F) << 6) | u16::from(b[i + 1] & 0x3F), 2)
        } else if c & 0xF0 == 0xE0 && i + 2 < b.len() {
            (
                (u16::from(c & 0x0F) << 12)
                    | (u16::from(b[i + 1] & 0x3F) << 6)
                    | u16::from(b[i + 2] & 0x3F),
                3,
            )
        } else {
            (0xFFFD, 1)
        };
        units.push(unit);
        i += len;
    }
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_match_java_write_utf() {
        let mut o = Out::new();
        o.utf("Aé\0😀");
        // Length 0x000B: A, é (2), NUL (2), 😀 as two 3-byte surrogates.
        assert_eq!(&o.0[..2], &[0, 11]);
        assert_eq!(&o.0[2..7], &[b'A', 0xC3, 0xA9, 0xC0, 0x80]);
        assert_eq!(In::new(&o.0).utf().unwrap(), "Aé\0😀");
    }

    #[test]
    fn numbers_lists_and_options() {
        let mut o = Out::new();
        o.i32(2).i16(-3).i64(4).bool(true).uuid(Uuid::from_u128(5));
        o.bytes(&[1, 2]);
        let mut i = In::new(&o.0);
        assert_eq!(i.list(|r| r.i16()).unwrap(), vec![-3, 0]);
        let mut i = In::new(&o.0);
        assert_eq!(i.i32().unwrap(), 2);
        assert_eq!(i.i16().unwrap(), -3);
        assert_eq!(i.i64().unwrap(), 4);
        assert_eq!(i.opt(|r| r.uuid()).unwrap(), Some(Uuid::from_u128(5)));
        assert_eq!(i.bytes().unwrap(), vec![1, 2]);
        assert_eq!(i.remaining(), 0);
        assert_eq!(
            In::new(&[0xFF, 0xFF, 0xFF, 0xFF]).count(),
            Err(WireError::Invalid("count"))
        );
    }
}
