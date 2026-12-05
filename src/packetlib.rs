//! Decodes and encodes Minecraft protocol packets.

#![allow(dead_code)]

// ── Imports ───────────────────────

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, Error, ErrorKind, Result};

// ── Code ──────────────────────────

/// Reads a Byte (`u8`) from the stream.
pub async fn read_byte<R: AsyncRead + Unpin>(stream: &mut R) -> Result<u8> {
    stream.read_u8().await
}

/// Reads a Short (`i16`) from the stream.
pub async fn read_short<R: AsyncRead + Unpin>(stream: &mut R) -> Result<i16> {
    stream.read_i16().await
}


/// Reads an Unsigned Short (`u16`) from the stream.
pub async fn read_ushort<R: AsyncRead + Unpin>(stream: &mut R) -> Result<u16> {
    stream.read_u16().await
}

/// Reads a Long (`i64`) from the stream.
pub async fn read_long<R: AsyncRead + Unpin>(stream: &mut R) -> Result<i64> {
    stream.read_i64().await
}

/// Reads a UUID (`u128`) from the stream.
pub async fn read_uuid<R: AsyncRead + Unpin>(stream: &mut R) -> Result<u128> {
    stream.read_u128().await
}

/// Reads a Float (`f32`) from the stream.
pub async fn read_float<R: AsyncRead + Unpin>(stream: &mut R) -> Result<f32> {
    stream.read_f32().await
}

/// Reads a Double (`f64`) from the stream.
pub async fn read_double<R: AsyncRead + Unpin>(stream: &mut R) -> Result<f64> {
    stream.read_f64().await
}

/// Reads one length-prefixed packet payload (`Vec<u8>`) from the stream.
pub async fn read_packet<R: AsyncRead + Unpin>(stream: &mut R) -> Result<Vec<u8>> {
    let length = read_varint(stream).await?;

    if length < 0 || length > 1_048_576 {
        return Err(Error::new(
            ErrorKind::InvalidData,
            format!("Invalid packet length: {length}"),
        ));
    }

    let mut payload = vec![0u8; length as usize];
    stream.read_exact(&mut payload).await?;
    Ok(payload)
}

/// Reads a VarInt (`i32`) from the stream.
pub async fn read_varint<R: AsyncRead + Unpin>(stream: &mut R) -> Result<i32> {
    let mut value = 0;
    let mut position = 0;

    loop {
        let mut current_byte = [0; 1];
        stream.read_exact(&mut current_byte).await?;
        let byte = current_byte[0];

        value |= ((byte & 0x7F) as i32) << position;

        if (byte & 0x80) == 0 {
            return Ok(value);
        }

        position += 7;

        if position >= 35 {
            return Err(Error::new(
                ErrorKind::InvalidData,
                "VarInt too long, max VarInt length 5 bytes",
            ));
        }
    }
}

/// Reads a String from the stream.
pub async fn read_string<R: AsyncRead + Unpin>(stream: &mut R) -> Result<String> {
    let length = read_varint(stream).await?;

    if length < 0 || length > 32767 {
        return Err(Error::new(
            ErrorKind::InvalidData,
            format!("Invalid String length: {}", length),
        ));
    }

    let length = length as usize;
    let mut string_buffer = vec![0; length];
    stream.read_exact(&mut string_buffer).await?;

    String::from_utf8(string_buffer).map_err(|e| {
        Error::new(
            ErrorKind::InvalidData,
            format!("String contains invalid UTF-8: {}", e),
        )
    })
}

/// An owned container that can read a prefixed array's elements.
pub trait PrefixedArray: Sized {
    async fn read_prefixed<R: AsyncRead + Unpin>(stream: &mut R, length: usize) -> Result<Self>;
}

impl PrefixedArray for Vec<u8> {
    async fn read_prefixed<R: AsyncRead + Unpin>(stream: &mut R, length: usize) -> Result<Self> {
        let mut bytes = vec![0u8; length];
        stream.read_exact(&mut bytes).await?;
        Ok(bytes)
    }
}

impl PrefixedArray for Box<[u8]> {
    async fn read_prefixed<R: AsyncRead + Unpin>(stream: &mut R, length: usize) -> Result<Self> {
        Ok(Vec::<u8>::read_prefixed(stream, length)
            .await?
            .into_boxed_slice())
    }
}

