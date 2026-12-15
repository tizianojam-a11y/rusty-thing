//! Protobuf quanto basta: numeri interi, byte e messaggi annidati, senza allocare.
//!
//! Formato: <https://protobuf.dev/programming-guides/encoding/>. Chi scrive elenca i campi a mano;
//! chi legge scorre [`Fields`] e ignora quelli che non conosce, come vuole il protocollo.

/// Il messaggio non sta nel buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Full;

/// Scrive campi in un buffer. Un errore resta segnato fino a [`finish`](Writer::finish).
pub struct Writer<'a> {
    buf: &'a mut [u8],
    len: usize,
    full: bool,
}

const VARINT: u32 = 0;
const FIXED64: u32 = 1;
const BYTES: u32 = 2;
const FIXED32: u32 = 5;

impl<'a> Writer<'a> {
    pub fn new(buf: &'a mut [u8]) -> Self {
        Self { buf, len: 0, full: false }
    }

    fn push(&mut self, bytes: &[u8]) {
        match self.buf.get_mut(self.len..self.len + bytes.len()) {
            Some(to) if !self.full => {
                to.copy_from_slice(bytes);
                self.len += bytes.len();
            }
            _ => self.full = true,
        }
    }

    fn varint(&mut self, mut v: u64) {
        while v >= 0x80 {
            self.push(&[v as u8 | 0x80]);
            v >>= 7;
        }
        self.push(&[v as u8]);
    }

    /// Un intero senza segno o un enum. Lo zero non si scrive: è il valore che si legge se manca.
    pub fn uint(&mut self, field: u32, v: u64) {
        if v != 0 {
            self.varint((field << 3 | VARINT) as u64);
            self.varint(v);
        }
    }

    /// Un `int32`/`int64`: i negativi occupano sempre dieci byte.
    pub fn int(&mut self, field: u32, v: i64) {
        self.uint(field, v as u64);
    }

    pub fn bytes(&mut self, field: u32, v: &[u8]) {
        if !v.is_empty() {
            self.varint((field << 3 | BYTES) as u64);
            self.varint(v.len() as u64);
            self.push(v);
        }
    }

    /// Un messaggio annidato, scritto da `f`. Si scrive anche vuoto: la sua presenza conta.
    pub fn message(&mut self, field: u32, f: impl FnOnce(&mut Writer)) {
        self.varint((field << 3 | BYTES) as u64);
        // La lunghezza si sa solo dopo: si scrive il contenuto, poi lo si sposta a destra.
        let start = self.len;
        f(self);
        let n = self.len - start;
        let head = varint_len(n as u64);
        if self.full || self.len + head > self.buf.len() {
            self.full = true;
            return;
        }
        self.buf.copy_within(start..start + n, start + head);
        self.len = start;
        self.varint(n as u64);
        self.len = start + head + n;
    }

    pub fn finish(self) -> Result<&'a [u8], Full> {
        if self.full { Err(Full) } else { Ok(&self.buf[..self.len]) }
    }
}

fn varint_len(v: u64) -> usize {
    (64 - (v | 1).leading_zeros() as usize).div_ceil(7)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value<'a> {
    Int(u64),
    Bytes(&'a [u8]),
}

impl<'a> Value<'a> {
    /// Il numero, o 0 se il campo è di un altro tipo.
    pub fn uint(self) -> u64 {
        if let Value::Int(v) = self { v } else { 0 }
    }

    pub fn int(self) -> i32 {
        self.uint() as i32
    }

    /// I byte, o nessuno se il campo è di un altro tipo.
    pub fn bytes(self) -> &'a [u8] {
        if let Value::Bytes(b) = self { b } else { &[] }
    }
}

/// I campi di un messaggio, nell'ordine in cui arrivano. Si ferma al primo errore di formato.
#[derive(Clone)]
pub struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    pub fn new(message: &'a [u8]) -> Self {
        Self(message)
    }

    /// L'ultimo valore di `field`: se un campo si ripete, vale quello.
    pub fn get(&self, field: u32) -> Option<Value<'a>> {
        self.clone().filter(|(n, _)| *n == field).last().map(|(_, v)| v)
    }

    fn varint(&mut self) -> Option<u64> {
        let mut v = 0;
        for i in 0..10 {
            let (&b, rest) = self.0.split_first()?;
            self.0 = rest;
            v |= ((b & 0x7F) as u64) << (7 * i);
            if b < 0x80 {
                return Some(v);
            }
        }
        None
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }

    fn field(&mut self) -> Option<(u32, Value<'a>)> {
        let key = u32::try_from(self.varint()?).ok()?;
        let value = match key & 7 {
            VARINT => Value::Int(self.varint()?),
            FIXED64 => Value::Int(u64::from_le_bytes(self.take(8)?.try_into().ok()?)),
            BYTES => {
                let n = usize::try_from(self.varint()?).ok()?;
                Value::Bytes(self.take(n)?)
            }
            FIXED32 => Value::Int(u32::from_le_bytes(self.take(4)?.try_into().ok()?) as u64),
            _ => return None,
        };
        Some((key >> 3, value))
    }
}

impl<'a> Iterator for Fields<'a> {
    type Item = (u32, Value<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        let field = self.field();
        if field.is_none() {
            self.0 = &[];
        }
        field
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn examples_from_the_specification() {
        let mut buf = [0; 16];
        let mut w = Writer::new(&mut buf);
        w.uint(1, 150);
        assert_eq!(w.finish(), Ok(&[0x08, 0x96, 0x01][..]));
        let mut w = Writer::new(&mut buf);
        w.bytes(2, b"testing");
        assert_eq!(w.finish(), Ok(&[0x12, 7, b't', b'e', b's', b't', b'i', b'n', b'g'][..]));
        let mut w = Writer::new(&mut buf);
        w.message(3, |w| w.uint(1, 150));
        assert_eq!(w.finish(), Ok(&[0x1A, 3, 0x08, 0x96, 0x01][..]));
    }

    #[test]
    fn round_trip_with_long_nested_messages_and_negatives() {
        let long = [7u8; 300];
        let mut buf = [0; 400];
        let mut w = Writer::new(&mut buf);
        w.message(263, |w| {
            w.int(1, -60);
            w.message(2, |w| w.bytes(5, &long));
            w.message(3, |_| {});
        });
        let bytes = w.finish().unwrap();
        let outer = Fields::new(bytes).get(263).unwrap().bytes();
        assert_eq!(Fields::new(outer).get(1).unwrap().int(), -60);
        assert_eq!(Fields::new(Fields::new(outer).get(2).unwrap().bytes()).get(5), Some(Value::Bytes(&long)));
        assert_eq!(Fields::new(outer).get(3), Some(Value::Bytes(&[])));
        assert_eq!(Fields::new(outer).get(4), None);
    }

    #[test]
    fn too_small_is_an_error_at_every_size() {
        for n in 0..9 {
            let mut buf = [0; 9];
            let mut w = Writer::new(&mut buf[..n]);
            w.message(1, |w| w.bytes(1, b"abcde"));
            assert_eq!(w.finish().is_ok(), n == 9, "{n}");
        }
        let mut buf = [0; 9];
        let mut w = Writer::new(&mut buf);
        w.message(1, |w| w.bytes(1, b"abcde"));
        assert_eq!(w.finish().unwrap().len(), 9);
    }

    #[test]
    fn garbage_never_panics() {
        let mut x = 1u32;
        for _ in 0..20_000 {
            let mut b = [0u8; 24];
            for b in &mut b {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *b = (x >> 24) as u8;
            }
            let _ = Fields::new(&b).count();
        }
    }
}
