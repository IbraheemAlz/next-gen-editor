//! The MessagePack codec of the crash-recovery snapshot ([`crate::snapshot`]).
//!
//! The bytes are `rmp-serde`'s, one for one (`msgpack_tests` holds the two
//! against each other, so does `format-docx` over every fixture document);
//! only the code is our own, for its size. `rmp-serde` answers every visitor
//! with every kind of value there is, so its reader was compiled in full for
//! each of the 500 visitors of the document model: 2.4 MB of the engine file.
//! Here the bytes are read and written by functions that exist once, and a
//! visitor is asked for the one shape its type has. A struct is a map of
//! named fields, as [`crate::snapshot::encode`] has written it since version
//! 1; a struct spelled as a sequence is refused.
//!
//! Keep the generic methods below thin: each line in them is compiled some
//! hundred times.

use serde::de::{self, DeserializeSeed, Visitor};
use serde::{Serialize, ser};
use std::fmt;

/// Why a value could not be written or read. One pointer wide: every `?` of
/// the derived code carries it.
#[derive(Debug)]
pub struct Error(Box<Message>);

#[derive(Debug)]
struct Message(String);

impl Error {
    #[cold]
    #[inline(never)]
    fn new(message: String) -> Self {
        Error(Box::new(Message(message)))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.0)
    }
}

impl std::error::Error for Error {}

impl de::Error for Error {
    #[cold]
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Error::new(msg.to_string())
    }
}

impl ser::Error for Error {
    #[cold]
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Error::new(msg.to_string())
    }
}

/// One value's header, and the value itself where it is no container.
#[derive(Debug, Clone, Copy)]
enum Token<'de> {
    Nil,
    Bool(bool),
    Unsigned(u64),
    Signed(i64),
    F32(f32),
    F64(f64),
    /// The bytes of a string, not checked yet.
    Str(&'de [u8]),
    Bytes(&'de [u8]),
    Array(u32),
    Map(u32),
    /// An extension value. The encoder writes none.
    Extension,
}

/// Reads one value from a payload. Safe on any bytes; a declared length is
/// only believed as far as the bytes go, but a visitor may reserve memory for
/// it, so an untrusted payload passes [`crate::snapshot::validate_payload`]
/// first.
pub struct Decoder<'de> {
    bytes: &'de [u8],
    pos: usize,
    /// Arrays and maps that may still be opened inside each other.
    depth: usize,
}

impl<'de> Decoder<'de> {
    /// A decoder that opens at most `depth` arrays and maps inside each other.
    pub fn new(bytes: &'de [u8], depth: usize) -> Self {
        Decoder {
            bytes,
            pos: 0,
            depth,
        }
    }

    #[cold]
    #[inline(never)]
    fn error(&self, what: &str) -> Error {
        Error::new(format!("{what} at byte {}", self.pos))
    }