impl PrefixedArray for Vec<i32> {
    async fn read_prefixed<R: AsyncRead + Unpin>(stream: &mut R, length: usize) -> Result<Self> {
        let mut values = Vec::with_capacity(length);
        for _ in 0..length {
            values.push(read_varint(stream).await?);
        }
        Ok(values)
    }
}

/// Reads a VarInt-length-prefixed array into an owned container (`Vec` or `Box`).
pub async fn read_prefixed_array<T: PrefixedArray, R: AsyncRead + Unpin>(stream: &mut R) -> Result<T> {
    let length = read_varint(stream).await?;

    if length < 0 || length > 32767 {
        return Err(Error::new(
            ErrorKind::InvalidData,
            format!("Invalid array length: {length}"),
        ));
    }

    T::read_prefixed(stream, length as usize).await
}

/// An element that can be encoded inside a VarInt-length-prefixed array.
pub trait PrefixedArrayElement {
    fn encode_prefixed_element(&self, packet: &mut Packet);
}

impl PrefixedArrayElement for u8 {
    fn encode_prefixed_element(&self, packet: &mut Packet) {
        packet.encode_byte(*self);
    }
}

impl PrefixedArrayElement for i8 {
    fn encode_prefixed_element(&self, packet: &mut Packet) {
        packet.encode_signed_byte(*self);
    }
}

impl PrefixedArrayElement for i16 {
    fn encode_prefixed_element(&self, packet: &mut Packet) {
        packet.encode_short(*self);
    }
}

impl PrefixedArrayElement for i32 {
    fn encode_prefixed_element(&self, packet: &mut Packet) {
        packet.encode_varint(*self);
    }
}

impl PrefixedArrayElement for i64 {
    fn encode_prefixed_element(&self, packet: &mut Packet) {
        packet.encode_long(*self);
    }
}

impl PrefixedArrayElement for bool {
    fn encode_prefixed_element(&self, packet: &mut Packet) {
        packet.encode_bool(*self);
    }
}

impl PrefixedArrayElement for &str {
    fn encode_prefixed_element(&self, packet: &mut Packet) {
        packet.encode_string(self);
    }
}

impl PrefixedArrayElement for String {
    fn encode_prefixed_element(&self, packet: &mut Packet) {
        packet.encode_string(self);
    }
}


pub struct Packet {
    packet: Vec<u8>
}

impl Packet {
    pub fn new() -> Self {
        Packet { packet: Vec::new() }
    }

    // ── Consuming Builder ─────────────

    /// Saves a Bool to a packet.
    pub fn encode_bool(&mut self, value: bool) -> &mut Self {
        self.packet.push(value as u8);
        self
    }
    
    /// Saves a Long (`i64`) to a packet.
    pub fn encode_long(&mut self, value: i64) -> &mut Self {
        for byte in value.to_be_bytes() {
            self.packet.push(byte);
        }
        self
    }

    /// Saves an Int (`i32`) to a packet
    pub fn encode_int(&mut self, value: i32) -> &mut Self {
        for byte in value.to_be_bytes() {
            self.packet.push(byte);
        }
        self
    }

    /// Saves a Short (`i16`) to a packet.
    pub fn encode_short(&mut self, value: i16) -> &mut Self {
        for byte in value.to_be_bytes() {
            self.packet.push(byte);
        }
        self
    }

    /// Saves a VarInt-length-prefixed array to a packet.
    pub fn encode_prefixed_array<T: PrefixedArrayElement>(&mut self, values: &[T]) -> &mut Self {
        self.encode_varint(values.len());
        for value in values {
            value.encode_prefixed_element(self);
        }
        self
    }

    /// Saves a UUID (`u128`) to a packet.
    pub fn encode_uuid(&mut self, value: u128) -> &mut Self {
        for byte in value.to_be_bytes() {
            self.packet.push(byte);
        }
        self
    }
    
    /// Saves a VarInt to a packet.
    ///
    /// Accepts any integer type.
    pub fn encode_varint<T: TryInto<i32>>(&mut self, value: T) -> &mut Self {
        let mut value = value
            .try_into()
            .unwrap_or_else(|_| panic!("VarInt value does not fit in i32"));
        loop {
            let mut temporary = (value & 0x7F) as u8;
            value = ((value as u32) >> 7) as i32;
            if value != 0 {
                temporary |= 0x80;
            }
            self.packet.push(temporary);
            if value == 0 {
                break;
            }
        }
        self
    }
    
