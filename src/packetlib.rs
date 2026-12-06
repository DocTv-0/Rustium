//! Decodes and encodes Minecraft protocol packets.

#![allow(dead_code)]

// ── Imports ───────────────────────

use std::io::IoSlice;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, Error, ErrorKind, Result};

// ── Code ──────────────────────────

/// Reads a Byte (`u8`).
pub async fn read_byte<R: AsyncRead + Unpin>(stream: &mut R) -> Result<u8> {
    stream.read_u8().await
}

/// Reads a Unsigned Byte (`i8`).
pub async fn read_unsigned_byte<R: AsyncRead + Unpin>(stream: &mut R) -> Result<u8> {
    stream.read_i8().await
}

/// Reads an Unsigned Short (`u16`).
pub async fn read_ushort<R: AsyncRead + Unpin>(stream: &mut R) -> Result<u16> {
    stream.read_u16().await
}

/// Reads a Short (`i16`).
pub async fn read_short<R: AsyncRead + Unpin>(stream: &mut R) -> Result<i16> {
    stream.read_i16().await
}

/// Reads an Int (`i32`).
pub async fn read_int<R: AsyncRead + Unpin>(stream: &mut R) -> Result<i32> {
    stream.read_i32().await
}

/// Reads a Long (`i64`).
pub async fn read_long<R: AsyncRead + Unpin>(stream: &mut R) -> Result<i64> {
    stream.read_i64().await
}

/// Reads a UUID (`u128`).
pub async fn read_uuid<R: AsyncRead + Unpin>(stream: &mut R) -> Result<u128> {
    stream.read_u128().await
}

/// Reads a Float (`f32`).
pub async fn read_float<R: AsyncRead + Unpin>(stream: &mut R) -> Result<f32> {
    stream.read_f32().await
}

/// Reads a Double (`f64`).
pub async fn read_double<R: AsyncRead + Unpin>(stream: &mut R) -> Result<f64> {
    stream.read_f64().await
}

/// Reads one length-prefixed packet payload (`Vec<u8>`).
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

/// Reads a VarInt (`i32`).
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

/// Reads a String.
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

    /// Appends a whole array. Byte arrays override this to copy in bulk instead
    /// of pushing one element at a time.
    fn encode_prefixed_slice(values: &[Self], packet: &mut Packet)
    where
        Self: Sized,
    {
        for value in values {
            value.encode_prefixed_element(packet);
        }
    }
}

impl PrefixedArrayElement for u8 {
    fn encode_prefixed_element(&self, packet: &mut Packet) {
        packet.push_byte(*self);
    }

    fn encode_prefixed_slice(values: &[u8], packet: &mut Packet) {
        packet.push_bytes(values);
    }
}

impl PrefixedArrayElement for i8 {
    fn encode_prefixed_element(&self, packet: &mut Packet) {
        packet.push_signed_byte(*self);
    }

    fn encode_prefixed_slice(values: &[i8], packet: &mut Packet) {
        packet.push_signed_bytes(values);
    }
}

impl PrefixedArrayElement for i16 {
    fn encode_prefixed_element(&self, packet: &mut Packet) {
        packet.push_short(*self);
    }
}

impl PrefixedArrayElement for i32 {
    fn encode_prefixed_element(&self, packet: &mut Packet) {
        packet.push_varint(*self);
    }
}

impl PrefixedArrayElement for i64 {
    fn encode_prefixed_element(&self, packet: &mut Packet) {
        packet.push_long(*self);
    }
}

impl PrefixedArrayElement for bool {
    fn encode_prefixed_element(&self, packet: &mut Packet) {
        packet.push_bool(*self);
    }
}

impl PrefixedArrayElement for &str {
    fn encode_prefixed_element(&self, packet: &mut Packet) {
        packet.push_string(self);
    }
}

impl PrefixedArrayElement for String {
    fn encode_prefixed_element(&self, packet: &mut Packet) {
        packet.push_string(self);
    }
}