    #[inline(never)]
    fn take(&mut self, n: usize) -> Result<&'de [u8], Error> {
        match self.bytes[self.pos..].get(..n) {
            Some(bytes) => {
                self.pos += n;
                Ok(bytes)
            }
            None => Err(self.error("the payload ends inside a value")),
        }
    }

    /// The next `n` (at most 8) bytes as a big-endian number.
    #[inline(never)]
    fn be(&mut self, n: usize) -> Result<u64, Error> {
        Ok(self
            .take(n)?
            .iter()
            .fold(0, |acc, b| (acc << 8) | u64::from(*b)))
    }

    /// The same number with its sign.
    fn be_signed(&mut self, n: usize) -> Result<i64, Error> {
        let unused = 64 - 8 * n as u32;
        Ok(((self.be(n)? << unused) as i64) >> unused)
    }

    fn sized(&mut self, header: usize) -> Result<&'de [u8], Error> {
        let len = self.be(header)?;
        self.take(usize::try_from(len).unwrap_or(usize::MAX))
    }

    #[inline(never)]
    fn token(&mut self) -> Result<Token<'de>, Error> {
        let marker = self.take(1)?[0];
        Ok(match marker {
            0x00..=0x7f => Token::Unsigned(u64::from(marker)),
            0x80..=0x8f => Token::Map(u32::from(marker & 0x0f)),
            0x90..=0x9f => Token::Array(u32::from(marker & 0x0f)),
            0xa0..=0xbf => Token::Str(self.take(usize::from(marker & 0x1f))?),
            0xc0 => Token::Nil,
            0xc1 => return Err(self.error("a reserved marker")),
            0xc2 => Token::Bool(false),
            0xc3 => Token::Bool(true),
            0xc4..=0xc6 => Token::Bytes(self.sized(1 << (marker - 0xc4))?),
            0xc7..=0xc9 => {
                let len = self.be(1 << (marker - 0xc7))?;
                self.take(usize::try_from(len + 1).unwrap_or(usize::MAX))?;
                Token::Extension
            }
            0xca => Token::F32(f32::from_bits(self.be(4)? as u32)),
            0xcb => Token::F64(f64::from_bits(self.be(8)?)),
            0xcc..=0xcf => Token::Unsigned(self.be(1 << (marker - 0xcc))?),
            0xd0..=0xd3 => Token::Signed(self.be_signed(1 << (marker - 0xd0))?),
            0xd4..=0xd8 => {
                self.take(1 + (1 << (marker - 0xd4)))?;
                Token::Extension
            }
            0xd9..=0xdb => Token::Str(self.sized(1 << (marker - 0xd9))?),
            0xdc | 0xdd => Token::Array(self.be(2 << (marker - 0xdc))? as u32),
            0xde | 0xdf => Token::Map(self.be(2 << (marker - 0xde))? as u32),
            0xe0..=0xff => Token::Signed(i64::from(marker as i8)),
        })
    }

    /// Whether the next value is nil; reads it then.
    #[inline(never)]
    fn nil(&mut self) -> bool {
        let nil = self.bytes.get(self.pos) == Some(&0xc0);
        self.pos += usize::from(nil);
        nil
    }

    #[inline(never)]
    fn bool(&mut self) -> Result<bool, Error> {
        match self.token()? {
            Token::Bool(b) => Ok(b),
            _ => Err(self.error("expected true or false")),
        }
    }

    #[inline(never)]
    fn str(&mut self) -> Result<&'de str, Error> {
        match self.token()? {
            Token::Str(bytes) => self.utf8(bytes),
            _ => Err(self.error("expected a string")),
        }
    }

    fn utf8(&self, bytes: &'de [u8]) -> Result<&'de str, Error> {
        std::str::from_utf8(bytes).map_err(|_| self.error("a string that is no UTF-8"))
    }

    /// A number for a whole-number type: [`Token::Unsigned`] or
    /// [`Token::Signed`].
    #[inline(never)]
    fn whole(&mut self) -> Result<Result<u64, i64>, Error> {
        match self.token()? {
            Token::Unsigned(n) => Ok(Ok(n)),
            Token::Signed(n) => Ok(Err(n)),
            _ => Err(self.error("expected a whole number")),
        }
    }

    /// Opens the array or map that must come next: how many entries it has.
    #[inline(never)]
    fn open(&mut self, map: bool) -> Result<u32, Error> {
        match (self.token()?, map) {
            (Token::Map(len), true) | (Token::Array(len), false) => self.enter(len),
            (_, true) => Err(self.error("expected a map")),
            (_, false) => Err(self.error("expected an array")),
        }
    }

    fn enter(&mut self, len: u32) -> Result<u32, Error> {
        if self.depth == 0 {
            return Err(self.error("arrays and maps nest too deep"));
        }
        self.depth -= 1;
        Ok(len)
    }

    /// Closes what [`Self::open`] opened, `left` entries not having been read.
    #[inline(never)]
    fn close(&mut self, left: u32) -> Result<(), Error> {
        if left > 0 {
            return Err(self.error("a value left entries unread"));
        }
        self.depth += 1;
        Ok(())
    }

    /// Reads past one value and all it holds, without recursion.
    #[inline(never)]
    fn skip(&mut self) -> Result<(), Error> {
        let mut owed = 1u64;
        while owed > 0 {
            owed -= 1;
            owed += match self.token()? {
                Token::Array(len) => u64::from(len),
                Token::Map(len) => 2 * u64::from(len),
                _ => 0,
            };
        }
        Ok(())
    }

    /// Whether the enum value that comes next holds something: it is a map of
    /// one entry then, else the name of a variant alone.
    #[inline(never)]
    fn variant(&mut self) -> Result<bool, Error> {
        let at = self.pos;
        match self.token()? {
            Token::Map(1) => Ok(true),
            Token::Str(_) => {
                self.pos = at;
                Ok(false)
            }
            _ => Err(self.error("expected the variant of an enum")),
        }
    }

    fn sequence<V: Visitor<'de>>(&mut self, left: u32, visitor: V) -> Result<V::Value, Error> {
        let mut entries = Entries { de: self, left };
        let value = visitor.visit_seq(&mut entries)?;
        let left = entries.left;
        self.close(left)?;
        Ok(value)
    }

    fn mapping<V: Visitor<'de>>(&mut self, left: u32, visitor: V) -> Result<V::Value, Error> {
        let mut entries = Entries { de: self, left };
        let value = visitor.visit_map(&mut entries)?;
        let left = entries.left;
        self.close(left)?;
        Ok(value)
    }
}