    /// Saves a String to a packet.
    pub fn encode_string(&mut self, value: &str) -> &mut Self {
        let bytes = value.as_bytes();
        self.encode_varint(bytes.len());
        self.packet.extend_from_slice(bytes);
        self
    }

    /// Saves a byte (`u8`) to a packet.
    pub fn encode_byte(&mut self, value: u8) -> &mut Self {
        self.packet.push(value);
        self
    }

    /// Saves a Float (`f32`) to a packet.
    pub fn encode_float(&mut self, value: f32) -> &mut Self {
        let bytes = value.to_be_bytes();
        for byte in bytes {
            self.packet.push(byte);
        }
        self
    }
    
    /// Saves a signed byte (`i8`) to a packet
    pub fn encode_signed_byte(&mut self, value: i8) -> &mut Self {
        self.packet.push(value.cast_unsigned());
        self
    }

    // ── In-place Mutation ─────────────

    /// Saves a Bool to a packet.
    pub fn push_bool(&mut self, value: bool) {
        self.packet.push(value as u8);
    }

    /// Saves a Long (`i64`) to a packet.
    pub fn push_long(&mut self, value: i64) {
        for byte in value.to_be_bytes() {
            self.packet.push(byte);
        }
    }

    /// Saves an Int (`i32`) to a packet
    pub fn push_int(&mut self, value: i32) {
        for byte in value.to_be_bytes() {
            self.packet.push(byte);
        }
    }

    /// Saves a Short (`i16`) to a packet.
    pub fn push_short(&mut self, value: i16) {
        for byte in value.to_be_bytes() {
            self.packet.push(byte);
        }
    }

    /// Saves a VarInt-length-prefixed array to a packet.
    pub fn push_prefixed_array<T: PrefixedArrayElement>(&mut self, values: &[T]) {
        self.encode_varint(values.len());
        for value in values {
            value.encode_prefixed_element(self);
        }
    }

    /// Saves a UUID (`u128`) to a packet.
    pub fn push_uuid(&mut self, value: u128) {
        for byte in value.to_be_bytes() {
            self.packet.push(byte);
        }
    }

    /// Saves a VarInt to a packet.
    ///
    /// Accepts any integer type.
    pub fn push_varint<T: TryInto<i32>>(&mut self, value: T) {
        let mut value = value
            .try_into()
            .unwrap_or_else(|_| panic!("VarInt value does not fit in i32"));
        loop {
            let mut temporary = (value & 0x7F) as u8;
            value = ((value as u32) >> 7) as i32;
            if value != 0 {
                temporary |= 0x80;
            }
            self.packet.push(temporary);
            if value == 0 {
                break;
            }
        }
    }

    /// Saves a String to a packet.
    pub fn push_string(&mut self, value: &str) {
        let bytes = value.as_bytes();
        self.encode_varint(bytes.len());
        self.packet.extend_from_slice(bytes);
    }

    /// Saves a byte (`u8`) to a packet.
    pub fn push_byte(&mut self, value: u8) {
        self.packet.push(value);
    }

    /// Saves a Float (`f32`) to a packet.
    pub fn push_float(&mut self, value: f32) {
        let bytes = value.to_be_bytes();
        for byte in bytes {
            self.packet.push(byte);
        }
    }

    /// Saves a signed byte (`i8`) to a packet
    pub fn push_signed_byte(&mut self, value: i8) {
        self.packet.push(value.cast_unsigned())
    }

    // ── Misc ──────────────────────────

    /// Encodes and sends a packet to the client.
    pub async fn send<W: AsyncWrite + Unpin>(self, stream: &mut W) -> Result<()> {
        let mut final_packet = Packet::new();
        final_packet.encode_varint(self.packet.len());
        final_packet.extend(self);

        stream.write_all(&final_packet.packet).await?;
        stream.flush().await?;
        Ok(())
    }

    /// Extends itself with another packet.
    pub fn extend(&mut self, other: Packet) {
        self.packet.extend(other.packet);
    }

    /// Pushes a byte (`u8`) into itself.
    pub fn push(&mut self, value: u8) {
        self.packet.push(value)
    }

    /// Extend itself from a slice (`&[u8]`).
    pub fn extend_from_slice(&mut self, other: &[u8]) {
        self.packet.extend_from_slice(other)
    }

    /// Returns the bytes encoded so far.
    pub fn as_bytes(&self) -> &[u8] {
        &self.packet
    }
}