/// Encodes a VarInt (`i32`) into `buffer` and returns the number of bytes used.
///
/// The buffer must be at least 5 bytes long, the maximum VarInt size.
fn encode_varint_into(value: i32, buffer: &mut [u8; 5]) -> usize {
    let mut value = value;
    let mut length = 0;

    loop {
        let mut temporary = (value & 0x7F) as u8;
        value = ((value as u32) >> 7) as i32;

        if value != 0 {
            temporary |= 0x80;
        }

        buffer[length] = temporary;
        length += 1;

        if value == 0 {
            return length;
        }
    }
}

/// Writes both slices completely, preferring vectored I/O so the payload never
/// has to be copied into the same buffer as the length prefix.
async fn write_all_vectored<W: AsyncWrite + Unpin>(
    stream: &mut W,
    prefix: &[u8],
    payload: &[u8],
) -> Result<()> {
    let mut prefix_written = 0;
    let mut payload_written = 0;

    // Write the prefix and as much of the payload as the stream accepts in one
    // call. Afterwards the rest goes through `write_all`, which already handles
    // partial writes and `Interrupted`.
    while prefix_written < prefix.len() {
        let buffers = [
            IoSlice::new(&prefix[prefix_written..]),
            IoSlice::new(&payload[payload_written..]),
        ];

        let written = match stream.write_vectored(&buffers).await {
            Ok(0) => {
                return Err(Error::new(
                    ErrorKind::WriteZero,
                    "Failed to write whole packet",
                ));
            }
            Ok(written) => written,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };

        let prefix_left = prefix.len() - prefix_written;

        if written < prefix_left {
            prefix_written += written;
        } else {
            prefix_written = prefix.len();
            payload_written = written - prefix_left;
        }
    }

    if payload_written < payload.len() {
        stream.write_all(&payload[payload_written..]).await?;
    }

    Ok(())
}

pub struct Packet {
    packet: Vec<u8>
}

impl Packet {
    pub fn new() -> Self {
        Packet { packet: Vec::new() }
    }

    /// Creates an empty packet with room for `capacity` bytes,
    /// so encoding doesn't have to grow (and copy) the buffer.
    pub fn with_capacity(capacity: usize) -> Self {
        Packet { packet: Vec::with_capacity(capacity) }
    }

    /// Reserves room for at least `additional` more bytes.
    pub fn reserve(&mut self, additional: usize) {
        self.packet.reserve(additional);
    }

    /// Removes all bytes but keeps the allocated buffer for reuse.
    pub fn clear(&mut self) {
        self.packet.clear();
    }

    // ── Consuming Builder ─────────────

    /// Saves a Bool to a packet.
    pub fn encode_bool(mut self, value: bool) -> Self {
        self.push_bool(value);
        self
    }

    /// Saves a byte (`u8`) to a packet.
    pub fn encode_byte(mut self, value: u8) -> Self {
        self.push_byte(value);
        self
    }

    /// Saves a raw byte slice to a packet.
    pub fn encode_bytes(mut self, value: &[u8]) -> Self {
        self.push_bytes(value);
        self
    }

    /// Saves an Unsigned Short (`u16`) to a packet.
    pub fn encode_ushort(mut self, value: u16) -> Self {
        self.push_ushort(value);
        self
    }

    /// Saves a Short (`i16`) to a packet.
    pub fn encode_short(mut self, value: i16) -> Self {
        self.push_short(value);
        self
    }

    /// Saves an Int (`i32`) to a packet
    pub fn encode_int(mut self, value: i32) -> Self {
        self.push_int(value);
        self
    }
    
    /// Saves a Long (`i64`) to a packet.
    pub fn encode_long(mut self, value: i64) -> Self {
        self.push_long(value);
        self
    }

    /// Saves a UUID (`u128`) to a packet.
    pub fn encode_uuid(mut self, value: u128) -> Self {
        self.packet.extend_from_slice(&value.to_be_bytes());
        self
    }

    /// Saves a VarInt-length-prefixed array to a packet.
    pub fn encode_prefixed_array<T: PrefixedArrayElement>(mut self, values: &[T]) -> Self {
        self.push_prefixed_array(values);
        self
    }

    /// Saves a VarInt to a packet.
    pub fn encode_varint<T: TryInto<i32>>(mut self, value: T) -> Self {
        self.push_varint(value);
        self
    }