/// The whole-number types: [`Decoder::whole`], handed to the visitor.
macro_rules! deserialize_whole {
    ($($method:ident)*) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
            match self.whole()? {
                Ok(n) => visitor.visit_u64(n),
                Err(n) => visitor.visit_i64(n),
            }
        }
    )*};
}

/// What reads a string, whatever it is called.
macro_rules! deserialize_text {
    ($($method:ident)*) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
            visitor.visit_borrowed_str(self.str()?)
        }
    )*};
}

/// The few types that take more than one shape.
macro_rules! deserialize_as_any {
    ($($method:ident)*) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
            self.deserialize_any(visitor)
        }
    )*};
}

impl<'de> de::Deserializer<'de> for &mut Decoder<'de> {
    type Error = Error;

    fn is_human_readable(&self) -> bool {
        false
    }

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.token()? {
            Token::Nil => visitor.visit_unit(),
            Token::Bool(b) => visitor.visit_bool(b),
            Token::Unsigned(n) => visitor.visit_u64(n),
            Token::Signed(n) => visitor.visit_i64(n),
            Token::F32(n) => visitor.visit_f32(n),
            Token::F64(n) => visitor.visit_f64(n),
            Token::Str(bytes) => visitor.visit_borrowed_str(self.utf8(bytes)?),
            Token::Bytes(bytes) => visitor.visit_borrowed_bytes(bytes),
            Token::Array(len) => {
                let left = self.enter(len)?;
                self.sequence(left, visitor)
            }
            Token::Map(len) => {
                let left = self.enter(len)?;
                self.mapping(left, visitor)
            }
            Token::Extension => Err(self.error("an extension value")),
        }
    }

    deserialize_as_any!(deserialize_f32 deserialize_f64 deserialize_bytes deserialize_byte_buf);
    deserialize_whole!(deserialize_u8 deserialize_u16 deserialize_u32 deserialize_u64);
    deserialize_whole!(deserialize_i8 deserialize_i16 deserialize_i32 deserialize_i64);
    deserialize_text!(deserialize_str deserialize_string deserialize_char deserialize_identifier);

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_bool(self.bool()?)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        if self.nil() {
            visitor.visit_none()
        } else {
            visitor.visit_some(self)
        }
    }

    fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        match self.token()? {
            /* `struct S;` is written as an empty array. */
            Token::Nil | Token::Array(0) => visitor.visit_unit(),
            _ => Err(self.error("expected nil")),
        }
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.deserialize_unit(visitor)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let left = self.open(false)?;
        self.sequence(left, visitor)
    }

    fn deserialize_tuple<V: Visitor<'de>>(self, _: usize, visitor: V) -> Result<V::Value, Error> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: usize,
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let left = self.open(true)?;
        self.mapping(left, visitor)
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.deserialize_map(visitor)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        let holds = self.variant()?;
        visitor.visit_enum(Variant { de: self, holds })
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.skip()?;
        visitor.visit_unit()
    }
}

/// The entries of an open array or map.
struct Entries<'a, 'de> {
    de: &'a mut Decoder<'de>,
    left: u32,
}

impl Entries<'_, '_> {
    /// Whether there is another entry; counts it as read.
    fn another(&mut self) -> bool {
        let another = self.left > 0;
        self.left -= u32::from(another);
        another
    }
}

impl<'de> de::SeqAccess<'de> for Entries<'_, 'de> {
    type Error = Error;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Error> {
        if self.another() {
            seed.deserialize(&mut *self.de).map(Some)
        } else {
            Ok(None)
        }
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.left as usize)
    }
}

