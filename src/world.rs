//! Minimal flat-world generator.
//!
//! Chunks are built in memory and written in the 26.3
//! `clientbound/minecraft:level_chunk_with_light` (0x2E) format. Replace the
//! generator functions here with a save-file loader later without changing the
//! packet-writing code.

use std::collections::HashMap;

use crate::packetlib::Packet;

const MIN_Y: i32 = -64;
const SECTION_COUNT: usize = 24; // The overworld is 384 blocks tall: 384 / 16.

// Default block state IDs from the version's generated `blocks.json`.
const AIR: i32 = 0;
const STONE: i32 = 1;
const GRASS_BLOCK: i32 = 9;

const HEIGHTMAP_WORLD_SURFACE: i32 = 1;
const HEIGHTMAP_MOTION_BLOCKING: i32 = 4;
const HEIGHT_BITS: u32 = 9; // ceil(log2(384 + 1))
const HEIGHT_ENTRIES: usize = 16 * 16;
const ENTRIES_PER_LONG: usize = 64 / HEIGHT_BITS as usize;
const HEIGHTMAP_LONGS: usize = (HEIGHT_ENTRIES + ENTRIES_PER_LONG - 1) / ENTRIES_PER_LONG;

// The top block is at y = -1, encoded as y - min_y + 1.
const SURFACE_HEIGHT: u16 = 64;

/// Looks up the protocol ID of a biome in the registry sent during configuration.
pub fn biome_id(
    configuration_data: &HashMap<String, HashMap<String, Vec<u8>>>,
    biome: &str,
) -> i32 {
    let entries = configuration_data
        .get("minecraft:worldgen/biome")
        .expect("missing biome registry");

    // Registry entry order is alphabetical, matching how main.rs sends it.
    let mut names: Vec<&String> = entries.keys().collect();
    names.sort();

    names
        .iter()
        .position(|name| name.as_str() == biome)
        .unwrap_or_else(|| panic!("unknown biome: {biome}")) as i32
}

/// Appends a complete chunk packet (including the packet ID) to `packet`.
pub fn encode_chunk(packet: &mut Packet, chunk_x: i32, chunk_z: i32, biome: i32) {
    packet.encode_varint(0x2E);
    packet.encode_int(chunk_x);
    packet.encode_int(chunk_z);

    write_heightmaps(packet);
    write_data(packet, biome);

    // Block entities: none in this flat world.
    packet.encode_varint(0);

    write_light(packet);
}

fn write_heightmaps(packet: &mut Packet) {
    let values = vec![SURFACE_HEIGHT; HEIGHT_ENTRIES];
    let longs = pack_values(&values, HEIGHT_BITS);

    packet.encode_varint(2); // WORLD_SURFACE and MOTION_BLOCKING
    for kind in [HEIGHTMAP_WORLD_SURFACE, HEIGHTMAP_MOTION_BLOCKING] {
        packet.encode_varint(kind);
        packet.encode_prefixed_array(&longs);
    }
}

fn write_data(packet: &mut Packet, biome: i32) {
    let mut data = Packet::new();

    for section in 0..SECTION_COUNT {
        let section_y = MIN_Y / 16 + section as i32;
        let block = match section_y {
            -4..=-2 => STONE,
            -1 => GRASS_BLOCK,
            _ => AIR,
        };

        let non_air: i16 = if block == AIR { 0 } else { 4096 };

        data.encode_short(non_air);
        data.encode_short(0); // fluid count

        // Single-valued palettes: one global ID, no data array.
        data.encode_byte(0);
        data.encode_varint(block);

        data.encode_byte(0);
        data.encode_varint(biome);
    }

    packet.encode_prefixed_array(data.as_bytes());
}

fn write_light(packet: &mut Packet) {
    // 26 light sections: 24 world sections plus one below and one above the world.
    // Bits 1..=24 cover the 24 world sections. In 26.3 a `BitSet` is encoded as
    // `BitSet.toByteArray()`, i.e. a length-prefixed little-endian byte array.
    let sections: Vec<usize> = (1..=SECTION_COUNT).collect();

    encode_bit_set(packet, &sections); // sky light mask
    encode_bit_set(packet, &[]); // block light mask
    encode_bit_set(packet, &[]); // empty sky light mask
    encode_bit_set(packet, &sections); // empty block light mask

    packet.encode_varint(SECTION_COUNT); // sky light arrays
    let full_light = [0xFFu8; 2048]; // 16*16*16 entries, two 4-bit values per byte
    for _ in 0..SECTION_COUNT {
        packet.encode_prefixed_array(&full_light);
    }

    packet.encode_varint(0); // block light arrays
}

/// Encodes a `java.util.BitSet` as its `toByteArray()` representation.
fn encode_bit_set(packet: &mut Packet, bits: &[usize]) {
    let Some(&highest) = bits.iter().max() else {
        packet.encode_prefixed_array::<u8>(&[]);
        return;
    };

    let mut bytes = vec![0u8; highest / 8 + 1];
    for &bit in bits {
        bytes[bit / 8] |= 1 << (bit % 8);
    }
    packet.encode_prefixed_array(&bytes);
}

/// Packs `bits`-wide values into big-endian longs, first value in the low bits.
fn pack_values(values: &[u16], bits: u32) -> Vec<i64> {
    let entries_per_long = (64 / bits) as usize;
    let mut packed = Vec::with_capacity((values.len() + entries_per_long - 1) / entries_per_long);

    for chunk in values.chunks(entries_per_long) {
        let mut long = 0u64;
        for (index, value) in chunk.iter().enumerate() {
            long |= (*value as u64) << (index as u32 * bits);
        }
        packed.push(long as i64);
    }

    packed
}

pub fn is_generated(x: i32, z: i32) -> bool {
    true
}

pub fn generate(seed: i64, x: i32, z: i32) {

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_heightmap_into_expected_number_of_longs() {
        let values = vec![SURFACE_HEIGHT; HEIGHT_ENTRIES];
        assert_eq!(pack_values(&values, HEIGHT_BITS).len(), HEIGHTMAP_LONGS);
    }

    #[test]
    fn finds_biome_id_in_registry_order() {
        let mut biomes = HashMap::new();
        biomes.insert("minecraft:badlands".to_owned(), Vec::new());
        biomes.insert("minecraft:plains".to_owned(), Vec::new());

        let mut registries = HashMap::new();
        registries.insert("minecraft:worldgen/biome".to_owned(), biomes);

        assert_eq!(biome_id(&registries, "minecraft:plains"), 1);
    }

    #[test]
    fn writes_chunk_header() {
        let mut packet = Packet::new();
        encode_chunk(&mut packet, 0, 0, 41);
        assert_eq!(
            &packet.as_bytes()[..9],
            &[0x2E, 0, 0, 0, 0, 0, 0, 0, 0]
        );
    }

    #[test]
    fn writes_expected_packet_length() {
        let mut packet = Packet::new();
        encode_chunk(&mut packet, 0, 0, 41);
        assert_eq!(packet.as_bytes().len(), 50_015);
    }

    #[test]
    fn encodes_light_bit_set_as_java_byte_array() {
        let mut packet = Packet::new();
        encode_bit_set(&mut packet, &[1, 2, 24]);

        assert_eq!(packet.as_bytes(), &[4, 0b0000_0110, 0, 0, 0b0000_0001]);
    }
}