    /// Saves a String to a packet.
    pub fn encode_string(mut self, value: &str) -> Self {
        self.push_string(value);
        self
    }

    /// Saves a Float (`f32`) to a packet.
    pub fn encode_float(mut self, value: f32) -> Self {
        self.push_float(value);
        self
    }

    pub fn encode_double(mut self, value: f64) -> Self {
        self.push_double(value);
        self
    }

    // ── In-place Mutation ─────────────

    /// Saves a VarInt to a packet.
    ///
    /// Accepts any integer type.
    pub fn push_varint<T: TryInto<i32>>(&mut self, value: T) {
        let value = value
            .try_into()
            .unwrap_or_else(|_| panic!("VarInt value does not fit in i32"));

        // Encode into a small stack buffer and append in one go: a single
        // capacity check and copy instead of one push per encoded byte.
        let mut buffer = [0; 5];
        let length = encode_varint_into(value, &mut buffer);

        self.packet.extend_from_slice(&buffer[..length]);
    }

    /// Saves a String to a packet.
    pub fn push_string(&mut self, value: &str) {
        let bytes = value.as_bytes();
        self.push_varint(bytes.len());
        self.push_bytes(bytes);
    }

    /// Saves a raw byte slice to a packet.
    pub fn push_bytes(&mut self, bytes: &[u8]) {
        self.packet.extend_from_slice(bytes);
    }

    /// Saves a byte (`u8`) to a packet.
    pub fn push_byte(&mut self, value: u8) {
        self.packet.push(value);
    }

    /// Saves a Float (`f32`) to a packet.
    pub fn push_float(&mut self, value: f32) {
        self.packet.extend_from_slice(&value.to_be_bytes());
    }

    /// Saves a Double (`f64`) to a packet.
    pub fn push_float(&mut self, value: f64) {
        self.packet.extend_from_slice(&value.to_be_bytes());
    }

    /// Saves a signed byte (`i8`) to a packet
    pub fn push_signed_byte(&mut self, value: i8) {
        self.packet.push(value.cast_unsigned())
    }

    /// Saves a raw signed byte slice to a packet.
    pub fn push_signed_bytes(&mut self, bytes: &[i8]) {
        self.packet.reserve(bytes.len());
        self.packet.extend(bytes.iter().map(|&byte| byte.cast_unsigned()));
    }

    /// Saves an Unsigned Short (`u16`) to a packet.
    pub fn push_short(&mut self, value: u16) {
        self.packet.extend_from_slice(&value.to_be_bytes());
    }

    /// Saves a Short (`i16`) to a packet.
    pub fn push_short(&mut self, value: i16) {
        self.packet.extend_from_slice(&value.to_be_bytes());
    }

    /// Saves a Bool to a packet.
    pub fn push_bool(&mut self, value: bool) {
        self.packet.push(value as u8);
    }

    /// Saves a Long (`i64`) to a packet.
    pub fn push_long(&mut self, value: i64) {
        self.packet.extend_from_slice(&value.to_be_bytes());
    }

    /// Saves an Int (`i32`) to a packet
    pub fn push_int(&mut self, value: i32) {
        self.packet.extend_from_slice(&value.to_be_bytes());
    }

    /// Saves a VarInt-length-prefixed array to a packet.
    pub fn push_prefixed_array<T: PrefixedArrayElement>(&mut self, values: &[T]) {
        self.push_varint(values.len());
        T::encode_prefixed_slice(values, self);
    }

    // ── Misc ──────────────────────────