impl<'de> de::MapAccess<'de> for Entries<'_, 'de> {
    type Error = Error;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Error> {
        if self.another() {
            seed.deserialize(&mut *self.de).map(Some)
        } else {
            Ok(None)
        }
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Error> {
        seed.deserialize(&mut *self.de)
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.left as usize)
    }
}

/// The variant of an enum, `holds` when something stands beside its name.
struct Variant<'a, 'de> {
    de: &'a mut Decoder<'de>,
    holds: bool,
}

impl Variant<'_, '_> {
    #[inline(never)]
    fn must_hold(&self, holds: bool) -> Result<(), Error> {
        if self.holds == holds {
            Ok(())
        } else {
            Err(self.de.error("a variant of another shape"))
        }
    }
}

impl<'de> de::EnumAccess<'de> for Variant<'_, 'de> {
    type Error = Error;
    type Variant = Self;

    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Self), Error> {
        let variant = seed.deserialize(&mut *self.de)?;
        Ok((variant, self))
    }
}

impl<'de> de::VariantAccess<'de> for Variant<'_, 'de> {
    type Error = Error;

    fn unit_variant(self) -> Result<(), Error> {
        if self.holds && !self.de.nil() {
            return self.must_hold(false);
        }
        Ok(())
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Error> {
        self.must_hold(true)?;
        seed.deserialize(self.de)
    }

    fn tuple_variant<V: Visitor<'de>>(self, _: usize, visitor: V) -> Result<V::Value, Error> {
        self.must_hold(true)?;
        de::Deserializer::deserialize_seq(self.de, visitor)
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.must_hold(true)?;
        de::Deserializer::deserialize_map(self.de, visitor)
    }
}

/// Appends `value` to `out`, a struct as a map of its named fields.
pub fn encode_named<T: Serialize + ?Sized>(value: &T, out: &mut Vec<u8>) -> Result<(), Error> {
    value.serialize(&mut Encoder {
        out,
        named: true,
        counted: None,
    })
}

/// How many bytes [`encode_named`] appends for `value`.
pub fn encoded_len<T: Serialize + ?Sized>(value: &T) -> Result<usize, Error> {
    let mut count = Encoder {
        out: &mut Vec::new(),
        named: true,
        counted: Some(0),
    };
    value.serialize(&mut count)?;
    Ok(count.counted.unwrap_or_default())
}

/// `value` with every struct as the array of its fields: shorter, and only
/// good for comparing two values, because [`Decoder`] does not read it.
pub fn positional<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>, Error> {
    let mut out = Vec::with_capacity(128);
    value.serialize(&mut Encoder {
        out: &mut out,
        named: false,
        counted: None,
    })?;
    Ok(out)
}

/// Writes one value. The two spellings of a struct are a flag, not a type: a
/// type would compile every `Serialize` of the model twice. So is counting.
struct Encoder<'o> {
    out: &'o mut Vec<u8>,
    named: bool,
    /// The bytes counted so far, where nothing is written: `out` stays empty.
    counted: Option<usize>,
}

/// The markers a length is written with: the short form, which holds it
/// itself up to a bound, and the first of the wide ones.
#[derive(Clone, Copy)]
enum Header {
    Str,
    Bytes,
    Array,
    Map,
}

impl Encoder<'_> {
    #[inline(never)]
    fn bytes(&mut self, bytes: &[u8]) {
        match &mut self.counted {
            Some(counted) => *counted += bytes.len(),
            None => self.out.extend_from_slice(bytes),
        }
    }

    fn byte(&mut self, byte: u8) {
        self.bytes(&[byte]);
    }

    /// `marker` and the last `n` bytes of `value`.
    #[inline(never)]
    fn put(&mut self, marker: u8, value: u64, n: usize) {
        self.byte(marker);
        self.bytes(&value.to_be_bytes()[8 - n..]);
    }

    #[inline(never)]
    fn header(&mut self, header: Header, len: usize) {
        /* The short form's marker and bound, then the 8 (where there is
        one), 16 and 32 bit forms. */
        let (short, bound, wide8, wide16) = match header {
            Header::Str => (0xa0, 32, Some(0xd9), 0xda),
            Header::Bytes => (0, 0, Some(0xc4), 0xc5),
            Header::Array => (0x90, 16, None, 0xdc),
            Header::Map => (0x80, 16, None, 0xde),
        };
        let value = len as u64;
        match wide8 {
            _ if len < bound => self.byte(short | len as u8),
            Some(marker) if len < 0x100 => self.put(marker, value, 1),
            _ if len < 0x1_0000 => self.put(wide16, value, 2),
            _ => self.put(wide16 + 1, value, 4),
        }
    }

    #[inline(never)]
    fn unsigned(&mut self, n: u64) {
        match n {
            0..=0x7f => self.byte(n as u8),
            0x80..=0xff => self.put(0xcc, n, 1),
            0x100..=0xffff => self.put(0xcd, n, 2),
            0x1_0000..=0xffff_ffff => self.put(0xce, n, 4),
            _ => self.put(0xcf, n, 8),
        }
    }

    #[inline(never)]
    fn signed(&mut self, n: i64) {
        match n {
            0.. => self.unsigned(n as u64),
            -0x20..=-1 => self.byte(n as u8),
            -0x80..=-0x21 => self.put(0xd0, n as u64, 1),
            -0x8000..=-0x81 => self.put(0xd1, n as u64, 2),
            -0x8000_0000..=-0x8001 => self.put(0xd2, n as u64, 4),
            _ => self.put(0xd3, n as u64, 8),
        }
    }

    #[inline(never)]
    fn str(&mut self, s: &str) {
        self.header(Header::Str, s.len());
        self.bytes(s.as_bytes());
    }

    /// The header of a variant that holds something: a map of one entry.
    #[inline(never)]
    fn variant(&mut self, name: &str) {
        self.byte(0x81);
        self.str(name);
    }

    #[inline(never)]
    fn fields(&mut self, len: usize) {
        self.header(
            if self.named {
                Header::Map
            } else {
                Header::Array
            },
            len,
        );
    }

    /// The name of a struct's field, where names are written.
    #[inline(never)]
    fn field(&mut self, name: &str) {
        if self.named {
            self.str(name);
        }
    }
}

/// An array, map or struct being written.
struct Open<'a, 'o> {
    se: &'a mut Encoder<'o>,
    /// Where the entries begin when nobody said how many there will be: the
    /// header goes in front of them at the end.
    counted_from: Option<usize>,
    /// Arrays: the values written so far. Maps: keys and values.
    written: usize,
}

impl<'a, 'o> Open<'a, 'o> {
    fn new(se: &'a mut Encoder<'o>, header: Header, len: Option<usize>) -> Self {
        if let Some(len) = len {
            se.header(header, len);
        }
        let counted_from = len.is_none().then_some(se.out.len());
        Open {
            se,
            counted_from,
            written: 0,
        }
    }

    fn entry<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.written += 1;
        value.serialize(&mut *self.se)
    }

    #[inline(never)]
    fn finish(self, header: Header, len: usize) {
        if let Some(from) = self.counted_from {
            let entries = self.se.out.split_off(from);
            self.se.header(header, len);
            self.se.bytes(&entries);
        }
    }
}

impl ser::SerializeSeq for Open<'_, '_> {
    type Ok = ();
    type Error = Error;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.entry(value)
    }

    fn end(self) -> Result<(), Error> {
        let len = self.written;
        self.finish(Header::Array, len);
        Ok(())
    }
}

impl ser::SerializeMap for Open<'_, '_> {
    type Ok = ();
    type Error = Error;

    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), Error> {
        self.entry(key)
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
        self.entry(value)
    }

    fn end(self) -> Result<(), Error> {
        let len = self.written / 2;
        self.finish(Header::Map, len);
        Ok(())
    }
}

/// The compounds whose length is always known.
macro_rules! serialize_fixed {
    ($($which:ident $method:ident)*) => {$(
        impl ser::$which for Open<'_, '_> {
            type Ok = ();
            type Error = Error;

            fn $method<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
                value.serialize(&mut *self.se)
            }

            fn end(self) -> Result<(), Error> {
                Ok(())
            }
        }
    )*};
}

serialize_fixed!(
    SerializeTuple serialize_element
    SerializeTupleStruct serialize_field
    SerializeTupleVariant serialize_field
);

/// The two kinds of struct.
macro_rules! serialize_named {
    ($($which:ident)*) => {$(
        impl ser::$which for Open<'_, '_> {
            type Ok = ();
            type Error = Error;

            fn serialize_field<T: Serialize + ?Sized>(
                &mut self,
                name: &'static str,
                value: &T,
            ) -> Result<(), Error> {
                self.se.field(name);
                value.serialize(&mut *self.se)
            }

            fn end(self) -> Result<(), Error> {
                Ok(())
            }
        }
    )*};
}