    /// Encodes and sends a packet to the client.
    ///
    /// The length prefix is built on the stack and written in the same call as
    /// the payload, so sending needs no extra allocation and no copy. On success
    /// the packet is cleared, keeping its buffer around for reuse.
    pub async fn send<W: AsyncWrite + Unpin>(&mut self, stream: &mut W) -> Result<()> {
        let length = self
            .packet
            .len()
            .try_into()
            .unwrap_or_else(|_| panic!("VarInt value does not fit in i32"));

        let mut prefix = [0; 5];
        let prefix_length = encode_varint_into(length, &mut prefix);

        write_all_vectored(stream, &prefix[..prefix_length], &self.packet).await?;
        stream.flush().await?;

        self.packet.clear();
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

#[cfg(test)]
mod tests {
    use super::*;

    use std::hint::black_box;
    use std::time::{Duration, Instant};

    /// How often every method is called per round.
    const ITERATIONS: u32 = 1_000_000;

    /// How many rounds are timed. The median round is reported, which keeps a
    /// single context switch from skewing a row.
    const ROUNDS: usize = 3;

    /// Width of the bar area in the graph.
    const GRAPH_WIDTH: usize = 36;

    /// The measured wall-clock time of one method.
    struct Measurement {
        name: &'static str,
        calls: u32,
        total: Duration,
    }

    impl Measurement {
        /// Average time per call, in nanoseconds.
        fn average_nanos(&self) -> f64 {
            self.total.as_secs_f64() * 1e9 / f64::from(self.calls)
        }
    }

    /// Number of untimed calls run before measuring to warm up the caches.
    fn warmup_iterations() -> u32 {
        ITERATIONS / 10
    }

    /// Calls `body` `ITERATIONS` times per round and returns the median round.
    fn measure(name: &'static str, body: impl FnMut()) -> Measurement {
        measure_calls(name, ITERATIONS, body)
    }

    /// Calls `body` `calls` times per round and returns the median round.
    fn measure_calls(name: &'static str, calls: u32, mut body: impl FnMut()) -> Measurement {
        for _ in 0..(calls / 10).max(1) {
            body();
        }

        let mut rounds = [Duration::ZERO; ROUNDS];

        for round in &mut rounds {
            let start = Instant::now();
            for _ in 0..calls {
                body();
            }
            *round = start.elapsed();
        }

        rounds.sort();
        Measurement { name, calls, total: rounds[ROUNDS / 2] }
    }

    /// Calls every `Packet` method that does not need a runtime.
    fn benchmarks() -> Vec<Measurement> {
        // A ready-made packet so `as_bytes` is measured on its own.
        let encoded = Packet::new()
            .encode_varint(0x2D)
            .encode_long(12_345)
            .encode_string("hello world");

        // Reused across iterations to show the no-allocation fast paths.
        let mut reused = Packet::new().encode_string("hello world");
        let mut reused_chunk = Packet::with_capacity(64 * 1024);
        let light = [0xFFu8; 2048];
        let signed_light = [-1i8; 2048];

        vec![
            measure("new", || {
                black_box(Packet::new());
            }),
            measure("encode_bool", || {
                black_box(Packet::new().encode_bool(black_box(true)));
            }),
            measure("encode_byte", || {
                black_box(Packet::new().encode_byte(black_box(0x42)));
            }),
            measure("encode_signed_byte", || {
                black_box(Packet::new().encode_signed_byte(black_box(-42)));
            }),
            measure("encode_short", || {
                black_box(Packet::new().encode_short(black_box(12_345)));
            }),
            measure("encode_int", || {
                black_box(Packet::new().encode_int(black_box(1_234_567)));
            }),
            measure("encode_long", || {
                black_box(Packet::new().encode_long(black_box(1_234_567_890_123)));
            }),
            measure("encode_float", || {
                black_box(Packet::new().encode_float(black_box(1.5)));
            }),
            measure("encode_varint", || {
                black_box(Packet::new().encode_varint(black_box(1_234_567)));
            }),
            measure("encode_string", || {
                black_box(Packet::new().encode_string(black_box("hello world")));
            }),
            measure("encode_uuid", || {
                black_box(Packet::new().encode_uuid(black_box(0x0123_4567_89AB_CDEF_0123_4567_89AB_CDEF)));
            }),
            measure("encode_prefixed_array", || {
                black_box(Packet::new().encode_prefixed_array(black_box(&[1i32, 2, 3, 4])));
            }),
            measure("push_bool", || {
                let mut packet = Packet::new();
                packet.push_bool(black_box(true));
                black_box(packet);
            }),
            measure("push_byte", || {
                let mut packet = Packet::new();
                packet.push_byte(black_box(0x42));
                black_box(packet);
            }),
            measure("push_signed_byte", || {
                let mut packet = Packet::new();
                packet.push_signed_byte(black_box(-42));
                black_box(packet);
            }),
            measure("push_short", || {
                let mut packet = Packet::new();
                packet.push_short(black_box(12_345));
                black_box(packet);
            }),
            measure("push_int", || {
                let mut packet = Packet::new();
                packet.push_int(black_box(1_234_567));
                black_box(packet);
            }),
            measure("push_long", || {
                let mut packet = Packet::new();
                packet.push_long(black_box(1_234_567_890_123));
                black_box(packet);
            }),
            measure("push_float", || {
                let mut packet = Packet::new();
                packet.push_float(black_box(1.5));
                black_box(packet);
            }),
            measure("push_varint", || {
                let mut packet = Packet::new();
                packet.push_varint(black_box(1_234_567));
                black_box(packet);
            }),
            measure("push_string", || {
                let mut packet = Packet::new();
                packet.push_string(black_box("hello world"));
                black_box(packet);
            }),
            measure("push_prefixed_array", || {
                let mut packet = Packet::new();
                packet.push_prefixed_array(black_box(&[1i32, 2, 3, 4]));
                black_box(packet);
            }),
            measure("extend", || {
                let mut packet = Packet::new();
                packet.extend(Packet::new().encode_string("hello world"));
                black_box(packet);
            }),
            measure("push", || {
                let mut packet = Packet::new();
                packet.push(black_box(0x42));
                black_box(packet);
            }),
            measure("extend_from_slice", || {
                let mut packet = Packet::new();
                packet.extend_from_slice(black_box(&[0x42; 8]));
                black_box(packet);
            }),
            measure("as_bytes", || {
                black_box(encoded.as_bytes());
            }),
            measure("with_capacity", || {
                black_box(Packet::with_capacity(black_box(64)));
            }),
            measure("reserve", || {
                let mut packet = Packet::new();
                packet.reserve(black_box(64));
                black_box(packet);
            }),
            measure("clear", || {
                reused.clear();
                black_box(&reused);
            }),
            measure("encode_bytes", || {
                black_box(Packet::new().encode_bytes(black_box(&[0x42; 8])));
            }),
            measure("push_bytes", || {
                let mut packet = Packet::new();
                packet.push_bytes(black_box(&[0x42; 8]));
                black_box(packet);
            }),
            measure("push_signed_bytes", || {
                let mut packet = Packet::new();
                packet.push_signed_bytes(black_box(&[-1i8; 8]));
                black_box(packet);
            }),
            measure_calls("push_prefixed_array (2048 B)", 100_000, || {
                let mut packet = Packet::with_capacity(2050);
                packet.push_prefixed_array(black_box(&light));
                black_box(packet);
            }),
            measure_calls("push_prefixed_array (i8 2048 B)", 100_000, || {
                let mut packet = Packet::with_capacity(2050);
                packet.push_prefixed_array(black_box(&signed_light));
                black_box(packet);
            }),
            measure_calls("world::encode_chunk (fresh)", 5_000, || {
                let mut packet = Packet::new();
                crate::world::encode_chunk(&mut packet, 0, 0, 41);
                black_box(packet);
            }),
            measure_calls("world::encode_chunk (reused)", 5_000, || {
                reused_chunk.clear();
                crate::world::encode_chunk(&mut reused_chunk, 0, 0, 41);
                black_box(&reused_chunk);
            }),
        ]
    }

    /// `send` is async, so it gets its own loops instead of going through `measure`.
    async fn measure_send() -> Vec<Measurement> {
        let mut sink = tokio::io::sink();

        // Fresh packet per call: includes allocating and growing the buffer.
        for _ in 0..warmup_iterations() {
            Packet::new()
                .encode_varint(0x2D)
                .encode_long(0)
                .send(&mut sink)
                .await
                .unwrap();
        }

        let mut rounds = [Duration::ZERO; ROUNDS];

        for round in &mut rounds {
            let start = Instant::now();
            for id in 0..ITERATIONS {
                Packet::new()
                    .encode_varint(black_box(0x2D))
                    .encode_long(black_box(i64::from(id)))
                    .send(&mut sink)
                    .await
                    .unwrap();
            }
            *round = start.elapsed();
        }

        rounds.sort();
        let fresh = Measurement {
            name: "send (fresh packet)",
            calls: ITERATIONS,
            total: rounds[ROUNDS / 2],
        };

        // Reused buffer: `send` clears the packet, so the capacity is kept.
        let mut packet = Packet::with_capacity(64);

        for _ in 0..warmup_iterations() {
            packet.push_varint(0x2D);
            packet.push_long(0);
            packet.send(&mut sink).await.unwrap();
        }

        let mut rounds = [Duration::ZERO; ROUNDS];

        for round in &mut rounds {
            let start = Instant::now();
            for id in 0..ITERATIONS {
                packet.push_varint(black_box(0x2D));
                packet.push_long(black_box(i64::from(id)));
                packet.send(&mut sink).await.unwrap();
            }
            *round = start.elapsed();
        }

        rounds.sort();
        let reused = Measurement {
            name: "send (reused buffer)",
            calls: ITERATIONS,
            total: rounds[ROUNDS / 2],
        };

        vec![fresh, reused]
    }

    /// Prints the measurements as a horizontal bar graph with a logarithmic scale.
    fn print_graph(measurements: &[Measurement]) {
        let fastest = measurements
            .iter()
            .map(Measurement::average_nanos)
            .fold(f64::INFINITY, f64::min);
        let slowest = measurements
            .iter()
            .map(Measurement::average_nanos)
            .fold(0.0, f64::max);
        let name_width = measurements.iter().map(|m| m.name.len()).max().unwrap_or(0);

        println!();
        println!("Packet speed test: average per call, median of {ROUNDS} timed rounds");
        println!("(rows use {ITERATIONS} calls unless the calls column says otherwise)");
        println!("rows marked (reused) keep one Packet across calls; the rest build a fresh Packet");
        println!();

        println!(
            "{:<name_width$}  {:>9}  {:>9}  {:>9}  graph",
            "method",
            "avg",
            "calls",
            "total",
            name_width = name_width,
        );
        println!("{}", "-".repeat(name_width + 2 + 9 + 2 + 9 + 2 + 9 + 2 + GRAPH_WIDTH));

        for measurement in measurements {
            let average = measurement.average_nanos();

            println!(
                "{:<name_width$}  {:>9}  {:>9}  {:>9}  {}",
                measurement.name,
                format_nanos(average),
                measurement.calls,
                format_nanos(measurement.total.as_secs_f64() * 1e9),
                "#".repeat(bar_length(average, fastest, slowest)),
                name_width = name_width,
            );
        }

        let fastest_row = measurements
            .iter()
            .min_by(|a, b| a.average_nanos().total_cmp(&b.average_nanos()))
            .unwrap();
        let slowest_row = measurements
            .iter()
            .max_by(|a, b| a.average_nanos().total_cmp(&b.average_nanos()))
            .unwrap();

        println!();
        println!("Bars use a logarithmic scale, so the longest bar is the slowest method.");
        println!(
            "fastest: {} ({}), slowest: {} ({})",
            fastest_row.name,
            format_nanos(fastest_row.average_nanos()),
            slowest_row.name,
            format_nanos(slowest_row.average_nanos()),
        );
    }

    /// Maps an average onto a log-scaled bar between 1 and `GRAPH_WIDTH` characters.
    fn bar_length(average: f64, fastest: f64, slowest: f64) -> usize {
        let fastest = fastest.max(f64::MIN_POSITIVE);
        let average = average.max(f64::MIN_POSITIVE);

        if slowest <= fastest {
            return GRAPH_WIDTH;
        }

        let position = (average / fastest).ln() / (slowest / fastest).ln();
        let position = position.clamp(0.0, 1.0);

        (1.0 + position * (GRAPH_WIDTH - 1) as f64).round() as usize
    }

    /// Formats a nanosecond value with a readable unit.
    fn format_nanos(nanos: f64) -> String {
        if nanos < 1_000.0 {
            format!("{nanos:.2} ns")
        } else if nanos < 1_000_000.0 {
            format!("{:.2} us", nanos / 1_000.0)
        } else {
            format!("{:.2} ms", nanos / 1_000_000.0)
        }
    }

    #[tokio::test]
    async fn send_writes_length_prefixed_payload() {
        // Covers every VarInt prefix size, including empty payloads.
        for length in [0, 1, 127, 128, 16_383, 16_384, 1_048_576] {
            let (mut client, mut server) = tokio::io::duplex(1_100_000);
            let payload: Vec<u8> = (0..length).map(|index| index as u8).collect();

            let mut packet = Packet::new();
            packet.extend_from_slice(&payload);
            packet.send(&mut client).await.unwrap();

            assert_eq!(read_packet(&mut server).await.unwrap(), payload);
        }
    }

    #[tokio::test]
    async fn send_handles_partial_writes() {
        // An 8-byte pipe forces the prefix and payload to be written in pieces.
        let (mut client, mut server) = tokio::io::duplex(8);
        let payload: Vec<u8> = (0..300).map(|index| index as u8).collect();

        let reader = tokio::spawn(async move { read_packet(&mut server).await });

        let mut packet = Packet::new();
        packet.extend_from_slice(&payload);
        packet.send(&mut client).await.unwrap();

        assert_eq!(reader.await.unwrap().unwrap(), payload);
    }

    #[tokio::test]
    async fn varint_round_trip() {
        let values = [0, 1, 127, 128, 255, 25_565, 2_097_151, 2_097_152, i32::MAX, -1, i32::MIN];

        for value in values {
            let encoded = Packet::new().encode_varint(value);
            let mut body = encoded.as_bytes();
            assert_eq!(read_varint(&mut body).await.unwrap(), value);
        }
    }

    #[test]
    fn bulk_byte_array_matches_element_wise_encoding() {
        let values: Vec<u8> = (0..=255).collect();

        let bulk = Packet::new().encode_prefixed_array(&values);

        let mut element_wise = Packet::new();
        element_wise.push_varint(values.len());
        for value in &values {
            element_wise.push_byte(*value);
        }

        assert_eq!(bulk.as_bytes(), element_wise.as_bytes());
    }

    #[test]
    fn bulk_signed_byte_array_matches_element_wise_encoding() {
        let values: Vec<i8> = (0..=255).map(|value| (value as u8).cast_signed()).collect();

        let bulk = Packet::new().encode_prefixed_array(&values);

        let mut element_wise = Packet::new();
        element_wise.push_varint(values.len());
        for value in &values {
            element_wise.push_signed_byte(*value);
        }

        assert_eq!(bulk.as_bytes(), element_wise.as_bytes());
    }

    #[test]
    fn fixed_width_fields_are_big_endian() {
        let packet = Packet::new()
            .encode_short(0x1234)
            .encode_int(0x1234_5678)
            .encode_long(0x1234_5678_9ABC_DEF0)
            .encode_float(1.5)
            .encode_uuid(0x0123_4567_89AB_CDEF_0123_4567_89AB_CDEF)
            .encode_bytes(&[0xAA, 0xBB]);

        #[rustfmt::skip]
        let expected = [
            0x12, 0x34,
            0x12, 0x34, 0x56, 0x78,
            0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC, 0xDE, 0xF0,
            0x3F, 0xC0, 0x00, 0x00,
            0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF, 0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF,
            0xAA, 0xBB,
        ];

        assert_eq!(packet.as_bytes(), expected);
    }

    #[tokio::test]
    async fn send_clears_the_packet_for_reuse() {
        let (mut client, mut server) = tokio::io::duplex(64);

        let mut packet = Packet::with_capacity(16);
        packet.extend_from_slice(&[1, 2, 3]);
        packet.send(&mut client).await.unwrap();

        assert!(packet.as_bytes().is_empty());
        assert_eq!(read_packet(&mut server).await.unwrap(), vec![1, 2, 3]);
    }

    #[tokio::test]
    async fn packet_speed_test() {
        let mut measurements = benchmarks();
        measurements.extend(measure_send().await);

        print_graph(&measurements);
    }
}