serialize_named!(SerializeStruct SerializeStructVariant);

/// The scalars: a method of [`Encoder`] each.
macro_rules! serialize_scalar {
    ($($method:ident($type:ty) $put:ident as $wide:ty;)*) => {$(
        fn $method(self, v: $type) -> Result<(), Error> {
            self.$put(<$wide>::from(v));
            Ok(())
        }
    )*};
}

impl<'a, 'o> ser::Serializer for &'a mut Encoder<'o> {
    type Ok = ();
    type Error = Error;
    type SerializeSeq = Open<'a, 'o>;
    type SerializeTuple = Open<'a, 'o>;
    type SerializeTupleStruct = Open<'a, 'o>;
    type SerializeTupleVariant = Open<'a, 'o>;
    type SerializeMap = Open<'a, 'o>;
    type SerializeStruct = Open<'a, 'o>;
    type SerializeStructVariant = Open<'a, 'o>;

    fn is_human_readable(&self) -> bool {
        false
    }

    serialize_scalar!(
        serialize_u8(u8) unsigned as u64;
        serialize_u16(u16) unsigned as u64;
        serialize_u32(u32) unsigned as u64;
        serialize_u64(u64) unsigned as u64;
        serialize_i8(i8) signed as i64;
        serialize_i16(i16) signed as i64;
        serialize_i32(i32) signed as i64;
        serialize_i64(i64) signed as i64;
    );

    fn serialize_bool(self, v: bool) -> Result<(), Error> {
        self.byte(0xc2 | u8::from(v));
        Ok(())
    }

    fn serialize_f32(self, v: f32) -> Result<(), Error> {
        self.put(0xca, u64::from(v.to_bits()), 4);
        Ok(())
    }

    fn serialize_f64(self, v: f64) -> Result<(), Error> {
        self.put(0xcb, v.to_bits(), 8);
        Ok(())
    }

    fn serialize_char(self, v: char) -> Result<(), Error> {
        self.str(v.encode_utf8(&mut [0; 4]));
        Ok(())
    }

    fn serialize_str(self, v: &str) -> Result<(), Error> {
        self.str(v);
        Ok(())
    }

    fn serialize_bytes(self, v: &[u8]) -> Result<(), Error> {
        self.header(Header::Bytes, v.len());
        self.bytes(v);
        Ok(())
    }

    fn serialize_none(self) -> Result<(), Error> {
        self.serialize_unit()
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<(), Error> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<(), Error> {
        self.byte(0xc0);
        Ok(())
    }

    fn serialize_unit_struct(self, _: &'static str) -> Result<(), Error> {
        self.header(Header::Array, 0);
        Ok(())
    }

    fn serialize_unit_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
    ) -> Result<(), Error> {
        self.str(variant);
        Ok(())
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        self.variant(variant);
        value.serialize(self)
    }

    fn serialize_seq(self, len: Option<usize>) -> Result<Open<'a, 'o>, Error> {
        Ok(Open::new(self, Header::Array, len))
    }

    fn serialize_tuple(self, len: usize) -> Result<Open<'a, 'o>, Error> {
        Ok(Open::new(self, Header::Array, Some(len)))
    }

    fn serialize_tuple_struct(self, _: &'static str, len: usize) -> Result<Open<'a, 'o>, Error> {
        self.serialize_tuple(len)
    }

    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<Open<'a, 'o>, Error> {
        self.variant(variant);
        self.serialize_tuple(len)
    }

    fn serialize_map(self, len: Option<usize>) -> Result<Open<'a, 'o>, Error> {
        Ok(Open::new(self, Header::Map, len))
    }

    fn serialize_struct(self, _: &'static str, len: usize) -> Result<Open<'a, 'o>, Error> {
        self.fields(len);
        Ok(Open {
            se: self,
            counted_from: None,
            written: 0,
        })
    }

    fn serialize_struct_variant(
        self,
        name: &'static str,
        _: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<Open<'a, 'o>, Error> {
        self.variant(variant);
        self.serialize_struct(name, len)
    }
}

#[cfg(test)]
#[path = "msgpack_tests.rs"]
mod tests;
